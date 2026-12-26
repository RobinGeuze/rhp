//! zlib_fopen_wrapper.c's stream: a `gzFile` over a duplicate of the inner
//! stream's descriptor; and the inner stream itself, which `gzopen`,
//! `bzopen` & co. open through the stream wrappers and cast to one.

use std::ffi::{c_int, c_uint, CString};
use std::fs::File;
use std::io::{Seek, Write};
use std::os::fd::{AsRawFd, BorrowedFd, IntoRawFd, OwnedFd};

use libz_sys as z;
use rhp_values::ops::deref;
use rhp_values::{ArrayKey, Value};

use crate::ext::standard::{file, http_fopen_wrapper as http};
use crate::main::streams::ops::StreamOps;
use crate::main::streams::stream_errors::{self, Code, StreamError, NO_WRAPPER, OF_STREAM};
use crate::main::streams::{self, strerror, userspace as us};
use crate::zend::zpp::try_get_long;
use crate::{Host, Thrown};

/// How `gzopen` & co. and the `compress.*` wrappers open the stream they
/// work on.
#[derive(Clone, Copy)]
pub(crate) struct InnerOptions {
    /// REPORT_ERRORS: an opener gets none, and its caller only says
    /// "operation failed".
    pub report: bool,
    /// STREAM_MUST_SEEK.
    pub must_seek: bool,
}

/// Opens `path` through the stream wrappers (php_stream_open_wrapper_ex)
/// and casts the stream to a descriptor (PHP_STREAM_AS_FD), reporting what
/// fails.
pub(crate) fn open_inner(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
    mode: &[u8],
    ctx: &Value,
    options: InnerOptions,
) -> Result<Option<(Value, OwnedFd)>, Thrown> {
    let bad_mode = streams::split_scheme(path).0 == b"file"
        && !streams::is_data_url(path)
        && streams::parse_fopen_mode(mode).is_none();
    let given = host.stream_set_open_options(0);
    let seek = if options.must_seek { us::MUST_SEEK } else { 0 };
    let given = given | us::WILL_CAST | seek;
    let opened = if !options.report {
        if bad_mode {
            return Ok(None);
        }
        host.stream_set_open_options(given);
        open_quietly(host, fname, path, mode, ctx)?
    } else if bad_mode || http::is_url_stream(path) {
        let args = [Value::str(path), Value::str(mode)];
        Some(file::fopen_as(host, fname, &args)?)
    } else {
        host.stream_set_open_options(given);
        file::open_stream(host, fname, path, mode, ctx, false)?
    };
    let Some(res @ Value::Resource(_)) = opened else {
        return Ok(None);
    };
    let output = path.eq_ignore_ascii_case(b"php://output");
    let fd = if options.must_seek && (output || lacks_seek(host, &res)) {
        make_seekable(host, &res, path, mode, options.report)
    } else {
        cast_to_fd(host, &res)
    };
    crate::flush_stream_diags(host, fname)?;
    if fd.is_none() {
        host.stream_close(&res);
    }
    Ok(fd.map(|fd| (res, fd)))
}

/// php_stream_open_wrapper_ex without REPORT_ERRORS. (The warning about an
/// unknown wrapper is given all the same.)
pub(crate) fn open_quietly(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
    mode: &[u8],
    ctx: &Value,
) -> Result<Option<Value>, Thrown> {
    let user = us::locate(host, path).is_some();
    let located = if user {
        streams::Located::Wrapper(path.to_vec())
    } else {
        crate::locate_url(host, fname, path)?
    };
    let is_url = !user && (http::is_url_stream(path) || streams::is_data_url(path));
    let r = if is_url && !us::ini_on(host, b"allow_url_fopen") {
        Ok(None)
    } else if is_url && http::is_url_stream(path) {
        let ctx = match ctx {
            Value::Resource(_) => ctx.clone(),
            Value::Bool(_) => Value::Null, // `NO_CONTEXT`
            _ => host.default_stream_context(),
        };
        http::open_quietly(host, fname, path, mode, &ctx)
    } else {
        let plain = matches!(
            located,
            streams::Located::Plain(_) | streams::Located::Unknown(_)
        );
        let target = match &located {
            streams::Located::Plain(_) => Some(path.to_vec()),
            streams::Located::Wrapper(p) => Some(p.clone()),
            streams::Located::Unknown(_) => Some(crate::zend::virtual_cwd::expand_local(path)),
            streams::Located::RemoteHost => None,
        };
        // (an unknown scheme's path is named as given)
        let named = match located {
            streams::Located::Unknown(_) => path,
            _ => streams::file_path(path),
        };
        let allowed =
            |_: &Vec<u8>| !plain || crate::main::fopen_wrappers::check_queued(named, true);
        Ok(target
            .filter(allowed)
            .and_then(|t| host.stream_open_ctx(&t, mode, ctx)))
    };
    // (what the inner wrapper logged is not shown)
    streams::take_wrapper_error();
    streams::clear_errno();
    r
}

/// A failed `_php_stream_cast` of `res`.
fn cast_failed(host: &dyn Host, res: &Value, msg: String) {
    let meta = host.stream_meta(res);
    let wrapper = meta.map_or(OF_STREAM, |m| m.wrapper_type);
    stream_errors::push(StreamError::warning(Code::CastNotSupported, wrapper, msg));
}

/// Whether the stream's ops have no `seek`: sockets, compressed entries of
/// a zip, and the streams of ext/bz2 (php://output, which is told by its URL, has none either).
fn lacks_seek(host: &dyn Host, res: &Value) -> bool {
    host.stream_sock_info(res).is_some()
        || host
            .stream_meta(res)
            .is_some_and(|m| m.stream_type == "BZip2" || m.stream_type == "zip" && !m.seekable)
}

/// `_php_stream_make_seekable`: the rest of the stream in a temporary file.
fn make_seekable(
    host: &mut dyn Host,
    res: &Value,
    path: &[u8],
    mode: &[u8],
    report: bool,
) -> Option<OwnedFd> {
    if mode.first() == Some(&b'r') {
        if let Some(fd) = rest_in_temp_file(host, res) {
            return Some(fd);
        }
    } else {
        host.consume_resource_ids(1);
    }
    if report {
        let msg = [b"could not make seekable - ", path].concat();
        stream_errors::push(StreamError::warning(
            Code::MakeSeekableFailed,
            NO_WRAPPER,
            msg,
        ));
    }
    None
}

/// What is left of the stream, in a temporary file (whose stream takes a
/// resource id in php).
fn rest_in_temp_file(host: &mut dyn Host, res: &Value) -> Option<OwnedFd> {
    host.consume_resource_ids(1);
    let mut data = Vec::new();
    loop {
        match host.stream_read(res, 8192) {
            Some(b) if b.is_empty() || !rhp_values::mem::grow_buffer(&mut data, b.len()) => break,
            Some(b) => data.extend_from_slice(&b),
            // (_php_stream_copy_to_stream_ex: only a failed first read fails)
            None if data.is_empty() => return None,
            None => break,
        }
    }
    temp_file(&data)
}

/// `_php_stream_cast` to a descriptor, duplicated. A user stream leads to
/// the stream its `stream_cast` returns, a php://temp stream moves to a
/// file.
pub(crate) fn cast_to_fd(host: &mut dyn Host, res: &Value) -> Option<OwnedFd> {
    let Value::Resource(r) = res else {
        return None;
    };
    let me = r.id;
    if us::with(host, res, |_, _| ()).is_some() {
        host.stream_flush(res);
        let was = host.stream_no_fclose(res, true);
        let inner = us::with(host, res, |s, h| {
            s.sync(h);
            s.cast(h, us::CAST_AS_STDIO, true, me)
        });
        host.stream_no_fclose(res, was);
        if let Some(fd) = inner.flatten().and_then(|inner| cast_to_fd(host, &inner)) {
            return Some(fd);
        }
        cast_failed(
            host,
            res,
            "Cannot represent a stream of type user-space as a File Descriptor".into(),
        );
        return None;
    }
    if host.stream_filtered(res, false) || host.stream_filtered(res, true) {
        cast_failed(
            host,
            res,
            "Cannot cast a filtered stream on this system".into(),
        );
        return None;
    }
    if let Some(fd) = host.stream_fd(res) {
        // SAFETY: the stream keeps its descriptor open for this call.
        return unsafe { BorrowedFd::borrow_raw(fd) }
            .try_clone_to_owned()
            .ok();
    }
    let label = host.stream_meta(res)?.stream_type;
    if matches!(label, "TEMP" | "RFC2397") {
        return rest_in_temp_file(host, res);
    }
    cast_failed(
        host,
        res,
        format!("Cannot represent a stream of type {label} as a File Descriptor"),
    );
    None
}

/// An unnamed temporary file holding `data`, at its start.
fn temp_file(data: &[u8]) -> Option<OwnedFd> {
    // SAFETY: tmpfile's FILE is closed once its descriptor is duplicated.
    let mut f = unsafe {
        let fp = libc::tmpfile();
        if fp.is_null() {
            return None;
        }
        let f = BorrowedFd::borrow_raw(libc::fileno(fp)).try_clone_to_owned();
        libc::fclose(fp);
        File::from(f.ok()?)
    };
    f.write_all(data).ok()?;
    f.rewind().ok()?;
    Some(f.into())
}

/// `php_gz_stream_data_t`
pub(crate) struct GzStream {
    gz: z::gzFile,
    /// The stream `php_stream_gzopen` opened, closed with this one. (php
    /// asks it for locks whether the script closed it or not.)
    inner: Option<Value>,
}

impl GzStream {
    /// `gzdopen`, which takes `mode`'s letters and digits for the
    /// compression; none when it refuses them.
    pub(crate) fn open(fd: OwnedFd, mode: &[u8], inner: Option<Value>) -> Option<GzStream> {
        let mode = CString::new(mode).ok()?;
        // SAFETY: gzdopen owns the descriptor when it succeeds only.
        let gz = unsafe { z::gzdopen(fd.as_raw_fd(), mode.as_ptr()) };
        if gz.is_null() {
            return None;
        }
        let _ = fd.into_raw_fd();
        Some(GzStream { gz, inner })
    }

    /// The context's `zlib` `level` option.
    pub(crate) fn set_level(&mut self, host: &mut dyn Host, options: &Value) -> Result<(), Thrown> {
        let Some(level) = level_option(options) else {
            return Ok(());
        };
        let (code, msg) = match try_get_long(host, &level)? {
            None => (
                Code::InvalidParam,
                format!(
                    "zlib \"level\" context option must be of type int, {} given",
                    crate::zval_type_name(host, &level)
                ),
            ),
            Some(n) => {
                let r = unsafe { z::gzsetparams(self.gz, n as c_int, z::Z_DEFAULT_STRATEGY) };
                if r == z::Z_OK {
                    return Ok(());
                }
                (
                    Code::Generic,
                    "failed setting compression level".to_string(),
                )
            }
        };
        stream_errors::push(StreamError::warning(code, "ZLIB", msg).non_terminating());
        Ok(())
    }

    fn error(&self) -> c_int {
        let mut e: c_int = 0;
        unsafe { z::gzerror(self.gz, &mut e) };
        e
    }

    /// php_gziop_report_errors
    fn report_errors(&self, count: usize, verb: &str) {
        let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if self.error() == z::Z_ERRNO {
            let msg = format!(
                "{verb} of {count} bytes failed with errno={errno} {}",
                strerror(errno)
            );
            // (the code is ReadFailed for a write, too)
            stream_errors::push(StreamError::notice(Code::ReadFailed, OF_STREAM, msg));
        }
    }

    /// `gzclose`, and whether it succeeded.
    fn finish(&mut self) -> bool {
        if self.gz.is_null() {
            return false;
        }
        let gz = std::mem::replace(&mut self.gz, std::ptr::null_mut());
        // SAFETY: closed once, as the pointer is gone from here on.
        unsafe { z::gzclose(gz) == z::Z_OK }
    }
}

/// php_stream_context_get_option(context, "zlib", "level")
fn level_option(options: &Value) -> Option<Value> {
    let get = |v: &Value, k: &[u8]| match v {
        Value::Array(a) => a.get(&ArrayKey::from_bytes(k)).map(deref),
        _ => None,
    };
    get(&get(options, b"zlib")?, b"level")
}

impl StreamOps for GzStream {
    fn label(&self) -> &'static str {
        "ZLIB"
    }

    /// php_gziop_read
    fn read(&mut self, buf: &mut [u8], eof: &mut bool, _: &mut Vec<(i64, String)>) -> isize {
        if self.gz.is_null() {
            return -1;
        }
        let mut total = 0;
        for chunk in buf.chunks_mut(c_int::MAX as usize) {
            let n = unsafe { z::gzread(self.gz, chunk.as_mut_ptr().cast(), chunk.len() as c_uint) };
            if unsafe { z::gzeof(self.gz) } != 0 {
                *eof = true;
            }
            if n < 0 {
                self.report_errors(chunk.len(), "Read");
                return n as isize;
            }
            total += n as isize;
            if *eof {
                break;
            }
        }
        total
    }

    /// php_gziop_write
    fn write(&mut self, data: &[u8]) -> isize {
        if self.gz.is_null() {
            return -1;
        }
        let mut total = 0;
        for chunk in data.chunks(c_int::MAX as usize) {
            let n = unsafe { z::gzwrite(self.gz, chunk.as_ptr().cast(), chunk.len() as c_uint) };
            if n <= 0 {
                if total == 0 && self.error() != z::Z_OK {
                    self.report_errors(chunk.len(), "Write");
                    return -1;
                }
                break;
            }
            total += n as isize;
        }
        total
    }

    /// php_gziop_flush
    fn flush(&mut self) -> i32 {
        unsafe { z::gzflush(self.gz, z::Z_SYNC_FLUSH) }
    }

    fn can_seek(&self) -> bool {
        true
    }

    /// php_gziop_seek
    fn seek(&mut self, offset: i64, whence: i32, newoffs: &mut i64) -> i32 {
        if whence == libc::SEEK_END {
            stream_errors::push(StreamError::warning(
                Code::SeekNotSupported,
                NO_WRAPPER,
                "SEEK_END is not supported",
            ));
            return -1;
        }
        let at = unsafe { z::gzseek(self.gz, offset as z::z_off_t, whence) } as i64;
        if at < 0 {
            return -1;
        }
        *newoffs = at;
        0
    }

    /// php_gziop_set_option
    fn inner(&self) -> Option<&Value> {
        self.inner.as_ref()
    }

    /// php_gziop_close
    fn close(&mut self, host: &mut dyn Host) -> Result<bool, Thrown> {
        let ok = self.finish();
        if let Some(inner) = self.inner.take().filter(|v| host.stream_is_open(v)) {
            host.stream_close(&inner);
        }
        Ok(ok)
    }
}

impl Drop for GzStream {
    fn drop(&mut self) {
        self.finish();
    }
}
