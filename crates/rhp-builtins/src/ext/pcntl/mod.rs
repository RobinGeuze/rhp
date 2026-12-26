//! The `pcntl` extension (php-src `ext/pcntl/pcntl.c`), signal-handling part:
//! `pcntl_signal` / `pcntl_signal_get_handler` / `pcntl_async_signals` /
//! `pcntl_signal_dispatch`, the `pcntl_w*` wait-status decoders, and the
//! `SIG*` / `W*` constants (with the host platform's numbers).
//!
//! Handlers are recorded per run exactly as php's signal table does. `SIG_DFL`
//! and `SIG_IGN` are installed for real. A PHP callable gets a real
//! `sigaction` handler (`SA_SIGINFO`, all signals masked, `SA_RESTART` unless
//! asked otherwise) that only queues the signal in a lock-free ring; the queued
//! signals are delivered to the PHP callbacks by [`dispatch`] — from
//! `pcntl_signal_dispatch()`, or, with `pcntl_async_signals(true)`, from the
//! VM's interrupt check ([`interrupt_pending`]) between instructions, as php's
//! `zend_interrupt_function` does.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicUsize, Ordering};

use rhp_values::ops::deref;
use rhp_values::{conv, Value};

#[cfg(target_os = "linux")]
mod linux;

use crate::zend::zpp::{try_get_long, value_error, zpp_long, zval_value_name};
use crate::{Host, Thrown};

#[derive(Default)]
struct PcntlState {
    async_signals: bool,
    handlers: HashMap<i64, Value>,
    last_error: i32,
    /// Signals taken off the ring but not yet handed to their callback (a
    /// handler threw; php puts the rest back on the queue).
    backlog: VecDeque<SigInfo>,
    /// php's `processing_signal_queue`: no re-entrant dispatch.
    processing: bool,
}

// ---------------------------------------------------------------------------
// Signal queue (written from the async signal handler)
// ---------------------------------------------------------------------------

/// The `siginfo_t` fields php copies into the handler's `$siginfo` array.
#[derive(Clone, Copy, Default)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct SigInfo {
    signo: i32,
    errno: i32,
    code: i32,
    pid: i64,
    uid: i64,
    status: i64,
    addr: i64,
    band: i64,
    utime: i64,
    stime: i64,
}

struct Slot {
    signo: AtomicI32,
    errno: AtomicI32,
    code: AtomicI32,
    pid: AtomicI64,
    uid: AtomicI64,
    status: AtomicI64,
    addr: AtomicI64,
    band: AtomicI64,
    utime: AtomicI64,
    stime: AtomicI64,
}

#[allow(clippy::declare_interior_mutable_const)]
const EMPTY_SLOT: Slot = Slot {
    signo: AtomicI32::new(0),
    errno: AtomicI32::new(0),
    code: AtomicI32::new(0),
    pid: AtomicI64::new(0),
    uid: AtomicI64::new(0),
    status: AtomicI64::new(0),
    addr: AtomicI64::new(0),
    band: AtomicI64::new(0),
    utime: AtomicI64::new(0),
    stime: AtomicI64::new(0),
};

/// Ring capacity (php pre-allocates `num_signals` records and drops signals
/// beyond them).
const QCAP: usize = 128;
static QUEUE: [Slot; QCAP] = [EMPTY_SLOT; QCAP];
/// Ring read/write cursors (monotonic; slot = cursor % QCAP).
static QHEAD: AtomicUsize = AtomicUsize::new(0);
static QTAIL: AtomicUsize = AtomicUsize::new(0);
/// php's `PCNTL_G(pending_signals)`.
static PENDING: AtomicBool = AtomicBool::new(false);
/// Mirror of `PCNTL_G(async_signals)` readable from the signal handler.
static ASYNC: AtomicBool = AtomicBool::new(false);
/// php's `EG(vm_interrupt)`: set by the handler when async signals are on.
static INTERRUPT: AtomicBool = AtomicBool::new(false);

/// Is a signal waiting for asynchronous dispatch, or did the execution
/// time run out? (The VM polls this between instructions; a relaxed load.)
#[inline]
pub fn interrupt_pending() -> bool {
    INTERRUPT.load(Ordering::Relaxed)
}

/// The process-wide interrupt flag (the command-line SAPIs' engines poll
/// it: zend/timeout.rs's `interrupt_flag`).
pub(crate) fn process_interrupt() -> &'static AtomicBool {
    &INTERRUPT
}

/// Ask the VM to stop at the next instruction (`EG(vm_interrupt) = 1`);
/// async-signal-safe.
pub(crate) fn raise_interrupt() {
    INTERRUPT.store(true, Ordering::Relaxed);
}

/// (pid, uid, status, addr, band, utime, stime) of a `siginfo_t`. For SIGPOLL
/// the utime slot carries `si_fd` instead.
#[cfg(target_os = "linux")]
#[allow(clippy::unnecessary_cast)] // libc's field types vary by target arch
unsafe fn siginfo_fields(info: &libc::siginfo_t) -> [i64; 7] {
    if info.si_signo == libc::SIGPOLL {
        return [0, 0, 0, 0, info.si_band() as i64, info.si_fd() as i64, 0];
    }
    [
        info.si_pid() as i64,
        info.si_uid() as i64,
        info.si_status() as i64,
        info.si_addr() as i64,
        0,
        info.si_utime() as i64,
        info.si_stime() as i64,
    ]
}

#[cfg(not(target_os = "linux"))]
unsafe fn siginfo_fields(info: &libc::siginfo_t) -> [i64; 7] {
    [
        info.si_pid as i64,
        info.si_uid as i64,
        info.si_status as i64,
        info.si_addr as i64,
        0,
        0,
        0,
    ]
}

/// php's `pcntl_signal_handler`: record the signal (async-signal-safe: atomics
/// only) and request a VM interrupt when async signals are enabled.
extern "C" fn signal_handler(signo: i32, info: *mut libc::siginfo_t, _ctx: *mut libc::c_void) {
    let tail = QTAIL.load(Ordering::Acquire);
    if tail.wrapping_sub(QHEAD.load(Ordering::Acquire)) >= QCAP {
        // "too many signals for us to track, so we'll forget about this one"
        return;
    }
    let slot = &QUEUE[tail % QCAP];
    slot.signo.store(signo, Ordering::Relaxed);
    let (errno, code, fields) = if info.is_null() {
        (0, 0, [0; 7])
    } else {
        let info = unsafe { &*info };
        (info.si_errno, info.si_code, unsafe { siginfo_fields(info) })
    };
    slot.errno.store(errno, Ordering::Relaxed);
    slot.code.store(code, Ordering::Relaxed);
    let dst = [
        &slot.pid,
        &slot.uid,
        &slot.status,
        &slot.addr,
        &slot.band,
        &slot.utime,
        &slot.stime,
    ];
    for (d, v) in dst.iter().zip(fields) {
        d.store(v, Ordering::Relaxed);
    }
    QTAIL.store(tail.wrapping_add(1), Ordering::Release);
    PENDING.store(true, Ordering::Release);
    if ASYNC.load(Ordering::Relaxed) {
        INTERRUPT.store(true, Ordering::Release);
    }
}

/// Move every queued signal from the ring into `out` (signals blocked).
fn drain_ring(out: &mut VecDeque<SigInfo>) {
    loop {
        let head = QHEAD.load(Ordering::Acquire);
        if head == QTAIL.load(Ordering::Acquire) {
            return;
        }
        let s = &QUEUE[head % QCAP];
        out.push_back(SigInfo {
            signo: s.signo.load(Ordering::Relaxed),
            errno: s.errno.load(Ordering::Relaxed),
            code: s.code.load(Ordering::Relaxed),
            pid: s.pid.load(Ordering::Relaxed),
            uid: s.uid.load(Ordering::Relaxed),
            status: s.status.load(Ordering::Relaxed),
            addr: s.addr.load(Ordering::Relaxed),
            band: s.band.load(Ordering::Relaxed),
            utime: s.utime.load(Ordering::Relaxed),
            stime: s.stime.load(Ordering::Relaxed),
        });
        QHEAD.store(head.wrapping_add(1), Ordering::Release);
    }
}

/// php's `pcntl_siginfo_to_zval`.
fn siginfo_array(si: &SigInfo) -> Value {
    let mut a = rhp_values::PhpArray::new();
    let mut put = |k: &str, v: Value| {
        a.insert(rhp_values::ArrayKey::from_bytes(k.as_bytes()), v);
    };
    put("signo", Value::Int(si.signo as i64));
    put("errno", Value::Int(si.errno as i64));
    put("code", Value::Int(si.code as i64));
    match si.signo {
        libc::SIGCHLD => {
            put("status", Value::Int(si.status));
            #[cfg(target_os = "linux")]
            {
                put("utime", Value::Float(si.utime as f64));
                put("stime", Value::Float(si.stime as f64));
            }
            put("pid", Value::Int(si.pid));
            put("uid", Value::Int(si.uid));
        }
        libc::SIGUSR1 | libc::SIGUSR2 => {
            put("pid", Value::Int(si.pid));
            put("uid", Value::Int(si.uid));
        }
        libc::SIGILL | libc::SIGFPE | libc::SIGSEGV | libc::SIGBUS => {
            put("addr", Value::Int(si.addr));
        }
        #[cfg(target_os = "linux")]
        libc::SIGPOLL => {
            put("band", Value::Int(si.band));
            put("fd", Value::Int(si.utime));
        }
        _ => {}
    }
    #[cfg(target_os = "linux")]
    if (libc::SIGRTMIN()..=libc::SIGRTMAX()).contains(&si.signo) {
        put("pid", Value::Int(si.pid));
        put("uid", Value::Int(si.uid));
    }
    Value::Array(a)
}

struct MaskGuard(libc::sigset_t);

impl MaskGuard {
    /// Block every signal (php masks all signals while it plays the queue).
    fn block_all() -> MaskGuard {
        unsafe {
            let mut all: libc::sigset_t = std::mem::zeroed();
            let mut old: libc::sigset_t = std::mem::zeroed();
            libc::sigfillset(&mut all);
            libc::sigprocmask(libc::SIG_BLOCK, &all, &mut old);
            MaskGuard(old)
        }
    }
}

impl Drop for MaskGuard {
    fn drop(&mut self) {
        unsafe {
            libc::sigprocmask(libc::SIG_SETMASK, &self.0, std::ptr::null_mut());
        }
    }
}

/// php's `pcntl_signal_dispatch()`: hand every queued signal to its PHP
/// callback (`handler($signo, $siginfo)`), in arrival order. A throwing
/// handler stops the dispatch; the remaining signals stay queued.
pub fn dispatch(host: &mut dyn Host) -> Result<(), Thrown> {
    if !PENDING.load(Ordering::Acquire) {
        INTERRUPT.store(false, Ordering::Relaxed);
        return Ok(());
    }
    let _mask = MaskGuard::block_all();
    let Some(st) = state(host) else {
        return Ok(());
    };
    // (Another thread may take a signal while a handler runs here: the
    // dispatch that runs the handler re-arms the interrupt for it.)
    INTERRUPT.store(false, Ordering::Relaxed);
    if st.processing {
        return Ok(());
    }
    let mut queue = std::mem::take(&mut st.backlog);
    drain_ring(&mut queue);
    if queue.is_empty() {
        PENDING.store(false, Ordering::Release);
        return Ok(());
    }
    st.processing = true;
    // No fiber switch while the handlers run.
    let block = crate::zend::fibers::SwitchBlock::new();
    let mut result = Ok(());
    while let Some(si) = queue.pop_front() {
        let handler = state(host).and_then(|st| st.handlers.get(&(si.signo as i64)).cloned());
        if let Some(h) = handler {
            if !matches!(h, Value::Int(_)) {
                let args = [Value::Int(si.signo as i64), siginfo_array(&si)];
                // What the handler releases is destructed before the next one
                // runs, with no dispatch in between.
                let r = host.call_callable(&h, &args);
                if let Err(e) = r.and_then(|_| host.run_released_destructors()) {
                    result = Err(e);
                    break;
                }
            }
        }
    }
    drop(block);
    let Some(st) = state(host) else {
        return result;
    };
    st.processing = false;
    if queue.is_empty() {
        PENDING.store(false, Ordering::Release);
    } else {
        // Put back what the throwing handler did not get to, and ask to come
        // back once the exception has been handled.
        st.backlog = queue;
        if st.async_signals {
            INTERRUPT.store(true, Ordering::Release);
        }
    }
    // Signals that arrived meanwhile are still queued: re-arm the interrupt.
    if QHEAD.load(Ordering::Acquire) != QTAIL.load(Ordering::Acquire) {
        PENDING.store(true, Ordering::Release);
        if ASYNC.load(Ordering::Relaxed) {
            INTERRUPT.store(true, Ordering::Release);
        }
    }
    result
}

/// php's `php_signal4`: install `handler` (SIG_DFL / SIG_IGN / our queueing
/// handler) for `signo`. False when the kernel refuses (SIGKILL/SIGSTOP).
fn install(signo: i32, disp: libc::sighandler_t, restart: bool, mask_all: bool) -> bool {
    unsafe {
        let mut act: libc::sigaction = std::mem::zeroed();
        act.sa_sigaction = disp;
        if mask_all {
            libc::sigfillset(&mut act.sa_mask);
        } else {
            libc::sigemptyset(&mut act.sa_mask);
        }
        act.sa_flags = libc::SA_ONSTACK | libc::SA_SIGINFO;
        if restart {
            act.sa_flags |= libc::SA_RESTART;
        }
        if libc::sigaction(signo, &act, std::ptr::null_mut()) != 0 {
            return false;
        }
        // zend_sigaction: a signal with a new handler is not blocked.
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, signo);
        libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut());
        true
    }
}

fn new_state() -> Box<dyn std::any::Any> {
    // A fresh run starts with async signals off (php's RINIT).
    ASYNC.store(false, Ordering::Relaxed);
    Box::<PcntlState>::default()
}

fn state(host: &mut dyn Host) -> Option<&mut PcntlState> {
    host.module_state("pcntl", new_state)
        .and_then(|s| s.downcast_mut::<PcntlState>())
}

/// php's `PCNTL_G(num_signals)` (NSIG).
#[cfg(target_os = "linux")]
const NUM_SIGNALS: i64 = 65;
#[cfg(not(target_os = "linux"))]
const NUM_SIGNALS: i64 = 32;

/// The largest signal `pcntl_signal_get_handler` accepts (NSIG-1 or SIGRTMAX).
#[cfg(target_os = "linux")]
const SIGMAX: i64 = 64;
#[cfg(not(target_os = "linux"))]
const SIGMAX: i64 = 31;

fn fn_async_signals(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let on = match args.first().map(deref) {
        None | Some(Value::Null) => None,
        Some(v) => Some(conv::to_bool(&v)),
    };
    let Some(st) = state(host) else {
        return Ok(Value::Bool(false));
    };
    let old = st.async_signals;
    if let Some(on) = on {
        st.async_signals = on;
        ASYNC.store(on, Ordering::Relaxed);
    }
    Ok(Value::Bool(old))
}

/// Z_PARAM_BOOL_OR_NULL's refusal of pcntl_signal's third argument.
fn not_bool(host: &dyn Host, v: &Value) -> Thrown {
    Thrown::type_error(format!(
        "pcntl_signal(): Argument #3 ($restart_syscalls) must be of type ?bool, {} given",
        zval_value_name(host, v)
    ))
}

fn fn_signal(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let signo = zpp_long(host, args, 0, "pcntl_signal", "signal")?;
    if signo < 1 {
        return Err(Thrown::error(
            "ValueError",
            "pcntl_signal(): Argument #1 ($signal) must be greater than or equal to 1",
        ));
    }
    if signo >= NUM_SIGNALS {
        return Err(Thrown::error(
            "ValueError",
            format!("pcntl_signal(): Argument #1 ($signal) must be less than {NUM_SIGNALS}"),
        ));
    }
    let handler = deref(&args[1]);
    // `$restart_syscalls`: Z_PARAM_BOOL_OR_NULL (default true, except
    // false for SIGALRM).
    let restart = match args.get(2).map(deref) {
        None | Some(Value::Null) => signo != libc::SIGALRM as i64,
        Some(Value::Bool(b)) => b,
        Some(v) if host.caller_strict_types() => return Err(not_bool(host, &v)),
        Some(v @ (Value::Array(_) | Value::Object(_) | Value::Resource(_) | Value::Closure(_))) => {
            return Err(not_bool(host, &v));
        }
        Some(v) => conv::to_bool(&v),
    };
    if let Value::Int(h) = handler {
        if h != 0 && h != 1 {
            return Err(Thrown::error(
                "ValueError",
                "pcntl_signal(): Argument #2 ($handler) must be either SIG_DFL or SIG_IGN when an integer value is given",
            ));
        }
    } else if !host.is_callable_value(&handler) {
        if let Some(st) = state(host) {
            st.last_error = libc::EINVAL;
        }
        return Err(Thrown::type_error(format!(
            "pcntl_signal(): Argument #2 ($handler) must be of type callable|int, {} given",
            crate::zend::zpp::zval_value_name(host, &handler)
        )));
    }
    // sigaction() always fails for these.
    if signo == libc::SIGKILL as i64 || signo == libc::SIGSTOP as i64 {
        return signal_error(host, libc::EINVAL);
    }
    if let Value::Int(h) = handler {
        let disp = if h == 0 { libc::SIG_DFL } else { libc::SIG_IGN };
        if !install(signo as i32, disp, restart, false) {
            let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            return signal_error(host, e);
        }
        if let Some(st) = state(host) {
            st.handlers.insert(signo, handler);
        }
        host.values_released();
        return Ok(Value::Bool(true));
    }
    let queue_handler = signal_handler
        as extern "C" fn(i32, *mut libc::siginfo_t, *mut libc::c_void)
        as libc::sighandler_t;
    if !install(signo as i32, queue_handler, restart, true) {
        let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return signal_error(host, e);
    }
    if let Some(st) = state(host) {
        st.handlers.insert(signo, handler);
    }
    host.values_released();
    Ok(Value::Bool(true))
}

/// pcntl_signal's failure: the error is kept, a warning, false.
fn signal_error(host: &mut dyn Host, e: i32) -> Result<Value, Thrown> {
    set_last_error(host, e);
    crate::warn(host, "pcntl_signal", "Error assigning signal")?;
    Ok(Value::Bool(false))
}

fn fn_signal_get_handler(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let signo = zpp_long(host, args, 0, "pcntl_signal_get_handler", "signal")?;
    if !(1..=SIGMAX).contains(&signo) {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "pcntl_signal_get_handler(): Argument #1 ($signal) must be between 1 and {SIGMAX}"
            ),
        ));
    }
    Ok(state(host)
        .and_then(|st| st.handlers.get(&signo).cloned())
        .unwrap_or(Value::Int(0)))
}

fn fn_signal_dispatch(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    dispatch(host)?;
    Ok(Value::Bool(true))
}

/// `pcntl_alarm($seconds)`: alarm(2); returns the seconds left on the previous alarm.
fn fn_alarm(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let secs = zpp_long(host, args, 0, "pcntl_alarm", "seconds")?;
    if !(0..=i64::from(u32::MAX)).contains(&secs) {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "pcntl_alarm(): Argument #1 ($seconds) must be between 0 and {}",
                u32::MAX
            ),
        ));
    }
    Ok(Value::Int(
        unsafe { libc::alarm(secs as libc::c_uint) } as i64
    ))
}

fn fn_get_last_error(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(
        state(host).map(|s| s.last_error).unwrap_or(0) as i64
    ))
}

fn fn_strerror(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let e = zpp_long(host, args, 0, "pcntl_strerror", "error_code")? as i32;
    let p = unsafe { libc::strerror(e) };
    let s = if p.is_null() {
        Vec::new()
    } else {
        unsafe { std::ffi::CStr::from_ptr(p).to_bytes().to_vec() }
    };
    Ok(Value::str(s))
}

fn write_ref(arg: Option<&Value>, value: Value) {
    if let Some(Value::Ref(rc)) = arg {
        *rc.borrow_mut() = value;
    }
}

fn set_last_error(host: &mut dyn Host, e: i32) {
    if let Some(st) = state(host) {
        st.last_error = e;
    }
}

/// `pcntl_fork()`: fork(2). The host first hands anything it holds back to
/// the process (so the child does not repeat it); the child continues with a
/// copy of the whole engine, as php's does.
fn fn_fork(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    host.prepare_fork();
    let id = unsafe { libc::fork() };
    if id == -1 {
        let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        set_last_error(host, e);
        let what = match e {
            libc::EAGAIN => ": Reached the maximum limit of number of processes",
            libc::ENOMEM => ": Insufficient memory",
            libc::ENOSYS => ": Unimplemented",
            libc::EBADF => ": File descriptor concurrency issue",
            // php's default case prints the bare number.
            _ => "",
        };
        crate::warn(host, "pcntl_fork", &format!("Error {e}{what}"))?;
    }
    Ok(Value::Int(id as i64))
}

/// php's `PHP_RUSAGE_TO_ARRAY`.
// `as` casts: the field widths differ across platforms (macOS vs Linux).
#[allow(clippy::unnecessary_cast)]
fn rusage_array(ru: &libc::rusage) -> Value {
    let mut a = rhp_values::PhpArray::new();
    let mut put = |k: &str, v: i64| {
        a.insert(
            rhp_values::ArrayKey::from_bytes(k.as_bytes()),
            Value::Int(v),
        );
    };
    put("ru_oublock", ru.ru_oublock as i64);
    put("ru_inblock", ru.ru_inblock as i64);
    put("ru_msgsnd", ru.ru_msgsnd as i64);
    put("ru_msgrcv", ru.ru_msgrcv as i64);
    put("ru_maxrss", ru.ru_maxrss as i64);
    put("ru_ixrss", ru.ru_ixrss as i64);
    put("ru_idrss", ru.ru_idrss as i64);
    put("ru_minflt", ru.ru_minflt as i64);
    put("ru_majflt", ru.ru_majflt as i64);
    put("ru_nsignals", ru.ru_nsignals as i64);
    put("ru_nvcsw", ru.ru_nvcsw as i64);
    put("ru_nivcsw", ru.ru_nivcsw as i64);
    put("ru_nswap", ru.ru_nswap as i64);
    put("ru_utime.tv_usec", ru.ru_utime.tv_usec as i64);
    put("ru_utime.tv_sec", ru.ru_utime.tv_sec as i64);
    put("ru_stime.tv_usec", ru.ru_stime.tv_usec as i64);
    put("ru_stime.tv_sec", ru.ru_stime.tv_sec as i64);
    Value::Array(a)
}

/// The function [`wait_common`] runs for.
enum Wait {
    /// pcntl_waitpid
    Pid,
    /// pcntl_wait
    Any,
}

/// Shared body of `pcntl_waitpid` / `pcntl_wait`: wait4(2), writing the
/// status (and, when asked for, the resource usage) back.
fn wait_common(
    host: &mut dyn Host,
    f: Wait,
    pid: i64,
    status_arg: Option<&Value>,
    options: i64,
    rusage_arg: Option<&Value>,
) -> Value {
    let mut status = status_arg.map_or(0, |v| conv::to_int(&deref(v))) as i32;
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    if rusage_arg.is_some() {
        write_ref(rusage_arg, Value::Array(rhp_values::PhpArray::new()));
    }
    // Our queueing handlers carry SA_RESTART like php's, so a signal only
    // interrupts the wait (EINTR, -1) when a handler asked for no restart.
    let (pid, options) = (pid as libc::pid_t, options as i32);
    let child = match (f, rusage_arg) {
        // (macOS's waitpid() refuses unknown options, its wait3() and wait4()
        // do not)
        (Wait::Pid, None) => unsafe { libc::waitpid(pid, &mut status, options) },
        _ => unsafe { libc::wait4(pid, &mut status, options, &mut ru) },
    };
    if child < 0 {
        let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        set_last_error(host, e);
    }
    if child > 0 && rusage_arg.is_some() {
        write_ref(rusage_arg, rusage_array(&ru));
    }
    write_ref(status_arg, Value::Int(status as i64));
    Value::Int(child as i64)
}

fn fn_waitpid(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let pid = zpp_long(host, args, 0, "pcntl_waitpid", "process_id")?;
    let options = match args.get(2) {
        Some(_) => zpp_long(host, args, 2, "pcntl_waitpid", "flags")?,
        None => 0,
    };
    Ok(wait_common(
        host,
        Wait::Pid,
        pid,
        args.get(1),
        options,
        args.get(3),
    ))
}

fn fn_wait(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let options = match args.get(1) {
        Some(_) => zpp_long(host, args, 1, "pcntl_wait", "flags")?,
        None => 0,
    };
    Ok(wait_common(
        host,
        Wait::Any,
        -1,
        args.first(),
        options,
        args.get(2),
    ))
}

/// php_pcntl_set_user_signal_infos: the set of the signals in argument `n`.
fn user_signals(
    host: &mut dyn Host,
    f: &str,
    n: usize,
    signals: &rhp_values::PhpArray,
    may_be_empty: bool,
) -> Result<libc::sigset_t, Thrown> {
    if !may_be_empty && signals.is_empty() {
        return Err(value_error(f, n, "signals", "must not be empty"));
    }
    let mut set: libc::sigset_t = unsafe { std::mem::zeroed() };
    unsafe { libc::sigemptyset(&mut set) };
    for v in signals.values() {
        let v = deref(v);
        let Some(signo) = try_get_long(host, &v)? else {
            return Err(Thrown::type_error(format!(
                "{f}(): Argument #{n} ($signals) signals must be of type int, {} given",
                zval_value_name(host, &v)
            )));
        };
        if !(1..NUM_SIGNALS).contains(&signo) {
            return Err(value_error(
                f,
                n,
                "signals",
                &format!("signals must be between 1 and {}", NUM_SIGNALS - 1),
            ));
        }
        unsafe { libc::sigaddset(&mut set, signo as i32) };
    }
    Ok(set)
}

/// `pcntl_sigprocmask($mode, $signals, &$old_signals)`.
fn fn_sigprocmask(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let how = zpp_long(host, args, 0, "pcntl_sigprocmask", "mode")?;
    if how != libc::SIG_BLOCK as i64
        && how != libc::SIG_UNBLOCK as i64
        && how != libc::SIG_SETMASK as i64
    {
        return Err(Thrown::error(
            "ValueError",
            "pcntl_sigprocmask(): Argument #1 ($mode) must be one of SIG_BLOCK, SIG_UNBLOCK, or SIG_SETMASK",
        ));
    }
    let sigs = crate::zend::zpp::array_param(host, args, 1, "pcntl_sigprocmask")?;
    let may_be_empty = how == libc::SIG_SETMASK as i64;
    let set = user_signals(host, "pcntl_sigprocmask", 2, &sigs, may_be_empty)?;
    let mut old: libc::sigset_t = unsafe { std::mem::zeroed() };
    unsafe { libc::sigemptyset(&mut old) };
    if unsafe { libc::sigprocmask(how as i32, &set, &mut old) } != 0 {
        let e = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        set_last_error(host, e);
        crate::warn(
            host,
            "pcntl_sigprocmask",
            &crate::main::streams::strerror(e),
        )?;
        return Ok(Value::Bool(false));
    }
    if args.get(2).is_some() {
        let mut a = rhp_values::PhpArray::new();
        for s in 1..NUM_SIGNALS {
            if unsafe { libc::sigismember(&old, s as i32) } == 1 {
                a.push(Value::Int(s));
            }
        }
        write_ref(args.get(2), Value::Array(a));
    }
    Ok(Value::Bool(true))
}

/// The `$info` array of a waiting function: php takes the fields of
/// `signo` and shows si_signo.
fn siginfo_value(signo: i32, info: &libc::siginfo_t) -> Value {
    let [pid, uid, status, addr, band, utime, stime] = unsafe { siginfo_fields(info) };
    let mut v = siginfo_array(&SigInfo {
        signo,
        errno: info.si_errno,
        code: info.si_code,
        pid,
        uid,
        status,
        addr,
        band,
        utime,
        stime,
    });
    if let Value::Array(a) = &mut v {
        a.insert(
            rhp_values::ArrayKey::from_bytes(b"signo"),
            Value::Int(info.si_signo as i64),
        );
    }
    v
}

/// `pcntl_waitid($idtype, $id, &$info, $flags, &$resource_usage)`.
#[allow(clippy::unnecessary_cast)]
fn fn_waitid(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const F: &str = "pcntl_waitid";
    let idtype = match args.first() {
        Some(_) => zpp_long(host, args, 0, F, "idtype")?,
        None => libc::P_ALL as i64,
    };
    let id = match args.get(1).map(deref) {
        Some(v) if !matches!(v, Value::Null) => zpp_long(host, args, 1, F, "id")?,
        _ => 0,
    };
    let options = match args.get(3) {
        Some(_) => zpp_long(host, args, 3, F, "flags")?,
        None => libc::WEXITED as i64,
    };
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // Linux's system call has a fifth argument for the resource usage; the
    // libc function (all there is elsewhere) leaves $resource_usage alone.
    #[cfg(target_os = "linux")]
    let status = {
        let usage = args.get(4);
        let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
        if usage.is_some() {
            write_ref(usage, Value::Array(rhp_values::PhpArray::new()));
        }
        let r = unsafe {
            libc::syscall(
                libc::SYS_waitid,
                idtype as libc::c_int,
                id as libc::id_t,
                &mut info as *mut libc::siginfo_t,
                options as libc::c_int,
                if usage.is_some() {
                    &mut ru as *mut libc::rusage
                } else {
                    std::ptr::null_mut()
                },
            )
        };
        if r == 0 && usage.is_some() {
            write_ref(usage, rusage_array(&ru));
        }
        r
    };
    #[cfg(not(target_os = "linux"))]
    let status = unsafe {
        libc::waitid(
            idtype as libc::idtype_t,
            id as libc::id_t,
            &mut info,
            options as libc::c_int,
        )
    };
    if status == -1 {
        set_last_error(host, crate::main::streams::errno());
        return Ok(Value::Bool(false));
    }
    if let Some(arg) = args.get(2) {
        write_ref(Some(arg), siginfo_value(libc::SIGCHLD, &info));
    }
    Ok(Value::Bool(true))
}

/// `pcntl_exec($path, $args, $env_vars)`.
fn fn_exec(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    use std::ffi::CString;
    const F: &str = "pcntl_exec";
    let refuse = |what: &str| Thrown::error("ValueError", format!("{F}(): Argument {what}"));
    let path = crate::ext::standard::file::path_param(args, 0, F, "path")?;
    let text = |b: Vec<u8>, what: &str| CString::new(b).map_err(|_| refuse(what));
    let cpath = text(path, "#1 ($path) must not contain any null bytes")?;
    let mut argv = vec![cpath.clone()];
    if args.get(1).is_some() {
        let list = crate::zend::zpp::array_param(host, args, 1, F)?;
        if list
            .keys()
            .enumerate()
            .any(|(i, k)| k != rhp_values::ArrayKey::Int(i as i64))
        {
            return Err(refuse("#2 ($args) must be a list array"));
        }
        for v in list.values() {
            let s = crate::zend::zpp::zval_get_string(host, &deref(v))?;
            argv.push(text(
                s,
                "#2 ($args) individual argument must not contain null bytes",
            )?);
        }
    }
    let mut envp = None;
    if args.get(2).is_some() {
        let vars = crate::zend::zpp::array_param(host, args, 2, F)?;
        let mut env = Vec::new();
        for (k, v) in vars.iter() {
            let s = crate::zend::zpp::zval_get_string(host, &deref(v))?;
            if s.contains(&0) {
                return Err(refuse(
                    "#3 ($env_vars) value for environment variable must not contain null bytes",
                ));
            }
            let mut pair = conv::to_string_bytes(&k.to_value());
            pair.push(b'=');
            pair.extend_from_slice(&s);
            env.push(text(
                pair,
                "#3 ($env_vars) name for environment variable must not contain null bytes",
            )?);
        }
        envp = Some(env);
    }
    // what the engine holds back for the process must be out before its
    // image goes
    host.prepare_fork();
    let ptrs = |v: &[CString]| -> Vec<*const libc::c_char> {
        v.iter()
            .map(|c| c.as_ptr())
            .chain([std::ptr::null()])
            .collect()
    };
    let argv_ptrs = ptrs(&argv);
    // execv's `environ`, which php's putenv() edits.
    let envp = envp.unwrap_or_else(|| {
        crate::ext::standard::proc_open::current_environ()
            .into_iter()
            .filter_map(|e| CString::new(e).ok())
            .collect()
    });
    // SAFETY: both lists are null-terminated and outlive the call.
    unsafe { libc::execve(cpath.as_ptr(), argv_ptrs.as_ptr(), ptrs(&envp).as_ptr()) };
    let e = crate::main::streams::errno();
    set_last_error(host, e);
    let msg = format!(
        "Error has occurred: (errno {e}) {}",
        crate::main::streams::strerror(e)
    );
    crate::warn(host, F, &msg)?;
    Ok(Value::Bool(false))
}

/// The ValueError or warning for a failed getpriority/setpriority; `n` is
/// the number of the `$process_id` argument, `pri` what setpriority set.
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
#[allow(clippy::unnecessary_cast)]
fn priority_error(
    host: &mut dyn Host,
    fname: &str,
    e: i32,
    n: usize,
    pid: i64,
    who: i64,
    pri: Option<i64>,
) -> Result<Value, Thrown> {
    set_last_error(host, e);
    let what = match e {
        libc::ESRCH => {
            format!("Error {e}: No process was located using the given parameters")
        }
        libc::EINVAL => {
            let refuse = |n: usize, name: &str, what: &str| {
                Err(Thrown::error(
                    "ValueError",
                    format!("{fname}(): Argument #{n} (${name}) {what}"),
                ))
            };
            #[cfg(target_os = "macos")]
            {
                let thread = i64::from(libc::PRIO_DARWIN_THREAD);
                if ![
                    libc::PRIO_PGRP as i64,
                    libc::PRIO_USER as i64,
                    libc::PRIO_PROCESS as i64,
                    thread,
                ]
                .contains(&who)
                {
                    return refuse(
                        n + 1,
                        "mode",
                        "must be one of PRIO_PGRP, PRIO_USER, PRIO_PROCESS or PRIO_DARWIN_THREAD",
                    );
                }
                if who == thread && pid != 0 {
                    return refuse(
                        n,
                        "process_id",
                        "must be 0 (zero) if PRIO_DARWIN_THREAD is provided as second parameter",
                    );
                }
                if who == thread
                    && pri.is_some_and(|p| p != 0 && p != i64::from(libc::PRIO_DARWIN_BG))
                {
                    return refuse(
                        1,
                        "priority",
                        "must be either 0 (zero) or PRIO_DARWIN_BG, for mode PRIO_DARWIN_THREAD",
                    );
                }
                return refuse(
                    n,
                    "process_id",
                    "is not a valid process, process group, or user ID",
                );
            }
            #[cfg(not(target_os = "macos"))]
            return refuse(
                n + 1,
                "mode",
                "must be one of PRIO_PGRP, PRIO_USER, or PRIO_PROCESS",
            );
        }
        libc::EPERM if pri.is_some() => format!(
            "Error {e}: A process was located, but neither its effective nor real user ID matched the effective user ID of the caller"
        ),
        libc::EACCES if pri.is_some() => format!(
            "Error {e}: Only a super user may attempt to increase the process priority"
        ),
        _ => format!("Unknown error {e} has occurred"),
    };
    crate::warn(host, fname, &what)?;
    Ok(Value::Bool(false))
}

/// The `$process_id` and `$mode` arguments from `n` on.
#[allow(clippy::unnecessary_cast)]
fn priority_args(
    host: &mut dyn Host,
    args: &[Value],
    n: usize,
    fname: &str,
) -> Result<(i64, i64), Thrown> {
    let pid = match args.get(n).map(deref) {
        Some(v) if !matches!(v, Value::Null) => zpp_long(host, args, n, fname, "process_id")?,
        _ => 0,
    };
    let who = match args.get(n + 1) {
        Some(_) => zpp_long(host, args, n + 1, fname, "mode")?,
        None => libc::PRIO_PROCESS as i64,
    };
    Ok((pid, who))
}

fn fn_getpriority(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (pid, who) = priority_args(host, args, 0, "pcntl_getpriority")?;
    crate::ext::sockets::core::set_errno(0);
    let pri = unsafe { libc::getpriority(who as _, pid as libc::id_t) };
    let e = crate::main::streams::errno();
    if e != 0 {
        return priority_error(host, "pcntl_getpriority", e, 1, pid, who, None);
    }
    Ok(Value::Int(i64::from(pri)))
}

fn fn_setpriority(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let pri = zpp_long(host, args, 0, "pcntl_setpriority", "priority")?;
    let (pid, who) = priority_args(host, args, 1, "pcntl_setpriority")?;
    if unsafe { libc::setpriority(who as _, pid as libc::id_t, pri as libc::c_int) } != 0 {
        let e = crate::main::streams::errno();
        return priority_error(host, "pcntl_setpriority", e, 2, pid, who, Some(pri));
    }
    Ok(Value::Bool(true))
}

/// `__pcntl_qos($class)`: the thread's QoS class number, set to `$class`
/// first unless that is null; false when the system refuses. macOS only:
/// null elsewhere, where php has no such functions.
#[cfg(target_os = "macos")]
fn fn_qos(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let r = match deref(&args[0]) {
        Value::Int(class) => {
            // (an enum in libc: only its own values may be made into one)
            use libc::qos_class_t::*;
            let class = match class {
                0x21 => QOS_CLASS_USER_INTERACTIVE,
                0x19 => QOS_CLASS_USER_INITIATED,
                0x11 => QOS_CLASS_UTILITY,
                0x09 => QOS_CLASS_BACKGROUND,
                _ => QOS_CLASS_DEFAULT,
            };
            let r = unsafe { libc::pthread_set_qos_class_self_np(class, 0) };
            (r == 0).then_some(class as i64)
        }
        _ => {
            let mut class: u32 = 0;
            let r = unsafe {
                libc::pthread_get_qos_class_np(
                    libc::pthread_self(),
                    (&mut class as *mut u32).cast(),
                    std::ptr::null_mut(),
                )
            };
            (r == 0).then_some(i64::from(class))
        }
    };
    if r.is_none() {
        set_last_error(host, crate::main::streams::errno());
    }
    Ok(r.map_or(Value::Bool(false), Value::Int))
}

#[cfg(not(target_os = "macos"))]
fn fn_qos(_: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Null)
}

/// `Pcntl\QosClass`, and its two functions where the system has them
/// (HAVE_PTHREAD_SET_QOS_CLASS_SELF_NP).
pub const PRELUDE_PHP: &str = if cfg!(target_os = "macos") {
    concat!(
        include_str!("prelude_qos_class.php"),
        include_str!("prelude.php")
    )
} else {
    include_str!("prelude_qos_class.php")
};

macro_rules! wfn {
    ($name:ident, $php:literal, |$s:ident| $body:expr) => {
        fn $name(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            let $s = zpp_long(host, args, 0, $php, "status")? as i32;
            Ok($body)
        }
    };
}

wfn!(fn_wifexited, "pcntl_wifexited", |s| Value::Bool(
    libc::WIFEXITED(s)
));
wfn!(fn_wifstopped, "pcntl_wifstopped", |s| Value::Bool(
    libc::WIFSTOPPED(s)
));
wfn!(fn_wifsignaled, "pcntl_wifsignaled", |s| Value::Bool(
    libc::WIFSIGNALED(s)
));
wfn!(fn_wifcontinued, "pcntl_wifcontinued", |s| Value::Bool(
    libc::WIFCONTINUED(s)
));
wfn!(fn_wexitstatus, "pcntl_wexitstatus", |s| Value::Int(
    libc::WEXITSTATUS(s) as i64
));
wfn!(fn_wtermsig, "pcntl_wtermsig", |s| Value::Int(
    libc::WTERMSIG(s) as i64
));
wfn!(fn_wstopsig, "pcntl_wstopsig", |s| Value::Int(
    libc::WSTOPSIG(s) as i64
));

pub fn constants() -> Vec<(&'static str, Value)> {
    let i = |n: i32| Value::Int(n as i64);
    let mut v = vec![
        ("WNOHANG", i(libc::WNOHANG)),
        ("WUNTRACED", i(libc::WUNTRACED)),
        ("WCONTINUED", i(libc::WCONTINUED)),
        ("WEXITED", i(libc::WEXITED)),
        ("WSTOPPED", i(libc::WSTOPPED)),
        ("WNOWAIT", i(libc::WNOWAIT)),
        ("P_ALL", Value::Int(libc::P_ALL as i64)),
        ("P_PID", Value::Int(libc::P_PID as i64)),
        ("P_PGID", Value::Int(libc::P_PGID as i64)),
        #[cfg(target_os = "linux")]
        ("P_PIDFD", Value::Int(libc::P_PIDFD as i64)),
        ("SIG_IGN", Value::Int(1)),
        ("SIG_DFL", Value::Int(0)),
        ("SIG_ERR", Value::Int(-1)),
        ("SIGHUP", i(libc::SIGHUP)),
        ("SIGINT", i(libc::SIGINT)),
        ("SIGQUIT", i(libc::SIGQUIT)),
        ("SIGILL", i(libc::SIGILL)),
        ("SIGTRAP", i(libc::SIGTRAP)),
        ("SIGABRT", i(libc::SIGABRT)),
        ("SIGIOT", i(libc::SIGIOT)),
        ("SIGBUS", i(libc::SIGBUS)),
        ("SIGFPE", i(libc::SIGFPE)),
        ("SIGKILL", i(libc::SIGKILL)),
        ("SIGUSR1", i(libc::SIGUSR1)),
        ("SIGSEGV", i(libc::SIGSEGV)),
        ("SIGUSR2", i(libc::SIGUSR2)),
        ("SIGPIPE", i(libc::SIGPIPE)),
        ("SIGALRM", i(libc::SIGALRM)),
        ("SIGTERM", i(libc::SIGTERM)),
        #[cfg(target_os = "linux")]
        ("SIGSTKFLT", i(libc::SIGSTKFLT)),
        #[cfg(target_os = "linux")]
        ("SIGCLD", i(libc::SIGCHLD)),
        ("SIGCHLD", i(libc::SIGCHLD)),
        ("SIGCONT", i(libc::SIGCONT)),
        ("SIGSTOP", i(libc::SIGSTOP)),
        ("SIGTSTP", i(libc::SIGTSTP)),
        ("SIGTTIN", i(libc::SIGTTIN)),
        ("SIGTTOU", i(libc::SIGTTOU)),
        ("SIGURG", i(libc::SIGURG)),
        ("SIGXCPU", i(libc::SIGXCPU)),
        ("SIGXFSZ", i(libc::SIGXFSZ)),
        ("SIGVTALRM", i(libc::SIGVTALRM)),
        ("SIGPROF", i(libc::SIGPROF)),
        ("SIGWINCH", i(libc::SIGWINCH)),
        #[cfg(target_os = "linux")]
        ("SIGPOLL", i(libc::SIGPOLL)),
        ("SIGIO", i(libc::SIGIO)),
        #[cfg(target_os = "linux")]
        ("SIGPWR", i(libc::SIGPWR)),
        #[cfg(target_os = "macos")]
        ("SIGINFO", i(libc::SIGINFO)),
        ("SIGSYS", i(libc::SIGSYS)),
        ("SIGBABY", i(libc::SIGSYS)),
        #[cfg(target_os = "linux")]
        ("SIGRTMIN", i(libc::SIGRTMIN())),
        #[cfg(target_os = "linux")]
        ("SIGRTMAX", i(libc::SIGRTMAX())),
        ("SIG_BLOCK", i(libc::SIG_BLOCK)),
        ("SIG_UNBLOCK", i(libc::SIG_UNBLOCK)),
        ("SIG_SETMASK", i(libc::SIG_SETMASK)),
        ("PRIO_PGRP", Value::Int(libc::PRIO_PGRP as i64)),
        ("PRIO_USER", Value::Int(libc::PRIO_USER as i64)),
        ("PRIO_PROCESS", Value::Int(libc::PRIO_PROCESS as i64)),
        #[cfg(target_os = "macos")]
        ("PRIO_DARWIN_BG", i(libc::PRIO_DARWIN_BG)),
        #[cfg(target_os = "macos")]
        ("PRIO_DARWIN_THREAD", i(libc::PRIO_DARWIN_THREAD)),
    ];
    #[cfg(target_os = "linux")]
    v.extend(linux::CONSTANTS.iter().map(|&(n, c)| (n, i(c))));
    v.extend([
        ("PCNTL_EINTR", i(libc::EINTR)),
        ("PCNTL_ECHILD", i(libc::ECHILD)),
        ("PCNTL_EINVAL", i(libc::EINVAL)),
        ("PCNTL_EAGAIN", i(libc::EAGAIN)),
        ("PCNTL_ESRCH", i(libc::ESRCH)),
        ("PCNTL_EACCES", i(libc::EACCES)),
        ("PCNTL_EPERM", i(libc::EPERM)),
        ("PCNTL_ENOMEM", i(libc::ENOMEM)),
        ("PCNTL_E2BIG", i(libc::E2BIG)),
        ("PCNTL_EFAULT", i(libc::EFAULT)),
        ("PCNTL_EIO", i(libc::EIO)),
        ("PCNTL_EISDIR", i(libc::EISDIR)),
        #[cfg(target_os = "linux")]
        ("PCNTL_ELIBBAD", i(libc::ELIBBAD)),
        ("PCNTL_ELOOP", i(libc::ELOOP)),
        ("PCNTL_EMFILE", i(libc::EMFILE)),
        ("PCNTL_ENAMETOOLONG", i(libc::ENAMETOOLONG)),
        ("PCNTL_ENFILE", i(libc::ENFILE)),
        ("PCNTL_ENOENT", i(libc::ENOENT)),
        ("PCNTL_ENOEXEC", i(libc::ENOEXEC)),
        ("PCNTL_ENOTDIR", i(libc::ENOTDIR)),
        ("PCNTL_ETXTBSY", i(libc::ETXTBSY)),
        ("PCNTL_ENOSPC", i(libc::ENOSPC)),
        ("PCNTL_EUSERS", i(libc::EUSERS)),
    ]);
    v
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("pcntl_async_signals", fn_async_signals),
            ("pcntl_signal", fn_signal),
            ("pcntl_signal_get_handler", fn_signal_get_handler),
            ("pcntl_signal_dispatch", fn_signal_dispatch),
            ("pcntl_alarm", fn_alarm),
            ("pcntl_get_last_error", fn_get_last_error),
            ("pcntl_errno", fn_get_last_error),
            ("pcntl_strerror", fn_strerror),
            ("pcntl_fork", fn_fork),
            ("pcntl_waitpid", fn_waitpid),
            ("pcntl_wait", fn_wait),
            ("pcntl_waitid", fn_waitid),
            ("pcntl_exec", fn_exec),
            ("pcntl_getpriority", fn_getpriority),
            ("pcntl_setpriority", fn_setpriority),
            ("pcntl_sigprocmask", fn_sigprocmask),
            ("pcntl_wifexited", fn_wifexited),
            ("pcntl_wifstopped", fn_wifstopped),
            ("pcntl_wifsignaled", fn_wifsignaled),
            ("pcntl_wifcontinued", fn_wifcontinued),
            ("pcntl_wexitstatus", fn_wexitstatus),
            ("pcntl_wtermsig", fn_wtermsig),
            ("pcntl_wstopsig", fn_wstopsig),
        ],
    );
    #[cfg(target_os = "linux")]
    crate::register(m, linux::FUNCTIONS);
    crate::register_helpers(m, &[("__pcntl_qos", fn_qos, 1, Some(1))]);
}
