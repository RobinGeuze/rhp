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

use gz_stream::GzStream;
use rhp_values::ops::deref;
use rhp_values::{conv, PhpArray, Value};

use crate::ext::standard::file::path_param;
use crate::main::streams;
use crate::main::streams::ops::{OpsStream, StreamOps};
use crate::main::streams::stream_errors::{self, Code, StreamError, NO_WRAPPER};
use crate::main::streams::{StatInfo, StreamWrapper, WrapperReg};
use crate::{Host, Thrown};

fn bytes_arg(args: &[Value], i: usize) -> Vec<u8> {
    conv::to_string_bytes(&deref(&args[i]))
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

fn is_plain(path: &[u8]) -> bool {
    streams::split_scheme(path).0 == b"file" && !streams::is_data_url(path)
}

/// Whether the host's buffered stream does what `mode` asks for: read, or
/// write a new file at the default level. zlib takes more letters (`rw`
/// opens the file for reading and then writes to it, in vain).
fn default_mode(mode: &[u8]) -> bool {
    matches!(mode.first(), Some(b'r' | b'w')) && mode[1..].iter().all(|c| matches!(c, b'b' | b't'))
}

/// Refuses a mode php_stream_gzopen does not take.
fn mode_error(wrapper: &'static str) -> StreamError {
    StreamError::warning(
        Code::ModeNotSupported,
        wrapper,
        "Cannot open a zlib stream for reading and writing at the same time!",
    )
}

/// php_gziop_seek has no SEEK_END.
fn seek_end_unsupported() {
    stream_errors::push(StreamError::warning(
        Code::SeekNotSupported,
        NO_WRAPPER,
        "SEEK_END is not supported",
    ));
}

/// The `compress.zlib://` wrapper: reads decode gzip transparently (plain
/// files pass through, as zlib's gzread does); writes produce what php's zlib
/// stream writes (gzip, default level, a sync flush then the final block).
pub struct ZlibWrapper;

impl StreamWrapper for ZlibWrapper {
    /// php's zlib wrapper has no `url_stat`: `file_exists`/`is_file`/`stat`
    /// on a `compress.zlib://` URL are false.
    fn exists(&self, _url: &[u8]) -> bool {
        false
    }
    fn get_contents(&self, url: &[u8]) -> Option<Vec<u8>> {
        let raw = streams::default_get_contents(inner(url))?;
        zraw::gunzip_transparent(&raw).or_else(|| {
            // damaged: what gzread gives before it fails
            let mut gz = GzStream::open(gz_stream::temp_file(&raw)?, b"rb", None)?;
            Some(gz.read_all(&mut Vec::new()).unwrap_or_default())
        })
    }
    fn stat(&self, _url: &[u8]) -> Option<StatInfo> {
        None
    }
    fn put_contents(&self, url: &[u8], data: &[u8]) -> Option<usize> {
        let gz = zraw::deflate(data, -1, zraw::ENCODING_GZIP, zraw::DEF_MEM_LEVEL, true).ok()?;
        streams::default_put_contents(inner(url), &gz).map(|_| data.len())
    }
    fn has_stream_opener(&self) -> bool {
        true
    }
    /// php_stream_gzopen. Whole-file reads and default writes of a plain
    /// file are left to the host, which buffers them.
    fn open_stream(
        &self,
        url: &[u8],
        mode: &[u8],
        options: &Value,
        _diags: &mut Vec<(i64, String)>,
    ) -> Option<Option<OpsStream>> {
        if mode.contains(&b'+') {
            stream_errors::push(mode_error("ZLIB").non_terminating());
            return Some(None);
        }
        let path = inner(url);
        let reads = mode.first() == Some(&b'r');
        let plain = is_plain(path);
        let is_dir = || crate::zend::virtual_cwd::os_path(streams::file_path(path)).is_dir();
        if plain && default_mode(mode) && gz_stream::level_option(options).is_none() && !is_dir() {
            return None;
        }
        Some(open_gz(path, mode, options, plain, reads))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn open_gz(
    path: &[u8],
    mode: &[u8],
    options: &Value,
    plain: bool,
    reads: bool,
) -> Option<OpsStream> {
    let fd = if plain {
        let file = streams::file_path(path);
        if !crate::main::fopen_wrappers::check_queued(file, true) {
            return None;
        }
        let (flags, _, _) = streams::parse_fopen_mode(mode)?;
        crate::zend::virtual_cwd::open(file, flags | libc::O_CLOEXEC, 0o666).ok()?
    } else {
        // (another wrapper's stream cannot be opened from here)
        gz_stream::hostless_fd(path, reads)?
    };
    let Some(mut gz) = GzStream::open(fd, mode, None) else {
        streams::note_wrapper_error("gzopen failed");
        return None;
    };
    gz.set_level(options);
    let mut s = OpsStream::new(Box::new(gz), mode, [SCHEME_PREFIX, path].concat());
    s.wrapper_label = Some("ZLIB");
    Some(s)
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
    crate::ext::standard::file::resolve_include_path(host, inner(&path)).unwrap_or(path)
}

fn zlib_url(path: &[u8]) -> Vec<u8> {
    [SCHEME_PREFIX, inner(path)].concat()
}

// --- gzopen family -----------------------------------------------------------

/// php_stream_gzopen(NULL, path, mode, REPORT_ERRORS)
fn gz_open(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
    mode: &[u8],
) -> Result<Option<GzStream>, Thrown> {
    if mode.contains(&b'+') {
        stream_errors::add(host, fname, mode_error(NO_WRAPPER))?;
        return Ok(None);
    }
    let Some((res, fd)) = gz_stream::open_inner(host, fname, inner(path), mode, true)? else {
        return Ok(None);
    };
    let gz = GzStream::open(fd, mode, Some(res.clone()));
    if gz.is_none() {
        let e = StreamError::warning(Code::OpenFailed, NO_WRAPPER, "gzopen failed");
        let reported = stream_errors::add(host, fname, e);
        host.stream_close(&res);
        reported?;
    }
    Ok(gz)
}

fn fn_gzopen(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = path_param(args, 0, "gzopen", "filename")?;
    let path = include_path_arg(host, args, 2, path);
    let mode = bytes_arg(args, 1);
    if !mode.contains(&b'+') {
        non_empty(&path)?;
    }
    // A plain file's default stream is the host's (see ZlibWrapper).
    let file = streams::file_path(inner(&path));
    if is_plain(inner(&path)) && default_mode(&mode) {
        let opens = crate::main::fopen_wrappers::check_queued(file, false)
            && streams::parse_fopen_mode(&mode).is_some_and(|(flags, _, _)| {
                // php creates or truncates the file right away
                crate::zend::virtual_cwd::open(file, flags | libc::O_CLOEXEC, 0o666).is_ok()
            });
        if opens {
            if let Some(v) = host.stream_open(&zlib_url(&path), &mode) {
                return Ok(v);
            }
        }
    }
    let Some(gz) = gz_open(host, "gzopen", &path, &mode)? else {
        return Ok(Value::Bool(false));
    };
    let s = OpsStream::new(Box::new(gz), &mode, Vec::new());
    Ok(host.stream_from_ops(s).unwrap_or(Value::Bool(false)))
}

type GzContents = (GzStream, Option<Vec<u8>>);

/// The stream `gzfile` and `readgzfile` read, to be closed after use, and
/// its contents: none when the file does not open, no contents when the
/// first read fails.
fn gz_contents(
    host: &mut dyn Host,
    fname: &str,
    args: &[Value],
) -> Result<Option<GzContents>, Thrown> {
    let path = path_param(args, 0, fname, "filename")?;
    non_empty(&path)?;
    let path = include_path_arg(host, args, 1, path);
    let Some(mut gz) = gz_open(host, fname, &path, b"rb")? else {
        return Ok(None);
    };
    host.consume_resource_ids(1);
    let mut errors = Vec::new();
    let data = gz.read_all(&mut errors);
    for (_, msg) in errors {
        let e = StreamError::notice(Code::ReadFailed, NO_WRAPPER, msg);
        stream_errors::add(host, fname, e)?;
    }
    Ok(Some((gz, data)))
}

fn fn_gzfile(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some((mut gz, data)) = gz_contents(host, "gzfile", args)? else {
        return Ok(Value::Bool(false));
    };
    gz.close(host)?;
    let mut a = PhpArray::new();
    // (php takes the lines through a buffer of 8192 bytes, as C strings)
    for line in data.unwrap_or_default().split_inclusive(|&b| b == b'\n') {
        for part in line.chunks(8190) {
            a.push(Value::str(
                part.split(|&b| b == 0).next().unwrap_or_default(),
            ));
        }
    }
    Ok(Value::Array(a))
}

fn fn_readgzfile(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some((mut gz, data)) = gz_contents(host, "readgzfile", args)? else {
        return Ok(Value::Bool(false));
    };
    host.write_out(data.as_deref().unwrap_or_default());
    gz.close(host)?;
    Ok(Value::Int(data.map_or(-1, |d| d.len() as i64)))
}

fn fn_gzpassthru(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let res = deref(&args[0]);
    let data = host.stream_read(&res, -1).unwrap_or_default();
    host.write_out(&data);
    Ok(Value::Int(data.len() as i64))
}

/// `gzread` & co. are the plain stream functions applied to the gz stream
/// (their argument errors name the gz function).
fn alias(host: &mut dyn Host, target: &str, args: &[Value]) -> Result<Value, Thrown> {
    alias_as(host, target, target, args)
}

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
    fn_gzclose => "fclose" as "gzclose",
    fn_gzeof => "feof" as "gzeof",
    fn_gzgets => "fgets" as "gzgets",
    fn_gzgetc => "fgetc" as "gzgetc",
    fn_gzrewind => "rewind" as "gzrewind",
    fn_gztell => "ftell" as "gztell",
}

/// The first letter of the mode of `args[0]`, a stream over a gz file.
fn gz_mode(host: &dyn Host, args: &[Value]) -> Option<u8> {
    let meta = host.stream_meta(&deref(&args[0]))?;
    (meta.stream_type == "ZLIB").then(|| meta.mode.first().copied())?
}

/// `gzwrite` is `fwrite`; php_gziop_write writes nothing to a stream opened
/// for reading (whose host buffer would take the data).
fn fn_gzwrite(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    if gz_mode(host, args) == Some(b'r') {
        return Ok(Value::Int(0));
    }
    alias_as(host, "fwrite", "gzwrite", args)
}

/// `gzseek` is `fseek` on the gz stream, whose seek op rejects SEEK_END and
/// fills a gap with zero bytes when it writes.
fn fn_gzseek(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let whence = int_arg(args, 2, 0);
    if whence == 2 {
        seek_end_unsupported();
        crate::flush_stream_diags(host, "gzseek")?;
        return Ok(Value::Int(-1));
    }
    if gz_mode(host, args) == Some(b'w') {
        let res = deref(&args[0]);
        let at = host.stream_tell(&res).unwrap_or(0);
        let to = int_arg(args, 1, 0).saturating_add(if whence == 1 { at } else { 0 });
        let mut gap = to.saturating_sub(at);
        if gap >= 0 {
            while gap > 0 {
                let n = gap.min(8192);
                if host.stream_write(&res, &vec![0; n as usize]).is_none() {
                    return Ok(Value::Int(-1));
                }
                gap -= n;
            }
            return Ok(Value::Int(0));
        }
    }
    alias(host, "fseek", args)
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
