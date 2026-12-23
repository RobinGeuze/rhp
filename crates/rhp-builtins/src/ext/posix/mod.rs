//! The `posix` extension (php-src `ext/posix/posix.c`): process ids, user and
//! group database lookups, the id setters, `posix_kill`, `posix_isatty`,
//! `posix_uname`, `posix_times`, `posix_sysconf`, and the
//! `posix_get_last_error`/`posix_strerror` error channel — thin wrappers over
//! the real libc calls.

use std::ffi::{CStr, CString};

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, Value};

use crate::main::streams::errno;
use crate::zend::zpp::{zpp_long, zpp_string};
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

/// The fd named by an int or a stream resource argument.
fn fd_of(host: &mut dyn Host, v: &Value) -> Option<i64> {
    match v {
        Value::Resource(_) => host.stream_select_fd(v).map(|(fd, _)| fd as i64),
        Value::Int(n) => Some(*n),
        Value::Bool(b) => Some(*b as i64),
        Value::Float(f) => Some(*f as i64),
        Value::Str(s) => conv::numeric_string(s.as_bytes()).map(|n| conv::to_int(&n.to_value())),
        _ => None,
    }
}

/// php_posix_stream_get_fd's refusal of a stream that has no descriptor.
fn uncastable(host: &mut dyn Host, fname: &str, v: &Value) -> Result<(), Thrown> {
    if let Some(m) = host.stream_meta(v) {
        let msg = format!("Could not use stream of type '{}'", m.stream_type);
        crate::warn(host, fname, &msg)?;
    }
    Ok(())
}

fn fn_isatty(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let v = deref(&args[0]);
    let Some(fd) = fd_of(host, &v) else {
        if matches!(v, Value::Resource(_)) {
            uncastable(host, "posix_isatty", &v)?;
        }
        return Ok(Value::Bool(false));
    };
    if fd < 0 || fd > i32::MAX as i64 {
        set_last_error(host, libc::EBADF);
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
    let v = deref(&args[0]);
    let fd = match (&v, fd_of(host, &v)) {
        (_, Some(fd)) => fd,
        (Value::Resource(_), None) => {
            uncastable(host, "posix_ttyname", &v)?;
            return Ok(Value::Bool(false));
        }
        // php warns, then falls back to zval_get_long().
        (_, None) => conv::to_int(&v),
    };
    if !matches!(v, Value::Resource(_)) && (fd < 0 || fd > i32::MAX as i64) {
        set_last_error(host, libc::EBADF);
        return Ok(Value::Bool(false));
    }
    let mut buf = vec![0 as libc::c_char; 256];
    let r = unsafe { libc::ttyname_r(fd as i32, buf.as_mut_ptr(), buf.len()) };
    if r != 0 {
        set_last_error(host, r);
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
            set_last_error(host, r);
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
            set_last_error(host, r);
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
    let path = zpp_string(host, args, 0, "posix_access", "filename")?;
    if path.contains(&0) {
        return Err(Thrown::error(
            "ValueError",
            "posix_access(): Argument #1 ($filename) must not contain any null bytes",
        ));
    }
    let mode = match args.get(1) {
        Some(_) => zpp_long(host, args, 1, "posix_access", "flags")?,
        None => 0,
    };
    if path.is_empty() {
        return Err(Thrown::error(
            "ValueError",
            "posix_access(): Argument #1 ($filename) must not be empty",
        ));
    }
    let Some(c) = crate::zend::virtual_cwd::c_path(&path) else {
        return Ok(Value::Bool(false));
    };
    if unsafe { libc::access(c.as_ptr(), mode as i32) } != 0 {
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

fn fn_get_last_error(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(last_error(host) as i64))
}

fn fn_strerror(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let e = zpp_long(host, args, 0, "posix_strerror", "error_code")? as i32;
    let s = unsafe { cbytes(libc::strerror(e)) };
    Ok(Value::str(s))
}

/// The posix constants (`POSIX_RLIMIT_*` for getrlimit, which rhp lacks,
/// `POSIX_SC_*` / `POSIX_PC_*` for sysconf and pathconf).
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
            ("posix_mkfifo", fn_mkfifo),
            ("posix_get_last_error", fn_get_last_error),
            ("posix_errno", fn_get_last_error),
            ("posix_strerror", fn_strerror),
        ],
    );
}
