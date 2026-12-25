//! multicast.c: the multicast options of socket_set_option and
//! socket_get_option. The system calls are in shim.c, which has the
//! platform's structures.

use std::ffi::{c_int, CString};
use std::mem::{size_of, zeroed};

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, PhpArray, Value};

use super::core::{set_inet6_addr, set_inet_addr};
use super::{constant, socket_error, Sock};
use crate::main::streams::errno;
use crate::zend::zpp::{value_error, zval_get_long, zval_get_string, zval_value_name};
use crate::{Host, Thrown};

extern "C" {
    fn rhp_sockets_if_index_to_addr4(fd: c_int, index: u32, out: *mut libc::in_addr) -> c_int;
    fn rhp_sockets_add4_to_if_index(
        fd: c_int,
        addr: *const libc::in_addr,
        index: *mut u32,
    ) -> c_int;
    fn rhp_sockets_mcast_join_leave(
        fd: c_int,
        family: c_int,
        level: c_int,
        group: *const libc::sockaddr_storage,
        group_len: libc::socklen_t,
        index: u32,
        join: c_int,
    ) -> c_int;
    fn rhp_sockets_mcast_source_op(
        fd: c_int,
        family: c_int,
        level: c_int,
        group: *const libc::sockaddr_storage,
        group_len: libc::socklen_t,
        source: *const libc::sockaddr_storage,
        source_len: libc::socklen_t,
        index: u32,
        op: c_int,
    ) -> c_int;
}

/// shim.c's RHP_SOCKETS_* results.
const NO_ADDR: c_int = -2;
const BAD_FAMILY: c_int = -3;
const NO_IPV6: c_int = -4;
const LIST_FAILED: c_int = -5;
const NO_INDEX: c_int = -6;

/// php_string_to_if_index (`None` after the warning).
pub(super) fn string_to_if_index(
    host: &mut dyn Host,
    f: &str,
    name: &[u8],
) -> Result<Option<u32>, Thrown> {
    let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(name.len())];
    let c = CString::new(name).unwrap_or_default();
    let index = unsafe { libc::if_nametoindex(c.as_ptr()) };
    if index != 0 {
        return Ok(Some(index));
    }
    let msg = [
        b"No interface with name \"".as_slice(),
        name,
        b"\" could be found",
    ]
    .concat();
    crate::warn(host, f, &msg)?;
    Ok(None)
}

/// php_get_if_index_from_zval
fn if_index_of(host: &mut dyn Host, f: &str, v: &Value) -> Result<Option<u32>, Thrown> {
    if let Value::Int(n) = v {
        return u32::try_from(*n).map(Some).map_err(|_| {
            Thrown::error(
                "ValueError",
                format!("Index must be between 0 and {}", u32::MAX),
            )
        });
    }
    let name = zval_get_string(host, v)?;
    string_to_if_index(host, f, &name)
}

/// php_if_index_to_addr4 (`None` after the warning).
fn if_index_to_addr4(
    host: &mut dyn Host,
    f: &str,
    sock: &Sock,
    index: u32,
) -> Result<Option<libc::in_addr>, Thrown> {
    let mut addr: libc::in_addr = unsafe { zeroed() };
    if unsafe { rhp_sockets_if_index_to_addr4(sock.fd.get(), index, &mut addr) } == 0 {
        return Ok(Some(addr));
    }
    no_addr(host, f, index, errno())?;
    Ok(None)
}

fn no_addr(host: &mut dyn Host, f: &str, index: u32, e: i32) -> Result<(), Thrown> {
    let msg = format!("Failed obtaining address for interface {index}: error {e}");
    crate::warn(host, f, &msg)
}

/// php_add4_to_if_index (`None` after the warning).
pub(super) fn addr4_to_if_index(
    host: &mut dyn Host,
    f: &str,
    sock: &Sock,
    addr: libc::in_addr,
) -> Result<Option<u32>, Thrown> {
    let mut index = 0;
    let r = unsafe { rhp_sockets_add4_to_if_index(sock.fd.get(), &addr, &mut index) };
    let e = errno();
    let msg = match r {
        0 => return Ok(Some(index)),
        LIST_FAILED => format!("Failed obtaining interfaces list: error {e}"),
        NO_INDEX => format!("Error converting interface name to index: error {e}"),
        _ => format!(
            "The interface with IP address {} was not found",
            std::net::Ipv4Addr::from(u32::from_be(addr.s_addr))
        ),
    };
    crate::warn(host, f, &msg)?;
    Ok(None)
}

/// php_get_address_from_array with php_set_inet46_addr (`None` after the
/// warning).
fn address_of(
    host: &mut dyn Host,
    f: &str,
    sock: &Sock,
    opts: &PhpArray,
    key: &str,
) -> Result<Option<(libc::sockaddr_storage, libc::socklen_t)>, Thrown> {
    let Some(v) = opts.get(&ArrayKey::from_bytes(key.as_bytes())).map(deref) else {
        return Err(Thrown::error(
            "ValueError",
            format!("No key \"{key}\" passed in optval"),
        ));
    };
    let addr = zval_get_string(host, &v)?;
    let mut ss: libc::sockaddr_storage = unsafe { zeroed() };
    let p = &mut ss as *mut libc::sockaddr_storage;
    let len = match sock.family.get() {
        libc::AF_INET => {
            let Some(a) = set_inet_addr(host, sock, f, &addr)? else {
                return Ok(None);
            };
            unsafe { (*p.cast::<libc::sockaddr_in>()).sin_addr = a };
            size_of::<libc::sockaddr_in>()
        }
        libc::AF_INET6 => {
            let mut sin6: libc::sockaddr_in6 = unsafe { zeroed() };
            if !set_inet6_addr(host, sock, f, &addr, &mut sin6)? {
                return Ok(None);
            }
            unsafe { *p.cast::<libc::sockaddr_in6>() = sin6 };
            size_of::<libc::sockaddr_in6>()
        }
        _ => {
            return Err(Thrown::error(
                "ValueError",
                "IP address used in the context of an unexpected type of socket",
            ))
        }
    };
    ss.ss_family = sock.family.get() as _;
    Ok(Some((ss, len as libc::socklen_t)))
}

/// What a MCAST_* option asks for.
#[derive(Clone, Copy)]
enum Op {
    /// Join (or leave) a group.
    Group(bool),
    /// shim.c's number of a source operation.
    Source(c_int),
}

/// The MCAST_* option with this number, where the platform has it
/// (php_mcast_option_name).
fn mcast_option(opt: c_int) -> Option<(&'static str, Op)> {
    [
        ("MCAST_JOIN_GROUP", Op::Group(true)),
        ("MCAST_LEAVE_GROUP", Op::Group(false)),
        ("MCAST_JOIN_SOURCE_GROUP", Op::Source(0)),
        ("MCAST_LEAVE_SOURCE_GROUP", Op::Source(1)),
        ("MCAST_BLOCK_SOURCE", Op::Source(2)),
        ("MCAST_UNBLOCK_SOURCE", Op::Source(3)),
    ]
    .into_iter()
    .find(|(name, _)| constant(name) == Some(i64::from(opt)))
}

/// php_do_mcast_opt: whether the option was set.
fn do_mcast_opt(
    host: &mut dyn Host,
    f: &str,
    sock: &Sock,
    level: c_int,
    (name, op): (&str, Op),
    value: &Value,
) -> Result<bool, Thrown> {
    let opts = match value {
        Value::Array(a) => a.clone(),
        Value::Object(h) => host.object_props_mangled(h),
        Value::Closure(_) => PhpArray::new(),
        _ => {
            return Err(Thrown::type_error(format!(
                "{f}(): Argument #4 ($value) must be of type array when argument #3 ($option) is {name}, {} given",
                zval_value_name(host, value)
            )))
        }
    };
    let Some((group, glen)) = address_of(host, f, sock, &opts, "group")? else {
        return Ok(false);
    };
    let source = match op {
        Op::Group(_) => None,
        Op::Source(_) => match address_of(host, f, sock, &opts, "source")? {
            Some(s) => Some(s),
            None => return Ok(false),
        },
    };
    // (php_get_if_index_from_array: an int behind a reference is a name)
    let index = match opts.get(&ArrayKey::from_bytes(b"interface")) {
        None => 0,
        Some(v) => match if_index_of(host, f, v)? {
            Some(i) => i,
            None => return Ok(false),
        },
    };
    let (fd, family) = (sock.fd.get(), sock.family.get());
    let r = match (op, &source) {
        (Op::Source(n), Some((source, slen))) => unsafe {
            rhp_sockets_mcast_source_op(fd, family, level, &group, glen, source, *slen, index, n)
        },
        (op, _) => unsafe {
            let join = c_int::from(matches!(op, Op::Group(true)));
            rhp_sockets_mcast_join_leave(fd, family, level, &group, glen, index, join)
        },
    };
    let e = errno();
    match r {
        0 => return Ok(true),
        NO_ADDR => no_addr(host, f, index, e)?,
        BAD_FAMILY if source.is_none() => {
            return Err(Thrown::error(
                "ValueError",
                format!("Option {name} is inapplicable to this socket type"),
            ))
        }
        BAD_FAMILY => {
            let msg = format!("Option {name} is inapplicable to this socket type");
            crate::warn(host, f, &msg)?;
        }
        NO_IPV6 => {
            let msg = format!("This platform does not support {name} for IPv6 sockets");
            crate::warn(host, f, &msg)?;
        }
        _ => socket_error(host, sock, f, "Unable to set socket option", e)?,
    }
    Ok(false)
}

fn setsockopt<T>(
    host: &mut dyn Host,
    f: &str,
    sock: &Sock,
    level: c_int,
    opt: c_int,
    v: &T,
) -> Result<Option<bool>, Thrown> {
    let r = unsafe {
        libc::setsockopt(
            sock.fd.get(),
            level,
            opt,
            (v as *const T).cast(),
            size_of::<T>() as libc::socklen_t,
        )
    };
    if r != 0 {
        socket_error(host, sock, f, "Unable to set socket option", errno())?;
    }
    Ok(Some(r == 0))
}

/// php_do_setsockopt_ip_mcast: `None` when the option is not one of these.
pub(super) fn set_ip_mcast(
    host: &mut dyn Host,
    f: &str,
    sock: &Sock,
    opt: c_int,
    value: &Value,
) -> Result<Option<bool>, Thrown> {
    let level = libc::IPPROTO_IP;
    if let Some(o) = mcast_option(opt) {
        return do_mcast_opt(host, f, sock, level, o, value).map(Some);
    }
    match opt {
        libc::IP_MULTICAST_IF => {
            let Some(index) = if_index_of(host, f, value)? else {
                return Ok(Some(false));
            };
            let Some(addr) = if_index_to_addr4(host, f, sock, index)? else {
                return Ok(Some(false));
            };
            setsockopt(host, f, sock, level, opt, &addr)
        }
        libc::IP_MULTICAST_LOOP => {
            let on = u8::from(crate::zend::object_handlers::is_true(host, value)?);
            setsockopt(host, f, sock, level, opt, &on)
        }
        libc::IP_MULTICAST_TTL => {
            let Ok(ttl) = u8::try_from(zval_get_long(host, value)?) else {
                return Err(value_error(f, 4, "value", "must be between 0 and 255"));
            };
            setsockopt(host, f, sock, level, opt, &ttl)
        }
        _ => Ok(None),
    }
}

/// php_do_setsockopt_ipv6_mcast
pub(super) fn set_ipv6_mcast(
    host: &mut dyn Host,
    f: &str,
    sock: &Sock,
    opt: c_int,
    value: &Value,
) -> Result<Option<bool>, Thrown> {
    let level = libc::IPPROTO_IPV6;
    if let Some(o) = mcast_option(opt) {
        return do_mcast_opt(host, f, sock, level, o, value).map(Some);
    }
    match opt {
        libc::IPV6_MULTICAST_IF => {
            let Some(index) = if_index_of(host, f, value)? else {
                return Ok(Some(false));
            };
            setsockopt(host, f, sock, level, opt, &index)
        }
        libc::IPV6_MULTICAST_LOOP => {
            let on = c_int::from(crate::zend::object_handlers::is_true(host, value)?);
            setsockopt(host, f, sock, level, opt, &on)
        }
        libc::IPV6_MULTICAST_HOPS => {
            let hops = zval_get_long(host, value)?;
            if !(-1..=255).contains(&hops) {
                return Err(value_error(f, 4, "value", "must be between -1 and 255"));
            }
            setsockopt(host, f, sock, level, opt, &(hops as c_int))
        }
        _ => Ok(None),
    }
}
