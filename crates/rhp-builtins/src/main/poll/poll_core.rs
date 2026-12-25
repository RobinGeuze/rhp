//! php-src's main/poll/poll_core.c and php_poll_internal.h: the event
//! bits, the errors, the backends and the context over one of them.
//!
//! C keeps a context's last error in `ctx->last_error`; here every call
//! returns it.

use std::os::fd::RawFd;
use std::sync::OnceLock;

/// `PHP_POLL_*`: bit `n` is the `n`th case of `Io\Poll\Event`.
pub const READ: u32 = 0x01;
pub const WRITE: u32 = 0x02;
pub const ERROR: u32 = 0x04;
pub const HUP: u32 = 0x08;
pub const RDHUP: u32 = 0x10;
pub const ONESHOT: u32 = 0x20;
/// Edge-triggered.
pub const ET: u32 = 0x40;

/// `php_poll_error`: the code a `FailedPollOperationException` carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PollError {
    None = 0,
    System,
    NoMem,
    Invalid,
    Exists,
    NotFound,
    Timeout,
    Interrupted,
    Permission,
    TooBig,
    Again,
    NoSupport,
}

/// `php_poll_errno_to_error`.
fn errno_to_error(err: i32) -> PollError {
    // (EWOULDBLOCK is EAGAIN, and EOPNOTSUPP ENOTSUP, on some systems)
    match err {
        0 => PollError::None,
        libc::ENOMEM => PollError::NoMem,
        libc::EINVAL | libc::EBADF => PollError::Invalid,
        libc::EEXIST => PollError::Exists,
        libc::ENOENT => PollError::NotFound,
        libc::ETIME | libc::ETIMEDOUT => PollError::Timeout,
        libc::EINTR => PollError::Interrupted,
        libc::EACCES | libc::EPERM => PollError::Permission,
        libc::EMFILE | libc::ENFILE => PollError::TooBig,
        libc::EAGAIN => PollError::Again,
        libc::ENOSYS => PollError::NoSupport,
        e if e == libc::ENOTSUP || e == libc::EOPNOTSUPP => PollError::NoSupport,
        _ => PollError::System,
    }
}

pub(super) fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// `php_poll_set_current_errno_error`.
pub(super) fn current_error() -> PollError {
    errno_to_error(errno())
}

/// `php_poll_timespec_to_ms`; `None` waits for good.
pub(super) fn timespec_to_ms(timeout: Option<&libc::timespec>) -> i32 {
    let Some(t) = timeout else { return -1 };
    // Capped: a timeout that long is as good as none.
    if t.tv_sec >= (i64::from(i32::MAX) - 1000) / 1000 {
        return i32::MAX;
    }
    // Rounded up, not to return too early.
    (t.tv_sec * 1000 + (t.tv_nsec + 999_999) / 1_000_000) as i32
}

/// `php_poll_event`: what happened on a descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PollEvent {
    pub fd: RawFd,
    pub revents: u32,
}

/// `php_poll_backend_type`: the cases of `Io\Poll\Backend` after `Auto`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendType {
    Poll,
    Epoll,
    Kqueue,
    EventPorts,
    WsaPoll,
}

impl BackendType {
    /// In the order `getAvailableBackends()` lists them.
    pub const ALL: [BackendType; 5] = [
        BackendType::Poll,
        BackendType::Epoll,
        BackendType::Kqueue,
        BackendType::EventPorts,
        BackendType::WsaPoll,
    ];

    /// The name of its enum case (`php_io_poll_backend_type_to_name`).
    pub fn name(self) -> &'static str {
        match self {
            BackendType::Poll => "Poll",
            BackendType::Epoll => "Epoll",
            BackendType::Kqueue => "Kqueue",
            BackendType::EventPorts => "EventPorts",
            BackendType::WsaPoll => "WSAPoll",
        }
    }

    /// Whether php's `registered_backends` has it. Module startup fills
    /// that list with what the system offers; here it is asked at the first
    /// use, when the process may have run out of descriptors.
    pub fn is_registered(self) -> bool {
        static NATIVE: OnceLock<bool> = OnceLock::new();
        let native = || {
            *NATIVE.get_or_init(|| {
                self.is_available() || matches!(errno(), libc::EMFILE | libc::ENFILE | libc::ENOMEM)
            })
        };
        match self {
            BackendType::Poll => true,
            #[cfg(target_os = "linux")]
            BackendType::Epoll => native(),
            #[cfg(target_os = "macos")]
            BackendType::Kqueue => native(),
            _ => false,
        }
    }

    /// `php_poll_is_backend_available`: asks the system again.
    pub fn is_available(self) -> bool {
        match self {
            BackendType::Poll => true,
            #[cfg(target_os = "linux")]
            BackendType::Epoll => super::poll_backend_epoll::is_available(),
            #[cfg(target_os = "macos")]
            BackendType::Kqueue => super::poll_backend_kqueue::is_available(),
            _ => false,
        }
    }

    /// `php_poll_backend_supports_edge_triggering`.
    pub fn supports_et(self) -> bool {
        self != BackendType::Poll && self.is_registered()
    }

    /// What `Backend::Auto` stands for: the best one there is.
    pub fn auto() -> BackendType {
        [BackendType::Kqueue, BackendType::Epoll]
            .into_iter()
            .find(|b| b.is_registered())
            .unwrap_or(BackendType::Poll)
    }
}

/// `php_poll_backend_ops`.
pub(super) trait Backend {
    fn add(&mut self, fd: RawFd, events: u32) -> Result<(), PollError>;
    fn modify(&mut self, fd: RawFd, events: u32) -> Result<(), PollError>;
    fn remove(&mut self, fd: RawFd) -> Result<(), PollError>;
    /// At most `max_events` (more than 0) of them.
    fn wait(
        &mut self,
        max_events: usize,
        timeout: Option<&libc::timespec>,
    ) -> Result<Vec<PollEvent>, PollError>;
    /// `get_suitable_max_events`.
    fn suitable_max_events(&self) -> usize;
    /// The size of the block the kernel's events go to, now and in a
    /// [`Backend::wait`] for `max_events`.
    fn events_block(&self, _max_events: usize) -> (usize, usize) {
        (0, 0)
    }
}

/// `php_poll_ctx`.
pub struct PollCtx {
    pub backend: BackendType,
    ops: Box<dyn Backend>,
}

impl PollCtx {
    /// `php_poll_create`, `php_poll_init`: on a registered `backend`.
    pub fn new(backend: BackendType) -> Result<PollCtx, PollError> {
        let ops: Box<dyn Backend> = match backend {
            #[cfg(target_os = "linux")]
            BackendType::Epoll => Box::new(super::poll_backend_epoll::Epoll::new()?),
            #[cfg(target_os = "macos")]
            BackendType::Kqueue => Box::new(super::poll_backend_kqueue::Kqueue::new()?),
            BackendType::Poll => Box::<super::poll_backend_poll::Poll>::default(),
            _ => return Err(PollError::NoSupport),
        };
        Ok(PollCtx { backend, ops })
    }

    /// `php_poll_add`.
    pub fn add(&mut self, fd: RawFd, events: u32) -> Result<(), PollError> {
        if fd < 0 {
            return Err(PollError::Invalid);
        }
        self.ops.add(fd, events)
    }

    /// `php_poll_modify`.
    pub fn modify(&mut self, fd: RawFd, events: u32) -> Result<(), PollError> {
        if fd < 0 {
            return Err(PollError::Invalid);
        }
        self.ops.modify(fd, events)
    }

    /// `php_poll_remove`.
    pub fn remove(&mut self, fd: RawFd) -> Result<(), PollError> {
        if fd < 0 {
            return Err(PollError::Invalid);
        }
        self.ops.remove(fd)
    }

    /// `php_poll_wait`; `None` waits until something happens.
    pub fn wait(
        &mut self,
        max_events: usize,
        timeout: Option<&libc::timespec>,
    ) -> Result<Vec<PollEvent>, PollError> {
        if max_events == 0 {
            return Err(PollError::Invalid);
        }
        self.ops.wait(max_events, timeout)
    }

    /// `php_poll_get_suitable_max_events`.
    pub fn suitable_max_events(&self) -> usize {
        self.ops.suitable_max_events()
    }

    /// See [`Backend::events_block`].
    pub fn events_block(&self, max_events: usize) -> (usize, usize) {
        self.ops.events_block(max_events)
    }
}
