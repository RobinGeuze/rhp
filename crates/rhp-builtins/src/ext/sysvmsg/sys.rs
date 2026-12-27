//! <sys/msg.h>, which the libc crate does not have for macOS.

#[cfg(not(target_os = "macos"))]
pub(super) use libc::{msgctl, msgget, msgrcv, msgsnd, msqid_ds, MSG_NOERROR};

#[cfg(not(target_os = "macos"))]
pub(super) const MSG_EXCEPT: Option<libc::c_int> = Some(libc::MSG_EXCEPT);

#[cfg(target_os = "macos")]
pub(super) use macos::*;

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{c_int, c_long, c_ulong, c_void};

    pub const MSG_NOERROR: c_int = 0o10000;
    pub const MSG_EXCEPT: Option<c_int> = None;

    /// `struct __msqid_ds_new`
    #[allow(non_camel_case_types)]
    #[repr(C, packed(4))]
    #[derive(Clone, Copy)]
    pub struct msqid_ds {
        pub msg_perm: libc::ipc_perm,
        msg_first: i32,
        msg_last: i32,
        msg_cbytes: c_ulong,
        pub msg_qnum: c_ulong,
        pub msg_qbytes: c_ulong,
        pub msg_lspid: libc::pid_t,
        pub msg_lrpid: libc::pid_t,
        pub msg_stime: libc::time_t,
        msg_pad1: i32,
        pub msg_rtime: libc::time_t,
        msg_pad2: i32,
        pub msg_ctime: libc::time_t,
        msg_pad3: i32,
        msg_pad4: [i32; 4],
    }

    extern "C" {
        pub fn msgget(key: libc::key_t, msgflg: c_int) -> c_int;
        pub fn msgctl(msqid: c_int, cmd: c_int, buf: *mut msqid_ds) -> c_int;
        pub fn msgsnd(msqid: c_int, msgp: *const c_void, msgsz: usize, msgflg: c_int) -> c_int;
        pub fn msgrcv(
            msqid: c_int,
            msgp: *mut c_void,
            msgsz: usize,
            msgtyp: c_long,
            msgflg: c_int,
        ) -> isize;
    }
}
