//! php-src's main/poll/poll_backend_poll.c: poll(2).

use std::os::fd::RawFd;

use super::poll_core::{
    current_error, timespec_to_ms, Backend, PollError, PollEvent, ERROR, ET, HUP, ONESHOT, READ,
    WRITE,
};
use super::poll_fd_table::FdTable;

/// `poll_backend_data_t`: the requested events by descriptor.
#[derive(Default)]
pub struct Poll {
    fds: FdTable<u32>,
}

fn events_to_native(events: u32) -> i16 {
    [
        (READ, libc::POLLIN),
        (WRITE, libc::POLLOUT),
        (ERROR, libc::POLLERR),
        (HUP, libc::POLLHUP),
    ]
    .into_iter()
    .filter(|&(e, _)| events & e != 0)
    .fold(0, |n, (_, native)| n | native)
}

fn events_from_native(native: i16) -> u32 {
    [
        (libc::POLLIN, READ),
        (libc::POLLOUT, WRITE),
        (libc::POLLERR, ERROR),
        (libc::POLLHUP, HUP),
    ]
    .into_iter()
    .filter(|&(n, _)| native & n != 0)
    .fold(0, |e, (_, event)| e | event)
}

impl Backend for Poll {
    fn add(&mut self, fd: RawFd, events: u32) -> Result<(), PollError> {
        if events & ET != 0 {
            return Err(PollError::NoSupport);
        }
        if self.fds.get(fd).is_some() {
            return Err(PollError::Exists);
        }
        self.fds.insert(fd, events);
        Ok(())
    }

    fn modify(&mut self, fd: RawFd, events: u32) -> Result<(), PollError> {
        if events & ET != 0 {
            return Err(PollError::NoSupport);
        }
        *self.fds.get_mut(fd).ok_or(PollError::NotFound)? = events;
        Ok(())
    }

    fn remove(&mut self, fd: RawFd) -> Result<(), PollError> {
        self.fds.remove(fd).map(|_| ()).ok_or(PollError::NotFound)
    }

    fn wait(
        &mut self,
        max_events: usize,
        timeout: Option<&libc::timespec>,
    ) -> Result<Vec<PollEvent>, PollError> {
        if self.fds.len() == 0 {
            if let Some(t) = timeout.filter(|t| t.tv_sec > 0 || t.tv_nsec > 0) {
                // SAFETY: a valid timespec, and no remainder asked for.
                unsafe { libc::nanosleep(t, std::ptr::null_mut()) };
            }
            return Ok(Vec::new());
        }
        let mut fds: Vec<libc::pollfd> = self
            .fds
            .iter()
            .map(|(fd, &events)| libc::pollfd {
                fd,
                events: events_to_native(events),
                revents: 0,
            })
            .collect();
        // SAFETY: `fds` holds that many entries.
        let n = unsafe {
            libc::poll(
                fds.as_mut_ptr(),
                fds.len() as libc::nfds_t,
                timespec_to_ms(timeout),
            )
        };
        if n < 0 {
            return Err(current_error());
        }
        let mut out = Vec::new();
        for p in fds.iter().filter(|p| p.revents != 0) {
            if out.len() == max_events {
                break;
            }
            if p.revents & libc::POLLNVAL != 0 {
                // no descriptor any more: dropped, and not reported
                self.fds.remove(p.fd);
                continue;
            }
            out.push(PollEvent {
                fd: p.fd,
                revents: events_from_native(p.revents),
            });
        }
        for e in out.iter().filter(|e| e.revents != 0) {
            if self.fds.get(e.fd).is_some_and(|ev| ev & ONESHOT != 0) {
                self.fds.remove(e.fd);
            }
        }
        Ok(out)
    }

    fn suitable_max_events(&self) -> usize {
        self.fds.len().max(1)
    }
}
