//! ext/sysvmsg: the port of sysvmsg.c, message queues.

mod sys;

use std::ffi::c_int;

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, Value};

use crate::ext::mysqlnd::structs::Cx;
use crate::ext::shmop::{errno, key, last_error, long, new_object, object};
use crate::ext::sysvshm::var_unserialize;
use crate::zend::object_handlers::{ClassHandlers, ObjectHandlers};
use crate::zend::zpp;
use crate::{Host, Thrown};

pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: "SysvMessageQueue",
    handlers: &ObjectHandlers::OPAQUE,
    create_object: true,
}];

type R = Result<Value, Thrown>;

const PHP_MSG_IPC_NOWAIT: i64 = 1;
const PHP_MSG_NOERROR: i64 = 2;
const PHP_MSG_EXCEPT: i64 = 4;

/// `sysvmsg_queue_t`
struct Queue {
    id: c_int,
}

/// `struct php_msgbuf`: the type, then the text.
struct MsgBuf(Vec<u64>);

impl MsgBuf {
    /// `safe_emalloc`: `None` past the memory limit.
    fn new(len: usize) -> Option<MsgBuf> {
        let size = len.checked_add(16)?;
        rhp_values::mem::alloc_check(size).then(|| MsgBuf(vec![0; size / 8 + 1]))
    }

    fn ptr(&mut self) -> *mut std::ffi::c_void {
        self.0.as_mut_ptr().cast()
    }

    fn mtype(&self) -> i64 {
        self.0[0] as i64
    }

    fn mtext(&mut self, len: usize) -> &mut [u8] {
        // SAFETY: the buffer has `len` bytes behind the type.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().add(1).cast(), len) }
    }
}

fn stat(id: c_int) -> Option<sys::msqid_ds> {
    let mut stat = std::mem::MaybeUninit::<sys::msqid_ds>::zeroed();
    // SAFETY: the kernel fills it, and zeros are one as well.
    unsafe { (sys::msgctl(id, libc::IPC_STAT, stat.as_mut_ptr()) == 0).then(|| stat.assume_init()) }
}

fn msg_set_queue(host: &mut dyn Host, args: &[Value]) -> R {
    let mq = object::<Queue>(args);
    let (Some(mut stat), Value::Array(data)) = (stat(mq.id), deref(&args[1])) else {
        return Ok(Value::Bool(false));
    };
    let mut item = |k: &str| match data.get(&ArrayKey::from_bytes(k.as_bytes())) {
        Some(v) => zpp::zval_get_long(host, &deref(v)).map(Some),
        None => Ok(None),
    };
    // now pull out members of data and set them in the stat buffer
    if let Some(n) = item("msg_perm.uid")? {
        stat.msg_perm.uid = n as _;
    }
    if let Some(n) = item("msg_perm.gid")? {
        stat.msg_perm.gid = n as _;
    }
    if let Some(n) = item("msg_perm.mode")? {
        stat.msg_perm.mode = n as _;
    }
    if let Some(n) = item("msg_qbytes")? {
        stat.msg_qbytes = n as _;
    }
    let ok = unsafe { sys::msgctl(mq.id, libc::IPC_SET, &mut stat) } == 0;
    Ok(Value::Bool(ok))
}

fn msg_stat_queue(_: &mut dyn Host, args: &[Value]) -> R {
    let mq = object::<Queue>(args);
    let Some(stat) = stat(mq.id) else {
        return Ok(Value::Bool(false));
    };
    let perm = stat.msg_perm;
    let mut out = PhpArray::new();
    let mut add = |k: &str, n: i64| {
        out.insert(ArrayKey::from_bytes(k.as_bytes()), Value::Int(n));
    };
    add("msg_perm.uid", i64::from(perm.uid));
    add("msg_perm.gid", i64::from(perm.gid));
    add("msg_perm.mode", i64::from(perm.mode));
    add("msg_stime", stat.msg_stime);
    add("msg_rtime", stat.msg_rtime);
    add("msg_ctime", stat.msg_ctime);
    add("msg_qnum", stat.msg_qnum as i64);
    add("msg_qbytes", stat.msg_qbytes as i64);
    add("msg_lspid", i64::from(stat.msg_lspid));
    add("msg_lrpid", i64::from(stat.msg_lrpid));
    Ok(Value::Array(out))
}

fn msg_queue_exists(host: &mut dyn Host, args: &[Value]) -> R {
    let key = key(&Cx::new(host, "msg_queue_exists"), args)?;
    let exists = key != libc::IPC_PRIVATE && unsafe { sys::msgget(key, 0) } >= 0;
    Ok(Value::Bool(exists))
}

fn msg_get_queue(host: &mut dyn Host, args: &[Value]) -> R {
    let mut cx = Cx::new(host, "msg_get_queue");
    let key = key(&cx, args)?;
    let perms = args.get(1).map_or(0o666, |_| long(args, 1)) as c_int;
    let mut id = if key == libc::IPC_PRIVATE {
        -1
    } else {
        unsafe { sys::msgget(key, 0) }
    };
    if id < 0 {
        // doesn't already exist; create it
        id = unsafe { sys::msgget(key, libc::IPC_CREAT | libc::IPC_EXCL | perms) };
        if id < 0 {
            let e = last_error();
            cx.warn(format!("Failed for key 0x{:x}: {e}", long(args, 0)));
            return cx.finish(Value::Bool(false));
        }
    }
    let v = new_object(&mut cx, "SysvMessageQueue", Queue { id });
    cx.finish(v)
}

fn msg_remove_queue(_: &mut dyn Host, args: &[Value]) -> R {
    let mq = object::<Queue>(args);
    let r = unsafe { sys::msgctl(mq.id, libc::IPC_RMID, std::ptr::null_mut()) };
    Ok(Value::Bool(r == 0))
}

fn msg_receive(host: &mut dyn Host, args: &[Value]) -> R {
    let mut cx = Cx::new(host, "msg_receive");
    let v = receive(&mut cx, args)?;
    cx.finish(v)
}

fn receive(cx: &mut Cx, args: &[Value]) -> R {
    let maxsize = long(args, 3);
    if maxsize <= 0 {
        let msg = "must be greater than 0";
        return Err(zpp::value_error(cx.fname, 4, "max_message_size", msg));
    }
    let flags = long(args, 6);
    let mut realflags = 0;
    if flags & PHP_MSG_EXCEPT != 0 {
        match sys::MSG_EXCEPT {
            Some(f) => realflags |= f,
            None => {
                cx.warn("MSG_EXCEPT is not supported on your system");
                return Ok(Value::Bool(false));
            }
        }
    }
    if flags & PHP_MSG_NOERROR != 0 {
        realflags |= sys::MSG_NOERROR;
    }
    if flags & PHP_MSG_IPC_NOWAIT != 0 {
        realflags |= libc::IPC_NOWAIT;
    }
    let mq = object::<Queue>(args);
    let maxsize = maxsize as usize;
    let Some(mut buf) = MsgBuf::new(maxsize) else {
        return Ok(Value::Null);
    };
    let desired = long(args, 1) as _;
    let result = unsafe { sys::msgrcv(mq.id, buf.ptr(), maxsize, desired, realflags) };
    let e = errno();
    // ZEND_TRY_ASSIGN_REF: an exception is held, and the C goes on.
    let assign = |cx: &mut Cx, i, v| {
        let r = zpp::try_assign_ref(cx.host, args, i, v);
        cx.hold(r);
    };
    if result < 0 {
        assign(cx, 2, Value::Int(0));
        assign(cx, 4, Value::Bool(false));
        assign(cx, 7, Value::Int(e.into()));
        return Ok(Value::Bool(false));
    }
    assign(cx, 2, Value::Int(buf.mtype()));
    assign(cx, 7, Value::Int(0));
    let text = &*buf.mtext((result as usize).min(maxsize));
    if args.get(5).is_some_and(|v| !conv::to_bool(&deref(v))) {
        assign(cx, 4, Value::str(text));
        return Ok(Value::Bool(true));
    }
    match var_unserialize(cx, text) {
        Some(v) => {
            assign(cx, 4, v);
            Ok(Value::Bool(true))
        }
        None => {
            cx.warn("Message corrupted");
            assign(cx, 4, Value::Bool(false));
            Ok(Value::Bool(false))
        }
    }
}

fn msg_send(host: &mut dyn Host, args: &[Value]) -> R {
    let mut cx = Cx::new(host, "msg_send");
    let v = send(&mut cx, args)?;
    cx.finish(v)
}

fn send(cx: &mut Cx, args: &[Value]) -> R {
    let mq = object::<Queue>(args);
    let flag = |i: usize| args.get(i).is_none_or(|v| conv::to_bool(&deref(v)));
    let message = deref(&args[2]);
    let text = if flag(3) {
        crate::ext::standard::var::serialize_as(cx.host, &message, "msg_send")?
    } else {
        match &message {
            Value::Str(s) => s.as_bytes().to_vec(),
            Value::Int(n) => n.to_string().into_bytes(),
            Value::Bool(b) => vec![b'0' + u8::from(*b)],
            // `%F`
            Value::Float(f) if f.is_nan() => b"nan".to_vec(),
            // (spprintf: also of -INF)
            Value::Float(f) if f.is_infinite() => b"inf".to_vec(),
            // (no sign for a zero)
            Value::Float(0.0) => b"0.000000".to_vec(),
            Value::Float(f) => format!("{f:.6}").into_bytes(),
            v => {
                return Err(Thrown::type_error(format!(
                    "{}(): Argument #3 ($message) must be of type string|int|float|bool, {} given",
                    cx.fname,
                    zpp::zval_value_name(&*cx.host, v)
                )))
            }
        }
    };
    let Some(mut buf) = MsgBuf::new(text.len()) else {
        return Ok(Value::Null);
    };
    buf.mtext(text.len()).copy_from_slice(&text);
    // set the message type
    buf.0[0] = long(args, 1) as u64;
    let nowait = if flag(4) { 0 } else { libc::IPC_NOWAIT };
    if unsafe { sys::msgsnd(mq.id, buf.ptr(), text.len(), nowait) } == -1 {
        let e = errno();
        cx.warn(format!(
            "msgsnd failed: {}",
            crate::main::streams::strerror(e)
        ));
        let r = zpp::try_assign_ref(cx.host, args, 5, Value::Int(e.into()));
        cx.hold(r);
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

pub(crate) fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("msg_get_queue", msg_get_queue),
            ("msg_send", msg_send),
            ("msg_receive", msg_receive),
            ("msg_remove_queue", msg_remove_queue),
            ("msg_stat_queue", msg_stat_queue),
            ("msg_set_queue", msg_set_queue),
            ("msg_queue_exists", msg_queue_exists),
        ],
    );
}

pub(crate) fn constants() -> Vec<(&'static str, Value)> {
    vec![
        ("MSG_IPC_NOWAIT", Value::Int(PHP_MSG_IPC_NOWAIT)),
        ("MSG_EAGAIN", Value::Int(libc::EAGAIN.into())),
        ("MSG_ENOMSG", Value::Int(libc::ENOMSG.into())),
        ("MSG_NOERROR", Value::Int(PHP_MSG_NOERROR)),
        ("MSG_EXCEPT", Value::Int(PHP_MSG_EXCEPT)),
    ]
}
