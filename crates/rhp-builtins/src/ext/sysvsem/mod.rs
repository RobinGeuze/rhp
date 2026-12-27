//! ext/sysvsem: the port of sysvsem.c.
//!
//! Each semaphore consists of three semaphores allocated as a unit under the
//! same key: the actual one, set to `$max_acquire` and decremented as
//! processes acquire it; the number of processes that use it, of which the
//! first sets the other; and one that is 1 while a process does that.

use std::cell::Cell;
use std::ffi::c_int;

use libc::sembuf;
use rhp_values::ops::deref;
use rhp_values::{conv, Value};

use crate::ext::mysqlnd::structs::Cx;
use crate::ext::shmop::{errno, key, last_error, long, new_object, object};
use crate::zend::object_handlers::{ClassHandlers, ObjectHandlers};
use crate::{Host, Thrown};

pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: "SysvSemaphore",
    handlers: &ObjectHandlers::OPAQUE,
    create_object: true,
}];

type R = Result<Value, Thrown>;

const SYSVSEM_SEM: u16 = 0;
const SYSVSEM_USAGE: u16 = 1;
const SYSVSEM_SETVAL: u16 = 2;

/// `sysvsem_sem`
struct Sem {
    key: libc::key_t,
    semid: c_int,
    /// How often it is acquired; -1 once it is removed.
    count: Cell<i32>,
    auto_release: bool,
}

fn op(sem_num: u16, sem_op: i32, sem_flg: c_int) -> sembuf {
    sembuf {
        sem_num,
        sem_op: sem_op as i16,
        sem_flg: sem_flg as i16,
    }
}

/// `semop`, again when a signal stopped it: `Err(errno)`.
fn semop(semid: c_int, ops: &mut [sembuf]) -> Result<(), i32> {
    loop {
        if unsafe { libc::semop(semid, ops.as_mut_ptr(), ops.len() as _) } != -1 {
            return Ok(());
        }
        match errno() {
            libc::EINTR => {}
            e => return Err(e),
        }
    }
}

impl Drop for Sem {
    /// `sysvsem_free_obj`
    fn drop(&mut self) {
        let count = self.count.get();
        if count == -1 || !self.auto_release {
            return;
        }
        // Decrement the usage count. Release the semaphore if it has been
        // acquired but not released.
        let mut ops = [
            op(SYSVSEM_USAGE, -1, libc::SEM_UNDO),
            op(SYSVSEM_SEM, count, libc::SEM_UNDO),
        ];
        let n = if count == 0 { 1 } else { 2 };
        unsafe { libc::semop(self.semid, ops.as_mut_ptr(), n) };
    }
}

fn sem_get(host: &mut dyn Host, args: &[Value]) -> R {
    let mut cx = Cx::new(host, "sem_get");
    let key = key(&cx, args)?;
    let max_acquire = args.get(1).map_or(1, |_| long(args, 1)) as c_int;
    let perm = args.get(2).map_or(0o666, |_| long(args, 2)) as c_int;
    let auto_release = args.get(3).is_none_or(|v| conv::to_bool(&deref(v)));
    let failed = |cx: &mut Cx, what: &str, why: &str| {
        cx.warn(format!("Failed {what}for key 0x{:x}: {why}", long(args, 0)));
    };
    let semid = unsafe { libc::semget(key, 3, perm | libc::IPC_CREAT) };
    if semid == -1 {
        failed(&mut cx, "", &last_error());
        return cx.finish(Value::Bool(false));
    }
    // Wait for SYSVSEM_SETVAL to be zero, increment it so it becomes
    // non-zero, and increment the usage count.
    let mut ops = [
        op(SYSVSEM_SETVAL, 0, 0),
        op(SYSVSEM_SETVAL, 1, libc::SEM_UNDO),
        op(SYSVSEM_USAGE, 1, libc::SEM_UNDO),
    ];
    if let Err(e) = semop(semid, &mut ops) {
        let e = crate::main::streams::strerror(e);
        failed(&mut cx, "acquiring SYSVSEM_SETVAL ", &e);
    }
    // Get the usage count.
    let count = unsafe { libc::semctl(semid, SYSVSEM_USAGE.into(), libc::GETVAL) };
    if count == -1 {
        failed(&mut cx, "", &last_error());
    }
    // If we are the only user, then take this opportunity to set the max.
    // (An int is passed as the `union semun` of it is.)
    if count == 1
        && unsafe { libc::semctl(semid, SYSVSEM_SEM.into(), libc::SETVAL, max_acquire) } == -1
    {
        failed(&mut cx, "", &last_error());
    }
    // Set SYSVSEM_SETVAL back to zero.
    if let Err(e) = semop(semid, &mut [op(SYSVSEM_SETVAL, -1, libc::SEM_UNDO)]) {
        let e = crate::main::streams::strerror(e);
        failed(&mut cx, "releasing SYSVSEM_SETVAL ", &e);
    }
    let sem = Sem {
        key,
        semid,
        count: Cell::new(0),
        auto_release,
    };
    let v = new_object(&mut cx, "SysvSemaphore", sem);
    cx.finish(v)
}

/// `php_sysvsem_semop`
fn acquire_or_release(cx: &mut Cx, args: &[Value], acquire: bool) -> bool {
    let sem = object::<Sem>(args);
    if !acquire && sem.count.get() == 0 {
        cx.warn(format!(
            "SysV semaphore for key 0x{:x} is not currently acquired",
            sem.key
        ));
        return false;
    }
    let nowait = args.get(1).is_some_and(|v| conv::to_bool(&deref(v)));
    let flags = libc::SEM_UNDO | if nowait { libc::IPC_NOWAIT } else { 0 };
    let n = if acquire { -1 } else { 1 };
    if let Err(e) = semop(sem.semid, &mut [op(SYSVSEM_SEM, n, flags)]) {
        if e != libc::EAGAIN {
            cx.warn(format!(
                "Failed to {} key 0x{:x}: {}",
                if acquire { "acquire" } else { "release" },
                sem.key,
                crate::main::streams::strerror(e)
            ));
        }
        return false;
    }
    sem.count.set(sem.count.get().wrapping_sub(n));
    true
}

fn sem_acquire(host: &mut dyn Host, args: &[Value]) -> R {
    let mut cx = Cx::new(host, "sem_acquire");
    let ok = acquire_or_release(&mut cx, args, true);
    cx.finish(Value::Bool(ok))
}

fn sem_release(host: &mut dyn Host, args: &[Value]) -> R {
    let mut cx = Cx::new(host, "sem_release");
    let ok = acquire_or_release(&mut cx, args, false);
    cx.finish(Value::Bool(ok))
}

fn sem_remove(host: &mut dyn Host, args: &[Value]) -> R {
    let sem = object::<Sem>(args);
    let mut cx = Cx::new(host, "sem_remove");
    let mut buf = std::mem::MaybeUninit::<libc::semid_ds>::zeroed();
    if unsafe { libc::semctl(sem.semid, 0, libc::IPC_STAT, buf.as_mut_ptr()) } < 0 {
        cx.warn(format!(
            "SysV semaphore for key 0x{:x} does not (any longer) exist",
            sem.key
        ));
        return cx.finish(Value::Bool(false));
    }
    if unsafe { libc::semctl(sem.semid, 0, libc::IPC_RMID, buf.as_mut_ptr()) } < 0 {
        let e = last_error();
        cx.warn(format!(
            "Failed for SysV semaphore for key 0x{:x}: {e}",
            sem.key
        ));
        return cx.finish(Value::Bool(false));
    }
    // let the drop know we have removed the semaphore to avoid issues with
    // releasing.
    sem.count.set(-1);
    cx.finish(Value::Bool(true))
}

pub(crate) fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("sem_get", sem_get),
            ("sem_acquire", sem_acquire),
            ("sem_release", sem_release),
            ("sem_remove", sem_remove),
        ],
    );
}
