//! php-src's main/poll/poll_backend_kqueue.c: kqueue(2). Contexts report
//! grouped events only (php's PHP_POLL_FLAG_RAW_EVENTS has no user).

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::ptr::{null, null_mut};

use rustc_hash::FxHashMap;

use super::poll_core::{
    current_error, errno, Backend, PollError, PollEvent, ERROR, ET, HUP, ONESHOT, READ, WRITE,
};

/// What a registered descriptor's one-shot filters are up to
/// (`KQUEUE_FD_*`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tracking {
    Present,
    /// Has both read and write as one-shot filters.
    OneshotComplete,
    /// The read filter fired: the write one has to go.
    GarbageRead,
    /// The write filter fired: the read one has to go.
    GarbageWrite,
}

/// `kqueue_backend_data_t`.
pub struct Kqueue {
    kqueue: OwnedFd,
    events: Vec<libc::kevent>,
    /// Filters, not descriptors: each is an event of its own.
    filter_count: i64,
    tracking: FxHashMap<RawFd, Tracking>,
}

fn create() -> Option<OwnedFd> {
    // SAFETY: a new descriptor, owned from here on.
    unsafe {
        let fd = libc::kqueue();
        (fd >= 0).then(|| OwnedFd::from_raw_fd(fd))
    }
}

pub fn is_available() -> bool {
    create().is_some()
}

/// `EV_SET`.
fn change(fd: RawFd, filter: i16, flags: u16) -> libc::kevent {
    libc::kevent {
        ident: fd as usize,
        filter,
        flags,
        fflags: 0,
        data: 0,
        udata: null_mut(),
    }
}

/// The filters `events` ask for.
fn adds(fd: RawFd, events: u32) -> Vec<libc::kevent> {
    let mut flags = libc::EV_ADD | libc::EV_ENABLE;
    if events & ONESHOT != 0 {
        flags |= libc::EV_ONESHOT;
    }
    if events & ET != 0 {
        flags |= libc::EV_CLEAR;
    }
    [(READ, libc::EVFILT_READ), (WRITE, libc::EVFILT_WRITE)]
        .into_iter()
        .filter(|&(e, _)| events & e != 0)
        .map(|(_, filter)| change(fd, filter, flags))
        .collect()
}

fn tracking_of(events: u32) -> Tracking {
    let both = READ | WRITE | ONESHOT;
    if events & both == both {
        Tracking::OneshotComplete
    } else {
        Tracking::Present
    }
}

impl Kqueue {
    pub fn new() -> Result<Kqueue, PollError> {
        Ok(Kqueue {
            kqueue: create().ok_or_else(current_error)?,
            events: Vec::with_capacity(64),
            filter_count: 0,
            tracking: FxHashMap::default(),
        })
    }

    /// Apply changes, without waiting for events.
    fn apply(&self, changes: &[libc::kevent]) -> bool {
        // SAFETY: `changes` holds that many, and no event is asked for.
        unsafe {
            libc::kevent(
                self.kqueue.as_raw_fd(),
                changes.as_ptr(),
                changes.len() as i32,
                null_mut(),
                0,
                null(),
            ) != -1
        }
    }

    /// Delete both filters of `fd`; how many there were.
    fn delete_filters(&self, fd: RawFd) -> Result<i64, PollError> {
        let mut deleted = 0;
        for filter in [libc::EVFILT_READ, libc::EVFILT_WRITE] {
            if self.apply(&[change(fd, filter, libc::EV_DELETE)]) {
                deleted += 1;
            } else if errno() != libc::ENOENT {
                return Err(current_error());
            }
        }
        Ok(deleted)
    }

    /// Up to `slots` events into `self.events`.
    fn retrieve(&mut self, slots: usize, timeout: Option<&libc::timespec>) -> bool {
        self.events.clear();
        debug_assert!(slots <= self.events.capacity());
        // SAFETY: there is room for `slots` events, and the kernel says how
        // many it wrote.
        unsafe {
            let n = libc::kevent(
                self.kqueue.as_raw_fd(),
                null(),
                0,
                self.events.as_mut_ptr(),
                i32::try_from(slots).unwrap_or(i32::MAX),
                timeout.map_or(null(), std::ptr::from_ref),
            );
            if n >= 0 {
                self.events.set_len(n as usize);
            }
            n >= 0
        }
    }

    /// Delete the filters left of descriptors whose other one-shot filter
    /// fired.
    fn collect_garbage(&mut self) {
        let garbage: Vec<(RawFd, i16)> = self
            .tracking
            .iter()
            .filter_map(|(&fd, t)| match t {
                Tracking::GarbageRead => Some((fd, libc::EVFILT_WRITE)),
                Tracking::GarbageWrite => Some((fd, libc::EVFILT_READ)),
                _ => None,
            })
            .collect();
        for (fd, filter) in garbage {
            if self.apply(&[change(fd, filter, libc::EV_DELETE)]) {
                self.filter_count -= 1;
            }
            self.tracking.remove(&fd);
        }
    }
}

impl Backend for Kqueue {
    fn add(&mut self, fd: RawFd, events: u32) -> Result<(), PollError> {
        if self.tracking.contains_key(&fd) {
            return Err(PollError::Exists);
        }
        let changes = adds(fd, events);
        if !changes.is_empty() {
            if !self.apply(&changes) {
                return Err(current_error());
            }
            self.filter_count += changes.len() as i64;
            self.tracking.insert(fd, tracking_of(events));
        }
        Ok(())
    }

    fn modify(&mut self, fd: RawFd, events: u32) -> Result<(), PollError> {
        let changes = adds(fd, events);
        let deleted = self.delete_filters(fd)?;
        if !changes.is_empty() && !self.apply(&changes) {
            return Err(current_error());
        }
        if !changes.is_empty() {
            self.filter_count += changes.len() as i64 - deleted;
            self.tracking.insert(fd, tracking_of(events));
        } else if deleted > 0 {
            self.filter_count -= deleted;
            self.tracking.remove(&fd);
        }
        Ok(())
    }

    fn remove(&mut self, fd: RawFd) -> Result<(), PollError> {
        let deleted = self.delete_filters(fd)?;
        self.tracking.remove(&fd);
        if deleted == 0 {
            return Err(PollError::NotFound);
        }
        self.filter_count -= deleted;
        Ok(())
    }

    /// kqueue reports each filter by itself, so a descriptor that is both
    /// readable and writable merges into one entry and a round can fill
    /// fewer than `max_events` while more is pending: rounds that do not
    /// wait top it up, each asking only for the entries still free.
    fn wait(
        &mut self,
        max_events: usize,
        timeout: Option<&libc::timespec>,
    ) -> Result<Vec<PollEvent>, PollError> {
        // (what is not retrieved stays pending in the kqueue)
        self.events.clear();
        self.events
            .try_reserve_exact(max_events)
            .map_err(|_| PollError::NoMem)?;
        let zero = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        let mut round_timeout = timeout;
        let mut out: Vec<PollEvent> = Vec::new();
        // The entry of each descriptor (C looks through them all).
        let mut entries: FxHashMap<RawFd, usize> = FxHashMap::default();
        let mut garbage = false;
        loop {
            let slots = max_events - out.len();
            if !self.retrieve(slots, round_timeout) {
                if !out.is_empty() {
                    // deliver what was gathered
                    break;
                }
                return Err(current_error());
            }
            let known = out.len();
            for e in &self.events {
                let fd = e.ident as RawFd;
                let oneshot = e.flags & libc::EV_ONESHOT != 0;
                if oneshot {
                    self.filter_count -= 1;
                }
                let mut revents = match e.filter {
                    libc::EVFILT_READ => READ,
                    libc::EVFILT_WRITE => WRITE,
                    _ => 0,
                };
                if e.flags & libc::EV_EOF != 0 {
                    revents |= HUP;
                }
                if e.flags & libc::EV_ERROR != 0 {
                    revents |= ERROR;
                }
                if let Some(&at) = entries.get(&fd) {
                    out[at].revents |= revents;
                    if oneshot {
                        // both filters fired, and are gone from the kqueue
                        self.tracking.remove(&fd);
                    }
                    continue;
                }
                entries.insert(fd, out.len());
                out.push(PollEvent { fd, revents });
                if oneshot {
                    if let Some(t) = self.tracking.get_mut(&fd) {
                        if *t == Tracking::OneshotComplete {
                            *t = match revents & READ {
                                0 => Tracking::GarbageWrite,
                                _ => Tracking::GarbageRead,
                            };
                            garbage = true;
                        }
                    }
                }
            }
            // A partial round: nothing is left, or the time is up. A full
            // one without a new descriptor: level-triggered events again.
            if self.events.len() < slots || out.len() == max_events || out.len() == known {
                break;
            }
            round_timeout = Some(&zero);
        }
        if garbage {
            self.collect_garbage();
        }
        Ok(out)
    }

    /// Every filter counts: one wait can then retrieve all that is pending.
    fn suitable_max_events(&self) -> usize {
        usize::try_from(self.filter_count).unwrap_or(0).max(1)
    }

    fn events_block(&self, max_events: usize) -> (usize, usize) {
        let size = std::mem::size_of::<libc::kevent>();
        let old = self.events.capacity();
        (old * size, max_events.max(old).saturating_mul(size))
    }
}
