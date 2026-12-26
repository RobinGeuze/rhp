//! sapi/cli/ps_title.c on Linux and macOS (PS_USE_CLOBBER_ARGV): `ps` reads
//! a process's title from the memory its arguments and environment were
//! passed in, so the command moves those strings away when it starts and
//! writes the title there.

use std::ffi::{c_char, c_int, CStr};
use std::sync::Mutex;

/// `ps_buffer`, its size, and the title's length in it.
struct Area {
    start: usize,
    size: usize,
    len: usize,
}

static AREA: Mutex<Option<Area>> = Mutex::new(None);

/// The error php reports for a title that does not fit.
pub(crate) const TOO_LONG: &str = "Too long";

extern "C" {
    static mut environ: *mut *mut c_char;
}

/// The process's `argc` and `argv`.
#[cfg(target_os = "macos")]
fn process_args() -> (c_int, *mut *mut c_char) {
    extern "C" {
        fn _NSGetArgc() -> *mut c_int;
        fn _NSGetArgv() -> *mut *mut *mut c_char;
    }
    // SAFETY: both return the address of a static of the C runtime.
    unsafe { (*_NSGetArgc(), *_NSGetArgv()) }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod start {
    use std::ffi::{c_char, c_int};
    use std::sync::atomic::{AtomicI32, AtomicPtr, Ordering};

    static ARGC: AtomicI32 = AtomicI32::new(0);
    static ARGV: AtomicPtr<*mut c_char> = AtomicPtr::new(std::ptr::null_mut());

    /// glibc calls a constructor with main's arguments.
    extern "C" fn keep(argc: c_int, argv: *mut *mut c_char, _env: *mut *mut c_char) {
        ARGC.store(argc, Ordering::Relaxed);
        ARGV.store(argv, Ordering::Relaxed);
    }

    #[used]
    #[link_section = ".init_array"]
    static KEEP: extern "C" fn(c_int, *mut *mut c_char, *mut *mut c_char) = keep;

    pub(super) fn args() -> (c_int, *mut *mut c_char) {
        (ARGC.load(Ordering::Relaxed), ARGV.load(Ordering::Relaxed))
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn process_args() -> (c_int, *mut *mut c_char) {
    start::args()
}

#[cfg(not(any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))))]
fn process_args() -> (c_int, *mut *mut c_char) {
    (0, std::ptr::null_mut())
}

/// `save_ps_args`: move the arguments and the environment out of the way.
/// For the `rhp` command only, first thing in `main`.
///
/// # Safety
///
/// No other thread runs, and nothing holds a pointer into `argv` or
/// `environ`.
pub unsafe fn save_ps_args() {
    let (argc, argv) = process_args();
    if argc <= 0 || argv.is_null() {
        return;
    }
    // SAFETY: argv and environ are the C runtime's arrays of C strings, and
    // the caller promises that nothing else uses them.
    unsafe {
        let end_of = |s: *mut c_char| s as usize + CStr::from_ptr(s).to_bytes().len();
        let start = *argv as usize;
        let mut end = 0;
        for i in 0..argc as usize {
            let arg = *argv.add(i);
            if i != 0 && end + 1 != arg as usize {
                return; // not in one piece
            }
            end = end_of(arg);
        }
        let mut count = 0;
        while !(*environ.add(count)).is_null() {
            let var = *environ.add(count);
            if end + 1 == var as usize {
                end = end_of(var);
            }
            count += 1;
        }
        // The copies live as long as the process. The arguments keep their
        // array, which the standard library reads them from.
        let mut vars = Vec::with_capacity(count + 1);
        for i in 0..count {
            vars.push(libc::strdup(*environ.add(i)));
        }
        vars.push(std::ptr::null_mut());
        environ = Vec::leak(vars).as_mut_ptr();
        for i in 0..argc as usize {
            *argv.add(i) = libc::strdup(*argv.add(i));
        }
        *AREA.lock().unwrap() = Some(Area {
            start,
            size: end - start,
            len: 0,
        });
    }
}

/// `set_ps_title`. `None`: this process saved no area to write to.
pub(crate) fn set(title: &[u8]) -> Option<Result<(), &'static str>> {
    let mut area = AREA.lock().unwrap();
    let area = area.as_mut()?;
    if title.len() >= area.size {
        return Some(Err(TOO_LONG));
    }
    // SAFETY: save_ps_args moved the strings in these bytes away; only this
    // module uses them, under the lock.
    let buf = unsafe { std::slice::from_raw_parts_mut(area.start as *mut u8, area.size) };
    buf[..title.len()].copy_from_slice(title);
    buf[title.len()..].fill(0);
    area.len = title.len();
    Some(Ok(()))
}

/// `get_ps_title`.
pub(crate) fn get() -> Option<Vec<u8>> {
    let area = AREA.lock().unwrap();
    let area = area.as_ref()?;
    // SAFETY: as in `set`.
    Some(unsafe { std::slice::from_raw_parts(area.start as *const u8, area.len) }.to_vec())
}
