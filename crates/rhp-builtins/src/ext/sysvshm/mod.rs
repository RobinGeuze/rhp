//! ext/sysvshm: the port of sysvshm.c, PHP values in a shared memory
//! segment. The segment is a head ([`Head`]) and one chunk behind the other
//! ([`Chunk`]), as php lays them out, so that both can use one. What a
//! segment says is another process's: a chunk that does not fit into it
//! ends the list (php reads on).

use std::cell::Cell;
use std::ffi::c_int;
use std::mem::{offset_of, size_of};
use std::ptr;

use rhp_values::ops::deref;
use rhp_values::Value;

use crate::ext::mysqlnd::structs::Cx;
use crate::ext::shmop::{attach, key, last_error, long, new_object, object, segment_size};
use crate::ext::standard::var::{SessionSer, SessionUnser};
use crate::zend::object_handlers::{ClassHandlers, ObjectHandlers};
use crate::zend::zpp;
use crate::{Host, Thrown};

pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: "SysvSharedMemory",
    handlers: &ObjectHandlers::OPAQUE,
    create_object: true,
}];

type R = Result<Value, Thrown>;

/// `sysvshm_chunk_head`
#[repr(C)]
#[derive(Clone, Copy)]
struct Head {
    magic: [u8; 8],
    start: usize,
    end: usize,
    free: usize,
    total: usize,
}

/// `sysvshm_chunk`, whose data starts at its last member.
#[repr(C)]
#[derive(Clone, Copy)]
struct Chunk {
    key: i64,
    length: usize,
    next: usize,
    mem: u8,
}

/// Where the data of a chunk is.
const MEM: usize = offset_of!(Chunk, mem);

/// `sysvshm_shm`
struct Shm {
    key: libc::key_t,
    id: c_int,
    /// NULL once it is detached.
    ptr: Cell<*mut u8>,
    /// The size of the segment.
    size: usize,
}

impl Drop for Shm {
    fn drop(&mut self) {
        self.detach();
    }
}

impl Shm {
    fn detach(&self) {
        let p = self.ptr.replace(ptr::null_mut());
        if !p.is_null() {
            unsafe { libc::shmdt(p.cast()) };
        }
    }

    fn head(&self) -> Head {
        // SAFETY: shm_attach checked that the segment has room for it.
        unsafe { ptr::read_unaligned(self.ptr.get().cast()) }
    }

    fn set_head(&self, head: Head) {
        // SAFETY: as in head().
        unsafe { ptr::write_unaligned(self.ptr.get().cast(), head) }
    }

    /// The chunk at `pos`, when it is in the segment.
    fn chunk(&self, pos: usize) -> Option<Chunk> {
        let end = pos.checked_add(size_of::<Chunk>())?;
        // SAFETY: just checked.
        (end <= self.size).then(|| unsafe { ptr::read_unaligned(self.ptr.get().add(pos).cast()) })
    }

    /// `php_check_shm_data`: where the chunk of `key` is.
    fn find(&self, key: i64) -> Option<(usize, Chunk)> {
        let head = self.head();
        let mut pos = head.start;
        while pos < head.end {
            let chunk = self.chunk(pos)?;
            if chunk.key == key {
                return Some((pos, chunk));
            }
            let next = pos.checked_add(chunk.next)?;
            if next <= pos || next < head.start {
                return None;
            }
            pos = next;
        }
        None
    }

    /// `php_remove_shm_data`
    fn remove(&self, pos: usize, chunk: Chunk) {
        let mut head = self.head();
        let next = pos.saturating_add(chunk.next);
        if next > head.end || head.end > self.size {
            return;
        }
        // SAFETY: both are before the end, which is in the segment.
        unsafe {
            let p = self.ptr.get();
            ptr::copy(p.add(next), p.add(pos), head.end - next);
        }
        head.free = head.free.wrapping_add(chunk.next);
        head.end -= chunk.next;
        self.set_head(head);
    }

    /// `php_put_shm_data`: whether there was room.
    fn put(&self, key: i64, data: &[u8]) -> bool {
        const LONG: usize = size_of::<i64>();
        // (aligned to a zend_long)
        let total = (data.len() + size_of::<Chunk>() - 1) / LONG * LONG + LONG;
        if let Some((pos, chunk)) = self.find(key) {
            self.remove(pos, chunk);
        }
        let mut head = self.head();
        let fits = head
            .end
            .checked_add(total)
            .is_some_and(|end| head.end >= head.start && end <= self.size);
        if head.free < total || !fits {
            return false;
        }
        let chunk = Chunk {
            key,
            length: data.len(),
            next: total,
            mem: 0,
        };
        // SAFETY: `total` bytes from the end are in the segment, and the
        // chunk with its data takes no more.
        unsafe {
            let p = self.ptr.get().add(head.end);
            ptr::write_unaligned(p.cast(), chunk);
            ptr::copy_nonoverlapping(data.as_ptr(), p.add(MEM), data.len());
        }
        head.end += total;
        head.free -= total;
        self.set_head(head);
        true
    }

    /// The data of a chunk, as much of it as is in the segment.
    fn data(&self, pos: usize, chunk: Chunk) -> Vec<u8> {
        let n = chunk.length.min(self.size.saturating_sub(pos + MEM));
        let mut data = Vec::with_capacity(n);
        // SAFETY: just checked.
        unsafe {
            ptr::copy_nonoverlapping(self.ptr.get().add(pos + MEM), data.as_mut_ptr(), n);
            data.set_len(n);
        }
        data
    }
}

fn shm_attach(host: &mut dyn Host, args: &[Value]) -> R {
    let mut cx = Cx::new(host, "shm_attach");
    let v = do_attach(&mut cx, args)?;
    cx.finish(v)
}

fn do_attach(cx: &mut Cx, args: &[Value]) -> R {
    const FALSE: Value = Value::Bool(false);
    let key = key(cx, args)?;
    let size = match args.get(1).map(deref) {
        None | Some(Value::Null) => init_mem(),
        Some(_) => long(args, 1),
    };
    let flag = args.get(2).map_or(0o666, |_| long(args, 2)) as c_int;
    if size < 1 {
        let msg = "must be greater than 0";
        return Err(zpp::value_error(cx.fname, 2, "size", msg));
    }
    let failed = |cx: &mut Cx, why: &str| {
        cx.warn(format!("Failed for key 0x{:x}: {why}", long(args, 0)));
    };
    // get the id from a specified key or create new shared memory
    let mut id = unsafe { libc::shmget(key, 0, 0) };
    let created = id < 0;
    if created {
        if (size as usize) < size_of::<Head>() {
            failed(cx, "memorysize too small");
            return Ok(FALSE);
        }
        id = unsafe {
            let flag = flag | libc::IPC_CREAT | libc::IPC_EXCL;
            libc::shmget(key, size as usize, flag)
        };
        if id < 0 {
            failed(cx, &last_error());
            return Ok(FALSE);
        }
    }
    let give_up = || {
        if created {
            unsafe { libc::shmctl(id, libc::IPC_RMID, ptr::null_mut()) };
        }
    };
    let Some(p) = attach(id, 0) else {
        failed(cx, &last_error());
        give_up();
        return Ok(FALSE);
    };
    // (detaches when it is dropped)
    let mut shm = Shm {
        key,
        id,
        ptr: Cell::new(p.cast()),
        size: 0,
    };
    let Some(size) = segment_size(id) else {
        failed(cx, &last_error());
        drop(shm);
        give_up();
        return Ok(FALSE);
    };
    if size < size_of::<Head>() {
        failed(cx, "segment too small");
        drop(shm);
        give_up();
        return Ok(FALSE);
    }
    shm.size = size;
    // check if shm is already initialized
    let head = shm.head();
    if !head.magic.starts_with(b"PHP_SM\0") {
        let start = size_of::<Head>();
        let mut magic = head.magic;
        magic[..7].copy_from_slice(b"PHP_SM\0");
        shm.set_head(Head {
            magic,
            start,
            end: start,
            total: size,
            free: size - start,
        });
    }
    Ok(new_object(cx, "SysvSharedMemory", shm))
}

/// `php_sysvshm.init_mem`, of php.ini alone.
fn init_mem() -> i64 {
    match crate::main::ini::cfg_get(b"sysvshm.init_mem") {
        Some(Value::Str(s)) => crate::c_atol(s.as_bytes()),
        _ => 10000,
    }
}

/// The segment of argument 1, which must be attached.
fn attached(args: &[Value]) -> Result<std::rc::Rc<Shm>, Thrown> {
    let shm = object::<Shm>(args);
    if shm.ptr.get().is_null() {
        return Err(Thrown::error(
            "Error",
            "Shared memory block has already been destroyed",
        ));
    }
    Ok(shm)
}

fn shm_detach(_: &mut dyn Host, args: &[Value]) -> R {
    attached(args)?.detach();
    Ok(Value::Bool(true))
}

fn shm_remove(host: &mut dyn Host, args: &[Value]) -> R {
    let shm = attached(args)?;
    if unsafe { libc::shmctl(shm.id, libc::IPC_RMID, ptr::null_mut()) } < 0 {
        let e = last_error();
        let mut cx = Cx::new(host, "shm_remove");
        // (`Z_LVAL_P(shm_id)`: php prints the address of the object.)
        cx.warn(format!(
            "Failed for key 0x{:x}, id {}: {e}",
            shm.key,
            std::rc::Rc::as_ptr(&shm) as usize
        ));
        return cx.finish(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

fn shm_put_var(host: &mut dyn Host, args: &[Value]) -> R {
    let shm = attached(args)?;
    let mut data = Vec::new();
    let mut ser = SessionSer::begin(false).named("shm_put_var");
    let r = ser.value(host, &mut data, &deref(&args[2]));
    let thrown = r.err().or(ser.take_exception());
    ser.end();
    // What an exception left of the text is stored all the same.
    let mut cx = Cx::new(host, "shm_put_var");
    if let Some(t) = thrown {
        cx.host.set_pending_throw(t);
    }
    if shm.ptr.get().is_null() {
        let msg = "Shared memory block has been destroyed by the serialization function";
        cx.host.set_pending_throw(Thrown::error("Error", msg));
        return cx.finish(Value::Null);
    }
    if data.is_empty() {
        return cx.finish(Value::Null);
    }
    let ok = shm.put(long(args, 1), &data);
    if !ok {
        cx.warn("Not enough shared memory left");
    }
    cx.finish(Value::Bool(ok))
}

/// `php_var_unserialize` of a value that may have more behind it: `None`
/// when it is broken. An exception is held; one of the delayed
/// `__unserialize()` calls leaves the value.
pub(crate) fn var_unserialize(cx: &mut Cx, data: &[u8]) -> Option<Value> {
    let mut un = SessionUnser::begin(false);
    let r = un.value(cx.host, data, 0, cx.fname);
    let v = un.take_values(cx.host).pop();
    let ok = matches!(r, Ok((true, ..)));
    cx.hold(r);
    let end = un.end(cx.host, !ok);
    cx.hold(end);
    v.filter(|_| ok).map(|v| deref(&v))
}

fn no_such_key(host: &mut dyn Host, fname: &str, key: i64) -> R {
    let mut cx = Cx::new(host, fname);
    cx.warn(format!("Variable key {key} doesn't exist"));
    cx.finish(Value::Bool(false))
}

fn shm_get_var(host: &mut dyn Host, args: &[Value]) -> R {
    let shm = attached(args)?;
    let key = long(args, 1);
    let Some((pos, chunk)) = shm.find(key) else {
        return no_such_key(host, "shm_get_var", key);
    };
    let data = shm.data(pos, chunk);
    let mut cx = Cx::new(host, "shm_get_var");
    match var_unserialize(&mut cx, &data) {
        Some(v) => cx.finish(v),
        None => {
            cx.warn("Variable data in shared memory is corrupted");
            cx.finish(Value::Bool(false))
        }
    }
}

fn shm_has_var(_: &mut dyn Host, args: &[Value]) -> R {
    let shm = attached(args)?;
    Ok(Value::Bool(shm.find(long(args, 1)).is_some()))
}

fn shm_remove_var(host: &mut dyn Host, args: &[Value]) -> R {
    let shm = attached(args)?;
    let key = long(args, 1);
    let Some((pos, chunk)) = shm.find(key) else {
        return no_such_key(host, "shm_remove_var", key);
    };
    shm.remove(pos, chunk);
    Ok(Value::Bool(true))
}

pub(crate) fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("shm_attach", shm_attach),
            ("shm_detach", shm_detach),
            ("shm_has_var", shm_has_var),
            ("shm_remove", shm_remove),
            ("shm_put_var", shm_put_var),
            ("shm_get_var", shm_get_var),
            ("shm_remove_var", shm_remove_var),
        ],
    );
}
