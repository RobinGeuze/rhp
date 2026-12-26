//! The `zlib` extension (php-src ext/zlib/zlib.c + zlib_fopen_wrapper.c).
//!
//! Three wire formats share one DEFLATE core and differ only in framing:
//!   * raw DEFLATE (RFC 1951)  — `gzdeflate` / `gzinflate`
//!   * zlib (RFC 1950)         — `gzcompress` / `gzuncompress`
//!   * gzip (RFC 1952)         — `gzencode` / `gzdecode`
//!
//! plus `zlib_encode`/`zlib_decode` (any of them, decode auto-detects), the
//! `gzopen` resource family and the `compress.zlib://` wrapper. Everything goes
//! through C zlib with php's exact parameters (see `zraw`), so compressed bytes
//! are identical to php's.

pub(crate) mod context;
pub(crate) mod gz_stream;
pub mod output;
pub(crate) mod zlib_filter;
pub(crate) mod zraw;

use std::any::Any;
use std::rc::Rc;

use gz_stream::{GzStream, InnerOptions};
use rhp_values::ops::deref;
use rhp_values::{conv, PhpArray, Value};

use crate::ext::standard::file::path_param;
use crate::main::streams;
use crate::main::streams::ops::OpsStream;
use crate::main::streams::stream_errors::{self, Code, StreamError, NO_WRAPPER};
use crate::main::streams::{StatInfo, StreamWrapper, WrapperReg};
use crate::{Host, Thrown};

fn bytes_arg(args: &[Value], i: usize) -> rhp_values::PhpStr {
    conv::to_str(&args[i])
}

fn int_arg(args: &[Value], i: usize, default: i64) -> i64 {
    match args.get(i).map(deref) {
        None => default,
        Some(v) => conv::to_int(&v),
    }
}

/// zlib's `zError(status)` message (its `z_errmsg` table).
pub(crate) fn z_error(status: i32) -> String {
    match status {
        2 => "need dictionary",
        1 => "stream end",
        0 => "",
        -1 => "file error",
        -2 => "stream error",
        -3 => "data error",
        -4 => "insufficient memory",
        -5 => "buffer error",
        -6 => "incompatible version",
        _ => "",
    }
    .to_string()
}

/// `PHP_ZLIB_ENCODE_FUNC`: validate level/encoding, then deflate.
fn encode(
    host: &mut dyn Host,
    name: &str,
    data: &[u8],
    level: i64,
    encoding: i64,
    level_argn: u32,
    enc_argn: u32,
) -> Result<Value, Thrown> {
    if !(-1..=9).contains(&level) {
        return Err(Thrown::error(
            "ValueError",
            format!("{name}(): Argument #{level_argn} ($level) must be between -1 and 9"),
        ));
    }
    if !matches!(
        encoding,
        zraw::ENCODING_RAW | zraw::ENCODING_GZIP | zraw::ENCODING_DEFLATE
    ) {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "{name}(): Argument #{enc_argn} ($encoding) must be one of ZLIB_ENCODING_RAW, ZLIB_ENCODING_GZIP, or ZLIB_ENCODING_DEFLATE"
            ),
        ));
    }
    Ok(
        match zraw::deflate(data, level, encoding, zraw::MAX_MEM_LEVEL, false) {
            Ok(out) => Value::str(out),
            Err(status) => {
                host.raise_diagnostic(
                    crate::E_WARNING,
                    format!("{name}(): {}", z_error(status)).as_bytes(),
                );
                Value::Bool(false)
            }
        },
    )
}

/// `PHP_ZLIB_DECODE_FUNC`.
fn decode(host: &mut dyn Host, name: &str, args: &[Value], encoding: i64) -> Result<Value, Thrown> {
    let data = bytes_arg(args, 0);
    let max = int_arg(args, 1, 0);
    if max < 0 {
        return Err(Thrown::error(
            "ValueError",
            format!("{name}(): Argument #2 ($max_length) must be greater than or equal to 0"),
        ));
    }
    Ok(match zraw::decode(&data, encoding, max as usize) {
        Ok(out) => Value::str(out),
        Err(status) => {
            host.raise_diagnostic(
                crate::E_WARNING,
                format!("{name}(): {}", z_error(status)).as_bytes(),
            );
            Value::Bool(false)
        }
    })
}

fn fn_gzdeflate(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    encode(
        host,
        "gzdeflate",
        &bytes_arg(args, 0),
        int_arg(args, 1, -1),
        int_arg(args, 2, zraw::ENCODING_RAW),
        2,
        3,
    )
}
fn fn_gzcompress(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    encode(
        host,
        "gzcompress",
        &bytes_arg(args, 0),
        int_arg(args, 1, -1),
        int_arg(args, 2, zraw::ENCODING_DEFLATE),
        2,
        3,
    )
}
fn fn_gzencode(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    encode(
        host,
        "gzencode",
        &bytes_arg(args, 0),
        int_arg(args, 1, -1),
        int_arg(args, 2, zraw::ENCODING_GZIP),
        2,
        3,
    )
}
fn fn_zlib_encode(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    encode(
        host,
        "zlib_encode",
        &bytes_arg(args, 0),
        int_arg(args, 2, -1),
        int_arg(args, 1, 0),
        3,
        2,
    )
}
fn fn_gzinflate(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    decode(host, "gzinflate", args, zraw::ENCODING_RAW)
}
fn fn_gzuncompress(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    decode(host, "gzuncompress", args, zraw::ENCODING_DEFLATE)
}
/// What the `zlib.inflate` filter makes of `data` with this window.
pub(crate) fn inflate_prefix(data: &[u8], window: i64) -> Vec<u8> {
    let mut out = Vec::new();
    let Ok(mut z) = zraw::ZStream::inflate_init(window) else {
        return out;
    };
    let mut buf = [0u8; 8192];
    let mut at = 0;
    loop {
        z.set_io(&data[at..], &mut buf);
        let before = z.total_in();
        let status = z.run(0);
        let read = (z.total_in() - before) as usize;
        at += read;
        let made = buf.len() - z.avail_out();
        if !rhp_values::mem::grow_buffer(&mut out, made) {
            return out;
        }
        out.extend_from_slice(&buf[..made]);
        if status != libz_sys::Z_OK || (read == 0 && made == 0) {
            return out;
        }
    }
}

fn fn_gzdecode(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    decode(host, "gzdecode", args, zraw::ENCODING_GZIP)
}
fn fn_zlib_decode(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    decode(host, "zlib_decode", args, zraw::ENCODING_ANY)
}

// --- compress.zlib:// --------------------------------------------------------

const SCHEME_PREFIX: &[u8] = b"compress.zlib://";

/// php_stream_gzopen's path: without the scheme, any case, or `zlib:`.
fn inner(url: &[u8]) -> &[u8] {
    [SCHEME_PREFIX, b"zlib:"]
        .into_iter()
        .find(|p| {
            url.get(..p.len())
                .is_some_and(|u| u.eq_ignore_ascii_case(p))
        })
        .map_or(url, |p| &url[p.len()..])
}

/// The `compress.zlib://` wrapper.
pub struct ZlibWrapper;

impl StreamWrapper for ZlibWrapper {
    /// php's zlib wrapper has no `url_stat`: `file_exists`/`is_file`/`stat`
    /// on a `compress.zlib://` URL are false.
    fn exists(&self, _url: &[u8]) -> bool {
        false
    }
    /// The contents of a compressed (or plain) local file, for the readers
    /// that open no stream.
    fn get_contents(&self, url: &[u8]) -> Option<Vec<u8>> {
        let path = inner(url);
        let file = streams::file_path(path);
        if streams::split_scheme(path).0 != b"file"
            || !crate::main::fopen_wrappers::check_queued(file, true)
        {
            return None;
        }
        let flags = libc::O_RDONLY | libc::O_CLOEXEC;
        let fd = crate::zend::virtual_cwd::open(file, flags, 0).ok()?;
        let gz = GzStream::open(fd, b"rb", None)?;
        Some(OpsStream::new(Box::new(gz), b"rb", Vec::new()).read_all())
    }
    fn stat(&self, _url: &[u8]) -> Option<StatInfo> {
        None
    }
    fn has_stream_opener(&self) -> bool {
        true
    }
    fn open_stream(
        &self,
        host: &mut dyn Host,
        url: &[u8],
        mode: &[u8],
        ctx: &Value,
        _diags: &mut Vec<(i64, String)>,
    ) -> Result<Option<Option<OpsStream>>, Thrown> {
        let fname = host.active_function_name();
        gz_open(host, &fname, url, mode, ctx, Some("ZLIB")).map(Some)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub fn wrappers() -> Vec<WrapperReg> {
    vec![WrapperReg {
        scheme: "compress.zlib",
        factory: || Rc::new(ZlibWrapper),
    }]
}

/// php_stream_open_wrapper refuses an empty inner path.
fn non_empty(path: &[u8]) -> Result<(), Thrown> {
    if inner(path).is_empty() {
        return Err(Thrown::error("ValueError", "Path must not be empty"));
    }
    Ok(())
}

/// `$use_include_path`: php_stream_open_wrapper's USE_PATH resolves the
/// inner path when that file exists on the include path.
fn include_path_arg(host: &mut dyn Host, args: &[Value], i: usize, path: Vec<u8>) -> Vec<u8> {
    if !args.get(i).is_some_and(|v| conv::to_bool(&deref(v))) {
        return path;
    }
    host.stream_set_open_options(crate::main::streams::userspace::USE_PATH);
    crate::ext::standard::file::resolve_include_path(host, inner(&path)).unwrap_or(path)
}

// --- gzopen family -----------------------------------------------------------

/// php_stream_gzopen(wrapper, path, mode, options, NULL, context), for the
/// wrapper with that label (which reports a failed open itself) or, without
/// one, for `gzopen` & co. (REPORT_ERRORS).
fn gz_open(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
    mode: &[u8],
    ctx: &Value,
    wrapper: Option<&'static str>,
) -> Result<Option<OpsStream>, Thrown> {
    let report = wrapper.is_none();
    if mode.contains(&b'+') {
        host.stream_set_open_options(0);
        let e = StreamError::warning(
            Code::ModeNotSupported,
            wrapper.unwrap_or(NO_WRAPPER),
            "Cannot open a zlib stream for reading and writing at the same time!",
        );
        if report {
            stream_errors::add(host, fname, e)?;
        } else {
            stream_errors::push(e);
        }
        return Ok(None);
    }
    let options = InnerOptions {
        report,
        must_seek: true,
    };
    let path = inner(path);
    let Some((res, fd)) = gz_stream::open_inner(host, fname, path, mode, ctx, options)? else {
        return Ok(None);
    };
    let Some(mut gz) = GzStream::open(fd, mode, Some(res.clone())) else {
        let reported = if report {
            let e = StreamError::warning(Code::OpenFailed, NO_WRAPPER, "gzopen failed");
            stream_errors::add(host, fname, e)
        } else {
            streams::note_wrapper_error("gzopen failed");
            Ok(())
        };
        host.stream_close(&res);
        return reported.map(|_| None);
    };
    if matches!(ctx, Value::Resource(_)) {
        let options = host.stream_context_options(ctx);
        gz.set_level(host, &options)?;
    }
    let uri = match wrapper {
        Some(_) => [SCHEME_PREFIX, path].concat(),
        None => Vec::new(),
    };
    let mut s = OpsStream::new(Box::new(gz), mode, uri);
    s.no_buffer = true;
    s.wrapper_label = wrapper;
    Ok(Some(s))
}

fn fn_gzopen(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = path_param(args, 0, "gzopen", "filename")?;
    let path = include_path_arg(host, args, 2, path);
    let mode = bytes_arg(args, 1);
    if !mode.contains(&b'+') {
        non_empty(&path)?;
    }
    let ctx = host.default_stream_context();
    let Some(s) = gz_open(host, "gzopen", &path, &mode, &ctx, None)? else {
        return Ok(Value::Bool(false));
    };
    Ok(host.stream_from_ops(s).unwrap_or(Value::Bool(false)))
}

/// The stream `gzfile` and `readgzfile` read.
fn gz_open_read(
    host: &mut dyn Host,
    fname: &str,
    args: &[Value],
) -> Result<Option<OpsStream>, Thrown> {
    let path = path_param(args, 0, fname, "filename")?;
    non_empty(&path)?;
    let path = include_path_arg(host, args, 1, path);
    let ctx = host.default_stream_context();
    let s = gz_open(host, fname, &path, b"rb", &ctx, None)?;
    if s.is_some() {
        host.consume_resource_ids(1);
    }
    Ok(s)
}

fn fn_gzfile(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(mut gz) = gz_open_read(host, "gzfile", args)? else {
        return Ok(Value::Bool(false));
    };
    let mut a = PhpArray::new();
    // (a buffer of 8192 bytes, of which php_stream_get_line gets the size
    // less one, and a C string from it)
    while let Some(line) = gz.gets(Some(8190)) {
        a.push(Value::str(
            line.split(|&b| b == 0).next().unwrap_or_default(),
        ));
    }
    crate::flush_stream_diags(host, "gzfile")?;
    gz.close(host, false)?;
    Ok(Value::Array(a))
}

fn fn_readgzfile(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(mut gz) = gz_open_read(host, "readgzfile", args)? else {
        return Ok(Value::Bool(false));
    };
    // php_stream_passthru
    let mut size = 0;
    loop {
        match gz.read(8192) {
            Some(b) if !b.is_empty() => {
                host.write_out(&b);
                size += b.len() as i64;
            }
            None if size == 0 => {
                size = -1;
                break;
            }
            _ => break,
        }
    }
    crate::flush_stream_diags(host, "readgzfile")?;
    gz.close(host, false)?;
    Ok(Value::Int(size))
}

/// `gzread` & co. are the plain stream functions applied to the gz stream
/// (their argument errors name the gz function).
pub(crate) fn alias_as(
    host: &mut dyn Host,
    target: &str,
    name: &str,
    args: &[Value],
) -> Result<Value, Thrown> {
    let Some(b) = crate::lookup(target) else {
        return Ok(Value::Bool(false));
    };
    match (b.func)(host, args) {
        Err(Thrown::Error { class, message }) if message.starts_with(&format!("{target}(")) => {
            Err(Thrown::Error {
                class,
                message: format!("{name}{}", &message[target.len()..]),
            })
        }
        r => r,
    }
}

macro_rules! aliases {
    ($($name:ident => $target:literal as $gz:literal),* $(,)?) => {
        $(fn $name(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            alias_as(host, $target, $gz, args)
        })*
    };
}
aliases! {
    fn_gzread => "fread" as "gzread",
    fn_gzwrite => "fwrite" as "gzwrite",
    fn_gzseek => "fseek" as "gzseek",
    fn_gzpassthru => "fpassthru" as "gzpassthru",
    fn_gzclose => "fclose" as "gzclose",
    fn_gzeof => "feof" as "gzeof",
    fn_gzgets => "fgets" as "gzgets",
    fn_gzgetc => "fgetc" as "gzgetc",
    fn_gzrewind => "rewind" as "gzrewind",
    fn_gztell => "ftell" as "gztell",
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("gzdeflate", fn_gzdeflate),
            ("gzinflate", fn_gzinflate),
            ("gzcompress", fn_gzcompress),
            ("gzuncompress", fn_gzuncompress),
            ("gzencode", fn_gzencode),
            ("gzdecode", fn_gzdecode),
            ("zlib_encode", fn_zlib_encode),
            ("zlib_decode", fn_zlib_decode),
            ("zlib_get_coding_type", output::fn_zlib_get_coding_type),
            ("ob_gzhandler", output::fn_ob_gzhandler),
            ("gzopen", fn_gzopen),
            ("gzfile", fn_gzfile),
            ("readgzfile", fn_readgzfile),
            ("gzpassthru", fn_gzpassthru),
            ("gzread", fn_gzread),
            ("gzwrite", fn_gzwrite),
            ("gzputs", fn_gzwrite),
            ("gzclose", fn_gzclose),
            ("gzeof", fn_gzeof),
            ("gzgets", fn_gzgets),
            ("gzgetc", fn_gzgetc),
            ("gzrewind", fn_gzrewind),
            ("gzseek", fn_gzseek),
            ("gztell", fn_gztell),
        ],
    );
    context::register(m);
}

/// `ZLIB_*` / `FORCE_*` constants.
pub fn constants() -> Vec<(&'static str, Value)> {
    vec![
        ("FORCE_GZIP", Value::Int(31)),
        ("FORCE_DEFLATE", Value::Int(15)),
        ("ZLIB_ENCODING_RAW", Value::Int(-15)),
        ("ZLIB_ENCODING_GZIP", Value::Int(31)),
        ("ZLIB_ENCODING_DEFLATE", Value::Int(15)),
        ("ZLIB_NO_FLUSH", Value::Int(0)),
        ("ZLIB_PARTIAL_FLUSH", Value::Int(1)),
        ("ZLIB_SYNC_FLUSH", Value::Int(2)),
        ("ZLIB_FULL_FLUSH", Value::Int(3)),
        ("ZLIB_BLOCK", Value::Int(5)),
        ("ZLIB_FINISH", Value::Int(4)),
        ("ZLIB_FILTERED", Value::Int(1)),
        ("ZLIB_HUFFMAN_ONLY", Value::Int(2)),
        ("ZLIB_RLE", Value::Int(3)),
        ("ZLIB_FIXED", Value::Int(4)),
        ("ZLIB_DEFAULT_STRATEGY", Value::Int(0)),
        // php's compile-time zlib.h: the system zlib both link
        // (crate::version::zlib_version).
        ("ZLIB_VERSION", Value::str(crate::version::zlib_version())),
        ("ZLIB_VERNUM", Value::Int(crate::version::zlib_vernum())),
        ("ZLIB_OK", Value::Int(0)),
        ("ZLIB_STREAM_END", Value::Int(1)),
        ("ZLIB_NEED_DICT", Value::Int(2)),
        ("ZLIB_ERRNO", Value::Int(-1)),
        ("ZLIB_STREAM_ERROR", Value::Int(-2)),
        ("ZLIB_DATA_ERROR", Value::Int(-3)),
        ("ZLIB_MEM_ERROR", Value::Int(-4)),
        ("ZLIB_BUF_ERROR", Value::Int(-5)),
        ("ZLIB_VERSION_ERROR", Value::Int(-6)),
    ]
}
