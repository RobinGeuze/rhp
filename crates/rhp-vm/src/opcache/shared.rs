//! What the worker processes of one server share of php's shared memory
//! segment. Each process has a cache of its own (a `Program` holds `Rc`s),
//! so only the events that must reach all of them are shared: a restart
//! (`opcache_reset()`) and a forced invalidation. A worker catches up when
//! it starts its next request.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicPtr, AtomicU64, Ordering};

/// The shared page. All zero is its first state.
#[repr(C)]
pub(super) struct Shared {
    /// `ZCSG(restart_pending)`: scheduled, and no request started since.
    pending: AtomicBool,
    /// Restarts scheduled so far.
    scheduled: AtomicU64,
    /// Scripts invalidated so far.
    invalidated: AtomicU64,
    /// `ZCSG(manual_restarts)`.
    manual_restarts: AtomicI64,
    /// `ZCSG(last_restart_time)`.
    last_restart_time: AtomicI64,
}

/// What a worker's cache has caught up with.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Seen {
    pub(super) scheduled: u64,
    pub(super) invalidated: u64,
}

/// The page of this process and the workers it forked, once
/// [`share_with_workers`] ran.
static SHARED: AtomicPtr<Shared> = AtomicPtr::new(std::ptr::null_mut());

/// Share cache restarts with the processes forked after this call.
pub fn share_with_workers() {
    if get().is_some() {
        return;
    }
    // SAFETY: a new anonymous mapping, never unmapped. Zeroed memory is a
    // valid Shared, and a page is large and aligned enough for it.
    unsafe {
        let p = libc::mmap(
            std::ptr::null_mut(),
            std::mem::size_of::<Shared>(),
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED | libc::MAP_ANON,
            -1,
            0,
        );
        if p != libc::MAP_FAILED {
            SHARED.store(p.cast(), Ordering::Release);
        }
    }
}

pub(super) fn get() -> Option<&'static Shared> {
    // SAFETY: null or the mapping, which lives as long as the process and
    // is only used through atomics.
    unsafe { SHARED.load(Ordering::Acquire).as_ref() }
}

impl Shared {
    pub(super) fn pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }

    pub(super) fn seen(&self) -> Seen {
        Seen {
            scheduled: self.scheduled.load(Ordering::Acquire),
            invalidated: self.invalidated.load(Ordering::Acquire),
        }
    }

    /// Schedule a restart: from here on every worker's next request starts
    /// with an empty cache.
    pub(super) fn schedule(&self) {
        self.scheduled.fetch_add(1, Ordering::AcqRel);
        self.pending.store(true, Ordering::Release);
    }

    /// A request starts, so a scheduled restart happens. True for the one
    /// request it happens in.
    pub(super) fn restart(&self, request_time: i64) -> bool {
        if !self.pending.swap(false, Ordering::AcqRel) {
            return false;
        }
        self.manual_restarts.fetch_add(1, Ordering::AcqRel);
        let last = self.last_restart_time.load(Ordering::Acquire);
        self.last_restart_time
            .store(request_time.max(last + 1), Ordering::Release);
        true
    }

    /// A script was invalidated: the other workers must not serve it.
    pub(super) fn invalidate(&self, seen: &mut Seen) {
        let old = self.invalidated.fetch_add(1, Ordering::AcqRel);
        // The caller's own cache is up to date, unless others got ahead.
        if seen.invalidated == old {
            seen.invalidated = old + 1;
        }
    }

    /// (`manual_restarts`, `last_restart_time`).
    pub(super) fn restarts(&self) -> (i64, i64) {
        (
            self.manual_restarts.load(Ordering::Acquire),
            self.last_restart_time.load(Ordering::Acquire),
        )
    }
}
