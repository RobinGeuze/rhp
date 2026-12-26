//! Stream resources: the open-stream table and the helpers behind the stream
//! builtins.

use rustc_hash::FxHashMap;
use std::rc::Rc;

use rhp_builtins::main::streams::stream_errors::{self, Code, StreamError, NO_WRAPPER};
use rhp_builtins::{self as builtins, Host};
use rhp_values::{Thrown, Value};

use crate::{deref, Vm};

/// php's memory-stream mode (`TEMP_STREAM_READONLY` / `_APPEND` / default).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MemMode {
    ReadWrite,
    ReadOnly,
    Append,
}

/// The label of the wrapper that function `name` takes for the path or URL
/// it is given first.
fn label_of_path(vm: &Vm, name: &str, args: &[Value]) -> Option<&'static str> {
    let f = rhp_bytecode::signatures::function(name.as_bytes())?;
    match (f.params.first()?.name, args.first().map(deref)) {
        ("filename" | "directory" | "from", Some(Value::Str(path))) => {
            Some(stream_errors::wrapper_label(vm, path.as_bytes()))
        }
        _ => None,
    }
}

/// The open stream resources by resource id, one [`Stream`] record each:
/// closing a stream drops everything known about it.
#[derive(Default)]
pub(crate) struct StreamTable {
    open: FxHashMap<u32, Stream>,
    /// How many of them have the context of an id.
    ctx_uses: FxHashMap<u32, u32>,
    /// Where the next stream error comes from.
    source: Source,
    /// The builtin whose errors are being reported, with its arguments, when
    /// it has no [`crate::calls::NativeCall`] (called from prelude code).
    reporting: Option<Box<Reporting>>,
    /// The builtin [`Vm::enter_php`] looked at last: whether it is a stream
    /// operation.
    asked: (&'static str, bool),
    /// A filter refused the last seek ([`Host::stream_seek_refused`]).
    pub(crate) seek_refused: bool,
}

type Reporting = (&'static str, Vec<Value>);

/// The stream being worked on, for the errors it raises
/// (`PHP_STREAM_CONTEXT(stream)`, `stream->wrapper`).
#[derive(Default)]
pub(crate) enum Source {
    #[default]
    None,
    /// Stream `.0`, by the builtin running with the arguments at `.1`
    /// ([`Vm::call_id`]; only compared).
    Open(u32, *const Value),
    /// A stream that is closing: it leaves the table before all its errors
    /// are reported.
    Closed(Box<Closed>),
}

/// A closing stream's resource id, context and wrapper label.
pub(crate) struct Closed {
    id: u32,
    ctx: Option<Value>,
    label: Option<&'static str>,
}

/// What [`Vm::enter_php`] put aside.
pub(crate) struct PhpLevel {
    entered: bool,
    source: Source,
    reporting: Option<Box<Reporting>>,
}

/// An open stream resource: its backing state and what php keeps on the
/// `php_stream` beside it.
pub(crate) struct Stream {
    pub(crate) state: StreamState,
    /// The fopen() mode of a stream opened by `stream_open`.
    pub(crate) mode: Option<Vec<u8>>,
    /// (uri, mode) of a stream opened through a non-local wrapper
    /// (`phar://…`), for fstat / stream_get_meta_data.
    pub(crate) origin: Option<(Vec<u8>, Vec<u8>)>,
    /// (uri, mode) of a descriptor stream opened by name (`php://stdin`).
    pub(crate) fd_name: Option<(Vec<u8>, Vec<u8>)>,
    /// A `data:` (RFC 2397) stream's metadata, mode and uri.
    pub(crate) data_url: Option<(Value, Vec<u8>, Vec<u8>)>,
    /// The stream's context resource id (php's `stream->ctx`).
    /// ([`StreamTable::set_context`] counts it.)
    pub(crate) ctx: Option<u32>,
    /// The context resource value the stream holds a reference to
    /// (php's GC_ADDREF in php_stream_context_set).
    pub(crate) ctx_hold: Option<Value>,
    /// Opened on `php://output`: writes go through the output buffers like
    /// `echo` (unlike `php://stdout`).
    pub(crate) output: bool,
    /// Switched to non-blocking mode (stream_get_meta_data's `blocked`).
    pub(crate) nonblocking: bool,
    /// The filter chains and php's read buffer, once a filter was added.
    pub(crate) filters: Option<Box<crate::stream_filters::FilterLayer>>,
    /// Where php's read buffer of a memory stream would end after a line
    /// read (what a read filter added next gets to filter first).
    pub(crate) mem_buffered: Option<usize>,
    /// A filter callback is running (PHP_STREAM_FLAG_NO_FCLOSE).
    pub(crate) no_fclose: bool,
    /// A temporary file removed when the stream closes (php's
    /// `temp_name`: tmpfile(), a php://temp stream moved to a file).
    pub(crate) temp_name: Option<Vec<u8>>,
    /// A php://temp stream moved to a file by a cast (proc_open): its uri
    /// and mode, still reported as a TEMP stream.
    pub(crate) temp_file: Option<(Vec<u8>, MemMode)>,
    /// The uri of a `php://input` stream (php_stream_input_ops: no stat).
    pub(crate) input: Option<Vec<u8>>,
    /// The `php://filter` URL that opened it: the stream is that wrapper's.
    pub(crate) filter_url: Option<Vec<u8>>,
    /// The php://temp stream this one stands for the inner stream of
    /// ([`Vm::live_resources`] lists it).
    pub(crate) inner_of: Option<u32>,
}

impl StreamTable {
    pub(crate) fn insert(&mut self, id: u32, state: StreamState) {
        let s = Stream {
            state,
            mode: None,
            origin: None,
            fd_name: None,
            data_url: None,
            ctx: None,
            ctx_hold: None,
            output: false,
            nonblocking: false,
            filters: None,
            mem_buffered: None,
            no_fclose: false,
            temp_name: None,
            temp_file: None,
            input: None,
            filter_url: None,
            inner_of: None,
        };
        self.open.insert(id, s);
    }

    pub(crate) fn remove(&mut self, id: &u32) -> Option<Stream> {
        let s = self.open.remove(id)?;
        if let Some(ctx) = s.ctx {
            if let Some(n) = self.ctx_uses.get_mut(&ctx) {
                *n -= 1;
                if *n == 0 {
                    self.ctx_uses.remove(&ctx);
                }
            }
        }
        Some(s)
    }

    /// Whether an open stream has the context `id`.
    pub(crate) fn uses_context(&self, id: u32) -> bool {
        self.ctx_uses.contains_key(&id)
    }

    /// php_stream_context_set for stream `id`, which has none yet. `hold`:
    /// the context's resource.
    pub(crate) fn set_context(&mut self, id: u32, ctx: u32, hold: Option<Value>) {
        if let Some(s) = self.open.get_mut(&id).filter(|s| s.ctx.is_none()) {
            s.ctx = Some(ctx);
            s.ctx_hold = hold;
            *self.ctx_uses.entry(ctx).or_insert(0) += 1;
        }
    }

    pub(crate) fn contains_key(&self, id: &u32) -> bool {
        self.open.contains_key(id)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.open.is_empty()
    }

    pub(crate) fn ids(&self) -> Vec<u32> {
        self.open.keys().copied().collect()
    }

    /// The backing state of stream `id`.
    pub(crate) fn get(&self, id: &u32) -> Option<&StreamState> {
        self.open.get(id).map(|s| &s.state)
    }

    pub(crate) fn get_mut(&mut self, id: &u32) -> Option<&mut StreamState> {
        self.open.get_mut(id).map(|s| &mut s.state)
    }

    /// The whole record of stream `id`.
    pub(crate) fn record(&self, id: u32) -> Option<&Stream> {
        self.open.get(&id)
    }

    pub(crate) fn record_mut(&mut self, id: u32) -> Option<&mut Stream> {
        self.open.get_mut(&id)
    }

    /// The context resource a stream stands for (its own, when attached),
    /// or `id` itself (a context resource, or a stream without one).
    pub(crate) fn context_of(&self, id: u32) -> u32 {
        self.record(id).and_then(|s| s.ctx).unwrap_or(id)
    }
}

/// php_stream_readdir of a directory's snapshot.
pub(crate) fn next_entry(entries: &[Vec<u8>], pos: &mut usize, at: &mut i64) -> Option<Vec<u8>> {
    let e = entries.get(*pos).cloned();
    if e.is_some() {
        *pos += 1;
        *at += builtins::main::streams::DIRENT;
    }
    e
}

/// php_stream_seek on a directory: php_plain_files_dirstream_rewind goes back
/// to the first entry, wherever to, and leaves the position; phar_dir_seek
/// counts entries.
pub(crate) fn seek_dir(
    entries: usize,
    (pos, at): (&mut usize, &mut i64),
    phar: bool,
    offset: i64,
    whence: i32,
) -> bool {
    let offset = match whence {
        0 if offset < 0 => return false,
        1 => at.saturating_add(offset),
        2 => offset.saturating_add(entries as i64),
        _ => offset,
    };
    *pos = 0;
    if phar {
        if offset < 0 {
            return false;
        }
        *pos = entries.min(offset as usize);
        *at = *pos as i64;
    }
    true
}

/// The backing state of an open stream resource.
pub(crate) enum StreamState {
    /// Standard output, written as is.
    Stdout,
    /// Standard error — writes to the process stderr.
    Stderr,
    /// Standard input (reads return EOF for now).
    Stdin,
    /// An in-memory / preloaded-file buffer (`php://memory`, a file opened for
    /// reading): read from `pos`, writes append.
    /// `skew` is php's `stream->position` minus the buffer offset: they
    /// diverge after a failed seek (position -1) or a shrinking ftruncate,
    /// which moves only the memory stream's own offset.
    Mem {
        buf: Vec<u8>,
        pos: usize,
        skew: i64,
        /// php's `stream->eof`: set by a read that found no more data,
        /// cleared by a successful seek.
        eof: bool,
        /// The URI of a `php://temp` stream (a TEMP stream wrapping a
        /// MEMORY one); `None` for memory / wrapper-backed buffers.
        temp: Option<Vec<u8>>,
        /// php's `TEMP_STREAM_*` mode (read-only, append, read/write).
        mode: MemMode,
    },
    /// A file opened for writing: buffered, flushed to the wrapper on
    /// flush/close. `append` keeps existing content. (Non-local wrappers.)
    FileWrite { buf: Vec<u8>, url: Vec<u8> },
    /// A plain local file with a real descriptor.
    File(Box<builtins::main::streams::LocalFile>),
    /// A directory stream (`opendir`): the entries snapshot, the one to read
    /// next and php's `stream->position`.
    Dir {
        entries: Vec<Vec<u8>>,
        pos: usize,
        at: i64,
        url: Vec<u8>,
    },
    /// An OS file descriptor stream: a `proc_open` pipe's parent end or
    /// `php://stdin` (a dup of fd 0).
    Fd(builtins::main::streams::plain_wrapper::FdStream),
    /// A stream on an extension's ops (zip entries).
    Ops(Box<builtins::main::streams::ops::OpsStream>),
    /// A stream a user wrapper opened; `None` while an operation runs.
    User(Option<Box<builtins::main::streams::userspace::UserStream>>),
}

/// php://temp's memory limit: `/maxmemory:N`, else PHP_STREAM_MAX_MEM.
/// A negative one is refused when the stream is opened.
pub(crate) fn temp_max_memory(uri: &[u8]) -> i64 {
    const OPT: &[u8] = b"/maxmemory:";
    let rest = uri.get(b"php://temp".len()..).unwrap_or_default();
    match rest.split_at_checked(OPT.len()) {
        Some((o, n)) if o.eq_ignore_ascii_case(OPT) => builtins::strtol(n),
        _ => 2 * 1024 * 1024,
    }
}

impl Vm {
    /// `fgets` over any readable stream, optionally capped at `max` bytes.
    pub(crate) fn stream_gets_impl(&mut self, res: &Value, max: Option<usize>) -> Option<Vec<u8>> {
        let id = res_id(res)?;
        let rec = self.streams.record_mut(id)?;
        if rec.filters.is_some() {
            return self.gets_layered(res, id, max);
        }
        if !rec.note_mem_line_read() {
            return self.stream_gets_unlayered(res, max);
        }
        let r = self.stream_gets_unlayered(res, max);
        if let Some(rec) = self.streams.record_mut(id) {
            rec.extend_mem_line_read();
        }
        r
    }

    /// `fgets` without the filter layer.
    pub(crate) fn stream_gets_unlayered(
        &mut self,
        res: &Value,
        max: Option<usize>,
    ) -> Option<Vec<u8>> {
        let id = res_id(res)?;
        if let Some(r) = self.with_user(res, |s, vm| s.get_line(vm, max.map(|m| m + 1))) {
            return r;
        }
        match self.streams.get_mut(&id)? {
            StreamState::Mem {
                buf,
                pos,
                eof,
                temp,
                ..
            } => {
                if *pos >= buf.len() {
                    *eof = true;
                    return None;
                }
                let start = *pos;
                let nl = buf[start..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map(|i| start + i + 1);
                let mut end = nl.unwrap_or(buf.len());
                let capped = max.is_some_and(|m| start + m < end);
                if let Some(m) = max {
                    end = end.min(start + m);
                }
                // A line that runs to the end of the data (no newline) makes
                // php look for more, which sets eof.
                if nl.is_none() && !capped {
                    *eof = true;
                }
                let line = buf[start..end].to_vec();
                *pos = end;
                if temp.is_some() && *pos >= buf.len() {
                    *eof = true;
                }
                Some(line)
            }
            StreamState::File(f) => f.gets(max),
            StreamState::Ops(s) => {
                let line = s.gets(max);
                self.raise_ops_stream_diags(id);
                line
            }
            // FdStream::gets takes php's `$length` (it reads `length - 1`).
            StreamState::Fd(f) => f.gets(max.map(|m| m + 1)),
            StreamState::Stdin => self.stdin_stream()?.gets(max.map(|m| m + 1)),
            _ => None,
        }
    }

    /// Free a stream's backing state (fclose / last reference dropped):
    /// closes the descriptor (releasing flock locks) and flushes buffered
    /// wrapper writes. An extension's close may call PHP and throw.
    pub(crate) fn free_stream(&mut self, id: u32) -> Result<bool, Thrown> {
        // php_stream_free: the write chain is flushed first, the filters
        // are freed after the stream closed.
        let had_throw = self.pending_throw.is_some();
        // (read before the close: what it raises is reported on the stream)
        // (at the end of the request no builtin runs that would report it)
        let matters = stream_errors::pending()
            || self.closing_resources
            || self.streams.record(id).is_some_and(|r| {
                r.ctx.is_some() || r.filters.is_some() || matches!(r.state, StreamState::User(_))
            });
        let was = matters.then(|| {
            let (ctx, label) = self.stream_error_source(id);
            let closed = Source::Closed(Box::new(Closed { id, ctx, label }));
            std::mem::replace(&mut self.streams.source, closed)
        });
        self.close_flush_filters(id);
        let mut rec = self.streams.remove(&id);
        if self
            .streams
            .record(id + 1)
            .is_some_and(|r| r.inner_of == Some(id))
        {
            self.streams.remove(&(id + 1));
        }
        let mut flushed = true;
        if builtins::main::poll::io_poll::is_watched(id) {
            // What a user stream was written is flushed first.
            if let Some(StreamState::User(Some(s))) = rec.as_mut().map(|r| &mut r.state) {
                flushed = s.flush_written(self);
            }
            self.unwatch_stream(id);
        }
        let (state, layer, temp_name, ctx) = match rec {
            Some(r) => (Some(r.state), r.filters, r.temp_name, r.ctx),
            None => (None, None, None, None),
        };
        let write_filters = layer.as_ref().is_some_and(|l| !l.write.is_empty());
        let r = self
            .free_stream_state(state, write_filters)
            .map(|closed| closed && flushed);
        // php_stdiop_close: a temporary file goes with its stream.
        if let Some(n) = temp_name {
            builtins::main::php_open_temporary_file::remove(&n);
        }
        self.free_filters(layer);
        if let Some(ctx) = ctx {
            self.release_context(ctx);
        }
        if let Some(was) = was {
            if stream_errors::pending() {
                self.settle_stream_errors();
            }
            // (an operation still to report them reads it at its end)
            if !stream_errors::pending() {
                self.streams.source = was;
            }
        }
        if !had_throw && r.is_ok() {
            if let Some(t) = self.pending_throw.take() {
                return Err(t);
            }
        }
        r
    }

    /// php_stream_context_free: the options and the notifier of the context
    /// `id` go once neither a value nor an open stream refers to it.
    fn release_context(&mut self, id: u32) {
        if self.default_context == Some(id)
            || !self.stream_contexts.contains_key(&id)
            || self
                .resource_list
                .get(&id)
                .is_some_and(|ws| ws.iter().any(|w| w.strong_count() > 0))
            || self.streams.uses_context(id)
        {
            return;
        }
        let options = self.stream_contexts.remove(&id);
        let notifier = self.stream_notifiers.remove(&id);
        for v in options.iter().chain(&notifier) {
            self.note_drop(v);
        }
        if notifier.is_some() {
            builtins::http_fopen_wrapper::context_freed(self, id);
        }
        if self.watched_contexts.remove(&id) {
            self.filtered_streams = self.filtered_streams.saturating_sub(1);
        }
    }

    /// The context `id` was given something: its end has to be seen when
    /// that is an object.
    pub(crate) fn watch_context(&mut self, id: u32) {
        let holds = |v: Option<&Value>| match v {
            Some(Value::Array(wrappers)) => wrappers.values().any(|o| match o {
                Value::Array(o) => o.values().any(rhp_values::gc::may_hold),
                o => rhp_values::gc::may_hold(o),
            }),
            Some(v) => rhp_values::gc::may_hold(v),
            None => false,
        };
        if (holds(self.stream_contexts.get(&id)) || holds(self.stream_notifiers.get(&id)))
            && self.watched_contexts.insert(id)
        {
            self.filtered_streams += 1;
        }
    }

    /// The watchers of a closing stream unregister while its descriptor is
    /// still open. Each one's data is released before the next watcher's.
    fn unwatch_stream(&mut self, id: u32) {
        for watcher in builtins::main::poll::io_poll::stream_notify_close(id) {
            self.note_drop(&watcher);
            drop(watcher);
            let held = self.pending_throw.take();
            let thrown = self.collect_released_now().err();
            self.pending_throw = match (thrown, held) {
                (Some(t), Some(prev)) => Some(self.chain_thrown(t, prev)),
                (t, held) => t.or(held),
            };
        }
    }

    /// Close a stream's backing state; `write_filters`: it had some.
    fn free_stream_state(
        &mut self,
        state: Option<StreamState>,
        write_filters: bool,
    ) -> Result<bool, Thrown> {
        Ok(match state {
            Some(StreamState::FileWrite { buf, url }) => self
                .wrapper_for(&url)
                .and_then(|w| w.put_contents(&url, &buf))
                .is_some(),
            Some(StreamState::Ops(mut s)) => {
                if s.close_runs_code() {
                    self.filtered_streams = self.filtered_streams.saturating_sub(1);
                }
                s.close(self, write_filters)?
            }
            Some(StreamState::User(s)) => {
                self.filtered_streams = self.filtered_streams.saturating_sub(1);
                self.close_user_state(s)
            }
            Some(_) => true,
            None => false,
        })
    }

    /// Free the streams whose last resource reference has been dropped,
    /// returning the first exception a close threw.
    #[inline]
    pub(crate) fn reap_dropped_streams(&mut self) -> Result<(), Thrown> {
        if !self.dropped_streams.get() {
            return Ok(());
        }
        self.reap_streams()
    }

    #[inline(never)]
    fn reap_streams(&mut self) -> Result<(), Thrown> {
        let mut thrown = None;
        for id in rhp_values::take_dropped_streams() {
            // the resource list forgets a resource nothing holds any more
            if let Some(ws) = self.resource_list.get_mut(&id) {
                ws.retain(|w| w.strong_count() > 0);
                if ws.is_empty() {
                    self.resource_list.remove(&id);
                }
            }
            // The CLI std streams live for the whole request, unless filters
            // have to run as they close.
            if matches!(
                self.streams.get(&id),
                Some(StreamState::Stdin | StreamState::Stdout | StreamState::Stderr)
            ) && self
                .streams
                .record_mut(id)
                .is_some_and(|r| r.filters.is_none())
            {
                continue;
            }
            if self.streams.contains_key(&id) {
                if let Err(t) = self.free_stream(id) {
                    thrown.get_or_insert(t);
                }
            } else if let Some(data) = self.native_resources.remove(&id) {
                builtins::native_resource_dtor(self, data);
            } else {
                self.release_context(id);
            }
        }
        thrown.map_or(Ok(()), Err)
    }

    /// Deliver the notifications a read or write on stream `res` owes its
    /// context's notifier (progress, completed).
    pub(crate) fn deliver_stream_events(&mut self, res: &Value) {
        let Some(id) = res_id(res) else { return };
        let (events, tls) = match self.streams.get_mut(&id) {
            Some(StreamState::Fd(f)) => (f.take_events(), f.tls_callbacks_due()),
            _ => return,
        };
        if tls {
            use builtins::main::streams::plain_wrapper::FdStream;
            if let Err(e) = FdStream::run_tls_callbacks(self, res) {
                if self.pending_throw.is_none() {
                    self.pending_throw = Some(e);
                }
            }
        }
        if events.is_empty() {
            return;
        }
        if let Err(e) = builtins::http_fopen_wrapper::deliver(self, res, &events) {
            if self.pending_throw.is_none() {
                self.pending_throw = Some(e);
            }
        }
    }

    /// The builtin that runs PHP code in the frame about to be pushed at
    /// `base`, if it is a stream operation, is an operation around that
    /// code's (see [`stream_errors`]). `None`: nothing to put aside; else
    /// undone by [`Vm::leave_php`].
    #[inline]
    pub(crate) fn enter_php(&mut self, base: usize) -> Option<Box<PhpLevel>> {
        let op = self.php_level(base)?;
        Some(self.enter_php_slow(op))
    }

    /// Whether [`Vm::enter_php`] has nothing to put aside.
    #[inline]
    pub(crate) fn enters_quietly(&mut self, base: usize) -> bool {
        self.php_level(base).is_none()
    }

    /// The operation of [`Vm::enter_php`], if there is anything to do.
    #[inline]
    fn php_level(&mut self, base: usize) -> Option<Option<&'static str>> {
        let op = match self.native_calls.last() {
            Some(n) if n.caller + 1 == base && n.method_of.is_none() => {
                // (a builtin asks for each of its callbacks)
                let name = n.name;
                if !std::ptr::eq(self.streams.asked.0, name) {
                    self.streams.asked = (name, stream_errors::is_operation(name));
                }
                self.streams.asked.1.then_some(name)
            }
            _ => None,
        };
        let quiet = op.is_none()
            && !stream_errors::pending()
            && matches!(self.streams.source, Source::None)
            && self.streams.reporting.is_none();
        (!quiet).then_some(op)
    }

    #[inline(never)]
    fn enter_php_slow(&mut self, op: Option<&'static str>) -> Box<PhpLevel> {
        let source = std::mem::take(&mut self.streams.source);
        let entered = op.is_some() || stream_errors::pending();
        if entered {
            stream_errors::enter(self, op);
        }
        Box::new(PhpLevel {
            entered,
            source,
            reporting: self.streams.reporting.take(),
        })
    }

    pub(crate) fn leave_php(&mut self, level: PhpLevel) {
        if level.entered {
            stream_errors::leave();
        }
        self.streams.source = level.source;
        self.streams.reporting = level.reporting;
    }

    /// Tells the running builtin's calls apart, for [`Source::Open`].
    #[inline]
    fn call_id(&self) -> *const Value {
        self.native_calls
            .last()
            .map_or(std::ptr::null(), |n| n.args as *const Value)
    }

    /// The call with the arguments at `args` is over: another one may get
    /// the same registers.
    #[inline(always)]
    pub(crate) fn call_ends(&mut self, args: *const Value) {
        if matches!(self.streams.source, Source::Open(_, a) if a == args) {
            self.streams.source = Source::None;
        }
    }

    /// [`Vm::call_ends`] for a call without an entry of its own (the
    /// prelude's): it worked under the last one's.
    #[inline(always)]
    pub(crate) fn unframed_call_ends(&mut self) {
        if let Source::Open(_, a) = self.streams.source {
            if a == self.call_id() {
                self.streams.source = Source::None;
            }
        }
    }

    /// Stream `id` is worked on from here on: returns what was before.
    #[inline]
    pub(crate) fn work_on_stream(&mut self, id: u32) -> Source {
        // (a closing stream's record may be gone already)
        if matches!(&self.streams.source, Source::Closed(c) if c.id == id) {
            return Source::None;
        }
        let source = Source::Open(id, self.call_id());
        std::mem::replace(&mut self.streams.source, source)
    }

    /// Undo [`Vm::work_on_stream`].
    #[inline]
    pub(crate) fn done_with_stream(&mut self, was: Source) {
        if !matches!(self.streams.source, Source::Closed(_)) {
            self.streams.source = was;
        }
    }

    /// The running builtin, if it is what runs now (no PHP code it called).
    fn native_running(&self) -> Option<&crate::calls::NativeCall> {
        self.native_calls
            .last()
            .filter(|n| n.caller + 1 >= self.stack.len() && n.method_of.is_none())
    }

    /// [`Host::runs_stream_operation`].
    pub(crate) fn runs_operation(&self, fname: &str) -> bool {
        self.streams.reporting.is_none()
            && self
                .native_running()
                .is_some_and(|n| n.name == fname && stream_errors::is_operation(n.name))
    }

    /// [`Host::defers_stream_errors`]: the flush after the builtin
    /// ([`Vm::flush_stream_diags`]) reports them.
    pub(crate) fn defers_errors(&self, fname: &str) -> bool {
        stream_errors::is_operation(fname)
            && (self.runs_operation(fname)
                || self.stack.last().is_some_and(|f| f.proto.is_internal()))
    }

    /// Builtin `func`, called with `args`, is about to return: report the
    /// stream errors it collected (`php_stream_error_operation_end`). What
    /// that throws is left pending.
    #[inline]
    pub(crate) fn flush_stream_diags(&mut self, func: &'static str, args: &[Value]) {
        if self.stream_errors.get() {
            self.raise_stream_diags(func, args);
        }
    }

    #[cold]
    #[inline(never)]
    fn raise_stream_diags(&mut self, func: &'static str, args: &[Value]) {
        let n = self.native_calls.len();
        if n >= 2
            && self.native_calls[n - 2].caller == self.native_calls[n - 1].caller
            && !stream_errors::is_operation(func)
        {
            // a builtin as another one's callback: they are that one's
            return;
        }
        let framed = self.native_running().is_some_and(|n| n.name == func);
        let was = std::mem::replace(
            &mut self.streams.reporting,
            (!framed).then(|| Box::new((func, args.to_vec()))),
        );
        match &self.pending_throw {
            Some(Thrown::Exit(_)) if !self.fatal_since(&None) => self.raise_at_exit(func),
            _ => {
                if let Err(t) = stream_errors::end(self, func) {
                    self.set_pending_throw(t);
                }
            }
        }
        self.streams.reporting = was;
        self.streams.source = Source::None;
    }

    /// Report as `exit` unwinds through the operation: no PHP code runs any
    /// more, and what an error handler would get is not shown.
    fn raise_at_exit(&mut self, func: &str) {
        let exit = self.pending_throw.take();
        let handlers = std::mem::take(&mut self.error_handlers);
        let hidden = match handlers.last() {
            Some((h, mask)) if !matches!(h, Value::Null | Value::Bool(false)) => *mask,
            _ => 0,
        };
        stream_errors::end_at_exit(self, func, hidden);
        self.error_handlers = handlers;
        self.pending_throw = exit;
    }

    /// [`Host::release_object`].
    pub(crate) fn release_wrapper_object(&mut self, v: Value) {
        let Value::Object(h) = &v else { return };
        let tracked = rhp_values::gc::flags(h.borrow().id) & rhp_values::gc::TRACKED != 0;
        // (`v` and the destructor list)
        if !tracked || Rc::strong_count(h) != 2 {
            return self.note_drop(&v);
        }
        let Some(i) = self.destructibles.iter().rposition(|d| Rc::ptr_eq(d, h)) else {
            return;
        };
        let h = self.destructibles.remove(i).expect("listed");
        drop(v);
        let held = self.pending_throw.take();
        if let Err(t) = self.run_released(vec![h], false) {
            self.pending_throw = Some(t);
        }
        if let Some(prev) = held {
            // (zend_objects_destroy_object: the one before is the previous)
            self.pending_throw = Some(match self.pending_throw.take() {
                Some(t) => self.chain_thrown(t, prev),
                None => prev,
            });
        }
    }

    /// [`Host::stream_attach_context`].
    pub(crate) fn attach_context(&mut self, stream: &Value, ctx: &Value) {
        let id = res_id(ctx);
        if id == self.default_context || !self.is_stream_context(ctx) {
            return;
        }
        if let (Some(s), Some(id)) = (res_id(stream), id) {
            self.streams.set_context(s, id, Some(ctx.clone()));
        }
    }

    /// The context and the wrapper label of open stream `id`.
    fn stream_error_source(&self, id: u32) -> (Option<Value>, Option<&'static str>) {
        let named = self.id_value(id);
        let label = match self.streams.get(&id) {
            // (its state is lent out while a method runs)
            Some(StreamState::User(_)) => Some("user-space"),
            Some(_) => self
                .stream_meta(&named)
                .map(|m| m.wrapper_type)
                .filter(|w| !w.is_empty()),
            None => None,
        };
        (self.stream_context_of(&named), label)
    }

    /// [`Host::stream_error_context`]: the running builtin's `$context`
    /// argument, else the context of the stream worked on (for an operation,
    /// the one it was given), else the default one.
    pub(crate) fn error_context(&mut self) -> Option<Value> {
        self.error_source(false).0.or_else(|| {
            let id = self.default_context?;
            Some(self.listed_resource(id, "stream-context"))
        })
    }

    /// That context if it is not the default one, and the wrapper's label;
    /// one that a path argument tells only if `by_path`.
    pub(crate) fn error_source(&mut self, by_path: bool) -> (Option<Value>, Option<&'static str>) {
        let (name, args) = match (&self.streams.reporting, self.native_running()) {
            (Some(r), _) => (r.0, r.1.clone()),
            // SAFETY: see `NativeCall::args`: the entry is the running builtin's.
            (None, Some(n)) => (n.name, unsafe { &*n.args }.to_vec()),
            (None, None) => ("", Vec::new()),
        };
        if let Some(given) = self.spl_open_context().filter(|_| name.is_empty()) {
            let given = Some(given).filter(|c| self.is_stream_context(c));
            return (given, None);
        }
        let first = args.first().and_then(res_id);
        let worked_on = match &self.streams.source {
            Source::Closed(c) => Some((c.id, Some((c.ctx.clone(), c.label)))),
            Source::Open(id, call) if *call == self.call_id() => Some((*id, None)),
            // (a method of the prelude's Io\Poll\Context)
            _ if name.is_empty() => {
                builtins::main::poll::io_poll::take_casting().map(|id| (id, None))
            }
            _ => None,
        };
        let of_stream = match (first, worked_on) {
            (Some(id), Some((w, src))) if w == id || !stream_errors::is_operation(name) => {
                Some(src.unwrap_or_else(|| self.stream_error_source(w)))
            }
            (None, Some((w, src))) if !stream_errors::is_operation(name) => {
                Some(src.unwrap_or_else(|| self.stream_error_source(w)))
            }
            (Some(id), _) => Some(self.stream_error_source(id)),
            _ => None,
        };
        let label = |vm: &Vm| {
            let known = by_path.then(|| label_of_path(vm, name, &args));
            known.flatten()
        };
        let at = rhp_bytecode::signatures::function(name.as_bytes())
            .and_then(|f| f.params.iter().position(|p| p.name == "context"));
        let Some(at) = at else {
            return of_stream.unwrap_or_else(|| (None, label(self)));
        };
        let label = match of_stream {
            Some((_, label)) => label,
            None => label(self),
        };
        let given = args.get(at).map(deref);
        (given.filter(|c| self.is_stream_context(c)), label)
    }

    /// The `$ctx` of SplFileObject's `__fopen()` (ext/spl/files.php) while
    /// it runs: the opener it calls is no builtin of php's.
    fn spl_open_context(&self) -> Option<Value> {
        let top = self.stack.len().checked_sub(1)?;
        let f = &self.stack[top];
        if f.proto.name.as_bytes() != b"__fopen" || !self.is_internal_frame(top) {
            return None;
        }
        let p = f.proto.params.last()?;
        f.regs.get(p.cv as usize).map(deref)
    }

    /// `php_stream_fopen_tmpfile`: a "r+b" stream on a new temp file,
    /// removed when the stream closes.
    pub(crate) fn open_tmpfile_stream(&mut self) -> Option<Value> {
        let f = builtins::main::streams::plain_wrapper::fopen_tmpfile()?;
        let name = f.uri.clone();
        let v = self.make_stream(StreamState::File(Box::new(f)), "stream");
        if let Some(s) = res_id(&v).and_then(|id| self.streams.record_mut(id)) {
            s.temp_name = Some(name);
        }
        Some(v)
    }

    /// `php_stream_temp_cast`: a php://temp stream still in memory moves to
    /// a temp file (same data and position) so it has a descriptor.
    pub(crate) fn temp_stream_to_file(&mut self, id: u32) -> bool {
        let Some(StreamState::Mem {
            buf,
            pos,
            skew,
            temp: Some(uri),
            mode,
            ..
        }) = self.streams.get(&id)
        else {
            return false;
        };
        let pos = *pos as i64 + *skew;
        let (data, uri, mode) = (buf.clone(), uri.clone(), *mode);
        let Some(mut f) = builtins::main::streams::plain_wrapper::fopen_tmpfile() else {
            return false;
        };
        // the file stream php allocates takes a resource id
        self.next_resource_id += 1;
        f.write(&data);
        f.seek(pos, 0);
        let name = f.uri.clone();
        if let Some(s) = self.streams.record_mut(id) {
            s.state = StreamState::File(Box::new(f));
            s.temp_name = Some(name);
            s.temp_file = Some((uri, mode));
        }
        true
    }

    /// php_stream_temp_write's check before a write of `count` bytes: a
    /// php://temp stream in memory that would reach its `maxmemory` moves to
    /// a temp file (a read-only one too, which can be written from then on).
    /// False (with the warning): no file could be created.
    pub(crate) fn spill_temp_stream(&mut self, id: u32, count: usize) -> bool {
        let Some(StreamState::Mem {
            pos,
            skew,
            temp: Some(uri),
            ..
        }) = self.streams.get(&id)
        else {
            return true;
        };
        let max = temp_max_memory(uri);
        let end = (*pos as i64 + *skew).saturating_add(count as i64);
        if end < max || self.temp_stream_to_file(id) {
            return true;
        }
        let msg =
            "Unable to create temporary file, Check permissions in temporary files directory.";
        self.stream_error(StreamError::warning(
            Code::PermissionDenied,
            NO_WRAPPER,
            msg,
        ));
        false
    }

    /// Allocate a stream resource backed by `state`, returning its resource Value.
    pub(crate) fn make_stream(&mut self, state: StreamState, type_name: &'static str) -> Value {
        let id = self.next_resource_id;
        self.next_resource_id += 1;
        if matches!(&state, StreamState::Ops(s) if s.close_runs_code()) {
            self.filtered_streams += 1;
        }
        self.streams.insert(id, state);
        self.listed_resource(id, type_name)
    }

    /// A new resource value, kept in [`Vm::resource_list`].
    pub(crate) fn listed_resource(&mut self, id: u32, type_name: &'static str) -> Value {
        let r = Rc::new(rhp_values::ResourceData { id, type_name });
        if self.resource_list.len() >= 64 && self.resource_list.len().is_power_of_two() {
            self.resource_list.retain(|_, ws| {
                ws.retain(|w| w.strong_count() > 0);
                !ws.is_empty()
            });
        }
        let ws = self.resource_list.entry(id).or_default();
        ws.retain(|w| w.strong_count() > 0);
        ws.push(Rc::downgrade(&r));
        Value::Resource(r)
    }

    /// `get_resources()`: the live resources in id order. A stream context
    /// also lives while a stream uses it, and the default one always.
    pub(crate) fn live_resources(&mut self) -> Vec<Value> {
        self.reap_dropped_streams().unwrap_or_else(|t| {
            self.pending_throw.get_or_insert(t);
        });
        let mut out: std::collections::BTreeMap<u32, Value> = self
            .resource_list
            .iter()
            .filter_map(|(&id, ws)| {
                ws.iter()
                    .find_map(|w| w.upgrade())
                    .map(|r| (id, Value::Resource(r)))
            })
            .collect();
        // The memory stream in a php://temp or data: one: allocated right
        // after it, and not to be closed by itself (php_stream_encloses).
        for id in self.streams.ids() {
            let inner = id + 1;
            if out.contains_key(&inner)
                || !matches!(
                    self.streams.get(&id),
                    Some(StreamState::Mem { temp: Some(_), .. })
                )
            {
                continue;
            }
            let state = StreamState::Mem {
                buf: Vec::new(),
                pos: 0,
                skew: 0,
                eof: false,
                temp: None,
                mode: MemMode::ReadWrite,
            };
            self.streams.insert(inner, state);
            if let Some(r) = self.streams.record_mut(inner) {
                r.no_fclose = true;
                r.inner_of = Some(id);
            }
            out.insert(inner, self.listed_resource(inner, "stream"));
        }
        let held: Vec<u32> = self
            .stream_contexts
            .keys()
            .copied()
            .filter(|id| Some(*id) == self.default_context || self.streams.uses_context(*id))
            .collect();
        for id in held {
            out.entry(id).or_insert_with(|| {
                Value::Resource(Rc::new(rhp_values::ResourceData {
                    id,
                    type_name: "stream-context",
                }))
            });
        }
        out.into_values().collect()
    }

    /// A wrapper's own opener (`zip://`), given the call's stream context
    /// (null: the default one). `None` when the wrapper has none.
    pub(crate) fn open_wrapper_stream(
        &mut self,
        path: &[u8],
        mode: &[u8],
        ctx: &Value,
    ) -> Option<Option<Value>> {
        let w = self.wrapper_for(path)?.clone();
        if !w.has_stream_opener() {
            return None;
        }
        let ctx = match ctx {
            Value::Resource(_) => ctx.clone(),
            Value::Bool(_) => Value::Null, // `NO_CONTEXT`
            _ => self.default_stream_context(),
        };
        let mut diags = Vec::new();
        let opened = match w.open_stream(self, path, mode, &ctx, &mut diags) {
            Ok(opened) => opened?,
            Err(t) => {
                self.set_pending_throw(t);
                None
            }
        };
        self.raise_ops_diags(diags);
        Some(opened.map(|mut s| {
            s.opened_for_append();
            self.make_stream(StreamState::Ops(Box::new(s)), "stream")
        }))
    }

    /// Report what an ops stream's last operation raised, under the running
    /// builtin.
    pub(crate) fn raise_ops_stream_diags(&mut self, id: u32) {
        if let Some(StreamState::Ops(s)) = self.streams.get_mut(&id) {
            let diags = s.take_diags();
            self.raise_ops_diags(diags);
        }
    }

    fn raise_ops_diags(&mut self, diags: Vec<(i64, String)>) {
        for (level, msg) in diags {
            stream_errors::push_kind(
                stream_errors::Kind::Docref,
                level,
                rhp_values::text::bytes(&msg).into_owned(),
            );
        }
        if stream_errors::pending() {
            self.settle_stream_errors();
        }
    }

    /// Raise a stream error from the running function; what its report
    /// throws is left pending.
    pub(crate) fn stream_error(&mut self, e: StreamError) {
        stream_errors::push(e);
        self.settle_stream_errors();
    }

    fn settle_stream_errors(&mut self) {
        let func = self.docref_function();
        if let Err(t) = stream_errors::settle(self, &func) {
            self.set_pending_throw(t);
        }
    }

    /// The stream wrapper for a URL's scheme (default `file://`).
    pub(crate) fn wrapper_for(&self, url: &[u8]) -> Option<&Rc<dyn builtins::StreamWrapper>> {
        let (scheme, _) = builtins::main::streams::split_scheme(url);
        self.wrappers.get(scheme)
    }

    /// php_stream_url_wrap_php's end for a descriptor it dup()ed
    /// (`php://stdin`, `php://fd/3`): a socket becomes a socket stream
    /// (php_stream_sock_open_from_socket), the rest a STDIO one.
    pub(crate) fn php_fd_stream(
        &mut self,
        fd: std::os::fd::OwnedFd,
        uri: &[u8],
        mode: &[u8],
    ) -> Value {
        use builtins::main::streams::plain_wrapper::{FdStream, SockInfo};
        use std::os::fd::AsRawFd;
        let socket = builtins::main::streams::sys_fstat(fd.as_raw_fd())
            .is_some_and(|s| s.mode & 0o170000 == 0o140000);
        let stream = if socket {
            let ini = builtins::Host::ini_get(self, b"default_socket_timeout");
            let timeout = builtins::c_atol(&ini.unwrap_or_default());
            let mut info = SockInfo::new("tcp_socket", (timeout >= 0).then_some((timeout, 0)));
            info.wrapper = Some("PHP");
            info.uri = Some(uri.to_vec());
            FdStream::new_socket(fd, info)
        } else {
            FdStream::new(fd)
        };
        let v = self.make_stream(StreamState::Fd(stream), "stream");
        if let Some(s) = res_id(&v).and_then(|id| self.streams.record_mut(id)) {
            s.fd_name = Some((uri.to_vec(), mode.to_vec()));
        }
        v
    }

    /// The stream of `STDIN`, `STDOUT` or `STDERR`: `state`, or a socket
    /// stream where the script's descriptor `fd` is a socket.
    pub(crate) fn std_stream(
        &mut self,
        state: StreamState,
        fd: std::os::fd::RawFd,
        uri: &[u8],
        mode: &[u8],
    ) -> Value {
        let socket = self.sapi.sapi.owns_std_fds()
            && builtins::main::streams::sys_fstat(fd)
                .is_some_and(|s| s.mode & 0o170000 == 0o140000);
        if socket {
            if let Some(dup) = builtins::main::streams::plain_wrapper::dup_raw(fd) {
                return self.php_fd_stream(dup, uri, mode);
            }
        }
        self.make_stream(state, "stream")
    }

    /// `fclose()` of `STDIN`, `STDOUT` or `STDERR` closes the descriptor
    /// (php_stdiop_close), where it is the script's.
    pub(crate) fn close_std_fd(&mut self, fd: std::os::fd::RawFd) {
        if fd == 0 {
            self.stdin_reader = None;
        }
        if self.sapi.sapi.owns_std_fds() {
            use std::io::Write;
            let _ = std::io::stdout().flush();
            // SAFETY: one of the three standard descriptors, which the
            // script closes for good; everything that uses them goes through
            // write(2) and dup(2), which report EBADF.
            unsafe { libc::close(fd) };
        }
    }

    /// The `STDIN` reader (a dup of fd 0), created on first use.
    pub(crate) fn stdin_stream(
        &mut self,
    ) -> Option<&mut builtins::main::streams::plain_wrapper::FdStream> {
        if self.stdin_reader.is_none() {
            let fd = builtins::main::streams::plain_wrapper::dup_raw(0)?;
            self.stdin_reader = Some(builtins::main::streams::plain_wrapper::FdStream::new(fd));
        }
        self.stdin_reader.as_mut()
    }
}

/// The resource id of a (possibly referenced) resource value.
pub(crate) fn res_id(v: &Value) -> Option<u32> {
    match deref(v) {
        Value::Resource(r) => Some(r.id),
        _ => None,
    }
}
