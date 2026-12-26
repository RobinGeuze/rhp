//! php_error_docref-style diagnostics raised from builtins. Messages are
//! bytes, as php's are: a file name or argument quoted in one goes out as
//! given, never UTF-8-checked.

use crate::main::streams;
use crate::main::streams::stream_errors::{self, Code, StreamError, NO_WRAPPER, OF_STREAM};
use crate::{Host, Thrown, E_DEPRECATED, E_NOTICE, E_WARNING};

/// `fname(): msg`, php_error_docref's prefix.
fn docref(fname: &str, msg: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(fname.len() + 4 + msg.len());
    m.extend_from_slice(fname.as_bytes());
    m.extend_from_slice(b"(): ");
    m.extend_from_slice(msg);
    m
}

/// The code of a stream warning that a stream function raises with
/// [`warn`]: `None` for the ones php raises with php_error_docref.
///
/// A stopgap for the sites not yet written as [`stream_errors::add`] with
/// their own code and wrapper; it goes when the last of them is.
fn stream_error_code(fname: &str, msg: &[u8]) -> Option<Code> {
    let starts = |t: &str| msg.starts_with(t.as_bytes());
    if starts("Failed to open directory") || starts("Failed to open stream: ") {
        return Some(Code::OpenFailed);
    }
    if starts("Stream does not support seeking") {
        return Some(Code::SeekNotSupported);
    }
    if starts("Cannot represent a stream of type ") {
        return Some(Code::CastNotSupported);
    }
    if starts("This stream does not support SSL/crypto") {
        return Some(Code::SslNotSupported);
    }
    const DOCREF: [&str; 24] = [
        // file.c
        "Failed to seek to position ",
        "Exclusive locks ",
        "content truncated from ",
        "Only ",
        "Failed to write ",
        "cannot close the provided stream",
        "Unable to locate stream wrapper",
        "Cannot rename a file across wrapper types",
        "Can't fsync this stream!",
        "Can't truncate this stream!",
        "The first argument to copy() ",
        "The second argument to copy() ",
        // streamsfuncs.c, network.c
        "Failed to create sockets: ",
        "Failed to open stream from socketpair",
        "Failed to parse `",
        "Unable to select ",
        "Failed to resolve `",
        "Failed to bind to ",
        "Invalid IP Address: ",
        "You MUST recompile PHP ",
        "php_network_getaddresses: ",
        // streams.c, filter.c
        "Stream filter ",
        "Unable to find the wrapper ",
        "File name is longer than ",
    ];
    const DOCREF_WITHIN: [&str; 4] = [
        " wrapper does not support renaming",
        " does not allow unlinking",
        " wrapper is disabled in the server configuration",
        "open_basedir restriction in effect",
    ];
    let within = |t: &&str| msg.windows(t.len()).any(|w| w == t.as_bytes());
    let docref = fname == "popen"
        || (starts("Unable to connect to ") && fname.starts_with("stream_socket_"))
        || DOCREF.iter().any(|t| starts(t))
        || DOCREF_WITHIN.iter().any(within);
    (stream_errors::is_operation(fname) && !docref).then_some(Code::Generic)
}

/// The stream error in `msg`, a notice that a stream function (which
/// `msg` names) raised with [`notice`] or [`Host::emit_diagnostic`]: a
/// stopgap like [`stream_error_code`].
pub(crate) fn stream_notice(level: i64, msg: &[u8]) -> Option<(String, StreamError)> {
    if level != E_NOTICE {
        return None;
    }
    let at = msg.windows(4).position(|w| w == b"(): ")?;
    let fname = std::str::from_utf8(&msg[..at]).ok()?;
    if !stream_errors::is_operation(fname) {
        return None;
    }
    let text = &msg[at + 4..];
    const FAILED: &[u8] = b" bytes failed with errno=";
    let failed = text.windows(FAILED.len()).any(|w| w == FAILED);
    let e = if failed && text.starts_with(b"Read of ") {
        StreamError::notice(Code::ReadFailed, OF_STREAM, text)
    } else if failed && text.starts_with(b"Send of ") {
        // (a warning now; the transport's stream has no wrapper)
        StreamError::warning(Code::NetworkSendFailed, "stream", text)
    } else {
        return None;
    };
    Some((fname.to_string(), e))
}

/// Whether stream function `fname` raises php_error_docref warning `msg`
/// outside its operation: before it begins or, mostly, after it ended.
/// Another stopgap: a site that is converted calls [`stream_errors::end`]
/// where php does and marks what follows with
/// [`stream_errors::set_outside`].
fn outside_operation(fname: &str, msg: &[u8]) -> bool {
    const STARTS: [&str; 13] = [
        // file.c
        "Failed to seek to position ",
        "Exclusive locks are not supported ",
        "cannot close the provided stream",
        "Unable to locate stream wrapper",
        "Cannot rename a file across wrapper types",
        "Can't fsync this stream!",
        "Can't truncate this stream!",
        // streamsfuncs.c
        "Failed to create sockets: ",
        "Failed to open stream from socketpair",
        "Unable to connect to ",
        "Failed to parse `",
        "Unable to select ",
        "You MUST recompile PHP ",
    ];
    const WITHIN: [&str; 2] = [
        " wrapper does not support renaming",
        " does not allow unlinking",
    ];
    stream_errors::is_operation(fname)
        && (STARTS.iter().any(|t| msg.starts_with(t.as_bytes()))
            || WITHIN
                .iter()
                .any(|t| msg.windows(t.len()).any(|w| w == t.as_bytes())))
}

/// `php_error_docref(NULL, E_WARNING, msg)` from builtin `fname`; a stream
/// function's own warning is collected as a stream error (with code
/// Generic where the text does not tell).
pub fn warn(
    host: &mut dyn Host,
    fname: &str,
    msg: &(impl AsRef<[u8]> + ?Sized),
) -> Result<(), Thrown> {
    if let Some(code) = stream_error_code(fname, msg.as_ref()) {
        let e = StreamError::warning(code, OF_STREAM, msg.as_ref());
        return stream_errors::add(host, fname, e);
    }
    // An exception that is pending already stays so: php's function goes on.
    let mut pending = host.has_pending_throw();
    let outside = outside_operation(fname, msg.as_ref());
    if stream_errors::pending() {
        // php raised what is queued and no stream error before this one
        stream_errors::flush_plain(host, fname);
        if outside {
            if let Err(t) = stream_errors::end(host, fname) {
                host.set_pending_throw(t);
                pending = true;
            }
        }
    }
    let was = outside.then(|| stream_errors::set_outside(true));
    let r = host.emit_diagnostic(E_WARNING, &docref(fname, msg.as_ref()));
    if let Some(was) = was {
        stream_errors::set_outside(was);
    }
    match r {
        Err(t) if pending => {
            host.set_pending_throw(t);
            Ok(())
        }
        r => r,
    }
}

/// A step of builtin `fname` that may have queued stream errors is over:
/// they are reported now, or when the operation `fname` is ends (see
/// [`stream_errors::settle`]).
pub fn flush_stream_diags(host: &mut dyn Host, fname: &str) -> Result<(), Thrown> {
    stream_errors::settle(host, fname)
}

thread_local! {
    /// [`locate_url`] already warned about an unknown wrapper for the open
    /// that may now fail.
    static UNKNOWN_WRAPPER_WARNED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether `scheme` names a registered wrapper (as written: php's hash is
/// case-sensitive, the lowercase retry is the caller's).
pub(crate) fn wrapper_registered(host: &dyn Host, scheme: &[u8]) -> bool {
    host.stream_wrapper_schemes().iter().any(|s| s == scheme)
}

/// `php_stream_locate_url_wrapper(path)` from builtin `fname`, with its
/// "Unable to find the wrapper" warning.
pub fn locate_url(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
) -> Result<streams::Located, Thrown> {
    UNKNOWN_WRAPPER_WARNED.with(|w| w.set(false));
    let located = streams::locate_url_wrapper(path, |s| wrapper_registered(host, s));
    if let streams::Located::Unknown(name) = &located {
        let mut m = b"Unable to find the wrapper \"".to_vec();
        m.extend_from_slice(name);
        m.extend_from_slice(b"\" - did you forget to enable it when you configured PHP?");
        warn(host, fname, &m)?;
        UNKNOWN_WRAPPER_WARNED.with(|w| w.set(true));
    }
    Ok(located)
}

/// The wrapper lookup of `php_stream_open_wrapper_ex(path, REPORT_ERRORS)`
/// from builtin `fname`: the path the stream layer should open (a
/// `file://` URL as its local path, an unknown wrapper's path as the plain
/// file php falls back to), or `None` after php's warnings when no wrapper
/// fits.
pub fn locate_for_open(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
) -> Result<Option<Vec<u8>>, Thrown> {
    let located = locate_url(host, fname, path)?;
    if matches!(located, streams::Located::Wrapper(_))
        && streams::is_data_url(path)
        && streams::userspace::locate(host, path).is_none()
        && !streams::userspace::ini_on(host, b"allow_url_fopen")
    {
        url_refused(host, fname, path, "allow_url_fopen")?;
        return Ok(None);
    }
    if matches!(
        located,
        streams::Located::Plain(_) | streams::Located::Unknown(_)
    ) && !wrapper_registered(host, b"file")
    {
        // php falls back on the plain-files wrapper, which is unregistered
        UNKNOWN_WRAPPER_WARNED.with(|w| w.set(false));
        let msg = "file:// wrapper is disabled in the server configuration";
        stream_errors::push(StreamError::warning(Code::Disabled, "plainfile", msg));
        no_wrapper(host, fname)?;
        return Ok(None);
    }
    if matches!(
        located,
        streams::Located::Plain(_) | streams::Located::Unknown(_)
    ) && crate::main::fopen_wrappers::active()
    {
        // php_plain_files_stream_opener's open_basedir check
        let local = match &located {
            streams::Located::Plain(_) => streams::file_path(path),
            _ => path,
        };
        UNKNOWN_WRAPPER_WARNED.with(|w| w.set(false));
        if !crate::main::fopen_wrappers::check_open(host, fname, local)? {
            return Ok(None);
        }
    }
    Ok(match located {
        // the stream layer takes a file:// prefix off itself
        streams::Located::Plain(_) => Some(path.to_vec()),
        // php://input and php://output keep the uri as given.
        streams::Located::Wrapper(_)
            if path.eq_ignore_ascii_case(b"php://input")
                || path.eq_ignore_ascii_case(b"php://output") =>
        {
            Some(path.to_vec())
        }
        streams::Located::Wrapper(p) => Some(p),
        streams::Located::Unknown(_) => Some(crate::zend::virtual_cwd::expand_local(path)),
        streams::Located::RemoteHost => {
            let mut m = b"Remote host file access not supported, ".to_vec();
            m.extend_from_slice(path);
            stream_errors::push(StreamError::warning(
                Code::ProtocolUnsupported,
                "plainfile",
                m,
            ));
            no_wrapper(host, fname)?;
            None
        }
    })
}

/// php_stream_locate_url_wrapper's refusal of a URL wrapper (is_url) while
/// ini setting `off` is, and the failed open.
pub(crate) fn url_refused(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
    off: &str,
) -> Result<(), Thrown> {
    let n = path.iter().position(|&b| b == b':').unwrap_or(0);
    let msg = [
        &path[..n],
        b":// wrapper is disabled in the server configuration by ",
        off.as_bytes(),
        b"=0",
    ];
    warn(host, fname, &msg.concat())?;
    no_wrapper(host, fname)
}

/// No wrapper opens the path: php_stream_open_wrapper_ex's error for it.
fn no_wrapper(host: &mut dyn Host, fname: &str) -> Result<(), Thrown> {
    let msg = "Failed to open stream: no suitable wrapper could be found";
    stream_errors::add(
        host,
        fname,
        StreamError::warning(Code::OpenFailed, NO_WRAPPER, msg),
    )
}

/// php_stream_open_wrapper's failure report for `path` from builtin
/// `fname`: "Failed to open stream:" with what the wrapper logged, or the
/// errno the failing syscall recorded (see [`streams::note_errno`]). An
/// unknown wrapper is reported first, unless [`locate_url`] did. `path`
/// only tells which wrapper failed; no warning names it.
pub fn open_failed(host: &mut dyn Host, fname: &str, path: &[u8]) -> Result<(), Thrown> {
    // php_stream_display_wrapper_errors: nothing once an exception is thrown
    if host.has_pending_throw() {
        streams::take_wrapper_error();
        return Ok(());
    }
    let scheme = streams::split_scheme(path).0.to_ascii_lowercase();
    let known = host.stream_wrapper_schemes();
    let mut label = stream_errors::wrapper_label(host, path);
    let served = matches!(&scheme[..], b"php" | b"http" | b"https" | b"data" | b"glob")
        || known.iter().any(|k| k.eq_ignore_ascii_case(&scheme));
    // (`compress.zlib://unknown://` fails as itself)
    let unknown =
        UNKNOWN_WRAPPER_WARNED.with(|w| w.replace(false)) && !(served && scheme != b"file");
    let reason = if unknown {
        // locate_url warned; the plain open's errno is the reason
        label = "plainfile";
        streams::last_strerror().into_bytes()
    } else if let Some(msg) = streams::take_wrapper_error() {
        if msg == NO_SUITABLE_WRAPPER.as_bytes() {
            label = NO_WRAPPER;
        }
        msg
    } else if scheme == b"file" {
        // Only the plain-files wrapper reports errno; others say
        // "operation failed".
        streams::last_strerror().into_bytes()
    } else if !served {
        let mut m = b"Unable to find the wrapper \"".to_vec();
        m.extend_from_slice(&scheme);
        m.extend_from_slice(b"\" - did you forget to enable it when you configured PHP?");
        warn(host, fname, &m)?;
        streams::strerror(libc::ENOENT).into_bytes()
    } else {
        b"operation failed".to_vec()
    };
    // (the error has the code of what the wrapper logged)
    let code = if scheme == b"glob" && label != NO_WRAPPER {
        Code::NoOpener
    } else {
        Code::OpenFailed
    };
    stream_errors::add(
        host,
        fname,
        StreamError::warning(
            code,
            label,
            [b"Failed to open stream: ", &reason[..]].concat(),
        ),
    )
}

/// The reason a refused URL wrapper leaves for "Failed to open stream".
pub const NO_SUITABLE_WRAPPER: &str = "no suitable wrapper could be found";

/// `php_error_docref(NULL, E_NOTICE, msg)` from builtin `fname`.
pub fn notice(
    host: &mut dyn Host,
    fname: &str,
    msg: &(impl AsRef<[u8]> + ?Sized),
) -> Result<(), Thrown> {
    host.emit_diagnostic(E_NOTICE, &docref(fname, msg.as_ref()))
}

/// zend_deprecated_function: the notice for calling `#[\Deprecated]`
/// function `fname`, from its stub's `since` and `message`. The VM raises
/// it for a builtin call; a builtin a prelude wrapper reaches raises it
/// itself.
pub fn deprecated_function(host: &mut dyn Host, fname: &str) -> Result<(), Thrown> {
    let f = rhp_bytecode::signatures::function(fname.as_bytes());
    let (since, message) = f
        .and_then(rhp_bytecode::signatures::deprecation)
        .unwrap_or_default();
    let mut msg = format!("Function {fname}() is deprecated");
    if !since.is_empty() {
        msg.push_str(" since ");
        msg.push_str(since);
    }
    if !message.is_empty() {
        msg.push_str(", ");
        msg.push_str(message);
    }
    host.emit_diagnostic(E_DEPRECATED, &rhp_values::text::bytes(&msg))
}

/// `php_error_docref(NULL, E_DEPRECATED, msg)` from builtin `fname`.
pub fn deprecated(
    host: &mut dyn Host,
    fname: &str,
    msg: &(impl AsRef<[u8]> + ?Sized),
) -> Result<(), Thrown> {
    host.emit_diagnostic(E_DEPRECATED, &docref(fname, msg.as_ref()))
}

thread_local! {
    /// `EG(error_handling)`: 0 is EH_NORMAL; under EH_THROW, 1 until the
    /// first warning became an exception, then 2.
    static EH_THROW: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    /// `EG(exception_class)`, under EH_THROW.
    static EH_CLASS: std::cell::Cell<&'static str> = const { std::cell::Cell::new("Exception") };
}

/// `zend_replace_error_handling(EH_THROW, class, ...)` until the guard drops
/// (zend_restore_error_handling): a warning becomes a `class` with
/// the warning's message, unless one is already thrown; later warnings are
/// dropped, and no user error handler runs.
pub(crate) fn replace_error_handling_throw(class: &'static str) -> EhThrow {
    EhThrow(
        EH_THROW.with(|c| c.replace(1)),
        EH_CLASS.with(|c| c.replace(class)),
    )
}

pub(crate) struct EhThrow(u8, &'static str);

impl Drop for EhThrow {
    fn drop(&mut self) {
        let _ = EH_THROW.try_with(|c| c.set(self.0));
        let _ = EH_CLASS.try_with(|c| c.set(self.1));
    }
}

/// Whether warnings become exceptions right now
/// ([`replace_error_handling_throw`]).
pub(crate) fn eh_throwing() -> bool {
    EH_THROW.try_with(|c| c.get()).unwrap_or(0) != 0
}

/// php_error_cb under EH_THROW: what [`Host::emit_diagnostic`] does with a
/// diagnostic instead of reporting it (`None`: report it).
pub(crate) fn eh_throw<H: Host + ?Sized>(
    host: &mut H,
    level: i64,
    message: &[u8],
) -> Option<Result<(), Thrown>> {
    use crate::{E_COMPILE_WARNING, E_CORE_WARNING, E_USER_WARNING};
    if level & (E_WARNING | E_CORE_WARNING | E_COMPILE_WARNING | E_USER_WARNING) == 0 {
        return None;
    }
    match EH_THROW.try_with(|c| c.get()).unwrap_or(0) {
        0 => None,
        1 => {
            EH_THROW.with(|c| c.set(2));
            Some(Err(Thrown::error(
                EH_CLASS.with(|c| c.get()),
                rhp_values::text::lossless(&host.docref_text(message)).into_owned(),
            )))
        }
        _ => Some(Ok(())),
    }
}
