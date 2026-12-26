//! The part of pcntl.c that Linux has and macOS has not. pcntl_setns() is
//! not here: its stub asks for HAVE_PIDFD_OPEN, which php's configure never
//! defines.

use std::mem::{size_of, zeroed};

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, PhpArray, Value};

use super::{set_last_error, siginfo_value, user_signals, write_ref};
use crate::main::streams::{errno, strerror};
use crate::zend::zpp::{array_param, value_error, zpp_long, zval_value_name};
use crate::{Host, NativeFn, Thrown};

pub(super) const FUNCTIONS: &[(&str, NativeFn)] = &[
    ("pcntl_sigwaitinfo", fn_sigwaitinfo),
    ("pcntl_sigtimedwait", fn_sigtimedwait),
    ("pcntl_unshare", fn_unshare),
    ("pcntl_getcpuaffinity", fn_getcpuaffinity),
    ("pcntl_setcpuaffinity", fn_setcpuaffinity),
    ("pcntl_getcpu", fn_getcpu),
];

/// The `si_code`s (asm-generic/siginfo.h; the libc crate has not all of
/// them) and unshare()'s flags.
pub(super) const CONSTANTS: &[(&str, i32)] = &[
    ("SI_USER", 0),
    ("SI_KERNEL", 0x80),
    ("SI_QUEUE", -1),
    ("SI_TIMER", -2),
    ("SI_MESGQ", -3),
    ("SI_ASYNCIO", -4),
    ("SI_SIGIO", -5),
    ("SI_TKILL", -6),
    ("CLD_EXITED", 1),
    ("CLD_KILLED", 2),
    ("CLD_DUMPED", 3),
    ("CLD_TRAPPED", 4),
    ("CLD_STOPPED", 5),
    ("CLD_CONTINUED", 6),
    ("TRAP_BRKPT", 1),
    ("TRAP_TRACE", 2),
    ("POLL_IN", 1),
    ("POLL_OUT", 2),
    ("POLL_MSG", 3),
    ("POLL_ERR", 4),
    ("POLL_PRI", 5),
    ("POLL_HUP", 6),
    ("ILL_ILLOPC", 1),
    ("ILL_ILLOPN", 2),
    ("ILL_ILLADR", 3),
    ("ILL_ILLTRP", 4),
    ("ILL_PRVOPC", 5),
    ("ILL_PRVREG", 6),
    ("ILL_COPROC", 7),
    ("ILL_BADSTK", 8),
    ("FPE_INTDIV", 1),
    ("FPE_INTOVF", 2),
    ("FPE_FLTDIV", 3),
    ("FPE_FLTOVF", 4),
    ("FPE_FLTUND", 5),
    ("FPE_FLTRES", 6),
    ("FPE_FLTINV", 7),
    ("FPE_FLTSUB", 8),
    ("SEGV_MAPERR", 1),
    ("SEGV_ACCERR", 2),
    ("BUS_ADRALN", 1),
    ("BUS_ADRERR", 2),
    ("BUS_OBJERR", 3),
    ("CLONE_NEWNS", libc::CLONE_NEWNS),
    ("CLONE_NEWIPC", libc::CLONE_NEWIPC),
    ("CLONE_NEWUTS", libc::CLONE_NEWUTS),
    ("CLONE_NEWNET", libc::CLONE_NEWNET),
    ("CLONE_NEWPID", libc::CLONE_NEWPID),
    ("CLONE_NEWUSER", libc::CLONE_NEWUSER),
    ("CLONE_NEWCGROUP", libc::CLONE_NEWCGROUP),
];

/// `PCNTL_G(last_error) = errno`, a warning and false.
fn failed(host: &mut dyn Host, f: &str, e: i32, msg: &str) -> Result<Value, Thrown> {
    set_last_error(host, e);
    crate::warn(host, f, msg)?;
    Ok(Value::Bool(false))
}

/// `pcntl_sigwaitinfo($signals, &$info)`.
fn fn_sigwaitinfo(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "pcntl_sigwaitinfo";
    let signals = array_param(host, args, 0, f)?;
    let set = user_signals(host, f, 1, &signals, false)?;
    let mut info: libc::siginfo_t = unsafe { zeroed() };
    let signo = unsafe { libc::sigwaitinfo(&set, &mut info) };
    if signo == -1 {
        let e = errno();
        return failed(host, f, e, &strerror(e));
    }
    if let Some(arg) = args.get(1) {
        write_ref(Some(arg), siginfo_value(signo, &info));
    }
    Ok(Value::Int(i64::from(signo)))
}

/// `pcntl_sigtimedwait($signals, &$info, $seconds, $nanoseconds)`.
fn fn_sigtimedwait(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "pcntl_sigtimedwait";
    let signals = array_param(host, args, 0, f)?;
    let sec = match args.get(2) {
        Some(_) => zpp_long(host, args, 2, f, "seconds")?,
        None => 0,
    };
    let nsec = match args.get(3) {
        Some(_) => zpp_long(host, args, 3, f, "nanoseconds")?,
        None => 0,
    };
    let set = user_signals(host, f, 1, &signals, false)?;
    if sec < 0 {
        let msg = "must be greater than or equal to 0";
        return Err(value_error(f, 3, "seconds", msg));
    }
    if !(0..1_000_000_000).contains(&nsec) {
        return Err(value_error(
            f,
            4,
            "nanoseconds",
            "must be between 0 and 1e9",
        ));
    }
    if sec == 0 && nsec == 0 {
        return Err(Thrown::error(
            "ValueError",
            "pcntl_sigtimedwait(): At least one of argument #3 ($seconds) or argument #4 ($nanoseconds) must be greater than 0",
        ));
    }
    let mut timeout: libc::timespec = unsafe { zeroed() };
    timeout.tv_sec = sec as _;
    timeout.tv_nsec = nsec as _;
    let mut info: libc::siginfo_t = unsafe { zeroed() };
    let signo = unsafe { libc::sigtimedwait(&set, &mut info, &timeout) };
    if signo == -1 {
        let e = errno();
        if e == libc::EAGAIN {
            return Ok(Value::Bool(false));
        }
        return failed(host, f, e, &strerror(e));
    }
    if let Some(arg) = args.get(1) {
        write_ref(Some(arg), siginfo_value(signo, &info));
    }
    Ok(Value::Int(i64::from(signo)))
}

/// `pcntl_unshare($flags)`.
fn fn_unshare(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "pcntl_unshare";
    let flags = zpp_long(host, args, 0, f, "flags")?;
    if unsafe { libc::unshare(flags as libc::c_int) } != -1 {
        return Ok(Value::Bool(true));
    }
    let e = errno();
    let msg = match e {
        libc::EINVAL => {
            set_last_error(host, e);
            return Err(value_error(
                f,
                1,
                "flags",
                "must be a combination of CLONE_* flags, or at least one flag is unsupported by the kernel",
            ));
        }
        libc::ENOMEM => format!("Error {e}: Insufficient memory for unshare"),
        libc::EPERM => format!("Error {e}: No privilege to use these flags"),
        libc::ENOSPC => format!(
            "Error {e}: Reached the maximum nesting limit for one of the specified namespaces"
        ),
        libc::EUSERS => {
            format!("Error {e}: Reached the maximum nesting limit for the user namespace")
        }
        _ => format!("Unknown error {e} has occurred"),
    };
    failed(host, f, e, &msg)
}

/// `$process_id`; null is 0, the calling process.
fn process_id(host: &mut dyn Host, args: &[Value], f: &str) -> Result<i64, Thrown> {
    match args.first().map(deref) {
        None | Some(Value::Null) => Ok(0),
        _ => zpp_long(host, args, 0, f, "process_id"),
    }
}

/// The errors both affinity functions have, except EINVAL.
fn affinity_error(host: &mut dyn Host, f: &str, e: i32, pid: i64) -> Result<Value, Thrown> {
    match e {
        libc::ESRCH => {
            set_last_error(host, e);
            let msg = format!("invalid process ({pid})");
            Err(value_error(f, 1, "process_id", &msg))
        }
        libc::EPERM => {
            let msg = "Calling process not having the proper privileges";
            failed(host, f, e, msg)
        }
        _ => failed(host, f, e, &format!("Error {e}")),
    }
}

fn max_cpus() -> i64 {
    unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) as i64 }
}

/// `pcntl_getcpuaffinity($process_id)`.
fn fn_getcpuaffinity(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "pcntl_getcpuaffinity";
    let pid = process_id(host, args, f)?;
    let mut mask: libc::cpu_set_t = unsafe { zeroed() };
    let size = size_of::<libc::cpu_set_t>();
    if unsafe { libc::sched_getaffinity(pid as libc::pid_t, size, &mut mask) } != 0 {
        let e = errno();
        if e == libc::EINVAL {
            set_last_error(host, e);
            let msg = "invalid cpu affinity mask size";
            return Err(Thrown::error("ValueError", msg));
        }
        return affinity_error(host, f, e, pid);
    }
    let mut cpus = PhpArray::new();
    // CPU_ISSET says no beyond the set; the libc crate's would panic.
    for cpu in 0..max_cpus().min(i64::from(libc::CPU_SETSIZE)) {
        if unsafe { libc::CPU_ISSET(cpu as usize, &mask) } {
            cpus.push(Value::Int(cpu));
        }
    }
    Ok(Value::Array(cpus))
}

/// `pcntl_setcpuaffinity($process_id, $cpu_ids)`.
fn fn_setcpuaffinity(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "pcntl_setcpuaffinity";
    let bad = |msg: &str| value_error(f, 2, "cpu_ids", msg);
    let pid = process_id(host, args, f)?;
    let ids = match args.get(1) {
        Some(_) => array_param(host, args, 1, f)?,
        None => PhpArray::new(),
    };
    if ids.is_empty() {
        return Err(bad("must not be empty"));
    }
    let max = max_cpus();
    let mut mask: libc::cpu_set_t = unsafe { zeroed() };
    for id in ids.values() {
        let cpu = match deref(id) {
            Value::Int(n) => n,
            Value::Str(s) => match ArrayKey::from_bytes(s.as_bytes()) {
                ArrayKey::Int(n) => n,
                ArrayKey::Str(_) => {
                    let id = String::from_utf8_lossy(s.as_bytes());
                    return Err(bad(&format!("cpu id invalid value ({id})")));
                }
            },
            v => {
                return Err(Thrown::type_error(format!(
                    "{f}(): Argument #2 ($cpu_ids) value must be of type int|string, {} given",
                    zval_value_name(host, &v)
                )))
            }
        };
        if cpu < 0 || cpu >= max {
            let last = max - 1;
            return Err(bad(&format!("cpu id must be between 0 and {last} ({cpu})")));
        }
        if cpu < i64::from(libc::CPU_SETSIZE) {
            unsafe { libc::CPU_SET(cpu as usize, &mut mask) };
        }
    }
    let size = size_of::<libc::cpu_set_t>();
    if unsafe { libc::sched_setaffinity(pid as libc::pid_t, size, &mask) } != 0 {
        let e = errno();
        if e == libc::EINVAL {
            set_last_error(host, e);
            return Err(bad("invalid cpu affinity mask size or unmapped cpu id(s)"));
        }
        return affinity_error(host, f, e, pid);
    }
    Ok(Value::Bool(true))
}

/// `pcntl_getcpu()`.
fn fn_getcpu(_: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(i64::from(unsafe { libc::sched_getcpu() })))
}
