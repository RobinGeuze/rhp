//! The running native stack: the limit recursive code checks
//! (Zend/zend_call_stack.c) and, for recursion php does without the native
//! stack or with far less of it (includes, freeing nested values, compiling
//! long operator chains), a fresh stack when little is left.

use std::cell::Cell;

/// The stack code runs on, highest address first.
#[derive(Clone, Copy, Default)]
pub struct Bounds {
    /// `EG(stack_base)`.
    pub base: usize,
    /// `EG(stack_limit)` (0: unchecked).
    pub limit: usize,
    /// Below this address [`deep`] code moves to a fresh stack (0: never).
    pub low: usize,
}

thread_local! {
    static BOUNDS: Cell<Bounds> = const { Cell::new(Bounds { base: 0, limit: 0, low: 0 }) };
}

/// What [`deep`] keeps free, for the code between two of its calls (without
/// optimization its frames are several times as large).
const RED_ZONE: usize = if cfg!(debug_assertions) { 1024 } else { 256 } * 1024;

/// The smallest stack [`deep`] makes (touched pages only cost memory).
const SEGMENT: usize = 8 * 1024 * 1024;

/// The current stack position (an address in this frame).
#[inline(always)]
pub fn position() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}

pub fn bounds() -> Bounds {
    BOUNDS.with(Cell::get)
}

/// Make `b` the running stack's (a fiber switch).
pub fn set_bounds(b: Bounds) {
    BOUNDS.with(|c| c.set(b));
}

/// [`Bounds::low`] of a stack of `size` bytes below `base`.
pub fn low_mark(base: usize, size: usize) -> usize {
    let share = if cfg!(debug_assertions) { 2 } else { 4 };
    base.saturating_sub(size) + RED_ZONE.min(size / share)
}

/// zend_call_stack_overflowed: the stack has grown past the limit.
#[inline]
pub fn overflowed() -> bool {
    let lim = BOUNDS.with(Cell::get).limit;
    lim != 0 && position() < lim
}

/// Run `f`, on a fresh stack when little of this one is left.
#[inline(always)]
pub fn deep<R>(f: impl FnOnce() -> R) -> R {
    // `try_with`: values are freed while a thread ends, too.
    let low = BOUNDS.try_with(|c| c.get().low).unwrap_or(0);
    if position() < low {
        return on_fresh(f);
    }
    f()
}

/// Run `f`, on a fresh stack when this one is at (or near) the limit: for
/// what php runs in C, which checks no limit, and rhp runs as a PHP frame,
/// which does (a throwable's own `__toString()`). There is room even when
/// `zend.max_allowed_stack_size` leaves none.
pub fn with_room<R>(f: impl FnOnce() -> R) -> R {
    let lim = bounds().limit;
    if lim != 0 && position() < lim.saturating_add(RED_ZONE) {
        return on_fresh(|| {
            let b = bounds();
            set_bounds(Bounds {
                limit: b.limit.min(b.base - 2 * RED_ZONE),
                ..b
            });
            f()
        });
    }
    f()
}

#[cold]
#[inline(never)]
fn on_fresh<R>(f: impl FnOnce() -> R) -> R {
    use corosensei::stack::{DefaultStack, Stack};
    /// Back to the old stack's bounds, also when `f` unwinds.
    struct Restore(Bounds);
    impl Drop for Restore {
        fn drop(&mut self) {
            set_bounds(self.0);
        }
    }
    let old = bounds();
    // As much is allowed as on the stack this one continues.
    let allowed = if old.limit == 0 {
        0
    } else {
        old.base.saturating_sub(old.limit)
    };
    let size = SEGMENT.max(allowed.saturating_add(RED_ZONE));
    let Ok(stack) = DefaultStack::new(size) else {
        return f();
    };
    let base = stack.base().get();
    let _restore = Restore(old);
    let mut new = Bounds {
        base,
        limit: 0,
        low: low_mark(base, size),
    };
    if old.limit != 0 {
        new.limit = base - allowed;
        // As on the old stack, `deep` code moves on well before the limit:
        // the PHP functions it calls (`__debugInfo()`) check it.
        let ahead = old.low.saturating_sub(old.limit).min(allowed / 2);
        if ahead > 0 {
            new.low = new.low.max(new.limit + ahead);
        }
    }
    set_bounds(new);
    corosensei::on_stack(stack, f)
}
