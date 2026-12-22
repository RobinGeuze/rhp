//! main/php_open_temporary_file.c's tracked temporary files: uploads, a
//! request body moved to disk and the files behind temporary streams go
//! when the process ends without a request shutdown (the hard timeout,
//! the hard memory limit), php's `zend_on_hard_exit`.
//!
//! The list belongs to the process (php's ZTS list), since `_exit` ends
//! every thread. The hard timeout's signal handler walks it without the
//! lock, so every change is a single pointer store.

use std::ffi::CString;
use std::sync::atomic::{compiler_fence, AtomicPtr, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// A tracked file; the list owns it.
struct Tracked {
    next: AtomicPtr<Tracked>,
    path: CString,
}

static FILES: AtomicPtr<Tracked> = AtomicPtr::new(std::ptr::null_mut());
/// Held while the list changes, not while the exit hook reads it.
static CHANGES: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    CHANGES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// php_track_temporary_file: `path` (absolute) is deleted on a hard exit,
/// until [`untrack`].
pub fn track(path: &[u8]) {
    let Ok(path) = CString::new(path) else {
        return;
    };
    let _guard = lock();
    let file = Box::new(Tracked {
        next: AtomicPtr::new(FILES.load(Ordering::Relaxed)),
        path,
    });
    // Linked once it is filled in.
    FILES.store(Box::into_raw(file), Ordering::Release);
}

/// php_untrack_temporary_file: the file is gone, or somebody else's now.
pub fn untrack(path: &[u8]) {
    let _guard = lock();
    let mut link = &FILES;
    loop {
        let p = link.load(Ordering::Relaxed);
        if p.is_null() {
            return;
        }
        // SAFETY: a linked node is live, and only the lock's holder
        // unlinks and frees one.
        let file = unsafe { &*p };
        if file.path.as_bytes() == path {
            link.store(file.next.load(Ordering::Relaxed), Ordering::Release);
            compiler_fence(Ordering::SeqCst);
            // SAFETY: `track` boxed it, and nothing links to it any more.
            // The signal handler runs only in a process with one engine
            // thread, so it cannot be reading the list now.
            drop(unsafe { Box::from_raw(p) });
            return;
        }
        link = &file.next;
    }
}

/// php_unlink_tracked_temporary_files, called right before a hard exit:
/// async-signal-safe (no lock, no allocation).
pub fn unlink_tracked() {
    let mut p = FILES.load(Ordering::Acquire);
    while !p.is_null() {
        // SAFETY: see `untrack`; the process is about to end.
        let file = unsafe { &*p };
        // SAFETY: a live C string.
        unsafe { libc::unlink(file.path.as_ptr()) };
        p = file.next.load(Ordering::Acquire);
    }
}

#[cfg(test)]
mod tests;
