//! The parts of the poll layer that php scripts cannot see by themselves.

use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;

use super::poll_core::{
    timespec_to_ms, BackendType, PollCtx, PollError, HUP, ONESHOT, READ, WRITE,
};
use super::poll_fd_table::FdTable;

fn ts(sec: i64, nsec: i64) -> libc::timespec {
    libc::timespec {
        tv_sec: sec as libc::time_t,
        tv_nsec: nsec as libc::c_long,
    }
}

#[test]
fn timeouts_in_milliseconds_round_up_and_do_not_wrap() {
    assert_eq!(timespec_to_ms(None), -1);
    assert_eq!(timespec_to_ms(Some(&ts(0, 0))), 0);
    assert_eq!(timespec_to_ms(Some(&ts(0, 1))), 1);
    assert_eq!(timespec_to_ms(Some(&ts(2, 1_000_001))), 2002);
    assert_eq!(timespec_to_ms(Some(&ts(158_913_790, 0))), i32::MAX);
}

#[test]
fn fd_table_keeps_the_order_of_adding() {
    let mut t = FdTable::default();
    for fd in [7, 3, 5] {
        t.insert(fd, fd * 10);
    }
    t.remove(3);
    t.insert(3, 31);
    t.insert(7, 71);
    let all: Vec<_> = t.iter().map(|(fd, &e)| (fd, e)).collect();
    assert_eq!(all, [(5, 50), (3, 31), (7, 71)]);
    assert_eq!(t.len(), 3);
}

/// Every backend this system has, over one socket pair.
#[test]
fn backends_add_modify_wait_remove() {
    for backend in BackendType::ALL.into_iter().filter(|b| b.is_available()) {
        let mut ctx = PollCtx::new(backend).unwrap();
        let (a, b) = UnixStream::pair().unwrap();
        let fd = a.as_raw_fd();
        assert_eq!(ctx.add(-1, READ), Err(PollError::Invalid));
        assert_eq!(ctx.remove(fd), Err(PollError::NotFound), "{backend:?}");
        assert_eq!(ctx.suitable_max_events(), 1);
        ctx.add(fd, READ).unwrap();
        assert_eq!(ctx.add(fd, READ), Err(PollError::Exists), "{backend:?}");
        assert_eq!(ctx.wait(8, Some(&ts(0, 1_000_000))).unwrap(), []);

        // read and write are one event
        std::io::Write::write_all(&mut &b, b"x").unwrap();
        ctx.modify(fd, READ | WRITE).unwrap();
        let events = ctx.wait(8, None).unwrap();
        assert_eq!(events.len(), 1, "{backend:?}");
        assert_eq!((events[0].fd, events[0].revents), (fd, READ | WRITE));

        // a one-shot fires once, and can be armed again
        ctx.modify(fd, READ | WRITE | ONESHOT).unwrap();
        assert_eq!(ctx.wait(8, None).unwrap().len(), 1);
        assert_eq!(ctx.wait(8, Some(&ts(0, 0))).unwrap(), [], "{backend:?}");
        if ctx.modify(fd, READ) == Err(PollError::NotFound) {
            ctx.add(fd, READ).unwrap();
        }
        drop(b);
        let events = ctx.wait(1, None).unwrap();
        assert_eq!(events[0].revents & (READ | HUP), READ | HUP, "{backend:?}");
        ctx.remove(fd).unwrap();
        assert_eq!(ctx.wait(1, Some(&ts(0, 0))).unwrap(), []);
    }
}

#[test]
fn a_backend_of_another_system_is_unavailable() {
    assert!(!BackendType::WsaPoll.is_available());
    assert!(!BackendType::EventPorts.supports_et());
    assert!(PollCtx::new(BackendType::WsaPoll).is_err());
    assert!(BackendType::auto().is_available());
}
