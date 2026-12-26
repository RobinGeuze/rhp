//! main/streams/stream_errors.c (new in php 8.6): the errors a stream
//! operation runs into, collected and reported when the operation ends:
//! as warnings, as one `StreamException`, or not at all, as the context's
//! `stream` options say, then handed to the context's `error_handler` and
//! kept for `stream_last_errors()`.
//!
//! # Operations
//!
//! php brackets the body of each stream function with
//! `php_stream_error_operation_begin()` / `_end()`. Here **a call of such
//! a builtin ([`is_operation`]) is the operation**: nothing marks its
//! beginning, and its end is the flush the VM runs after every builtin
//! that left errors queued (`Vm::flush_stream_diags`, which calls [`end`]).
//! So a call site never begins or ends one; it only adds errors.
//!
//! An error raised by a function that is no operation (`opendir()`,
//! `gzopen()`, an include) belongs to the operation around it (the
//! `fread()` whose user wrapper runs the include); with none, it is one of
//! its own, reported right away. [`add`] and [`settle`] see to that.
//!
//! PHP code that runs inside an operation (a user wrapper's method, a user
//! filter, a notifier, an error handler, a `__toString()`) may run
//! operations of its own. They nest, and never merge. The VM sees to that
//! wherever a builtin runs PHP code (`Vm::enter_php`, with [`enter`] and
//! [`leave`]); a call site does nothing for it.
//!
//! # Adding an error
//!
//! With a host, use [`add`]:
//!
//! ```ignore
//! use crate::main::streams::stream_errors::{self, Code, StreamError, OF_STREAM};
//! // php_stream_wrapper_warn(wrapper, context, options, UnlinkFailed, "%s", ...)
//! stream_errors::add(host, fname, StreamError::warning(Code::UnlinkFailed, "plainfile", msg))?;
//! // php_stream_wrapper_warn_nt(...): "nt" is non-terminating
//! stream_errors::add(host, fname, StreamError::warning(code, "PHP", msg).non_terminating())?;
//! // php_stream_notice(stream, ReadFailed, ...)
//! stream_errors::add(host, fname, StreamError::notice(Code::ReadFailed, OF_STREAM, msg))?;
//! ```
//!
//! * The **code** is the C call's `StreamErrorCode` (the second or third
//!   argument there); [`Code::Generic`] for a site not looked up yet.
//! * An error is **terminating** unless the C name ends in `_nt`: the
//!   operation failed because of it. `StreamException` is thrown only for an
//!   operation with a terminating error.
//! * The **wrapper name** is the wrapper's `wops->label` (`plainfile`,
//!   `PHP`, `http`, `ftp`, `RFC2397`, `user-space`, ...), [`OF_STREAM`] for
//!   `php_stream_warn(stream, ...)` and [`NO_WRAPPER`] where C passes NULL.
//!   [`wrapper_label`] gives it for a URL.
//! * `fname` is the running builtin, as for [`crate::warn`].
//!
//! `add` returns the exception a report threw (an error handler's, or the
//! `StreamException`); pass it on with `?`. Within an operation it returns
//! `Ok` and the exception, if any, is thrown when the builtin returns, so
//! return the function's failure value as php does.
//!
//! Without a host (a wrapper's or ops' method), use [`push`]: the builtin
//! around it reports. `plain_wrapper::push_diag` is `push` for a site that
//! has no code yet: [`Code::Generic`], not terminating.
//!
//! "Failed to open stream: ..." comes from [`crate::open_failed`], with
//! [`Code::OpenFailed`]; `streams::note_wrapper_error` is C's
//! `php_stream_wrapper_log_warn` without REPORT_ERRORS and only gives that
//! message its reason.
//!
//! # Which context
//!
//! The report uses the context of the running builtin, as each C function
//! passes to `_end()`: the resource given for its `$context` parameter if
//! it has one, else the context of the stream it was given first (also
//! when it just closed that stream), else the default context if the
//! request has one ([`Host::stream_error_context`]). A new stream function
//! needs nothing beyond its stub, and its name in [`is_operation`].
//! Outside an operation (a stream closed by `unset()` or at shutdown, a
//! `SplFileObject` method, `proc_open()`) it is the context of the stream
//! the VM was working on.
//!
//! # Plain warnings
//!
//! `php_error_docref()` calls that php 8.6 left alone inside stream
//! functions ("Unable to find the wrapper", "Failed to seek to position")
//! stay [`crate::warn`]: they are printed at once in every mode, before the
//! errors collected so far.
//!
//! Until every site is written as [`add`], `warn` itself tells the two
//! apart by function and text (`diag::stream_error_code`) and adds what is
//! a stream error, mostly as [`Code::Generic`]; notices are told by their
//! text (`diag::stream_notice_code`). A converted site leaves
//! that table alone; the table goes when no stream function calls `warn`
//! for a stream error.

use std::cell::{Cell, RefCell};

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, PhpArray, Thrown, Value};

use crate::{Host, E_NOTICE, E_WARNING};

/// stream_errors.stub.php's classes.
pub const PRELUDE_PHP: &str = include_str!("prelude.php");

/// `StreamErrorCode`: the case's 1-based position is the code a
/// `StreamException` carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Code {
    // General errors
    None = 1,
    Generic,
    // I/O operation errors
    ReadFailed,
    WriteFailed,
    SeekFailed,
    SeekNotSupported,
    FlushFailed,
    TruncateFailed,
    ConnectFailed,
    BindFailed,
    ListenFailed,
    AcceptFailed,
    NotWritable,
    NotReadable,
    // File system operations
    Disabled,
    NotFound,
    PermissionDenied,
    AlreadyExists,
    InvalidPath,
    PathTooLong,
    OpenFailed,
    CreateFailed,
    DupFailed,
    UnlinkFailed,
    RenameFailed,
    MkdirFailed,
    RmdirFailed,
    StatFailed,
    MetaFailed,
    ChmodFailed,
    ChownFailed,
    CopyFailed,
    TouchFailed,
    InvalidMode,
    InvalidMeta,
    ModeNotSupported,
    Readonly,
    RecursionDetected,
    // Wrapper/protocol operations
    NotImplemented,
    NoOpener,
    PersistentNotSupported,
    WrapperNotFound,
    WrapperDisabled,
    ProtocolUnsupported,
    WrapperRegistrationFailed,
    WrapperUnregistrationFailed,
    WrapperRestorationFailed,
    // Filter operations
    FilterNotFound,
    FilterFailed,
    // Cast/conversion operations
    CastFailed,
    CastNotSupported,
    MakeSeekableFailed,
    BufferedDataLost,
    // Network/socket operations
    NetworkSendFailed,
    NetworkRecvFailed,
    SslNotSupported,
    ResumptionFailed,
    SocketPathTooLong,
    OobNotSupported,
    ProtocolError,
    InvalidUrl,
    InvalidResponse,
    InvalidHeader,
    InvalidParam,
    RedirectLimit,
    AuthFailed,
    TimeOut,
    // Encoding/decoding/archiving operations
    ArchivingFailed,
    EncodingFailed,
    DecodingFailed,
    InvalidFormat,
    // Resource/allocation operations
    AllocationFailed,
    TemporaryFileFailed,
    // Locking operations
    LockFailed,
    LockNotSupported,
    // Userspace stream operations
    UserspaceNotImplemented,
    UserspaceInvalidReturn,
    UserspaceCallFailed,
}

/// `zend_enum_StreamErrorCode_case_names`.
#[rustfmt::skip]
const CASE_NAMES: [&str; 78] = [
    "None",
    "Generic",
    "ReadFailed",
    "WriteFailed",
    "SeekFailed",
    "SeekNotSupported",
    "FlushFailed",
    "TruncateFailed",
    "ConnectFailed",
    "BindFailed",
    "ListenFailed",
    "AcceptFailed",
    "NotWritable",
    "NotReadable",
    "Disabled",
    "NotFound",
    "PermissionDenied",
    "AlreadyExists",
    "InvalidPath",
    "PathTooLong",
    "OpenFailed",
    "CreateFailed",
    "DupFailed",
    "UnlinkFailed",
    "RenameFailed",
    "MkdirFailed",
    "RmdirFailed",
    "StatFailed",
    "MetaFailed",
    "ChmodFailed",
    "ChownFailed",
    "CopyFailed",
    "TouchFailed",
    "InvalidMode",
    "InvalidMeta",
    "ModeNotSupported",
    "Readonly",
    "RecursionDetected",
    "NotImplemented",
    "NoOpener",
    "PersistentNotSupported",
    "WrapperNotFound",
    "WrapperDisabled",
    "ProtocolUnsupported",
    "WrapperRegistrationFailed",
    "WrapperUnregistrationFailed",
    "WrapperRestorationFailed",
    "FilterNotFound",
    "FilterFailed",
    "CastFailed",
    "CastNotSupported",
    "MakeSeekableFailed",
    "BufferedDataLost",
    "NetworkSendFailed",
    "NetworkRecvFailed",
    "SslNotSupported",
    "ResumptionFailed",
    "SocketPathTooLong",
    "OobNotSupported",
    "ProtocolError",
    "InvalidUrl",
    "InvalidResponse",
    "InvalidHeader",
    "InvalidParam",
    "RedirectLimit",
    "AuthFailed",
    "TimeOut",
    "ArchivingFailed",
    "EncodingFailed",
    "DecodingFailed",
    "InvalidFormat",
    "AllocationFailed",
    "TemporaryFileFailed",
    "LockFailed",
    "LockNotSupported",
    "UserspaceNotImplemented",
    "UserspaceInvalidReturn",
    "UserspaceCallFailed",
];

impl Code {
    /// The enum case's name.
    pub fn name(self) -> &'static str {
        CASE_NAMES[self as usize - 1]
    }
}

/// `PHP_STREAM_ERROR_WRAPPER_DEFAULT_NAME`: the wrapper name of an error no
/// wrapper raised.
pub const NO_WRAPPER: &str = ":na";
/// The wrapper name of an error on a stream (`php_stream_warn(stream, ...)`)
/// raised by code that doesn't know which wrapper opened it: the report
/// takes the name from the stream the running builtin was given, `stream`
/// when no wrapper opened that one.
pub const OF_STREAM: &str = "";
/// `PHP_STREAM_ERROR_MAX_DEPTH`.
const MAX_DEPTH: usize = 1000;

/// What a queued message is: host-less code also queues diagnostics that
/// are no stream errors. Those are printed in every mode, and neither
/// handed to a handler nor stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Stream,
    /// `php_error_docref()`.
    Docref,
    /// `zend_error()`: no function name in front.
    Plain,
}

/// One error (`php_stream_error_entry`).
#[derive(Clone, Debug)]
pub struct StreamError {
    pub code: Code,
    /// `E_WARNING` or `E_NOTICE`.
    pub severity: i64,
    /// The operation failed because of it.
    pub terminating: bool,
    pub wrapper: &'static str,
    pub message: Vec<u8>,
    pub kind: Kind,
}

impl StreamError {
    /// `php_stream_warn` / `php_stream_wrapper_warn`: a terminating warning.
    pub fn warning(code: Code, wrapper: &'static str, message: impl Into<Vec<u8>>) -> StreamError {
        StreamError {
            code,
            severity: E_WARNING,
            terminating: true,
            wrapper,
            message: message.into(),
            kind: Kind::Stream,
        }
    }

    /// `php_stream_notice`: php's notices are non-terminating.
    pub fn notice(code: Code, wrapper: &'static str, message: impl Into<Vec<u8>>) -> StreamError {
        StreamError {
            severity: E_NOTICE,
            terminating: false,
            ..StreamError::warning(code, wrapper, message)
        }
    }

    /// The `_nt` variants.
    pub fn non_terminating(self) -> StreamError {
        StreamError {
            terminating: false,
            ..self
        }
    }
}

/// The label of the wrapper that serves `path` (`wrapper->wops->label`):
/// the plain-files one for a path without a scheme, or with one no wrapper
/// has.
pub fn wrapper_label(host: &dyn Host, path: &[u8]) -> &'static str {
    if super::userspace::locate(host, path).is_some() {
        return "user-space";
    }
    match &super::split_scheme(path).0.to_ascii_lowercase()[..] {
        b"php" => "PHP",
        b"http" | b"https" => "http",
        b"ftp" | b"ftps" => "ftp",
        b"glob" => "glob",
        b"phar" => "phar",
        b"compress.zlib" => "ZLIB",
        b"compress.bzip2" => "BZip2",
        b"zip" => "zip wrapper",
        _ if super::is_data_url(path) => "RFC2397",
        _ => "plainfile",
    }
}

/// Whether builtin `name` runs as an operation: the functions of
/// ext/standard/file.c and streamsfuncs.c that call
/// `php_stream_error_operation_begin()`, and their aliases. (By length:
/// asked for each callback a builtin runs.)
pub fn is_operation(name: &str) -> bool {
    match name.len() {
        4 => matches!(name, "file" | "feof" | "copy"),
        5 => matches!(
            name,
            "flock"
                | "fopen"
                | "popen"
                | "fgets"
                | "fgetc"
                | "fputs"
                | "ftell"
                | "fseek"
                | "mkdir"
                | "rmdir"
                | "fsync"
                | "fstat"
                | "fread"
        ),
        6 => matches!(
            name,
            "fclose" | "pclose" | "fscanf" | "fwrite" | "fflush" | "rewind" | "rename" | "unlink"
        ),
        7 => matches!(name, "tmpfile" | "fputcsv" | "fgetcsv"),
        8 => matches!(name, "readfile"),
        9 => matches!(name, "fpassthru" | "fdatasync" | "ftruncate"),
        13 => matches!(name, "get_meta_tags" | "stream_select" | "stream_isatty"),
        15 => matches!(
            name,
            "stream_get_line" | "set_file_buffer" | "stream_is_local"
        ),
        17 => matches!(
            name,
            "file_get_contents" | "file_put_contents" | "socket_get_status"
        ),
        18 => matches!(
            name,
            "stream_socket_pair" | "stream_set_timeout" | "socket_set_timeout"
        ),
        19 => matches!(
            name,
            "stream_get_contents" | "stream_set_blocking" | "socket_set_blocking"
        ),
        20 => matches!(
            name,
            "stream_socket_client"
                | "stream_socket_server"
                | "stream_socket_accept"
                | "stream_socket_sendto"
                | "stream_get_meta_data"
                | "stream_supports_lock"
        ),
        21 => matches!(name, "stream_copy_to_stream" | "stream_set_chunk_size"),
        22 => matches!(
            name,
            "stream_socket_get_name"
                | "stream_socket_recvfrom"
                | "stream_set_read_buffer"
                | "stream_socket_shutdown"
        ),
        23 => matches!(name, "stream_set_write_buffer"),
        27 => matches!(name, "stream_socket_enable_crypto"),
        _ => false,
    }
}

/// What was going on when PHP code was entered.
struct Level {
    /// The errors the running builtin had collected.
    errors: Vec<StreamError>,
    /// It is an operation (and was not refused).
    op: bool,
    /// [`State::outside`] of the running builtin.
    outside: bool,
}

/// `FG(stream_error_state)`.
struct State {
    /// The running builtin's errors.
    errors: Vec<StreamError>,
    /// The running builtin's operation has not begun (its arguments are
    /// being converted) or is over (it is being reported).
    outside: bool,
    /// The builtins around it, outermost first.
    levels: Vec<Level>,
    /// The operations among `levels` (`operation_depth`).
    depth: usize,
    /// `operation_floor`: the levels below it are out of reach while a
    /// report runs.
    floor: usize,
    /// `stored_errors`, the latest last.
    stored: Vec<Vec<StreamError>>,
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State {
            errors: Vec::new(),
            outside: false,
            levels: Vec::new(),
            depth: 0,
            floor: 0,
            stored: Vec::new(),
        })
    };
    /// Whether `State::errors` is non-empty: read after every builtin.
    static PENDING: Cell<bool> = const { Cell::new(false) };
}

/// `php_stream_error_state_cleanup`, for a new request.
pub(crate) fn reset_state() {
    PENDING.with(|p| p.set(false));
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.errors.clear();
        s.outside = false;
        s.levels.clear();
        s.stored.clear();
        s.depth = 0;
        s.floor = 0;
    });
}

/// Whether the running builtin has collected errors.
#[inline]
pub fn pending() -> bool {
    PENDING.with(|p| p.get())
}

/// What [`pending`] reads.
pub fn pending_flag() -> &'static Cell<bool> {
    PENDING.with(|p| {
        // SAFETY: a `const`-initialised thread-local without a destructor
        // stays valid, at a fixed address, until the thread exits; the
        // engine using it is tied to this thread.
        unsafe { &*(p as *const Cell<bool>) }
    })
}

/// Collect an error for the running builtin's operation. Code with a host
/// uses [`add`], which also serves a function that is no operation.
pub fn push(e: StreamError) {
    // (a stream closed as the thread ends has nobody to tell)
    let _ = STATE.try_with(|s| s.borrow_mut().errors.push(e));
    let _ = PENDING.try_with(|p| p.set(true));
}

/// Queue a diagnostic of `level` that has no code yet, or is no stream
/// error.
pub fn push_kind(kind: Kind, severity: i64, message: Vec<u8>) {
    push(StreamError {
        kind,
        severity,
        ..StreamError::warning(Code::Generic, OF_STREAM, message).non_terminating()
    });
}

/// The collected errors, taken without a report
/// (`php_stream_error_operation_abort`).
pub fn abort() -> Vec<StreamError> {
    PENDING.with(|p| p.set(false));
    STATE.with(|s| std::mem::take(&mut s.borrow_mut().errors))
}

/// Raise a stream error from builtin `fname` (see the module's
/// documentation).
pub fn add(host: &mut dyn Host, fname: &str, e: StreamError) -> Result<(), Thrown> {
    push(e);
    settle(host, fname)
}

/// Errors were [`push`]ed for `fname` by code without a host: report them
/// now unless its operation's end will.
pub fn settle(host: &mut dyn Host, fname: &str) -> Result<(), Thrown> {
    if !pending() {
        return Ok(());
    }
    if !crate::diag::eh_throwing() && host.defers_stream_errors(fname) {
        return Ok(());
    }
    end(host, fname)
}

/// PHP code is about to run inside a builtin, `op` if that one is an
/// operation: a stream function it calls is an operation of its own. Undone
/// by [`leave`].
pub fn enter(host: &mut dyn Host, op: Option<&str>) {
    let op = op.filter(|_| !STATE.with(|s| s.borrow().outside));
    let depth = STATE.with(|s| s.borrow().depth);
    if let Some(fname) = op.filter(|_| depth >= MAX_DEPTH) {
        // php refused to begin it: its errors go to the one around it
        let m = format!(
            "{fname}(): Stream error operation depth exceeded ({depth}), possible infinite recursion"
        );
        let was = set_outside(true);
        host.raise_diagnostic(E_WARNING, m.as_bytes());
        set_outside(was);
    }
    enter_level(op.is_some() && depth < MAX_DEPTH);
}

/// Say whether the running builtin is outside its operation, for PHP code
/// that runs meanwhile; returns what it was.
pub fn set_outside(outside: bool) -> bool {
    STATE.with(|s| std::mem::replace(&mut s.borrow_mut().outside, outside))
}

fn enter_level(op: bool) {
    PENDING.with(|p| p.set(false));
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let errors = std::mem::take(&mut s.errors);
        let outside = std::mem::take(&mut s.outside);
        s.depth += op as usize;
        s.levels.push(Level {
            errors,
            op,
            outside,
        });
    });
}

/// The PHP code [`enter`] announced returned.
pub fn leave() {
    let some = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(mut l) = s.levels.pop() {
            s.depth -= l.op as usize;
            s.outside = l.outside;
            // what no builtin reported
            l.errors.append(&mut s.errors);
            s.errors = l.errors;
        }
        !s.errors.is_empty()
    });
    PENDING.with(|p| p.set(some));
}

/// Print the queued diagnostics of builtin `fname` that are no stream
/// errors: php raises those at once.
pub(crate) fn flush_plain(host: &mut dyn Host, fname: &str) {
    let plain: Vec<StreamError> = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if s.errors.iter().all(|e| e.kind == Kind::Stream) {
            return Vec::new();
        }
        let all = std::mem::take(&mut s.errors);
        let (stream, plain) = all.into_iter().partition(|e| e.kind == Kind::Stream);
        s.errors = stream;
        PENDING.with(|p| p.set(!s.errors.is_empty()));
        plain
    });
    for e in plain {
        let origin = (e.kind == Kind::Docref).then_some(fname);
        print(host, origin, e.severity, &e.message);
    }
}

/// `php_stream_error_operation_end`: report what builtin `fname`
/// collected. Throws the exception a report left pending (or one that was
/// already).
pub fn end(host: &mut dyn Host, fname: &str) -> Result<(), Thrown> {
    end_as(host, fname, None);
    host.take_pending_throw().map_or(Ok(()), Err)
}

/// [`end`] while `exit` unwinds: errors of the levels in `hidden` (a user
/// error handler would take them, and no PHP code runs any more) are not
/// shown.
pub fn end_at_exit(host: &mut dyn Host, fname: &str, hidden: i64) {
    end_as(host, fname, Some(hidden));
}

fn end_as(host: &mut dyn Host, fname: &str, exiting: Option<i64>) {
    flush_plain(host, fname);
    let mut errors = abort();
    if errors.is_empty() {
        return;
    }
    let operation = host.runs_stream_operation(fname);
    if errors.iter().any(|e| e.wrapper == OF_STREAM) {
        let label = host.stream_error_wrapper().unwrap_or("stream");
        for e in errors.iter_mut().filter(|e| e.wrapper == OF_STREAM) {
            e.wrapper = label;
        }
    }
    let refused = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let refused = operation && s.depth >= MAX_DEPTH;
        if refused || !operation {
            // no operation of its own: they are the outer one's
            let floor = s.floor;
            if let Some(l) = s.levels[floor..].iter_mut().rev().find(|l| l.op) {
                l.errors.append(&mut errors);
            }
        }
        refused
    });
    if errors.is_empty() || refused {
        return;
    }
    if operation {
        return report(host, fname, errors, exiting);
    }
    // php_stream_wrapper_error_internal: each is an operation of its own
    for e in errors {
        report(host, fname, vec![e], exiting);
    }
}

/// `StreamErrorStore`, with `Auto` decided.
#[derive(Clone, Copy, PartialEq)]
enum Store {
    None,
    NonTerminating,
    Terminating,
    All,
}

/// `StreamErrorMode`.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Error,
    Exception,
    Silent,
}

/// The case name of a `stream` context option holding an `enum`; a value
/// of another type throws php's TypeError.
fn enum_option(host: &mut dyn Host, opts: &PhpArray, name: &str, class: &str) -> Option<Vec<u8>> {
    let v = deref(opts.get(&ArrayKey::from_bytes(name.as_bytes()))?);
    let ours = matches!(v, Value::Object(_))
        && host
            .object_class_name(&v)
            .is_some_and(|c| c == class.as_bytes());
    if !ours {
        host.set_pending_throw(Thrown::type_error(format!(
            "stream context option '{name}' must be of type {class}"
        )));
        return None;
    }
    match host.object_prop(&v, b"name") {
        Some(Value::Str(s)) => Some(s.as_bytes().to_vec()),
        _ => None,
    }
}

/// The part of `_end()` after the operation was popped: report by the
/// context's mode, call its handler, store.
fn report(host: &mut dyn Host, fname: &str, errors: Vec<StreamError>, exiting: Option<i64>) {
    // (a builtin that serves a method of a prelude class, unless it named the
    // method itself; an include in a closure, `{closure:A::f():3}`, goes by
    // its own name)
    let active = host.active_function_name();
    let named = fname.contains("::");
    let fname = if !named && active.contains("::") && !active.contains("{closure") {
        &active
    } else {
        fname
    };
    // (the value holds the context while its handler runs)
    let ctx = host.stream_error_context();
    let opts = match ctx.as_ref().map(|c| host.stream_context_options(c)) {
        Some(Value::Array(a)) => match a.get(&ArrayKey::from_bytes(b"stream")).map(deref) {
            Some(Value::Array(o)) => o,
            _ => PhpArray::new(),
        },
        _ => PhpArray::new(),
    };
    let mode = match enum_option(host, &opts, "error_mode", "StreamErrorMode").as_deref() {
        Some(b"Exception") => Mode::Exception,
        Some(b"Silent") => Mode::Silent,
        _ => Mode::Error,
    };
    let store = match enum_option(host, &opts, "error_store", "StreamErrorStore").as_deref() {
        Some(b"None") => Store::None,
        Some(b"NonTerminating") => Store::NonTerminating,
        Some(b"Terminating") => Store::Terminating,
        Some(b"All") => Store::All,
        _ => match mode {
            Mode::Error => Store::None,
            Mode::Exception => Store::NonTerminating,
            Mode::Silent => Store::All,
        },
    };

    // The operation is over: what a handler runs is not nested in it, and
    // the operations around it are out of reach.
    enter_level(false);
    set_outside(true);
    let floor = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let n = s.levels.len();
        std::mem::replace(&mut s.floor, n)
    });
    let hidden = exiting.unwrap_or(0);
    for e in errors.iter().filter(|e| e.severity & hidden == 0) {
        if mode == Mode::Error {
            print(host, Some(fname), e.severity, &e.message);
        }
    }
    if exiting.is_none() {
        if mode == Mode::Exception && errors.iter().any(|e| e.terminating) {
            throw(host, &errors);
        }
        if let Some(h) = opts.get(&ArrayKey::from_bytes(b"error_handler")) {
            call_handler(host, &deref(h), &errors);
        }
    }
    STATE.with(|s| s.borrow_mut().floor = floor);
    leave();

    if store == Store::None {
        return;
    }
    let kept: Vec<StreamError> = errors
        .into_iter()
        .filter(|e| store == Store::All || e.terminating == (store == Store::Terminating))
        .collect();
    if !kept.is_empty() {
        STATE.with(|s| s.borrow_mut().stored.push(kept));
    }
}

/// `php_error_docref(NULL, level, "%s", msg)` from builtin `fname` (none:
/// `zend_error`) in a report: an exception stays pending, and the errors
/// after it are still raised.
fn print(host: &mut dyn Host, fname: Option<&str>, level: i64, msg: &[u8]) {
    let end = msg.iter().position(|&c| c == 0).unwrap_or(msg.len());
    let msg = &msg[..end];
    let full = match fname {
        Some(f) => [f.as_bytes(), b"(): ", msg].concat(),
        None => msg.to_vec(),
    };
    match crate::diag::eh_throw(host, level, &full) {
        Some(Err(t)) => host.set_pending_throw(t),
        Some(Ok(())) => {}
        // the host's own docref knows a method, an include and a shutdown
        None if fname.is_some_and(|f| f == host.active_function_name()) => {
            if let Err(t) = host.docref_diagnostic(level, msg) {
                host.set_pending_throw(t);
            }
        }
        None => host.raise_diagnostic(level, &full),
    }
}

/// `php_stream_error_create_array`: a list of `StreamError` objects.
fn error_objects(host: &mut dyn Host, errors: &[StreamError]) -> Value {
    let mut out = PhpArray::new();
    for e in errors {
        let code =
            match host.class_constant_eval(b"StreamErrorCode", e.code.name().as_bytes(), true) {
                Ok(Some(v)) => v,
                _ => Value::Null,
            };
        let props = vec![
            (b"code".to_vec(), code),
            (b"message".to_vec(), Value::str(&e.message)),
            (b"wrapperName".to_vec(), Value::str(e.wrapper)),
            (b"severity".to_vec(), Value::Int(e.severity)),
            (b"terminating".to_vec(), Value::Bool(e.terminating)),
        ];
        if let Some(o) = host.instantiate(b"StreamError", props) {
            out.push(o);
        }
    }
    Value::Array(out)
}

/// `php_stream_throw_exception_with_errors`.
fn throw(host: &mut dyn Host, errors: &[StreamError]) {
    let first = &errors[0];
    let props = vec![
        (b"message".to_vec(), Value::str(&first.message)),
        (b"code".to_vec(), Value::Int(first.code as i64)),
    ];
    let Some(ex) = host.instantiate(b"StreamException", props) else {
        return;
    };
    let list = error_objects(host, errors);
    if let Err(t) = host.reflect_set_prop(&ex, b"StreamException", b"errors", list) {
        host.set_pending_throw(t);
    }
    if let Value::Object(o) = ex {
        host.set_pending_throw(Thrown::Object(o));
    }
}

/// `php_stream_call_error_handler`.
fn call_handler(host: &mut dyn Host, handler: &Value, errors: &[StreamError]) {
    if let Some(why) = host.callable_error(handler) {
        let e = why.type_error(host, "stream error handler must be a valid callback, ");
        host.set_pending_throw(e);
        return;
    }
    // zend_call_function does nothing while an exception is pending
    if host.has_pending_throw() {
        return;
    }
    let list = error_objects(host, errors);
    if let Err(t) = host.call_callable(handler, &[list]) {
        host.set_pending_throw(t);
    }
}

/// `stream_last_errors(): array`: the errors of the latest operation that
/// stored any.
fn fn_stream_last_errors(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let last = STATE.with(|s| s.borrow().stored.last().cloned());
    Ok(error_objects(host, &last.unwrap_or_default()))
}

/// `stream_clear_errors(): void`.
fn fn_stream_clear_errors(_host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    STATE.with(|s| s.borrow_mut().stored.clear());
    Ok(Value::Null)
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("stream_last_errors", fn_stream_last_errors),
            ("stream_clear_errors", fn_stream_clear_errors),
        ],
    );
}

#[cfg(test)]
mod tests;
