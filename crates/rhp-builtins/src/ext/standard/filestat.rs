//! ext/standard/filestat.c: the `stat` family, the `is_*` file checks,
//! `touch`, `chmod`/`chown`/`chgrp`, `clearstatcache` and the disk space
//! queries.

use std::ffi::CString;

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, Value};

use crate::ext::standard::file::{
    os_text, path_param, plain_failed, served_by, str_arg, strip_file_scheme, Served,
};
use crate::main::streams::stream_errors::Code;
use crate::main::streams::{Located, StatInfo};
use crate::{Host, Thrown};

pub(crate) fn arr_from_stat(s: &StatInfo) -> Value {
    let vals = [
        ("dev", s.dev),
        ("ino", s.ino),
        ("mode", s.mode as i64),
        ("nlink", s.nlink),
        ("uid", s.uid),
        ("gid", s.gid),
        ("rdev", s.rdev),
        ("size", s.size as i64),
        ("atime", s.atime),
        ("mtime", s.mtime),
        ("ctime", s.ctime),
        ("blksize", s.blksize),
        ("blocks", s.blocks),
    ];
    let mut a = PhpArray::new();
    for (_, v) in vals.iter() {
        a.push(Value::Int(*v));
    }
    for (k, v) in vals.iter() {
        a.insert(ArrayKey::from_bytes(k.as_bytes()), Value::Int(*v));
    }
    Value::Array(a)
}

// --- stat family -----------------------------------------------------------------

/// `php_stream_stat_path` of the first argument for builtin `fname`, after
/// php_stat's open_basedir check of a plain path: `None` when that refused
/// it (and warned), else the stat.
fn stat_path(
    host: &mut dyn Host,
    args: &[Value],
    link: bool,
    fname: &str,
) -> Result<Option<Option<StatInfo>>, Thrown> {
    let p = path_param(args, 0, fname, "filename")?;
    if p.is_empty() {
        return Ok(Some(None));
    }
    // php_stat's IS_EXISTS_CHECK: the wrapper's stat is quiet
    let quiet = matches!(fname, "is_file" | "is_dir" | "is_link") || fname.starts_with("SplFile");
    if let Some(st) = user_stat(host, &p, link, quiet, true) {
        return Ok(Some(st));
    }
    let url = match crate::locate_url(host, fname, &p)? {
        Located::Plain(local) => {
            if !crate::main::fopen_wrappers::check(host, fname, &local, true)? {
                return Ok(None);
            }
            local
        }
        Located::Wrapper(u) if crate::ext::standard::ftp_fopen_wrapper::is_ftp(&u) => {
            return Ok(Some(crate::ext::standard::ftp_fopen_wrapper::url_stat(
                host,
                fname,
                &u,
                &Value::Null,
            )?));
        }
        Located::Wrapper(u) => u,
        // the plain url_stat of the whole path, or no wrapper at all
        Located::Unknown(_) => {
            if !crate::main::fopen_wrappers::check(host, fname, &p, true)? {
                return Ok(None);
            }
            return Ok(Some(crate::main::streams::sys_stat(&p, link)));
        }
        Located::RemoteHost => return Ok(Some(None)),
    };
    Ok(Some(if link {
        host.stream_lstat(&url)
    } else {
        host.stream_stat(&url)
    }))
}

/// `php_stream_stat_path_ex` through a user wrapper; `None` when no user
/// wrapper serves `path`. `other_clears`: a stat of a path no user
/// wrapper serves takes php's cache over.
fn user_stat(
    host: &mut dyn Host,
    path: &[u8],
    link: bool,
    quiet: bool,
    other_clears: bool,
) -> Option<Option<StatInfo>> {
    let st = crate::main::streams::userspace::cached_stat(
        host,
        path,
        link,
        quiet,
        crate::main::streams::userspace::URL_STAT_IGNORE_OPEN_BASEDIR,
    );
    if st.is_none() && other_clears {
        crate::main::streams::userspace::clear_stat_cache();
    }
    st
}

/// The path php_stat's access checks (`file_exists`, `is_readable`, …)
/// give `access(2)`: the local path, expanded when the wrapper was not
/// found. `Err(url)` for a URL of a registered wrapper; `Ok(None)` when no
/// wrapper fits or open_basedir refused the path.
fn access_path(
    host: &mut dyn Host,
    fname: &str,
    p: &[u8],
) -> Result<Result<Option<Vec<u8>>, Vec<u8>>, Thrown> {
    Ok(match crate::locate_url(host, fname, p)? {
        Located::Plain(local) => {
            if !crate::main::fopen_wrappers::check(host, fname, &local, true)? {
                return Ok(Ok(None));
            }
            Ok(Some(local))
        }
        Located::Unknown(_) => {
            if !crate::main::fopen_wrappers::check(host, fname, p, true)? {
                return Ok(Ok(None));
            }
            Ok(Some(crate::zend::virtual_cwd::expand_local(p)))
        }
        Located::RemoteHost => Ok(None),
        Located::Wrapper(u) => Err(u),
    })
}

/// php_stat's failure warning (not for the existence checks).
fn stat_failed(
    host: &mut dyn Host,
    args: &[Value],
    fname: &str,
    link: bool,
) -> Result<Value, Thrown> {
    let p = str_arg(args, 0);
    if !p.is_empty() {
        let msg = [
            if link {
                b"Lstat failed for ".as_slice()
            } else {
                b"stat failed for "
            },
            &p,
        ]
        .concat();
        crate::warn(host, fname, &msg)?;
    }
    Ok(Value::Bool(false))
}

fn fn_stat(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    match stat_path(host, args, false, "stat")? {
        Some(Some(s)) => Ok(arr_from_stat(&s)),
        Some(None) => stat_failed(host, args, "stat", false),
        None => Ok(Value::Bool(false)),
    }
}

fn fn_lstat(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    match stat_path(host, args, true, "lstat")? {
        Some(Some(s)) => Ok(arr_from_stat(&s)),
        Some(None) => stat_failed(host, args, "lstat", true),
        None => Ok(Value::Bool(false)),
    }
}

macro_rules! stat_field_fn {
    ($name:ident, $fname:literal, $link:expr, $warn:expr, |$s:ident| $e:expr) => {
        fn $name(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            match stat_path(host, args, $link, $fname)? {
                Some(Some($s)) => Ok($e),
                Some(None) if $warn => stat_failed(host, args, $fname, $link),
                _ => Ok(Value::Bool(false)),
            }
        }
    };
}

stat_field_fn!(fn_fileinode, "fileinode", false, true, |s| Value::Int(
    s.ino
));
stat_field_fn!(fn_fileowner, "fileowner", false, true, |s| Value::Int(
    s.uid
));
stat_field_fn!(fn_filegroup, "filegroup", false, true, |s| Value::Int(
    s.gid
));
stat_field_fn!(fn_fileatime, "fileatime", false, true, |s| Value::Int(
    s.atime
));
stat_field_fn!(fn_filemtime, "filemtime", false, true, |s| Value::Int(
    s.mtime
));
stat_field_fn!(fn_filectime, "filectime", false, true, |s| Value::Int(
    s.ctime
));
stat_field_fn!(fn_filesize, "filesize", false, true, |s| Value::Int(
    s.size as i64
));
stat_field_fn!(fn_fileperms, "fileperms", false, true, |s| Value::Int(
    s.mode as i64
));
stat_field_fn!(fn_is_link, "is_link", true, false, |s| Value::Bool(
    s.is_link()
));

fn exists_check(
    host: &mut dyn Host,
    args: &[Value],
    link: bool,
    fname: &str,
) -> Result<Option<StatInfo>, Thrown> {
    Ok(stat_path(host, args, link, fname)?.flatten())
}

fn fn_is_file(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Bool(
        exists_check(host, args, false, "is_file")?.is_some_and(|s| s.is_regular),
    ))
}

/// is_dir() for a constructor whose messages name itself.
pub(crate) fn is_dir_as(host: &mut dyn Host, fname: &str, path: &Value) -> Result<bool, Thrown> {
    let stat = exists_check(host, std::slice::from_ref(path), false, fname)?;
    Ok(stat.is_some_and(|s| s.is_dir))
}

fn fn_is_dir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Bool(
        exists_check(host, args, false, "is_dir")?.is_some_and(|s| s.is_dir),
    ))
}

#[allow(clippy::unnecessary_cast)]
fn fn_filetype(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let s = match stat_path(host, args, true, "filetype")? {
        Some(Some(s)) => s,
        Some(None) => return stat_failed(host, args, "filetype", true),
        None => return Ok(Value::Bool(false)),
    };
    let t = s.mode & libc::S_IFMT as u32;
    let name: &str = if t == libc::S_IFLNK as u32 {
        "link"
    } else if t == libc::S_IFIFO as u32 {
        "fifo"
    } else if t == libc::S_IFCHR as u32 {
        "char"
    } else if t == libc::S_IFDIR as u32 {
        "dir"
    } else if t == libc::S_IFBLK as u32 {
        "block"
    } else if t == libc::S_IFREG as u32 {
        "file"
    } else if t == libc::S_IFSOCK as u32 {
        "socket"
    } else {
        "unknown"
    };
    Ok(Value::str(name))
}

/// is_readable / is_writable / is_executable: `access(2)` for plain files;
/// for other wrappers php checks the stat mode bits against the uid/gid.
fn access_check(
    host: &mut dyn Host,
    args: &[Value],
    amode: libc::c_int,
    fname: &str,
) -> Result<bool, Thrown> {
    let p = path_param(args, 0, fname, "filename")?;
    if p.is_empty() {
        return Ok(false);
    }
    // a plain file's access check uses access(2): php's cache stays
    let user = user_stat(host, &p, false, true, false);
    let url = match access_path(host, fname, &p)? {
        _ if user.is_some() => Vec::new(),
        Ok(local) => {
            return Ok(local.is_some_and(|l| crate::zend::virtual_cwd::access(&l, amode)));
        }
        Err(url) => url,
    };
    let st = match user {
        Some(st) => st,
        None => wrapper_stat(host, fname, &url)?,
    };
    let Some(s) = st else {
        return Ok(false);
    };
    // php_stat (filestat.c): owner bits if we own it, group bits for our
    // primary or any supplementary group, else "other" bits. The root
    // shortcut only applies to the plain-files wrapper (handled above).
    let (uid, gid) = unsafe { (libc::getuid() as i64, libc::getgid() as i64) };
    let in_group = |g: i64| {
        if g == gid {
            return true;
        }
        let n = unsafe { libc::getgroups(0, std::ptr::null_mut()) };
        if n <= 0 {
            return false;
        }
        let mut gids: Vec<libc::gid_t> = vec![0; n as usize];
        let n = unsafe { libc::getgroups(n, gids.as_mut_ptr()) };
        gids.iter().take(n.max(0) as usize).any(|&x| x as i64 == g)
    };
    let shift = if s.uid == uid {
        6
    } else if in_group(s.gid) {
        3
    } else {
        0
    };
    let bit = match amode {
        libc::R_OK => 4,
        libc::W_OK => 2,
        _ => 1,
    };
    Ok(s.mode & (bit << shift) != 0)
}

fn fn_is_readable(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Bool(access_check(
        host,
        args,
        libc::R_OK,
        "is_readable",
    )?))
}
fn fn_is_writable(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Bool(access_check(
        host,
        args,
        libc::W_OK,
        "is_writable",
    )?))
}
/// `is_writeable`: is_writable under its own name.
fn fn_is_writeable(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Bool(access_check(
        host,
        args,
        libc::W_OK,
        "is_writeable",
    )?))
}
fn fn_is_executable(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Bool(access_check(
        host,
        args,
        libc::X_OK,
        "is_executable",
    )?))
}

/// chown / chgrp / lchown / lchgrp: a user/group name or id; plain paths.
fn do_chown(
    host: &mut dyn Host,
    args: &[Value],
    fname: &str,
    group: bool,
    link: bool,
) -> Result<Value, Thrown> {
    let path = path_param(args, 0, fname, "filename")?;
    let who = args.get(1).map(deref).unwrap_or(Value::Null);
    if !matches!(who, Value::Int(_) | Value::Str(_)) {
        let what = if group { "group" } else { "user" };
        return Err(Thrown::type_error(format!(
            "{fname}(): Argument #2 (${what}) must be of type string|int, {} given",
            crate::zend::zpp::zval_value_name(host, &who)
        )));
    }
    let local = match served_by(host, fname, &path)? {
        Served::User(w) => {
            use crate::main::streams::userspace as us;
            let opt = match (&who, group) {
                (Value::Str(_), false) => us::META_OWNER_NAME,
                (Value::Str(_), true) => us::META_GROUP_NAME,
                (_, false) => us::META_OWNER,
                (_, true) => us::META_GROUP,
            };
            return Ok(Value::Bool(us::metadata(host, &w, &path, opt, who)));
        }
        Served::Plain => strip_file_scheme(&path),
        // (lchown() names chown() here)
        _ => return non_standard(host, fname, if group { "chgrp" } else { "chown" }),
    };
    let by_wrapper = local.len() != path.len();
    let id: u32 = match &who {
        Value::Int(n) => *n as u32,
        Value::Str(s) => {
            // getpwnam()/getgrnam() take the name up to its first NUL.
            let name = s.as_bytes().split(|&b| b == 0).next().unwrap_or_default();
            let c = CString::new(name).expect("cut at the first NUL");
            let found = unsafe {
                if group {
                    let g = libc::getgrnam(c.as_ptr());
                    (!g.is_null()).then(|| (*g).gr_gid)
                } else {
                    let p = libc::getpwnam(c.as_ptr());
                    (!p.is_null()).then(|| (*p).pw_uid)
                }
            };
            match found {
                Some(id) => id,
                None => {
                    let what = if group { "gid" } else { "uid" };
                    // (the wrapper's own message ends at a NUL)
                    let shown = if by_wrapper { name } else { s.as_bytes() };
                    let msg = [format!("Unable to find {what} for ").as_bytes(), shown].concat();
                    return meta_failed(host, fname, by_wrapper, Code::MetaFailed, msg);
                }
            }
        }
        _ => unreachable!("checked above"),
    };
    if !crate::main::fopen_wrappers::check(host, fname, local, true)? {
        return Ok(Value::Bool(false));
    }
    let Some(c) = crate::zend::virtual_cwd::c_path(local) else {
        return Ok(Value::Bool(false));
    };
    let (uid, gid) = if group {
        (u32::MAX, id)
    } else {
        (id, u32::MAX)
    };
    let r = unsafe {
        if link {
            libc::lchown(c.as_ptr(), uid, gid)
        } else {
            libc::chown(c.as_ptr(), uid, gid)
        }
    };
    if r != 0 {
        let e = os_text(&std::io::Error::last_os_error());
        return operation_failed(host, fname, by_wrapper, e);
    }
    crate::main::streams::userspace::clear_stat_cache();
    Ok(Value::Bool(true))
}

/// touch(), chmod(), ... of a path whose wrapper has no `stream_metadata`.
fn non_standard(host: &mut dyn Host, fname: &str, called: &str) -> Result<Value, Thrown> {
    let msg = format!("Cannot call {called}() for a non-standard stream");
    crate::warn(host, fname, &msg)?;
    Ok(Value::Bool(false))
}

/// A failure the function itself reports with php_error_docref, or (for a
/// `file://` URL) `php_plain_files_metadata` as a stream error.
fn meta_failed(
    host: &mut dyn Host,
    fname: &str,
    by_wrapper: bool,
    code: Code,
    msg: Vec<u8>,
) -> Result<Value, Thrown> {
    if by_wrapper {
        return plain_failed(host, fname, code, msg);
    }
    crate::warn(host, fname, &msg)?;
    Ok(Value::Bool(false))
}

/// [`meta_failed`] for the system call `err` tells about.
fn operation_failed(
    host: &mut dyn Host,
    fname: &str,
    by_wrapper: bool,
    err: String,
) -> Result<Value, Thrown> {
    let msg = if by_wrapper {
        format!("Operation failed: {err}")
    } else {
        err
    };
    meta_failed(host, fname, by_wrapper, Code::MetaFailed, msg.into_bytes())
}

fn fn_chown(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    do_chown(host, args, "chown", false, false)
}
fn fn_chgrp(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    do_chown(host, args, "chgrp", true, false)
}
fn fn_lchown(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    do_chown(host, args, "lchown", false, true)
}
fn fn_lchgrp(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    do_chown(host, args, "lchgrp", true, true)
}

// --- local-fs metadata via libc (matches php's own ext/standard/filestat.c) ---

fn fn_file_exists(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let p = path_param(args, 0, "file_exists", "filename")?;
    if p.is_empty() {
        return Ok(Value::Bool(false));
    }
    if let Some(st) = user_stat(host, &p, false, true, false) {
        return Ok(Value::Bool(st.is_some()));
    }
    Ok(Value::Bool(match access_path(host, "file_exists", &p)? {
        Ok(Some(local)) => host.stream_exists(&local),
        Ok(None) => false,
        Err(url) if crate::ext::standard::ftp_fopen_wrapper::is_ftp(&url) => {
            wrapper_stat(host, "file_exists", &url)?.is_some()
        }
        Err(url) => host.stream_exists(&url),
    }))
}

/// A registered wrapper's url_stat (the ftp one runs here).
fn wrapper_stat(host: &mut dyn Host, fname: &str, url: &[u8]) -> Result<Option<StatInfo>, Thrown> {
    if crate::ext::standard::ftp_fopen_wrapper::is_ftp(url) {
        return crate::ext::standard::ftp_fopen_wrapper::url_stat(host, fname, url, &Value::Null);
    }
    Ok(host.stream_stat(url))
}

fn fn_touch(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = crate::ext::standard::file::path_param(args, 0, "touch", "filename")?;
    if path.is_empty() {
        return Ok(Value::Bool(false));
    }
    let null_at = |i: usize| matches!(args.get(i).map(deref), None | Some(Value::Null));
    if null_at(1) && !null_at(2) {
        return Err(crate::zend::zpp::value_error(
            "touch",
            2,
            "mtime",
            "cannot be null when argument #3 ($atime) is an integer",
        ));
    }
    let local = match served_by(host, "touch", &path)? {
        Served::User(w) => {
            let mut times = PhpArray::new();
            if !null_at(1) || !null_at(2) {
                let m = args.get(1).map(deref).map_or(0, |v| conv::to_int(&v));
                let a = match args.get(2).map(deref) {
                    Some(v) if !matches!(v, Value::Null) => conv::to_int(&v),
                    _ => m,
                };
                times.push(Value::Int(m));
                times.push(Value::Int(a));
            }
            let us = crate::main::streams::userspace::META_TOUCH;
            return Ok(Value::Bool(crate::main::streams::userspace::metadata(
                host,
                &w,
                &path,
                us,
                Value::Array(times),
            )));
        }
        Served::Plain => strip_file_scheme(&path),
        _ if !null_at(1) || !null_at(2) => return non_standard(host, "touch", "touch"),
        _ => {
            let s = super::file::open_stream(host, "touch", &path, b"c", &Value::Null, false)?;
            if let Some(s) = &s {
                host.stream_close(s);
            }
            return Ok(Value::Bool(s.is_some()));
        }
    };
    let by_wrapper = local.len() != path.len();
    if !crate::main::fopen_wrappers::check(host, "touch", local, true)? {
        return Ok(Value::Bool(false));
    }
    let c = crate::zend::virtual_cwd::c_path(local).unwrap_or_default();
    // Create the file if absent (php's touch creates an empty file).
    if unsafe { libc::access(c.as_ptr(), libc::F_OK) } != 0 {
        let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND | libc::O_CLOEXEC;
        if let Err(e) = crate::zend::virtual_cwd::open(local, flags, 0o666) {
            let msg = [
                b"Unable to create file ",
                local,
                b" because ",
                os_text(&e).as_bytes(),
            ]
            .concat();
            return meta_failed(host, "touch", by_wrapper, Code::PermissionDenied, msg);
        }
    }
    // No times given: utimes(NULL), the kernel's now (php's newtime = NULL).
    // mtime given: atime defaults to it (atime alone is rejected above).
    let given = |i: usize| {
        args.get(i)
            .map(deref)
            .filter(|v| !matches!(v, Value::Null))
            .map(|v| conv::to_int(&v))
    };
    let times = given(1).map(|mtime| {
        let atime = given(2).unwrap_or(mtime);
        [
            libc::timeval {
                tv_sec: atime as libc::time_t,
                tv_usec: 0,
            },
            libc::timeval {
                tv_sec: mtime as libc::time_t,
                tv_usec: 0,
            },
        ]
    });
    let tp = times.as_ref().map_or(std::ptr::null(), |t| t.as_ptr());
    if unsafe { libc::utimes(c.as_ptr(), tp) } != 0 {
        let e = os_text(&std::io::Error::last_os_error());
        let what = if by_wrapper { "Operation" } else { "Utime" };
        let msg = format!("{what} failed: {e}").into_bytes();
        return meta_failed(host, "touch", by_wrapper, Code::MetaFailed, msg);
    }
    crate::main::streams::userspace::clear_stat_cache();
    Ok(Value::Bool(true))
}

/// `clearstatcache($clear_realpath_cache, $filename)`: rhp keeps no stat
/// cache; the realpath cache loses `$filename`'s entry, or all of them.
fn fn_clearstatcache(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let clear = args.first().is_some_and(|v| conv::to_bool(&deref(v)));
    crate::main::streams::userspace::clear_stat_cache();
    let path = path_param(args, 1, "clearstatcache", "filename")?;
    if clear {
        use crate::zend::virtual_cwd::realpath_cache;
        if args.len() > 1 {
            realpath_cache::del(&path);
        } else {
            realpath_cache::clean();
        }
    }
    Ok(Value::Null)
}

/// `realpath_cache_size()`.
fn fn_realpath_cache_size(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(crate::zend::virtual_cwd::realpath_cache::size()))
}

/// `realpath_cache_get()`: the entries by path.
fn fn_realpath_cache_get(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let mut out = PhpArray::new();
    crate::zend::virtual_cwd::realpath_cache::entries(|it| {
        for e in it {
            let mut a = PhpArray::new();
            let key = i64::try_from(e.key).map_or(Value::Float(e.key as f64), Value::Int);
            a.insert(ArrayKey::from_bytes(b"key"), key);
            a.insert(ArrayKey::from_bytes(b"is_dir"), Value::Bool(e.is_dir));
            a.insert(
                ArrayKey::from_bytes(b"realpath"),
                Value::str(e.realpath.clone()),
            );
            a.insert(ArrayKey::from_bytes(b"expires"), Value::Int(e.expires));
            out.insert(ArrayKey::from_bytes(&e.path), Value::Array(a));
        }
    });
    Ok(Value::Array(out))
}

fn fn_chmod(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = path_param(args, 0, "chmod", "filename")?;
    let local = match served_by(host, "chmod", &path)? {
        Served::User(w) => {
            let us = crate::main::streams::userspace::META_ACCESS;
            let mode = Value::Int(conv::to_int(&deref(&args[1])));
            return Ok(Value::Bool(crate::main::streams::userspace::metadata(
                host, &w, &path, us, mode,
            )));
        }
        Served::Plain => strip_file_scheme(&path),
        _ => return non_standard(host, "chmod", "chmod"),
    };
    let mode = conv::to_int(&deref(&args[1])) as libc::mode_t;
    if !crate::main::fopen_wrappers::check(host, "chmod", local, true)? {
        return Ok(Value::Bool(false));
    }
    let c = crate::zend::virtual_cwd::c_path(local).unwrap_or_default();
    if unsafe { libc::chmod(c.as_ptr(), mode) } != 0 {
        let e = os_text(&std::io::Error::last_os_error());
        return operation_failed(host, "chmod", local.len() != path.len(), e);
    }
    crate::main::streams::userspace::clear_stat_cache();
    Ok(Value::Bool(true))
}

fn statvfs_of(path: &[u8]) -> Option<libc::statvfs> {
    let c = crate::zend::virtual_cwd::c_path(path)?;
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut st) == 0 {
            Some(st)
        } else {
            crate::main::streams::note_errno();
            None
        }
    }
}

/// disk_free_space / disk_total_space's checks: the path expanded, then
/// open_basedir on the expansion.
fn space_path_allowed(host: &mut dyn Host, func: &str, path: &[u8]) -> Result<bool, Thrown> {
    // expand_filepath fails, silently.
    if path.is_empty() {
        return Ok(false);
    }
    if !crate::main::fopen_wrappers::active() {
        return Ok(true);
    }
    let Ok(full) = crate::zend::virtual_cwd::expand_filepath_checked(path) else {
        return Ok(false);
    };
    crate::main::fopen_wrappers::check(host, func, &full, true)
}

/// `disk_free_space` — `f_bavail * f_frsize` as a float (php's formula).
fn fn_disk_free_space(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    disk_free_space(host, args, "disk_free_space")
}

/// `diskfreespace`: disk_free_space under its own name.
fn fn_diskfreespace(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    disk_free_space(host, args, "diskfreespace")
}

fn disk_free_space(host: &mut dyn Host, args: &[Value], func: &str) -> Result<Value, Thrown> {
    let path = crate::ext::standard::file::path_param(args, 0, func, "directory")?;
    if !space_path_allowed(host, func, &path)? {
        return Ok(Value::Bool(false));
    }
    match statvfs_of(&path) {
        Some(s) => Ok(Value::Float(s.f_bavail as f64 * s.f_frsize as f64)),
        None => {
            crate::warn(host, func, &crate::main::streams::last_strerror())?;
            Ok(Value::Bool(false))
        }
    }
}

/// `disk_total_space` — `f_blocks * f_frsize` as a float (php's formula).
fn fn_disk_total_space(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = crate::ext::standard::file::path_param(args, 0, "disk_total_space", "directory")?;
    if !space_path_allowed(host, "disk_total_space", &path)? {
        return Ok(Value::Bool(false));
    }
    match statvfs_of(&path) {
        Some(s) => Ok(Value::Float(s.f_blocks as f64 * s.f_frsize as f64)),
        None => {
            crate::warn(
                host,
                "disk_total_space",
                &crate::main::streams::last_strerror(),
            )?;
            Ok(Value::Bool(false))
        }
    }
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("stat", fn_stat),
            ("lstat", fn_lstat),
            ("fileinode", fn_fileinode),
            ("fileowner", fn_fileowner),
            ("filegroup", fn_filegroup),
            ("fileatime", fn_fileatime),
            ("filemtime", fn_filemtime),
            ("filectime", fn_filectime),
            ("filesize", fn_filesize),
            ("fileperms", fn_fileperms),
            ("is_link", fn_is_link),
            ("is_file", fn_is_file),
            ("is_dir", fn_is_dir),
            ("filetype", fn_filetype),
            ("is_readable", fn_is_readable),
            ("is_writable", fn_is_writable),
            ("is_writeable", fn_is_writeable),
            ("is_executable", fn_is_executable),
            ("chown", fn_chown),
            ("chgrp", fn_chgrp),
            ("lchown", fn_lchown),
            ("lchgrp", fn_lchgrp),
            ("file_exists", fn_file_exists),
            ("touch", fn_touch),
            ("chmod", fn_chmod),
            ("clearstatcache", fn_clearstatcache),
            ("realpath_cache_size", fn_realpath_cache_size),
            ("realpath_cache_get", fn_realpath_cache_get),
            ("disk_free_space", fn_disk_free_space),
            ("diskfreespace", fn_diskfreespace),
            ("disk_total_space", fn_disk_total_space),
        ],
    );
}
