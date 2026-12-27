//! ext/shmop: the port of shmop.c, shared memory segments as bytes.

use std::ffi::{c_int, c_void};
use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{conv, Value};

use crate::ext::mysqlnd::structs::Cx;
use crate::zend::object_handlers::{self, ClassHandlers, ObjectHandlers};
use crate::zend::zpp;
use crate::{Host, Thrown};

pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: "Shmop",
    handlers: &ObjectHandlers::OPAQUE,
    create_object: true,
}];

type R = Result<Value, Thrown>;

/// `php_shmop`: an attached segment.
struct Shmop {
    shmid: c_int,
    shmatflg: c_int,
    addr: *mut u8,
    size: usize,
}

impl Drop for Shmop {
    fn drop(&mut self) {
        unsafe { libc::shmdt(self.addr.cast()) };
    }
}

/// `strerror(errno)`
pub(crate) fn last_error() -> String {
    crate::main::streams::strerror(errno())
}

pub(crate) fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// The `key_t` of argument 1.
pub(crate) fn key(cx: &Cx, args: &[Value]) -> Result<libc::key_t, Thrown> {
    libc::key_t::try_from(long(args, 0))
        .map_err(|_| zpp::value_error(cx.fname, 1, "key", "is out of range"))
}

/// An int argument zpp has checked.
pub(crate) fn long(args: &[Value], i: usize) -> i64 {
    args.get(i).map_or(0, |v| conv::to_int(&deref(v)))
}

/// An object of one of these extensions.
pub(crate) fn new_object<T: 'static>(cx: &mut Cx, class: &str, payload: T) -> Value {
    let v = cx
        .host
        .instantiate(class.as_bytes(), Vec::new())
        .expect("the prelude declares the class");
    let h = object_handlers::object_of(&v).expect("an object");
    object_handlers::set_payload(&h, Rc::new(payload));
    v
}

/// The object of argument 1, whose class zpp has checked.
pub(crate) fn object<T: 'static>(args: &[Value]) -> Rc<T> {
    object_handlers::payload(&deref(&args[0])).expect("the function made the object")
}

fn shmop_open(host: &mut dyn Host, args: &[Value]) -> R {
    let mut cx = Cx::new(host, "shmop_open");
    let key = key(&cx, args)?;
    let mode = conv::to_string_bytes(&deref(&args[1]));
    let error = |n, name, msg| Err(zpp::value_error("shmop_open", n, name, msg));
    let mut shmflg = long(args, 2) as c_int;
    let (mut shmatflg, mut size) = (0, 0);
    match &mode[..] {
        b"a" => shmatflg = libc::SHM_RDONLY,
        b"c" => {
            shmflg |= libc::IPC_CREAT;
            size = long(args, 3);
        }
        b"n" => {
            shmflg |= libc::IPC_CREAT | libc::IPC_EXCL;
            size = long(args, 3);
        }
        // shm segment is being opened for read & write; will fail if segment
        // does not exist
        b"w" => {}
        _ => return error(2, "mode", "must be a valid access mode"),
    }
    if shmflg & libc::IPC_CREAT != 0 && size < 1 {
        let msg = "must be greater than 0 for the \"c\" and \"n\" access modes";
        return error(4, "size", msg);
    }
    let shmid = unsafe { libc::shmget(key, size as usize, shmflg) };
    if shmid == -1 {
        let e = last_error();
        cx.warn(format!(
            "Unable to attach or create shared memory segment \"{e}\""
        ));
        return cx.finish(Value::Bool(false));
    }
    let Some(size) = segment_size(shmid) else {
        let e = last_error();
        cx.warn(format!(
            "Unable to get shared memory segment information \"{e}\""
        ));
        return cx.finish(Value::Bool(false));
    };
    if i64::try_from(size).is_err() {
        return error(4, "size", "is too large");
    }
    let Some(addr) = attach(shmid, shmatflg) else {
        let e = last_error();
        cx.warn(format!("Unable to attach to shared memory segment \"{e}\""));
        return cx.finish(Value::Bool(false));
    };
    let shmop = Shmop {
        shmid,
        shmatflg,
        addr: addr.cast(),
        size,
    };
    let v = new_object(&mut cx, "Shmop", shmop);
    cx.finish(v)
}

/// The size of a segment.
pub(crate) fn segment_size(shmid: c_int) -> Option<usize> {
    let mut shm = std::mem::MaybeUninit::<libc::shmid_ds>::zeroed();
    // SAFETY: the kernel fills it, and zeros are one as well.
    unsafe {
        (libc::shmctl(shmid, libc::IPC_STAT, shm.as_mut_ptr()) == 0)
            .then(|| shm.assume_init().shm_segsz as usize)
    }
}

pub(crate) fn attach(shmid: c_int, flags: c_int) -> Option<*mut c_void> {
    let addr = unsafe { libc::shmat(shmid, std::ptr::null(), flags) };
    (addr as isize != -1).then_some(addr)
}

fn shmop_read(_: &mut dyn Host, args: &[Value]) -> R {
    let shmop = object::<Shmop>(args);
    let error = |n, name, msg| Err(zpp::value_error("shmop_read", n, name, msg));
    let start = usize::try_from(long(args, 1)).unwrap_or(usize::MAX);
    if start > shmop.size {
        return error(2, "offset", "must be between 0 and the segment size");
    }
    let count = usize::try_from(long(args, 2)).unwrap_or(usize::MAX);
    if count > shmop.size - start {
        return error(3, "size", "is out of range");
    }
    let bytes = if count == 0 {
        shmop.size - start
    } else {
        count
    };
    if !rhp_values::mem::alloc_check(bytes) {
        return Ok(Value::Null);
    }
    let mut s = Vec::with_capacity(bytes);
    // SAFETY: inside of the segment. Another process may write to it, so
    // there is never a slice of it.
    unsafe {
        std::ptr::copy_nonoverlapping(shmop.addr.add(start), s.as_mut_ptr(), bytes);
        s.set_len(bytes);
    }
    Ok(Value::str(s))
}

/// used to close a shared memory segment; now a NOP
fn shmop_close(_: &mut dyn Host, _: &[Value]) -> R {
    Ok(Value::Null)
}

fn shmop_size(_: &mut dyn Host, args: &[Value]) -> R {
    Ok(Value::Int(object::<Shmop>(args).size as i64))
}

fn shmop_write(_: &mut dyn Host, args: &[Value]) -> R {
    let shmop = object::<Shmop>(args);
    if shmop.shmatflg & libc::SHM_RDONLY != 0 {
        return Err(Thrown::error(
            "Error",
            "Read-only segment cannot be written",
        ));
    }
    let offset = usize::try_from(long(args, 2)).unwrap_or(usize::MAX);
    if offset > shmop.size {
        return Err(zpp::value_error(
            "shmop_write",
            3,
            "offset",
            "is out of range",
        ));
    }
    let data = conv::to_string_bytes(&deref(&args[1]));
    let n = data.len().min(shmop.size - offset);
    // SAFETY: inside of the segment, which is attached for writing.
    unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), shmop.addr.add(offset), n) };
    Ok(Value::Int(n as i64))
}

fn shmop_delete(host: &mut dyn Host, args: &[Value]) -> R {
    let shmop = object::<Shmop>(args);
    if unsafe { libc::shmctl(shmop.shmid, libc::IPC_RMID, std::ptr::null_mut()) } != 0 {
        let mut cx = Cx::new(host, "shmop_delete");
        cx.warn("Can't mark segment for deletion (are you the owner?)");
        return cx.finish(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

pub(crate) fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("shmop_open", shmop_open),
            ("shmop_read", shmop_read),
            ("shmop_close", shmop_close),
            ("shmop_size", shmop_size),
            ("shmop_write", shmop_write),
            ("shmop_delete", shmop_delete),
        ],
    );
}
