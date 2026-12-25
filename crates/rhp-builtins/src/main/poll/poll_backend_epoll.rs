//! php-src's main/poll/poll_backend_epoll.c: epoll(7).

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};

use super::poll_core::{
    current_error, errno, timespec_to_ms, Backend, PollError, PollEvent, ERROR, ET, HUP, ONESHOT,
    RDHUP, READ, WRITE,
};

/// Cleared when the running kernel has no epoll_pwait2 (before 5.11).
static PWAIT2_AVAILABLE: AtomicBool = AtomicBool::new(true);

/// `epoll_backend_data_t`.
pub struct Epoll {
    epoll: OwnedFd,
    events: Vec<libc::epoll_event>,
    fd_count: usize,
}

const EVENTS: [(u32, i32); 7] = [
    (READ, libc::EPOLLIN),
    (WRITE, libc::EPOLLOUT),
    (ERROR, libc::EPOLLERR),
    (HUP, libc::EPOLLHUP),
    (RDHUP, libc::EPOLLRDHUP),
    (ONESHOT, libc::EPOLLONESHOT),
    (ET, libc::EPOLLET),
];

fn events_to_native(events: u32) -> u32 {
    EVENTS
        .into_iter()
        .filter(|&(e, _)| events & e != 0)
        .fold(0, |n, (_, native)| n | native as u32)
}

fn events_from_native(native: u32) -> u32 {
    EVENTS
        .into_iter()
        .filter(|&(e, n)| e & (ONESHOT | ET) == 0 && native & n as u32 != 0)
        .fold(0, |e, (event, _)| e | event)
}

fn create() -> Option<OwnedFd> {
    // SAFETY: a new descriptor, owned from here on.
    unsafe {
        let fd = libc::epoll_create1(libc::EPOLL_CLOEXEC);
        (fd >= 0).then(|| OwnedFd::from_raw_fd(fd))
    }
}

pub fn is_available() -> bool {
    create().is_some()
}

/// epoll_pwait2(2), called as such: glibc has it only since 2.35.
fn epoll_pwait2(
    epoll: RawFd,
    events: *mut libc::epoll_event,
    max_events: i32,
    timeout: Option<&libc::timespec>,
) -> i32 {
    let timeout = timeout.map(|t| [i64::from(t.tv_sec), i64::from(t.tv_nsec)]);
    // SAFETY: `events` has room for `max_events`, the timeout is a
    // __kernel_timespec (two 64-bit numbers) or null, and so is the mask.
    unsafe {
        libc::syscall(
            libc::SYS_epoll_pwait2,
            libc::c_long::from(epoll),
            events,
            libc::c_long::from(max_events),
            timeout.as_ref().map_or(std::ptr::null(), |t| t.as_ptr()),
            std::ptr::null::<libc::sigset_t>(),
            0 as libc::size_t,
        ) as i32
    }
}

impl Epoll {
    pub fn new() -> Result<Epoll, PollError> {
        Ok(Epoll {
            epoll: create().ok_or_else(current_error)?,
            events: Vec::with_capacity(64),
            fd_count: 0,
        })
    }

    fn ctl(&self, op: i32, fd: RawFd, events: u32) -> bool {
        let mut ev = libc::epoll_event {
            events: events_to_native(events),
            u64: fd as u64,
        };
        // SAFETY: a valid event (EPOLL_CTL_DEL ignores it).
        unsafe { libc::epoll_ctl(self.epoll.as_raw_fd(), op, fd, &mut ev) != -1 }
    }
}

impl Backend for Epoll {
    fn add(&mut self, fd: RawFd, events: u32) -> Result<(), PollError> {
        if !self.ctl(libc::EPOLL_CTL_ADD, fd, events) {
            // EPERM: the file does not implement polling (regular files,
            // devices such as /dev/null).
            return Err(match errno() {
                libc::EPERM => PollError::NoSupport,
                _ => current_error(),
            });
        }
        self.fd_count += 1;
        Ok(())
    }

    fn modify(&mut self, fd: RawFd, events: u32) -> Result<(), PollError> {
        if !self.ctl(libc::EPOLL_CTL_MOD, fd, events) {
            return Err(current_error());
        }
        Ok(())
    }

    fn remove(&mut self, fd: RawFd) -> Result<(), PollError> {
        if !self.ctl(libc::EPOLL_CTL_DEL, fd, 0) {
            return Err(current_error());
        }
        self.fd_count = self.fd_count.saturating_sub(1);
        Ok(())
    }

    fn wait(
        &mut self,
        max_events: usize,
        timeout: Option<&libc::timespec>,
    ) -> Result<Vec<PollEvent>, PollError> {
        self.events.clear();
        self.events
            .try_reserve_exact(max_events)
            .map_err(|_| PollError::NoMem)?;
        let (epoll, events) = (self.epoll.as_raw_fd(), self.events.as_mut_ptr());
        let max = i32::try_from(max_events).unwrap_or(i32::MAX);
        let mut n = -1;
        if PWAIT2_AVAILABLE.load(Ordering::Relaxed) {
            n = epoll_pwait2(epoll, events, max, timeout);
            if n < 0 && matches!(errno(), libc::ENOSYS | libc::ENOTSUP) {
                PWAIT2_AVAILABLE.store(false, Ordering::Relaxed);
            }
        }
        if !PWAIT2_AVAILABLE.load(Ordering::Relaxed) {
            // SAFETY: `events` has room for `max`.
            n = unsafe { libc::epoll_wait(epoll, events, max, timespec_to_ms(timeout)) };
        }
        if n < 0 {
            return Err(current_error());
        }
        // SAFETY: the kernel filled that many.
        unsafe { self.events.set_len(n as usize) };
        Ok(self
            .events
            .iter()
            .map(|e| PollEvent {
                fd: e.u64 as RawFd,
                revents: events_from_native(e.events),
            })
            .collect())
    }

    fn suitable_max_events(&self) -> usize {
        self.fd_count.max(1)
    }

    fn events_block(&self, max_events: usize) -> (usize, usize) {
        let size = std::mem::size_of::<libc::epoll_event>();
        let old = self.events.capacity();
        (old * size, max_events.max(old).saturating_mul(size))
    }
}
