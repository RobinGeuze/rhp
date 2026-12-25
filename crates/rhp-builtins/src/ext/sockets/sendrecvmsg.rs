//! sendrecvmsg.c: socket_sendmsg, socket_recvmsg, socket_cmsg_space and the
//! IPV6_PKTINFO socket option, on the conversions of conversions.rs.

use std::ffi::c_int;
use std::mem::size_of;

use rhp_values::ops::deref;
use rhp_values::Value;

use super::conversions::{self as conv, from_value, to_value, Reader, Writer};
use super::{closed_check, constant, socket_arg, socket_error, sockets_strerror, Sock, LAST_ERROR};
use crate::main::streams::errno;
use crate::zend::zpp::{value_error, zpp_long};
use crate::{Host, Thrown};

/// How the size of a message's data is found (`calc_space`).
pub(super) enum Calc {
    /// The entry's `size`.
    Fixed,
    /// calculate_scm_rights_space
    ScmRights,
}

/// `ancillary_reg_entry`
pub(super) struct Entry {
    pub(super) size: usize,
    var_el_size: usize,
    pub(super) calc: Calc,
    pub(super) from: Writer,
    pub(super) to: Reader,
}

/// get_ancillary_reg_entry: the control messages php can convert, where the
/// platform has them.
pub(super) fn registry_entry(level: c_int, ty: c_int) -> Option<Entry> {
    let is = |name: &str| constant(name) == Some(i64::from(ty));
    let fixed = |size, from: Writer, to: Reader| Entry {
        size,
        var_el_size: 0,
        calc: Calc::Fixed,
        from,
        to,
    };
    match level {
        libc::IPPROTO_IPV6 if is("IPV6_PKTINFO") => Some(fixed(
            size_of::<libc::in6_pktinfo>(),
            conv::write_in6_pktinfo,
            conv::read_in6_pktinfo,
        )),
        libc::IPPROTO_IPV6 if is("IPV6_HOPLIMIT") || is("IPV6_TCLASS") => {
            Some(fixed(size_of::<c_int>(), conv::write_int, conv::read_int))
        }
        #[cfg(target_os = "linux")]
        libc::SOL_SOCKET if ty == libc::SCM_CREDENTIALS => Some(fixed(
            size_of::<libc::ucred>(),
            conv::write_ucred,
            conv::read_ucred,
        )),
        libc::SOL_SOCKET if ty == libc::SCM_RIGHTS => Some(Entry {
            size: 0,
            var_el_size: size_of::<c_int>(),
            calc: Calc::ScmRights,
            from: conv::write_fd_array,
            to: conv::read_fd_array,
        }),
        _ => None,
    }
}

/// `LONG_CHECK_VALID_INT`
fn valid_int(f: &str, n: usize, pname: &str, v: i64) -> Result<c_int, Thrown> {
    c_int::try_from(v).map_err(|_| {
        value_error(
            f,
            n,
            pname,
            &format!("must be between {} and {}", c_int::MIN, c_int::MAX),
        )
    })
}

pub(super) fn fn_socket_sendmsg(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "socket_sendmsg";
    let sock = socket_arg(host, args, 0, f, false)?;
    let msg = args.get(1).map(deref).unwrap_or(Value::Null);
    let flags = match args.get(2) {
        Some(_) => zpp_long(host, args, 2, f, "flags")?,
        None => 0,
    };
    let flags = valid_int(f, 3, "flags", flags)?;
    closed_check(&sock, f)?;
    let size = size_of::<libc::msghdr>();
    let Some(mut native) = from_value(
        host,
        f,
        &sock,
        &msg,
        conv::write_msghdr_send,
        size,
        "msghdr",
    )?
    else {
        return Ok(Value::Bool(false));
    };
    let r = unsafe { libc::sendmsg(sock.fd.get(), native.ptr().cast(), flags) };
    if r == -1 {
        socket_error(host, &sock, f, "Error in sendmsg", errno())?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Int(r as i64))
}

pub(super) fn fn_socket_recvmsg(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "socket_recvmsg";
    let sock = socket_arg(host, args, 0, f, false)?;
    let msg = args.get(1).map(deref).unwrap_or(Value::Null);
    let flags = match args.get(2) {
        Some(_) => zpp_long(host, args, 2, f, "flags")?,
        None => 0,
    };
    let flags = valid_int(f, 3, "flags", flags)?;
    closed_check(&sock, f)?;
    let size = size_of::<libc::msghdr>();
    let Some(mut native) = from_value(
        host,
        f,
        &sock,
        &msg,
        conv::write_msghdr_recv,
        size,
        "msghdr",
    )?
    else {
        return Ok(Value::Bool(false));
    };
    let r = unsafe { libc::recvmsg(sock.fd.get(), native.ptr().cast(), flags) };
    if r == -1 {
        let e = errno();
        LAST_ERROR.with(|g| g.set(e));
        crate::warn(
            host,
            f,
            &format!("Error in recvmsg [{e}]: {}", sockets_strerror(e)),
        )?;
        return Ok(Value::Bool(false));
    }
    let v = to_value(
        host,
        f,
        native.ptr(),
        conv::read_msghdr,
        "msghdr",
        r as usize,
    )?;
    if let Some(Value::Ref(rc)) = args.get(1) {
        let old = std::mem::replace(&mut *rc.borrow_mut(), v.unwrap_or(Value::Bool(false)));
        drop(old);
    }
    Ok(Value::Int(r as i64))
}

pub(super) fn fn_socket_cmsg_space(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "socket_cmsg_space";
    let level = zpp_long(host, args, 0, f, "level")?;
    let ty = zpp_long(host, args, 1, f, "type")?;
    let n = match args.get(2) {
        Some(_) => zpp_long(host, args, 2, f, "num")?,
        None => 0,
    };
    let level = valid_int(f, 1, "level", level)?;
    let ty = valid_int(f, 2, "type", ty)?;
    let n = valid_int(f, 3, "num", n)?;
    let Ok(n) = usize::try_from(n) else {
        return Err(value_error(
            f,
            3,
            "num",
            "must be greater than or equal to 0",
        ));
    };
    let Some(entry) = registry_entry(level, ty) else {
        return Err(Thrown::error(
            "ValueError",
            format!("Pair level {level} and/or type {ty} is not supported"),
        ));
    };
    // CMSG_SPACE in 64 bits: the libc crate's takes a 32-bit length.
    let base = conv::cmsg_space(0);
    let align = conv::cmsg_space(1) - base;
    let size = entry.size + n * entry.var_el_size;
    Ok(Value::Int((base + size.next_multiple_of(align)) as i64))
}

/// php_do_setsockopt_ipv6_rfc3542: `None` when the option is not one of
/// these.
pub(super) fn set_ipv6_rfc3542(
    host: &mut dyn Host,
    f: &str,
    sock: &Sock,
    opt: c_int,
    value: &Value,
) -> Result<Option<bool>, Thrown> {
    if constant("IPV6_PKTINFO") != Some(i64::from(opt)) {
        return Ok(None);
    }
    let size = size_of::<libc::in6_pktinfo>();
    let writer = conv::write_in6_pktinfo;
    let Some(mut native) = from_value(host, f, sock, value, writer, size, "in6_pktinfo")? else {
        return Ok(Some(false));
    };
    let r = unsafe {
        libc::setsockopt(
            sock.fd.get(),
            libc::IPPROTO_IPV6,
            opt,
            native.ptr().cast(),
            size as libc::socklen_t,
        )
    };
    if r != 0 {
        socket_error(host, sock, f, "Unable to set socket option", errno())?;
    }
    Ok(Some(r == 0))
}

/// php_do_getsockopt_ipv6_rfc3542
pub(super) fn get_ipv6_rfc3542(
    host: &mut dyn Host,
    f: &str,
    sock: &Sock,
    opt: i64,
) -> Result<Option<Value>, Thrown> {
    if constant("IPV6_PKTINFO") != Some(opt) {
        return Ok(None);
    }
    let mut info: libc::in6_pktinfo = unsafe { std::mem::zeroed() };
    if let Err(e) =
        super::getsockopt_raw(sock.fd.get(), libc::IPPROTO_IPV6, opt as c_int, &mut info)
    {
        socket_error(host, sock, f, "unable to get socket option", e)?;
        return Ok(Some(Value::Bool(false)));
    }
    let p = (&info as *const libc::in6_pktinfo).cast();
    let v = to_value(host, f, p, conv::read_in6_pktinfo, "in6_pktinfo", 0)?;
    Ok(Some(v.unwrap_or(Value::Bool(false))))
}
