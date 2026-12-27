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
    /// What [`deep_within`] code used of the stacks this one continues.
    pub spent: usize,
}

thread_local! {
    static BOUNDS: Cell<Bounds> = const { Cell::new(Bounds { base: 0, limit: 0, low: 0, spent: 0 }) };
    /// Above this address [`deep_from`] has nothing to do.
    static CLEAR: Cell<usize> = const { Cell::new(0) };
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
    CLEAR.with(|c| c.set(nest_low(&b).saturating_add(RED_ZONE / 4)));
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

/// [`deep`] for recursion php does on the native stack, up to its limit, in
/// smaller frames: `f` moves to a fresh stack only while the stacks used so
/// far are within `share` times what is allowed. After that the running
/// stack's limit is reached as anywhere else.
#[inline(always)]
pub fn deep_within<R>(share: usize, f: impl FnOnce() -> R) -> R {
    deep_from(0, share, f)
}

/// [`deep_within`] around code that has another in it with a smaller share:
/// this one is to move first. (php runs it without the native stack: its
/// share does not shrink with a small one.)
#[inline(always)]
pub fn deep_ahead<R>(share: usize, f: impl FnOnce() -> R) -> R {
    deep_from(RED_ZONE / 4, share, f)
}

/// Where [`deep_within`] leaves the stack `b`: well before the limit, also
/// where zend.max_allowed_stack_size puts it above `low`, as the PHP functions
/// its code calls check it.
fn nest_low(b: &Bounds) -> usize {
    match b.limit {
        0 => b.low,
        lim => b
            .low
            .max(lim + RED_ZONE.min(b.base.saturating_sub(lim) / 2)),
    }
}

#[inline(always)]
fn deep_from<R>(ahead: usize, share: usize, f: impl FnOnce() -> R) -> R {
    if position() >= CLEAR.with(Cell::get) {
        return f();
    }
    deep_near(ahead, share, f)
}

/// [`deep_from`] near the end of the stack.
#[cold]
#[inline(never)]
fn deep_near<R>(ahead: usize, share: usize, f: impl FnOnce() -> R) -> R {
    let b = bounds();
    let mut allowed = b.base.saturating_sub(b.limit);
    if ahead > 0 {
        allowed = allowed.max(SEGMENT);
    }
    let low = nest_low(&b);
    let here = position();
    if here < low + ahead {
        let used = b.spent.saturating_add(b.base.saturating_sub(here));
        if b.limit == 0 || used < allowed.saturating_mul(share) {
            return on_fresh(|| {
                set_bounds(Bounds {
                    spent: used,
                    ..bounds()
                });
                f()
            });
        }
    }
    f()
}

/// Whether the limit is so near that calling a PHP function would pass it.
pub fn at_limit() -> bool {
    let b = bounds();
    let margin = (RED_ZONE / 4).min(b.base.saturating_sub(b.limit) / 4);
    b.limit != 0 && position() < b.limit.saturating_add(margin)
}

/// Run `f`, which calls into a C library that recurses as deep as its input
/// is nested and runs no PHP code, with at least `room` bytes of stack.
pub fn with_room<R>(room: usize, f: impl FnOnce() -> R) -> R {
    let low = bounds().low;
    if low != 0 && position().saturating_sub(low) >= room {
        return f();
    }
    match corosensei::stack::DefaultStack::new(room.saturating_add(RED_ZONE)) {
        Ok(mut stack) => corosensei::on_stack(&mut stack, f),
        Err(_) => f(),
    }
}

#[cold]
#[inline(never)]
fn on_fresh<R>(f: impl FnOnce() -> R) -> R {
    use corosensei::stack::{DefaultStack, Stack};
    thread_local! {
        /// The stack that ended last, and its size.
        static SPARE: Cell<Option<(usize, DefaultStack)>> = const { Cell::new(None) };
    }
    /// A stack that becomes the spare one.
    struct Kept(usize, Option<DefaultStack>);
    impl Drop for Kept {
        fn drop(&mut self) {
            let spare = self.1.take().map(|s| (self.0, s));
            // (The thread may be ending.)
            let _ = SPARE.try_with(|s| s.set(spare));
        }
    }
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
    // A loop of calls at the depth where a stack ends needs one each time.
    let spare = SPARE.try_with(Cell::take).ok().flatten();
    let stack = match spare.filter(|s| s.0 == size) {
        Some(s) => s.1,
        None => match DefaultStack::new(size) {
            Ok(s) => s,
            Err(_) => return f(),
        },
    };
    let mut stack = Kept(size, Some(stack));
    let base = stack.1.as_ref().expect("just made").base().get();
    let _restore = Restore(old);
    let mut new = Bounds {
        base,
        limit: 0,
        low: low_mark(base, size),
        spent: old.spent,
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
    let stack = stack.1.as_mut().expect("just made");
    corosensei::on_stack(stack, f)
}
