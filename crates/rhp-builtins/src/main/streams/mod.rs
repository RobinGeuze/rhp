//! Stream-wrapper layer. A path either names a wrapper via a `scheme://` prefix
//! or (with no scheme) uses the default `file://` wrapper. Native wrappers
//! implement [`StreamWrapper`]; the VM holds a per-run registry (runtime-mutable
//! via `stream_wrapper_register`, later) and routes file I/O + include/require
//! through it. Builtins reach the registry through `Host::stream_*`.
//!
//! Stage 1 (this file) is path-based only — enough for `include`/`require`,
//! `file_get_contents`, and `is_file`/`is_dir` over `file://` and `phar://`.
//! Resource-backed streams (`fopen`/`fread`/`gzopen`) are a later stage.

use std::any::Any;
use std::rc::Rc;

pub mod filter;
pub mod glob_wrapper;
pub mod ops;
pub mod plain_wrapper;
pub mod stream_errors;
pub mod userspace;
pub mod xp_socket;

/// The size of a `php_stream_dirent` (char[MAXPATHLEN] and d_type), which php
/// reads per directory entry.
pub const DIRENT: i64 = if cfg!(target_os = "macos") {
    1025
} else {
    4097
};

/// A stat result for a stream URL: the convenience flags plus every field of
/// php's `stat()` array (`dev` … `blocks`).
#[derive(Clone, Default, Debug)]
pub struct StatInfo {
    pub is_dir: bool,
    /// A *regular* file (php `is_file`): false for directories and for special
    /// files such as `/dev/null` (character devices), sockets, fifos.
    pub is_regular: bool,
    pub size: u64,
    pub mtime: i64,
    pub dev: i64,
    pub ino: i64,
    /// Full `st_mode` (type bits + permission bits).
    pub mode: u32,
    pub nlink: i64,
    pub uid: i64,
    pub gid: i64,
    pub rdev: i64,
    pub atime: i64,
    pub ctime: i64,
    pub blksize: i64,
    pub blocks: i64,
}

impl StatInfo {
    /// Build from a raw `libc::stat`.
    // `as` casts: field widths differ across platforms (macOS vs Linux).
    #[allow(clippy::unnecessary_cast)]
    pub fn from_libc(st: &libc::stat) -> StatInfo {
        let mode = st.st_mode as u32;
        let fmt = mode & libc::S_IFMT as u32;
        StatInfo {
            is_dir: fmt == libc::S_IFDIR as u32,
            is_regular: fmt == libc::S_IFREG as u32,
            size: st.st_size as u64,
            mtime: st.st_mtime as i64,
            dev: st.st_dev as i64,
            ino: st.st_ino as i64,
            mode,
            nlink: st.st_nlink as i64,
            uid: st.st_uid as i64,
            gid: st.st_gid as i64,
            rdev: st.st_rdev as i64,
            atime: st.st_atime as i64,
            ctime: st.st_ctime as i64,
            blksize: st.st_blksize as i64,
            blocks: st.st_blocks as i64,
        }
    }

    /// Is this a symlink (only meaningful for an `lstat` result)?
    #[allow(clippy::unnecessary_cast)]
    pub fn is_link(&self) -> bool {
        self.mode & libc::S_IFMT as u32 == libc::S_IFLNK as u32
    }
}

// --- the errno of the last failed local-filesystem operation ---------------
// php builds its warnings ("Failed to open stream: No such file or
// directory", "stat failed for …") from errno right at the failing syscall;
// the wrappers record it here so the builtin that sees the failure can.

thread_local! {
    static LAST_OS_ERR: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

/// The calling thread's `errno`, read now.
pub(crate) fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// Record the errno of a failed syscall (`errno` read now).
pub fn note_errno() {
    let e = std::io::Error::last_os_error();
    LAST_OS_ERR.with(|c| c.set(e.raw_os_error()));
}

/// Record `errno` as a wrapper sets it.
pub fn set_errno(e: i32) {
    LAST_OS_ERR.with(|c| c.set(Some(e)));
}

/// Record the errno carried by an `io::Error`.
pub fn note_io_err(e: &std::io::Error) {
    LAST_OS_ERR.with(|c| c.set(e.raw_os_error()));
}

/// A new request: no errno or wrapper error recorded.
pub(crate) fn reset_state() {
    userspace::reset_state();
    clear_errno();
    take_wrapper_error();
}

/// Forget any recorded errno (before an operation whose failure is reported).
pub fn clear_errno() {
    LAST_OS_ERR.with(|c| c.set(None));
}

/// The recorded errno, if the last failure recorded one.
pub fn last_errno() -> Option<i32> {
    LAST_OS_ERR.with(|c| c.get())
}

thread_local! {
    static WRAPPER_ERR: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
}

/// Record a wrapper's error (`php_stream_wrapper_log_error`) for the
/// "Failed to open stream" warning of the failed open.
pub fn note_wrapper_error(msg: impl Into<Vec<u8>>) {
    let msg = msg.into();
    WRAPPER_ERR.with(|e| *e.borrow_mut() = Some(msg));
}

/// The recorded wrapper error, taken.
pub fn take_wrapper_error() -> Option<Vec<u8>> {
    WRAPPER_ERR.with(|e| e.borrow_mut().take())
}

/// How many resource ids php's open of `url` registers: a compress.zlib://
/// stream wraps an inner plain-file stream, and a data: stream is a TEMP
/// stream over a MEMORY one.
pub fn open_resource_ids(url: &[u8]) -> u32 {
    if split_scheme(url).0 == b"compress.zlib" || is_data_url(url) {
        2
    } else {
        1
    }
}

/// A `data:` URL (RFC 2397): php takes `data:` without the slashes too.
pub fn is_data_url(url: &[u8]) -> bool {
    url.starts_with(b"data:")
}

/// `php_stream_url_wrap_rfc2397`'s parse: the decoded data and the
/// metadata (`mediatype`, parameters, `base64`), or the wrapper's error.
pub fn parse_data_url(url: &[u8]) -> Result<(Vec<u8>, rhp_values::PhpArray), &'static str> {
    use rhp_values::{ArrayKey, PhpArray, Value};
    let Some(mut path) = url.strip_prefix(b"data:") else {
        return Err("");
    };
    // strlen: the URL ends at a NUL for the C code
    path = &path[..path.iter().position(|&c| c == 0).unwrap_or(path.len())];
    if path.starts_with(b"//") {
        path = &path[2..];
    }
    let Some(comma) = path.iter().position(|&c| c == b',') else {
        return Err("rfc2397: no comma in URL");
    };
    let mut meta = PhpArray::new();
    let mut base64 = false;
    if comma != 0 {
        let mut p = &path[..comma];
        let semi = p.iter().position(|&c| c == b';');
        let sep = p.iter().position(|&c| c == b'/');
        if semi.is_none() && sep.is_none() {
            return Err("rfc2397: illegal media type");
        }
        match (semi, sep) {
            (None, _) => {
                meta.insert(ArrayKey::from_bytes(b"mediatype"), Value::str(p));
                p = &[];
            }
            (Some(semi), Some(sep)) if sep < semi => {
                meta.insert(ArrayKey::from_bytes(b"mediatype"), Value::str(&p[..semi]));
                p = &p[semi..];
            }
            (Some(semi), _) if semi != 0 || p != b";base64" => {
                return Err("rfc2397: illegal media type");
            }
            _ => {}
        }
        // parameters and maybe ';base64'
        while p.first() == Some(&b';') {
            p = &p[1..];
            let sep = p.iter().position(|&c| c == b'=');
            let semi = p.iter().position(|&c| c == b';');
            match sep {
                Some(eq) if semi.is_none_or(|s| s > eq) => {
                    let name = &p[..eq];
                    let vlen = semi.map_or(p.len() - eq, |s| s - eq) - 1;
                    if name != b"mediatype" {
                        meta.insert(
                            ArrayKey::from_bytes(name),
                            Value::str(&p[eq + 1..eq + 1 + vlen]),
                        );
                    }
                    p = &p[eq + 1 + vlen..];
                }
                _ => {
                    if p != b"base64" {
                        return Err("rfc2397: illegal parameter");
                    }
                    base64 = true;
                    p = &[];
                    break;
                }
            }
        }
        if !p.is_empty() {
            return Err("rfc2397: illegal URL");
        }
    }
    meta.insert(ArrayKey::from_bytes(b"base64"), Value::Bool(base64));
    let data = &path[comma + 1..];
    let data = if base64 {
        crate::ext::standard::base64::base64_decode(data, true)
            .ok_or("rfc2397: unable to decode")?
    } else {
        crate::main::php_variables::url_decode(data)
    };
    Ok((data, meta))
}

/// `strerror(code)`.
pub fn strerror(code: i32) -> String {
    unsafe {
        let p = libc::strerror(code);
        if p.is_null() {
            return format!("Unknown error {code}");
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// `strerror` of the recorded errno; php's generic text when none was.
pub fn last_strerror() -> String {
    match last_errno() {
        Some(c) => strerror(c),
        None => "operation failed".to_string(),
    }
}

/// `stat(2)` (or `lstat(2)` when `link`) a local path.
pub fn sys_stat(path: &[u8], link: bool) -> Option<StatInfo> {
    if path.contains(&0) {
        return None;
    }
    match crate::zend::virtual_cwd::stat(path, !link) {
        Ok(st) => Some(StatInfo::from_libc(&st)),
        Err(e) => {
            note_io_err(&e);
            None
        }
    }
}

/// `fstat(2)` an open descriptor.
pub fn sys_fstat(fd: i32) -> Option<StatInfo> {
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::fstat(fd, &mut st) == 0 {
            Some(StatInfo::from_libc(&st))
        } else {
            None
        }
    }
}

/// Read every entry of a local directory in OS `readdir(3)` order, including
/// `.` and `..` (exactly what php's plain-files dir stream yields).
pub fn sys_readdir(path: &[u8]) -> Option<Vec<Vec<u8>>> {
    // opendir(3)'s open, from the request's directory.
    let flags = libc::O_RDONLY | libc::O_NONBLOCK | libc::O_DIRECTORY | libc::O_CLOEXEC;
    let fd = crate::zend::virtual_cwd::with_at(path, |at, c| unsafe {
        libc::openat(at, c.as_ptr(), flags)
    })?;
    let mut out = Vec::new();
    unsafe {
        let dir = if fd < 0 {
            std::ptr::null_mut()
        } else {
            libc::fdopendir(fd)
        };
        if dir.is_null() {
            note_errno();
            if fd >= 0 {
                libc::close(fd);
            }
            return None;
        }
        loop {
            let ent = libc::readdir(dir);
            if ent.is_null() {
                break;
            }
            let name = std::ffi::CStr::from_ptr((*ent).d_name.as_ptr());
            out.push(name.to_bytes().to_vec());
        }
        libc::closedir(dir);
    }
    Some(out)
}

/// A native stream wrapper, keyed by scheme (`file`, `phar`, …).
pub trait StreamWrapper: Any {
    /// Does the URL name an existing file or directory?
    fn exists(&self, url: &[u8]) -> bool;
    /// Whole-file read; `None` if missing / not readable.
    fn get_contents(&self, url: &[u8]) -> Option<Vec<u8>>;
    /// Stat the URL; `None` if missing.
    fn stat(&self, url: &[u8]) -> Option<StatInfo>;
    /// Stat without following a final symlink (`lstat`). Default: `stat`.
    fn lstat(&self, url: &[u8]) -> Option<StatInfo> {
        self.stat(url)
    }
    /// List a directory's entries in the order php's dir stream yields them;
    /// `None` if the URL is not an openable directory.
    fn opendir(&self, _url: &[u8]) -> Option<Vec<Vec<u8>>> {
        None
    }
    /// Whole-file write (writable wrappers only); returns bytes written.
    fn put_contents(&self, _url: &[u8], _data: &[u8]) -> Option<usize> {
        None
    }
    /// The canonical URL for `url` (used as `__FILE__`/`__DIR__` and the `_once`
    /// key for includes). Default: none (caller keeps the URL as given). The
    /// `phar://` wrapper rewrites an alias to the archive's real path, matching
    /// php.
    fn canonical(&self, _url: &[u8]) -> Option<Vec<u8>> {
        None
    }
    /// What an include (or `highlight_file()` and its like) of `url` reads
    /// when that is not [`StreamWrapper::get_contents`], and the name the
    /// file goes by: `phar://x.phar` is the archive's stub.
    fn include_contents(&self, _url: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        None
    }
    /// Whether [`StreamWrapper::open_stream`] is the wrapper's opener, so
    /// whole-file readers open a stream (with the call's context) instead
    /// of [`StreamWrapper::get_contents`].
    fn has_stream_opener(&self) -> bool {
        false
    }
    /// php's `wops->stream_opener` for a wrapper whose streams run on their
    /// own ops (zip entries) instead of a whole-file buffer: `None` when the
    /// wrapper has none, else the stream or the failure. `ctx` is the
    /// stream context; php_error_docref()'s go to `diags`.
    fn open_stream(
        &self,
        _host: &mut dyn crate::Host,
        _url: &[u8],
        _mode: &[u8],
        _ctx: &rhp_values::Value,
        _diags: &mut Vec<(i64, String)>,
    ) -> Result<Option<Option<ops::OpsStream>>, crate::Thrown> {
        Ok(None)
    }
    /// For wrapper-specific control ops (e.g. `Phar::mapPhar` reaching its own
    /// archive table). Implementors return `self`.
    fn as_any(&self) -> &dyn Any;
}

/// A module's built-in wrapper registration: scheme + a per-run factory.
pub struct WrapperReg {
    pub scheme: &'static str,
    pub factory: fn() -> Rc<dyn StreamWrapper>,
}

/// Split a path into `(scheme, rest)`. A scheme is a leading
/// `[A-Za-z][A-Za-z0-9+.-]*` immediately followed by `://`; with none, the
/// scheme is `b"file"` and `rest` is the whole path.
pub fn split_scheme(path: &[u8]) -> (&[u8], &[u8]) {
    // find "://"
    if let Some(pos) = find(path, b"://") {
        let scheme = &path[..pos];
        if scheme.len() > 1
            && scheme[0].is_ascii_alphabetic()
            && scheme
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
        {
            // php finds the plain-files wrapper whatever the case
            if scheme.eq_ignore_ascii_case(b"file") {
                return (b"file", path);
            }
            return (scheme, path);
        }
    }
    (b"file", path)
}

/// The length of the protocol `php_stream_locate_url_wrapper` sees at the
/// start of `path`: `[A-Za-z0-9+.-]{2,}` followed by `://`, or `data:`.
pub fn protocol_len(path: &[u8]) -> Option<usize> {
    let n = path
        .iter()
        .position(|&c| !(c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.')))
        .unwrap_or(path.len());
    let ok = path.get(n) == Some(&b':')
        && n > 1
        && (path[n + 1..].starts_with(b"//") || (n == 4 && path.starts_with(b"data:")));
    ok.then_some(n)
}

/// Where `php_stream_locate_url_wrapper` sends a path.
#[derive(Debug, PartialEq, Eq)]
pub enum Located {
    /// The plain-files wrapper, with the local path to open (a `file://`
    /// prefix taken off).
    Plain(Vec<u8>),
    /// A registered wrapper; the URL with its scheme as registered.
    Wrapper(Vec<u8>),
    /// `file://host/...`: "Remote host file access not supported".
    RemoteHost,
    /// No wrapper has this scheme (`name`, at most 31 bytes): php warns and
    /// opens the whole path as a plain file.
    Unknown(Vec<u8>),
}

/// `php_stream_locate_url_wrapper`: `registered` says whether a scheme
/// names a wrapper (php tries it as written, then lowercased).
pub fn locate_url_wrapper(path: &[u8], registered: impl Fn(&[u8]) -> bool) -> Located {
    let Some(n) = protocol_len(path) else {
        return Located::Plain(path.to_vec());
    };
    let proto = &path[..n];
    let lower = proto.to_ascii_lowercase();
    let exact = registered(proto);
    if !exact && !registered(&lower) {
        return Located::Unknown(proto[..n.min(31)].to_vec());
    }
    if lower == b"file" {
        let localhost = path.len() >= 17 && path[..17].eq_ignore_ascii_case(b"file://localhost/");
        if !localhost && !matches!(path.get(n + 3), None | Some(b'/')) {
            return Located::RemoteHost;
        }
        // skip the protocol and all but the last leading slash
        let mut p = n + 1 + if localhost { 11 } else { 0 };
        loop {
            p += 1;
            if path.get(p) != Some(&b'/') {
                break;
            }
        }
        return Located::Plain(path[p - 1..].to_vec());
    }
    if exact {
        Located::Wrapper(path.to_vec())
    } else {
        Located::Wrapper([&lower[..], &path[n..]].concat())
    }
}

pub(crate) fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

// --- the default `file://` wrapper ------------------------------------------

/// The local path of a `file://` URL (any case), as
/// `php_stream_locate_url_wrapper`'s `path_for_open`: the protocol (and a
/// `localhost` host) and all but one leading slash taken off.
pub fn file_path(url: &[u8]) -> &[u8] {
    if url.len() < 7 || !url[..7].eq_ignore_ascii_case(b"file://") {
        return url;
    }
    let localhost = url.len() >= 17 && url[..17].eq_ignore_ascii_case(b"file://localhost/");
    let mut p = 5 + if localhost { 11 } else { 0 };
    loop {
        p += 1;
        if url.get(p) != Some(&b'/') {
            break;
        }
    }
    &url[p - 1..]
}

/// The local file that the `php://filter` or `compress.*` URL `url` opens,
/// if it ends in one.
pub fn plain_under(url: &[u8]) -> Option<&[u8]> {
    let mut path = url;
    loop {
        let inner = if is_filter_url(path) {
            path.get(find(path, b"/resource=")? + 10..)
        } else {
            compressed_url(path)
        };
        match inner {
            Some(p) => path = p,
            None => break,
        }
    }
    (path != url && !is_data_url(path) && split_scheme(path).0 == b"file").then_some(path)
}

/// The `opened_path` the opener of `url` hands out: the file under a
/// `php://filter` or `compress.*` URL, and what follows `zip://`.
pub fn opened_path(url: &[u8]) -> Option<Vec<u8>> {
    if url
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"zip://"))
    {
        return Some(url[6..].to_vec());
    }
    let Some(path) = plain_under(url) else {
        // (a compressing stream over it reports the inner one)
        return compressed_url(url).and_then(opened_path);
    };
    if find(&url.to_ascii_lowercase(), b"compress.bzip2://").is_some() {
        // (fopen()ed under the name it was given)
        return Some(path.to_vec());
    }
    crate::zend::virtual_cwd::realpath(file_path(path))
}

/// What the `compress.zlib://` or `compress.bzip2://` URL `url` compresses.
pub fn compressed_url(url: &[u8]) -> Option<&[u8]> {
    [&b"compress.zlib://"[..], b"compress.bzip2://"]
        .into_iter()
        .find(|p| {
            url.get(..p.len())
                .is_some_and(|u| u.eq_ignore_ascii_case(p))
        })
        .map(|p| &url[p.len()..])
}

/// The default local-filesystem wrapper.
pub struct FileWrapper;

impl StreamWrapper for FileWrapper {
    fn exists(&self, url: &[u8]) -> bool {
        // As php_stat answers FS_EXISTS: VCWD_ACCESS(.., F_OK).
        crate::zend::virtual_cwd::access(file_path(url), libc::F_OK)
    }
    fn get_contents(&self, url: &[u8]) -> Option<Vec<u8>> {
        crate::zend::virtual_cwd::read_file(file_path(url))
            .map_err(|e| note_io_err(&e))
            .ok()
    }
    fn stat(&self, url: &[u8]) -> Option<StatInfo> {
        sys_stat(file_path(url), false)
    }
    fn lstat(&self, url: &[u8]) -> Option<StatInfo> {
        sys_stat(file_path(url), true)
    }
    fn opendir(&self, url: &[u8]) -> Option<Vec<Vec<u8>>> {
        sys_readdir(file_path(url))
    }
    fn put_contents(&self, url: &[u8], data: &[u8]) -> Option<usize> {
        crate::zend::virtual_cwd::write_file(file_path(url), data)
            .map_err(|e| note_io_err(&e))
            .ok()
            .map(|_| data.len())
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A fresh `file://` wrapper instance.
pub fn file_wrapper() -> Rc<dyn StreamWrapper> {
    Rc::new(FileWrapper)
}

// --- plain-file defaults -----------------------------------------------------
// These implement only `file://` via std::fs; any other scheme fails. They back
// the `Host` stream defaults (hosts without a wrapper registry) and the inner
// file access of the compress.zlib:// and compress.bzip2:// wrappers.

pub fn default_get_contents(url: &[u8]) -> Option<Vec<u8>> {
    let (scheme, _) = split_scheme(url);
    if scheme == b"file" {
        // the plain-files opener's open_basedir check
        if !crate::main::fopen_wrappers::check_queued(file_path(url), true) {
            return None;
        }
        FileWrapper.get_contents(url)
    } else {
        None
    }
}

pub fn default_exists(url: &[u8]) -> bool {
    let (scheme, _) = split_scheme(url);
    scheme == b"file" && FileWrapper.exists(url)
}

pub fn default_stat(url: &[u8]) -> Option<StatInfo> {
    let (scheme, _) = split_scheme(url);
    if scheme == b"file" {
        FileWrapper.stat(url)
    } else {
        None
    }
}

pub fn default_put_contents(url: &[u8], data: &[u8]) -> Option<usize> {
    let (scheme, _) = split_scheme(url);
    if scheme == b"file" {
        if !crate::main::fopen_wrappers::check_queued(file_path(url), true) {
            return None;
        }
        FileWrapper.put_contents(url, data)
    } else {
        None
    }
}

// --- resource-backed local files (fopen on the plain-files wrapper) ----------

/// php's plain-files stream read chunk size.
const CHUNK: usize = 8192;

/// How a stream finds the end of a line (`PHP_STREAM_FLAG_DETECT_EOL` /
/// `PHP_STREAM_FLAG_EOL_MAC`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Eol {
    /// `\n` (unix and dos endings).
    Lf,
    /// `\r` (old mac endings), once detected.
    Cr,
    /// auto_detect_line_endings: decided by the first line read.
    Detect,
}

impl Eol {
    /// A new stream's mode (`_php_stream_alloc`): detection when
    /// auto_detect_line_endings is on.
    pub fn for_new_stream() -> Eol {
        let on = crate::ini_value(b"auto_detect_line_endings")
            .flatten()
            .is_some_and(|v| crate::main::ini::ini_parse_bool(&v));
        if on {
            Eol::Detect
        } else {
            Eol::Lf
        }
    }

    /// php_stream_locate_eol: where the line in `buf` ends (the index of
    /// its terminator), settling a pending detection.
    pub fn locate(&mut self, buf: &[u8]) -> Option<usize> {
        match self {
            Eol::Lf => buf.iter().position(|&b| b == b'\n'),
            Eol::Cr => buf.iter().position(|&b| b == b'\r'),
            Eol::Detect => {
                let cr = buf.iter().position(|&b| b == b'\r');
                let lf = buf.iter().position(|&b| b == b'\n');
                if let Some(c) = cr {
                    if lf != Some(c + 1) && !lf.is_some_and(|l| l < c) {
                        *self = Eol::Cr;
                        return Some(c);
                    }
                }
                if lf.is_some() {
                    *self = Eol::Lf;
                }
                lf
            }
        }
    }
}

/// An open local file behind an `fopen`ed stream resource, with php's
/// plain-files semantics: a read buffer over the descriptor, a logical
/// position (`ftell`), and an eof flag that is set only when an underlying
/// `read(2)` returns 0.
pub struct LocalFile {
    file: std::fs::File,
    /// The line ending fgets stops at.
    eol: Eol,
    rbuf: Vec<u8>,
    rpos: usize,
    pos: i64,
    eof: bool,
    /// The last read failed (php's read op returned -1).
    failed: bool,
    writable: bool,
    /// php's `is_seekable`: not a FIFO nor a device. The position of one
    /// that isn't starts at -1.
    seekable: bool,
    /// The mode string as passed to `fopen` (for `stream_get_meta_data`).
    pub mode: Vec<u8>,
    /// The URI as passed to `fopen`.
    pub uri: Vec<u8>,
}

/// Parse an fopen mode into `(open_flags, readable, writable)` exactly as
/// php's `php_stream_parse_fopen_modes`; `None` for an unknown mode.
pub fn parse_fopen_mode(mode: &[u8]) -> Option<(libc::c_int, bool, bool)> {
    let mut flags = match mode.first()? {
        b'r' => 0,
        b'w' => libc::O_TRUNC | libc::O_CREAT,
        b'a' => libc::O_CREAT | libc::O_APPEND,
        b'x' => libc::O_CREAT | libc::O_EXCL,
        b'c' => libc::O_CREAT,
        _ => return None,
    };
    let (r, w);
    if mode.contains(&b'+') {
        flags |= libc::O_RDWR;
        (r, w) = (true, true);
    } else if flags != 0 {
        flags |= libc::O_WRONLY;
        (r, w) = (false, true);
    } else {
        flags |= libc::O_RDONLY;
        (r, w) = (true, false);
    }
    if mode.contains(&b'e') {
        flags |= libc::O_CLOEXEC;
    }
    if mode.contains(&b'n') {
        flags |= libc::O_NONBLOCK;
    }
    Some((flags, r, w))
}

impl LocalFile {
    /// `open(2)` a local path with php's fopen-mode rules (perms 0666 & ~umask).
    pub fn open(path: &[u8], mode: &[u8]) -> Option<LocalFile> {
        let (flags, _, writable) = parse_fopen_mode(mode)?;
        if path.contains(&0) {
            return None;
        }
        // _php_stream_fopen opens expand_filepath()'s result: symlinks
        // resolved, `..` after a missing directory folded, and a file
        // followed by `/`, `/.` or `/..` refused (ENOENT)
        let real = match crate::zend::virtual_cwd::filepath_for_open(file_path(path)) {
            Ok(real) => real,
            Err(e) => {
                note_io_err(&std::io::Error::from_raw_os_error(e));
                return None;
            }
        };
        let fd = match crate::zend::virtual_cwd::open(&real, flags, 0o666) {
            Ok(fd) => fd,
            Err(e) if e.raw_os_error() == Some(libc::ENOTDIR) => {
                // php's expansion already failed on the file used as a dir
                note_io_err(&std::io::Error::from_raw_os_error(libc::ENOENT));
                return None;
            }
            Err(e) => {
                note_io_err(&e);
                return None;
            }
        };
        let seekable = plain_wrapper::fd_is_seekable(&fd);
        Some(LocalFile {
            file: std::fs::File::from(fd),
            eol: Eol::for_new_stream(),
            rbuf: Vec::new(),
            rpos: 0,
            pos: if seekable { 0 } else { -1 },
            eof: false,
            failed: false,
            writable,
            seekable,
            mode: mode.to_vec(),
            uri: path.to_vec(),
        })
    }

    pub fn fd(&self) -> i32 {
        use std::os::unix::io::AsRawFd;
        self.file.as_raw_fd()
    }

    /// `_php_stream_copy_to_stream_ex` from this freshly opened file (empty
    /// read buffer) to `dst`, in the kernel or in chunks, never the whole
    /// file in memory: std's copy uses copy_file_range(2) on Linux, as php
    /// does, and falls back to read/write. False on a read or write error.
    pub fn copy_to(&mut self, dst: &mut LocalFile) -> bool {
        debug_assert!(self.rbuf.is_empty());
        std::io::copy(&mut self.file, &mut dst.file).is_ok()
    }

    /// Pull one chunk into the read buffer; sets eof when `read(2)` returns 0
    /// (or fails). Returns the number of bytes added.
    fn fill(&mut self) -> usize {
        use std::io::Read;
        if self.rpos >= self.rbuf.len() {
            self.rbuf.clear();
            self.rpos = 0;
        }
        let mut chunk = [0u8; CHUNK];
        loop {
            match self.file.read(&mut chunk) {
                Ok(0) => {
                    self.eof = true;
                    return 0;
                }
                Ok(n) => {
                    self.rbuf.extend_from_slice(&chunk[..n]);
                    return n;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    let err = e.raw_os_error().unwrap_or(0);
                    if err == libc::EAGAIN || err == libc::EWOULDBLOCK {
                        return 0;
                    }
                    // php_stdiop_read's notice; EBADF leaves eof unset
                    plain_wrapper::read_failed(CHUNK, err);
                    self.failed = true;
                    if err != libc::EBADF {
                        self.eof = true;
                    }
                    return 0;
                }
            }
        }
    }

    fn take(&mut self, n: usize) -> Vec<u8> {
        let n = n.min(self.rbuf.len() - self.rpos);
        let out = self.rbuf[self.rpos..self.rpos + n].to_vec();
        self.rpos += n;
        self.pos += n as i64;
        out
    }

    /// `fread`: greedy (plain files keep reading until `len` bytes or eof).
    /// `None` when the stream is not readable.
    pub fn read(&mut self, len: usize) -> Option<Vec<u8>> {
        self.failed = false;
        let mut out = Vec::new();
        while out.len() < len {
            if self.rpos >= self.rbuf.len() && self.fill() == 0 {
                break;
            }
            let more = self.take(len - out.len());
            if !rhp_values::mem::grow_buffer(&mut out, more.len()) {
                break;
            }
            out.extend_from_slice(&more);
        }
        if out.is_empty() && self.failed {
            return None;
        }
        Some(out)
    }

    /// php's plain-files read op: buffered bytes, else one `read(2)` of a
    /// chunk (eof only when it returns 0). `None` when the read failed.
    pub fn read_once(&mut self, len: usize) -> Option<Vec<u8>> {
        self.failed = false;
        if self.rpos >= self.rbuf.len() && self.fill() == 0 {
            return if self.failed { None } else { Some(Vec::new()) };
        }
        Some(self.take(len))
    }

    /// Hand over the read-ahead (php's read buffer when a filter is added).
    pub fn take_buffered(&mut self) -> Vec<u8> {
        let n = self.rbuf.len() - self.rpos;
        self.take(n)
    }

    /// Read to eof (`stream_get_contents` with no limit).
    pub fn read_all(&mut self) -> Option<Vec<u8>> {
        Some(self.read(usize::MAX).unwrap_or_default())
    }

    /// `fgets`: up to and including the next "\n", at most `max` bytes (when
    /// given); `None` at eof with nothing read.
    pub fn gets(&mut self, max: Option<usize>) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            if let Some(m) = max {
                if out.len() >= m {
                    break;
                }
            }
            // (_php_stream_get_line asks no more once at the end)
            if self.rpos >= self.rbuf.len() && (self.eof || self.fill() == 0) {
                break;
            }
            let avail = &self.rbuf[self.rpos..];
            let eol = self.eol.locate(avail);
            let mut n = match eol {
                Some(i) => i + 1,
                None => avail.len(),
            };
            if let Some(m) = max {
                n = n.min(m - out.len());
            }
            let found_nl = eol.is_some_and(|i| i < n);
            if !rhp_values::mem::grow_buffer(&mut out, n) {
                break;
            }
            let more = self.take(n);
            out.extend_from_slice(&more);
            if found_nl {
                break;
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }

    /// Put bytes just read back in front of the read buffer.
    pub fn push_back(&mut self, data: &[u8]) {
        self.rbuf.splice(self.rpos..self.rpos, data.iter().copied());
        self.pos -= data.len() as i64;
    }

    /// Drop any read-ahead, re-syncing the descriptor to the logical position.
    fn sync(&mut self) {
        if !self.seekable {
            return;
        }
        if self.rpos < self.rbuf.len() {
            unsafe {
                libc::lseek(self.fd(), self.pos as libc::off_t, libc::SEEK_SET);
            }
        }
        self.rbuf.clear();
        self.rpos = 0;
    }

    /// `fwrite`: the bytes written, `None` when the first write failed.
    pub fn write(&mut self, data: &[u8]) -> Option<usize> {
        self.sync();
        let (n, ok) = plain_wrapper::write_all(self.fd(), data);
        self.pos += n as i64;
        (ok || n > 0).then_some(n)
    }

    /// `fseek`: true on success (php returns 0 / -1). A negative SEEK_SET
    /// is refused before anything changes. Else bug-compatible with php: the
    /// read buffer is discarded even when the seek fails, without
    /// re-syncing the descriptor, so a later read continues from wherever the
    /// descriptor was (the end of the buffered data) while `ftell` keeps the
    /// old position.
    pub fn seek(&mut self, offset: i64, whence: i32) -> bool {
        if !self.seekable {
            return self.skip(offset, whence);
        }
        let (off, wh) = match whence {
            libc::SEEK_CUR => (self.pos.saturating_add(offset), libc::SEEK_SET),
            libc::SEEK_SET if offset < 0 => return false,
            w => (offset, w),
        };
        self.rbuf.clear();
        self.rpos = 0;
        let r = unsafe { libc::lseek(self.fd(), off as libc::off_t, wh) };
        if r < 0 {
            return false;
        }
        self.pos = r as i64;
        self.eof = false;
        true
    }

    /// `_php_stream_seek` where the descriptor can't: within the read
    /// buffer, or forward by reading.
    fn skip(&mut self, offset: i64, whence: i32) -> bool {
        let left = match whence {
            libc::SEEK_CUR if offset >= 0 => offset,
            libc::SEEK_SET if offset > self.pos => {
                let n = offset - self.pos;
                if n > self.unread() as i64 {
                    return false;
                }
                n
            }
            _ => return false,
        };
        let mut left = left as usize;
        while left > 0 {
            match self.read_once(left.min(1024)) {
                Some(v) if !v.is_empty() => left -= v.len(),
                _ => return false,
            }
        }
        self.eof = false;
        true
    }

    pub fn is_seekable(&self) -> bool {
        self.seekable
    }

    /// A line read filled its buffer through another stream (php://temp),
    /// which read on to the end of the file.
    pub fn fill_met_end(&mut self) {
        let end = self.pos + self.unread() as i64;
        if self.file.metadata().is_ok_and(|m| end >= m.len() as i64) {
            self.eof = true;
        }
    }

    pub fn tell(&self) -> i64 {
        self.pos
    }

    pub fn eof(&self) -> bool {
        self.eof && self.unread() == 0
    }

    pub fn rewind(&mut self) -> bool {
        self.seek(0, libc::SEEK_SET)
    }

    /// `ftruncate`: does not move the position.
    pub fn truncate(&mut self, size: i64) -> bool {
        if !self.writable {
            return false;
        }
        self.sync();
        unsafe { libc::ftruncate(self.fd(), size as libc::off_t) == 0 }
    }

    pub fn stat(&self) -> Option<StatInfo> {
        sys_fstat(self.fd())
    }

    /// Bytes buffered but not yet consumed (`unread_bytes`).
    pub fn unread(&self) -> usize {
        self.rbuf.len() - self.rpos
    }

    /// php's `php_stream_cast(PHP_STREAM_AS_FD)` before handing the
    /// descriptor to another process (`proc_open`): read-ahead is dropped and
    /// the descriptor moved to the stream's position, even when a child
    /// moved it since (a pipe or FIFO ignores the seek).
    pub fn sync_for_cast(&mut self) {
        unsafe {
            libc::lseek(self.fd(), self.pos as libc::off_t, libc::SEEK_SET);
        }
        self.rbuf.clear();
        self.rpos = 0;
    }
}

/// A URL of the php:// wrapper.
pub fn is_php_url(url: &[u8]) -> bool {
    url.len() >= 6 && url[..6].eq_ignore_ascii_case(b"php://")
}

/// A `php://filter/` URL (read through a stream, not whole by path).
pub fn is_filter_url(url: &[u8]) -> bool {
    url.len() >= 13 && url[..13].eq_ignore_ascii_case(b"php://filter/")
}
