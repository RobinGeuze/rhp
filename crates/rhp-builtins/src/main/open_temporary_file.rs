//! php's main/php_open_temporary_file.c, the tracked part: the temporary
//! files a hard exit (the hard memory limit, the hard timeout) would leave
//! behind, removed by `zend_on_hard_exit` before `_exit()`.
//!
//! The hard timeout exits from a signal handler, so the list is walked
//! without a lock: nodes are never freed (an untracked one is used again),
//! and each change is a single pointer store.

use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::Mutex;

struct Tracked {
    /// The path (a `CString`), or null: a free node.
    path: AtomicPtr<libc::c_char>,
    next: *const Tracked,
}

static TRACKED: AtomicPtr<Tracked> = AtomicPtr::new(std::ptr::null_mut());
/// Held to change the list or to look at a path (not by the handler).
static LOCK: Mutex<()> = Mutex::new(());

fn nodes() -> impl Iterator<Item = &'static Tracked> {
    // SAFETY: nodes are leaked boxes, linked once before they are published.
    let mut cur = unsafe { TRACKED.load(Ordering::Acquire).as_ref() };
    std::iter::from_fn(move || {
        let n = cur?;
        cur = unsafe { n.next.as_ref() };
        Some(n)
    })
}

/// php_track_temporary_file.
pub fn track(path: &[u8]) {
    let Ok(c) = CString::new(path) else {
        return;
    };
    let p = c.into_raw();
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = nodes().find(|n| n.path.load(Ordering::Relaxed).is_null()) {
        n.path.store(p, Ordering::Release);
        return;
    }
    let n = Box::new(Tracked {
        path: AtomicPtr::new(p),
        next: TRACKED.load(Ordering::Relaxed),
    });
    TRACKED.store(Box::into_raw(n), Ordering::Release);
}

/// php_untrack_temporary_file.
pub fn untrack(path: &[u8]) {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for n in nodes() {
        let p = n.path.load(Ordering::Relaxed);
        // SAFETY: a non-null path is a live CString: only this function,
        // under the lock, frees one.
        if !p.is_null() && unsafe { CStr::from_ptr(p) }.to_bytes() == path {
            n.path.store(std::ptr::null_mut(), Ordering::SeqCst);
            drop(unsafe { CString::from_raw(p) });
            return;
        }
    }
}

/// Remove a tracked file.
pub fn remove(path: &[u8]) {
    let _ = std::fs::remove_file(crate::zend::virtual_cwd::os_path(path));
    untrack(path);
}

/// php_unlink_tracked_temporary_files, from the hard timeout's handler:
/// only async-signal-safe calls. That timer exists only where one thread
/// runs PHP.
pub(crate) fn unlink_tracked_in_handler() {
    for n in nodes() {
        let p = n.path.load(Ordering::Acquire);
        if !p.is_null() {
            // SAFETY: unlink(2) on a NUL-terminated path.
            unsafe { libc::unlink(p) };
        }
    }
}

/// php_unlink_tracked_temporary_files before a hard memory limit's exit:
/// the lock is kept, so other threads add no more files.
pub fn unlink_tracked() {
    std::mem::forget(LOCK.lock().unwrap_or_else(|e| e.into_inner()));
    unlink_tracked_in_handler();
}

#[cfg(test)]
mod tests {
    #[test]
    fn untracked_files_stay() {
        let dir = std::env::temp_dir();
        let name = |s: &str| dir.join(format!("rhp-track-{}-{s}", std::process::id()));
        let paths = [name("a"), name("b")];
        for p in &paths {
            std::fs::write(p, b"x").unwrap();
            super::track(p.to_str().unwrap().as_bytes());
        }
        super::untrack(paths[0].to_str().unwrap().as_bytes());
        super::unlink_tracked_in_handler();
        assert!(paths[0].exists() && !paths[1].exists());
        super::untrack(paths[1].to_str().unwrap().as_bytes());
        std::fs::remove_file(&paths[0]).unwrap();
    }
}
