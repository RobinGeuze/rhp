//! The native stack limit (Zend/zend_call_stack.c): builtins that recurse
//! over nested data (count, var_dump, serialize, ...) check how much of the
//! thread's stack is used and throw php's "Maximum call stack size" Error
//! before it runs out. The limit comes from zend.max_allowed_stack_size
//! (0: the thread's stack size, -1: none) less zend.reserved_stack_size.

use std::cell::Cell;

use rhp_values::stack::{self, position, Bounds};

use crate::Thrown;

thread_local! {
    /// EG(reserved_stack_size).
    static RESERVED: Cell<usize> = const { Cell::new(RESERVED_MIN) };
}

/// zend.reserved_stack_size's floor (php's without alloca). Without
/// optimization one level of the VM takes more than that.
const RESERVED_MIN: usize = if cfg!(debug_assertions) { 512 } else { 32 } * 1024;

/// zend_call_stack_default_size: the stack size php assumes for a thread
/// it can't inspect.
const DEFAULT_SIZE: usize = 8 * 1024 * 1024;

/// zend_call_stack_get: this thread's stack (base = highest address, size).
fn thread_stack() -> Option<(usize, usize)> {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: plain queries about the calling thread's own stack.
        let (base, size) = unsafe {
            let t = libc::pthread_self();
            (
                libc::pthread_get_stackaddr_np(t) as usize,
                libc::pthread_get_stacksize_np(t),
            )
        };
        (base != 0 && size != 0).then_some((base, size))
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: the attribute object is initialised by pthread_getattr_np
        // and destroyed once read.
        unsafe {
            let mut attr: libc::pthread_attr_t = std::mem::zeroed();
            if libc::pthread_getattr_np(libc::pthread_self(), &mut attr) != 0 {
                return None;
            }
            let mut addr: *mut libc::c_void = std::ptr::null_mut();
            let mut size: libc::size_t = 0;
            let ok = libc::pthread_attr_getstack(&attr, &mut addr, &mut size) == 0;
            libc::pthread_attr_destroy(&mut attr);
            (ok && !addr.is_null()).then(|| (addr as usize + size, size))
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    None
}

/// zend_call_stack_limit.
fn limit(base: usize, size: usize, reserved: usize) -> usize {
    match base.checked_sub(size) {
        Some(low) => low.saturating_add(reserved),
        None => 0,
    }
}

/// zend_call_stack_init, from the request's ini values.
pub fn init() {
    let ini = |n: &[u8]| crate::ini_value(n).flatten().unwrap_or_default();
    let max = crate::main::ini::ini_parse_quantity(&ini(b"zend.max_allowed_stack_size"));
    let reserved = match crate::main::ini::ini_parse_uquantity(&ini(b"zend.reserved_stack_size")).0
    {
        0 => RESERVED_MIN,
        r => r as usize,
    };
    let (base, size) = thread_stack().unwrap_or_else(|| (position(), DEFAULT_SIZE - 32 * 1024));
    let lim = match max {
        -1 => 0,
        0 => limit(base, size, reserved),
        m => limit(base, m as usize, reserved),
    };
    stack::set_bounds(Bounds {
        base,
        limit: lim,
        low: stack::low_mark(base, size),
        spent: 0,
    });
    rhp_values::ops::set_stack_overflow_check(overflowed);
    RESERVED.with(|r| r.set(reserved));
}

/// The running stack's bounds, saved when a fiber switches.
pub use rhp_values::stack::{bounds, set_bounds};

/// zend_fiber_stack_base / zend_fiber_stack_limit: the bounds for a fiber
/// stack of `size` bytes below `base` (`real` are allocated), checked only
/// when the main stack is.
pub fn fiber_bounds(base: usize, size: usize, real: usize) -> Bounds {
    let low = stack::low_mark(base, real);
    if bounds().limit == 0 {
        return Bounds {
            base: 0,
            limit: 0,
            low,
            spent: 0,
        };
    }
    // php doubles the reserve on Apple (its stack probes reach twice as
    // far on an alternative stack).
    let reserved = RESERVED.with(Cell::get) * if cfg!(target_vendor = "apple") { 2 } else { 1 };
    Bounds {
        base,
        limit: limit(base, size, reserved),
        low,
        spent: 0,
    }
}

pub use rhp_values::stack::overflowed;

/// zend_call_stack_size_error's Error.
pub fn size_error() -> Thrown {
    let b = bounds();
    let max = b.base.saturating_sub(b.limit);
    Thrown::error(
        "Error",
        format!(
            "Maximum call stack size of {max} bytes (zend.max_allowed_stack_size - zend.reserved_stack_size) reached. Infinite recursion?"
        ),
    )
}

/// The check php's recursive builtins start with: the size Error once the
/// limit is passed.
#[inline]
pub fn check() -> Result<(), Thrown> {
    if overflowed() {
        return Err(size_error());
    }
    Ok(())
}
