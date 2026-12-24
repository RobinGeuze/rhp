//! The `bz2` extension (php-src ext/bz2): `bzcompress`/`bzdecompress` with
//! php's exact libbz2 calls (bzip2-sys builds the reference libbz2, so output
//! bytes match), the `compress.bzip2://` wrapper, and the `bzopen` family as
//! stream aliases.

pub(crate) mod bz2_filter;
mod bz_stream;

use std::any::Any;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use bzip2::{Action, Compress, Compression, Decompress, Status};
use rhp_values::ops::deref;
use rhp_values::{conv, Value};

use bz_stream::BzStream;

use crate::ext::zlib::{alias_as, gz_stream};
use crate::main::streams;
use crate::main::streams::ops::OpsStream;
use crate::main::streams::{StatInfo, StreamWrapper, WrapperReg};
use crate::{Host, Thrown};

const BZ_SEQUENCE_ERROR: i64 = -1;
const BZ_PARAM_ERROR: i64 = -2;
const BZ_MEM_ERROR: i64 = -3;
const BZ_DATA_ERROR: i64 = -4;
const BZ_DATA_ERROR_MAGIC: i64 = -5;

fn int_arg(args: &[Value], i: usize, default: i64) -> i64 {
    match args.get(i).map(deref) {
        None => default,
        Some(v) => conv::to_int(&v),
    }
}

fn err_code(e: bzip2::Error) -> i64 {
    match e {
        bzip2::Error::Sequence => BZ_SEQUENCE_ERROR,
        bzip2::Error::Data => BZ_DATA_ERROR,
        bzip2::Error::DataMagic => BZ_DATA_ERROR_MAGIC,
        bzip2::Error::Param => BZ_PARAM_ERROR,
    }
}

/// `BZ2_bzBuffToBuffCompress(…, block_size, 0, work_factor)`.
pub fn compress(data: &[u8], block_size: u32, work_factor: u32) -> Vec<u8> {
    let mut c = Compress::new(Compression::new(block_size), work_factor);
    let mut out = Vec::with_capacity(data.len() + data.len() / 100 + 600);
    // php allocates this buffer up front: past memory_limit it stops here,
    // and the VM reports the error when the call returns.
    if rhp_values::mem::state().attention() {
        return out;
    }
    loop {
        let consumed = c.total_in() as usize;
        match c.compress_vec(&data[consumed..], &mut out, Action::Finish) {
            Ok(Status::StreamEnd) | Err(_) => break,
            Ok(_) => out.reserve(out.capacity().max(1024)),
        }
    }
    out
}

/// php's `bzdecompress` loop: `Ok(bytes)` or the libbz2 error code. Truncated
/// input yields what was decoded (BZ_OK with input exhausted), as in php.
pub fn decompress(data: &[u8], small: bool) -> Result<Vec<u8>, i64> {
    let mut d = Decompress::new(small);
    let mut out: Vec<u8> = Vec::with_capacity(data.len() * 2);
    loop {
        let consumed = d.total_in() as usize;
        match d.decompress_vec(&data[consumed..], &mut out) {
            Ok(Status::StreamEnd) => return Ok(out),
            Ok(Status::MemNeeded) => return Err(BZ_MEM_ERROR),
            Ok(_) => {
                if (d.total_in() as usize) < data.len() {
                    out.reserve(data.len().max(1));
                } else {
                    return Ok(out);
                }
            }
            Err(e) => return Err(err_code(e)),
        }
    }
}

fn fn_bzcompress(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let data = conv::to_string_bytes(&deref(&args[0]));
    let block = int_arg(args, 1, 4);
    let work = int_arg(args, 2, 0);
    if !(1..=9).contains(&block) {
        return Err(Thrown::error(
            "ValueError",
            "bzcompress(): Argument #2 ($block_size) must be between 1 and 9",
        ));
    }
    if !(0..=250).contains(&work) {
        return Err(Thrown::error(
            "ValueError",
            "bzcompress(): Argument #3 ($work_factor) must be between 0 and 250",
        ));
    }
    Ok(Value::str(compress(&data, block as u32, work as u32)))
}

fn fn_bzdecompress(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let data = conv::to_string_bytes(&deref(&args[0]));
    let small = args
        .get(1)
        .map(|v| conv::to_bool(&deref(v)))
        .unwrap_or(false);
    Ok(match decompress(&data, small) {
        Ok(out) => Value::str(out),
        Err(code) => Value::Int(code),
    })
}

// --- compress.bzip2:// -------------------------------------------------------

const SCHEME_PREFIX: &[u8] = b"compress.bzip2://";

/// _php_stream_bz2open's path: without the scheme, in any case.
fn inner(url: &[u8]) -> &[u8] {
    match url.get(..SCHEME_PREFIX.len()) {
        Some(p) if p.eq_ignore_ascii_case(SCHEME_PREFIX) => &url[p.len()..],
        _ => url,
    }
}

pub struct Bzip2Wrapper;

impl StreamWrapper for Bzip2Wrapper {
    /// (the wrapper has no `url_stat`)
    fn exists(&self, _url: &[u8]) -> bool {
        false
    }
    fn get_contents(&self, url: &[u8]) -> Option<Vec<u8>> {
        let raw = streams::default_get_contents(inner(url))?;
        // php's bzip2 stream reads the first bzip2 stream only.
        decompress(&raw, false).ok()
    }
    fn stat(&self, _url: &[u8]) -> Option<StatInfo> {
        None
    }
    fn has_stream_opener(&self) -> bool {
        true
    }
    /// _php_stream_bz2open
    fn open_stream(
        &self,
        url: &[u8],
        mode: &[u8],
        _options: &Value,
        _diags: &mut Vec<(i64, String)>,
    ) -> Option<Option<OpsStream>> {
        Some(open_bz(inner(url), mode))
    }
    fn put_contents(&self, url: &[u8], data: &[u8]) -> Option<usize> {
        // php's bzip2 stream: BZ2_bzWriteOpen(blockSize100k 9, workFactor 0).
        streams::default_put_contents(inner(url), &compress(data, 9, 0)).map(|_| data.len())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn open_bz(path: &[u8], mode: &[u8]) -> Option<OpsStream> {
    if !matches!(mode, [b'w' | b'r', ..] | [_]) {
        return None;
    }
    if !crate::main::fopen_wrappers::check_queued(path, true) {
        return None;
    }
    let fd = match bz_stream::open_direct(path, mode) {
        Some(fd) => fd,
        None if streams::split_scheme(path).0 == b"file" && !streams::is_data_url(path) => {
            let (flags, _, _) = streams::parse_fopen_mode(mode)?;
            let file = streams::file_path(path);
            crate::zend::virtual_cwd::open(file, flags | libc::O_CLOEXEC, 0o666).ok()?
        }
        // (another wrapper's stream cannot be opened from here)
        None => gz_stream::hostless_fd(path, mode[0] == b'r')?,
    };
    if !bz_stream::fits(&fd, mode) {
        return None;
    }
    let bz = BzStream::new(fd, mode, None);
    let mut s = OpsStream::new(Box::new(bz), mode, [SCHEME_PREFIX, path].concat());
    s.wrapper_label = Some("BZip2");
    Some(s)
}

pub fn wrappers() -> Vec<WrapperReg> {
    vec![WrapperReg {
        scheme: "compress.bzip2",
        factory: || Rc::new(Bzip2Wrapper),
    }]
}

fn fn_bzopen(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let file = deref(&args[0]);
    let mode = conv::to_string_bytes(&deref(&args[1]));
    if mode != b"r" && mode != b"w" {
        return Err(Thrown::error(
            "ValueError",
            "bzopen(): Argument #2 ($mode) must be either \"r\" or \"w\"",
        ));
    }
    if let Value::Resource(_) = file {
        return bzopen_stream(host, &file, &mode);
    }
    if !matches!(file, Value::Str(_)) {
        return Err(Thrown::type_error(format!(
            "bzopen(): Argument #1 ($file) must be of type string or file-resource, {} given",
            crate::zend::zpp::zval_value_name(host, &file)
        )));
    }
    let path = conv::to_string_bytes(&file);
    if path.is_empty() {
        return Err(Thrown::error(
            "ValueError",
            "bzopen(): Argument #1 ($file) must not be empty",
        ));
    }
    if path.contains(&0) {
        return Err(Thrown::type_error(
            "bzopen(): Argument #1 ($file) must not contain null bytes",
        ));
    }
    // _php_stream_bz2open: the file itself first, then the wrappers
    let path = inner(&path);
    if !crate::main::fopen_wrappers::check(host, "bzopen", path, true)? {
        return Ok(Value::Bool(false));
    }
    let bz = match bz_stream::open_direct(path, &mode) {
        Some(fd) => BzStream::new(fd, &mode, None),
        None => match gz_stream::open_inner(host, "bzopen", path, &mode, false)? {
            Some((res, fd)) => BzStream::new(fd, &mode, Some(res)),
            None => return Ok(Value::Bool(false)),
        },
    };
    Ok(bz_resource(host, bz, &mode))
}

/// `bzopen` on an open stream.
fn bzopen_stream(host: &mut dyn Host, file: &Value, mode: &[u8]) -> Result<Value, Thrown> {
    let Some(inner_mode) = host.stream_meta(file).map(|m| m.mode) else {
        return Err(Thrown::type_error(
            "bzopen(): supplied resource is not a valid stream resource",
        ));
    };
    // one of "r", "w", "a", "x" (and "c"), with an optional "b"
    let primary = match inner_mode[..] {
        [c] | [c, b'b'] | [b'b', c] => Some(c),
        _ => None,
    };
    let error = match primary {
        None => [b"Cannot use stream opened in mode '", &inner_mode[..], b"'"].concat(),
        Some(c) if mode == b"r" && c != b'r' => {
            b"Cannot read from a stream opened in write only mode".to_vec()
        }
        Some(c) if mode == b"w" && !b"wax".contains(&c) => {
            b"cannot write to a stream opened in read only mode".to_vec()
        }
        _ => {
            let fd = gz_stream::cast_to_fd(host, file);
            crate::flush_stream_diags(host, "bzopen")?;
            return Ok(match fd {
                Some(fd) => bz_resource(host, BzStream::new(fd, mode, Some(file.clone())), mode),
                None => Value::Bool(false),
            });
        }
    };
    crate::warn(host, "bzopen", &error)?;
    Ok(Value::Bool(false))
}

fn bz_resource(host: &mut dyn Host, bz: BzStream, mode: &[u8]) -> Value {
    let last_err = bz.last_err();
    let Some(v) = host.stream_from_ops(OpsStream::new(Box::new(bz), mode, Vec::new())) else {
        return Value::Bool(false);
    };
    if let Value::Resource(r) = &v {
        BZ_ERRORS.with(|t| t.borrow_mut().insert(r.id, last_err));
    }
    v
}

thread_local! {
    /// libbz2's `lastErr` of the streams `bzopen` made, by resource id.
    static BZ_ERRORS: std::cell::RefCell<HashMap<u32, Rc<Cell<i64>>>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Forget stream error states (a new request: resource ids restart).
pub(crate) fn reset_state() {
    BZ_ERRORS.with(|e| e.borrow_mut().clear());
}

/// php_bz2_error's argument and `BZ2_bzerror`'s number.
fn bz_errno(host: &dyn Host, args: &[Value], fname: &str) -> Result<i64, Thrown> {
    let (v, _) = crate::ext::standard::file::stream_param(host, args, 0, fname, "bz")?;
    if host.stream_meta(&v).map(|m| m.stream_type) != Some("BZip2") {
        return Err(Thrown::type_error(format!(
            "{fname}(): Argument #1 ($bz) must be a bz2 stream"
        )));
    }
    let Value::Resource(r) = &v else { return Ok(0) };
    let err = BZ_ERRORS.with(|t| t.borrow().get(&r.id).map_or(0, |e| e.get()));
    Ok(err.min(0))
}

/// `BZ2_bzerror`'s names, indexed by `-errno`.
fn bz_errstr(code: i64) -> &'static str {
    const NAMES: [&str; 10] = [
        "OK",
        "SEQUENCE_ERROR",
        "PARAM_ERROR",
        "MEM_ERROR",
        "DATA_ERROR",
        "DATA_ERROR_MAGIC",
        "IO_ERROR",
        "UNEXPECTED_EOF",
        "OUTBUFF_FULL",
        "CONFIG_ERROR",
    ];
    NAMES.get((-code).max(0) as usize).copied().unwrap_or("???")
}

fn fn_bzread(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let len = int_arg(args, 1, 1024);
    crate::ext::standard::file::stream_param(host, args, 0, "bzread", "bz")?;
    if len < 0 {
        return Err(Thrown::error(
            "ValueError",
            "bzread(): Argument #2 ($length) must be greater than or equal to 0",
        ));
    }
    if len == 0 {
        return Ok(Value::str(b""));
    }
    alias_as(host, "fread", "bzread", &[args[0].clone(), Value::Int(len)])
}
fn fn_bzwrite(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    alias_as(host, "fwrite", "bzwrite", args)
}
fn fn_bzclose(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let is_bz = host.stream_meta(&args[0]).map(|m| m.stream_type) == Some("BZip2");
    if let Value::Resource(r) = deref(&args[0]) {
        BZ_ERRORS.with(|t| t.borrow_mut().remove(&r.id));
    }
    let closed = alias_as(host, "fclose", "bzclose", args)?;
    // (php_bz2iop_close always returns EOF)
    Ok(if is_bz { Value::Bool(false) } else { closed })
}
fn fn_bzflush(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    alias_as(host, "fflush", "bzflush", args)
}
fn fn_bzerrno(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    bz_errno(host, args, "bzerrno").map(Value::Int)
}
fn fn_bzerrstr(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::str(bz_errstr(bz_errno(host, args, "bzerrstr")?)))
}
fn fn_bzerror(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let code = bz_errno(host, args, "bzerror")?;
    let mut a = rhp_values::PhpArray::new();
    a.insert(rhp_values::ArrayKey::from_bytes(b"errno"), Value::Int(code));
    a.insert(
        rhp_values::ArrayKey::from_bytes(b"errstr"),
        Value::str(bz_errstr(code)),
    );
    Ok(Value::Array(a))
}

extern "C" {
    /// libbz2's version string (bzip2-sys links the C library).
    fn BZ2_bzlibVersion() -> *const std::ffi::c_char;
}

/// PHP_MINFO_FUNCTION(bz2).
pub(crate) fn info_rows() -> Vec<(&'static str, String)> {
    // SAFETY: a pointer to a static NUL-terminated string.
    let v = unsafe { std::ffi::CStr::from_ptr(BZ2_bzlibVersion()) };
    vec![
        ("BZip2 Support", "Enabled".to_string()),
        ("Stream Wrapper support", "compress.bzip2://".to_string()),
        (
            "Stream Filter support",
            "bzip2.decompress, bzip2.compress".to_string(),
        ),
        ("BZip2 Version", v.to_string_lossy().into_owned()),
    ]
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("bzcompress", fn_bzcompress),
            ("bzdecompress", fn_bzdecompress),
            ("bzopen", fn_bzopen),
            ("bzread", fn_bzread),
            ("bzwrite", fn_bzwrite),
            ("bzflush", fn_bzflush),
            ("bzclose", fn_bzclose),
            ("bzerrno", fn_bzerrno),
            ("bzerrstr", fn_bzerrstr),
            ("bzerror", fn_bzerror),
        ],
    );
}
