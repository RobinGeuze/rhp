//! php-src's ext/standard/io_poll.c (and main/poll/poll_handle.c): the
//! `Io\Poll` classes and `StreamPollHandle`. The prelude declares them; a
//! method's body is one call of a `__io_poll*` helper here.
//!
//! The native state is each object's payload. A context owns its watchers
//! (php's `watchers` table holds a reference to each); a watcher knows its
//! context, and [`WATCHED`] the watchers of a stream, by weak pointers.
//! [`stream_notify_close`] is called by the engine as a stream closes,
//! while its descriptor is still open.
//!
//! `StreamPollHandle` is the only `Io\Poll\Handle` there is (user classes
//! cannot implement the interface), so C's `php_poll_handle_ops` and its
//! `ext_ops` are plain functions.

use std::cell::{Cell, RefCell};
use std::os::fd::RawFd;
use std::rc::{Rc, Weak};

use rhp_values::ops::deref;
use rhp_values::{conv, mem, ObjectHandle, PhpArray, PhpStr, Value};
use rustc_hash::FxHashMap;

use super::poll_core::{
    BackendType, PollCtx, PollError, ERROR, ET, HUP, ONESHOT, RDHUP, READ, WRITE,
};
use super::poll_fd_table::FdTable;
use crate::ext::standard::file::stream_param;
use crate::main::streams::stream_errors::{self, Code, StreamError};
use crate::main::streams::userspace as us;
use crate::zend::object_handlers::{self, ClassHandlers, CloneObj, ObjectHandlers};
use crate::zend::zpp;
use crate::{Host, Thrown};

/// io_poll.stub.php's classes.
pub const PRELUDE_PHP: &str = include_str!("prelude.php");

const BACKEND: &str = "Io\\Poll\\Backend";
const EVENT: &str = "Io\\Poll\\Event";

/// `Io\Poll\Event`'s cases and their bits.
const EVENTS: [(u32, &str); 7] = [
    (READ, "Read"),
    (WRITE, "Write"),
    (ERROR, "Error"),
    (HUP, "HangUp"),
    (RDHUP, "ReadHangUp"),
    (ONESHOT, "OneShot"),
    (ET, "EdgeTriggered"),
];

// --- the objects' state ---------------------------------------------------------

/// `php_stream_poll_handle_data`: the stream's resource, which stays as a
/// closed one after fclose().
struct StreamHandle(Value);

/// `php_io_poll_watcher_object`.
struct Watcher {
    /// The `StreamPollHandle` object.
    handle: Value,
    watched_events: Cell<u32>,
    triggered_events: Cell<u32>,
    data: RefCell<Value>,
    active: Cell<bool>,
    /// Deactivated because its stream was closed.
    closed: Cell<bool>,
    /// A one-shot that fired, until `modifyEvents()`.
    disarmed: Cell<bool>,
    /// Reported from its buffer by the running `wait()`.
    reported: Cell<bool>,
    context: RefCell<Weak<Context>>,
    /// The registered descriptor.
    fd: Cell<RawFd>,
    /// The watched stream, while it is on that stream's list.
    stream: Cell<Option<u32>>,
}

/// A watcher of a context: its object (the reference php's table holds)
/// and that object's state. (In this order: with the object goes the state.)
struct Watching {
    watcher: Rc<Watcher>,
    object: Value,
}

/// `php_io_poll_context_object`, once constructed.
struct Context {
    ctx: RefCell<PollCtx>,
    watchers: RefCell<FdTable<Watching>>,
    /// Some watcher can report buffered data.
    buffered_readers: Cell<bool>,
}

thread_local! {
    /// php's `stream->poll_watchers`, by resource id: the watchers to
    /// deactivate when the stream closes.
    static WATCHED: RefCell<FxHashMap<u32, Vec<Weak<Watcher>>>> = RefCell::default();
    /// The stream whose cast is being reported.
    static CASTING: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The stream the error about to be reported is of (its context says how
/// errors are reported); asked once.
pub fn take_casting() -> Option<u32> {
    CASTING.take()
}

/// A new request.
pub(crate) fn reset_state() {
    WATCHED.with(|w| w.take());
    CASTING.set(None);
}

impl Watcher {
    /// `php_io_poll_watcher_reads_buffered`: a level-triggered read watcher.
    fn reads_buffered(&self) -> bool {
        self.watched_events.get() & (READ | ET) == READ
    }

    /// `php_io_poll_watcher_deactivate`.
    fn deactivate(&self) {
        self.active.set(false);
        self.context.replace(Weak::new());
        self.fd.set(-1);
    }

    /// The context, if the watcher is active in one.
    fn active_context(&self) -> Option<Rc<Context>> {
        let context = self.active.get().then(|| self.context.borrow().upgrade());
        context.flatten()
    }

    /// `php_io_poll_stream_unwatch`.
    fn unwatch(&self) {
        let Some(id) = self.stream.take() else { return };
        // (no list any more when the thread ends)
        let _ = WATCHED.try_with(|w| {
            let mut w = w.borrow_mut();
            if let Some(list) = w.get_mut(&id) {
                list.retain(|other| !std::ptr::eq(other.as_ptr(), self));
                if list.is_empty() {
                    w.remove(&id);
                }
            }
        });
    }
}

/// `php_io_poll_stream_watch`.
fn watch(stream: u32, watcher: &Rc<Watcher>) {
    WATCHED.with(|w| {
        let mut w = w.borrow_mut();
        w.entry(stream).or_default().push(Rc::downgrade(watcher));
    });
    watcher.stream.set(Some(stream));
}

/// `php_io_poll_watcher_free_object`.
impl Drop for Watcher {
    fn drop(&mut self) {
        self.unwatch();
        // (The handle goes after the data.)
        drop(self.data.replace(Value::Null));
    }
}

impl Context {
    /// `php_io_poll_context_retire_watcher`; returns the reference the
    /// context held, to be released by the caller.
    #[must_use]
    fn retire(&self, watcher: &Watcher) -> Option<Watching> {
        let fd = watcher.fd.get();
        // (a fired one-shot may be gone from the backend)
        let _ = self.ctx.borrow_mut().remove(fd);
        watcher.unwatch();
        watcher.deactivate();
        self.watchers.borrow_mut().remove(fd)
    }
}

/// `php_io_poll_context_free_object`.
impl Drop for Context {
    fn drop(&mut self) {
        for (_, w) in self.watchers.get_mut().iter() {
            w.watcher.unwatch();
            w.watcher.deactivate();
        }
    }
}

/// Whether stream `id` has `poll_watchers`.
pub fn is_watched(id: u32) -> bool {
    WATCHED.with(|w| w.borrow().contains_key(&id))
}

/// `php_io_poll_stream_notify_close`: stream `id` is closing, and its
/// descriptor is still open. Returns the watcher objects its contexts held.
pub fn stream_notify_close(id: u32) -> Vec<Value> {
    let watchers = WATCHED.with(|w| {
        let mut w = w.borrow_mut();
        if w.is_empty() {
            return None;
        }
        w.remove(&id)
    });
    let mut released = Vec::new();
    for watcher in watchers.iter().flatten().filter_map(Weak::upgrade) {
        watcher.stream.set(None);
        watcher.closed.set(true);
        if let Some(context) = watcher.active_context() {
            released.extend(context.retire(&watcher).map(|w| w.object));
        }
    }
    released
}

// --- handlers -------------------------------------------------------------------

/// `php_io_poll_watcher_get_gc`.
fn watcher_get_gc(h: &ObjectHandle, out: &mut Vec<Value>) {
    if let Some(w) = object_handlers::payload_of::<Watcher>(h) {
        out.push(w.data.borrow().clone());
        out.push(w.handle.clone());
    }
}

/// `php_io_poll_context_get_gc`.
fn context_get_gc(h: &ObjectHandle, out: &mut Vec<Value>) {
    if let Some(c) = object_handlers::payload_of::<Context>(h) {
        out.extend(c.watchers.borrow().iter().map(|(_, w)| w.object.clone()));
    }
}

pub(crate) static CLASSES: &[ClassHandlers] = &[
    ClassHandlers {
        class: "StreamPollHandle",
        handlers: &ObjectHandlers::UNCLONEABLE,
        create_object: true,
    },
    ClassHandlers {
        class: "Io\\Poll\\Watcher",
        handlers: &ObjectHandlers {
            clone_obj: CloneObj::None,
            get_gc: Some(watcher_get_gc),
            ..ObjectHandlers::STD
        },
        create_object: true,
    },
    ClassHandlers {
        class: "Io\\Poll\\Context",
        handlers: &ObjectHandlers {
            clone_obj: CloneObj::None,
            get_gc: Some(context_get_gc),
            ..ObjectHandlers::STD
        },
        create_object: true,
    },
];

// --- errors ---------------------------------------------------------------------

/// `zend_throw_exception(ce, message, code)`: an exception that is pending
/// (an error handler's) becomes its previous one.
fn throw(host: &mut dyn Host, class: &'static str, message: &str, code: i64) -> Thrown {
    let props = vec![
        (b"message".to_vec(), Value::str(message)),
        (b"code".to_vec(), Value::Int(code)),
    ];
    let t = match host.instantiate(class.as_bytes(), props) {
        Some(Value::Object(o)) => Thrown::Object(o),
        _ => Thrown::error(class, message),
    };
    match host.take_pending_throw() {
        Some(prev) => host.chain_thrown(t, prev),
        None => t,
    }
}

/// `php_io_poll_throw_failed_operation`.
fn failed(host: &mut dyn Host, class: &'static str, message: &str, error: PollError) -> Thrown {
    throw(host, class, message, error as i64)
}

fn inactive(host: &mut dyn Host, message: &str) -> Thrown {
    throw(host, "Io\\Poll\\InactiveWatcherException", message, 0)
}

fn already_added(host: &mut dyn Host) -> Thrown {
    let class = "Io\\Poll\\HandleAlreadyWatchedException";
    throw(host, class, "Handle already added", 0)
}

// --- enums ----------------------------------------------------------------------

/// The name of an enum case.
fn case_name(v: &Value) -> Option<PhpStr> {
    let o = object_handlers::object_of(v)?;
    let o = o.borrow();
    match o.props().get(&PhpStr::from("name")) {
        Some(Value::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

fn enum_case(host: &mut dyn Host, class: &str, name: &str) -> Result<Value, Thrown> {
    let case = host.class_constant_eval(class.as_bytes(), name.as_bytes(), true)?;
    Ok(case.unwrap_or(Value::Null))
}

/// `php_io_poll_event_enum_to_bit`.
fn event_bit(event: &Value) -> u32 {
    let name = case_name(event);
    EVENTS
        .iter()
        .find(|(_, n)| name.as_ref().is_some_and(|s| s.as_bytes() == n.as_bytes()))
        .map_or(0, |&(bit, _)| bit)
}

/// `php_io_poll_event_enums_to_events`; an array of anything else is
/// refused as argument `arg` of `method`.
fn events_param(
    host: &dyn Host,
    events: Option<&Value>,
    method: &str,
    arg: usize,
) -> Result<u32, Thrown> {
    let mut bits = 0;
    if let Some(Value::Array(a)) = events.map(deref) {
        for v in a.values() {
            // (C does not look through a reference)
            let class = match v {
                Value::Object(_) => host.object_class_name(v),
                _ => None,
            };
            if class.is_none_or(|c| c != EVENT.as_bytes()) {
                bits = 0;
                break;
            }
            bits |= event_bit(v);
        }
    }
    if bits == 0 {
        return Err(Thrown::type_error(format!(
            "{method}(): Argument #{arg} ($events) must be array of Event enums"
        )));
    }
    Ok(bits)
}

/// `php_io_poll_events_to_event_enums`.
fn event_enums(host: &mut dyn Host, events: u32) -> Result<Value, Thrown> {
    let mut out = PhpArray::new();
    for (_, name) in EVENTS.iter().filter(|(bit, _)| events & bit != 0) {
        out.push(enum_case(host, EVENT, name)?);
    }
    Ok(Value::Array(out))
}

/// `php_io_poll_backend_enum_to_type`; `None` for `Auto`.
fn backend_type(case: Option<&Value>) -> Option<BackendType> {
    let name = case_name(&deref(case?))?;
    BackendType::ALL
        .into_iter()
        .find(|b| b.name().as_bytes() == name.as_bytes())
}

// --- StreamPollHandle -----------------------------------------------------------

/// `php_stream_poll_handle_get_stream`: the handle's stream while it is open.
fn handle_stream(host: &dyn Host, handle: &Value) -> Option<Value> {
    let h = object_handlers::payload::<StreamHandle>(handle)?;
    host.stream_is_open(&h.0).then(|| h.0.clone())
}

/// `php_stream_poll_handle_get_fd`.
fn handle_fd(host: &mut dyn Host, handle: &Value) -> Option<RawFd> {
    let stream = handle_stream(host, handle)?;
    cast_for_poll(host, &stream).filter(|&fd| fd != -1)
}

/// `php_stream_cast(stream, PHP_STREAM_AS_FD_FOR_POLL, &fd, 1)`: a filtered
/// stream has a descriptor too, and nothing is read. A user stream casts to
/// the stream its `stream_cast` returns.
fn cast_for_poll(host: &mut dyn Host, stream: &Value) -> Option<RawFd> {
    let Value::Resource(r) = stream else {
        return None;
    };
    let me = r.id;
    let was = host.stream_no_fclose(stream, true);
    let user = us::with(host, stream, |s, h| {
        s.cast(h, us::CAST_FOR_SELECT, true, me)
    });
    host.stream_no_fclose(stream, was);
    let meta = host.stream_meta(stream);
    let fd = match user {
        Some(inner) => inner.and_then(|inner| cast_for_poll(host, &inner)),
        None => {
            // php_stream_temp_cast: one still in memory moves to a file.
            let in_memory = host.stream_select_fd(stream).is_none();
            let temp = meta
                .as_ref()
                .is_some_and(|m| matches!(m.stream_type, "TEMP" | "RFC2397"));
            let filtered =
                host.stream_filtered(stream, false) || host.stream_filtered(stream, true);
            if in_memory && temp && !filtered {
                drop(host.stream_dup_fd(stream));
            }
            host.stream_select_fd(stream).map(|(fd, _)| fd)
        }
    };
    if fd.is_none() {
        if let Some(m) = meta {
            let label = match m.wrapper_type {
                "" => "stream",
                w => w,
            };
            let msg = format!(
                "Cannot represent a stream of type {} as a pollable descriptor",
                m.stream_type
            );
            let e = StreamError::warning(Code::CastNotSupported, label, msg);
            let fname = host.active_function_name();
            CASTING.set(Some(me));
            let reported = stream_errors::add(host, &fname, e);
            CASTING.set(None);
            if let Err(t) = reported {
                host.set_pending_throw(t);
            }
        }
    }
    fd
}

/// `php_stream_poll_handle_has_buffered_data`: in the stream's own buffer
/// only, without any IO.
fn has_buffered_data(host: &dyn Host, handle: &Value) -> bool {
    handle_stream(host, handle)
        .and_then(|s| host.stream_meta(&s))
        .is_some_and(|m| m.unread_bytes > 0)
}

// --- the classes' methods -------------------------------------------------------

fn method(args: &[Value]) -> PhpStr {
    match args.first() {
        Some(Value::Str(s)) => s.clone(),
        _ => PhpStr::from(""),
    }
}

/// `__io_poll($method, ...)`: `Io\Poll\Backend` and `StreamPollHandle`.
fn fn_io_poll(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = method(args);
    let this = args.get(1).map(deref).unwrap_or(Value::Null);
    Ok(match method.as_bytes() {
        b"getAvailableBackends" => {
            let mut out = PhpArray::new();
            for b in BackendType::ALL.into_iter().filter(|b| b.is_available()) {
                out.push(enum_case(host, BACKEND, b.name())?);
            }
            Value::Array(out)
        }
        b"isAvailable" => {
            Value::Bool(backend_type(Some(&this)).is_none_or(BackendType::is_available))
        }
        b"supportsEdgeTriggering" => {
            let backend = backend_type(Some(&this)).unwrap_or_else(BackendType::auto);
            Value::Bool(backend.supports_et())
        }
        b"handle::__construct" => {
            let f = "StreamPollHandle::__construct";
            let (stream, _) = stream_param(host, &args[2..], 0, f, "stream")?;
            if object_handlers::payload::<StreamHandle>(&this).is_some() {
                return Err(Thrown::error(
                    "Error",
                    "StreamPollHandle object is already constructed",
                ));
            }
            if let Some(h) = object_handlers::object_of(&this) {
                object_handlers::set_payload(&h, Rc::new(StreamHandle(stream)));
            }
            Value::Null
        }
        b"handle::getStream" => {
            object_handlers::payload::<StreamHandle>(&this).map_or(Value::Null, |h| h.0.clone())
        }
        b"handle::isValid" => {
            let stream = handle_stream(host, &this);
            Value::Bool(stream.is_some_and(|s| !host.stream_eof(&s)))
        }
        _ => Value::Null,
    })
}

/// `php_io_poll_watcher_modify_events`.
fn modify_events(host: &mut dyn Host, watcher: &Watcher, events: u32) -> Result<(), Thrown> {
    let Some(context) = watcher.active_context() else {
        return Err(inactive(host, "Cannot modify inactive watcher"));
    };
    let fd = watcher.fd.get();
    let mut ctx = context.ctx.borrow_mut();
    let done = match ctx.modify(fd, events) {
        // the backend dropped a one-shot that fired
        Err(PollError::NotFound) => ctx.add(fd, events),
        done => done,
    };
    drop(ctx);
    if let Err(e) = done {
        let class = "Io\\Poll\\FailedWatcherModificationException";
        return Err(failed(
            host,
            class,
            "Failed to modify watcher in polling system",
            e,
        ));
    }
    watcher.watched_events.set(events);
    watcher.disarmed.set(false);
    if watcher.reads_buffered() {
        context.buffered_readers.set(true);
    }
    Ok(())
}

/// `php_io_poll_watcher_modify_data`.
fn modify_data(host: &mut dyn Host, watcher: &Watcher, data: Value) -> Result<(), Thrown> {
    if !watcher.active.get() {
        return Err(inactive(host, "Cannot modify inactive watcher"));
    }
    let old = watcher.data.replace(data);
    drop(old);
    host.values_released();
    Ok(())
}

/// `__io_poll_watcher($method, $this, ...)`: `Io\Poll\Watcher`.
fn fn_io_poll_watcher(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = method(args);
    let Some(w) = args.get(1).and_then(object_handlers::payload::<Watcher>) else {
        return Ok(Value::Null);
    };
    let args = &args[2..];
    match method.as_bytes() {
        b"getHandle" => return Ok(w.handle.clone()),
        b"getWatchedEvents" => return event_enums(host, w.watched_events.get()),
        b"getTriggeredEvents" => return event_enums(host, w.triggered_events.get()),
        b"getData" => return Ok(w.data.borrow().clone()),
        b"hasTriggered" => {
            let bit = args.first().map_or(0, |e| event_bit(&deref(e)));
            return Ok(Value::Bool(w.triggered_events.get() & bit != 0));
        }
        b"isActive" => return Ok(Value::Bool(w.active.get())),
        b"modify" => {
            let events = events_param(host, args.first(), "Io\\Poll\\Watcher::modify", 1)?;
            modify_events(host, &w, events)?;
            if let Some(data) = args.get(1) {
                modify_data(host, &w, deref(data))?;
            }
        }
        b"modifyEvents" => {
            let events = events_param(host, args.first(), "Io\\Poll\\Watcher::modifyEvents", 1)?;
            modify_events(host, &w, events)?;
        }
        b"modifyData" => {
            let data = args.first().map(deref).unwrap_or(Value::Null);
            modify_data(host, &w, data)?;
        }
        b"remove" => match w.active_context() {
            Some(context) => {
                drop(context.retire(&w));
                host.values_released();
            }
            // Closing the stream removed it already.
            None if w.closed.get() => {}
            None => return Err(inactive(host, "Cannot remove inactive watcher")),
        },
        _ => {}
    }
    Ok(Value::Null)
}

/// `Io\Poll\Context::__construct`.
fn context_construct(host: &mut dyn Host, this: &Value, args: &[Value]) -> Result<(), Thrown> {
    if object_handlers::payload::<Context>(this).is_some() {
        return Err(Thrown::error(
            "Error",
            "Io\\Poll\\Context object is already constructed",
        ));
    }
    let backend = backend_type(args.first()).unwrap_or_else(BackendType::auto);
    if !backend.is_registered() {
        return Err(throw(
            host,
            "Io\\Poll\\BackendUnavailableException",
            &format!("Backend {} not available", backend.name()),
            0,
        ));
    }
    let ctx = match PollCtx::new(backend) {
        Ok(ctx) => ctx,
        Err(e) => {
            let class = "Io\\Poll\\FailedContextInitializationException";
            return Err(failed(
                host,
                class,
                "Failed to initialize polling context",
                e,
            ));
        }
    };
    if let Some(h) = object_handlers::object_of(this) {
        let context = Context {
            ctx: RefCell::new(ctx),
            watchers: RefCell::default(),
            buffered_readers: Cell::new(false),
        };
        object_handlers::set_payload(&h, Rc::new(context));
    }
    Ok(())
}

/// `Io\Poll\Context::add`.
fn context_add(
    host: &mut dyn Host,
    context: &Rc<Context>,
    args: &[Value],
) -> Result<Value, Thrown> {
    let handle = args.first().map(deref).unwrap_or(Value::Null);
    let events = events_param(host, args.get(1), "Io\\Poll\\Context::add", 2)?;
    let data = args.get(2).map(deref).unwrap_or(Value::Null);

    let Some(fd) = handle_fd(host, &handle) else {
        let class = "Io\\Poll\\InvalidHandleException";
        return Err(throw(host, class, "Invalid handle for polling", 0));
    };
    let existing = context.watchers.borrow().get(fd).map(|w| w.watcher.clone());
    if let Some(existing) = existing {
        if handle_fd(host, &existing.handle) == Some(fd) {
            return Err(already_added(host));
        }
        drop(context.retire(&existing));
        host.values_released();
    }

    let Some(object) = host.instantiate(b"Io\\Poll\\Watcher", Vec::new()) else {
        return Ok(Value::Null);
    };
    let watcher = Rc::new(Watcher {
        handle,
        watched_events: Cell::new(events),
        triggered_events: Cell::new(0),
        data: RefCell::new(data),
        active: Cell::new(false),
        closed: Cell::new(false),
        disarmed: Cell::new(false),
        reported: Cell::new(false),
        context: RefCell::default(),
        fd: Cell::new(-1),
        stream: Cell::new(None),
    });
    if let Some(h) = object_handlers::object_of(&object) {
        object_handlers::set_payload(&h, watcher.clone());
    }
    let added = context.ctx.borrow_mut().add(fd, events);
    if let Err(e) = added {
        return Err(match e {
            PollError::Exists => already_added(host),
            e => {
                let class = "Io\\Poll\\FailedHandleAddException";
                failed(host, class, "Failed to add handle", e)
            }
        });
    }
    watcher.active.set(true);
    watcher.context.replace(Rc::downgrade(context));
    watcher.fd.set(fd);
    if watcher.reads_buffered() {
        context.buffered_readers.set(true);
    }
    if let Some(Value::Resource(r)) = handle_stream(host, &watcher.handle) {
        watch(r.id, &watcher);
    }
    let watching = Watching {
        object: object.clone(),
        watcher,
    };
    context.watchers.borrow_mut().insert(fd, watching);
    Ok(object)
}

/// The interrupt check php makes as `wait()` returns: the handlers of the
/// signals that ended it run inside the call, and what one throws has the
/// call's own exception as its previous one. (The engine checks after a
/// builtin that succeeded, and this one runs below a method of the prelude.)
fn after_wait(host: &mut dyn Host, waited: Result<Value, Thrown>) -> Result<Value, Thrown> {
    if !crate::pcntl_interrupt_pending() || crate::zend::timeout::timed_out() {
        return waited;
    }
    match (crate::pcntl_dispatch(host), waited) {
        (Ok(()), waited) => waited,
        (Err(thrown), Ok(_)) => Err(thrown),
        (Err(thrown), Err(previous)) => Err(host.chain_thrown(thrown, previous)),
    }
}

/// `Io\Poll\Context::wait`.
fn context_wait(host: &mut dyn Host, context: &Context, args: &[Value]) -> Result<Value, Thrown> {
    const METHOD: &str = "Io\\Poll\\Context::wait";
    let timeout = match args.first().map(deref) {
        Some(Value::Object(d)) => {
            let d = d.borrow();
            let prop = |name: &str| d.props().get(&PhpStr::from(name)).cloned();
            if matches!(prop("negative"), Some(Value::Bool(true))) {
                return Err(zpp::value_error(
                    METHOD,
                    1,
                    "timeout",
                    "must not be negative",
                ));
            }
            let int = |name| prop(name).map_or(0, |v| conv::to_int(&v));
            Some(libc::timespec {
                tv_sec: int("seconds") as _,
                tv_nsec: int("nanoseconds") as libc::c_long,
            })
        }
        _ => None,
    };
    let max_events = match args.get(1).map(deref) {
        Some(Value::Int(n)) if n <= 0 => {
            return Err(zpp::value_error(
                METHOD,
                2,
                "maxEvents",
                "must be greater than 0",
            ));
        }
        Some(Value::Int(n)) if n > i64::from(i32::MAX) => {
            return Err(zpp::value_error(
                METHOD,
                2,
                "maxEvents",
                &format!("must be less than or equal to {}", i32::MAX),
            ));
        }
        Some(Value::Int(n)) => n as usize,
        _ => context.ctx.borrow().suitable_max_events(),
    };

    // The watchers with buffered data go first, then the backend is asked
    // without waiting.
    let mut buffered: Vec<(Value, Rc<Watcher>)> = Vec::new();
    if context.buffered_readers.get() {
        for (_, w) in context.watchers.borrow().iter() {
            let ready = !w.watcher.disarmed.get()
                && w.watcher.reads_buffered()
                && has_buffered_data(host, &w.watcher.handle);
            if ready {
                buffered.push((w.object.clone(), w.watcher.clone()));
                if buffered.len() == max_events {
                    break;
                }
            }
        }
    }
    // The blocks C allocates: pointers to the buffered watchers,
    // php_poll_events and the backend's own events.
    let (had, needs) = context
        .ctx
        .borrow()
        .events_block(max_events - buffered.len());
    let fits = (buffered.is_empty() || mem::alloc_check(max_events * 8))
        && mem::alloc_check(max_events * 24)
        && mem::realloc_check(had, needs);
    if !fits {
        return Ok(Value::Null);
    }

    let mut events = Vec::new();
    if buffered.len() < max_events {
        let zero = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let timeout = if buffered.is_empty() {
            timeout.as_ref()
        } else {
            Some(&zero)
        };
        let waited = context
            .ctx
            .borrow_mut()
            .wait(max_events - buffered.len(), timeout);
        match waited {
            Ok(e) => events = e,
            // the buffered data is the result
            Err(PollError::Interrupted) if !buffered.is_empty() => {}
            Err(e) => {
                let class = "Io\\Poll\\FailedPollWaitException";
                return Err(failed(host, class, "Poll wait failed", e));
            }
        }
    }

    let mut out = PhpArray::new();
    for (object, w) in &buffered {
        w.triggered_events.set(READ);
        w.reported.set(true);
        out.push(object.clone());
    }
    let watchers = context.watchers.borrow();
    for e in events {
        let Some(Watching { object, watcher: w }) = watchers.get(e.fd) else {
            continue;
        };
        if w.watched_events.get() & ONESHOT != 0 {
            w.disarmed.set(true);
        }
        if w.reported.get() {
            w.triggered_events.set(w.triggered_events.get() | e.revents);
            continue;
        }
        w.triggered_events.set(e.revents);
        out.push(object.clone());
    }
    drop(watchers);
    for (_, w) in &buffered {
        w.reported.set(false);
        // A one-shot reported from its buffer alone is still armed.
        if w.watched_events.get() & ONESHOT != 0 && !w.disarmed.get() {
            w.disarmed.set(true);
            let _ = context.ctx.borrow_mut().remove(w.fd.get());
        }
    }
    Ok(Value::Array(out))
}

/// `__io_poll_context($method, $this, ...)`: `Io\Poll\Context`.
fn fn_io_poll_context(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = method(args);
    let this = args.get(1).map(deref).unwrap_or(Value::Null);
    let args = &args[2..];
    if method.as_bytes() == b"__construct" {
        context_construct(host, &this, args)?;
        return Ok(Value::Null);
    }
    let Some(context) = object_handlers::payload::<Context>(&this) else {
        return Ok(Value::Null);
    };
    match method.as_bytes() {
        b"add" => context_add(host, &context, args),
        b"wait" => {
            let waited = context_wait(host, &context, args);
            after_wait(host, waited)
        }
        b"getBackend" => {
            let backend = context.ctx.borrow().backend;
            enum_case(host, BACKEND, backend.name())
        }
        _ => Ok(Value::Null),
    }
}

pub(crate) fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__io_poll", fn_io_poll, 1, Some(3)),
            ("__io_poll_watcher", fn_io_poll_watcher, 2, Some(4)),
            ("__io_poll_context", fn_io_poll_context, 2, Some(5)),
        ],
    );
}
