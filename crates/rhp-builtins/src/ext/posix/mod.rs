//! The `posix` extension (php-src `ext/posix/posix.c`): process ids, user and
//! group database lookups, the id setters, `posix_kill`, `posix_isatty`,
//! `posix_uname`, `posix_times`, `posix_sysconf`, and the
//! `posix_get_last_error`/`posix_strerror` error channel — thin wrappers over
//! the real libc calls.

use std::ffi::{CStr, CString};

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, PhpArray, Value};

use crate::main::streams::errno;
use crate::zend::zpp::{
    long_value, value_error, zpp_long, zpp_string, zval_get_long, zval_value_name,
};
use crate::{Host, Thrown};

/// php's `PHP_POSIX_CHECK_PID`: ValueError unless `lower <= pid <= upper`.
fn check_pid(pid: i64, arg: usize, fname: &str, pname: &str, lower: i64) -> Result<(), Thrown> {
    let upper = i32::MAX as i64;
    if pid < lower || pid > upper {
        // php passes the C `int` bounds to a ZEND_LONG_FMT ("%lld") format, so
        // INT_MIN prints as its zero-extended 32-bit pattern (2147483648).
        let shown = lower as i32 as u32;
        return Err(Thrown::error(
            "ValueError",
            format!("{fname}(): Argument #{arg} (${pname}) must be between {shown} and {upper}"),
        ));
    }
    Ok(())
}

/// The module's `last_error` (posix_get_last_error).
struct PosixState {
    last_error: i32,
}

fn set_last_error(host: &mut dyn Host, e: i32) {
    if let Some(st) = host.module_state("posix", || Box::new(PosixState { last_error: 0 })) {
        if let Some(s) = st.downcast_mut::<PosixState>() {
            s.last_error = e;
        }
    }
}

fn last_error(host: &mut dyn Host) -> i32 {
    host.module_state("posix", || Box::new(PosixState { last_error: 0 }))
        .and_then(|st| st.downcast_mut::<PosixState>().map(|s| s.last_error))
        .unwrap_or(0)
}

fn assoc(pairs: Vec<(&str, Value)>) -> Value {
    let mut a = PhpArray::new();
    for (k, v) in pairs {
        a.insert(ArrayKey::from_bytes(k.as_bytes()), v);
    }
    Value::Array(a)
}

fn passwd_array(p: Passwd) -> Value {
    assoc(vec![
        ("name", Value::str(p.name)),
        ("passwd", Value::str(p.passwd)),
        ("uid", Value::Int(p.uid as i64)),
        ("gid", Value::Int(p.gid as i64)),
        ("gecos", Value::str(p.gecos)),
        ("dir", Value::str(p.dir)),
        ("shell", Value::str(p.shell)),
    ])
}

unsafe fn cbytes(p: *const libc::c_char) -> Vec<u8> {
    if p.is_null() {
        Vec::new()
    } else {
        CStr::from_ptr(p).to_bytes().to_vec()
    }
}

/// php's `php_posix_group_to_array`.
unsafe fn group_array(g: &libc::group) -> Value {
    let mut members = PhpArray::new();
    let mut m = g.gr_mem;
    if !m.is_null() {
        while !(*m).is_null() {
            members.push(Value::str(cbytes(*m)));
            m = m.add(1);
        }
    }
    assoc(vec![
        ("name", Value::str(cbytes(g.gr_name))),
        ("passwd", Value::str(cbytes(g.gr_passwd))),
        ("members", Value::Array(members)),
        ("gid", Value::Int(g.gr_gid as i64)),
    ])
}

macro_rules! id_fn {
    ($name:ident, $call:expr) => {
        fn $name(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
            Ok(Value::Int(unsafe { $call } as i64))
        }
    };
}

id_fn!(fn_getpid, libc::getpid());
id_fn!(fn_getppid, libc::getppid());
id_fn!(fn_getuid, libc::getuid());
id_fn!(fn_geteuid, libc::geteuid());
id_fn!(fn_getgid, libc::getgid());
id_fn!(fn_getegid, libc::getegid());
id_fn!(fn_getpgrp, libc::getpgrp());

fn fn_getsid(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let pid = zpp_long(host, args, 0, "posix_getsid", "process_id")?;
    check_pid(pid, 1, "posix_getsid", "process_id", 0)?;
    let r = unsafe { libc::getsid(pid as libc::pid_t) };
    if r < 0 {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(Value::Int(r as i64))
}

fn fn_getpgid(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let pid = zpp_long(host, args, 0, "posix_getpgid", "process_id")?;
    let r = unsafe { libc::getpgid(pid as libc::pid_t) };
    if r < 0 {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(Value::Int(r as i64))
}

/// PHP_POSIX_SINGLE_ARG_FUNC: `f(int)`, true or false with the errno kept.
macro_rules! set_id_fn {
    ($name:ident, $php:literal, $param:literal, $call:path) => {
        fn $name(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            let v = zpp_long(host, args, 0, $php, $param)?;
            #[allow(clippy::unnecessary_cast)]
            let r = unsafe { $call(v as _) };
            if r < 0 {
                set_last_error(host, errno());
                return Ok(Value::Bool(false));
            }
            Ok(Value::Bool(true))
        }
    };
}

set_id_fn!(fn_setuid, "posix_setuid", "user_id", libc::setuid);
set_id_fn!(fn_setgid, "posix_setgid", "group_id", libc::setgid);
set_id_fn!(fn_seteuid, "posix_seteuid", "user_id", libc::seteuid);
set_id_fn!(fn_setegid, "posix_setegid", "group_id", libc::setegid);

fn fn_setsid(_: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(unsafe { libc::setsid() } as i64))
}

fn fn_setpgid(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let pid = zpp_long(host, args, 0, "posix_setpgid", "process_id")?;
    let pgid = zpp_long(host, args, 1, "posix_setpgid", "process_group_id")?;
    check_pid(pid, 1, "posix_setpgid", "process_id", 0)?;
    check_pid(pgid, 2, "posix_setpgid", "process_group_id", 0)?;
    if unsafe { libc::setpgid(pid as libc::pid_t, pgid as libc::pid_t) } < 0 {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

fn fn_times(host: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    let mut t: libc::tms = unsafe { std::mem::zeroed() };
    let ticks = unsafe { libc::times(&mut t) };
    if ticks == (-1i64) as libc::clock_t {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(assoc(vec![
        ("ticks", Value::Int(ticks as i64)),
        ("utime", Value::Int(t.tms_utime as i64)),
        ("stime", Value::Int(t.tms_stime as i64)),
        ("cutime", Value::Int(t.tms_cutime as i64)),
        ("cstime", Value::Int(t.tms_cstime as i64)),
    ]))
}

fn fn_ctermid(host: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    let mut buf = [0 as libc::c_char; 1024];
    extern "C" {
        fn ctermid(s: *mut libc::c_char) -> *mut libc::c_char;
    }
    let p = unsafe { ctermid(buf.as_mut_ptr()) };
    if p.is_null() {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    let s = unsafe { CStr::from_ptr(buf.as_ptr()) };
    Ok(Value::str(s.to_bytes().to_vec()))
}

fn fn_sysconf(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let id = zpp_long(host, args, 0, "posix_sysconf", "conf_id")?;
    Ok(Value::Int(
        unsafe { libc::sysconf(id as libc::c_int) } as i64
    ))
}

fn fn_kill(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let pid = zpp_long(host, args, 0, "posix_kill", "process_id")?;
    let sig = zpp_long(host, args, 1, "posix_kill", "signal")?;
    check_pid(pid, 1, "posix_kill", "process_id", i32::MIN as i64)?;
    if unsafe { libc::kill(pid as libc::pid_t, sig as i32) } < 0 {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

/// php_posix_stream_get_fd: the descriptor of a stream resource; a warning
/// and `None` for a stream that has none.
fn stream_fd(host: &mut dyn Host, fname: &str, v: &Value) -> Result<Option<i64>, Thrown> {
    if host.stream_kind(v).is_none() {
        return Err(Thrown::type_error(format!(
            "{fname}(): supplied resource is not a valid stream resource"
        )));
    }
    if let Some((fd, _)) = host.stream_select_fd(v) {
        return Ok(Some(fd as i64));
    }
    if let Some(m) = host.stream_meta(v) {
        let msg = format!("Could not use stream of type '{}'", m.stream_type);
        crate::warn(host, fname, &msg)?;
    }
    Ok(None)
}

/// `zend_parse_arg_long` on an int|resource argument: `None` is its
/// failure, which the callers report themselves.
fn fd_long(host: &mut dyn Host, fname: &str, v: &Value) -> Result<Option<i64>, Thrown> {
    match long_value(host, v, 1, fname, "file_descriptor", "int|resource") {
        Ok(n) => Ok(Some(n)),
        Err(Thrown::Error { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The warning for an argument that is neither an int nor a resource.
fn warn_fd_type(host: &mut dyn Host, fname: &str, v: &Value) -> Result<(), Thrown> {
    let msg = format!(
        "Argument #1 ($file_descriptor) must be of type int|resource, {} given",
        zval_value_name(host, v)
    );
    crate::warn(host, fname, &msg)
}

/// "A valid file descriptor must fit in an int and be positive."
fn valid_fd(host: &mut dyn Host, fname: &str, fd: i64) -> Result<bool, Thrown> {
    if (0..=i32::MAX as i64).contains(&fd) {
        return Ok(true);
    }
    let msg = format!(
        "Argument #1 ($file_descriptor) must be between 0 and {}",
        i32::MAX
    );
    // The error is set even when the warning's handler throws.
    let warned = crate::warn(host, fname, &msg);
    set_last_error(host, libc::EBADF);
    warned.map(|()| false)
}

fn fn_isatty(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const F: &str = "posix_isatty";
    let v = deref(&args[0]);
    let fd = if matches!(v, Value::Resource(_)) {
        stream_fd(host, F, &v)?
    } else {
        let fd = fd_long(host, F, &v)?;
        if fd.is_none() {
            warn_fd_type(host, F, &v)?;
        }
        fd
    };
    let Some(fd) = fd else {
        return Ok(Value::Bool(false));
    };
    if !valid_fd(host, F, fd)? {
        return Ok(Value::Bool(false));
    }
    if unsafe { libc::isatty(fd as i32) } == 1 {
        Ok(Value::Bool(true))
    } else {
        set_last_error(host, errno());
        Ok(Value::Bool(false))
    }
}

fn fn_ttyname(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const F: &str = "posix_ttyname";
    let v = deref(&args[0]);
    let fd = if matches!(v, Value::Resource(_)) {
        match stream_fd(host, F, &v)? {
            Some(fd) => fd,
            None => return Ok(Value::Bool(false)),
        }
    } else {
        let fd = match fd_long(host, F, &v)? {
            Some(fd) => fd,
            // php warns, then falls back to zval_get_long().
            None => {
                warn_fd_type(host, F, &v)?;
                zval_get_long(host, &v)?
            }
        };
        if !valid_fd(host, F, fd)? {
            return Ok(Value::Bool(false));
        }
        fd
    };
    let mut buf = vec![0 as libc::c_char; 256];
    let r = unsafe { libc::ttyname_r(fd as i32, buf.as_mut_ptr(), buf.len()) };
    if r != 0 {
        // (ttyname()'s errno; macOS returns ENOTTY where that is another)
        let e = errno();
        set_last_error(host, e);
        return Ok(Value::Bool(false));
    }
    Ok(Value::str(unsafe { cbytes(buf.as_ptr()) }))
}

fn fn_getpwuid(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let uid = zpp_long(host, args, 0, "posix_getpwuid", "user_id")?;
    match getpwuid(uid as libc::uid_t) {
        Some(p) => Ok(passwd_array(p)),
        None => {
            set_last_error(host, errno());
            Ok(Value::Bool(false))
        }
    }
}

fn fn_getpwnam(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let name = zpp_string(host, args, 0, "posix_getpwnam", "username")?;
    match getpwnam(&name) {
        Some(p) => Ok(passwd_array(p)),
        None => {
            set_last_error(host, errno());
            Ok(Value::Bool(false))
        }
    }
}

fn fn_getgrgid(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let gid = zpp_long(host, args, 0, "posix_getgrgid", "group_id")? as libc::gid_t;
    unsafe {
        let mut g: libc::group = std::mem::zeroed();
        let mut buf = vec![0 as libc::c_char; 65536];
        let mut res: *mut libc::group = std::ptr::null_mut();
        let r = libc::getgrgid_r(gid, &mut g, buf.as_mut_ptr(), buf.len(), &mut res);
        if r != 0 || res.is_null() {
            // (getgrgid() and getgrnam() report through errno)
            set_last_error(host, if r != 0 { r } else { errno() });
            return Ok(Value::Bool(false));
        }
        Ok(group_array(&g))
    }
}

fn fn_getgrnam(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let name = zpp_string(host, args, 0, "posix_getgrnam", "name")?;
    let Ok(c) = CString::new(name) else {
        return Ok(Value::Bool(false));
    };
    unsafe {
        let mut g: libc::group = std::mem::zeroed();
        let mut buf = vec![0 as libc::c_char; 65536];
        let mut res: *mut libc::group = std::ptr::null_mut();
        let r = libc::getgrnam_r(c.as_ptr(), &mut g, buf.as_mut_ptr(), buf.len(), &mut res);
        if r != 0 || res.is_null() {
            // (getgrgid() and getgrnam() report through errno)
            set_last_error(host, if r != 0 { r } else { errno() });
            return Ok(Value::Bool(false));
        }
        Ok(group_array(&g))
    }
}

fn fn_getgroups(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let mut gids = vec![0 as libc::gid_t; 1024];
    let n = unsafe { libc::getgroups(gids.len() as i32, gids.as_mut_ptr()) };
    if n < 0 {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    let mut a = PhpArray::new();
    for g in &gids[..n as usize] {
        a.push(Value::Int(*g as i64));
    }
    Ok(Value::Array(a))
}

fn fn_getlogin(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let p = unsafe { libc::getlogin() };
    if p.is_null() {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(Value::str(unsafe { cbytes(p) }))
}

fn fn_uname(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    unsafe {
        let mut u: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut u) < 0 {
            set_last_error(host, errno());
            return Ok(Value::Bool(false));
        }
        #[allow(unused_mut)]
        let mut pairs = vec![
            ("sysname", Value::str(cbytes(u.sysname.as_ptr()))),
            ("nodename", Value::str(cbytes(u.nodename.as_ptr()))),
            ("release", Value::str(cbytes(u.release.as_ptr()))),
            ("version", Value::str(cbytes(u.version.as_ptr()))),
            ("machine", Value::str(cbytes(u.machine.as_ptr()))),
        ];
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        pairs.push(("domainname", Value::str(cbytes(u.domainname.as_ptr()))));
        Ok(assoc(pairs))
    }
}

fn fn_getcwd(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    match crate::zend::virtual_cwd::current_dir() {
        Ok(p) => Ok(Value::str(p)),
        Err(e) => {
            set_last_error(host, e);
            Ok(Value::Bool(false))
        }
    }
}

fn fn_access(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    access(host, args, "posix_access", libc::access, |host| {
        set_last_error(host, libc::EIO);
        Ok(Value::Bool(false))
    })
}

/// `posix_eaccess($filename, $flags)`: with the effective ids (macOS has no
/// eaccess()).
#[cfg(target_os = "linux")]
fn fn_eaccess(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    extern "C" {
        fn eaccess(path: *const libc::c_char, mode: libc::c_int) -> libc::c_int;
    }
    // php blames a path it cannot expand on its being empty.
    access(host, args, "posix_eaccess", eaccess, |_| {
        Err(empty_filename("posix_eaccess"))
    })
}

fn empty_filename(f: &str) -> Thrown {
    value_error(f, 1, "filename", "must not be empty")
}

fn access(
    host: &mut dyn Host,
    args: &[Value],
    f: &str,
    call: unsafe extern "C" fn(*const libc::c_char, libc::c_int) -> libc::c_int,
    not_expanded: fn(&mut dyn Host) -> Result<Value, Thrown>,
) -> Result<Value, Thrown> {
    let path = zpp_string(host, args, 0, f, "filename")?;
    if path.contains(&0) {
        return Err(value_error(
            f,
            1,
            "filename",
            "must not contain any null bytes",
        ));
    }
    let mode = match args.get(1) {
        Some(_) => zpp_long(host, args, 1, f, "flags")?,
        None => 0,
    };
    if path.is_empty() {
        return Err(empty_filename(f));
    }
    let Ok(path) = crate::zend::virtual_cwd::expand_filepath_checked(&path) else {
        return not_expanded(host);
    };
    if !crate::main::fopen_wrappers::check(host, f, &path, false)? {
        set_last_error(host, libc::EPERM);
        return Ok(Value::Bool(false));
    }
    let Some(c) = crate::zend::virtual_cwd::c_path(&path) else {
        return Ok(Value::Bool(false));
    };
    if unsafe { call(c.as_ptr(), mode as i32) } != 0 {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

/// `posix_mkfifo($filename, $permissions)`.
fn fn_mkfifo(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = zpp_string(host, args, 0, "posix_mkfifo", "filename")?;
    if path.contains(&0) {
        return Err(Thrown::error(
            "ValueError",
            "posix_mkfifo(): Argument #1 ($filename) must not contain any null bytes",
        ));
    }
    let mode = zpp_long(host, args, 1, "posix_mkfifo", "permissions")?;
    if !crate::main::fopen_wrappers::check(host, "posix_mkfifo", &path, false)? {
        return Ok(Value::Bool(false));
    }
    let Some(c) = crate::zend::virtual_cwd::c_path(&path) else {
        return Ok(Value::Bool(false));
    };
    let r = crate::zend::virtual_cwd::library_created(&path, mode as u32, || unsafe {
        libc::mkfifo(c.as_ptr(), mode as libc::mode_t)
    });
    if r < 0 {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

/// `posix_mknod($filename, $flags, $major, $minor)`.
#[allow(clippy::unnecessary_cast)] // the mode constants' width varies
fn fn_mknod(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const F: &str = "posix_mknod";
    let path = crate::ext::standard::file::path_param(args, 0, F, "filename")?;
    let mode = zpp_long(host, args, 1, F, "flags")?;
    let major = match args.get(2) {
        Some(_) => zpp_long(host, args, 2, F, "major")?,
        None => 0,
    };
    let minor = match args.get(3) {
        Some(_) => zpp_long(host, args, 3, F, "minor")?,
        None => 0,
    };
    if !crate::main::fopen_wrappers::check(host, F, &path, false)? {
        return Ok(Value::Bool(false));
    }
    let mut dev = 0;
    if mode & libc::S_IFCHR as i64 != 0 || mode & libc::S_IFBLK as i64 != 0 {
        if major == 0 {
            return Err(Thrown::error(
                "ValueError",
                "posix_mknod(): Argument #3 ($major) cannot be 0 for the POSIX_S_IFCHR and POSIX_S_IFBLK modes",
            ));
        }
        dev = libc::makedev(major as _, minor as _);
    }
    let Some(c) = crate::zend::virtual_cwd::c_path(&path) else {
        return Ok(Value::Bool(false));
    };
    let r = crate::zend::virtual_cwd::library_created(&path, mode as u32, || unsafe {
        libc::mknod(c.as_ptr(), mode as libc::mode_t, dev)
    });
    if r < 0 {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

/// php's `limits[]`, in its order. (Its RLIMIT_OFILE is Linux's other name
/// for RLIMIT_NOFILE, with the same key.)
#[allow(clippy::unnecessary_cast)]
const LIMITS: &[(i32, &str)] = &[
    (libc::RLIMIT_CORE as i32, "core"),
    (libc::RLIMIT_DATA as i32, "data"),
    (libc::RLIMIT_STACK as i32, "stack"),
    (libc::RLIMIT_AS as i32, "totalmem"),
    (libc::RLIMIT_RSS as i32, "rss"),
    (libc::RLIMIT_NPROC as i32, "maxproc"),
    (libc::RLIMIT_MEMLOCK as i32, "memlock"),
    (libc::RLIMIT_CPU as i32, "cpu"),
    (libc::RLIMIT_FSIZE as i32, "filesize"),
    (libc::RLIMIT_NOFILE as i32, "openfiles"),
];

fn get_limit(host: &mut dyn Host, res: i32) -> Option<[Value; 2]> {
    let mut rl: libc::rlimit = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrlimit(res as _, &mut rl) } < 0 {
        set_last_error(host, errno());
        return None;
    }
    Some([rl.rlim_cur, rl.rlim_max].map(|l| {
        if l == libc::RLIM_INFINITY {
            Value::str("unlimited")
        } else {
            Value::Int(l as i64)
        }
    }))
}

/// `posix_getrlimit($resource)`: one limit, or all of them.
fn fn_getrlimit(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let mut a = PhpArray::new();
    if args
        .first()
        .is_some_and(|v| !matches!(deref(v), Value::Null))
    {
        let res = zpp_long(host, args, 0, "posix_getrlimit", "resource")?;
        let Some(lim) = get_limit(host, res as i32) else {
            return Ok(Value::Bool(false));
        };
        for l in lim {
            a.push(l);
        }
        return Ok(Value::Array(a));
    }
    for (res, name) in LIMITS {
        let Some(lim) = get_limit(host, *res) else {
            return Ok(Value::Bool(false));
        };
        for (kind, l) in ["soft", "hard"].into_iter().zip(lim) {
            a.insert(ArrayKey::from_bytes(format!("{kind} {name}").as_bytes()), l);
        }
    }
    Ok(Value::Array(a))
}

/// `posix_setrlimit($resource, $soft_limit, $hard_limit)`.
fn fn_setrlimit(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const F: &str = "posix_setrlimit";
    let res = zpp_long(host, args, 0, F, "resource")?;
    let cur = zpp_long(host, args, 1, F, "soft_limit")?;
    let max = zpp_long(host, args, 2, F, "hard_limit")?;
    let refuse = |what: String| {
        Err(Thrown::error(
            "ValueError",
            format!("{F}(): Argument {what}"),
        ))
    };
    if cur < -1 {
        return refuse("#2 ($soft_limit) must be greater or equal to -1".into());
    }
    if max < -1 {
        return refuse("#3 ($hard_limit) must be greater or equal to -1".into());
    }
    if max > -1 && cur > max {
        return refuse(format!("#2 ($soft_limit) must be lower or equal to {max}"));
    }
    let rl = libc::rlimit {
        rlim_cur: cur as libc::rlim_t,
        rlim_max: max as libc::rlim_t,
    };
    if unsafe { libc::setrlimit(res as _, &rl) } == -1 {
        set_last_error(host, errno());
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

/// `posix_initgroups($username, $group_id)`.
fn fn_initgroups(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let name = zpp_string(host, args, 0, "posix_initgroups", "username")?;
    let gid = zpp_long(host, args, 1, "posix_initgroups", "group_id")?;
    if name.is_empty() {
        return Ok(Value::Bool(false));
    }
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    let Ok(c) = CString::new(&name[..end]) else {
        return Ok(Value::Bool(false));
    };
    Ok(Value::Bool(
        unsafe { libc::initgroups(c.as_ptr(), gid as _) } == 0,
    ))
}

/// pathconf's -1 is a limit there is none of, unless errno says otherwise.
fn conf_result(host: &mut dyn Host, ret: i64) -> Value {
    if ret < 0 && errno() != 0 {
        set_last_error(host, errno());
        return Value::Bool(false);
    }
    Value::Int(ret)
}

/// `posix_pathconf($path, $name)`.
#[allow(clippy::unnecessary_cast)]
fn fn_pathconf(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = crate::ext::standard::file::path_param(args, 0, "posix_pathconf", "path")?;
    let name = zpp_long(host, args, 1, "posix_pathconf", "name")?;
    if path.is_empty() {
        return Err(Thrown::error(
            "ValueError",
            "posix_pathconf(): Argument #1 ($path) must not be empty",
        ));
    }
    if !crate::main::fopen_wrappers::check(host, "posix_pathconf", &path, true)? {
        let msg = format!("Invalid path supplied: {}", String::from_utf8_lossy(&path));
        crate::warn(host, "posix_pathconf", &msg)?;
        return Ok(Value::Bool(false));
    }
    let Some(c) = crate::zend::virtual_cwd::c_path(&path) else {
        return Ok(Value::Bool(false));
    };
    crate::ext::sockets::core::set_errno(0);
    let ret = unsafe { libc::pathconf(c.as_ptr(), name as libc::c_int) } as i64;
    Ok(conf_result(host, ret))
}

/// `posix_fpathconf($file_descriptor, $name)`.
#[allow(clippy::unnecessary_cast)]
fn fn_fpathconf(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const F: &str = "posix_fpathconf";
    let name = zpp_long(host, args, 1, F, "name")?;
    let v = deref(&args[0]);
    let fd = if matches!(v, Value::Resource(_)) {
        match stream_fd(host, F, &v)? {
            Some(fd) => fd,
            None => return Ok(Value::Bool(false)),
        }
    } else {
        match fd_long(host, F, &v)? {
            Some(n) => n,
            None => {
                return Err(Thrown::type_error(format!(
                    "{F}(): Argument #1 ($file_descriptor) must be of type int|resource, {} given",
                    crate::zend::zpp::zval_value_name(host, &v)
                )))
            }
        }
    };
    if !valid_fd(host, F, fd)? {
        return Ok(Value::Bool(false));
    }
    crate::ext::sockets::core::set_errno(0);
    let ret = unsafe { libc::fpathconf(fd as i32, name as libc::c_int) } as i64;
    Ok(conf_result(host, ret))
}

fn fn_get_last_error(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(last_error(host) as i64))
}

fn fn_strerror(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let e = zpp_long(host, args, 0, "posix_strerror", "error_code")? as i32;
    let s = unsafe { cbytes(libc::strerror(e)) };
    Ok(Value::str(s))
}

/// The posix constants (`POSIX_RLIMIT_*` for getrlimit, `POSIX_SC_*` / `POSIX_PC_*` for sysconf and pathconf).
#[allow(clippy::unnecessary_cast)]
pub fn constants() -> Vec<(&'static str, Value)> {
    let mut v = vec![
        ("POSIX_F_OK", libc::F_OK as i64),
        ("POSIX_X_OK", libc::X_OK as i64),
        ("POSIX_W_OK", libc::W_OK as i64),
        ("POSIX_R_OK", libc::R_OK as i64),
        ("POSIX_S_IFREG", libc::S_IFREG as i64),
        ("POSIX_S_IFCHR", libc::S_IFCHR as i64),
        ("POSIX_S_IFBLK", libc::S_IFBLK as i64),
        ("POSIX_S_IFIFO", libc::S_IFIFO as i64),
        ("POSIX_S_IFSOCK", libc::S_IFSOCK as i64),
    ];
    // The stub's order, with what the platform defines.
    v.push(("POSIX_RLIMIT_AS", libc::RLIMIT_AS as i64));
    v.push(("POSIX_RLIMIT_CORE", libc::RLIMIT_CORE as i64));
    v.push(("POSIX_RLIMIT_CPU", libc::RLIMIT_CPU as i64));
    v.push(("POSIX_RLIMIT_DATA", libc::RLIMIT_DATA as i64));
    v.push(("POSIX_RLIMIT_FSIZE", libc::RLIMIT_FSIZE as i64));
    #[cfg(target_os = "linux")]
    v.push(("POSIX_RLIMIT_LOCKS", libc::RLIMIT_LOCKS as i64));
    v.push(("POSIX_RLIMIT_MEMLOCK", libc::RLIMIT_MEMLOCK as i64));
    #[cfg(target_os = "linux")]
    v.push(("POSIX_RLIMIT_MSGQUEUE", libc::RLIMIT_MSGQUEUE as i64));
    #[cfg(target_os = "linux")]
    v.push(("POSIX_RLIMIT_NICE", libc::RLIMIT_NICE as i64));
    v.push(("POSIX_RLIMIT_NOFILE", libc::RLIMIT_NOFILE as i64));
    v.push(("POSIX_RLIMIT_NPROC", libc::RLIMIT_NPROC as i64));
    v.push(("POSIX_RLIMIT_RSS", libc::RLIMIT_RSS as i64));
    #[cfg(target_os = "linux")]
    v.push(("POSIX_RLIMIT_RTPRIO", libc::RLIMIT_RTPRIO as i64));
    #[cfg(target_os = "linux")]
    v.push(("POSIX_RLIMIT_RTTIME", libc::RLIMIT_RTTIME as i64));
    #[cfg(target_os = "linux")]
    v.push(("POSIX_RLIMIT_SIGPENDING", libc::RLIMIT_SIGPENDING as i64));
    v.push(("POSIX_RLIMIT_STACK", libc::RLIMIT_STACK as i64));
    v.push(("POSIX_RLIMIT_INFINITY", libc::RLIM_INFINITY as i64));
    v.push(("POSIX_SC_ARG_MAX", libc::_SC_ARG_MAX as i64));
    v.push(("POSIX_SC_CHILD_MAX", libc::_SC_CHILD_MAX as i64));
    v.push(("POSIX_SC_CLK_TCK", libc::_SC_CLK_TCK as i64));
    v.push(("POSIX_SC_PAGESIZE", libc::_SC_PAGESIZE as i64));
    v.push((
        "POSIX_SC_NPROCESSORS_CONF",
        libc::_SC_NPROCESSORS_CONF as i64,
    ));
    v.push((
        "POSIX_SC_NPROCESSORS_ONLN",
        libc::_SC_NPROCESSORS_ONLN as i64,
    ));
    v.push(("POSIX_PC_LINK_MAX", libc::_PC_LINK_MAX as i64));
    v.push(("POSIX_PC_MAX_CANON", libc::_PC_MAX_CANON as i64));
    v.push(("POSIX_PC_MAX_INPUT", libc::_PC_MAX_INPUT as i64));
    v.push(("POSIX_PC_NAME_MAX", libc::_PC_NAME_MAX as i64));
    v.push(("POSIX_PC_PATH_MAX", libc::_PC_PATH_MAX as i64));
    v.push(("POSIX_PC_PIPE_BUF", libc::_PC_PIPE_BUF as i64));
    v.push((
        "POSIX_PC_CHOWN_RESTRICTED",
        libc::_PC_CHOWN_RESTRICTED as i64,
    ));
    v.push(("POSIX_PC_NO_TRUNC", libc::_PC_NO_TRUNC as i64));
    v.push(("POSIX_PC_ALLOC_SIZE_MIN", libc::_PC_ALLOC_SIZE_MIN as i64));
    v.push(("POSIX_PC_SYMLINK_MAX", libc::_PC_SYMLINK_MAX as i64));
    v.push(("POSIX_SC_OPEN_MAX", libc::_SC_OPEN_MAX as i64));
    v.into_iter().map(|(n, i)| (n, Value::Int(i))).collect()
}

// ---------------------------------------------------------------------------
// process environment helpers
// ---------------------------------------------------------------------------

/// The passwd entry for a uid: (name, passwd, uid, gid, gecos, dir, shell).
pub(crate) struct Passwd {
    pub name: Vec<u8>,
    pub passwd: Vec<u8>,
    pub uid: u32,
    pub gid: u32,
    pub gecos: Vec<u8>,
    pub dir: Vec<u8>,
    pub shell: Vec<u8>,
}

fn passwd_from(pw: &libc::passwd) -> Passwd {
    unsafe {
        Passwd {
            name: cbytes(pw.pw_name),
            passwd: cbytes(pw.pw_passwd),
            uid: pw.pw_uid,
            gid: pw.pw_gid,
            gecos: cbytes(pw.pw_gecos),
            dir: cbytes(pw.pw_dir),
            shell: cbytes(pw.pw_shell),
        }
    }
}

pub(crate) fn getpwuid(uid: u32) -> Option<Passwd> {
    unsafe {
        let mut pw: libc::passwd = std::mem::zeroed();
        let mut buf = vec![0 as libc::c_char; 16384];
        let mut res: *mut libc::passwd = std::ptr::null_mut();
        let r = libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr(), buf.len(), &mut res);
        (r == 0 && !res.is_null()).then(|| passwd_from(&pw))
    }
}

pub(crate) fn getpwnam(name: &[u8]) -> Option<Passwd> {
    let c = CString::new(name.to_vec()).ok()?;
    unsafe {
        let mut pw: libc::passwd = std::mem::zeroed();
        let mut buf = vec![0 as libc::c_char; 16384];
        let mut res: *mut libc::passwd = std::ptr::null_mut();
        let r = libc::getpwnam_r(c.as_ptr(), &mut pw, buf.as_mut_ptr(), buf.len(), &mut res);
        (r == 0 && !res.is_null()).then(|| passwd_from(&pw))
    }
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("posix_getpid", fn_getpid),
            ("posix_getppid", fn_getppid),
            ("posix_getuid", fn_getuid),
            ("posix_geteuid", fn_geteuid),
            ("posix_getgid", fn_getgid),
            ("posix_getegid", fn_getegid),
            ("posix_getpgrp", fn_getpgrp),
            ("posix_getsid", fn_getsid),
            ("posix_getpgid", fn_getpgid),
            ("posix_kill", fn_kill),
            ("posix_setuid", fn_setuid),
            ("posix_setgid", fn_setgid),
            ("posix_seteuid", fn_seteuid),
            ("posix_setegid", fn_setegid),
            ("posix_setsid", fn_setsid),
            ("posix_setpgid", fn_setpgid),
            ("posix_times", fn_times),
            ("posix_ctermid", fn_ctermid),
            ("posix_sysconf", fn_sysconf),
            ("posix_isatty", fn_isatty),
            ("posix_ttyname", fn_ttyname),
            ("posix_getpwuid", fn_getpwuid),
            ("posix_getpwnam", fn_getpwnam),
            ("posix_getgrgid", fn_getgrgid),
            ("posix_getgrnam", fn_getgrnam),
            ("posix_getgroups", fn_getgroups),
            ("posix_getlogin", fn_getlogin),
            ("posix_uname", fn_uname),
            ("posix_getcwd", fn_getcwd),
            ("posix_access", fn_access),
            #[cfg(target_os = "linux")]
            ("posix_eaccess", fn_eaccess),
            ("posix_mkfifo", fn_mkfifo),
            ("posix_mknod", fn_mknod),
            ("posix_getrlimit", fn_getrlimit),
            ("posix_setrlimit", fn_setrlimit),
            ("posix_initgroups", fn_initgroups),
            ("posix_pathconf", fn_pathconf),
            ("posix_fpathconf", fn_fpathconf),
            ("posix_get_last_error", fn_get_last_error),
            ("posix_errno", fn_get_last_error),
            ("posix_strerror", fn_strerror),
        ],
    );
}
