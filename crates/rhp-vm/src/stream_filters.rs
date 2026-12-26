//! Stream filter chains: php's read buffer and the filtered read / write
//! paths of main/streams/streams.c (`_php_stream_fill_read_buffer`,
//! `_php_stream_read`, `_php_stream_get_line`, `_php_stream_write_filtered`,
//! `_php_stream_flush`, `_php_stream_seek`) and filter.c's append / flush /
//! remove. A stream gets a [`FilterLayer`] when its first filter is added
//! and keeps it; streams without one take the unfiltered paths unchanged.

use rhp_builtins as builtins;
use rhp_builtins::main::streams::filter::{
    filter_warning, Brigade, Filter, FilterOps, Seekable, Status, PHP_STREAM_FILTER_READ,
    PHP_STREAM_FILTER_WRITE, PSFS_FLAG_FLUSH_CLOSE, PSFS_FLAG_FLUSH_INC, PSFS_FLAG_NORMAL,
};
use rhp_builtins::main::streams::stream_errors::{Code, StreamError, NO_WRAPPER, OF_STREAM};
use rhp_values::ops::deref;
use rhp_values::text::lossless;
use rhp_values::{mem, ArrayKey, Thrown, Value};

use crate::streams::{res_id, StreamState};
use crate::Vm;

const SEEK_SET: i32 = 0;
const SEEK_CUR: i32 = 1;
const SEEK_END: i32 = 2;

/// php's `chunk_size`.
const CHUNK: usize = 8192;

/// A filter's `stream filter` resource: which stream it is on.
struct FilterRes {
    stream: u32,
    /// On the write chain.
    write: bool,
}

/// The filters of a stream and the php state they work with.
#[derive(Default)]
pub(crate) struct FilterLayer {
    pub(crate) read: Vec<Filter>,
    pub(crate) write: Vec<Filter>,
    /// php's read buffer: `buf[pos..]` is unread.
    buf: Vec<u8>,
    pos: usize,
    /// php's `stream->eof`.
    eof: bool,
    /// php's `stream->position`.
    position: i64,
    /// php's `stream->fatal_error`: a read filter failed.
    fatal: bool,
    /// php's PHP_STREAM_FLAG_NO_READ_FILTER_REMOVE and
    /// PHP_STREAM_FLAG_NO_WRITE_FILTER_REMOVE: the chain is being run.
    no_remove_read: bool,
    no_remove_write: bool,
    /// The last [`Filter::id`] given out.
    last_id: u32,
}

/// php's `max_filter_count_default`.
const MAX_FILTER_COUNT: usize = 16;

/// Which filters of a chain a run goes through.
#[derive(Clone, Copy, PartialEq)]
enum Run {
    /// All, the first one counting what it consumed.
    All,
    /// This one and those after it.
    From(u32),
    /// Only this one.
    One(u32),
}

/// Stands in for a filter that is running. Only an error handler can come
/// to it: data passes unchanged.
struct Busy(&'static str);

impl FilterOps for Busy {
    fn filter(
        &mut self,
        _: &mut dyn builtins::Host,
        _: &Value,
        inb: &Brigade,
        outb: &Brigade,
        consumed: Option<&mut usize>,
        _: i32,
    ) -> Status {
        if let Some(c) = consumed {
            *c += inb.len_bytes();
        }
        for b in inb.take_all() {
            outb.append(&b);
        }
        Status::PassOn
    }

    fn label(&self) -> &'static str {
        self.0
    }
}

fn seek_rules(
    chain: &[Filter],
    write: bool,
) -> impl Iterator<Item = (&'static str, Seekable)> + '_ {
    chain.iter().map(move |f| {
        let rule = if write {
            f.write_seekable
        } else {
            f.read_seekable
        };
        (f.ops.label(), rule)
    })
}

impl FilterLayer {
    fn avail(&self) -> usize {
        self.buf.len() - self.pos
    }

    fn take(&mut self, n: usize) -> Vec<u8> {
        let n = n.min(self.avail());
        let out = self.buf[self.pos..self.pos + n].to_vec();
        self.pos += n;
        if self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        }
        out
    }

    fn no_remove(&mut self, write: bool) -> &mut bool {
        if write {
            &mut self.no_remove_write
        } else {
            &mut self.no_remove_read
        }
    }

    fn chain(&mut self, write: bool) -> &mut Vec<Filter> {
        if write {
            &mut self.write
        } else {
            &mut self.read
        }
    }

    fn find(&mut self, write: bool, filter: u32) -> Option<usize> {
        self.chain(write).iter().position(|f| f.id == filter)
    }

    /// `php_stream_are_filters_seekable`: the warning about the first filter
    /// of a chain that forbids the seek.
    fn seek_refusal(&self, write: bool, to_start: bool) -> Option<String> {
        let chain = if write { &self.write } else { &self.read };
        let mut rules = seek_rules(chain, write);
        rules.find_map(|(label, rule)| match rule {
            Seekable::Never => Some(format!("Stream filter {label} is never seekable")),
            Seekable::Start if !to_start => Some(format!(
                "Stream filter {label} is seekable only to start position"
            )),
            _ => None,
        })
    }

    fn push_data(&mut self, data: &[u8]) {
        if self.pos > 0 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        self.buf.extend_from_slice(data);
    }

    fn clear_buf(&mut self) {
        self.buf.clear();
        self.pos = 0;
    }
}

impl Vm {
    fn layer(&self, id: u32) -> Option<&FilterLayer> {
        self.streams.record(id)?.filters.as_deref()
    }

    /// php_stream_is_filtered: a read or write filter is attached.
    pub(crate) fn has_filters(&self, id: u32) -> bool {
        self.layer(id)
            .is_some_and(|l| !l.read.is_empty() || !l.write.is_empty())
    }

    /// Whether the stream's write (or read) chain has a filter.
    pub(crate) fn has_filters_on(&self, id: u32, write: bool) -> bool {
        self.layer(id)
            .is_some_and(|l| !if write { &l.write } else { &l.read }.is_empty())
    }

    /// Whether `res` is a user wrapper's stream with a filter layer.
    pub(crate) fn user_layered(&self, res: &Value) -> bool {
        res_id(res).is_some_and(|id| {
            self.layer(id).is_some() && matches!(self.streams.get(&id), Some(StreamState::User(_)))
        })
    }

    /// What the layer says of the stream's end, if it can tell.
    pub(crate) fn layer_eof(&self, res: &Value) -> Option<bool> {
        let id = res_id(res)?;
        let l = self.layer(id)?;
        if l.avail() > 0 || (l.read.is_empty() && self.raw_unread(id) > 0) {
            Some(false)
        } else {
            l.eof.then_some(true)
        }
    }

    /// The unread bytes in the filter layer's buffer, if it holds any.
    pub(crate) fn layer_unread(&self, id: u32) -> Option<i64> {
        let n = self.layer(id)?.avail();
        (n > 0).then_some(n as i64)
    }

    /// php's `stream->chunk_size` (`stream_set_chunk_size`).
    fn chunk_size(&mut self, id: u32) -> usize {
        // (a temp stream passes the option on to its inner stream)
        if let Some(StreamState::Mem { temp: Some(_), .. }) = self.streams.get(&id) {
            return CHUNK;
        }
        if let Some(StreamState::User(Some(s))) = self.streams.get(&id) {
            return s.chunk_size.max(1);
        }
        builtins::stream_chunk_size(self, id)
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(CHUNK)
    }

    fn layer_mut(&mut self, id: u32) -> Option<&mut FilterLayer> {
        self.streams.record_mut(id)?.filters.as_deref_mut()
    }

    /// The stream's resource as a filter sees it: null once its last
    /// reference is gone (the stream is being destroyed).
    fn filter_stream_value(&self, id: u32) -> Value {
        if self.closing_resources {
            return Value::Null;
        }
        self.resource_list
            .get(&id)
            .and_then(|ws| ws.iter().find_map(|w| w.upgrade()))
            .map_or(Value::Null, Value::Resource)
    }

    /// The name php's docref messages use for the running function.
    pub(crate) fn docref_function(&self) -> String {
        let top = self.stack.len().saturating_sub(1);
        // (One below a running function is waiting for a callback.)
        if let Some(n) = self.native_calls.last().filter(|n| n.caller >= top) {
            return match self.prelude_method(n.caller) {
                Some(m) => m,
                None => n.name.to_string(),
            };
        }
        if let Some(k) = self.include_docref {
            if self.pending_throw.is_none() {
                return k.to_string();
            }
        }
        let f = self.stack.len().saturating_sub(1);
        if let Some(m) = self.prelude_method(f) {
            return m;
        }
        match self.stack.get(f) {
            Some(fr) if !fr.proto.name.as_bytes().is_empty() && f > 0 => {
                lossless(fr.proto.name.as_bytes()).into_owned()
            }
            _ => "main".to_string(),
        }
    }

    /// The method the program called whose prelude code reached frame `f`:
    /// in php that is the running function.
    pub(crate) fn prelude_method(&self, f: usize) -> Option<String> {
        let mut f = f;
        self.stack.get(f)?;
        if !self.is_internal_frame(f) {
            return None;
        }
        while f > 0 && self.is_internal_frame(f - 1) {
            f -= 1;
        }
        let fr = &self.stack[f];
        let cls = fr.defining_class?;
        let class = self.class(cls).name.as_bytes();
        // (`XMLReader::__open()` is `open()` on an instance.)
        let method = self.public_method_name(cls, fr.proto.name.as_bytes());
        let name = [class, b"::", method].concat();
        Some(lossless(&name).into_owned())
    }

    /// Run a stream's write (else read) chain on `inb`: php's loop that stops
    /// at the first filter not passing data on. `flags` go to the first
    /// filter and the rest. Returns its status and, on PSFS_PASS_ON, the
    /// chain's output.
    ///
    /// The chain stays on the stream meanwhile: a filter may use the stream,
    /// and add filters, which take part when they come after it.
    fn run_chain(
        &mut self,
        id: u32,
        write: bool,
        run: Run,
        inb: Brigade,
        (flags_first, flags_rest): (i32, i32),
        mut consumed: Option<&mut usize>,
    ) -> (Status, Brigade) {
        let stream = self.filter_stream_value(id);
        let mut inb = inb;
        let mut status = Status::ErrFatal;
        let Some(layer) = self.layer_mut(id) else {
            return (status, inb);
        };
        let mut next = match run {
            Run::All => layer.chain(write).first().map(|f| f.id),
            Run::From(f) | Run::One(f) => Some(f),
        };
        let orig = std::mem::replace(layer.no_remove(write), true);
        let mut flags = flags_first;
        while let Some(filter) = next {
            let outb = Brigade::new();
            let c = consumed.take();
            let ran = self.with_filter(id, write, filter, |ops, vm| {
                ops.filter(vm, &stream, &inb, &outb, c, flags)
            });
            let Some(ran) = ran else { break };
            status = ran;
            if status != Status::PassOn {
                break;
            }
            inb = outb;
            flags = flags_rest;
            next = self.filter_after(id, write, filter);
            if matches!(run, Run::One(_)) {
                break;
            }
        }
        if let Some(l) = self.layer_mut(id) {
            *l.no_remove(write) = orig;
        }
        (status, inb)
    }

    /// Call filter `filter` of a chain, which stays on its stream: `None` if
    /// it is not there.
    fn with_filter<R>(
        &mut self,
        id: u32,
        write: bool,
        filter: u32,
        f: impl FnOnce(&mut dyn FilterOps, &mut Vm) -> R,
    ) -> Option<R> {
        let layer = self.layer_mut(id)?;
        let at = layer.find(write, filter)?;
        let slot = &mut layer.chain(write)[at].ops;
        let other = slot.shared();
        let shared = other.is_some();
        let stand_in = other.unwrap_or_else(|| Box::new(Busy(slot.label())));
        let mut ops = std::mem::replace(slot, stand_in);
        let r = f(&mut *ops, self);
        if !shared {
            let slot = self.layer_mut(id).and_then(|l| {
                let at = l.find(write, filter)?;
                Some(&mut l.chain(write)[at].ops)
            });
            match slot {
                Some(slot) => *slot = ops,
                // An error handler closed the stream.
                None => ops.dtor(self),
            }
        }
        Some(r)
    }

    /// `filter->next`.
    fn filter_after(&mut self, id: u32, write: bool, filter: u32) -> Option<u32> {
        let l = self.layer_mut(id)?;
        let at = l.find(write, filter)?;
        l.chain(write).get(at + 1).map(|f| f.id)
    }

    /// `php_stream_filters_seek` on the write (else read) chain. False after
    /// the warning about a filter that could not follow.
    fn filters_seek(
        &mut self,
        id: u32,
        write: bool,
        to_start: bool,
        offset: i64,
        whence: i32,
    ) -> bool {
        let asks = |rule| rule == Seekable::Check || (rule == Seekable::Start && to_start);
        let Some(l) = self.layer_mut(id) else {
            return true;
        };
        // Most chains have no filter to ask.
        if !seek_rules(l.chain(write), write).any(|(_, rule)| asks(rule)) {
            return true;
        }
        let orig = std::mem::replace(l.no_remove(write), true);
        let mut next = l.chain(write).first().map(|f| f.id);
        let stream = self.filter_stream_value(id);
        let chain_type = if write {
            PHP_STREAM_FILTER_WRITE
        } else {
            PHP_STREAM_FILTER_READ
        };
        let mut ok = true;
        while let Some(filter) = next {
            let rule = self.layer_mut(id).and_then(|l| {
                let at = l.find(write, filter)?;
                seek_rules(l.chain(write), write).nth(at)
            });
            let Some((label, rule)) = rule else { break };
            if asks(rule)
                && self.with_filter(id, write, filter, |ops, vm| {
                    ops.seek(vm, &stream, offset, whence, chain_type)
                }) == Some(false)
            {
                let msg = format!("Stream filter seeking for {label} failed");
                filter_warning(self, builtins::E_WARNING, &msg);
                ok = false;
                break;
            }
            next = self.filter_after(id, write, filter);
        }
        if let Some(l) = self.layer_mut(id) {
            *l.no_remove(write) = orig;
        }
        ok
    }

    /// `php_stream_filters_seek_all`.
    fn filters_seek_all(&mut self, id: u32, to_start: bool, offset: i64, whence: i32) -> bool {
        let ok = self.filters_seek(id, true, to_start, offset, whence)
            && self.filters_seek(id, false, to_start, offset, whence);
        self.streams.seek_refused = !ok;
        ok
    }

    /// Whether the backing stream has a seek op and no
    /// PHP_STREAM_FLAG_NO_SEEK.
    fn raw_can_seek(&self, id: u32) -> bool {
        match self.streams.get(&id) {
            Some(StreamState::Fd(f)) => f.is_seekable(),
            Some(StreamState::File(f)) => f.is_seekable(),
            Some(StreamState::Ops(s)) => s.seekable(),
            Some(StreamState::User(Some(s))) => !s.no_seek,
            Some(StreamState::Stdin) => self.stdin_reader.as_ref().is_none_or(|f| f.is_seekable()),
            Some(StreamState::Stdout | StreamState::Stderr) => false,
            _ => true,
        }
    }

    /// The bytes the backing stream has read ahead itself.
    fn raw_unread(&self, id: u32) -> usize {
        match self.streams.get(&id) {
            Some(StreamState::File(f)) => f.unread(),
            Some(StreamState::Fd(f)) => f.unread(),
            Some(StreamState::Ops(s)) => s.unread(),
            Some(StreamState::User(Some(s))) => s.unread(),
            Some(StreamState::Stdin) => self.stdin_reader.as_ref().map_or(0, |f| f.unread()),
            _ => 0,
        }
    }

    /// `php_stream_write_buffer`'s first step: written data goes to php's
    /// position, so what was read ahead is dropped.
    fn drop_read_ahead(&mut self, res: &Value, id: u32) {
        if !self.raw_can_seek(id) {
            return;
        }
        let Some(l) = self.layer_mut(id).filter(|l| l.avail() > 0) else {
            return;
        };
        l.clear_buf();
        let pos = l.position;
        self.stream_seek_unfiltered(res, pos, SEEK_SET);
        // Memory and temp streams set stream->eof in their seek op, the
        // others leave that to php_stream_seek.
        if matches!(self.streams.get(&id), Some(StreamState::Mem { .. })) {
            let eof = self.raw_eof(id);
            if let Some(l) = self.layer_mut(id) {
                l.eof = eof;
            }
        }
    }

    /// php's `stream->eof` of the backing stream after a read.
    fn raw_eof(&self, id: u32) -> bool {
        match self.streams.get(&id) {
            Some(StreamState::Mem { eof, .. }) => *eof,
            Some(StreamState::File(f)) => f.eof(),
            Some(StreamState::Fd(f)) => f.eof_flag(),
            Some(StreamState::Ops(s)) => s.eof(),
            Some(StreamState::User(Some(s))) => s.eof,
            Some(StreamState::Stdin) => self.stdin_reader.as_ref().is_some_and(|f| f.eof_flag()),
            _ => true,
        }
    }

    /// The backing stream's read op: one read of up to `n` bytes, setting
    /// its eof as php's ops do. `None` when the read failed.
    fn raw_read(&mut self, id: u32, n: usize) -> Option<Vec<u8>> {
        if let Some(StreamState::User(_)) = self.streams.get(&id) {
            let res = self.id_value(id);
            return self.with_user(&res, |s, vm| s.raw_read(vm, n))?;
        }
        let plain_memory = self
            .streams
            .record(id)
            .is_some_and(|r| r.data_url.is_none() && r.origin.is_none());
        match self.streams.get_mut(&id)? {
            StreamState::Mem {
                buf,
                pos,
                eof,
                temp,
                ..
            } => {
                let avail = buf.len().saturating_sub(*pos);
                if plain_memory && temp.is_none() {
                    // php_stream_memory_read: eof when reading at the end.
                    if avail == 0 {
                        *eof = true;
                        return Some(Vec::new());
                    }
                } else if avail <= n {
                    // a temp stream reads its memory stream to the end
                    if avail < n || avail == 0 {
                        *eof = true;
                    }
                }
                let take = avail.min(n);
                // (fseek may have gone past the end)
                let out = buf.get(*pos..*pos + take).unwrap_or_default().to_vec();
                *pos += take;
                Some(out)
            }
            StreamState::File(f) => {
                let r = f.read_once(n);
                // It reads a full chunk; php only `n` bytes, which is where
                // the descriptor stays.
                if f.unread() > 0 {
                    let at = f.tell();
                    let ahead = f.take_buffered();
                    if !f.seek(at, SEEK_SET) {
                        f.push_back(&ahead);
                    }
                }
                r
            }
            StreamState::Fd(f) => f.read(n),
            StreamState::Ops(s) => {
                let r = s.read(n);
                self.raise_ops_stream_diags(id);
                r
            }
            StreamState::Stdin => self.stdin_stream()?.read(n),
            _ => Some(Vec::new()),
        }
    }

    /// feof() asks a user wrapper (PHP_STREAM_OPTION_CHECK_LIVENESS), whose
    /// answer stays on the stream as its eof.
    fn sync_user_eof(&mut self, id: u32) {
        let eof = matches!(self.streams.get(&id), Some(StreamState::User(Some(s))) if s.eof);
        if let Some(l) = self.layer_mut(id).filter(|_| eof) {
            l.eof = true;
        }
    }

    /// A seek succeeded: `stream->eof` and `stream->fatal_error` are reset.
    fn clear_eof(&mut self, id: u32) {
        if let Some(StreamState::User(Some(s))) = self.streams.get_mut(&id) {
            s.eof = false;
        }
        if let Some(l) = self.layer_mut(id) {
            l.eof = false;
            l.fatal = false;
        }
    }

    /// `_php_stream_fill_read_buffer` with read filters.
    fn fill_filtered(&mut self, id: u32, size: usize) -> bool {
        self.sync_user_eof(id);
        let chunk = self.chunk_size(id);
        let to_read_now = size.min(chunk);
        loop {
            let Some(l) = self.layer(id) else {
                return false;
            };
            if l.eof || l.avail() >= to_read_now {
                break;
            }
            let avail = l.avail();
            let just = self.raw_read(id, chunk);
            let raw_eof = self.raw_eof(id);
            let Some(l) = self.layer_mut(id) else {
                return false;
            };
            if raw_eof {
                l.eof = true;
            }
            let eof = l.eof;
            let inb = Brigade::new();
            let got = just.as_ref().map_or(0, |d| d.len());
            let flags = match just {
                None if avail == 0 => return false,
                Some(d) if !d.is_empty() => {
                    inb.append_data(d);
                    if eof {
                        PSFS_FLAG_FLUSH_CLOSE
                    } else {
                        PSFS_FLAG_NORMAL
                    }
                }
                _ if eof => PSFS_FLAG_FLUSH_CLOSE,
                _ => PSFS_FLAG_FLUSH_INC,
            };
            let (status, out) = self.run_chain(id, false, Run::All, inb, (flags, flags), None);
            match status {
                Status::PassOn => {
                    let Some(l) = self.layer_mut(id) else {
                        return false;
                    };
                    for b in out.take_all() {
                        l.push_data(&b.borrow().buf);
                    }
                }
                Status::FeedMe | Status::Other => {}
                Status::ErrFatal => {
                    if let Some(l) = self.layer_mut(id) {
                        l.eof = true;
                        l.fatal = true;
                    }
                    return false;
                }
            }
            if got == 0 {
                break;
            }
        }
        true
    }

    /// Whether `_php_stream_read` keeps reading after a short read (plain
    /// files, memory and temp streams).
    fn greedy(&self, id: u32) -> bool {
        let rec = self.streams.record(id);
        match self.streams.get(&id) {
            Some(StreamState::File(_)) => true,
            Some(StreamState::Mem { .. }) => {
                rec.is_some_and(|r| r.data_url.is_none() && r.origin.is_none())
            }
            _ => false,
        }
    }

    /// `_php_stream_read` on a stream with a filter layer.
    fn read_layered(&mut self, res: &Value, id: u32, size: usize) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let greedy = self.greedy(id);
        loop {
            let l = self.layer_mut(id)?;
            let more = l.take(size - out.len());
            out.extend_from_slice(&more);
            if out.len() == size {
                break;
            }
            let filtered = !self.layer(id)?.read.is_empty();
            let got = if !filtered {
                let read = self.stream_read_unfiltered(res, (size - out.len()) as i64);
                // A temp stream's read op copies its inner stream's eof.
                if let Some(StreamState::Mem {
                    temp: Some(_), eof, ..
                }) = self.streams.get(&id)
                {
                    let eof = *eof;
                    self.layer_mut(id)?.eof = eof;
                }
                match read {
                    Some(d) => {
                        let n = d.len();
                        out.extend_from_slice(&d);
                        n
                    }
                    None if out.is_empty() => return None,
                    None => 0,
                }
            } else {
                if !self.fill_filtered(id, size - out.len()) {
                    if out.is_empty() {
                        return None;
                    }
                    break;
                }
                let l = self.layer_mut(id)?;
                let n = l.avail().min(size - out.len());
                if !mem::grow_buffer(&mut out, n) {
                    break;
                }
                let more = l.take(n);
                out.extend_from_slice(&more);
                more.len()
            };
            if got == 0 || !greedy {
                break;
            }
        }
        if let Some(l) = self.layer_mut(id) {
            l.position += out.len() as i64;
        }
        Some(out)
    }

    /// `_php_stream_copy_to_mem` (everything) on a layered stream.
    fn read_all_layered(&mut self, res: &Value, id: u32) -> Option<Vec<u8>> {
        let size = match self.streams.get(&id) {
            Some(StreamState::Mem { buf, .. }) => buf.len() as i64,
            Some(StreamState::File(f)) => f.stat().map_or(0, |s| s.size as i64),
            Some(StreamState::User(_)) => self
                .with_user_free(res, |s, vm| s.stat(vm))
                .flatten()
                .map_or(0, |s| s.size as i64),
            _ => 0,
        };
        let position = self.layer(id).map_or(0, |l| l.position);
        let mut buflen = if size > 0 {
            (size - position).max(0) as usize + CHUNK
        } else {
            CHUNK
        };
        let mut out = Vec::new();
        loop {
            match self.read_layered(res, id, buflen - out.len()) {
                Some(d) if out.is_empty() && !d.is_empty() => out = d,
                Some(d) if !d.is_empty() && mem::grow_buffer(&mut out, d.len()) => {
                    out.extend_from_slice(&d)
                }
                // a failed first read is an error (include fails)
                None if out.is_empty() => return None,
                _ => break,
            }
            if out.len() + CHUNK / 4 >= buflen {
                buflen += CHUNK;
            }
        }
        Some(out)
    }

    pub(crate) fn stream_read_filtered(&mut self, res: &Value, len: i64) -> Option<Vec<u8>> {
        let id = res_id(res)?;
        if self.layer(id).is_none() {
            return self.stream_read_unfiltered(res, len);
        }
        if len < 0 {
            Some(self.read_all_layered(res, id).unwrap_or_default())
        } else {
            self.read_layered(res, id, len as usize)
        }
    }

    /// `_php_stream_get_line` on a layered stream (`max`: at most this many
    /// bytes).
    pub(crate) fn gets_layered(
        &mut self,
        res: &Value,
        id: u32,
        max: Option<usize>,
    ) -> Option<Vec<u8>> {
        self.sync_user_eof(id);
        let l = self.layer(id)?;
        let memory = matches!(self.streams.get(&id), Some(StreamState::Mem { .. }));
        if l.read.is_empty() && l.avail() == 0 && !memory {
            if l.eof {
                return None;
            }
            let r = self.stream_gets_unlayered(res, max);
            if let (Some(l), Some(d)) = (self.layer_mut(id), &r) {
                l.position += d.len() as i64;
            }
            return r;
        }
        let mut out = Vec::new();
        loop {
            let l = self.layer(id)?;
            let avail = l.avail();
            if avail > 0 {
                let room = max.map_or(usize::MAX, |m| m - out.len());
                let l = self.layer_mut(id)?;
                let window = &l.buf[l.pos..l.pos + avail.min(room)];
                let (n, done) = match window.iter().position(|&c| c == b'\n') {
                    Some(i) => (i + 1, true),
                    None => (window.len(), false),
                };
                if !mem::grow_buffer(&mut out, n) {
                    break;
                }
                let part = l.take(n);
                l.position += part.len() as i64;
                out.extend_from_slice(&part);
                if done || max.is_some_and(|m| out.len() >= m) {
                    break;
                }
            } else if l.eof || mem::has_oom() {
                break;
            } else {
                if l.read.is_empty() && memory {
                    // A line read buffers a memory stream, too.
                    let chunk = self.chunk_size(id);
                    let more = self.raw_read(id, chunk).unwrap_or_default();
                    let eof = self.raw_eof(id);
                    let l = self.layer_mut(id)?;
                    l.eof = eof;
                    if more.is_empty() {
                        break;
                    }
                    l.push_data(&more);
                    continue;
                }
                if l.read.is_empty() {
                    let more = self.stream_gets_unlayered(res, max.map(|m| m - out.len()));
                    if let (Some(d), Some(l)) = (more, self.layer_mut(id)) {
                        l.position += d.len() as i64;
                        out.extend_from_slice(&d);
                    }
                    break;
                }
                let chunk = self.chunk_size(id);
                let toread = max.map_or(chunk, |m| (m - out.len()).min(chunk));
                // a fatal filter error loses the line read so far
                if !self.fill_filtered(id, toread) && self.layer(id)?.fatal {
                    return None;
                }
                if self.layer(id)?.avail() == 0 {
                    break;
                }
            }
        }
        if out.is_empty() {
            return None;
        }
        Some(out)
    }

    /// Whether reads of stream `id` go through its layer (read filters, or
    /// data left in php's buffer).
    pub(crate) fn layer_reads(&self, id: u32) -> bool {
        self.layer(id)
            .is_some_and(|l| !l.read.is_empty() || l.avail() > 0)
    }

    /// `php_stream_get_record` on a layered stream: `None` is false.
    pub(crate) fn get_record_layered(
        &mut self,
        id: u32,
        maxlen: usize,
        delim: &[u8],
    ) -> Option<Vec<u8>> {
        if maxlen == 0 {
            return None;
        }
        let search = |l: &FilterLayer, skip: usize| -> Option<usize> {
            let seek = l.avail().min(maxlen);
            if delim.is_empty() || seek <= skip {
                return None;
            }
            let hay = &l.buf[l.pos + skip..l.pos + seek];
            hay.windows(delim.len())
                .position(|w| w == delim)
                .map(|i| i + skip)
        };
        let mut found = search(self.layer(id)?, 0);
        let mut buffered = self.layer(id)?.avail();
        while found.is_none() && buffered < maxlen {
            let to_read_now = (maxlen - buffered).min(self.chunk_size(id));
            if self.layer(id)?.read.is_empty() {
                break;
            }
            if !self.fill_filtered(id, buffered + to_read_now) && self.layer(id)?.fatal {
                return None;
            }
            let l = self.layer(id)?;
            let just = l.avail() - buffered;
            if just == 0 {
                break;
            }
            if !delim.is_empty() {
                found = search(l, buffered.saturating_sub(delim.len() - 1));
                if found.is_some() {
                    break;
                }
            }
            buffered += just;
        }
        let l = self.layer_mut(id)?;
        let avail = l.avail();
        let len = match found {
            Some(n) => n,
            None if delim.is_empty() && avail >= maxlen => maxlen,
            None if avail < maxlen && !l.eof => return None,
            None if avail == 0 && l.eof => return None,
            None => avail.min(maxlen),
        };
        let out = l.take(len);
        l.position += len as i64;
        if found.is_some() {
            l.take(delim.len());
            l.position += delim.len() as i64;
        }
        Some(out)
    }

    pub(crate) fn stream_eof_filtered(&self, res: &Value) -> bool {
        self.layer_eof(res)
            .unwrap_or_else(|| self.stream_eof_unfiltered(res))
    }

    /// `_php_stream_write_filtered`: the bytes the first filter consumed,
    /// `None` on a fatal filter error.
    fn write_filtered(
        &mut self,
        res: &Value,
        id: u32,
        data: Option<&[u8]>,
        flags: i32,
    ) -> Option<usize> {
        let inb = Brigade::new();
        if let Some(d) = data {
            inb.append_data(d.to_vec());
        }
        let mut consumed = 0usize;
        let (status, out) =
            self.run_chain(id, true, Run::All, inb, (flags, flags), Some(&mut consumed));
        match status {
            Status::PassOn => {
                let mut failed = false;
                for b in out.take_all() {
                    let data = std::mem::take(&mut b.borrow_mut().buf);
                    self.drop_read_ahead(res, id);
                    if self.raw_write_counted(res, id, &data).is_none() {
                        failed = true;
                    }
                }
                (!failed && consumed as isize >= 0).then_some(consumed)
            }
            // (a ssize_t in C: a user filter may set it below zero)
            Status::FeedMe | Status::Other => (consumed as isize >= 0).then_some(consumed),
            Status::ErrFatal => None,
        }
    }

    /// A write to the backing stream, counted in php's position.
    fn raw_write_counted(&mut self, res: &Value, id: u32, data: &[u8]) -> Option<usize> {
        if data.is_empty() {
            return Some(0);
        }
        let n = self.stream_write_unfiltered(res, data);
        if let (Some(n), Some(l)) = (n, self.layer_mut(id)) {
            l.position += n as i64;
        }
        n
    }

    pub(crate) fn stream_write_filtered(&mut self, res: &Value, data: &[u8]) -> Option<usize> {
        let id = res_id(res)?;
        // One lookup on the unfiltered path. A stream without a write op
        // (data:) reports that before any filter runs.
        let layered = match self.streams.record_mut(id) {
            Some(r) => {
                r.mem_buffered = None;
                r.filters.is_some() && r.data_url.is_none()
            }
            None => false,
        };
        if !layered {
            return self.stream_write_unfiltered(res, data);
        }
        if data.is_empty() {
            return Some(0);
        }
        if self.layer(id).is_some_and(|l| !l.write.is_empty()) {
            self.write_filtered(res, id, Some(data), PSFS_FLAG_NORMAL)
        } else {
            self.drop_read_ahead(res, id);
            self.raw_write_counted(res, id, data)
        }
    }

    /// `_php_stream_flush`'s filter part.
    fn flush_write_chain(&mut self, res: &Value, id: u32, closing: bool) {
        // A stream without a write op (data:) is not flushed.
        let no_write = self
            .streams
            .record(id)
            .is_some_and(|r| r.data_url.is_some());
        if !no_write && self.layer(id).is_some_and(|l| !l.write.is_empty()) {
            let flags = if closing {
                PSFS_FLAG_FLUSH_CLOSE
            } else {
                PSFS_FLAG_FLUSH_INC
            };
            self.write_filtered(res, id, None, flags);
        }
    }

    pub(crate) fn stream_flush_filtered(&mut self, res: &Value) -> bool {
        if let Some(id) = res_id(res) {
            self.flush_write_chain(res, id, false);
        }
        self.stream_flush_unfiltered(res)
    }

    /// `php_stream_seek` on a stream with a filter layer.
    pub(crate) fn stream_seek_filtered(&mut self, res: &Value, offset: i64, whence: i32) -> bool {
        let Some(id) = res_id(res) else { return false };
        self.streams.seek_refused = false;
        if let Some(r) = self.streams.record_mut(id) {
            r.mem_buffered = None;
        }
        if self.layer(id).is_none() {
            return self.stream_seek_unfiltered(res, offset, whence);
        }
        let to_start = whence == SEEK_SET && offset == 0;
        // php flushes a stream with write filters, its flush op included.
        if self.layer(id).is_some_and(|l| !l.write.is_empty()) {
            self.flush_write_chain(res, id, false);
            if matches!(
                self.streams.get(&id),
                Some(StreamState::User(_) | StreamState::Ops(_))
            ) {
                self.stream_flush_unfiltered(res);
            }
        }
        for write in [true, false] {
            if let Some(msg) = self.layer(id).and_then(|l| l.seek_refusal(write, to_start)) {
                filter_warning(self, builtins::E_WARNING, &msg);
                self.streams.seek_refused = true;
                return false;
            }
        }
        // A filter or an error handler may have closed the stream.
        let raw_unread = self.raw_unread(id);
        let unbuffered = match self.streams.get(&id) {
            Some(StreamState::Mem { .. }) => true,
            Some(StreamState::User(Some(s))) => s.no_buffer,
            Some(StreamState::Ops(s)) => s.no_buffer,
            _ => false,
        };
        let Some(l) = self.layer_mut(id) else {
            return false;
        };
        // Within the read buffer: the layer's, or the backing stream's own
        // while there is no read filter.
        let in_layer = l.avail() > 0 || !l.read.is_empty();
        let avail = match (unbuffered, in_layer) {
            (true, _) => 0,
            (false, true) => l.avail() as i64,
            (false, false) => raw_unread as i64,
        };
        let skip = match whence {
            SEEK_CUR if offset > 0 && offset <= avail => Some(offset),
            SEEK_SET if offset > l.position && offset <= l.position + avail => {
                Some(offset - l.position)
            }
            _ => None,
        };
        if let Some(n) = skip {
            if in_layer {
                l.pos += n as usize;
            }
            l.position += n;
            let position = l.position;
            self.clear_eof(id);
            if !in_layer {
                self.stream_seek_unfiltered(res, position, SEEK_SET);
            }
            return self.filters_seek_all(id, to_start, offset, whence);
        }
        let position = l.position;
        if !self.raw_can_seek(id) {
            return self.emulate_seek(res, id, offset, whence);
        }
        let target = match whence {
            SEEK_CUR => position.saturating_add(offset),
            SEEK_SET if offset < 0 => return false,
            _ => offset,
        };
        let w = if whence == SEEK_END {
            SEEK_END
        } else {
            SEEK_SET
        };
        let ok = self.stream_seek_unfiltered(res, target, w);
        if target < 0
            && w == SEEK_SET
            && matches!(
                self.streams.get(&id),
                Some(StreamState::Mem { temp: None, .. })
            )
        {
            // php_stream_memory_seek goes to the start and answers -1
            self.stream_seek_unfiltered(res, 0, SEEK_SET);
            if let Some(l) = self.layer_mut(id) {
                l.clear_buf();
                l.position = -1;
            }
            return self.filters_seek_all(id, to_start, target, w) && ok;
        }
        if !ok && !self.raw_can_seek(id) {
            // the stream has decided that it can't support seeking after all
            return self.emulate_seek(res, id, target, w);
        }
        let tell = self.stream_tell_unfiltered(res);
        let memory = matches!(self.streams.get(&id), Some(StreamState::Mem { .. }));
        if let Some(l) = self.layer_mut(id) {
            l.clear_buf();
            if ok {
                l.position = tell.unwrap_or(l.position);
            } else if memory {
                // its seek op sets the position on a failure, too: -1
                l.position = tell.unwrap_or(-1);
            }
        }
        if ok {
            self.clear_eof(id);
        }
        self.filters_seek_all(id, to_start, target, w) && ok
    }

    /// The end of `php_stream_seek`: a forward seek of a stream that can't
    /// is a read. (The caller warns about any other.)
    fn emulate_seek(&mut self, res: &Value, id: u32, offset: i64, whence: i32) -> bool {
        if whence != SEEK_CUR || offset < 0 {
            return false;
        }
        let mut left = offset as usize;
        while left > 0 {
            match self.read_layered(res, id, left.min(1024)) {
                Some(d) if !d.is_empty() => left -= d.len(),
                _ => return false,
            }
        }
        self.clear_eof(id);
        true
    }

    pub(crate) fn stream_tell_filtered(&mut self, res: &Value) -> Option<i64> {
        match res_id(res).and_then(|id| self.layer(id)) {
            Some(l) => Some(l.position).filter(|&p| p != -1),
            None => self.stream_tell_unfiltered(res),
        }
    }

    pub(crate) fn stream_rewind_filtered(&mut self, res: &Value) -> bool {
        self.streams.seek_refused = false;
        let id = res_id(res);
        if let Some(r) = id.and_then(|id| self.streams.record_mut(id)) {
            r.mem_buffered = None;
        }
        if id.and_then(|id| self.layer(id)).is_some() {
            return self.stream_seek_filtered(res, 0, SEEK_SET);
        }
        self.stream_rewind_unfiltered(res)
    }

    pub(crate) fn stream_push_back_filtered(&mut self, res: &Value, data: &[u8]) -> bool {
        let Some(id) = res_id(res) else { return false };
        match self.layer_mut(id) {
            Some(l) => {
                let at = l.pos;
                l.buf.splice(at..at, data.iter().copied());
                l.position -= data.len() as i64;
                true
            }
            None => self.stream_push_back_unfiltered(res, data),
        }
    }

    /// Give stream `id` its filter layer: php's read buffer takes over what
    /// the backing stream read ahead.
    fn ensure_layer(&mut self, res: &Value, id: u32) {
        if self.layer(id).is_some() {
            return;
        }
        let position = self.stream_tell_unfiltered(res).unwrap_or(0);
        let eof = self.raw_eof(id);
        let buf = self.take_raw_buffer(id);
        self.filtered_streams += 1;
        if let Some(r) = self.streams.record_mut(id) {
            r.filters = Some(Box::new(FilterLayer {
                buf,
                eof,
                position,
                ..FilterLayer::default()
            }));
        }
    }

    /// What the backing stream read ahead, which goes to php's read buffer.
    fn take_raw_buffer(&mut self, id: u32) -> Vec<u8> {
        let mem_end = self
            .streams
            .record_mut(id)
            .and_then(|r| r.mem_buffered.take());
        match self.streams.get_mut(&id) {
            Some(StreamState::File(f)) => f.take_buffered(),
            Some(StreamState::Fd(f)) => f.take_buffered(),
            Some(StreamState::User(Some(s))) => s.take_buffered(),
            Some(StreamState::Ops(s)) => s.take_buffered(),
            Some(StreamState::Mem { buf, pos, .. }) => match mem_end {
                Some(end) if end > *pos && end <= buf.len() => {
                    let b = buf[*pos..end].to_vec();
                    *pos = end;
                    b
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// While a layer has no read filter, the backing stream reads ahead
    /// itself. Before an operation that works on php's read buffer, or at the
    /// descriptor's position, the layer takes that over.
    fn absorb_read_ahead(&mut self, id: u32) {
        if !self.layer(id).is_some_and(|l| l.read.is_empty()) {
            return;
        }
        let raw_eof = self.raw_eof(id);
        let ahead = self.take_raw_buffer(id);
        if let Some(l) = self.layer_mut(id) {
            l.push_data(&ahead);
            l.eof |= raw_eof;
        }
    }

    /// php_stream_filter_append_ex's winding of buffered data through a
    /// filter just appended to the read chain. False on a fatal error.
    fn wind_prebuffered(&mut self, id: u32, filter: u32) -> bool {
        let Some(l) = self.layer_mut(id) else {
            return true;
        };
        if l.avail() == 0 {
            return true;
        }
        let data = l.buf[l.pos..].to_vec();
        let inb = Brigade::new();
        inb.append_data(data.clone());
        let mut consumed = 0usize;
        let (mut status, out) = self.run_chain(
            id,
            false,
            Run::One(filter),
            inb,
            (PSFS_FLAG_NORMAL, PSFS_FLAG_NORMAL),
            Some(&mut consumed),
        );
        if consumed > data.len() {
            status = Status::ErrFatal;
        }
        match status {
            Status::ErrFatal => {
                let msg = "Filter failed to process pre-buffered data";
                builtins::main::streams::filter::raise_stream_error(
                    self,
                    StreamError::warning(Code::FilterFailed, OF_STREAM, msg),
                );
                false
            }
            Status::FeedMe => {
                if let Some(l) = self.layer_mut(id) {
                    l.clear_buf();
                }
                true
            }
            Status::Other => true,
            Status::PassOn => {
                if let Some(l) = self.layer_mut(id) {
                    l.clear_buf();
                    for b in out.take_all() {
                        l.push_data(&b.borrow().buf);
                    }
                }
                true
            }
        }
    }

    /// `_php_stream_filter_flush(filter, finish)`.
    fn filter_flush(&mut self, res: &Value, id: u32, write: bool, filter: u32) -> bool {
        let flags = PSFS_FLAG_FLUSH_CLOSE;
        let (status, out) = self.run_chain(
            id,
            write,
            Run::From(filter),
            Brigade::new(),
            (flags, PSFS_FLAG_NORMAL),
            None,
        );
        match status {
            Status::FeedMe | Status::Other => true,
            Status::ErrFatal => false,
            Status::PassOn => {
                if write {
                    // ops->write: where the descriptor is, after what was
                    // read ahead, which stays buffered
                    self.absorb_read_ahead(id);
                }
                for b in out.take_all() {
                    let data = std::mem::take(&mut b.borrow_mut().buf);
                    if write {
                        self.raw_write_counted(res, id, &data);
                    } else if let Some(l) = self.layer_mut(id) {
                        l.push_data(&data);
                    }
                }
                true
            }
        }
    }

    /// Free a filter taken off its chain: its resource closes, then its dtor.
    fn free_filter(&mut self, mut f: Filter) {
        if let Some(rid) = f.res.take() {
            self.native_resources.remove(&rid);
        }
        f.ops.dtor(self);
    }

    /// A value that only names stream `id` (a type name nothing tracks).
    pub(crate) fn id_value(&self, id: u32) -> Value {
        Value::Resource(std::rc::Rc::new(rhp_values::ResourceData {
            id,
            type_name: "stream-filtered",
        }))
    }

    /// Flush the write chain before a stream closes (php_stream_free).
    pub(crate) fn close_flush_filters(&mut self, id: u32) {
        if self.layer(id).is_some_and(|l| !l.write.is_empty()) {
            let res = self.filter_stream_value(id);
            // A stream being destroyed has no resource left: the writes
            // only need its id.
            let res = if matches!(res, Value::Null) {
                self.id_value(id)
            } else {
                res
            };
            self.flush_write_chain(&res, id, true);
            // _php_stream_flush goes on to the flush op.
            if let Some(StreamState::User(Some(s))) = self.streams.get_mut(&id) {
                s.mark_written();
            }
        }
    }

    /// The filters of a closed stream: read chain then write chain.
    pub(crate) fn free_filters(&mut self, layer: Option<Box<FilterLayer>>) {
        let Some(mut layer) = layer else { return };
        self.filtered_streams = self.filtered_streams.saturating_sub(1);
        let read = std::mem::take(&mut layer.read);
        let write = std::mem::take(&mut layer.write);
        for f in read.into_iter().chain(write) {
            self.free_filter(f);
        }
    }

    /// Free the streams that still have filters at the end of the request,
    /// or whose closing does something
    /// (zend_close_rsrc_list, last first): their filters see a null stream.
    pub(crate) fn close_filtered_streams(&mut self) -> Result<(), Thrown> {
        self.closing_resources = true;
        let mut r = Ok(());
        // streams a close opens (a user wrapper's stream_close may include)
        // are closed in later rounds
        for _ in 0..16 {
            let mut ids: Vec<u32> = self
                .streams
                .ids()
                .into_iter()
                .filter(|id| {
                    self.layer(*id).is_some()
                        || match self.streams.get(id) {
                            Some(StreamState::User(_)) => true,
                            // an entry that was written to goes into its
                            // archive
                            Some(StreamState::Ops(s)) => {
                                s.wrapper_label == Some("phar") || s.close_runs_code()
                            }
                            _ => false,
                        }
                        // a leaked tmpfile() is removed too
                        || self.streams.record(*id).is_some_and(|s| s.temp_name.is_some())
                })
                .collect();
            if ids.is_empty() {
                break;
            }
            ids.sort_unstable();
            for id in ids.into_iter().rev() {
                let closed = self.free_stream(id).map(|_| Value::Null);
                // A call that failed before it ran any code (a filter class
                // without a filter()) is reported here.
                let left = closed
                    .as_ref()
                    .err()
                    .or(self.pending_throw.as_ref())
                    .is_some_and(Thrown::is_catchable);
                let closed = if left {
                    self.closing_call_done(closed)
                } else {
                    closed
                };
                if let Err(t) = closed {
                    r = r.and(Err(t));
                }
                // zend_close_rsrc_list: a bailout in one close leaves the
                // others to close (see `Vm::closing_call_done`).
                self.hold_throw = false;
                if let Some(Thrown::Exit(_)) = self.pending_throw {
                    self.pending_throw = None;
                }
            }
        }
        self.held_streams.clear();
        self.closing_resources = false;
        r
    }
}

impl Vm {
    pub(crate) fn host_stream_filter_add(
        &mut self,
        res: &Value,
        filter: Filter,
        write: bool,
        append: bool,
        register: bool,
    ) -> Option<Value> {
        let id = res_id(res)?;
        self.ensure_layer(res, id);
        if !write {
            self.absorb_read_ahead(id);
        }
        let l = self.layer_mut(id)?;
        l.last_id += 1;
        let fid = l.last_id;
        let mut filter = filter;
        filter.id = fid;
        let chain = l.chain(write);
        if append {
            chain.push(filter);
        } else {
            chain.insert(0, filter);
        }
        if append && !write && !self.wind_prebuffered(id, fid) {
            let l = self.layer_mut(id)?;
            let at = l.find(write, fid)?;
            let f = l.read.remove(at);
            self.free_filter(f);
            return None;
        }
        if !register {
            return Some(Value::Null);
        }
        let rid = self.next_resource_id;
        self.next_resource_id += 1;
        self.native_resources
            .insert(rid, Box::new(FilterRes { stream: id, write }));
        let l = self.layer_mut(id)?;
        let at = l.find(write, fid)?;
        l.chain(write)[at].res = Some(rid);
        Some(self.listed_resource(rid, "stream filter"))
    }

    pub(crate) fn host_stream_filter_remove(&mut self, fres: &Value) -> Result<bool, Thrown> {
        let bad = || {
            Thrown::type_error(
                "stream_filter_remove(): supplied resource is not a valid stream filter resource",
            )
        };
        let Value::Resource(r) = fres else {
            return Err(bad());
        };
        if r.type_name != "stream filter" {
            return Err(bad());
        }
        let rid = r.id;
        let (stream, write) = self
            .native_resources
            .get(&rid)
            .and_then(|b| b.downcast_ref::<FilterRes>())
            .map(|f| (f.stream, f.write))
            .ok_or_else(bad)?;
        let Some(l) = self.layer_mut(stream) else {
            return Err(bad());
        };
        if *l.no_remove(write) {
            let msg = format!(
                "{}(): Cannot remove filter while it is being applied",
                self.docref_function()
            );
            builtins::main::streams::filter::raise(
                self,
                builtins::E_WARNING,
                &rhp_values::text::bytes(&msg),
            );
            return Ok(false);
        }
        let chain = if write { &l.write } else { &l.read };
        let Some(filter) = chain.iter().find(|f| f.res == Some(rid)).map(|f| f.id) else {
            return Err(bad());
        };
        let res = self.filter_stream_value(stream);
        // (also while the flushed data is written)
        *self.layer_mut(stream).ok_or_else(bad)?.no_remove(write) = true;
        let flushed = self.filter_flush(&res, stream, write, filter);
        if let Some(l) = self.layer_mut(stream) {
            *l.no_remove(write) = false;
        }
        if !flushed {
            let msg = format!(
                "{}(): Unable to flush filter, not removing",
                self.docref_function()
            );
            builtins::main::streams::filter::raise(
                self,
                builtins::E_WARNING,
                &rhp_values::text::bytes(&msg),
            );
            return Ok(false);
        }
        let Some(l) = self.layer_mut(stream) else {
            return Ok(true);
        };
        let chain = if write { &mut l.write } else { &mut l.read };
        let Some(i) = chain.iter().position(|f| f.res == Some(rid)) else {
            return Ok(true);
        };
        let f = chain.remove(i);
        self.free_filter(f);
        Ok(true)
    }
}

impl Vm {
    /// php://filter/…/resource=URL (php_stream_url_wrap_php): the inner
    /// stream, with the listed filters appended. `rest` follows "php://".
    pub(crate) fn open_php_filter(
        &mut self,
        rest: &[u8],
        mode: &[u8],
        options: i64,
        ctx: &Value,
    ) -> Option<Value> {
        let mut mode_rw = 0;
        if mode.contains(&b'r') || mode.contains(&b'+') {
            mode_rw |= 1;
        }
        if mode.contains(&b'w') || mode.contains(&b'+') || mode.contains(&b'a') {
            mode_rw |= 2;
        }
        let pathdup = &rest[6..];
        let Some(at) = pathdup.windows(10).position(|w| w == b"/resource=") else {
            self.pending_throw
                .get_or_insert_with(|| Thrown::error("Error", "No URL resource specified"));
            return None;
        };
        let url = &pathdup[at + 10..];
        if url.is_empty() {
            self.pending_throw
                .get_or_insert_with(|| Thrown::error("ValueError", "Path must not be empty"));
            return None;
        }
        let http = builtins::http_fopen_wrapper::builtin_http(self, url);
        let refused = self.include_docref.is_some() && !self.may_include_url(url)
            || (http || builtins::main::streams::is_data_url(url))
                && builtins::main::streams::userspace::locate(self, url).is_none()
                && !crate::ini_bool(
                    &builtins::Host::ini_get(self, b"allow_url_fopen").unwrap_or_default(),
                );
        let opened = if refused {
            None
        } else if http {
            let func = builtins::Host::active_function_name(self);
            let ctx = match ctx {
                Value::Null => builtins::Host::default_stream_context(self),
                ctx => ctx.clone(),
            };
            builtins::http_fopen_wrapper::open_quietly(self, &func, url, mode, &ctx).unwrap_or_else(
                |t| {
                    self.pending_throw.get_or_insert(t);
                    None
                },
            )
        } else if self.no_wrapper_for(url)
            // (the plain files opener of an include looks for one again)
            && (self.include_docref.is_none() || self.no_wrapper_for(url))
        {
            builtins::main::fopen_wrappers::check_queued(url, true);
            None
        } else if !self.may_open_plain(url) {
            None
        } else {
            self.open_options = options;
            builtins::Host::stream_open_ctx(self, url, mode, ctx)
        };
        let Some(res) = opened else {
            // The inner open reports nothing; the outer one fails.
            builtins::main::streams::note_wrapper_error("operation failed");
            return None;
        };
        // php cuts the spec at "/resource=" and tokenizes from its second
        // byte: with no spec ("php://filter/resource=…") the cut is at byte
        // 0, so the whole rest, URL included, is read as filter names.
        let spec = if at == 0 {
            pathdup[1..].to_vec()
        } else {
            pathdup[..at].to_vec()
        };
        let limit = self.max_filter_count(ctx);
        let mut within_limit = true;
        for tok in spec.split(|&c| c == b'/').filter(|t| !t.is_empty()) {
            let (list, read, write) = if tok.len() >= 5 && tok[..5].eq_ignore_ascii_case(b"read=") {
                (&tok[5..], true, false)
            } else if tok.len() >= 6 && tok[..6].eq_ignore_ascii_case(b"write=") {
                (&tok[6..], false, true)
            } else {
                (tok, mode_rw & 1 != 0, mode_rw & 2 != 0)
            };
            within_limit = self.apply_filter_list(&res, list, (read, write), limit);
            if !within_limit {
                break;
            }
        }
        if self.pending_throw.is_some() {
            if let Some(id) = res_id(&res) {
                let _ = self.free_stream(id);
            }
            return None;
        }
        if !within_limit {
            builtins::main::streams::note_wrapper_error("too many filters");
            if let Some(id) = res_id(&res) {
                if let Err(t) = self.free_stream(id) {
                    self.pending_throw.get_or_insert(t);
                }
            }
            return None;
        }
        if let Some(r) = res_id(&res).and_then(|id| self.streams.record_mut(id)) {
            r.filter_url = Some([b"php://", rest].concat());
        }
        Some(res)
    }

    /// Whether no wrapper has the scheme of `url`, after the warning
    /// about it.
    fn no_wrapper_for(&mut self, url: &[u8]) -> bool {
        if builtins::main::streams::userspace::locate(self, url).is_some() {
            return false;
        }
        let func = builtins::Host::active_function_name(self);
        match builtins::locate_url(self, &func, url) {
            Ok(l) => matches!(l, builtins::main::streams::Located::Unknown(_)),
            Err(t) => {
                self.pending_throw.get_or_insert(t);
                true
            }
        }
    }

    /// The plain files opener's open_basedir check, when `url` is a local
    /// path.
    fn may_open_plain(&self, url: &[u8]) -> bool {
        use builtins::main::streams;
        let local = streams::split_scheme(url).0 == b"file"
            && !streams::is_data_url(url)
            && streams::userspace::locate(self, url).is_none();
        !local || builtins::main::fopen_wrappers::check_queued(streams::file_path(url), true)
    }

    /// Whether an include of php://filter may read `url`: a URL wrapper
    /// (`is_url`), php://input and php://stdin need allow_url_include.
    /// php says nothing about it here: the inner open reports no errors.
    fn may_include_url(&self, url: &[u8]) -> bool {
        if crate::ini_bool(&builtins::Host::ini_get(self, b"allow_url_include").unwrap_or_default())
        {
            return true;
        }
        if let Some((w, _)) = builtins::main::streams::userspace::locate(self, url) {
            return !w.is_url;
        }
        let is = |prefix: &[u8]| {
            url.get(..prefix.len())
                .is_some_and(|u| u.eq_ignore_ascii_case(prefix))
        };
        let whole = |name: &[u8]| url.eq_ignore_ascii_case(name);
        !(builtins::main::streams::is_data_url(url)
            || is(b"http://")
            || is(b"https://")
            || is(b"ftp://")
            || is(b"ftps://")
            || is(b"php://fd/")
            || whole(b"php://input")
            || whole(b"php://stdin"))
    }

    /// The context option `max_filter_count` of "filter", if it is set.
    fn max_filter_count(&mut self, ctx: &Value) -> Option<i64> {
        let options = match ctx {
            Value::Resource(_) => builtins::Host::stream_context_options(self, ctx),
            _ => self.stream_contexts.get(&self.default_context?)?.clone(),
        };
        let Value::Array(options) = options else {
            return None;
        };
        let Value::Array(filter) = deref(options.get(&ArrayKey::from_bytes(b"filter"))?) else {
            return None;
        };
        let count = filter.get(&ArrayKey::from_bytes(b"max_filter_count"))?;
        Some(
            builtins::zend::operators::zval_get_long(self, count).unwrap_or_else(|t| {
                self.pending_throw.get_or_insert(t);
                0
            }),
        )
    }

    /// `php_stream_apply_filter_list`: append the `|`-separated filters to
    /// the read and write chains. False when that would pass `limit`; past
    /// php's default one is only deprecated.
    fn apply_filter_list(
        &mut self,
        res: &Value,
        list: &[u8],
        (read, write): (bool, bool),
        limit: Option<i64>,
    ) -> bool {
        let max = limit.unwrap_or(MAX_FILTER_COUNT as i64);
        for name in list.split(|&c| c == b'|').filter(|t| !t.is_empty()) {
            let (reads, writes) = res_id(res)
                .and_then(|id| self.layer(id))
                .map_or((0, 0), |l| (l.read.len(), l.write.len()));
            let count = |on: bool, n: usize| if on { n as i64 } else { 0 };
            if count(read, reads) == max || count(write, writes) == max {
                if limit.is_some() {
                    return false;
                }
                let msg = format!(
                    "Using more than {MAX_FILTER_COUNT} filters in a php://filter URL is \
                     deprecated, set this limit using the stream context option \
                     max_filter_count, or use stream_filter_append"
                );
                builtins::main::streams::filter::raise(
                    self,
                    builtins::E_DEPRECATED,
                    &rhp_values::text::bytes(&msg),
                );
            }
            let name = builtins::main::php_variables::url_decode(name);
            for (on, write) in [(read, false), (write, true)] {
                if !on {
                    continue;
                }
                match builtins::main::streams::filter::create(self, &name, None) {
                    Some(f) => {
                        self.host_stream_filter_add(res, f, write, true, false);
                    }
                    None => {
                        let msg = [b"Unable to create filter (", &name[..], b")"].concat();
                        builtins::main::streams::filter::raise_stream_error(
                            self,
                            StreamError::warning(Code::CreateFailed, NO_WRAPPER, msg)
                                .non_terminating(),
                        );
                    }
                }
            }
        }
        true
    }
}

impl Vm {
    /// An include's read of its whole stream: `None` when reading failed.
    pub(crate) fn stream_read_all_for_include(&mut self, res: &Value) -> Option<Vec<u8>> {
        let id = res_id(res)?;
        if self.layer(id).is_some() {
            return self.read_all_layered(res, id);
        }
        // PHP_STREAM_BUFFER_NONE, and reads of what fstat says is there
        if let Some(StreamState::Ops(s)) = self.streams.get_mut(&id) {
            s.no_buffer = true;
        }
        let size = builtins::Host::stream_fstat(self, res).map_or(0, |s| s.size as usize);
        if matches!(
            self.streams.get(&id),
            Some(StreamState::Stdout | StreamState::Stderr)
        ) {
            builtins::main::streams::plain_wrapper::read_refused(if size > 0 {
                size
            } else {
                4096
            });
            return None;
        }
        let mut data = Vec::new();
        let mut remain = if size > 0 { size } else { 4096 };
        while remain > 0 {
            let b = self.stream_read_unfiltered(res, remain as i64)?;
            if b.is_empty() {
                break;
            }
            remain -= b.len();
            data.extend_from_slice(&b);
            if remain == 0 && size == 0 {
                remain = data.len();
            }
        }
        Some(data)
    }
}

impl crate::streams::Stream {
    /// Note a line read starting on a memory stream: php's read buffer
    /// fills with a chunk from there. False for other streams (but a
    /// php://temp one in a file).
    pub(crate) fn note_mem_line_read(&mut self) -> bool {
        let StreamState::Mem { buf, pos, .. } = &self.state else {
            return self.temp_file.is_some();
        };
        if self.filters.is_none() {
            match self.mem_buffered {
                Some(end) if end > *pos => {}
                _ => self.mem_buffered = Some((*pos + CHUNK).min(buf.len())),
            }
        }
        true
    }

    /// After a line read on a memory stream: php read on in chunks while
    /// the line went past its buffer.
    pub(crate) fn extend_mem_line_read(&mut self) {
        let (buf, pos, eof, temp) = match &mut self.state {
            StreamState::Mem {
                buf,
                pos,
                eof,
                temp,
                ..
            } => (buf, *pos, eof, temp),
            // (a php://temp stream that moved to a file reads it the same way)
            StreamState::File(f) if self.temp_file.is_some() => return f.fill_met_end(),
            _ => return,
        };
        if let Some(end) = self.mem_buffered.as_mut() {
            while *end < pos && *end < buf.len() {
                *end = (*end + CHUNK).min(buf.len());
            }
            if temp.is_some() && pos >= buf.len() && *end >= buf.len() {
                *eof = true;
            }
        }
    }
}
