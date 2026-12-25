//! conversions.c: between PHP arrays and the native structures of
//! sendmsg(), recvmsg() and IPV6_PKTINFO. A writer (`from_zval`) fills a
//! structure from a value, a reader (`to_zval`) makes the value; the first
//! failure is kept with the path of keys that led to it, and reported once
//! by the caller.

use std::ffi::{c_int, CString};
use std::mem::{offset_of, size_of, zeroed};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, PhpArray, Value};

use super::core::{ntop, set_inet6_addr, set_inet_addr};
use super::sendrecvmsg::{registry_entry, Calc};
use super::{import_file_descriptor, new_socket, Sock};
use crate::main::streams::stream_errors::{self, Code, StreamError, OF_STREAM};
use crate::main::streams::{errno, userspace as us};
use crate::zend::zpp::{zval_get_long, zval_get_string};
use crate::{Host, Thrown};

const MAX_USER_BUFF_SIZE: i64 = 100 * 1024 * 1024;
const DEFAULT_BUFF_SIZE: usize = 8192;

/// Zeroed memory for a native structure (emalloc's alignment).
struct Buf(Vec<u128>);

impl Buf {
    fn new(len: usize) -> Buf {
        Buf(vec![0; len.div_ceil(16).max(1)])
    }

    fn grow(&mut self, len: usize) {
        self.0.resize(len.div_ceil(16).max(1), 0);
    }

    fn ptr(&mut self) -> *mut u8 {
        self.0.as_mut_ptr().cast()
    }
}

/// `struct err_s` with the keys of the context: the message, once there is
/// one.
struct Path {
    keys: Vec<String>,
    err: Option<Vec<u8>>,
}

impl Path {
    fn new(top: &str) -> Path {
        Path {
            keys: vec![top.to_string()],
            err: None,
        }
    }

    /// do_from_to_zval_err: only the first error counts.
    fn fail(&mut self, conv: &str, msg: &[u8]) {
        if self.err.is_some() {
            return;
        }
        let mut m = format!(
            "error converting {conv} data (path: {}): ",
            self.keys.join(" > ")
        )
        .into_bytes();
        m.extend_from_slice(msg);
        self.err = Some(m);
    }
}

/// `ser_context`.
pub(super) struct Ser<'a> {
    path: Path,
    fname: &'a str,
    sock: &'a Sock,
    /// KEY_FILL_SOCKADDR
    fill_sockaddr: bool,
    allocations: Vec<Buf>,
    /// Descriptors made for this message.
    fds: Vec<OwnedFd>,
}

impl Ser<'_> {
    fn err(&mut self, msg: impl AsRef<[u8]>) {
        self.path.fail("user", msg.as_ref());
    }

    fn failed(&self) -> bool {
        self.path.err.is_some()
    }

    /// Memory that lives as long as the structure.
    fn alloc(&mut self, len: usize) -> *mut u8 {
        let mut b = Buf::new(len);
        let p = b.ptr();
        self.allocations.push(b);
        p
    }
}

/// `res_context`.
pub(super) struct Res<'a> {
    path: Path,
    fname: &'a str,
    /// KEY_RECVMSG_RET
    recvmsg_ret: usize,
    /// KEY_CMSG_LEN
    cmsg_len: usize,
    /// The end of the control buffer.
    control_end: usize,
}

impl Res<'_> {
    fn err(&mut self, msg: impl AsRef<[u8]>) {
        self.path.fail("native", msg.as_ref());
    }

    fn failed(&self) -> bool {
        self.path.err.is_some()
    }
}

/// `from_zval_write_field`: writes `v` to the field at the pointer, which
/// has room for the field's type.
pub(super) type Writer = fn(&mut dyn Host, &Value, *mut u8, &mut Ser) -> Result<(), Thrown>;
/// `to_zval_read_field`: the value of the field at the pointer.
pub(super) type Reader = fn(&mut dyn Host, *const u8, &mut Res) -> Result<Value, Thrown>;

/// `field_descriptor`
struct Field {
    name: &'static str,
    required: bool,
    offset: usize,
    from: Option<Writer>,
    to: Option<Reader>,
}

const fn field(
    name: &'static str,
    required: bool,
    offset: usize,
    from: Option<Writer>,
    to: Option<Reader>,
) -> Field {
    Field {
        name,
        required,
        offset,
        from,
        to,
    }
}

/// A string up to its first NUL, as `%s` prints it.
fn cut(s: &[u8]) -> &[u8] {
    &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())]
}

fn find<'a>(a: &'a PhpArray, key: &str) -> Option<&'a Value> {
    a.get(&ArrayKey::from_bytes(key.as_bytes()))
}

/// zval_get_tmp_string: an exception stays pending while the conversion
/// goes on, as in php.
fn tmp_string(host: &mut dyn Host, v: &Value) -> Vec<u8> {
    match zval_get_string(host, v) {
        Ok(s) => s,
        Err(t) => {
            host.set_pending_throw(t);
            match deref(v) {
                Value::Array(_) => b"Array".to_vec(),
                _ => Vec::new(),
            }
        }
    }
}

/// Writes a plain native value to a field.
unsafe fn put<T>(field: *mut u8, v: T) {
    std::ptr::write_unaligned(field.cast(), v);
}

unsafe fn get<T>(field: *const u8) -> T {
    std::ptr::read_unaligned(field.cast())
}

/// from_zval_write_aggregation
fn write_aggregation(
    host: &mut dyn Host,
    container: &Value,
    structure: *mut u8,
    fields: &[Field],
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let Value::Array(a) = container else {
        ctx.err("expected an array here");
        return Ok(());
    };
    for f in fields {
        if ctx.failed() {
            break;
        }
        if let Some(elem) = find(a, f.name) {
            let Some(from) = f.from else {
                ctx.err(format!(
                    "No information on how to convert value of key '{}'",
                    f.name
                ));
                break;
            };
            ctx.path.keys.push(f.name.to_string());
            from(host, elem, unsafe { structure.add(f.offset) }, ctx)?;
            ctx.path.keys.pop();
        } else if f.required {
            ctx.err(format!("The key '{}' is required", f.name));
            break;
        }
    }
    Ok(())
}

/// to_zval_read_aggregation
fn read_aggregation(
    host: &mut dyn Host,
    structure: *const u8,
    fields: &[Field],
    ctx: &mut Res,
) -> Result<Value, Thrown> {
    let mut a = PhpArray::with_capacity(fields.len());
    for f in fields {
        if ctx.failed() {
            break;
        }
        let Some(to) = f.to else {
            ctx.err(format!(
                "No information on how to convert native field into value for key '{}'",
                f.name
            ));
            break;
        };
        ctx.path.keys.push(f.name.to_string());
        let v = to(host, unsafe { structure.add(f.offset) }, ctx)?;
        ctx.path.keys.pop();
        a.insert(ArrayKey::from_bytes(f.name.as_bytes()), v);
    }
    Ok(Value::Array(a))
}

// ---------------------------------------------------------------------------
// Integers
// ---------------------------------------------------------------------------

/// from_zval_integer_common (`None` after an error).
fn integer(host: &mut dyn Host, v: &Value, ctx: &mut Ser) -> Result<Option<i64>, Thrown> {
    use rhp_values::conv::{numeric_string, Num};
    Ok(match v {
        Value::Int(n) => Some(*n),
        Value::Float(_) => Some(zval_get_long(host, v)?),
        Value::Str(_) | Value::Object(_) | Value::Closure(_) => {
            let s = zval_get_string(host, v)?;
            match numeric_string(&s) {
                Some(Num::Int(n)) => Some(n),
                Some(Num::Float(f)) => Some(zval_get_long(host, &Value::Float(f))?),
                None => {
                    let mut m = b"expected an integer, but got a non numeric string (possibly from a converted object): '".to_vec();
                    m.extend_from_slice(cut(&s));
                    m.push(b'\'');
                    ctx.err(m);
                    None
                }
            }
        }
        _ => {
            ctx.err("expected an integer, either of a PHP integer type or of a convertible type");
            None
        }
    })
}

/// An integer that fits the native type `T`, or `msg`.
fn write_integer<T: TryFrom<i64>>(
    host: &mut dyn Host,
    v: &Value,
    ctx: &mut Ser,
    what: &str,
) -> Result<Option<T>, Thrown> {
    let Some(n) = integer(host, v, ctx)? else {
        return Ok(None);
    };
    let r = T::try_from(n).ok();
    if r.is_none() {
        ctx.err(format!("given PHP integer is out of bounds for {what}"));
    }
    Ok(r)
}

pub(super) fn write_int(
    host: &mut dyn Host,
    v: &Value,
    field: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    if let Some(n) = write_integer::<c_int>(host, v, ctx, "a native int")? {
        unsafe { put(field, n) };
    }
    Ok(())
}

fn write_uint32(
    host: &mut dyn Host,
    v: &Value,
    field: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    if let Some(n) = write_integer::<u32>(host, v, ctx, "an unsigned 32-bit integer")? {
        unsafe { put(field, n) };
    }
    Ok(())
}

fn write_net_uint16(
    host: &mut dyn Host,
    v: &Value,
    field: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    if let Some(n) = write_integer::<u16>(host, v, ctx, "an unsigned 16-bit integer")? {
        unsafe { put(field, n.to_be()) };
    }
    Ok(())
}

fn write_sa_family(
    host: &mut dyn Host,
    v: &Value,
    field: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    if let Some(n) = write_integer::<libc::sa_family_t>(host, v, ctx, "a sa_family_t value")? {
        unsafe { put(field, n) };
    }
    Ok(())
}

pub(super) fn read_int(_: &mut dyn Host, p: *const u8, _: &mut Res) -> Result<Value, Thrown> {
    Ok(Value::Int(i64::from(unsafe { get::<c_int>(p) })))
}

fn read_uint32(_: &mut dyn Host, p: *const u8, _: &mut Res) -> Result<Value, Thrown> {
    Ok(Value::Int(i64::from(unsafe { get::<u32>(p) })))
}

fn read_net_uint16(_: &mut dyn Host, p: *const u8, _: &mut Res) -> Result<Value, Thrown> {
    Ok(Value::Int(i64::from(u16::from_be(unsafe { get(p) }))))
}

fn read_sa_family(_: &mut dyn Host, p: *const u8, _: &mut Res) -> Result<Value, Thrown> {
    Ok(Value::Int(i64::from(unsafe {
        get::<libc::sa_family_t>(p)
    })))
}

// ---------------------------------------------------------------------------
// sockaddr
// ---------------------------------------------------------------------------

/// The host name of an `addr` key (`None` after an error).
fn addr_string(host: &mut dyn Host, v: &Value, ctx: &mut Ser) -> Result<Option<Vec<u8>>, Thrown> {
    let s = tmp_string(host, v);
    if s.contains(&0) {
        ctx.err("must not contain any null bytes");
        return Ok(None);
    }
    Ok(Some(s))
}

fn unresolved(ctx: &mut Ser, addr: &[u8], family: &str) {
    let mut m = b"could not resolve address '".to_vec();
    m.extend_from_slice(addr);
    m.extend_from_slice(format!("' to get an {family} address").as_bytes());
    ctx.err(m);
}

fn write_sin_addr(
    host: &mut dyn Host,
    v: &Value,
    field: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let Some(s) = addr_string(host, v, ctx)? else {
        return Ok(());
    };
    match set_inet_addr(host, ctx.sock, ctx.fname, &s)? {
        Some(a) => unsafe { put(field, a) },
        // An error is out already; this one says where it comes from.
        None => unresolved(ctx, &s, "AF_INET"),
    }
    Ok(())
}

fn write_sin6_addr(
    host: &mut dyn Host,
    v: &Value,
    field: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let Some(s) = addr_string(host, v, ctx)? else {
        return Ok(());
    };
    let mut sin6: libc::sockaddr_in6 = unsafe { zeroed() };
    if set_inet6_addr(host, ctx.sock, ctx.fname, &s, &mut sin6)? {
        unsafe { put(field, sin6.sin6_addr) };
    } else {
        unresolved(ctx, &s, "AF_INET6");
    }
    Ok(())
}

fn read_addr(family: c_int, p: *const u8, name: &str, ctx: &mut Res) -> Value {
    match ntop(family, p.cast()) {
        Some(s) => Value::str(s),
        None => {
            ctx.err(format!(
                "could not convert {name} address to string (errno {})",
                errno()
            ));
            Value::Null
        }
    }
}

fn read_sin_addr(_: &mut dyn Host, p: *const u8, ctx: &mut Res) -> Result<Value, Thrown> {
    Ok(read_addr(libc::AF_INET, p, "IPv4", ctx))
}

fn read_sin6_addr(_: &mut dyn Host, p: *const u8, ctx: &mut Res) -> Result<Value, Thrown> {
    Ok(read_addr(libc::AF_INET6, p, "IPv6", ctx))
}

static SOCKADDR_IN: [Field; 3] = [
    field(
        "family",
        false,
        offset_of!(libc::sockaddr_in, sin_family),
        Some(write_sa_family),
        Some(read_sa_family),
    ),
    field(
        "addr",
        false,
        offset_of!(libc::sockaddr_in, sin_addr),
        Some(write_sin_addr),
        Some(read_sin_addr),
    ),
    field(
        "port",
        false,
        offset_of!(libc::sockaddr_in, sin_port),
        Some(write_net_uint16),
        Some(read_net_uint16),
    ),
];

static SOCKADDR_IN6: [Field; 5] = [
    field(
        "family",
        false,
        offset_of!(libc::sockaddr_in6, sin6_family),
        Some(write_sa_family),
        Some(read_sa_family),
    ),
    field(
        "addr",
        false,
        offset_of!(libc::sockaddr_in6, sin6_addr),
        Some(write_sin6_addr),
        Some(read_sin6_addr),
    ),
    field(
        "port",
        false,
        offset_of!(libc::sockaddr_in6, sin6_port),
        Some(write_net_uint16),
        Some(read_net_uint16),
    ),
    field(
        "flowinfo",
        false,
        offset_of!(libc::sockaddr_in6, sin6_flowinfo),
        Some(write_uint32),
        Some(read_uint32),
    ),
    field(
        "scope_id",
        false,
        offset_of!(libc::sockaddr_in6, sin6_scope_id),
        Some(write_uint32),
        Some(read_uint32),
    ),
];

const SUN_PATH: usize = offset_of!(libc::sockaddr_un, sun_path);
const SUN_PATH_LEN: usize = size_of::<libc::sockaddr_un>() - SUN_PATH;

fn write_sun_path(
    host: &mut dyn Host,
    v: &Value,
    sockaddr: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let s = tmp_string(host, v);
    if s.is_empty() {
        ctx.err("the path is must not be empty");
    } else if s.len() >= SUN_PATH_LEN {
        ctx.err(format!(
            "the path is too long, the maximum permitted length is {}",
            SUN_PATH_LEN - 1
        ));
    } else {
        unsafe {
            let path = sockaddr.add(SUN_PATH);
            std::ptr::copy_nonoverlapping(s.as_ptr(), path, s.len());
            *path.add(s.len()) = 0;
        }
    }
    Ok(())
}

fn read_sun_path(_: &mut dyn Host, p: *const u8, ctx: &mut Res) -> Result<Value, Thrown> {
    let path = unsafe { std::slice::from_raw_parts(p.add(SUN_PATH), SUN_PATH_LEN) };
    Ok(match path.iter().position(|&b| b == 0) {
        Some(n) => Value::str(&path[..n]),
        None => {
            ctx.err("could not find a NUL in the path");
            Value::Null
        }
    })
}

static SOCKADDR_UN: [Field; 2] = [
    field(
        "family",
        false,
        offset_of!(libc::sockaddr_un, sun_family),
        Some(write_sa_family),
        Some(read_sa_family),
    ),
    field("path", false, 0, Some(write_sun_path), Some(read_sun_path)),
];

/// from_zval_write_sockaddr_aux: the address and its length.
fn write_sockaddr(
    host: &mut dyn Host,
    v: &Value,
    ctx: &mut Ser,
) -> Result<(*mut u8, usize), Thrown> {
    const NONE: (*mut u8, usize) = (std::ptr::null_mut(), 0);
    let Value::Array(a) = v else {
        ctx.err("expected an array here");
        return Ok(NONE);
    };
    let own = ctx.sock.family.get();
    let mut family = own;
    if let Some(elem) = find(a, "family").filter(|e| !matches!(e, Value::Null)) {
        ctx.path.keys.push("family".to_string());
        write_int(host, elem, (&mut family as *mut c_int).cast(), ctx)?;
        ctx.path.keys.pop();
        if ctx.failed() {
            return Ok(NONE);
        }
    }
    let (len, fields): (usize, &[Field]) = match family {
        libc::AF_INET => {
            if own != libc::AF_INET && own != libc::AF_INET6 {
                ctx.err(format!(
                    "the specified family (number {family}) is not supported on this socket"
                ));
                return Ok(NONE);
            }
            (size_of::<libc::sockaddr_in>(), &SOCKADDR_IN)
        }
        libc::AF_INET6 => {
            if own != libc::AF_INET6 {
                ctx.err("the specified family (AF_INET6) is not supported on this socket");
                return Ok(NONE);
            }
            (size_of::<libc::sockaddr_in6>(), &SOCKADDR_IN6)
        }
        libc::AF_UNIX => {
            if own != libc::AF_UNIX {
                ctx.err("the specified family (AF_UNIX) is not supported on this socket");
                return Ok(NONE);
            }
            (size_of::<libc::sockaddr_un>(), &SOCKADDR_UN)
        }
        _ => {
            ctx.err("the only families currently supported are AF_INET, AF_INET6 and AF_UNIX");
            return Ok(NONE);
        }
    };
    if !ctx.fill_sockaddr {
        // The peer's family decides how the name is read, not the one given
        // here: room for any (php allocates `len` and reads past it).
        let room = len.max(size_of::<libc::sockaddr_storage>());
        return Ok((ctx.alloc(room), len));
    }
    let p = ctx.alloc(len);
    write_aggregation(host, v, p, fields, ctx)?;
    unsafe { (*p.cast::<libc::sockaddr>()).sa_family = family as _ };
    if family != libc::AF_UNIX {
        return Ok((p, len));
    }
    // The size of the structure would not do for a path in the abstract
    // namespace.
    let path = unsafe { std::slice::from_raw_parts(p.add(SUN_PATH), SUN_PATH_LEN) };
    let n = if path[0] == 0 {
        1 + cut(&path[1..]).len()
    } else {
        cut(path).len()
    };
    Ok((p, SUN_PATH + n))
}

/// to_zval_read_sockaddr_aux
fn read_sockaddr(host: &mut dyn Host, p: *const u8, ctx: &mut Res) -> Result<Value, Thrown> {
    let family = c_int::from(unsafe { (*p.cast::<libc::sockaddr>()).sa_family });
    match family {
        0 => Ok(Value::Null),
        libc::AF_INET => read_aggregation(host, p, &SOCKADDR_IN, ctx),
        libc::AF_INET6 => read_aggregation(host, p, &SOCKADDR_IN6, ctx),
        libc::AF_UNIX => read_aggregation(host, p, &SOCKADDR_UN, ctx),
        _ => {
            ctx.err(format!(
                "cannot read struct sockaddr with family {family}; not supported"
            ));
            Ok(Value::Null)
        }
    }
}

// ---------------------------------------------------------------------------
// cmsghdr
// ---------------------------------------------------------------------------

pub(super) fn cmsg_space(len: usize) -> usize {
    unsafe { libc::CMSG_SPACE(len as u32) as usize }
}

fn cmsg_len(len: usize) -> usize {
    unsafe { libc::CMSG_LEN(len as u32) as usize }
}

/// from_zval_write_control: one message at `offset` of the control buffer,
/// which grows as needed.
fn write_control(
    host: &mut dyn Host,
    v: &Value,
    buf: &mut Buf,
    control_len: &mut usize,
    offset: &mut usize,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let (mut level, mut ty): (c_int, c_int) = (0, 0);
    for (name, field_) in [("level", &mut level), ("type", &mut ty)] {
        let f = [field(name, false, 0, Some(write_int), None)];
        write_aggregation(host, v, (field_ as *mut c_int).cast(), &f, ctx)?;
        if ctx.failed() {
            return Ok(());
        }
    }
    let Some(entry) = registry_entry(level, ty) else {
        ctx.err(format!(
            "cmsghdr with level {level} and type {ty} not supported"
        ));
        return Ok(());
    };
    let data_len = match entry.calc {
        Calc::Fixed => entry.size,
        Calc::ScmRights => {
            let data = match v {
                Value::Array(a) => find(a, "data"),
                _ => None,
            };
            let Some(data) = data else {
                ctx.err("cmsghdr should have a 'data' element here");
                return Ok(());
            };
            let Some(n) = scm_rights_space(data, ctx) else {
                return Ok(());
            };
            n
        }
    };
    let req_space = cmsg_space(data_len);
    if *control_len - *offset < req_space {
        *control_len += 2 * req_space;
        buf.grow(*control_len);
    }
    let hdr = unsafe { buf.ptr().add(*offset) };
    let data = unsafe {
        let h = hdr.cast::<libc::cmsghdr>();
        (*h).cmsg_level = level;
        (*h).cmsg_type = ty;
        (*h).cmsg_len = cmsg_len(data_len) as _;
        libc::CMSG_DATA(h)
    };
    let f = [field("data", false, 0, Some(entry.from), None)];
    write_aggregation(host, v, data, &f, ctx)?;
    *offset += req_space;
    Ok(())
}

fn write_control_array(
    host: &mut dyn Host,
    v: &Value,
    msghdr: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let Value::Array(a) = v else {
        ctx.err("expected an array here");
        return Ok(());
    };
    if a.is_empty() {
        return Ok(());
    }
    // estimate each message at 20 bytes
    let mut control_len = a.len() * cmsg_space(20);
    let mut buf = Buf::new(control_len);
    let mut offset = 0;
    for (i, elem) in a.values().enumerate() {
        if ctx.failed() {
            break;
        }
        ctx.path.keys.push(format!("element #{i}"));
        write_control(host, elem, &mut buf, &mut control_len, &mut offset, ctx)?;
        ctx.path.keys.pop();
    }
    let msg = unsafe { &mut *msghdr.cast::<libc::msghdr>() };
    msg.msg_control = buf.ptr().cast();
    msg.msg_controllen = offset as _;
    // (the memory stays where it is when the buffer moves)
    ctx.allocations.push(buf);
    Ok(())
}

/// to_zval_read_cmsg_data
fn read_cmsg_data(host: &mut dyn Host, p: *const u8, ctx: &mut Res) -> Result<Value, Thrown> {
    let cmsg = unsafe { &*p.cast::<libc::cmsghdr>() };
    let Some(entry) = registry_entry(cmsg.cmsg_level, cmsg.cmsg_type) else {
        ctx.err(format!(
            "cmsghdr with level {} and type {} not supported",
            cmsg.cmsg_level, cmsg.cmsg_type
        ));
        return Ok(Value::Null);
    };
    // A truncated message (MSG_CTRUNC) keeps its length on macOS; php reads
    // on behind the buffer then.
    #[allow(clippy::unnecessary_cast)] // socklen_t on macOS, size_t on Linux
    let len = (cmsg.cmsg_len as usize).min(ctx.control_end - p as usize);
    if cmsg_len(entry.size) > len {
        ctx.err(format!(
            "the cmsghdr structure is unexpectedly small; expected a length of at least {}, but got {len}",
            cmsg_len(entry.size)
        ));
        return Ok(Value::Null);
    }
    ctx.cmsg_len = len;
    (entry.to)(host, unsafe { libc::CMSG_DATA(cmsg) }, ctx)
}

static CONTROL: [Field; 3] = [
    field(
        "level",
        false,
        offset_of!(libc::cmsghdr, cmsg_level),
        None,
        Some(read_int),
    ),
    field(
        "type",
        false,
        offset_of!(libc::cmsghdr, cmsg_type),
        None,
        Some(read_int),
    ),
    field("data", false, 0, None, Some(read_cmsg_data)),
];

fn read_control_array(host: &mut dyn Host, p: *const u8, ctx: &mut Res) -> Result<Value, Thrown> {
    let msg = p.cast::<libc::msghdr>();
    #[allow(clippy::unnecessary_cast)] // socklen_t on macOS, size_t on Linux
    let control_len = unsafe { (*msg).msg_controllen } as usize;
    ctx.control_end = unsafe { (*msg).msg_control } as usize + control_len;
    let mut out = PhpArray::new();
    let mut i = 1;
    let mut cmsg = unsafe { libc::CMSG_FIRSTHDR(msg) };
    while !cmsg.is_null() && !ctx.failed() {
        ctx.path.keys.push(format!("element #{i}"));
        i += 1;
        out.push(read_aggregation(host, cmsg.cast(), &CONTROL, ctx)?);
        ctx.path.keys.pop();
        cmsg = unsafe { libc::CMSG_NXTHDR(msg, cmsg) };
    }
    Ok(Value::Array(out))
}

// ---------------------------------------------------------------------------
// msghdr
// ---------------------------------------------------------------------------

fn write_name(
    host: &mut dyn Host,
    v: &Value,
    msghdr: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let (p, len) = write_sockaddr(host, v, ctx)?;
    let msg = unsafe { &mut *msghdr.cast::<libc::msghdr>() };
    msg.msg_name = p.cast();
    msg.msg_namelen = len as _;
    Ok(())
}

fn read_name(host: &mut dyn Host, p: *const u8, ctx: &mut Res) -> Result<Value, Thrown> {
    let name: *const u8 = unsafe { get(p) };
    if name.is_null() {
        return Ok(Value::Null);
    }
    read_sockaddr(host, name, ctx)
}

/// One buffer of `len` bytes as the message's iovec.
fn single_iov(msg: &mut libc::msghdr, len: usize, ctx: &mut Ser) {
    let iov = ctx.alloc(size_of::<libc::iovec>()).cast::<libc::iovec>();
    unsafe {
        (*iov).iov_base = ctx.alloc(len).cast();
        (*iov).iov_len = len;
    }
    msg.msg_iov = iov;
    msg.msg_iovlen = 1;
}

fn write_buffer_size(
    host: &mut dyn Host,
    v: &Value,
    msghdr: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let Some(n) = integer(host, v, ctx)? else {
        return Ok(());
    };
    if !(0..=MAX_USER_BUFF_SIZE).contains(&n) {
        ctx.err(format!(
            "the buffer size must be between 1 and {MAX_USER_BUFF_SIZE}; given {n}"
        ));
        return Ok(());
    }
    let msg = unsafe { &mut *msghdr.cast::<libc::msghdr>() };
    single_iov(msg, n as usize, ctx);
    Ok(())
}

fn write_iov_array(
    host: &mut dyn Host,
    v: &Value,
    msghdr: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let Value::Array(a) = v else {
        ctx.err("expected an array here");
        return Ok(());
    };
    if a.is_empty() {
        return Ok(());
    }
    let iov = ctx
        .alloc(a.len() * size_of::<libc::iovec>())
        .cast::<libc::iovec>();
    for (i, elem) in a.values().enumerate() {
        let s = tmp_string(host, elem);
        unsafe {
            let base = ctx.alloc(s.len());
            std::ptr::copy_nonoverlapping(s.as_ptr(), base, s.len());
            (*iov.add(i)).iov_base = base.cast();
            (*iov.add(i)).iov_len = s.len();
        }
    }
    let msg = unsafe { &mut *msghdr.cast::<libc::msghdr>() };
    msg.msg_iov = iov;
    msg.msg_iovlen = a.len() as _;
    Ok(())
}

fn write_controllen(
    host: &mut dyn Host,
    v: &Value,
    msghdr: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let mut len: u32 = 0;
    write_uint32(host, v, (&mut len as *mut u32).cast(), ctx)?;
    if ctx.failed() {
        return Ok(());
    }
    if len == 0 {
        ctx.err("controllen cannot be 0");
        return Ok(());
    }
    let msg = unsafe { &mut *msghdr.cast::<libc::msghdr>() };
    msg.msg_control = ctx.alloc(len as usize).cast();
    msg.msg_controllen = len as _;
    Ok(())
}

static MSGHDR_SEND: [Field; 3] = [
    field("name", false, 0, Some(write_name), None),
    field("iov", false, 0, Some(write_iov_array), None),
    field("control", false, 0, Some(write_control_array), None),
];

pub(super) fn write_msghdr_send(
    host: &mut dyn Host,
    v: &Value,
    msghdr: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    write_aggregation(host, v, msghdr, &MSGHDR_SEND, ctx)
}

/// For recvmsg(): a `buffer_size` instead of an iov array, a `controllen`
/// instead of the control messages.
static MSGHDR_RECV: [Field; 3] = [
    field("name", false, 0, Some(write_name), None),
    field("buffer_size", false, 0, Some(write_buffer_size), None),
    field("controllen", true, 0, Some(write_controllen), None),
];

pub(super) fn write_msghdr_recv(
    host: &mut dyn Host,
    v: &Value,
    msghdr: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    ctx.fill_sockaddr = false;
    write_aggregation(host, v, msghdr, &MSGHDR_RECV, ctx)?;
    ctx.fill_sockaddr = true;
    if ctx.failed() {
        return Ok(());
    }
    let msg = unsafe { &mut *msghdr.cast::<libc::msghdr>() };
    if msg.msg_iovlen == 0 {
        single_iov(msg, DEFAULT_BUFF_SIZE, ctx);
    }
    Ok(())
}

fn read_iov(_: &mut dyn Host, p: *const u8, ctx: &mut Res) -> Result<Value, Thrown> {
    let msg = unsafe { &*p.cast::<libc::msghdr>() };
    let mut left = ctx.recvmsg_ret;
    let mut out = PhpArray::new();
    #[allow(clippy::unnecessary_cast)] // int on macOS, size_t on Linux
    let n = msg.msg_iovlen as usize;
    for i in 0..n {
        if left == 0 {
            break;
        }
        let iov = unsafe { &*msg.msg_iov.add(i) };
        let len = iov.iov_len.min(left);
        let bytes = unsafe { std::slice::from_raw_parts(iov.iov_base as *const u8, len) };
        out.push(Value::str(bytes));
        left -= len;
    }
    Ok(Value::Array(out))
}

static MSGHDR: [Field; 4] = [
    field(
        "name",
        false,
        offset_of!(libc::msghdr, msg_name),
        None,
        Some(read_name),
    ),
    field("control", false, 0, None, Some(read_control_array)),
    field("iov", false, 0, None, Some(read_iov)),
    field(
        "flags",
        false,
        offset_of!(libc::msghdr, msg_flags),
        None,
        Some(read_int),
    ),
];

pub(super) fn read_msghdr(
    host: &mut dyn Host,
    p: *const u8,
    ctx: &mut Res,
) -> Result<Value, Thrown> {
    read_aggregation(host, p, &MSGHDR, ctx)
}

// ---------------------------------------------------------------------------
// in6_pktinfo
// ---------------------------------------------------------------------------

fn write_ifindex(
    host: &mut dyn Host,
    v: &Value,
    field: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let index = if let Value::Int(n) = v {
        match u32::try_from(*n) {
            Ok(n) => n,
            Err(_) => {
                ctx.err(format!(
                    "the interface index cannot be negative or larger than {}; given {n}",
                    u32::MAX
                ));
                return Ok(());
            }
        }
    } else {
        let s = tmp_string(host, v);
        let c = CString::new(cut(&s)).unwrap_or_default();
        let n = unsafe { libc::if_nametoindex(c.as_ptr()) };
        if n == 0 {
            let mut m = b"no interface with name \"".to_vec();
            m.extend_from_slice(cut(&s));
            m.extend_from_slice(b"\" could be found");
            ctx.err(m);
            return Ok(());
        }
        n
    };
    unsafe { put(field, index) };
    Ok(())
}

static IN6_PKTINFO: [Field; 2] = [
    field(
        "addr",
        true,
        offset_of!(libc::in6_pktinfo, ipi6_addr),
        Some(write_sin6_addr),
        Some(read_sin6_addr),
    ),
    field(
        "ifindex",
        true,
        offset_of!(libc::in6_pktinfo, ipi6_ifindex),
        Some(write_ifindex),
        Some(read_uint32),
    ),
];

pub(super) fn write_in6_pktinfo(
    host: &mut dyn Host,
    v: &Value,
    field: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    write_aggregation(host, v, field, &IN6_PKTINFO, ctx)
}

pub(super) fn read_in6_pktinfo(
    host: &mut dyn Host,
    p: *const u8,
    ctx: &mut Res,
) -> Result<Value, Thrown> {
    read_aggregation(host, p, &IN6_PKTINFO, ctx)
}

// ---------------------------------------------------------------------------
// ucred (macOS has no SO_PASSCRED and none of the BSD ones)
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod ucred {
    use super::*;

    fn write_pid_t(
        host: &mut dyn Host,
        v: &Value,
        field: *mut u8,
        ctx: &mut Ser,
    ) -> Result<(), Thrown> {
        let Some(n) = integer(host, v, ctx)? else {
            return Ok(());
        };
        match libc::pid_t::try_from(n) {
            Ok(n) if n >= 0 => unsafe { put(field, n) },
            _ => ctx.err("given PHP integer is out of bounds for a pid_t value"),
        }
        Ok(())
    }

    fn write_uid_t(
        host: &mut dyn Host,
        v: &Value,
        field: *mut u8,
        ctx: &mut Ser,
    ) -> Result<(), Thrown> {
        if let Some(n) = write_integer::<libc::uid_t>(host, v, ctx, "a uid_t value")? {
            unsafe { put(field, n) };
        }
        Ok(())
    }

    static UCRED: [Field; 3] = [
        field(
            "pid",
            true,
            offset_of!(libc::ucred, pid),
            Some(write_pid_t),
            Some(read_int),
        ),
        field(
            "uid",
            true,
            offset_of!(libc::ucred, uid),
            Some(write_uid_t),
            Some(read_uint32),
        ),
        field(
            "gid",
            true,
            offset_of!(libc::ucred, gid),
            Some(write_uid_t),
            Some(read_uint32),
        ),
    ];

    pub(in super::super) fn write_ucred(
        host: &mut dyn Host,
        v: &Value,
        field: *mut u8,
        ctx: &mut Ser,
    ) -> Result<(), Thrown> {
        write_aggregation(host, v, field, &UCRED, ctx)
    }

    pub(in super::super) fn read_ucred(
        host: &mut dyn Host,
        p: *const u8,
        ctx: &mut Res,
    ) -> Result<Value, Thrown> {
        read_aggregation(host, p, &UCRED, ctx)
    }
}
#[cfg(target_os = "linux")]
pub(super) use ucred::{read_ucred, write_ucred};

// ---------------------------------------------------------------------------
// SCM_RIGHTS
// ---------------------------------------------------------------------------

/// calculate_scm_rights_space (`None` after an error).
fn scm_rights_space(v: &Value, ctx: &mut Ser) -> Option<usize> {
    let Value::Array(a) = v else {
        ctx.err("expected an array here");
        return None;
    };
    if a.is_empty() {
        ctx.err("expected at least one element in this array");
        return None;
    }
    Some(a.len() * size_of::<c_int>())
}

/// _php_stream_cast's REPORT_ERRORS warning.
fn cast_warning(host: &mut dyn Host, fname: &str, ty: &str) -> Result<(), Thrown> {
    let msg = format!("Cannot represent a stream of type {ty} as a File Descriptor");
    let e = StreamError::warning(Code::CastNotSupported, OF_STREAM, msg);
    stream_errors::add(host, fname, e)
}

/// php_stream_cast(PHP_STREAM_AS_FD): `None` after the warnings. A user
/// stream leads to the one its `stream_cast` returns, a php://temp stream
/// moves to a file.
fn stream_as_fd(host: &mut dyn Host, v: &Value, ctx: &mut Ser) -> Result<Option<c_int>, Thrown> {
    let Value::Resource(r) = v else {
        return Ok(None);
    };
    let me = r.id;
    if us::with(host, v, |_, _| ()).is_some() {
        host.stream_flush(v);
        let was = host.stream_no_fclose(v, true);
        let inner = us::with(host, v, |s, h| {
            s.sync(h);
            s.cast(h, us::CAST_AS_STDIO, true, me)
        });
        host.stream_no_fclose(v, was);
        if let Some(inner) = inner.flatten() {
            if let Some(fd) = stream_as_fd(host, &inner, ctx)? {
                // The stream may end with `inner`: keep its descriptor.
                // SAFETY: `inner` has it open here.
                let kept = unsafe { std::os::fd::BorrowedFd::borrow_raw(fd) }.try_clone_to_owned();
                if let Ok(kept) = kept {
                    let fd = kept.as_raw_fd();
                    ctx.fds.push(kept);
                    return Ok(Some(fd));
                }
            }
        }
        cast_warning(host, ctx.fname, "user-space")?;
        return Ok(None);
    }
    let lost = host
        .stream_meta(v)
        .filter(|m| !m.seekable)
        .map_or(0, |m| m.unread_bytes);
    match host.stream_dup_fd(v) {
        // The filter's or the temporary file's error is already raised.
        Err("FILTERED") => return Ok(None),
        // (a failed dup() alone does not matter: the stream's own
        // descriptor is sent, synchronized now)
        Err(label) if label != "STDIO" => {
            let ty = match label {
                "Unknown" => host.stream_meta(v).map_or(label, |m| m.stream_type),
                _ => label,
            };
            cast_warning(host, ctx.fname, ty)?;
            return Ok(None);
        }
        _ => {}
    }
    let Some((fd, _)) = host.stream_select_fd(v) else {
        return Ok(None);
    };
    if lost > 0 {
        let msg = format!("{lost} bytes of buffered data lost during stream conversion!");
        crate::warn(host, ctx.fname, &msg)?;
    }
    Ok(Some(fd))
}

/// from_zval_write_fd_array_aux: the descriptor of one element. (A
/// reference is not followed, as in php.)
fn element_fd(host: &mut dyn Host, v: &Value, ctx: &mut Ser) -> Result<c_int, Thrown> {
    if matches!(v, Value::Ref(_)) {
        ctx.err("expected a Socket object or a stream resource");
        return Ok(-1);
    }
    if let Some(s) = crate::zend::object_handlers::payload::<Sock>(v) {
        let fd = s.fd.get();
        if fd < 0 {
            ctx.err("socket is already closed");
        }
        return Ok(fd);
    }
    if !matches!(v, Value::Resource(_)) {
        ctx.err("expected a Socket object or a stream resource");
        return Ok(-1);
    }
    if host.stream_kind(v).is_none() {
        ctx.err("resource is not a stream");
        return Ok(-1);
    }
    if let Some(fd) = stream_as_fd(host, v, ctx)? {
        return Ok(fd);
    }
    ctx.err("cast stream to file descriptor failed");
    Ok(-1)
}

pub(super) fn write_fd_array(
    host: &mut dyn Host,
    v: &Value,
    field: *mut u8,
    ctx: &mut Ser,
) -> Result<(), Thrown> {
    let Value::Array(a) = v else {
        ctx.err("expected an array here");
        return Ok(());
    };
    // The room is scm_rights_space()'s: one int for each element.
    for (i, elem) in a.values().enumerate() {
        ctx.path.keys.push(format!("element #{}", i + 1));
        let fd = element_fd(host, elem, ctx)?;
        ctx.path.keys.pop();
        if ctx.failed() {
            break;
        }
        unsafe { put(field.add(i * size_of::<c_int>()), fd) };
    }
    Ok(())
}

pub(super) fn read_fd_array(
    host: &mut dyn Host,
    p: *const u8,
    ctx: &mut Res,
) -> Result<Value, Thrown> {
    let n = (ctx.cmsg_len - cmsg_len(0)) / size_of::<c_int>();
    let mut out = PhpArray::with_capacity(n);
    for i in 0..n {
        let fd: c_int = unsafe { get(p.add(i * size_of::<c_int>())) };
        let mut st: libc::stat = unsafe { zeroed() };
        if unsafe { libc::fstat(fd, &mut st) } == -1 {
            ctx.err(format!(
                "error creating resource for received file descriptor {fd}: fstat() call failed with errno {}",
                errno()
            ));
            return Ok(Value::Null);
        }
        if st.st_mode & libc::S_IFMT == libc::S_IFSOCK {
            let (v, s): (Value, Rc<Sock>) = new_socket(host, ctx.fname)?;
            if !import_file_descriptor(host, &s, ctx.fname, fd)? {
                ctx.err(format!(
                    "error getting protocol descriptor {fd}: getsockopt() call failed with errno {}",
                    errno()
                ));
                return Ok(Value::Null);
            }
            out.push(v);
        } else {
            let owned = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
            let Some(v) = host.stream_from_fd(owned) else {
                continue;
            };
            host.stream_set_mode(&v, b"rw");
            out.push(v);
        }
    }
    Ok(Value::Array(out))
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

/// A native structure and the memory it points to.
pub(super) struct Native {
    structure: Buf,
    _allocations: Vec<Buf>,
    _fds: Vec<OwnedFd>,
}

impl Native {
    pub(super) fn ptr(&mut self) -> *mut u8 {
        self.structure.ptr()
    }
}

/// from_zval_run_conversions with err_msg_dispose: the structure, or `None`
/// after the warning.
pub(super) fn from_value(
    host: &mut dyn Host,
    fname: &str,
    sock: &Sock,
    v: &Value,
    writer: Writer,
    size: usize,
    top: &str,
) -> Result<Option<Native>, Thrown> {
    let mut ctx = Ser {
        path: Path::new(top),
        fname,
        sock,
        fill_sockaddr: true,
        allocations: Vec::new(),
        fds: Vec::new(),
    };
    let mut structure = Buf::new(size);
    writer(host, v, structure.ptr(), &mut ctx)?;
    if let Some(m) = ctx.path.err {
        crate::warn(host, fname, &m)?;
        return Ok(None);
    }
    Ok(Some(Native {
        structure,
        _allocations: ctx.allocations,
        _fds: ctx.fds,
    }))
}

/// to_zval_run_conversions with err_msg_dispose.
pub(super) fn to_value(
    host: &mut dyn Host,
    fname: &str,
    p: *const u8,
    reader: Reader,
    top: &str,
    recvmsg_ret: usize,
) -> Result<Option<Value>, Thrown> {
    let mut ctx = Res {
        path: Path::new(top),
        fname,
        recvmsg_ret,
        cmsg_len: 0,
        control_end: 0,
    };
    let v = reader(host, p, &mut ctx)?;
    if let Some(m) = ctx.path.err {
        crate::warn(host, fname, &m)?;
        return Ok(None);
    }
    Ok(Some(v))
}
