//! func_interceptors.c: after Phar::interceptFileFuncs(), the functions
//! that open or look at a file look in the archive that the running file
//! is in, when their path is relative. php replaces the functions' handlers
//! at startup, and so does [`register`] in the table of builtins.

use std::cell::Cell;
use std::sync::OnceLock;

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, Value};

use super::model::{s, ArchiveRef};
use super::path::{fix_filepath, fix_filepath_in};
use crate::registry::NativeFn;
use crate::{Host, Thrown};

thread_local! {
    /// `PHAR_G(intercepted)`
    static INTERCEPTED: Cell<bool> = const { Cell::new(false) };
}

/// phar_intercept_functions
pub(super) fn intercept() {
    INTERCEPTED.set(true);
}

pub(crate) fn reset() {
    INTERCEPTED.set(false);
}

macro_rules! functions {
    ($($name:literal),*) => {
        const NAMES: &[&str] = &[$($name),*];
        const HANDLERS: &[NativeFn] = &[$(|host, args| run(host, $name, args)),*];
    };
}

functions!(
    "fopen",
    "file_get_contents",
    "is_file",
    "is_link",
    "is_dir",
    "opendir",
    "file_exists",
    "fileperms",
    "fileinode",
    "filesize",
    "fileowner",
    "filegroup",
    "fileatime",
    "filemtime",
    "filectime",
    "filetype",
    "is_writable",
    "is_readable",
    "is_executable",
    "lstat",
    "stat",
    "readfile"
);

/// `PHAR_G(orig_*)`, as in [`NAMES`]
static ORIGINALS: OnceLock<Vec<NativeFn>> = OnceLock::new();

/// phar_intercept_functions_init
pub(super) fn register(m: &mut crate::Registry) {
    let mut originals = Vec::new();
    for (name, handler) in NAMES.iter().zip(HANDLERS) {
        // (ext/standard registers before; alone this module has none)
        let Some(function) = m.get_mut(name) else {
            return;
        };
        originals.push(std::mem::replace(&mut function.func, *handler));
    }
    let _ = ORIGINALS.set(originals);
}

fn run(host: &mut dyn Host, name: &'static str, args: &[Value]) -> Result<Value, Thrown> {
    let original = NAMES.iter().position(|n| *n == name);
    let original = original.and_then(|i| ORIGINALS.get()?.get(i));
    let original = original.expect("register() set them");
    if !INTERCEPTED.get() {
        return original(host, args);
    }
    match intercepted(host, name, args)? {
        Found::Skip => original(host, args),
        Found::Is(value) => Ok(value),
        Found::At(url) => {
            let mut args = args.to_vec();
            args[0] = Value::str(url);
            // (it is not looked for any more)
            let include_path = match name {
                "fopen" => Some(2),
                "file_get_contents" | "readfile" => Some(1),
                _ => None,
            };
            if let Some(arg) = include_path.and_then(|i| args.get_mut(i)) {
                *arg = Value::Bool(false);
            }
            original(host, &args)
        }
        Found::Link(url) => {
            let found = original(host, &[Value::str(url)])?;
            Ok(link(name, found))
        }
    }
}

/// The classes that use these functions for what php's do by themselves.
const OWN: &[&[u8]] = &[
    b"SplFileInfo",
    b"DirectoryIterator",
    b"FilesystemIterator",
    b"RecursiveDirectoryIterator",
    b"GlobIterator",
    b"SplFileObject",
    b"SplTempFileObject",
    b"Phar",
    b"PharData",
    b"PharFileInfo",
];

enum Found {
    /// The function does what it always does.
    Skip,
    Is(Value),
    /// The file is this one.
    At(Vec<u8>),
    /// It is this entry, a link.
    Link(Vec<u8>),
}

fn intercepted(host: &mut dyn Host, name: &str, args: &[Value]) -> Result<Found, Thrown> {
    let phar = super::globals(host)?;
    let path = match args.first().map(deref) {
        Some(Value::Str(path)) => path.as_bytes().to_vec(),
        Some(Value::Object(_) | Value::Array(_)) | None => return Ok(Found::Skip),
        Some(v) => conv::to_string_bytes(&v),
    };
    let flag = |i: usize| args.get(i).is_some_and(|v| conv::to_bool(&deref(v)));
    let use_include_path = match name {
        "fopen" => flag(2),
        "file_get_contents" | "readfile" => flag(1),
        _ => false,
    };
    let relative = !path.starts_with(b"/") && !path.windows(3).any(|w| w == b"://");
    if path.is_empty() || path.contains(&0) || !relative && !use_include_path {
        return Ok(Found::Skip);
    }
    let scope = host.caller_scope().and_then(|c| host.class_name(c));
    if scope.is_some_and(|c| OWN.iter().any(|own| c.eq_ignore_ascii_case(own))) {
        return Ok(Found::Skip);
    }
    let file = host.executing_file().unwrap_or_default();
    if !file
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case(b"phar://"))
    {
        return Ok(Found::Skip);
    }
    let Ok((arch, _)) = phar.split_fname(&file, 2, 0) else {
        return Ok(Found::Skip);
    };
    let url = |entry: &[u8]| [b"phar://", &arch[..], b"/", entry].concat();
    let cwd = phar.cwd.borrow().clone().flatten().unwrap_or_default();
    let entry = fix_filepath_in(&path, &cwd);
    let entry = entry.strip_prefix(b"/").unwrap_or(&entry);
    if name == "opendir" {
        return Ok(Found::At(url(entry)));
    }
    let Ok(archive) = phar.get_archive(&arch, None) else {
        return Ok(match name {
            "is_file" | "is_link" => Found::Is(Value::Bool(false)),
            _ => Found::Skip,
        });
    };
    Ok(match name {
        "fopen" | "file_get_contents" | "readfile" => {
            let found = match use_include_path {
                true => phar.find_in_include_path(host, &path),
                false => has(&archive, entry).then(|| url(entry)),
            };
            found.map_or(Found::Skip, Found::At)
        }
        "is_file" | "is_link" => {
            let p = archive.borrow();
            let found = p.manifest.get(entry).is_some_and(|e| match name {
                "is_file" => !e.borrow().is_dir,
                _ => e.borrow().symlink.is_some(),
            });
            Found::Is(Value::Bool(found))
        }
        _ => stat(host, name, &archive, &path, entry, url)?,
    })
}

/// phar_fancy_stat's answer for a link, from the one for the file that its
/// entry is otherwise.
fn link(name: &str, found: Value) -> Value {
    // S_IFREG | S_IFLNK
    let mode = |v: &Value| Value::Int(conv::to_int(&deref(v)) | 0o120_000);
    match (name, found) {
        ("filetype", _) => Value::str("link"),
        ("fileperms", v) => mode(&v),
        ("stat" | "lstat", Value::Array(mut a)) => {
            for key in [ArrayKey::Int(2), ArrayKey::from_bytes(b"mode")] {
                if let Some(v) = a.get(&key).map(mode) {
                    a.insert(key, v);
                }
            }
            Value::Array(a)
        }
        (_, v) => v,
    }
}

fn has(archive: &ArchiveRef, entry: &[u8]) -> bool {
    archive.borrow().manifest.contains(entry)
}

/// phar_file_stat, whose answer for an entry is the one for its URL.
fn stat(
    host: &mut dyn Host,
    name: &str,
    archive: &ArchiveRef,
    path: &[u8],
    entry: &[u8],
    url: impl Fn(&[u8]) -> Vec<u8>,
) -> Result<Found, Thrown> {
    // IS_EXISTS_CHECK
    let check = matches!(
        name,
        "file_exists" | "is_writable" | "is_readable" | "is_executable" | "is_dir"
    );
    let is_dir = |entry: &[u8]| archive.borrow().virtual_dirs.contains(entry);
    if let Some(e) = archive.borrow().manifest.get(entry) {
        return Ok(match e.borrow().symlink {
            Some(_) => Found::Link(url(entry)),
            None => Found::At(url(entry)),
        });
    }
    // and without the directory of the first file that ran
    let whole = fix_filepath(path);
    let whole = whole.strip_prefix(b"/").unwrap_or(&whole);
    if is_dir(entry) || has(archive, whole) || is_dir(whole) {
        let entry = if is_dir(entry) { entry } else { whole };
        return Ok(match check {
            true => Found::Is(Value::Bool(true)),
            false => Found::At(url(entry)),
        });
    }
    if !check {
        let link = matches!(name, "filetype" | "lstat");
        let what = if link { "Lstat" } else { "stat" };
        crate::warn(host, name, &format!("{what} failed for {}", s(path)))?;
    }
    Ok(Found::Is(Value::Bool(false)))
}
