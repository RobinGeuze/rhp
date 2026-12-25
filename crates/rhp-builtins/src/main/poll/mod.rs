//! php-src's main/poll/ (new in php 8.6) and ext/standard/io_poll.c, its
//! only user: polling contexts over kqueue, epoll or poll(2), and the
//! `Io\Poll` classes.
//!
//! | file | php-src |
//! |---|---|
//! | `poll_core.rs` | poll_core.c, php_poll_internal.h |
//! | `poll_fd_table.rs` | poll_fd_table.c |
//! | `poll_backend_*.rs` | poll_backend_kqueue.c, _epoll.c, _poll.c |
//! | `io_poll.rs`, `prelude.php` | ext/standard/io_poll.c and its stub, with poll_handle.c |
//!
//! Everything but `io_poll.rs` is system calls only and knows nothing of
//! the engine: a backend can be type-checked for a target by itself.
//!
//! Where C hands the kernel a pointer to the watcher, the backends here
//! hand it the descriptor and the context looks the watcher up by it: the
//! two are registered and removed together.

pub mod io_poll;
#[cfg(target_os = "linux")]
mod poll_backend_epoll;
#[cfg(target_os = "macos")]
mod poll_backend_kqueue;
mod poll_backend_poll;
mod poll_core;
mod poll_fd_table;

#[cfg(test)]
mod tests;
