//! zlib_fopen_wrapper.c's stream: a `gzFile` over a duplicate of the inner
//! stream's descriptor; and the inner stream itself, which `gzopen`,
//! `bzopen` & co. open through the stream wrappers and cast to one.

use std::ffi::{c_int, c_uint, CString};
use std::fs::File;
use std::io::{Seek, Write};
use std::os::fd::{AsRawFd, BorrowedFd, IntoRawFd, OwnedFd};

use libz_sys as z;
use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, Value};

use crate::ext::standard::file;
use crate::main::streams::ops::StreamOps;
use crate::main::streams::stream_errors::{self, Code, StreamError, NO_WRAPPER, OF_STREAM};
use crate::main::streams::{self, strerror, userspace as us};
use crate::{Host, Thrown};

/// Opens `path` through the stream wrappers (php_stream_open_wrapper_ex)
/// and casts the stream to a descriptor (PHP_STREAM_AS_FD), reporting what
/// fails. `must_seek` is STREAM_MUST_SEEK.
pub(crate) fn open_inner(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
    mode: &[u8],
    must_seek: bool,
) -> Result<Option<(Value, OwnedFd)>, Thrown> {
    let scheme = streams::split_scheme(path).0.to_ascii_lowercase();
    let bad_mode = scheme == b"file" && streams::parse_fopen_mode(mode).is_none();
    let opened = if bad_mode || matches!(&scheme[..], b"http" | b"https") {
        let args = [Value::str(path), Value::str(mode)];
        Some(file::fopen_as(host, fname, &args)?)
    } else {
        file::open_stream(host, fname, path, mode, &Value::Null, false)?
    };
    let Some(res @ Value::Resource(_)) = opened else {
        return Ok(None);
    };
    let output = path.eq_ignore_ascii_case(b"php://output");
    let fd = if must_seek && (output || lacks_seek(host, &res)) {
        make_seekable(host, &res, path, mode)
    } else if streams::is_filter_url(path) {
        cast_failed("Cannot cast a filtered stream on this system".into());
        None
    } else {
        cast_to_fd(host, &res)
    };
    crate::flush_stream_diags(host, fname)?;
    if fd.is_none() {
        host.stream_close(&res);
    }
    Ok(fd.map(|fd| (res, fd)))
}

fn cast_failed(msg: String) {
    let e = StreamError::warning(Code::CastNotSupported, OF_STREAM, msg);
    stream_errors::push(e.non_terminating());
}

/// Whether the stream's ops have no `seek`: sockets, and the streams of
/// ext/bz2 (php://output, which is told by its URL, has none either).
fn lacks_seek(host: &dyn Host, res: &Value) -> bool {
    host.stream_sock_info(res).is_some()
        || host
            .stream_meta(res)
            .is_some_and(|m| m.stream_type == "BZip2")
}

/// `_php_stream_make_seekable`: the rest of the stream in a temporary file.
fn make_seekable(host: &mut dyn Host, res: &Value, path: &[u8], mode: &[u8]) -> Option<OwnedFd> {
    if mode.first() == Some(&b'r') {
        let data = host.stream_read(res, -1).unwrap_or_default();
        return temp_file(&data);
    }
    let msg = [b"could not make seekable - ", path].concat();
    stream_errors::push(StreamError::warning(
        Code::MakeSeekableFailed,
        NO_WRAPPER,
        msg,
    ));
    None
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
        cast_failed("Cannot represent a stream of type user-space as a File Descriptor".into());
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
        let data = host.stream_read(res, -1).unwrap_or_default();
        return temp_file(&data);
    }
    cast_failed(format!(
        "Cannot represent a stream of type {label} as a File Descriptor"
    ));
    None
}

/// The descriptor of a URL that opens without the host, for the wrappers'
/// openers: `data:` and the standard streams.
pub(crate) fn hostless_fd(path: &[u8], reads: bool) -> Option<OwnedFd> {
    if streams::is_data_url(path) {
        let data = streams::parse_data_url(path).ok()?.0;
        return reads.then(|| temp_file(&data)).flatten();
    }
    let n = match &path.to_ascii_lowercase()[..] {
        b"php://stdin" => 0,
        b"php://stdout" => 1,
        b"php://stderr" => 2,
        _ => return None,
    };
    // SAFETY: borrowed for the duplication only.
    unsafe { BorrowedFd::borrow_raw(n) }
        .try_clone_to_owned()
        .ok()
}

/// An unnamed temporary file holding `data`, at its start.
pub(crate) fn temp_file(data: &[u8]) -> Option<OwnedFd> {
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
    /// The stream `gzopen` opened, closed with this one.
    inner: Option<Value>,
    written: bool,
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
        Some(GzStream {
            gz,
            inner,
            written: false,
        })
    }

    /// The context's `zlib` `level` option.
    pub(crate) fn set_level(&mut self, options: &Value) {
        let Some(level) = level_option(options) else {
            return;
        };
        let (code, msg) = match try_get_long(&level) {
            None => (
                Code::InvalidParam,
                format!(
                    "zlib \"level\" context option must be of type int, {} given",
                    crate::zend::zpp::zval_type_name_by(&level, |_| None)
                ),
            ),
            Some(n) => {
                let r = unsafe { z::gzsetparams(self.gz, n as c_int, z::Z_DEFAULT_STRATEGY) };
                if r == z::Z_OK {
                    return;
                }
                (
                    Code::Generic,
                    "failed setting compression level".to_string(),
                )
            }
        };
        stream_errors::push(StreamError::warning(code, "ZLIB", msg).non_terminating());
    }

    fn error(&self) -> c_int {
        let mut e: c_int = 0;
        unsafe { z::gzerror(self.gz, &mut e) };
        e
    }

    /// php_gziop_report_errors
    fn io_error(&self, count: usize, verb: &str) -> Option<String> {
        let errno = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        (self.error() == z::Z_ERRNO).then(|| {
            format!(
                "{verb} of {count} bytes failed with errno={errno} {}",
                strerror(errno)
            )
        })
    }

    /// Everything that is left, read by 8192 bytes; what a failed read says
    /// goes to `errors`. None when the first read failed.
    pub(crate) fn read_all(&mut self, errors: &mut Vec<(i64, String)>) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        let mut buf = vec![0; 8192];
        let mut eof = false;
        while !eof {
            match self.read(&mut buf, &mut eof, errors) {
                0 => break,
                n if n < 0 => return (!out.is_empty()).then_some(out),
                n => out.extend_from_slice(&buf[..n as usize]),
            }
        }
        Some(out)
    }

    /// `gzclose`, and whether it succeeded.
    fn finish(&mut self) -> bool {
        let mut ok = false;
        if !self.gz.is_null() {
            unsafe {
                if self.written {
                    z::gzflush(self.gz, z::Z_SYNC_FLUSH);
                }
                ok = z::gzclose(self.gz) == z::Z_OK;
            }
            self.gz = std::ptr::null_mut();
        }
        ok
    }
}

/// php_stream_context_get_option(context, "zlib", "level")
pub(crate) fn level_option(options: &Value) -> Option<Value> {
    let get = |v: &Value, k: &[u8]| match v {
        Value::Array(a) => a.get(&ArrayKey::from_bytes(k)).map(deref),
        _ => None,
    };
    get(&get(options, b"zlib")?, b"level")
}

/// zval_try_get_long, for the types that have a number.
fn try_get_long(v: &Value) -> Option<i64> {
    match v {
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => Some(conv::to_int(v)),
        Value::Str(s) => conv::numeric_string(s.as_bytes()).map(|_| conv::to_int(v)),
        _ => None,
    }
}

impl StreamOps for GzStream {
    fn label(&self) -> &'static str {
        "ZLIB"
    }

    /// php_gziop_read
    fn read(&mut self, buf: &mut [u8], eof: &mut bool, diags: &mut Vec<(i64, String)>) -> isize {
        if self.gz.is_null() {
            return -1;
        }
        let n = unsafe { z::gzread(self.gz, buf.as_mut_ptr().cast(), buf.len() as c_uint) };
        if n < 0 {
            let error = self.io_error(buf.len(), "Read");
            diags.extend(error.map(|m| (crate::E_NOTICE, m)));
        }
        if unsafe { z::gzeof(self.gz) } != 0 {
            *eof = true;
        }
        n as isize
    }

    /// php_gziop_write
    fn write(&mut self, data: &[u8]) -> isize {
        if self.gz.is_null() {
            return -1;
        }
        self.written = true;
        let mut total = 0;
        for chunk in data.chunks(c_int::MAX as usize) {
            let n = unsafe { z::gzwrite(self.gz, chunk.as_ptr().cast(), chunk.len() as c_uint) };
            if n <= 0 {
                if total == 0 && self.error() != z::Z_OK {
                    if let Some(msg) = self.io_error(chunk.len(), "Write") {
                        stream_errors::push(StreamError::notice(Code::WriteFailed, OF_STREAM, msg));
                    }
                    return -1;
                }
                break;
            }
            total += n as isize;
        }
        total
    }

    fn can_seek(&self) -> bool {
        true
    }

    /// php_gziop_seek
    fn seek(&mut self, offset: i64, whence: i32) -> (i32, i64) {
        if whence == libc::SEEK_END {
            super::seek_end_unsupported();
            return (-1, unsafe { z::gztell(self.gz) } as i64);
        }
        let at = unsafe { z::gzseek(self.gz, offset as z::z_off_t, whence) } as i64;
        if at < 0 {
            return (-1, unsafe { z::gztell(self.gz) } as i64);
        }
        (0, at)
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
