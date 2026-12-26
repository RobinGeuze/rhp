//! The `phar` extension: the Phar, PharData and PharFileInfo classes and the
//! `phar://` wrapper, over archives in php's own format, tar and zip. It is
//! a port of ext/phar and keeps its files:
//!
//! - `model.rs`: phar_internal.h, the archives and their reference counts;
//! - `native.rs`: phar.c, opening archives and writing the phar format;
//! - `path.rs`: phar_path_check.c and phar.c's functions about names;
//! - `util.rs`, `sig.rs`: util.c, entries and signatures;
//! - `tar.rs`, `zip.rs`: tar.c and zip.c;
//! - `stream.rs`: stream.c and dirstream.c;
//! - `intercept.rs`: func_interceptors.c;
//! - `object.rs`, the `.php` files: phar_object.c.
//!
//! The format is `[stub] [manifest] [file data] [signature]`, little-endian
//! except for the 2-byte API version. The stub is PHP ending in
//! `__HALT_COMPILER();` and the manifest begins just after.
//!
//! An archive is one object ([`model::Archive`]) that everything open on it
//! shares, as in php; what is written goes to a new file first, which only
//! takes the archive's place when it is complete (`native::write_file`).
//!
//! `phar.cache_list` has no effect: in php it keeps parsed archives between
//! requests and changes nothing that a script sees but the refusal to change
//! such an archive's copy in place.

use rhp_values::ops::deref;
use rhp_values::{conv, PhpArray, PhpStr, Value};

mod intercept;
mod model;
mod native;
mod object;
mod path;
mod sig;
mod source;
mod stream;
mod tar;
mod util;
mod zip;

pub(crate) use object::CLASSES;

use model::{s, Meta, Phar, Why};
use path::{path_check, Ext};
use source::Stream;
use stream::Wrapper;
use util::Dir;

use crate::main::streams::stream_errors::{self, StreamError};
use crate::main::streams::WrapperReg;
use crate::{Host, Thrown};

use std::cell::RefCell;
use std::rc::{Rc, Weak};

/// PHAR_FILE_COMPRESSION_MASK, and PHAR_ENT_COMPRESSION_MASK
const COMPRESSED: u32 = 0xF000;
const COMPRESSED_GZ: u32 = 0x1000;
const COMPRESSED_BZ2: u32 = 0x2000;
/// PHAR_FILE_COMPRESSION_MASK: the bits of an archive's flags that say how
/// its whole file is compressed; its other flags hold those of its entries.
const WHOLE: u32 = COMPRESSED << 8;
const WHOLE_GZ: u32 = COMPRESSED_GZ << 8;
const WHOLE_BZ2: u32 = COMPRESSED_BZ2 << 8;
const HALT: &[u8] = b"__HALT_COMPILER();";

/// PHAR_G(readonly), PHAR_G(require_hash)
fn ini_flag(name: &[u8]) -> bool {
    crate::ini_value(name)
        .flatten()
        .is_some_and(|v| crate::ini_parse_bool(&v))
}

thread_local! {
    /// The module's globals, which the request's `phar://` wrapper holds,
    /// registered or not.
    static GLOBALS: RefCell<Weak<Phar>> = const { RefCell::new(Weak::new()) };
}

fn globals() -> Result<Rc<Phar>, Thrown> {
    let phar = GLOBALS.with_borrow(Weak::upgrade);
    phar.ok_or_else(|| Thrown::error("PharException", "phar:// wrapper is not registered"))
}

pub(crate) fn reset() {
    GLOBALS.take();
    intercept::reset();
}

/// PHP_RSHUTDOWN_FUNCTION(phar): the open archives are forgotten. Streams of
/// entries are closed after that and still write theirs; but a zip archive
/// that is executable does not find itself in the maps then and is left as it
/// is, in php too.
pub(crate) fn rshutdown() {
    if let Ok(phar) = globals() {
        phar.forget_last();
        phar.alias_map.take();
        phar.fname_map.take();
    }
}

/// Whether `phar://` is this module's: a script may have taken it off.
fn registered(host: &dyn Host) -> bool {
    let wrapper = host.stream_wrapper(b"phar");
    wrapper.is_some_and(|w| w.as_any().is::<Wrapper>())
}

/// A value as the metadata of an archive or an entry.
fn metadata(host: &mut dyn Host, value: Value) -> Result<Meta, Thrown> {
    let value = deref(&value);
    let data = crate::ext::standard::var::serialize(host, &value)?;
    Ok(Meta {
        val: Some(value),
        str: Some(data.into()),
    })
}

/// An operation of the phar:// wrapper that writes.
#[derive(Clone, Copy)]
pub(crate) enum WriteOp<'a> {
    Unlink,
    /// to this URL
    Rename(&'a [u8]),
    Mkdir,
    Rmdir,
}

/// phar_wrapper_unlink, _rename, _mkdir and _rmdir, for the function
/// `fname`.
pub(crate) fn change(
    host: &mut dyn Host,
    fname: &str,
    op: WriteOp,
    url: &[u8],
) -> Result<Value, Thrown> {
    let (done, log) = globals()?.change(op, url);
    for (code, msg) in log {
        if !msg.is_empty() {
            stream_errors::push(StreamError::warning(code, "phar", source::raw(&msg)));
        }
    }
    stream_errors::settle(host, fname)?;
    Ok(Value::Bool(done))
}

/// phar_wrapper_open_url for an include: the first file that runs from an
/// archive (its stub does not count) sets the directory that names are
/// looked up in.
pub fn included(host: &dyn Host, url: &[u8]) {
    if registered(host) {
        if let Ok(phar) = globals() {
            phar.included(url);
        }
    }
}

/// phar_find_in_include_path: where a file that runs from an archive finds
/// `name` in it.
pub fn find_in_include_path(host: &mut dyn Host, name: &[u8]) -> Option<Vec<u8>> {
    let phar = globals().ok()?;
    phar.find_in_include_path(host, name)
}

/// The exception `e` with the names in its message as they are, UTF-8 or
/// not.
fn with_raw_names(host: &mut dyn Host, e: Thrown) -> Thrown {
    match e {
        Thrown::Error { class, message } => {
            let raw = source::raw(&message);
            if raw == message.as_bytes() {
                Thrown::Error { class, message }
            } else {
                crate::zend::zpp::error_bytes(host, class, &raw)
            }
        }
        e => e,
    }
}

/// What phar_compile_file has compiled instead of a file.
pub enum Compiled {
    /// This code: an archive's stub, or the file decompressed.
    Code(Vec<u8>),
    /// The file itself: its stub at this URL does not open, for this reason
    /// or what the wrapper says.
    NoStub(Vec<u8>, Option<String>),
}

/// phar_has_marker_in_filename
fn has_marker(path: &[u8]) -> bool {
    let base = path.rsplit(|&b| b == b'/').next().unwrap_or_default();
    base.windows(5)
        .enumerate()
        .any(|(i, w)| w == b".phar" && matches!(base.get(i + 5), None | Some(b'.')))
}

/// phar_compile_file: a file that is named like an archive and is a tar or
/// zip archive runs its stub, a phar compressed as a whole the phar in it.
/// `main`: as the main script.
pub fn compiled(host: &mut dyn Host, path: &[u8], main: bool) -> Option<Compiled> {
    if !has_marker(path) || path.windows(3).any(|w| w == b"://") {
        return None;
    }
    if !registered(host) {
        return None;
    }
    let phar = globals().ok()?;
    phar.sync();
    compiled_in(&phar, path, main)
}

fn compiled_in(phar: &Phar, path: &[u8], main: bool) -> Option<Compiled> {
    let archive = phar.open_filename(path, None, false).ok()?;
    let (stubbed, packed) = {
        let p = archive.borrow();
        (p.is_tar || p.is_zip, p.flags & WHOLE != 0)
    };
    if !stubbed {
        let fp = archive.borrow().fp.clone().filter(|_| packed)?;
        return Some(Compiled::Code(fp.read_some(0, fp.len())));
    }
    let url = [b"phar://", path, b"/.phar/stub.php"].concat();
    Some(match phar.stub_of(&url, main) {
        Some(stub) => Compiled::Code(stub),
        None => {
            let why = format!("'{}' {}", String::from_utf8_lossy(path), native::USE);
            Compiled::NoStub(url, ini_flag(b"phar.readonly").then_some(why))
        }
    })
}

/// phar_get_stub. The text is what php's own stub.h makes, which is
/// generated from its shortarc.php.
fn default_stub(index: &[u8], web: &[u8]) -> Vec<u8> {
    let mut rest: &[u8] = include_bytes!("default_stub.txt");
    let marks: [&[u8]; 3] = [b"@@WEB@@", b"@@INDEX@@", b"@@LEN@@"];
    let fixed = rest.len() - marks.iter().map(|m| m.len()).sum::<usize>();
    // (php counts four digits of the length, and both names' final NUL)
    let len = (fixed + 4 + index.len() + web.len() + 2).to_string();
    let mut out = Vec::with_capacity(fixed + 1024);
    for (mark, text) in marks.into_iter().zip([web, index, len.as_bytes()]) {
        let at = rest.windows(mark.len()).position(|w| w == mark);
        let (before, after) = rest.split_at(at.unwrap_or(rest.len()));
        out.extend_from_slice(before);
        out.extend_from_slice(text);
        rest = after.get(mark.len()..).unwrap_or_default();
    }
    out.extend_from_slice(rest);
    out
}

/// Phar::mapPhar and webPhar: phar_open_executed_filename.
fn map_phar(host: &mut dyn Host, phar: &Phar, alias: Option<&[u8]>) -> Result<(), Why> {
    use crate::ext::tokenizer::{
        ids::T_HALT_COMPILER,
        lexer::{tokenize, Tok},
    };
    let path = host
        .executing_file()
        .ok_or("cannot initialize a phar outside of PHP execution")?;
    // (php asks whether __COMPILER_HALT_OFFSET__ is defined)
    let halts = || {
        // What ran is the stub, not the bytes of a tar or zip archive.
        let ran = has_marker(&path).then(|| compiled_in(phar, &path, false));
        let mut code = match (ran.flatten(), Stream::open(&path)) {
            (Some(Compiled::Code(code)), _) => code,
            (_, Some(fp)) => fp.read_some(0, fp.len()),
            _ => host.stream_get_contents(&path).unwrap_or_default(),
        };
        code.truncate(native::end_of_stub(&code).unwrap_or(code.len()));
        let halts = |t: &Tok| t.id == T_HALT_COMPILER;
        tokenize(&code).iter().any(halts)
    };
    let open = || host.stream_get_contents(&path).map(Stream::of);
    phar.open_executed(&path, alias, halts, open)
}

/// `__phar_static(string $class, string $method, mixed ...$args)`: the
/// static methods, and what webPhar() asks.
fn fn_static(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let class = conv::to_string_bytes(&deref(&args[0]));
    let method = conv::to_string_bytes(&deref(&args[1]));
    let method = String::from_utf8_lossy(&method).into_owned();
    let name = format!("{}::{method}", String::from_utf8_lossy(&class));
    let phar = globals()?;
    phar.sync();
    let done = static_method(host, &phar, &name, &method, &args[2..]);
    // (extractTo() is several calls)
    let shown = match method.as_str() {
        "basedir" | "mkdir" | "there" => format!("{}::extractTo", String::from_utf8_lossy(&class)),
        _ => name,
    };
    crate::flush_stream_diags(host, &shown)?;
    done.map_err(|e| with_raw_names(host, e))
}

fn static_method(
    host: &mut dyn Host,
    phar: &Phar,
    name: &str,
    method: &str,
    args: &[Value],
) -> Result<Value, Thrown> {
    let given = |i: usize| match args.get(i).map(deref) {
        None | Some(Value::Null) => None,
        Some(v) => Some(v),
    };
    let string = |i: usize| given(i).map(|v| conv::to_string_bytes(&v));
    let text = |i: usize| string(i).unwrap_or_default();
    let exception = |why: String| Thrown::error("PharException", why);
    // phar_split_fname for the file that runs
    let running = |host: &dyn Host| {
        let file = host.executing_file().unwrap_or_default();
        let url = file
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case(b"phar://"));
        url.then(|| phar.split_fname(&file, 2, 0).ok()).flatten()
    };
    Ok(match method {
        "interceptFileFuncs" => {
            intercept::intercept();
            Value::Null
        }
        "canWrite" => Value::Bool(!phar.readonly()),
        "mapPhar" | "webPhar" => {
            let mapped = map_phar(host, phar, string(0).as_deref());
            Value::Bool(match mapped {
                Err(why) if !why.is_empty() => return Err(exception(why)),
                done => done.is_ok(),
            })
        }
        "loadPhar" => {
            let opened = phar.open_filename(&text(0), string(1).as_deref(), true);
            Value::Bool(match opened {
                Err(why) if !why.is_empty() => return Err(exception(why)),
                done => done.is_ok(),
            })
        }
        "running" => match running(host) {
            None => Value::str(""),
            Some((arch, _)) if given(0).is_some_and(|v| conv::to_bool(&v)) => {
                Value::str([b"phar://", &arch[..]].concat())
            }
            Some((arch, _)) => Value::str(arch),
        },
        "isValidPharFilename" => {
            let executable = u8::from(given(1).is_some_and(|v| conv::to_bool(&v)));
            let found = phar.detect_ext(&text(0), executable, 2, true);
            Value::Bool(matches!(found, Ext::Found(..)))
        }
        "createDefaultStub" => {
            Value::str(object::default_stub(given(0), given(1)).map_err(exception)?)
        }
        "unlinkArchive" => {
            let fname = text(0);
            let shown = source::shown(&fname);
            if fname.is_empty() {
                return Err(exception("Unknown phar archive \"\"".to_string()));
            }
            let archive = phar.open_filename(&fname, None, true).map_err(|why| {
                exception(match why.is_empty() {
                    true => format!("Unknown phar archive \"{shown}\""),
                    false => format!("Unknown phar archive \"{shown}\": {why}"),
                })
            })?;
            if running(host).is_some_and(|(arch, _)| arch == fname) {
                return Err(exception(format!(
                    "phar archive \"{shown}\" cannot be unlinked from within itself"
                )));
            }
            if archive.borrow().refcount != 0 {
                return Err(exception(format!("phar archive \"{shown}\" has open file handles or objects.  fclose() all file handles, and unset() all objects prior to calling unlinkArchive()")));
            }
            let file = archive.borrow().fname.clone();
            phar.forget_last();
            phar.archive_delref(&archive);
            let _ = std::fs::remove_file(crate::zend::virtual_cwd::os_path(&file));
            Value::Bool(true)
        }
        "mount" => {
            let (mut path, actual) = (text(0), text(1));
            let file = host.executing_file().unwrap_or_default();
            let within = match file.len() > 7 && file.starts_with(b"phar://") {
                true => phar.split_fname(&file, 2, 0).ok(),
                false => None,
            };
            let known = |arch: &[u8]| phar.fname_map.borrow().get(arch).cloned();
            let (archive, arch) = if let Some((arch, _)) = within {
                if path.len() > 7 && path.starts_with(b"phar://") {
                    return Err(exception(format!("Can only mount internal paths within a phar archive, use a relative path instead of \"{}\"", s(&path))));
                }
                (known(&arch), arch)
            } else if let Some(archive) = known(&file) {
                (Some(archive), file)
            } else if let Ok((arch, entry)) = phar.split_fname(&path, 2, 0) {
                path = entry;
                (known(&arch), arch)
            } else {
                return Err(exception(format!(
                    "Mounting of {} to {} failed",
                    s(&path),
                    s(&actual)
                )));
            };
            let arch = source::shown(&arch);
            let archive = archive
                .ok_or_else(|| exception(format!("{arch} is not a phar archive, cannot mount")))?;
            if !phar.mount_entry(&archive, &actual, &path) {
                return Err(exception(format!(
                    "Mounting of {} to {} within phar {arch} failed",
                    s(&path),
                    s(&actual)
                )));
            }
            Value::Null
        }
        // Phar::setStub with a stream
        "setStub" => {
            let why = format!("Calling {name}(resource $stub, int $length) is deprecated");
            host.emit_diagnostic(crate::E_DEPRECATED, why.as_bytes())?;
            Value::Null
        }
        // Phar::webPhar's request: its method and the executing file; null
        // when a SAPI has no request.
        "request" => {
            let method = host.request_info().and_then(|r| r.method.clone());
            let (Some(method), Some(file)) = (method, host.executing_file()) else {
                return Ok(Value::Null);
            };
            let mut r = PhpArray::new();
            r.push(Value::str(method));
            r.push(Value::str(file));
            Value::Array(r)
        }
        // Whether the archive has an entry of that very name.
        "has" => {
            let archive = phar.get_archive(&text(0), None).ok();
            Value::Bool(archive.is_some_and(|p| p.borrow().manifest.contains(&text(1))))
        }
        // phar_get_entry_info: the size of the entry; null if there is none.
        "size" => {
            let security = given(2).is_some_and(|v| conv::to_bool(&v));
            let archive = phar.get_archive(&text(0), None).ok();
            let entry = archive.and_then(|p| phar.entry_info(&p, &text(1), Dir::No, security).ok());
            entry.map_or(Value::Null, |e| {
                Value::Int(e.borrow().uncompressed_filesize.into())
            })
        }
        // PHAR_MIME_OTHER of phar_file_action: prints an entry.
        "send" => {
            let Ok(archive) = phar.get_archive(&text(0), None) else {
                return Ok(Value::Null);
            };
            let Ok(entry) = phar.entry_info(&archive, &text(1), Dir::No, false) else {
                return Ok(Value::Null);
            };
            phar.open_entry_fp(&archive, &entry, true)
                .map_err(exception)?;
            let from = phar.seek_efp(&archive, &entry, true);
            let fp = phar.get_efp(&archive, &entry, true);
            if let Some((from, fp)) = from.zip(fp) {
                let end = from + entry.borrow().uncompressed_filesize as usize;
                let mut buf = [0; 8192];
                let mut pos = from;
                while pos < end {
                    let len = buf.len().min(end - pos);
                    let n = fp.read_at(pos, &mut buf[..len]);
                    if n == 0 {
                        break;
                    }
                    host.write_out(&buf[..n]);
                    pos += n;
                }
            }
            Value::Null
        }
        // No file of an archive has run.
        "leave" => {
            phar.cwd.take();
            Value::Null
        }
        // phar_path_check, for names in an archive: null for a wrong one.
        "path" => match path_check(&text(0)) {
            Ok(path) => Value::str(path),
            Err(_) => Value::Null,
        },
        // An exception of a RecursiveDirectoryIterator that this method made:
        // php has the iterator's own name in it.
        "renamed" => {
            if let Some(Value::Object(e)) = args.first().map(deref) {
                let key = PhpStr::from("message");
                let message = e.borrow().props().get(&key).map(conv::to_string_bytes);
                let class = name.split("::").next().unwrap_or_default();
                let message = message.unwrap_or_default();
                let at = message.windows(4).position(|w| w == b"(): ");
                if let Some(at) = at.filter(|_| message.starts_with(class.as_bytes())) {
                    let new = [b"RecursiveDirectoryIterator::__construct", &message[at..]];
                    e.borrow_mut()
                        .props_mut()
                        .insert(key, Value::str(new.concat()));
                }
            }
            Value::Null
        }
        "expand" => Value::str(crate::zend::virtual_cwd::expand_filepath(&text(0))),
        // php_stream_mkdir(path, mode, PHP_STREAM_MKDIR_RECURSIVE) of a plain
        // path: open_basedir's warning only
        "mkdir" => {
            use std::os::unix::ffi::OsStrExt;
            use std::os::unix::fs::DirBuilderExt;
            let path = crate::zend::virtual_cwd::expand_path(&text(0));
            let mode = given(1).map_or(0o777, |v| conv::to_int(&v)) as u32;
            let mode = crate::zend::virtual_cwd::create_mode(mode);
            Value::Bool(
                crate::main::fopen_wrappers::check_queued(&path, true)
                    && std::fs::DirBuilder::new()
                        .recursive(true)
                        .mode(mode)
                        .create(std::ffi::OsStr::from_bytes(&path))
                        .is_ok(),
            )
        }
        "there" => Value::Bool(
            crate::main::fopen_wrappers::check_queued(&text(0), true)
                && crate::main::streams::sys_stat(&text(0), false).is_some(),
        ),
        "basedir" => Value::Bool(crate::main::fopen_wrappers::check_queued(&text(0), true)),
        _ => return Err(exception(format!("Unknown method {method}"))),
    })
}

pub fn register(m: &mut crate::Registry) {
    intercept::register(m);
    crate::register_helpers(
        m,
        &[
            ("__phar_static", fn_static, 2, None),
            ("__phar_archive", object::fn_archive, 4, Some(4)),
            ("__phar_entry", object::fn_entry, 3, Some(3)),
        ],
    );
}

pub fn wrappers() -> Vec<WrapperReg> {
    vec![WrapperReg {
        scheme: "phar",
        factory: || {
            let wrapper = Wrapper::default();
            GLOBALS.set(Rc::downgrade(&wrapper.phar));
            Rc::new(wrapper)
        },
    }]
}

/// Phar and PharData have the same methods (php's stub uses the ones of the
/// one for both), which `archive.php` has.
pub const PRELUDE_PHP: &str = concat!(
    include_str!("prelude.php"),
    "class Phar extends RecursiveDirectoryIterator implements Countable, ArrayAccess {\n",
    include_str!("phar.php"),
    include_str!("archive.php"),
    "}\nclass PharData extends RecursiveDirectoryIterator implements Countable, ArrayAccess {\n",
    include_str!("phardata.php"),
    include_str!("archive.php"),
    "}\n",
);
