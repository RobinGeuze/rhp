//! ext/standard/streamsfuncs.c: the `stream_*` functions over the `Host`
//! stream primitives: contexts, the socket functions (over the transports
//! in [`crate::main::streams::xp_socket`]), timeouts, buffers and
//! copy/wrapper listing. The resource state lives in the VM.

use crate::main::streams::userspace as us;
use std::collections::HashMap;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, Value};

use crate::ext::openssl::xp_ssl;
use crate::ext::openssl::xp_ssl::SslSock;
use crate::ext::standard::file::{
    int_arg, path_param, resolve_include_path, str_arg, stream_param, stream_seek,
};
use crate::main::network::{parse_network_address, sock_name, sockaddr_text};
use crate::main::streams::plain_wrapper::{poll_fd, FdStream, SockInfo};
use crate::main::streams::stream_errors::{self, Code, StreamError, OF_STREAM};
use crate::main::streams::xp_socket::{
    default_sock_tv, default_socket_timeout, escape_persistent_key, persistent_lookup,
    register_stream, set_accepted_options, strerror, timeout_tv, xport_client_as, xport_server,
    Opened, TIMEOUT_ERR,
};
use crate::main::streams::{errno, split_scheme};
use crate::zend::zpp::{zpp_double_or_null, zpp_long, zpp_string, zval_value_name};
use crate::{Host, StreamKind, Thrown};

fn set_blocking_impl(host: &mut dyn Host, args: &[Value], fname: &str) -> Result<Value, Thrown> {
    let (res, _) = crate::ext::standard::file::stream_param(host, args, 0, fname, "stream")?;
    let on = crate::zend::zpp::bool_param(host, args, 1, fname, "enable", true)?;
    if let Some(r) = us::set_option(host, &res, us::OPTION_BLOCKING, on as i64, None) {
        return Ok(Value::Bool(r != us::OPTION_RETURN_ERR));
    }
    Ok(Value::Bool(host.stream_set_blocking(&res, on)))
}

fn fn_stream_set_blocking(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    set_blocking_impl(host, args, "stream_set_blocking")
}

pub(crate) fn fn_socket_set_blocking(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    set_blocking_impl(host, args, "socket_set_blocking")
}

/// `stream_set_write_buffer` / `set_file_buffer`: php's WRITE_BUFFER option
/// is only implemented by stdio streams backed by a `FILE*` (popen, the
/// CLI's STDIN/STDOUT/STDERR); every other stream (plain files, memory,
/// sockets, wrappers) answers -1.
fn write_buffer_impl(host: &mut dyn Host, args: &[Value], fname: &str) -> Result<Value, Thrown> {
    let (res, _) = crate::ext::standard::file::stream_param(host, args, 0, fname, "stream")?;
    let size = crate::zend::zpp::zpp_long(host, args, 1, fname, "size")?;
    let (mode, ptr) = if size == 0 {
        (us::BUFFER_NONE, None)
    } else {
        (2, Some(size))
    };
    if let Some(r) = us::set_option(host, &res, us::OPTION_WRITE_BUFFER, mode, ptr) {
        return Ok(Value::Int(if r == 0 { 0 } else { -1 }));
    }
    let file_backed = host.stream_sock_info(&res).is_none()
        && host.stream_meta(&res).is_some_and(|m| {
            m.stream_type == "STDIO" && (m.wrapper_type.is_empty() || m.wrapper_type == "PHP")
        });
    Ok(Value::Int(if file_backed { 0 } else { -1 }))
}

fn fn_stream_set_write_buffer(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    write_buffer_impl(host, args, "stream_set_write_buffer")
}

fn fn_set_file_buffer(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    write_buffer_impl(host, args, "set_file_buffer")
}

fn fn_stream_context_create(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let ctx = host.create_stream_context(Value::Array(rhp_values::PhpArray::new()));
    if let Some(Value::Array(options)) = args.first().map(deref) {
        parse_context_options(host, &ctx, &options)?;
    }
    if let Some(Value::Array(params)) = args.get(1).map(deref) {
        parse_context_params(host, "stream_context_create", &ctx, &params)?;
    }
    Ok(ctx)
}

/// php's `parse_context_options`: each `[wrapper][option]` value copied
/// into the context (a list of options is skipped, as php skips a packed
/// array).
fn parse_context_options(
    host: &mut dyn Host,
    ctx: &Value,
    options: &rhp_values::PhpArray,
) -> Result<(), Thrown> {
    use rhp_values::ArrayKey;
    for (wk, wv) in options.iter() {
        let wv = deref(wv);
        let (ArrayKey::Str(w), Value::Array(inner)) = (wk, &wv) else {
            return Err(Thrown::error(
                "ValueError",
                "Options should have the form [\"wrappername\"][\"optionname\"] = $value",
            ));
        };
        if !inner.is_empty() && inner.iter().all(|(k, _)| matches!(k, ArrayKey::Int(_))) {
            continue;
        }
        for (ok, ov) in inner.iter() {
            if let ArrayKey::Str(o) = ok {
                host.stream_context_set_option(ctx, w.as_bytes(), o.as_bytes(), deref(ov));
            }
        }
    }
    Ok(())
}

/// php's `parse_context_params`: the `notification` callback, then
/// `options`.
fn parse_context_params(
    host: &mut dyn Host,
    fname: &str,
    ctx: &Value,
    params: &rhp_values::PhpArray,
) -> Result<(), Thrown> {
    use rhp_values::ArrayKey;
    if let Some(cb) = params
        .get(&ArrayKey::from_bytes(b"notification"))
        .map(deref)
    {
        host.set_stream_context_notifier(ctx, None);
        if let Some(err) = host.callable_error(&cb) {
            let arg = if fname == "stream_context_create" {
                "options"
            } else {
                "context"
            };
            return Err(err.type_error(host, &format!("{fname}(): Argument #1 (${arg}) must be an array with valid callbacks as values, ")));
        }
        host.set_stream_context_notifier(ctx, Some(cb));
        crate::ext::standard::http_fopen_wrapper::reset_progress(host, ctx);
    }
    if let Some(opts) = params.get(&ArrayKey::from_bytes(b"options")).map(deref) {
        let Value::Array(opts) = opts else {
            return Err(Thrown::type_error("Invalid stream/context parameter"));
        };
        parse_context_options(host, ctx, &opts)?;
    }
    Ok(())
}

/// `decode_context_param` for a function's first argument.
fn context_param(host: &mut dyn Host, args: &[Value], fname: &str) -> Result<Value, Thrown> {
    let v = args.first().map(deref).unwrap_or(Value::Null);
    let name = match fname {
        "stream_context_get_options" => "stream_or_context",
        _ => "context",
    };
    if !matches!(v, Value::Resource(_)) {
        return Err(Thrown::type_error(format!(
            "{fname}(): Argument #1 (${name}) must be of type resource, {} given",
            crate::zend::zpp::zval_value_name(host, &v)
        )));
    }
    host.resolve_stream_context(&v).ok_or_else(|| {
        Thrown::type_error(format!(
            "{fname}(): Argument #1 (${name}) must be a valid stream/context"
        ))
    })
}

fn fn_stream_context_set_params(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_context_set_params";
    let ctx = context_param(host, args, fname)?;
    let params = crate::zend::zpp::array_param(host, args, 1, fname)?;
    parse_context_params(host, fname, &ctx, &params)?;
    Ok(Value::Bool(true))
}

fn fn_stream_context_get_params(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let ctx = context_param(host, args, "stream_context_get_params")?;
    let mut a = rhp_values::PhpArray::new();
    if let Some(cb) = host.stream_context_notifier(&ctx) {
        a.insert(rhp_values::ArrayKey::from_bytes(b"notification"), cb);
    }
    let opts = match host.stream_context_options(&ctx) {
        Value::Null => Value::Array(rhp_values::PhpArray::new()),
        v => v,
    };
    a.insert(rhp_values::ArrayKey::from_bytes(b"options"), opts);
    Ok(Value::Array(a))
}

fn fn_stream_context_get_options(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let ctx = context_param(host, args, "stream_context_get_options")?;
    match host.stream_context_options(&ctx) {
        Value::Null => Ok(Value::Array(rhp_values::PhpArray::new())),
        v => Ok(v),
    }
}

fn fn_stream_context_set_option(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_context_set_option";
    if args.len() == 2 {
        host.emit_diagnostic(
            crate::E_DEPRECATED,
            b"Calling stream_context_set_option() with 2 arguments is deprecated, use stream_context_set_options() instead",
        )?;
    }
    let ctx = context_param(host, args, fname)?;
    match args.get(1).map(deref) {
        Some(Value::Array(opts)) => {
            if !matches!(args.get(2).map(deref), None | Some(Value::Null)) {
                return Err(crate::zend::zpp::value_error(
                    fname,
                    3,
                    "option_name",
                    "must be null when argument #2 ($wrapper_or_options) is an array",
                ));
            }
            if args.get(3).is_some() {
                return Err(crate::zend::zpp::value_error(
                    fname,
                    4,
                    "value",
                    "cannot be provided when argument #2 ($wrapper_or_options) is an array",
                ));
            }
            parse_context_options(host, &ctx, &opts)?;
        }
        w => {
            let wrapper = conv::to_string_bytes(&w.unwrap_or(Value::Null));
            let option = match args.get(2).map(deref) {
                None | Some(Value::Null) => {
                    return Err(crate::zend::zpp::value_error(
                        fname,
                        3,
                        "option_name",
                        "cannot be null when argument #2 ($wrapper_or_options) is a string",
                    ))
                }
                Some(v) => conv::to_string_bytes(&v),
            };
            let Some(value) = args.get(3).map(deref) else {
                return Err(crate::zend::zpp::value_error(
                    fname,
                    4,
                    "value",
                    "must be provided when argument #2 ($wrapper_or_options) is a string",
                ));
            };
            host.stream_context_set_option(&ctx, &wrapper, &option, value);
        }
    }
    Ok(Value::Bool(true))
}

fn fn_stream_context_set_options(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_context_set_options";
    let ctx = context_param(host, args, fname)?;
    let opts = crate::zend::zpp::array_param(host, args, 1, fname)?;
    parse_context_options(host, &ctx, &opts)?;
    Ok(Value::Bool(true))
}

/// `stream_copy_to_stream($from, $to, ?int $length, int $offset, $context)`:
/// seek `$from` to `$offset` (when > 0), then copy up to `$length` bytes
/// (null or negative = everything; php casts it to size_t).
fn fn_stream_copy_to_stream(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (src, _) =
        crate::ext::standard::file::stream_param(host, args, 0, "stream_copy_to_stream", "from")?;
    let (dst, _) =
        crate::ext::standard::file::stream_param(host, args, 1, "stream_copy_to_stream", "to")?;
    let maxlen = match args.get(2).map(deref) {
        None | Some(Value::Null) => None,
        Some(v) => {
            let n = conv::to_int(&v);
            (n >= 0).then_some(n as usize)
        }
    };
    let pos = args.get(3).map(|v| conv::to_int(&deref(v))).unwrap_or(0);
    check_context_param(host, args, 4, "stream_copy_to_stream")?;
    fetch_context(host, args, 4, "stream_copy_to_stream");
    if pos > 0
        && !crate::ext::standard::file::stream_seek(
            host,
            "stream_copy_to_stream",
            &src,
            pos,
            libc::SEEK_SET,
        )?
    {
        crate::warn(
            host,
            "stream_copy_to_stream",
            &format!("Failed to seek to position {pos} in the stream"),
        )?;
        return Ok(Value::Bool(false));
    }
    let (ok, copied) = copy_to_stream(host, &src, &dst, maxlen);
    Ok(if ok {
        Value::Int(copied as i64)
    } else {
        Value::Bool(false)
    })
}

/// `php_stream_copy_to_stream_ex`: at most `maxlen` bytes (`None`:
/// PHP_STREAM_COPY_ALL). Whether nothing failed, and how many bytes went
/// over.
pub(crate) fn copy_to_stream(
    host: &mut dyn Host,
    src: &Value,
    dst: &Value,
    maxlen: Option<usize>,
) -> (bool, usize) {
    use crate::main::streams::stream_errors;
    if maxlen == Some(0) {
        return (true, 0);
    }
    // php_io_copy(), between two descriptors, reports no failure and does
    // not note the end of the source, or a timeout, on its stream.
    let by_fd = copies_by_fd(host, src, dst);
    let timed_out = host.stream_sock_info(src).map(|s| s.timed_out);
    let start = host.stream_tell(src);
    let ended = by_fd && host.stream_eof(src);
    let queued = if by_fd {
        stream_errors::abort()
    } else {
        Vec::new()
    };
    let mut total = 0usize;
    let ok = 'copy: loop {
        let chunk = maxlen.map_or(8192, |m| (m - total).min(8192));
        if chunk == 0 {
            break true;
        }
        let data = match host.stream_read(src, chunk as i64) {
            Some(b) if !b.is_empty() => b,
            // (waiting for a socket's data that did not come is no failure;
            // a non-blocking read(2) without data is one)
            None if by_fd => break host.stream_sock_info(src).is_some_and(|s| s.timed_out),
            Some(_) if by_fd => break host.stream_fd_mut(src).is_none_or(|f| f.eof_flag()),
            r => break r.is_some(),
        };
        let mut rest = &data[..];
        while !rest.is_empty() {
            match host.stream_write(dst, rest) {
                Some(n) if n > 0 => {
                    total += n;
                    rest = rest.get(n..).unwrap_or_default();
                }
                Some(0) if by_fd => break 'copy sendfile_may_stop(host, src, dst, total),
                _ => break 'copy false,
            }
        }
    };
    if by_fd {
        stream_errors::abort();
        for e in queued {
            stream_errors::push(e);
        }
        if let (Some(t), Some(s)) = (
            timed_out,
            host.stream_fd_mut(src).and_then(|f| f.sock_mut()),
        ) {
            s.timed_out = t;
        }
        match host.stream_fd_mut(src) {
            _ if ended => {}
            Some(f) => f.eof = false,
            None => {
                if let Some(at) = start {
                    host.stream_seek(src, at + total as i64, libc::SEEK_SET);
                }
            }
        }
    }
    (ok, total)
}

/// Whether a copy whose target takes nothing right now (EAGAIN) ends well:
/// php_io_macos_sendfile() and php_io_linux_sendfile(), which copy from a
/// file to a socket (on Linux to a pipe too), report what went out. Any
/// other copy fails.
fn sendfile_may_stop(host: &mut dyn Host, src: &Value, dst: &Value, sent: usize) -> bool {
    if host.stream_kind(src) != Some(crate::StreamKind::File) {
        return false;
    }
    let socket = host.stream_sock_info(dst).is_some();
    if cfg!(target_os = "linux") {
        // (with nothing sent it falls back to write(2))
        sent > 0 && (socket || host.stream_kind(dst) == Some(crate::StreamKind::Pipe))
    } else {
        socket
    }
}

/// Whether both streams cast to a descriptor for copying
/// (PHP_STREAM_AS_FD_FOR_COPY): files, pipes and sockets with nothing read
/// ahead, no TLS, no filters and no notifier.
fn copies_by_fd(host: &mut dyn Host, src: &Value, dst: &Value) -> bool {
    let mut files = 0;
    for s in [src, dst] {
        // (php://output has no descriptor, a popen() stream is a FILE*)
        if !matches!(host.stream_select_fd(s), Some((_, false)))
            || host.stream_filtered(s, true)
            || host.stream_filtered(s, false)
            || super::file::is_popen_stream(host, s)
            || host.stream_fd_mut(s).is_some_and(|f| f.tls_active())
            || host
                .stream_context_of(s)
                .is_some_and(|c| host.stream_context_notifier(&c).is_some())
        {
            return false;
        }
        files += (host.stream_kind(s) == Some(crate::StreamKind::File)) as i32;
    }
    // (only a stream with read filters, or data read ahead, answers this)
    if host.stream_get_record(src, 0, b"").is_some() {
        return false;
    }
    // copy_file_range(2) refuses O_APPEND
    !(files == 2 && host.stream_mode(dst).is_some_and(|m| m.contains(&b'a')))
}

/// `apply_filter_to_stream`: stream_filter_append / stream_filter_prepend.
fn apply_filter_to_stream(
    host: &mut dyn Host,
    args: &[Value],
    fname: &str,
    append: bool,
) -> Result<Value, Thrown> {
    let (h, _) = stream_param(host, args, 0, fname, "stream")?;
    let name = str_arg(args, 1);
    let mut read_write = int_arg(args, 2, 0);
    let params = args.get(3).map(deref);
    const READ: i64 = 1;
    const WRITE: i64 = 2;
    if read_write & (READ | WRITE) == 0 {
        // No chain given: the ones the stream's mode uses.
        let mode = host.stream_meta(&h).map(|m| m.mode).unwrap_or_default();
        if mode.contains(&b'r') || mode.contains(&b'+') {
            read_write |= READ;
        }
        if mode.contains(&b'w') || mode.contains(&b'+') || mode.contains(&b'a') {
            read_write |= WRITE;
        }
    }
    let mut res = None;
    for (bit, write) in [(READ, false), (WRITE, true)] {
        if read_write & bit == 0 {
            continue;
        }
        let Some(filter) = crate::main::streams::filter::create(host, &name, params.as_ref())
        else {
            return Ok(Value::Bool(false));
        };
        let register = write || read_write & WRITE == 0;
        match host.stream_filter_add(&h, filter, write, append, register) {
            Some(v) => res = Some(v),
            None => return Ok(Value::Bool(false)),
        }
    }
    Ok(res
        .filter(|v| !matches!(v, Value::Null))
        .unwrap_or(Value::Bool(false)))
}

fn fn_stream_filter_append(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    apply_filter_to_stream(host, args, "stream_filter_append", true)
}

fn fn_stream_filter_prepend(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    apply_filter_to_stream(host, args, "stream_filter_prepend", false)
}

/// `stream_filter_remove(resource $stream_filter): bool`.
fn fn_stream_filter_remove(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let v = args.first().map(deref).unwrap_or(Value::Null);
    Ok(Value::Bool(host.stream_filter_remove(&v)?))
}

fn fn_stream_get_wrappers(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let mut a = rhp_values::PhpArray::new();
    for scheme in host.stream_wrapper_schemes() {
        a.push(Value::str(scheme));
    }
    Ok(Value::Array(a))
}

pub(crate) fn write_ref(arg: Option<&Value>, value: Value) {
    if let Some(Value::Ref(rc)) = arg {
        *rc.borrow_mut() = value;
    }
}

// php's xport flags.
const STREAM_CLIENT_PERSISTENT: i64 = 1;
const STREAM_CLIENT_ASYNC_CONNECT: i64 = 2;
const STREAM_CLIENT_CONNECT: i64 = 4;
pub(crate) const STREAM_SERVER_BIND: i64 = 4;
pub(crate) const STREAM_SERVER_LISTEN: i64 = 8;
const STREAM_OOB: i64 = 1;
const STREAM_PEEK: i64 = 2;

/// The largest buffer `stream_socket_recvfrom` hands to one `recv`.
const RECV_CAP: usize = 16 << 20;

/// A stream argument (`PHP_Z_PARAM_STREAM`).
fn stream_arg(
    host: &dyn Host,
    args: &[Value],
    i: usize,
    fname: &str,
    pname: &str,
) -> Result<Value, Thrown> {
    crate::ext::standard::file::stream_param(host, args, i, fname, pname).map(|(v, _)| v)
}

/// The stream context argument at `i` (a resource or null), falling back to
/// the default context (allocating it, as php's
/// `php_stream_context_from_zval` does).
fn context_arg(host: &mut dyn Host, args: &[Value], i: usize) -> Value {
    match args.get(i).map(deref) {
        Some(v @ Value::Resource(_)) => v,
        _ => host.default_stream_context(),
    }
}

/// The `$context` argument at `i` of `fname`, as `Z_PARAM_RESOURCE_OR_NULL`
/// parses it.
fn check_context_param(
    host: &dyn Host,
    args: &[Value],
    i: usize,
    fname: &str,
) -> Result<(), Thrown> {
    match args.get(i).map(deref) {
        None | Some(Value::Null | Value::Resource(_)) => Ok(()),
        Some(v) => Err(Thrown::type_error(format!(
            "{fname}(): Argument #{} ($context) must be of type resource or null, {} given",
            i + 1,
            zval_value_name(host, &v)
        ))),
    }
}

/// `php_stream_context_from_zval(zcontext, 0)` for a function that only
/// reports its errors on the context ([`stream_errors`]). Another kind of
/// resource throws a TypeError once the function is done, as in C.
fn fetch_context(host: &mut dyn Host, args: &[Value], i: usize, fname: &str) {
    let v = context_arg(host, args, i);
    if !host.is_stream_context(&v) {
        host.set_pending_throw(Thrown::type_error(format!(
            "{fname}(): supplied resource is not a valid Stream-Context resource"
        )));
    }
}

fn fn_stream_socket_server(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_socket_server";
    let address = zpp_string(host, args, 0, fname, "address")?;
    let flags = match args.get(3) {
        Some(_) => zpp_long(host, args, 3, fname, "flags")?,
        None => STREAM_SERVER_BIND | STREAM_SERVER_LISTEN,
    };
    let ctx = context_arg(host, args, 4);
    write_ref(args.get(1), Value::Int(0));
    write_ref(args.get(2), Value::str(""));
    match xport_server(host, fname, &address, flags, &ctx)? {
        Opened::Ok(stream) => Ok(register_stream(host, *stream, &ctx, None)),
        Opened::Fail {
            code,
            text,
            allocated,
        } => {
            if allocated {
                host.consume_resource_ids(1);
            }
            crate::warn(
                host,
                fname,
                &format!(
                    "Unable to connect to {} ({})",
                    c_str(&address),
                    text.as_deref().unwrap_or("Unknown error")
                ),
            )?;
            write_ref(args.get(1), Value::Int(code as i64));
            if let Some(t) = text {
                write_ref(args.get(2), Value::str(t));
            }
            Ok(Value::Bool(false))
        }
    }
}

/// A string as php's `%s` of a `char *` prints it: up to the first NUL.
pub(crate) fn c_str(s: &[u8]) -> String {
    let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
    String::from_utf8_lossy(&s[..end]).into_owned()
}

/// php's `php_addslashes` (for the host in the connect warning).
fn addslashes(s: &[u8]) -> String {
    let mut out = Vec::with_capacity(s.len());
    for &b in s {
        match b {
            0 => out.extend_from_slice(b"\\0"),
            b'\'' | b'"' | b'\\' => {
                out.push(b'\\');
                out.push(b);
            }
            _ => out.push(b),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn fn_stream_socket_client(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_socket_client";
    let address = zpp_string(host, args, 0, fname, "address")?;
    let timeout = match zpp_double_or_null(host, args, 3, fname, "timeout")? {
        None => default_socket_timeout(host) as f64,
        Some(t) if !t.is_finite() => {
            return Err(Thrown::error(
                "ValueError",
                format!("{fname}(): Argument #4 ($timeout) must be a finite value"),
            ))
        }
        Some(t) => t,
    };
    let flags = match args.get(4) {
        Some(_) => zpp_long(host, args, 4, fname, "flags")?,
        None => STREAM_CLIENT_CONNECT,
    };
    let persistent_key = (flags & STREAM_CLIENT_PERSISTENT != 0).then(|| {
        let mut k = b"stream_socket_client__".to_vec();
        k.extend_from_slice(&escape_persistent_key(&address));
        k
    });
    let ctx = context_arg(host, args, 5);
    // _php_stream_xport_create's default for no timeout
    let tv = timeout_tv(timeout).unwrap_or((default_socket_timeout(host), 0));
    write_ref(args.get(1), Value::Int(0));
    write_ref(args.get(2), Value::str(""));
    if let Some(v) = persistent_key
        .as_deref()
        .and_then(|k| persistent_lookup(host, k))
    {
        return Ok(v);
    }
    let connect = flags & STREAM_CLIENT_CONNECT != 0;
    let asynchronous = flags & STREAM_CLIENT_ASYNC_CONNECT != 0;
    let persistent = persistent_key.is_some();
    let opened = xport_client_as(
        host,
        fname,
        &address,
        connect,
        asynchronous,
        tv,
        &ctx,
        persistent,
    )?;
    match opened {
        Opened::Ok(stream) => Ok(register_stream(
            host,
            *stream,
            &ctx,
            persistent_key.as_deref(),
        )),
        Opened::Fail {
            code,
            text,
            allocated,
        } => {
            if allocated {
                host.consume_resource_ids(1);
            }
            crate::warn(
                host,
                fname,
                &format!(
                    "Unable to connect to {} ({})",
                    addslashes(&address),
                    text.as_deref().unwrap_or("Unknown error")
                ),
            )?;
            write_ref(args.get(1), Value::Int(code as i64));
            if let Some(t) = text {
                write_ref(args.get(2), Value::str(t));
            }
            Ok(Value::Bool(false))
        }
    }
}

fn accept_failed(host: &mut dyn Host, fname: &str, why: &str) -> Result<(), Thrown> {
    let e = StreamError::warning(
        Code::AcceptFailed,
        OF_STREAM,
        format!("Accept failed: {why}"),
    );
    stream_errors::add(host, fname, e)
}

fn fn_stream_socket_accept(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_socket_accept";
    let srv = stream_arg(host, args, 0, fname, "socket")?;
    let timeout = match zpp_double_or_null(host, args, 1, fname, "timeout")? {
        None => default_socket_timeout(host) as f64,
        Some(t) if !t.is_finite() => {
            return Err(Thrown::error(
                "ValueError",
                format!("{fname}(): Argument #2 ($timeout) must be a finite value"),
            ))
        }
        Some(t) => t,
    };
    let tv = timeout_tv(timeout);
    let (Some(info), Some(fd)) = (host.stream_sock_info(&srv), host.stream_fd(&srv)) else {
        accept_failed(host, fname, "Unknown error")?;
        return Ok(Value::Bool(false));
    };
    let srv_ctx = host.stream_context_of(&srv);
    // php_openssl_tcp_sockop_accept: the client bit leaves the server's
    // method once a client is accepted with enable_on_connect.
    let tls = host.stream_fd_mut(&srv).and_then(|f| {
        f.tls.as_mut().map(|t| {
            if t.enable_on_connect {
                t.method &= !xp_ssl::IS_CLIENT;
            }
            (t.enable_on_connect, t.method)
        })
    });
    let n = poll_fd(fd, libc::POLLIN | libc::POLLPRI, tv);
    let mut error = 0;
    let mut client = None;
    let mut peer = None;
    if n == 0 {
        error = TIMEOUT_ERR;
    } else if n < 0 {
        error = errno();
    } else {
        let mut sa: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
        let mut sl = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
        let c = unsafe { libc::accept(fd, &mut sa as *mut _ as *mut libc::sockaddr, &mut sl) };
        if c >= 0 {
            client = Some(unsafe { OwnedFd::from_raw_fd(c) });
            peer = sockaddr_text(&sa, sl);
        } else {
            error = errno();
        }
    }
    let Some(c) = client else {
        accept_failed(host, fname, &strerror(error))?;
        return Ok(Value::Bool(false));
    };
    set_accepted_options(host, srv_ctx.as_ref(), c.as_raw_fd());
    let mut ci = SockInfo::new(info.stream_type, info.timeout);
    ci.blocked = info.blocked;
    if cfg!(target_os = "linux") {
        // O_NONBLOCK is not inherited on Linux.
        ci.blocked = true;
    }
    let mut cs = FdStream::new_socket(c, ci);
    if let Some((enable, method)) = tls {
        cs.tls = Some(Box::new(SslSock::new(false, method, None)));
        if enable {
            let ok = cs.crypto_accept(host, &srv, srv_ctx.as_ref(), method)?;
            crate::flush_stream_diags(host, fname)?;
            if !ok {
                let msg = "Failed to enable crypto";
                let e = StreamError::warning(Code::ProtocolError, OF_STREAM, msg);
                stream_errors::add(host, fname, e)?;
                // php allocated the client stream before closing it (one
                // given to a TLS callback has its id already)
                if !cs.has_tls_resource() {
                    host.consume_resource_ids(1);
                }
                accept_failed(host, fname, "Cannot enable crypto")?;
                return Ok(Value::Bool(false));
            }
        }
    }
    if let Some(p) = peer {
        write_ref(args.get(2), Value::str(p));
    }
    Ok(host
        .stream_insert_fd(cs, srv_ctx)
        .unwrap_or(Value::Bool(false)))
}

fn fn_stream_socket_get_name(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_socket_get_name";
    let s = stream_arg(host, args, 0, fname, "socket")?;
    let peer = conv::to_bool(&args.get(1).map(deref).unwrap_or(Value::Null));
    if host.stream_sock_info(&s).is_none() {
        return Ok(Value::Bool(false));
    }
    let Some(fd) = host.stream_fd(&s) else {
        return Ok(Value::Bool(false));
    };
    match sock_name(fd, peer) {
        Some(n) if !n.is_empty() && n[0] != 0 => Ok(Value::str(n)),
        _ => Ok(Value::Bool(false)),
    }
}

fn fn_stream_socket_shutdown(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_socket_shutdown";
    let s = stream_arg(host, args, 0, fname, "stream")?;
    let how = zpp_long(host, args, 1, fname, "mode")?;
    if !(0..=2).contains(&how) {
        return Err(Thrown::error(
            "ValueError",
            format!("{fname}(): Argument #2 ($mode) must be one of STREAM_SHUT_RD, STREAM_SHUT_WR, or STREAM_SHUT_RDWR"),
        ));
    }
    if host.stream_sock_info(&s).is_none() {
        return Ok(Value::Bool(false));
    }
    let Some(fd) = host.stream_fd(&s) else {
        return Ok(Value::Bool(false));
    };
    let h = [libc::SHUT_RD, libc::SHUT_WR, libc::SHUT_RDWR][how as usize];
    Ok(Value::Bool(unsafe { libc::shutdown(fd, h) } == 0))
}

fn fn_stream_socket_pair(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_socket_pair";
    let domain = zpp_long(host, args, 0, fname, "domain")?;
    let ty = zpp_long(host, args, 1, fname, "type")?;
    let proto = zpp_long(host, args, 2, fname, "protocol")?;
    check_context_param(host, args, 3, fname)?;
    let mut pair = [0 as libc::c_int; 2];
    if unsafe { libc::socketpair(domain as i32, ty as i32, proto as i32, pair.as_mut_ptr()) } != 0 {
        let e = errno();
        crate::warn(
            host,
            fname,
            &format!("Failed to create sockets: [{e}]: {}", strerror(e)),
        )?;
        return Ok(Value::Bool(false));
    }
    fetch_context(host, args, 3, fname);
    let tv = default_sock_tv(host);
    let mut out = PhpArray::new();
    for fd in pair {
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let v = host
            .stream_from_socket(fd, SockInfo::new("generic_socket", tv))
            .unwrap_or(Value::Bool(false));
        out.push(v);
    }
    Ok(Value::Array(out))
}

fn fn_stream_socket_sendto(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_socket_sendto";
    let s = stream_arg(host, args, 0, fname, "socket")?;
    let data = zpp_string(host, args, 1, fname, "data")?;
    let flags = match args.get(2) {
        Some(_) => zpp_long(host, args, 2, fname, "flags")?,
        None => 0,
    };
    let target = match args.get(3) {
        Some(_) => zpp_string(host, args, 3, fname, "address")?,
        None => Vec::new(),
    };
    let addr = if target.is_empty() {
        None
    } else {
        match parse_network_address(host, fname, &target)? {
            Some(a) => Some(a),
            None => {
                crate::warn(
                    host,
                    fname,
                    &format!(
                        "Failed to parse `{}' into a valid network address",
                        c_str(&target)
                    ),
                )?;
                return Ok(Value::Bool(false));
            }
        }
    };
    let (Some(_), Some(fd)) = (host.stream_sock_info(&s), host.stream_fd(&s)) else {
        return Ok(Value::Int(-1));
    };
    // php_stream_xport_sendto
    if (flags & STREAM_OOB != 0 || addr.is_some()) && host.stream_filtered(&s, true) {
        let msg = "Cannot write OOB data, or data to a targeted address on a filtered stream";
        let e = StreamError::warning(Code::FilterFailed, OF_STREAM, msg);
        stream_errors::add(host, fname, e)?;
        return Ok(Value::Int(-1));
    }
    let f = if flags & STREAM_OOB != 0 {
        libc::MSG_OOB
    } else {
        0
    };
    let r = unsafe {
        match &addr {
            Some(a) => libc::sendto(
                fd,
                data.as_ptr() as *const libc::c_void,
                data.len(),
                f,
                a.ptr(),
                a.len,
            ),
            None => libc::send(fd, data.as_ptr() as *const libc::c_void, data.len(), f),
        }
    };
    if r < 0 {
        let e = errno();
        let e = StreamError::warning(Code::NetworkSendFailed, OF_STREAM, strerror(e));
        stream_errors::add(host, fname, e)?;
        return Ok(Value::Int(-1));
    }
    Ok(Value::Int(r as i64))
}

fn fn_stream_socket_recvfrom(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_socket_recvfrom";
    let s = stream_arg(host, args, 0, fname, "socket")?;
    let len = zpp_long(host, args, 1, fname, "length")?;
    let flags = match args.get(2) {
        Some(_) => zpp_long(host, args, 2, fname, "flags")?,
        None => 0,
    };
    write_ref(args.get(3), Value::Null);
    if len <= 0 {
        return Err(Thrown::error(
            "ValueError",
            format!("{fname}(): Argument #2 ($length) must be greater than 0"),
        ));
    }
    let (Some(_), Some(fd)) = (host.stream_sock_info(&s), host.stream_fd(&s)) else {
        return Ok(Value::Bool(false));
    };
    let mut f = 0;
    if flags & STREAM_OOB != 0 {
        f |= libc::MSG_OOB;
    }
    if flags & STREAM_PEEK != 0 {
        f |= libc::MSG_PEEK;
    }
    // php allocates `$length` bytes up front (a huge length exhausts its
    // memory limit); one recv never returns more than a socket buffer, so a
    // bounded buffer reads the same.
    let mut buf = vec![0u8; (len as usize).min(RECV_CAP)];
    let mut sa: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
    let mut sl = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
    let r = unsafe {
        libc::recvfrom(
            fd,
            buf.as_mut_ptr() as *mut libc::c_void,
            buf.len(),
            f,
            &mut sa as *mut _ as *mut libc::sockaddr,
            &mut sl,
        )
    };
    if r < 0 {
        return Ok(Value::Bool(false));
    }
    if args.get(3).is_some() {
        let addr = if sl > 0 {
            sockaddr_text(&sa, sl)
        } else {
            Some(Vec::new())
        };
        if let Some(a) = addr {
            write_ref(args.get(3), Value::str(a));
        }
    }
    buf.truncate(r as usize);
    Ok(Value::str(buf))
}

/// `stream_socket_enable_crypto`.
fn fn_stream_socket_enable_crypto(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_socket_enable_crypto";
    let s = stream_arg(host, args, 0, fname, "stream")?;
    let enable = match args.get(1).map(deref) {
        Some(v @ (Value::Array(_) | Value::Object(_) | Value::Resource(_))) => {
            return Err(Thrown::type_error(format!(
                "{fname}(): Argument #2 ($enable) must be of type bool, {} given",
                zval_value_name(host, &v)
            )))
        }
        Some(v) => conv::to_bool(&v),
        None => false,
    };
    let method = match args.get(2).map(deref) {
        None | Some(Value::Null) => None,
        Some(_) => Some(zpp_long(host, args, 2, fname, "crypto_method")?),
    };
    let session = match args.get(3).map(deref) {
        None | Some(Value::Null) => None,
        Some(_) => Some(
            crate::ext::standard::file::stream_param(host, args, 3, fname, "session_stream")
                .map_err(|e| {
                    let v = args.get(3).map(deref).unwrap_or(Value::Null);
                    if matches!(v, Value::Resource(_)) {
                        e
                    } else {
                        Thrown::type_error(format!(
                            "{fname}(): Argument #4 ($session_stream) must be of type resource or null, {} given",
                            zval_value_name(host, &v)
                        ))
                    }
                })?
                .0,
        ),
    };
    if enable {
        let method = match method {
            Some(m) => m,
            None => {
                let opt = host.stream_context_of(&s).and_then(|c| {
                    match host.stream_context_options(&c) {
                        Value::Array(o) => match o.get(&ArrayKey::from_bytes(b"ssl")).map(deref) {
                            Some(Value::Array(ssl)) => {
                                ssl.get(&ArrayKey::from_bytes(b"crypto_method")).map(deref)
                            }
                            _ => None,
                        },
                        _ => None,
                    }
                });
                match opt {
                    Some(v) => conv::to_int(&v),
                    None => {
                        return Err(Thrown::error(
                            "ValueError",
                            format!("{fname}(): Argument #3 ($crypto_method) must be specified when enabling encryption"),
                        ))
                    }
                }
            }
        };
        if xp_ssl::crypto_setup(host, fname, &s, method, session.as_ref())? < 0 {
            return Ok(Value::Bool(false));
        }
    }
    Ok(match xp_ssl::crypto_enable(host, fname, &s, enable)? {
        -1 => Value::Bool(false),
        0 => Value::Int(0),
        _ => Value::Bool(true),
    })
}

fn fn_stream_set_timeout(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    set_timeout_impl(host, args, "stream_set_timeout")
}

fn fn_socket_set_timeout(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    set_timeout_impl(host, args, "socket_set_timeout")
}

fn set_timeout_impl(host: &mut dyn Host, args: &[Value], fname: &str) -> Result<Value, Thrown> {
    let s = stream_arg(host, args, 0, fname, "stream")?;
    let secs = zpp_long(host, args, 1, fname, "seconds")?;
    let usecs = match args.get(2) {
        Some(_) => zpp_long(host, args, 2, fname, "microseconds")?,
        None => 0,
    };
    let sec = secs.wrapping_add(usecs / 1_000_000);
    let usec = usecs % 1_000_000;
    let tv = if sec == -1 { None } else { Some((sec, usec)) };
    if let Some(r) = us::set_option(host, &s, us::OPTION_READ_TIMEOUT, sec, Some(usec)) {
        return Ok(Value::Bool(r == us::OPTION_RETURN_OK));
    }
    Ok(Value::Bool(host.stream_set_timeout(&s, tv)))
}

fn fn_stream_set_read_buffer(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_set_read_buffer";
    let s = stream_arg(host, args, 0, fname, "stream")?;
    let size = zpp_long(host, args, 1, fname, "size")?;
    let (mode, ptr) = if size == 0 {
        (us::BUFFER_NONE, None)
    } else {
        (2, Some(size))
    };
    if let Some(r) = us::set_option(host, &s, us::OPTION_READ_BUFFER, mode, ptr) {
        return Ok(Value::Int(if r == 0 { 0 } else { -1 }));
    }
    if let Some(f) = host.stream_fd_mut(&s) {
        f.unbuffered = size == 0;
    }
    Ok(Value::Int(0))
}

/// Per-stream chunk sizes (`stream_set_chunk_size` returns the previous one).
#[derive(Default)]
struct ChunkSizes(HashMap<u32, i64>);

/// The chunk size `stream_set_chunk_size` gave stream `id`.
pub fn chunk_size(host: &mut dyn Host, id: u32) -> Option<i64> {
    host.module_state("stream_chunk_sizes", || Box::<ChunkSizes>::default())
        .and_then(|st| st.downcast_mut::<ChunkSizes>())
        .and_then(|st| st.0.get(&id).copied())
}

/// php fills a stream's read buffer a chunk at a time, allocating the chunk
/// fallibly: a read on a stream whose chunk size `stream_set_chunk_size`
/// raised past the memory left gives up (`false`).
pub(crate) fn reserve_read_chunk(host: &mut dyn Host, stream: &Value) -> bool {
    let Value::Resource(r) = stream else {
        return true;
    };
    match chunk_size(host, r.id) {
        Some(n) if n > 8192 => rhp_values::mem::reserve(n as usize),
        _ => true,
    }
}

fn fn_stream_set_chunk_size(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = "stream_set_chunk_size";
    let s = stream_arg(host, args, 0, fname, "stream")?;
    let size = zpp_long(host, args, 1, fname, "size")?;
    if size <= 0 {
        return Err(Thrown::error(
            "ValueError",
            format!("{fname}(): Argument #2 ($size) must be greater than 0"),
        ));
    }
    if let Some(prev) = us::set_option(host, &s, us::OPTION_SET_CHUNK_SIZE, size, None) {
        return Ok(Value::Int(prev as i64));
    }
    let Value::Resource(r) = &s else {
        return Ok(Value::Bool(false));
    };
    let id = r.id;
    let prev = host
        .module_state("stream_chunk_sizes", || Box::<ChunkSizes>::default())
        .and_then(|st| st.downcast_mut::<ChunkSizes>())
        .map(|st| st.0.insert(id, size).unwrap_or(8192))
        .unwrap_or(8192);
    Ok(Value::Int(prev))
}

/// `stream_get_transports()`: the socket transports, then openssl's.
fn fn_stream_get_transports(_host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let mut a = PhpArray::new();
    for t in ["tcp", "udp", "unix", "udg"]
        .into_iter()
        .chain(xp_ssl::transport_names())
    {
        a.push(Value::str(t));
    }
    Ok(Value::Array(a))
}

/// The stream / socket transport constants (php's `file.c` registrations).
pub fn constants() -> Vec<(&'static str, Value)> {
    let i = |n: i64| Value::Int(n);
    vec![
        // file.c / user_filters.c (php_stream.h, php_stream_filter_api.h).
        ("STREAM_FILTER_READ", i(1)),
        ("STREAM_FILTER_WRITE", i(2)),
        ("STREAM_FILTER_ALL", i(3)),
        ("STREAM_USE_PATH", i(1)),
        ("STREAM_IGNORE_URL", i(2)),
        ("STREAM_REPORT_ERRORS", i(8)),
        ("STREAM_MUST_SEEK", i(16)),
        ("STREAM_URL_STAT_LINK", i(1)),
        ("STREAM_URL_STAT_QUIET", i(2)),
        ("STREAM_MKDIR_RECURSIVE", i(1)),
        ("STREAM_IS_URL", i(1)),
        ("STREAM_OPTION_BLOCKING", i(1)),
        ("STREAM_OPTION_READ_TIMEOUT", i(4)),
        ("STREAM_OPTION_READ_BUFFER", i(2)),
        ("STREAM_OPTION_WRITE_BUFFER", i(3)),
        ("STREAM_BUFFER_NONE", i(0)),
        ("STREAM_BUFFER_LINE", i(1)),
        ("STREAM_BUFFER_FULL", i(2)),
        ("STREAM_CAST_AS_STREAM", i(0)),
        ("STREAM_CAST_FOR_SELECT", i(3)),
        ("STREAM_META_TOUCH", i(1)),
        ("STREAM_META_OWNER_NAME", i(2)),
        ("STREAM_META_OWNER", i(3)),
        ("STREAM_META_GROUP_NAME", i(4)),
        ("STREAM_META_GROUP", i(5)),
        ("STREAM_META_ACCESS", i(6)),
        ("STREAM_CLIENT_PERSISTENT", i(STREAM_CLIENT_PERSISTENT)),
        (
            "STREAM_CLIENT_ASYNC_CONNECT",
            i(STREAM_CLIENT_ASYNC_CONNECT),
        ),
        ("STREAM_CLIENT_CONNECT", i(STREAM_CLIENT_CONNECT)),
        ("STREAM_SERVER_BIND", i(STREAM_SERVER_BIND)),
        ("STREAM_SERVER_LISTEN", i(STREAM_SERVER_LISTEN)),
        ("STREAM_SHUT_RD", i(0)),
        ("STREAM_SHUT_WR", i(1)),
        ("STREAM_SHUT_RDWR", i(2)),
        ("STREAM_PF_INET", i(libc::AF_INET as i64)),
        ("STREAM_PF_INET6", i(libc::AF_INET6 as i64)),
        ("STREAM_PF_UNIX", i(libc::AF_UNIX as i64)),
        ("STREAM_IPPROTO_IP", i(libc::IPPROTO_IP as i64)),
        ("STREAM_IPPROTO_TCP", i(libc::IPPROTO_TCP as i64)),
        ("STREAM_IPPROTO_UDP", i(libc::IPPROTO_UDP as i64)),
        ("STREAM_IPPROTO_ICMP", i(libc::IPPROTO_ICMP as i64)),
        ("STREAM_IPPROTO_RAW", i(libc::IPPROTO_RAW as i64)),
        ("STREAM_SOCK_STREAM", i(libc::SOCK_STREAM as i64)),
        ("STREAM_SOCK_DGRAM", i(libc::SOCK_DGRAM as i64)),
        ("STREAM_SOCK_RAW", i(libc::SOCK_RAW as i64)),
        ("STREAM_SOCK_SEQPACKET", i(libc::SOCK_SEQPACKET as i64)),
        ("STREAM_SOCK_RDM", i(libc::SOCK_RDM as i64)),
        (
            "STREAM_NOTIFY_CONNECT",
            i(crate::ext::standard::http_fopen_wrapper::NOTIFY_CONNECT),
        ),
        (
            "STREAM_NOTIFY_AUTH_REQUIRED",
            i(crate::ext::standard::http_fopen_wrapper::NOTIFY_AUTH_REQUIRED),
        ),
        (
            "STREAM_NOTIFY_AUTH_RESULT",
            i(crate::ext::standard::http_fopen_wrapper::NOTIFY_AUTH_RESULT),
        ),
        (
            "STREAM_NOTIFY_MIME_TYPE_IS",
            i(crate::ext::standard::http_fopen_wrapper::NOTIFY_MIME_TYPE_IS),
        ),
        (
            "STREAM_NOTIFY_FILE_SIZE_IS",
            i(crate::ext::standard::http_fopen_wrapper::NOTIFY_FILE_SIZE_IS),
        ),
        (
            "STREAM_NOTIFY_REDIRECTED",
            i(crate::ext::standard::http_fopen_wrapper::NOTIFY_REDIRECTED),
        ),
        (
            "STREAM_NOTIFY_PROGRESS",
            i(crate::ext::standard::http_fopen_wrapper::NOTIFY_PROGRESS),
        ),
        (
            "STREAM_NOTIFY_FAILURE",
            i(crate::ext::standard::http_fopen_wrapper::NOTIFY_FAILURE),
        ),
        (
            "STREAM_NOTIFY_COMPLETED",
            i(crate::ext::standard::http_fopen_wrapper::NOTIFY_COMPLETED),
        ),
        ("STREAM_NOTIFY_RESOLVE", i(1)),
        ("STREAM_NOTIFY_SEVERITY_INFO", i(0)),
        ("STREAM_NOTIFY_SEVERITY_WARN", i(1)),
        ("STREAM_NOTIFY_SEVERITY_ERR", i(2)),
        ("STREAM_PEEK", i(STREAM_PEEK)),
        ("STREAM_OOB", i(STREAM_OOB)),
        ("STREAM_CRYPTO_METHOD_ANY_CLIENT", i(127)),
        ("STREAM_CRYPTO_METHOD_SSLv2_CLIENT", i(3)),
        ("STREAM_CRYPTO_METHOD_SSLv3_CLIENT", i(5)),
        ("STREAM_CRYPTO_METHOD_SSLv23_CLIENT", i(57)),
        ("STREAM_CRYPTO_METHOD_TLS_CLIENT", i(121)),
        ("STREAM_CRYPTO_METHOD_TLSv1_0_CLIENT", i(9)),
        ("STREAM_CRYPTO_METHOD_TLSv1_1_CLIENT", i(17)),
        ("STREAM_CRYPTO_METHOD_TLSv1_2_CLIENT", i(33)),
        ("STREAM_CRYPTO_METHOD_TLSv1_3_CLIENT", i(65)),
        ("STREAM_CRYPTO_METHOD_ANY_SERVER", i(126)),
        ("STREAM_CRYPTO_METHOD_SSLv2_SERVER", i(2)),
        ("STREAM_CRYPTO_METHOD_SSLv3_SERVER", i(4)),
        ("STREAM_CRYPTO_METHOD_SSLv23_SERVER", i(120)),
        ("STREAM_CRYPTO_METHOD_TLS_SERVER", i(120)),
        ("STREAM_CRYPTO_METHOD_TLSv1_0_SERVER", i(8)),
        ("STREAM_CRYPTO_METHOD_TLSv1_1_SERVER", i(16)),
        ("STREAM_CRYPTO_METHOD_TLSv1_2_SERVER", i(32)),
        ("STREAM_CRYPTO_METHOD_TLSv1_3_SERVER", i(64)),
        ("STREAM_CRYPTO_PROTO_SSLv3", i(4)),
        ("STREAM_CRYPTO_PROTO_TLSv1_0", i(8)),
        ("STREAM_CRYPTO_PROTO_TLSv1_1", i(16)),
        ("STREAM_CRYPTO_PROTO_TLSv1_2", i(32)),
        ("STREAM_CRYPTO_PROTO_TLSv1_3", i(64)),
    ]
}

// ---------------------------------------------------------------------------
// stream_select
// ---------------------------------------------------------------------------

/// A by-ref array argument of stream_select (None when null).
fn select_array(v: Option<&Value>) -> Option<PhpArray> {
    match v.map(deref) {
        Some(Value::Array(a)) => Some(a),
        _ => None,
    }
}

/// _php_stream_cast's warning for stream `el`.
fn select_unsupported(host: &mut dyn Host, el: &Value) {
    let Some(m) = host.stream_meta(el) else {
        return;
    };
    let label = match m.wrapper_type {
        "" => "stream",
        w => w,
    };
    let msg = format!(
        "Cannot represent a stream of type {} as a select()able descriptor",
        m.stream_type
    );
    let e = StreamError::warning(Code::CastNotSupported, label, msg);
    if let Err(t) = stream_errors::add(host, "stream_select", e) {
        host.set_pending_throw(t);
    }
}

/// The end of stream_select's operation, before it goes on to throw or
/// warn on its own: an exception the report threw stays pending.
fn select_end(host: &mut dyn Host) {
    if let Err(t) = stream_errors::end(host, "stream_select") {
        host.set_pending_throw(t);
    }
}

fn fn_stream_select(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let arrays = [
        select_array(args.first()),
        select_array(args.get(1)),
        select_array(args.get(2)),
    ];
    // Z_PARAM_LONG_OR_NULL: a float with a fraction is deprecated.
    let mut long_or_null = |v: Option<Value>| -> Result<Option<i64>, Thrown> {
        Ok(match v {
            None | Some(Value::Null) => None,
            Some(Value::Float(f)) if f.is_finite() && f.fract() != 0.0 => {
                crate::zend::operators::incompatible_double_to_long_error(host, f)?;
                Some(f as i64)
            }
            Some(v) => Some(conv::to_int(&v)),
        })
    };
    let sec = long_or_null(args.get(3).map(deref))?;
    let usec = long_or_null(args.get(4).map(deref))?;
    check_context_param(host, args, 5, "stream_select")?;
    fetch_context(host, args, 5, "stream_select");

    let mut sets: [libc::fd_set; 3] = unsafe { std::mem::zeroed() };
    for s in sets.iter_mut() {
        unsafe { libc::FD_ZERO(s) };
    }
    let mut max_fd: RawFd = 0;
    let mut nsets = 0;
    let mut spare = None;
    // php's `php_stream_from_zval_no_verify` on an element that is not a
    // stream raises a TypeError but carries on: the select still runs (and
    // rewrites the arrays) before the exception surfaces.
    let mut pending: Option<Thrown> = None;
    for (i, a) in arrays.iter().enumerate() {
        if let Some(a) = a {
            for el in a.values() {
                let el = deref(el);
                if let Some((fd, _)) = select_fd(host, &el, &mut spare)? {
                    if fd < 0 {
                        // (a socket that was never connected)
                        continue;
                    }
                    // (PHP_SAFE_FD_SET: one too large is refused below)
                    if (fd as usize) < libc::FD_SETSIZE {
                        unsafe { libc::FD_SET(fd, &mut sets[i]) };
                    }
                    max_fd = max_fd.max(fd);
                    nsets += 1;
                } else if !matches!(el, Value::Resource(_)) {
                    pending.get_or_insert_with(|| {
                        Thrown::type_error(
                            "stream_select(): supplied argument is not a valid stream resource",
                        )
                    });
                } else if host.stream_meta(&el).is_some() {
                    select_unsupported(host, &el);
                } else {
                    // A closed stream or another kind of resource.
                    pending.get_or_insert_with(|| {
                        Thrown::type_error(
                            "stream_select(): supplied resource is not a valid stream resource",
                        )
                    });
                }
            }
        }
    }
    // The TypeError (and what the operation's end throws) is the previous
    // exception of a ValueError.
    let fail = |host: &mut dyn Host, pending: Option<Thrown>, message: &str| {
        if let Some(t) = pending {
            host.set_pending_throw(t);
        }
        select_end(host);
        let t = Thrown::error("ValueError", message);
        if host.has_pending_throw() {
            host.set_pending_throw(t);
            return Ok(Value::Bool(false));
        }
        Err(t)
    };
    if nsets == 0 {
        return fail(host, pending, "No stream arrays were passed");
    }
    if max_fd >= libc::FD_SETSIZE as i32 {
        crate::main::network::fd_setsize_warning(host, "stream_select", max_fd)?;
        return pending.map_or(Ok(Value::Bool(false)), Err);
    }
    if sec.is_none() && usec.is_some_and(|u| u != 0) {
        return fail(
            host,
            pending,
            "stream_select(): Argument #5 ($microseconds) must be null when argument #4 ($seconds) is null",
        );
    }
    let mut tv = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut tvp: *mut libc::timeval = std::ptr::null_mut();
    if let Some(sec) = sec {
        let usec = usec.unwrap_or(0);
        if sec < 0 {
            return fail(
                host,
                pending,
                "stream_select(): Argument #4 ($seconds) must be greater than or equal to 0",
            );
        }
        if usec < 0 {
            return fail(
                host,
                pending,
                "stream_select(): Argument #5 ($microseconds) must be greater than or equal to 0",
            );
        }
        tv.tv_sec = (sec + usec / 1_000_000) as libc::time_t;
        tv.tv_usec = (usec % 1_000_000) as libc::suseconds_t;
        tvp = &mut tv;
    }

    // Streams with buffered unread data count as readable immediately.
    if let Some(r) = &arrays[0] {
        let mut ready = PhpArray::new();
        for (k, el) in r.iter() {
            let el_v = deref(el);
            // (a stream without a descriptor counts too)
            if matches!(host.stream_select_fd(&el_v), Some((_, true)))
                || host.stream_meta(&el_v).is_some_and(|m| m.unread_bytes > 0)
            {
                ready.insert(k.clone(), el.clone());
            }
        }
        if !ready.is_empty() {
            let n = ready.len() as i64;
            write_ref(args.first(), Value::Array(ready));
            for (i, a) in arrays.iter().enumerate().skip(1) {
                if a.is_some() {
                    write_ref(args.get(i), Value::Array(PhpArray::new()));
                }
            }
            return pending.map_or(Ok(Value::Int(n)), Err);
        }
    }

    let (rp, rest) = sets.split_at_mut(1);
    let (wp, ep) = rest.split_at_mut(1);
    // No retry on EINTR: php reports an interrupted select (a signal
    // arrived) as a warning and false, so the handler runs right after.
    let n = unsafe { libc::select(max_fd + 1, &mut rp[0], &mut wp[0], &mut ep[0], tvp) };
    if n == -1 {
        let e = errno();
        select_end(host);
        crate::warn(
            host,
            "stream_select",
            &format!(
                "Unable to select [{e}]: {} (max_fd={max_fd})",
                crate::main::streams::strerror(e)
            ),
        )?;
        return pending.map_or(Ok(Value::Bool(false)), Err);
    }
    // (the casts below are outside the operation: errors of their own)
    select_end(host);
    for (i, a) in arrays.iter().enumerate() {
        let Some(a) = a else { continue };
        let mut kept = PhpArray::new();
        for (k, el) in a.iter() {
            if let Some((fd, _)) = select_fd(host, &deref(el), &mut spare)? {
                if (0..libc::FD_SETSIZE as RawFd).contains(&fd)
                    && unsafe { libc::FD_ISSET(fd, &sets[i]) }
                {
                    kept.insert(k.clone(), el.clone());
                }
            }
            select_end(host);
        }
        write_ref(args.get(i), Value::Array(kept));
    }
    pending.map_or(Ok(Value::Int(n as i64)), Err)
}

/// `php_stream_fopen_tmpfile`, already unlinked.
pub(crate) fn tmpfile() -> Option<OwnedFd> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::env::temp_dir().join("phpXXXXXX");
    let mut name = [path.as_os_str().as_bytes(), b"\0"].concat();
    unsafe {
        let fd = libc::mkstemp(name.as_mut_ptr() as *mut libc::c_char);
        if fd < 0 {
            return None;
        }
        libc::unlink(name.as_ptr() as *const libc::c_char);
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        Some(OwnedFd::from_raw_fd(fd))
    }
}

/// php_stream_cast(PHP_STREAM_AS_FD_FOR_SELECT) with errors shown: a user
/// stream casts to the stream its `stream_cast` returns.
///
/// A php://temp stream still in memory (a data: URL is one too) casts to a
/// temporary file, always ready: `spare` is an empty one for all of them.
fn select_fd(
    host: &mut dyn Host,
    el: &Value,
    spare: &mut Option<OwnedFd>,
) -> Result<Option<(RawFd, bool)>, Thrown> {
    let Value::Resource(r) = el else {
        return Ok(None);
    };
    let me = r.id;
    let was = host.stream_no_fclose(el, true);
    let inner = us::with(host, el, |s, h| s.cast(h, us::CAST_FOR_SELECT, true, me));
    host.stream_no_fclose(el, was);
    let Some(inner) = inner else {
        let temp = |m: &crate::StreamMeta| matches!(m.stream_type, "TEMP" | "RFC2397");
        return Ok(match host.stream_select_fd(el) {
            None if host.stream_meta(el).as_ref().is_some_and(temp) => {
                if spare.is_none() {
                    *spare = tmpfile();
                }
                spare.as_ref().map(|f| (f.as_raw_fd(), false))
            }
            None if host
                .stream_fd_mut(el)
                .is_some_and(|f| f.sock().is_some() && f.raw_fd().is_none()) =>
            {
                Some((-1, false))
            }
            fd => fd,
        });
    };
    let Some(inner) = inner else {
        return Ok(None);
    };
    let fd = select_fd(host, &inner, spare)?;
    if fd.is_none() {
        select_unsupported(host, &inner);
    }
    Ok(fd)
}

/// `stream_isatty($stream)`: isatty(2) on the stream's fd.
fn fn_stream_isatty(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let v = deref(&args[0]);
    Ok(Value::Bool(match host.stream_select_fd(&v) {
        Some((fd, _)) => unsafe { libc::isatty(fd) == 1 },
        None => false,
    }))
}

fn fn_stream_context_get_default(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let ctx = host.default_stream_context();
    if let Some(Value::Array(opts)) = args.first().map(deref) {
        parse_context_options(host, &ctx, &opts)?;
    }
    Ok(ctx)
}

/// `stream_context_set_default(array $options)`: the default context, with
/// `$options` applied.
fn fn_stream_context_set_default(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    // php_stream_context_options_has_error_settings
    let key = |k: &str| ArrayKey::from_bytes(k.as_bytes());
    if let Some(Value::Array(opts)) = args.first().map(deref) {
        if let Some(Value::Array(o)) = opts.get(&key("stream")).map(deref) {
            let set = |k: &&str| o.get(&key(k)).is_some();
            if ["error_mode", "error_store", "error_handler"]
                .iter()
                .any(set)
            {
                host.default_stream_context();
                return Err(Thrown::error(
                    "ValueError",
                    "Stream error handling options cannot be set on the default context",
                ));
            }
        }
    }
    fn_stream_context_get_default(host, args)
}

fn fn_stream_get_contents(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, kind) = stream_param(host, args, 0, "stream_get_contents", "stream")?;
    let maxlen = int_arg(args, 1, -1);
    let offset = int_arg(args, 2, -1);
    if maxlen < -1 {
        return Err(Thrown::error(
            "ValueError",
            "stream_get_contents(): Argument #2 ($length) must be greater than or equal to -1",
        ));
    }
    if offset >= 0 {
        // A forward seek is relative, so an unseekable stream can emulate it.
        let ok = match host.stream_tell(&h) {
            Some(pos) if offset > pos => stream_seek(
                host,
                "stream_get_contents",
                &h,
                offset - pos,
                libc::SEEK_CUR,
            )?,
            Some(pos) if offset < pos => {
                stream_seek(host, "stream_get_contents", &h, offset, libc::SEEK_SET)?
            }
            _ => true,
        };
        if !ok {
            crate::warn(
                host,
                "stream_get_contents",
                &format!("Failed to seek to position {offset} in the stream"),
            )?;
            return Ok(Value::Bool(false));
        }
    }
    if maxlen == 0 {
        return Ok(Value::str(""));
    }
    if maxlen > 0 && kind == StreamKind::Memory {
        // _php_stream_copy_to_mem: one read returns at most a buffer's worth
        // from an extension's stream (zip entries), so read on to `$length`.
        let mut out = Vec::new();
        while out.len() < maxlen as usize && !host.stream_eof(&h) {
            match host.stream_read(&h, maxlen - out.len() as i64) {
                Some(b) if !b.is_empty() => out.extend_from_slice(&b),
                _ => break,
            }
        }
        return Ok(Value::str(out));
    }
    // php_stream_copy_to_mem failing still returns ""
    Ok(Value::str(host.stream_read(&h, maxlen).unwrap_or_default()))
}

fn fn_stream_get_meta_data(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    stream_get_meta_data_impl(host, args, "stream_get_meta_data")
}

/// `socket_get_status`: php's alias of `stream_get_meta_data`.
pub(crate) fn fn_socket_get_status(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    stream_get_meta_data_impl(host, args, "socket_get_status")
}

fn stream_get_meta_data_impl(
    host: &mut dyn Host,
    args: &[Value],
    fname: &str,
) -> Result<Value, Thrown> {
    let (h, _) = stream_param(host, args, 0, fname, "stream")?;
    // a user stream's `eof` is php_stream_eof (it asks the stream)
    let user_eof = us::with(host, &h, |_, _| ()).map(|()| host.stream_eof(&h));
    let Some(mut m) = host.stream_meta(&h) else {
        return Ok(Value::Bool(false));
    };
    if let Some(e) = user_eof {
        m.eof = e;
    }
    let mut a = PhpArray::new();
    let mut put = |k: &str, v: Value| {
        a.insert(ArrayKey::from_bytes(k.as_bytes()), v);
    };
    // The TLS layer's META_DATA_API answer comes first.
    if let Some(c) = m.crypto {
        put("crypto", c);
    }
    let own_meta = m.rfc2397.is_some();
    if let Some(Value::Array(meta)) = m.rfc2397 {
        for (k, v) in meta.iter() {
            a.insert(k.clone(), v.clone());
        }
    }
    let mut put = |k: &str, v: Value| {
        a.insert(ArrayKey::from_bytes(k.as_bytes()), v);
    };
    // A TEMP stream answers META_DATA_API itself, so php skips these three.
    if m.stream_type != "TEMP" && !own_meta {
        put("timed_out", Value::Bool(m.timed_out));
        put("blocked", Value::Bool(m.blocked));
        put("eof", Value::Bool(m.eof));
    }
    if let Some(d) = m.wrapper_data {
        put("wrapper_data", d);
    }
    // Pipes have no wrapper and no uri; directory streams no uri.
    if !m.wrapper_type.is_empty() {
        put("wrapper_type", Value::str(m.wrapper_type));
    }
    put("stream_type", Value::str(m.stream_type));
    put("mode", Value::str(m.mode));
    put("unread_bytes", Value::Int(m.unread_bytes));
    put("seekable", Value::Bool(m.seekable));
    if !m.uri.is_empty() {
        put("uri", Value::str(m.uri));
    }
    Ok(Value::Array(a))
}

/// `stream_get_line($stream, $length, $ending = "")`: read up to `$length`
/// bytes (0 = the default chunk), stopping before `$ending` (consumed).
fn fn_stream_get_line(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, _) = stream_param(host, args, 0, "stream_get_line", "stream")?;
    let mut max = int_arg(args, 1, 0);
    if max < 0 {
        return Err(Thrown::error(
            "ValueError",
            "stream_get_line(): Argument #2 ($length) must be greater than or equal to 0",
        ));
    }
    if max == 0 {
        max = 8192;
    }
    if !reserve_read_chunk(host, &h) {
        return Ok(Value::Null);
    }
    let ending = str_arg(args, 2);
    if let Some(r) = host.stream_get_record(&h, max as usize, &ending) {
        return Ok(r.map_or(Value::Bool(false), Value::str));
    }
    host.stream_note_line_read(&h, false);
    let r = get_line(host, &h, max, &ending);
    host.stream_note_line_read(&h, true);
    r
}

fn get_line(host: &mut dyn Host, h: &Value, max: i64, ending: &[u8]) -> Result<Value, Thrown> {
    let mut out = Vec::new();
    while (out.len() as i64) < max {
        let Some(b) = host.stream_read(h, 1) else {
            break;
        };
        if b.is_empty() {
            break;
        }
        out.extend_from_slice(&b);
        if !ending.is_empty() && out.ends_with(ending) {
            out.truncate(out.len() - ending.len());
            return Ok(Value::str(out));
        }
    }
    // php_stream_get_record: no delimiter, short of $length and not at
    // eof (a non-blocking stream out of data) returns false and leaves the
    // data buffered; so does nothing at eof
    let eof = host.stream_eof(h);
    if (out.len() as i64) < max && !eof && host.stream_push_back(h, &out) {
        return Ok(Value::Bool(false));
    }
    if out.is_empty() {
        return Ok(Value::Bool(false));
    }
    Ok(Value::str(out))
}

fn fn_stream_is_local(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let v = args.first().map(deref).unwrap_or(Value::Null);
    check_context_param(host, args, 1, "stream_is_local")?;
    if let Value::Resource(_) = v {
        let (h, _) = stream_param(host, args, 0, "stream_is_local", "stream")?;
        // A stream without a wrapper (pipe, socket) is not local in php.
        let wrapperless = host
            .stream_meta(&h)
            .is_some_and(|m| m.wrapper_type.is_empty());
        return Ok(Value::Bool(!wrapperless));
    }
    let url = conv::to_string_bytes(&v);
    fetch_context(host, args, 1, "stream_is_local");
    let (scheme, _) = split_scheme(&url);
    let lower = scheme.to_ascii_lowercase();
    // Wrappers with is_url=1 in php: http, https, ftp, ftps, data (rfc2397).
    let is_url = matches!(
        lower.as_slice(),
        b"http" | b"https" | b"ftp" | b"ftps" | b"data"
    );
    // php also treats "data:" (no slashes) as the rfc2397 wrapper.
    let is_data = url.len() >= 5 && url[..5].eq_ignore_ascii_case(b"data:");
    Ok(Value::Bool(!(is_url || is_data)))
}

/// `stream_supports_lock`: plain-file and fd streams lock (flock).
fn fn_stream_supports_lock(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, _) = stream_param(host, args, 0, "stream_supports_lock", "stream")?;
    Ok(Value::Bool(crate::ext::standard::file::supports_lock(
        host, &h,
    )))
}

fn fn_stream_resolve_include_path(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let name = path_param(args, 0, "stream_resolve_include_path", "filename")?;
    Ok(resolve_include_path(host, &name)
        .map(Value::str)
        .unwrap_or(Value::Bool(false)))
}

/// `posix_isatty` is in ext/posix; sapi_windows_vt100_support exists on
/// Windows only.
pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("stream_get_wrappers", fn_stream_get_wrappers),
            ("stream_filter_append", fn_stream_filter_append),
            ("stream_filter_prepend", fn_stream_filter_prepend),
            ("stream_filter_remove", fn_stream_filter_remove),
            ("stream_copy_to_stream", fn_stream_copy_to_stream),
            ("stream_context_create", fn_stream_context_create),
            ("stream_context_get_options", fn_stream_context_get_options),
            ("stream_context_set_params", fn_stream_context_set_params),
            ("stream_context_get_params", fn_stream_context_get_params),
            ("stream_context_set_option", fn_stream_context_set_option),
            ("stream_context_set_options", fn_stream_context_set_options),
            ("stream_set_blocking", fn_stream_set_blocking),
            ("stream_set_write_buffer", fn_stream_set_write_buffer),
            ("stream_supports_lock", fn_stream_supports_lock),
            ("set_file_buffer", fn_set_file_buffer),
            ("stream_socket_server", fn_stream_socket_server),
            ("stream_socket_client", fn_stream_socket_client),
            ("stream_socket_accept", fn_stream_socket_accept),
            ("stream_socket_get_name", fn_stream_socket_get_name),
            ("stream_socket_shutdown", fn_stream_socket_shutdown),
            ("stream_socket_pair", fn_stream_socket_pair),
            ("stream_socket_sendto", fn_stream_socket_sendto),
            ("stream_socket_recvfrom", fn_stream_socket_recvfrom),
            (
                "stream_socket_enable_crypto",
                fn_stream_socket_enable_crypto,
            ),
            ("stream_get_transports", fn_stream_get_transports),
            ("stream_set_timeout", fn_stream_set_timeout),
            ("socket_set_timeout", fn_socket_set_timeout),
            ("stream_set_read_buffer", fn_stream_set_read_buffer),
            ("stream_set_chunk_size", fn_stream_set_chunk_size),
            ("socket_get_status", fn_socket_get_status),
            ("socket_set_blocking", fn_socket_set_blocking),
            ("stream_select", fn_stream_select),
            ("stream_isatty", fn_stream_isatty),
            ("stream_context_get_default", fn_stream_context_get_default),
            ("stream_context_set_default", fn_stream_context_set_default),
            ("stream_get_contents", fn_stream_get_contents),
            ("stream_get_meta_data", fn_stream_get_meta_data),
            ("stream_get_line", fn_stream_get_line),
            ("stream_is_local", fn_stream_is_local),
            (
                "stream_resolve_include_path",
                fn_stream_resolve_include_path,
            ),
        ],
    );
}
