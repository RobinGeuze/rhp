//! The large objects.

use std::ffi::c_int;

use rhp_values::Value;

use super::libpq::c_string;
use super::*;
use crate::ext::standard::file;

const FALSE: Value = Value::Bool(false);
const TRUE: Value = Value::Bool(true);
const PGSQL_LO_READ_BUF_SIZE: usize = 8192;

fn oid_value(oid: Oid) -> Value {
    Value::Int(oid.into())
}

fn invalid_oid() -> Thrown {
    Thrown::error("ValueError", "Invalid OID value passed")
}

/// The `$oid` that may be a string or an int, and nothing else.
fn wanted_oid(cx: &Cx, v: &Value) -> Result<Oid, Thrown> {
    match v {
        Value::Str(s) => oid_string(s.as_bytes()).ok_or_else(invalid_oid),
        Value::Int(n) if *n < 0 => Err(invalid_oid()),
        Value::Int(n) => Ok(*n as Oid),
        v => Err(Thrown::type_error(format!(
            "OID value must be of type string|int, {} given",
            zpp::zval_value_name(&*cx.host, v)
        ))),
    }
}

pub(super) fn pg_lo_create(cx: &mut Cx, args: &[Value]) -> R {
    // Overloaded method uses default link if arg 1 is not an object, set oid
    // pointer
    let first = arg(args, 0);
    let (link, oid) = match args.len() {
        0 => (LinkArg::Default, None),
        1 if !matches!(first, Value::Object(_)) => (LinkArg::Default, Some(first)),
        n => match link_of(&first) {
            Some(l) => (LinkArg::Given(l), (n > 1).then(|| arg(args, 1))),
            None => {
                return Err(Thrown::type_error(format!(
                    "{}(): Argument #1 ($connection) must be of type PgSql\\Connection \
                     when the connection is provided",
                    cx.fname
                )))
            }
        },
    };
    let conn = link.conn(cx)?;
    let oid = unsafe {
        match oid {
            Some(oid) => sys::lo_create(conn.c.ptr(), wanted_oid(cx, &oid)?),
            None => sys::lo_creat(conn.c.ptr(), sys::INV_READ | sys::INV_WRITE),
        }
    };
    conn.notices(cx);
    if oid == 0 {
        cx.warn("Unable to create PostgreSQL large object");
        return Ok(FALSE);
    }
    Ok(oid_value(oid))
}

/// zpp `S`, else `l`, quietly: the OID, or `None` when the argument is
/// neither. `n`: the argument the ValueError names.
fn quiet_oid(
    cx: &mut Cx,
    args: &[Value],
    i: usize,
    int_first: bool,
    named: bool,
) -> Result<Option<Oid>, Thrown> {
    let invalid = |cx: &Cx| {
        if named {
            value_error(cx, i + 1, "Invalid OID value passed")
        } else {
            invalid_oid()
        }
    };
    let as_int = |cx: &mut Cx| match int(cx, args, i) {
        Ok(n) if n <= 0 => Err(invalid(cx)),
        Ok(n) => Ok(Some(n as Oid)),
        Err(_) => Ok(None),
    };
    if int_first {
        if let Some(oid) = as_int(cx)? {
            return Ok(Some(oid));
        }
    }
    if let Some(s) = quiet_string(cx, args, i)? {
        return match oid_string(&s) {
            Some(oid) => Ok(Some(oid)),
            None => Err(invalid(cx)),
        };
    }
    if int_first {
        return Ok(None);
    }
    as_int(cx)
}

fn argument_count(what: &str, args: &[Value]) -> Thrown {
    Thrown::error(
        "ArgumentCountError",
        format!("Requires {what} arguments, {} given", args.len()),
    )
}

/// The link and where the other arguments start, of a function that parses
/// quietly: `None` when argument 1 has to be a link and is not.
fn quiet_link(args: &[Value], full: usize) -> Option<(LinkArg, usize)> {
    if args.len() < full {
        return Some((LinkArg::Default, 0));
    }
    link_of(&arg(args, 0)).map(|l| (LinkArg::Given(l), 1))
}

pub(super) fn pg_lo_unlink(cx: &mut Cx, args: &[Value]) -> R {
    let Some((link, at)) = quiet_link(args, 2).filter(|_| matches!(args.len(), 1 | 2)) else {
        return Err(argument_count("1 or 2", args));
    };
    let Some(oid) = quiet_oid(cx, args, at, false, false)? else {
        return Err(argument_count("1 or 2", args));
    };
    let conn = link.conn(cx)?;
    let r = unsafe { sys::lo_unlink(conn.c.ptr(), oid) };
    conn.notices(cx);
    if r == -1 {
        cx.warn(format!("Unable to delete PostgreSQL large object {oid}"));
        return Ok(FALSE);
    }
    Ok(TRUE)
}

pub(super) fn pg_lo_open(cx: &mut Cx, args: &[Value]) -> R {
    let Some((link, at)) = quiet_link(args, 3).filter(|_| matches!(args.len(), 2 | 3)) else {
        return Err(argument_count("1 or 2", args));
    };
    // (the mode is parsed with the OID)
    let Some(mode) = quiet_string(cx, args, at + 1)? else {
        return Err(argument_count("1 or 2", args));
    };
    let Some(mut oid) = quiet_oid(cx, args, at, false, false)? else {
        return Err(argument_count("1 or 2", args));
    };
    let conn = link.conn(cx)?;
    // r/w/+ is little bit more PHP-like than INV_READ/INV_WRITE and a lot of
    // faster to type. Unfortunately, doesn't behave the same way as
    // fopen()... (Jouni)
    let (pgsql_mode, create) = match &mode[..] {
        b"r" => (sys::INV_READ, false),
        b"w" => (sys::INV_WRITE, true),
        b"r+" => (sys::INV_READ | sys::INV_WRITE, false),
        b"w+" => (sys::INV_READ | sys::INV_WRITE, true),
        _ => {
            return Err(Thrown::error(
                "ValueError",
                "Mode must be one of 'r', 'r+', 'w', or 'w+'",
            ))
        }
    };
    let c = conn.c.ptr();
    let mut lofd = unsafe { sys::lo_open(c, oid, pgsql_mode) };
    let mut problem = "Unable to open PostgreSQL large object";
    if lofd == -1 && create {
        oid = unsafe { sys::lo_creat(c, sys::INV_READ | sys::INV_WRITE) };
        if oid == 0 {
            problem = "Unable to create PostgreSQL large object";
        } else {
            lofd = unsafe { sys::lo_open(c, oid, pgsql_mode) };
            if lofd == -1 && unsafe { sys::lo_unlink(c, oid) } == -1 {
                problem = "Something is really messed up! Your database is badly corrupted \
                           in a way NOT related to PHP";
            }
        }
    }
    conn.notices(cx);
    if lofd == -1 {
        cx.warn(problem);
        return Ok(FALSE);
    }
    Ok(new_object(
        cx,
        "PgSql\\Lob",
        Rc::new(LobSlot { conn, lofd }),
    ))
}

/// The large object of argument 1. (One of a connection that is closed is
/// closed; php goes on with the freed connection.)
fn lob(cx: &Cx, args: &[Value]) -> Result<Rc<LobSlot>, Thrown> {
    let lob = object_handlers::payload::<LobSlot>(&arg(args, 0))
        .ok_or_else(|| type_error(cx, args, 0, "PgSql\\Lob"))?;
    if lob.conn.c.ptr().is_null() {
        return Err(closed("large object"));
    }
    Ok(lob)
}

pub(super) fn pg_lo_close(cx: &mut Cx, args: &[Value]) -> R {
    let lob = lob(cx, args)?;
    let r = unsafe { sys::lo_close(lob.conn.c.ptr(), lob.lofd) };
    lob.conn.notices(cx);
    if r < 0 {
        cx.warn(format!(
            "Unable to close PostgreSQL large object descriptor {}",
            lob.lofd
        ));
    }
    Ok(Value::Bool(r >= 0))
}

impl LobSlot {
    /// lo_read of at most `len` bytes; `None` is an error.
    fn read(&self, len: usize) -> Option<Vec<u8>> {
        let mut buf = Vec::<u8>::with_capacity(len);
        let n = unsafe { sys::lo_read(self.conn.c.ptr(), self.lofd, buf.as_mut_ptr().cast(), len) };
        let n = usize::try_from(n).ok()?;
        // SAFETY: libpq wrote that many, and no more than the buffer has.
        unsafe { buf.set_len(n.min(len)) };
        Some(buf)
    }
}

pub(super) fn pg_lo_read(cx: &mut Cx, args: &[Value]) -> R {
    let lob = lob(cx, args)?;
    let len = long(args, 1, PGSQL_LO_READ_BUF_SIZE as i64);
    if len < 0 {
        return Err(value_error(cx, 2, "must be greater or equal than 0"));
    }
    if !rhp_values::mem::alloc_check(len as usize) {
        return Ok(Value::Null);
    }
    let s = lob.read(len as usize);
    lob.conn.notices(cx);
    Ok(s.map_or(FALSE, |mut s| {
        s.shrink_to_fit();
        Value::str(s)
    }))
}

pub(super) fn pg_lo_write(cx: &mut Cx, args: &[Value]) -> R {
    let mut data = bytes(args, 1);
    match arg(args, 2) {
        Value::Null => {}
        n => {
            let n = conv::to_int(&n);
            if n < 0 {
                return Err(value_error(cx, 3, "must be greater than or equal to 0"));
            }
            if n > data.len() as i64 {
                let msg = "must be less than or equal to the length of argument #2 ($buf)";
                return Err(value_error(cx, 3, msg));
            }
            data.truncate(n as usize);
        }
    }
    let lob = lob(cx, args)?;
    let n = unsafe { sys::lo_write(lob.conn.c.ptr(), lob.lofd, data.as_ptr().cast(), data.len()) };
    lob.conn.notices(cx);
    Ok(if n == -1 { FALSE } else { Value::Int(n.into()) })
}

pub(super) fn pg_lo_read_all(cx: &mut Cx, args: &[Value]) -> R {
    let lob = lob(cx, args)?;
    let mut tbytes = 0i32;
    while let Some(buf) = lob.read(PGSQL_LO_READ_BUF_SIZE).filter(|b| !b.is_empty()) {
        cx.host.write_out(&buf);
        tbytes = tbytes.wrapping_add(buf.len() as i32);
    }
    lob.conn.notices(cx);
    Ok(Value::Int(tbytes.into()))
}

/// php_check_open_basedir
fn may_open(cx: &mut Cx, path: &[u8]) -> bool {
    let fname = cx.fname;
    let ok = crate::main::fopen_wrappers::check(cx.host, fname, path, true);
    cx.hold(ok).unwrap_or(false)
}

pub(super) fn pg_lo_import(cx: &mut Cx, args: &[Value]) -> R {
    match args.len() {
        0 => return Err(wrong_count(cx, args, "at least 2 arguments")),
        4.. => return Err(wrong_count(cx, args, "at most 3 arguments")),
        _ => {}
    }
    // Deprecated signature with implicit connection
    let path = if args.len() <= 2 {
        quiet_string(cx, args, 0)?.filter(|p| !p.contains(&0))
    } else {
        None
    };
    let (link, path, oid) = match path {
        Some(path) => (LinkArg::Default, path, 1),
        None => {
            let link = LinkArg::at(cx, args, 0)?;
            if args.len() < 2 {
                return Err(wrong_count(cx, args, "at least 2 arguments"));
            }
            string(cx, args, 1)?;
            (link, file::path_param(args, 1, cx.fname, "filename")?, 2)
        }
    };
    let conn = link.conn(cx)?;
    if !may_open(cx, &path) {
        return Ok(FALSE);
    }
    let path = c_string(&path);
    let c = conn.c.ptr();
    let oid = match args.get(oid) {
        Some(_) => {
            let wanted = wanted_oid(cx, &arg(args, oid))?;
            unsafe { sys::lo_import_with_oid(c, path.as_ptr(), wanted) }
        }
        None => unsafe { sys::lo_import(c, path.as_ptr()) },
    };
    conn.notices(cx);
    Ok(if oid == 0 { FALSE } else { oid_value(oid) })
}

pub(super) fn pg_lo_export(cx: &mut Cx, args: &[Value]) -> R {
    let wrong = || argument_count("2 or 3", args);
    let Some((link, at)) = quiet_link(args, 3).filter(|_| matches!(args.len(), 2 | 3)) else {
        return Err(wrong());
    };
    // (the path is parsed with the OID)
    let path = quiet_string(cx, args, at + 1)?.filter(|p| !p.contains(&0));
    let Some(path) = path else {
        return Err(wrong());
    };
    let Some(oid) = quiet_oid(cx, args, at, true, true)? else {
        return Err(wrong());
    };
    let conn = link.conn(cx)?;
    if !may_open(cx, &path) {
        return Ok(FALSE);
    }
    let path = c_string(&path);
    let r: c_int = unsafe { sys::lo_export(conn.c.ptr(), oid, path.as_ptr()) };
    conn.notices(cx);
    Ok(Value::Bool(r != -1))
}

pub(super) fn pg_lo_seek(cx: &mut Cx, args: &[Value]) -> R {
    let whence = long(args, 2, libc::SEEK_CUR.into());
    if ![libc::SEEK_SET, libc::SEEK_CUR, libc::SEEK_END]
        .map(i64::from)
        .contains(&whence)
    {
        let msg = "must be one of PGSQL_SEEK_SET, PGSQL_SEEK_CUR, or PGSQL_SEEK_END";
        return Err(value_error(cx, 3, msg));
    }
    let lob = lob(cx, args)?;
    // (Every server the libpq of today talks to is of 9.3 or later.)
    let c = lob.conn.c.ptr();
    let r = unsafe { sys::lo_lseek64(c, lob.lofd, long(args, 1, 0), whence as c_int) };
    lob.conn.notices(cx);
    Ok(Value::Bool(r > -1))
}

pub(super) fn pg_lo_tell(cx: &mut Cx, args: &[Value]) -> R {
    let lob = lob(cx, args)?;
    let n = unsafe { sys::lo_tell64(lob.conn.c.ptr(), lob.lofd) };
    lob.conn.notices(cx);
    Ok(Value::Int(n))
}

pub(super) fn pg_lo_truncate(cx: &mut Cx, args: &[Value]) -> R {
    let lob = lob(cx, args)?;
    let r = unsafe { sys::lo_truncate64(lob.conn.c.ptr(), lob.lofd, long(args, 1, 0)) };
    lob.conn.notices(cx);
    Ok(Value::Bool(r == 0))
}
