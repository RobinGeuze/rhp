//! The functions of a connection: opening and closing it, its settings,
//! queries, COPY, escaping, the asynchronous calls.

use std::ffi::{c_int, CStr};
use std::rc::Rc;
use std::time::Duration;

use rhp_values::{conv, ArrayKey, PhpArray, Value};

use super::libpq::{c_bytes, c_string, unescape_bytea, Conn, Params, Res};
use super::*;
use crate::ext::standard::file;
use crate::host::NO_CONTEXT;
use crate::main::streams::ops::{OpsStream, StreamOps};

const FALSE: Value = Value::Bool(false);
const TRUE: Value = Value::Bool(true);

fn set_default_link(object: &Value) {
    let link = object_handlers::object_of(object);
    let old = pgg(|g| g.default_link.replace(link));
    drop(old);
}

/// `php_pgsql_do_connect`
fn do_connect(cx: &mut Cx, args: &[Value], persistent: bool) -> R {
    if let Err(e) = sys::open() {
        let msg = format!("{}(): {e}", cx.fname);
        return Err(cx.host.fatal_error(msg.as_bytes()));
    }
    let connstring = file::path_param(args, 0, cx.fname, "connection_string")?;
    let connect_type = long(args, 1, 0);
    // make sure that the PGSQL_CONNECT_FORCE_NEW bit is not part of the hash
    // so that subsequent connections can re-use this connection. See bug
    // #39979.
    let mut key = [b"pgsql", &connstring[..], b"_"].concat();
    key.extend_from_slice(
        (connect_type & !PGSQL_CONNECT_FORCE_NEW)
            .to_string()
            .as_bytes(),
    );
    let force_new = connect_type & PGSQL_CONNECT_FORCE_NEW != 0;
    let max_links = ini_long("pgsql.max_links");
    let num_links = pgg(|g| g.num_links.get());
    let too_many = max_links != -1 && num_links >= max_links;

    let persistent = persistent && ini_bool("pgsql.allow_persistent");
    let conn = if persistent {
        // try to find if we already have this link in our persistent list
        let found = pgg(|g| g.persistent.borrow().get(&key).cloned());
        match found {
            Some(conn) => {
                if !revive(cx, &conn, force_new) {
                    let gone = pgg(|g| g.persistent.borrow_mut().shift_remove(&key));
                    drop(gone);
                    pgg(|g| {
                        add(&g.num_persistent, -1);
                        add(&g.num_links, -1);
                    });
                    return Ok(FALSE);
                }
                conn
            }
            None => {
                if too_many {
                    cx.warn(format!(
                        "Cannot create new link. Too many open links ({num_links})"
                    ));
                    return Ok(FALSE);
                }
                let max = ini_long("pgsql.max_persistent");
                let n = pgg(|g| g.num_persistent.get());
                if max != -1 && n >= max {
                    cx.warn(format!(
                        "Cannot create new link. Too many open persistent links ({n})"
                    ));
                    return Ok(FALSE);
                }
                let Some(conn) = connected(cx, Conn::connect(&connstring)) else {
                    return Ok(FALSE);
                };
                pgg(|g| {
                    g.persistent.borrow_mut().insert(key.clone(), conn.clone());
                    add(&g.num_links, 1);
                    add(&g.num_persistent, 1);
                });
                conn
            }
        }
    } else {
        if !force_new {
            let open = pgg(|g| g.connections.borrow().get(&key).and_then(Weak::upgrade));
            if let Some(open) = open {
                let v = Value::Object(open);
                set_default_link(&v);
                return Ok(v);
            }
        }
        if too_many {
            cx.warn(format!(
                "Cannot create new link. Too many open links ({num_links})"
            ));
            return Ok(FALSE);
        }
        let conn = if connect_type & PGSQL_CONNECT_ASYNC != 0 {
            Conn::connect_start(&connstring)
        } else {
            Conn::connect(&connstring)
        };
        let Some(conn) = connected(cx, conn) else {
            return Ok(FALSE);
        };
        conn
    };

    let link = Rc::new(Link {
        conn: RefCell::new(Some(conn.clone())),
        hash: key.clone(),
        notices: RefCell::new(None),
        persistent,
    });
    // set notice processor
    if !ini_bool("pgsql.ignore_notice") {
        *conn.link.borrow_mut() = Rc::downgrade(&link);
        conn.c.queue_notices();
    }
    let v = new_object(cx, "PgSql\\Connection", link);
    if !persistent {
        let weak = object_handlers::object_of(&v).map(|h| Rc::downgrade(&h));
        pgg(|g| {
            g.connections
                .borrow_mut()
                .insert(key, weak.unwrap_or_default());
            add(&g.num_links, 1);
        });
    }
    set_default_link(&v);
    Ok(v)
}

/// A new connection, unless it is bad.
fn connected(cx: &mut Cx, conn: Conn) -> Option<Rc<PgConn>> {
    if conn.status() == sys::CONNECTION_BAD {
        let msg = trim_message(&conn.error_message());
        drop(conn);
        cx.warn([b"Unable to connect to PostgreSQL server: ", &msg[..]].concat());
        return None;
    }
    Some(PgConn::new(conn))
}

/// Makes a persistent connection usable again; whether it is.
fn revive(cx: &mut Cx, conn: &PgConn, force_new: bool) -> bool {
    if force_new {
        conn.c.drain();
        conn.c.reset();
    }
    // ensure that the link did not die
    if auto_reset_persistent(1) {
        // need to send & get something from backend to make sure we catch
        // CONNECTION_BAD every time
        drop(conn.c.exec(b"select 1"));
    }
    if conn.c.status() == sys::CONNECTION_BAD {
        // the link died
        conn.c.reset();
        if conn.c.status() == sys::CONNECTION_BAD {
            cx.warn("PostgreSQL connection lost, unable to reconnect");
            return false;
        }
    }
    if server_version(conn) >= 7.2 {
        drop(conn.c.exec(b"RESET ALL;"));
    }
    while conn.c.next_notice().is_some() {}
    true
}

fn server_version(conn: &PgConn) -> f64 {
    let v = conn.c.parameter_status(b"server_version");
    crate::ext::mysqlnd::ps_codec::strtod(&v.unwrap_or_default())
}

pub(super) fn pg_connect(cx: &mut Cx, args: &[Value]) -> R {
    do_connect(cx, args, false)
}

pub(super) fn pg_pconnect(cx: &mut Cx, args: &[Value]) -> R {
    do_connect(cx, args, true)
}

pub(super) fn pg_connect_poll(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let n = unsafe { sys::PQconnectPoll(conn.c.ptr()) };
    conn.notices(cx);
    Ok(Value::Int(n.into()))
}

pub(super) fn pg_close(cx: &mut Cx, args: &[Value]) -> R {
    let given = LinkArg::at(cx, args, 0)?;
    if let LinkArg::Default = given {
        given.link(cx)?;
        let link = pgg(|g| g.default_link.take());
        drop(link);
        return Ok(TRUE);
    }
    let link = given.link(cx)?;
    if link.conn.borrow().is_none() {
        return Err(closed("connection"));
    }
    let default = pgg(|g| {
        let mut default = g.default_link.borrow_mut();
        let slot = default
            .as_ref()
            .and_then(object_handlers::payload_of::<Link>);
        match slot {
            Some(l) if Rc::ptr_eq(&l, &link) => default.take(),
            _ => None,
        }
    });
    drop(default);
    link.free();
    Ok(TRUE)
}

/// `php_pgsql_get_link_info` of the functions that return a string.
fn link_info(cx: &mut Cx, args: &[Value], f: unsafe fn(*mut sys::PGconn) -> *const i8) -> R {
    let conn = LinkArg::at(cx, args, 0)?.conn(cx)?;
    // SAFETY: the connection owns the string.
    let s = unsafe { c_bytes(f(conn.c.ptr()).cast()) };
    Ok(Value::str(s.unwrap_or_default()))
}

pub(super) fn pg_dbname(cx: &mut Cx, args: &[Value]) -> R {
    link_info(cx, args, |c| unsafe { sys::PQdb(c).cast() })
}

pub(super) fn pg_options(cx: &mut Cx, args: &[Value]) -> R {
    link_info(cx, args, |c| unsafe { sys::PQoptions(c).cast() })
}

pub(super) fn pg_port(cx: &mut Cx, args: &[Value]) -> R {
    link_info(cx, args, |c| unsafe { sys::PQport(c).cast() })
}

pub(super) fn pg_tty(cx: &mut Cx, args: &[Value]) -> R {
    link_info(cx, args, |c| unsafe { sys::PQtty(c).cast() })
}

pub(super) fn pg_host(cx: &mut Cx, args: &[Value]) -> R {
    link_info(cx, args, |c| unsafe { sys::PQhost(c).cast() })
}

pub(super) fn pg_last_error(cx: &mut Cx, args: &[Value]) -> R {
    let conn = LinkArg::at(cx, args, 0)?.conn(cx)?;
    Ok(Value::str(trim_message(&conn.c.error_message())))
}

pub(super) fn pg_version(cx: &mut Cx, args: &[Value]) -> R {
    let conn = LinkArg::at(cx, args, 0)?.conn(cx)?;
    let mut out = PhpArray::new();
    let mut add = |k: &str, v| out.insert(ArrayKey::from_bytes(k.as_bytes()), v);
    let status = |name: &str| {
        let s = conn.c.parameter_status(name.as_bytes());
        s.map_or(Value::Null, Value::str)
    };
    add("client", Value::str(sys::version()));
    let protocol = unsafe { sys::PQprotocolVersion(conn.c.ptr()) };
    add("protocol", Value::Int(protocol.into()));
    add("server", status("server_version"));
    for name in [
        "server_encoding",
        "client_encoding",
        "is_superuser",
        "session_authorization",
        "DateStyle",
        "IntervalStyle",
        "TimeZone",
        "integer_datetimes",
        "standard_conforming_strings",
        "application_name",
    ] {
        add(name, status(name));
    }
    Ok(Value::Array(out))
}

pub(super) fn pg_jit(cx: &mut Cx, args: &[Value]) -> R {
    let conn = LinkArg::at(cx, args, 0)?.conn(cx)?;
    let mut out = PhpArray::new();
    for name in ["jit_provider", "jit"] {
        let res = conn.exec(cx, format!("SHOW {name}").as_bytes());
        let v = if res.status() == sys::PGRES_TUPLES_OK {
            Value::str(res.value(0, 0))
        } else {
            Value::Null
        };
        out.insert(ArrayKey::from_bytes(name.as_bytes()), v);
    }
    Ok(Value::Array(out))
}

pub(super) fn pg_parameter_status(cx: &mut Cx, args: &[Value]) -> R {
    one_or_two(cx, args, "exactly 1 argument")?;
    if args.len() == 2 && link_of(&arg(args, 0)).is_none() {
        return Err(wrong_count(cx, args, "exactly 1 argument"));
    }
    let (link, at) = LinkArg::overloaded(cx, args, 2)?;
    let name = string(cx, args, at)?;
    let conn = link.conn(cx)?;
    Ok(conn.c.parameter_status(&name).map_or(FALSE, Value::str))
}

pub(super) fn pg_ping(cx: &mut Cx, args: &[Value]) -> R {
    let conn = LinkArg::at(cx, args, 0)?.conn(cx)?;
    drop(conn.exec(cx, b"SELECT 1;"));
    if conn.c.status() == sys::CONNECTION_OK {
        return Ok(TRUE);
    }
    // reset connection if it's broken
    conn.c.reset();
    conn.notices(cx);
    Ok(Value::Bool(conn.c.status() == sys::CONNECTION_OK))
}

// --- queries -----------------------------------------------------------------

/// Blocking mode, and no results of a call before; whether to go on.
fn start_query(cx: &mut Cx, conn: &PgConn) -> bool {
    if unsafe { sys::PQsetnonblocking(conn.c.ptr(), 0) } != 0 {
        cx.docref(crate::E_NOTICE, "Cannot set connection to blocking mode");
        return false;
    }
    if conn.c.drain() {
        conn.notices(cx);
        cx.docref(
            crate::E_NOTICE,
            "Found results on this connection. Use pg_get_result() to get these results first",
        );
    }
    true
}

/// Runs a query, again after a reset when the ini asks for that, and makes
/// its result an object.
pub(super) fn run(cx: &mut Cx, conn: &Rc<PgConn>, exec: impl Fn(&Conn) -> Res) -> R {
    let mut res = exec(&conn.c);
    if auto_reset_persistent(2) && conn.c.status() != sys::CONNECTION_OK {
        drop(res);
        conn.c.reset();
        res = exec(&conn.c);
    }
    conn.notices(cx);
    let status = if res.is_null() {
        conn.c.status()
    } else {
        res.status()
    };
    match status {
        sys::PGRES_EMPTY_QUERY
        | sys::PGRES_BAD_RESPONSE
        | sys::PGRES_NONFATAL_ERROR
        | sys::PGRES_FATAL_ERROR => {
            conn.error(cx, "Query failed: ");
            Ok(FALSE)
        }
        _ if res.is_null() => Ok(FALSE),
        _ => Ok(new_result(cx, conn, res)),
    }
}

/// `php_pgsql_make_arguments`
fn make_arguments(cx: &mut Cx, values: &PhpArray) -> Result<Params, Thrown> {
    let mut params = Params::default();
    for v in values.values() {
        match rhp_values::ops::deref(v) {
            Value::Null => params.push(None, 0, 0),
            v => {
                let s = zpp::zval_get_string(cx.host, &v)?;
                params.push(Some(&s), 0, 0);
            }
        }
    }
    Ok(params.untyped())
}

pub(super) fn pg_query(cx: &mut Cx, args: &[Value]) -> R {
    let (link, at) = LinkArg::overloaded(cx, args, 2)?;
    let query = string(cx, args, at)?;
    let conn = link.conn(cx)?;
    if !start_query(cx, &conn) {
        return Ok(FALSE);
    }
    run(cx, &conn, |c| c.exec(&query))
}

pub(super) fn pg_query_params(cx: &mut Cx, args: &[Value]) -> R {
    let (link, at) = LinkArg::overloaded(cx, args, 3)?;
    let query = string(cx, args, at)?;
    let values = array(cx, args, at + 1)?;
    let conn = link.conn(cx)?;
    if !start_query(cx, &conn) {
        return Ok(FALSE);
    }
    let params = make_arguments(cx, &values)?;
    run(cx, &conn, |c| c.exec_params(&query, &params))
}

pub(super) fn pg_prepare(cx: &mut Cx, args: &[Value]) -> R {
    let (link, at) = LinkArg::overloaded(cx, args, 3)?;
    let name = string(cx, args, at)?;
    let query = string(cx, args, at + 1)?;
    let conn = link.conn(cx)?;
    if !start_query(cx, &conn) {
        return Ok(FALSE);
    }
    run(cx, &conn, |c| c.prepare(&name, &query, &Params::default()))
}

pub(super) fn pg_execute(cx: &mut Cx, args: &[Value]) -> R {
    let (link, at) = LinkArg::overloaded(cx, args, 3)?;
    let name = string(cx, args, at)?;
    let values = array(cx, args, at + 1)?;
    let conn = link.conn(cx)?;
    if !start_query(cx, &conn) {
        return Ok(FALSE);
    }
    let params = make_arguments(cx, &values)?;
    run(cx, &conn, |c| c.exec_prepared(&name, &params))
}

pub(super) fn pg_last_notice(cx: &mut Cx, args: &[Value]) -> R {
    let link = LinkArg::at(cx, args, 0)?.link(cx)?;
    if link.conn.borrow().is_none() {
        return Err(closed("connection"));
    }
    let mut notices = link.notices.borrow_mut();
    match long(args, 1, PGSQL_NOTICE_LAST) {
        PGSQL_NOTICE_LAST => {
            let last = notices
                .as_ref()
                .and_then(|n| n.values().next_back().cloned());
            Ok(last.unwrap_or_else(|| Value::str("")))
        }
        PGSQL_NOTICE_ALL => Ok(Value::Array(notices.clone().unwrap_or_default())),
        PGSQL_NOTICE_CLEAR => {
            if let Some(n) = &mut *notices {
                *n = PhpArray::new();
            }
            Ok(TRUE)
        }
        _ => Err(value_error(
            cx,
            2,
            "must be one of PGSQL_NOTICE_LAST, PGSQL_NOTICE_ALL, or PGSQL_NOTICE_CLEAR",
        )),
    }
}

// --- settings ----------------------------------------------------------------

pub(super) fn pg_trace(cx: &mut Cx, args: &[Value]) -> R {
    let path = file::path_param(args, 0, cx.fname, "filename")?;
    let mode = if args.len() > 1 {
        bytes(args, 1)
    } else {
        b"w".to_vec()
    };
    let trace_mode = long(args, 3, 0);
    let conn = LinkArg::at(cx, args, 2)?.conn(cx)?;
    if path.is_empty() {
        return Err(Thrown::error("ValueError", "Path must not be empty"));
    }
    let fname = cx.fname;
    let mode = c_string(&mode);
    let Some(stream) =
        file::open_stream(cx.host, fname, &path, mode.as_bytes(), &NO_CONTEXT, false)?
    else {
        return Ok(FALSE);
    };
    // PHP_STREAM_AS_STDIO
    let fp = match cx.host.stream_dup_fd(&stream) {
        Ok(fd) => conn.trace.open(fd, mode.as_bytes()),
        // (fopencookie: nobody can read what goes into this one)
        Err("MEMORY") => conn.trace.open_null(),
        Err(ty) => {
            use crate::main::streams::stream_errors::{self, Code, StreamError, OF_STREAM};
            let msg = format!("Cannot represent a stream of type {ty} as a STDIO FILE*");
            let e = StreamError::warning(Code::CastNotSupported, OF_STREAM, msg);
            stream_errors::add(cx.host, fname, e)?;
            None
        }
    };
    cx.host.stream_close(&stream);
    let Some(fp) = fp else {
        return Ok(FALSE);
    };
    unsafe { sys::PQtrace(conn.c.ptr(), fp) };
    conn.trace.set(fp);
    if trace_mode > 0 {
        // PQTRACE_SUPPRESS_TIMESTAMPS | PQTRACE_REGRESS_MODE
        if trace_mode & 3 == 0 {
            return Err(value_error(
                cx,
                4,
                "must be PGSQL_TRACE_SUPPRESS_TIMESTAMPS and/or PGSQL_TRACE_REGRESS_MODE",
            ));
        }
        unsafe { sys::PQsetTraceFlags(conn.c.ptr(), trace_mode as c_int) };
    }
    Ok(TRUE)
}

pub(super) fn pg_untrace(cx: &mut Cx, args: &[Value]) -> R {
    LinkArg::at(cx, args, 0)?.conn(cx)?.untrace();
    Ok(TRUE)
}

pub(super) fn pg_set_error_verbosity(cx: &mut Cx, args: &[Value]) -> R {
    let (link, at) = LinkArg::overloaded(cx, args, 2)?;
    let verbosity = int(cx, args, at)?;
    let conn = link.conn(cx)?;
    // (the bits of PQERRORS_TERSE to PQERRORS_SQLSTATE)
    if verbosity & 3 == 0 {
        return Ok(FALSE);
    }
    // (an unsigned enum)
    let old = unsafe { sys::PQsetErrorVerbosity(conn.c.ptr(), verbosity as c_int) };
    Ok(Value::Int((old as u32).into()))
}

pub(super) fn pg_set_error_context_visibility(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let visibility = long(args, 1, 0);
    if visibility != 0 && visibility & 3 == 0 {
        return Err(value_error(
            cx,
            2,
            "must be one of PGSQL_SHOW_CONTEXT_NEVER, PGSQL_SHOW_CONTEXT_ERRORS or PGSQL_SHOW_CONTEXT_ALWAYS",
        ));
    }
    let old = unsafe { sys::PQsetErrorContextVisibility(conn.c.ptr(), visibility as c_int) };
    Ok(Value::Int((old as u32).into()))
}

pub(super) fn pg_set_client_encoding(cx: &mut Cx, args: &[Value]) -> R {
    let (link, at) = LinkArg::overloaded(cx, args, 2)?;
    let encoding = string(cx, args, at)?;
    let conn = link.conn(cx)?;
    let encoding = c_string(&encoding);
    let n = unsafe { sys::PQsetClientEncoding(conn.c.ptr(), encoding.as_ptr()) };
    conn.notices(cx);
    Ok(Value::Int(n.into()))
}

pub(super) fn pg_client_encoding(cx: &mut Cx, args: &[Value]) -> R {
    let conn = LinkArg::at(cx, args, 0)?.conn(cx)?;
    // SAFETY: libpq's names are static.
    let name = unsafe {
        c_bytes(sys::pg_encoding_to_char(sys::PQclientEncoding(
            conn.c.ptr(),
        )))
    };
    Ok(Value::str(name.unwrap_or_default()))
}

// --- COPY --------------------------------------------------------------------

pub(super) fn pg_end_copy(cx: &mut Cx, args: &[Value]) -> R {
    let conn = LinkArg::at(cx, args, 0)?.conn(cx)?;
    let result = unsafe { sys::PQendcopy(conn.c.ptr()) };
    conn.notices(cx);
    if result != 0 {
        conn.error(cx, "Query failed: ");
        return Ok(FALSE);
    }
    Ok(TRUE)
}

pub(super) fn pg_put_line(cx: &mut Cx, args: &[Value]) -> R {
    let (link, at) = LinkArg::overloaded(cx, args, 2)?;
    let query = string(cx, args, at)?;
    let conn = link.conn(cx)?;
    let query = c_string(&query);
    if unsafe { sys::PQputline(conn.c.ptr(), query.as_ptr()) } == libc::EOF {
        conn.error(cx, "Query failed: ");
        return Ok(FALSE);
    }
    Ok(TRUE)
}

/// The query of pg_copy_to and pg_copy_from, whose options start at `i`.
fn copy_query(cx: &Cx, args: &[Value], i: usize, how: &str) -> Result<Vec<u8>, Thrown> {
    let table = file::path_param(args, 1, cx.fname, "table_name")?;
    let delimiter = if args.len() > i {
        bytes(args, i)
    } else {
        b"\t".to_vec()
    };
    if delimiter.len() != 1 {
        return Err(value_error(cx, i + 1, "must be one character"));
    }
    let null_as = if args.len() > i + 1 {
        bytes(args, i + 1)
    } else {
        b"\\\\N".to_vec()
    };
    Ok([
        b"COPY ",
        &table[..],
        how.as_bytes(),
        b" DELIMITER E'",
        &delimiter,
        b"' NULL AS E'",
        c_string(&null_as).as_bytes(),
        b"'",
    ]
    .concat())
}

/// Starts the COPY; whether the server is in it.
fn start_copy(cx: &mut Cx, conn: &PgConn, query: &[u8], wanted: c_int) -> bool {
    conn.c.drain();
    let res = conn.exec(cx, query);
    if !res.is_null() && res.status() == wanted {
        return true;
    }
    drop(res);
    conn.error(cx, "Copy command failed: ");
    false
}

pub(super) fn pg_copy_to(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let query = copy_query(cx, args, 2, " TO STDOUT")?;
    if !start_copy(cx, &conn, &query, sys::PGRES_COPY_OUT) {
        return Ok(FALSE);
    }
    let mut rows = PhpArray::new();
    loop {
        match conn.c.get_copy_data() {
            Ok(csv) => rows.push(Value::str(c_string(&csv).as_bytes())),
            Err(-1) => break,
            Err(_) => {
                conn.error(cx, "getline failed: ");
                return Ok(FALSE);
            }
        };
    }
    conn.c.drain();
    conn.notices(cx);
    Ok(Value::Array(rows))
}

/// `pgsql_copy_from_query`
fn copy_from_query(cx: &mut Cx, conn: &PgConn, value: &Value) -> bool {
    let row = zpp::zval_get_string(cx.host, value);
    let Some(mut row) = cx.hold(row) else {
        return false;
    };
    if !row.is_empty() && !row.ends_with(b"\n") {
        row.push(b'\n');
    }
    conn.c.put_copy_data(&row) == 1
}

pub(super) fn pg_copy_from(cx: &mut Cx, args: &[Value]) -> R {
    // Z_PARAM_ITERABLE
    let rows = arg(args, 2);
    let traversable = match &rows {
        Value::Object(_) => {
            let class = cx.host.object_class_name(&rows);
            class.is_some_and(|c| cx.host.reflect_is_a(&c, b"Traversable"))
        }
        _ => false,
    };
    if !traversable && !matches!(rows, Value::Array(_)) {
        return Err(type_error(cx, args, 2, "Traversable|array"));
    }
    let conn = fetch_link(cx, args)?;
    let query = copy_query(cx, args, 3, " FROM STDIN")?;
    if !start_copy(cx, &conn, &query, sys::PGRES_COPY_IN) {
        return Ok(FALSE);
    }
    let sent = match &rows {
        Value::Array(rows) => rows.values().all(|v| copy_from_query(cx, &conn, v)),
        rows => {
            let it = Rows::new(cx.host, rows)?;
            let mut sent = true;
            // An exception ends the rows, not the COPY.
            let rewound = it.rewind(cx.host);
            if cx.hold(rewound).is_some() {
                loop {
                    let row = it.next(cx.host);
                    let Some(Some(row)) = cx.hold(row) else {
                        break;
                    };
                    sent = copy_from_query(cx, &conn, &row);
                    if !sent {
                        break;
                    }
                }
            }
            let freed = it.free(cx.host);
            cx.hold(freed);
            sent
        }
    };
    if !sent {
        conn.error(cx, "copy failed: ");
        return Ok(FALSE);
    }
    if conn.c.put_copy_end(None) != 1 {
        conn.error(cx, "putcopyend failed: ");
        return Ok(FALSE);
    }
    let mut ok = true;
    while let Some(res) = conn.c.get_result() {
        let status = res.status();
        if status != sys::PGRES_COMMAND_OK {
            conn.error(cx, "Copy command failed: ");
            ok = false;
        }
        if Res::is_copy(status) {
            break;
        }
    }
    conn.notices(cx);
    Ok(Value::Bool(ok))
}

pub(super) fn pg_put_copy_data(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    Ok(Value::Int(conn.c.put_copy_data(&bytes(args, 1)).into()))
}

pub(super) fn pg_put_copy_end(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let error = bytes(args, 1);
    let error = (!error.is_empty()).then_some(&error[..]);
    Ok(Value::Int(conn.c.put_copy_end(error).into()))
}

// --- escaping ----------------------------------------------------------------

fn one_or_two(cx: &Cx, args: &[Value], expected: &str) -> Result<(), Thrown> {
    match args.len() {
        1 | 2 => Ok(()),
        _ => Err(wrong_count(cx, args, expected)),
    }
}

/// The link (none for the default one), a string and the index of what follows.
type LinkAndString = (Option<Rc<PgConn>>, Vec<u8>, usize);

/// The connection and the string of an escaping function. Without a
/// connection php escapes with the last one's settings (libpq's own).
fn escape_args(cx: &mut Cx, args: &[Value]) -> Result<LinkAndString, Thrown> {
    one_or_two(cx, args, "exactly 2 arguments")?;
    let (link, at) = LinkArg::overloaded(cx, args, 2)?;
    let from = string(cx, args, at)?;
    let conn = match link {
        LinkArg::Default => {
            let link = LinkArg::default_link(cx);
            link.and_then(|l| l.conn.borrow().clone())
        }
        given => Some(given.conn(cx)?),
    };
    if conn.is_none() {
        if let Err(e) = sys::open() {
            let msg = format!("{}(): {e}", cx.fname);
            return Err(cx.host.fatal_error(msg.as_bytes()));
        }
    }
    Ok((conn, from, at + 1))
}

pub(super) fn pg_escape_string(cx: &mut Cx, args: &[Value]) -> R {
    let (conn, from, n) = escape_args(cx, args)?;
    let (to, failed) = Conn::escape_string(conn.as_ref().map(|c| &c.c), &from);
    if failed {
        return Err(value_error(cx, n, "Escaping string failed"));
    }
    Ok(Value::str(to))
}

pub(super) fn pg_escape_bytea(cx: &mut Cx, args: &[Value]) -> R {
    let (conn, from, n) = escape_args(cx, args)?;
    let to = Conn::escape_bytea(conn.as_ref().map(|c| &c.c), &from);
    to.map(Value::str)
        .ok_or_else(|| value_error(cx, n, "Escape failure"))
}

pub(super) fn pg_unescape_bytea(cx: &mut Cx, args: &[Value]) -> R {
    let from = string(cx, args, 0)?;
    if let Err(e) = sys::open() {
        let msg = format!("{}(): {e}", cx.fname);
        return Err(cx.host.fatal_error(msg.as_bytes()));
    }
    match unescape_bytea(&from) {
        Some(s) => Ok(Value::str(s)),
        None => Err(cx.host.fatal_error(b"Out of memory")),
    }
}

/// `php_pgsql_escape_internal`
fn escape_quoted(cx: &mut Cx, args: &[Value], identifier: bool) -> R {
    one_or_two(cx, args, "exactly 2 arguments")?;
    let (link, at) = LinkArg::overloaded(cx, args, 2)?;
    let from = string(cx, args, at)?;
    let conn = link.conn(cx)?;
    match conn.c.escape_quoted(&from, identifier) {
        Some(s) => Ok(Value::str(s)),
        None => {
            cx.warn("Failed to escape");
            Ok(FALSE)
        }
    }
}

pub(super) fn pg_escape_literal(cx: &mut Cx, args: &[Value]) -> R {
    escape_quoted(cx, args, false)
}

pub(super) fn pg_escape_identifier(cx: &mut Cx, args: &[Value]) -> R {
    escape_quoted(cx, args, true)
}

// --- status ------------------------------------------------------------------

pub(super) fn pg_connection_status(cx: &mut Cx, args: &[Value]) -> R {
    Ok(Value::Int(fetch_link(cx, args)?.c.status().into()))
}

pub(super) fn pg_transaction_status(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    Ok(Value::Int(conn.c.transaction_status().into()))
}

pub(super) fn pg_connection_reset(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    conn.c.reset();
    conn.notices(cx);
    Ok(Value::Bool(conn.c.status() != sys::CONNECTION_BAD))
}

pub(super) fn pg_get_pid(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let pid = unsafe { sys::PQbackendPID(conn.c.ptr()) };
    Ok(Value::Int(pid.into()))
}

pub(super) fn pg_change_password(cx: &mut Cx, args: &[Value]) -> R {
    let (user, passwd) = (bytes(args, 1), bytes(args, 2));
    if user.is_empty() {
        return Err(value_error(cx, 2, "must not be empty"));
    }
    // it is technically possible, but better to disallow it
    if passwd.is_empty() {
        return Err(value_error(cx, 3, "must not be empty"));
    }
    let conn = fetch_link(cx, args)?;
    let (user, passwd) = (c_string(&user), c_string(&passwd));
    let res = Res::from_ptr(unsafe {
        sys::PQchangePassword(conn.c.ptr(), user.as_ptr(), passwd.as_ptr())
    });
    conn.notices(cx);
    Ok(Value::Bool(res.status() == sys::PGRES_COMMAND_OK))
}

// --- asynchronous calls ------------------------------------------------------

const NOT_NONBLOCKING: &str = "Cannot set connection to nonblocking mode";
const NOT_BLOCKING: &str = "Cannot set connection to blocking mode";

fn set_nonblocking(conn: &PgConn, on: bool) -> bool {
    unsafe { sys::PQsetnonblocking(conn.c.ptr(), on.into()) == 0 }
}

/// `php_pgsql_flush_query`: what was left, or -1.
pub(super) fn flush_query(cx: &mut Cx, conn: &PgConn) -> i32 {
    if !set_nonblocking(conn, true) {
        cx.docref(crate::E_NOTICE, NOT_NONBLOCKING);
        return -1;
    }
    let leftover = conn.c.drain();
    set_nonblocking(conn, false);
    conn.notices(cx);
    leftover.into()
}

pub(super) fn pg_cancel_query(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    if !set_nonblocking(&conn, true) {
        cx.docref(crate::E_NOTICE, NOT_NONBLOCKING);
        return Ok(FALSE);
    }
    let mut err = [0; 256];
    let rc = unsafe {
        let c = sys::PQgetCancel(conn.c.ptr());
        let rc = sys::PQcancel(c, err.as_mut_ptr(), 256);
        sys::PQfreeCancel(c);
        rc
    };
    if rc == 0 {
        // SAFETY: PQcancel ends its message, and the buffer had only NULs.
        let err = unsafe { CStr::from_ptr(err.as_ptr()) };
        cx.error(
            crate::E_WARNING,
            [b"cannot cancel the query: ", err.to_bytes()].concat(),
        );
    }
    conn.c.drain();
    conn.notices(cx);
    if !set_nonblocking(&conn, false) {
        cx.docref(crate::E_NOTICE, NOT_BLOCKING);
    }
    Ok(Value::Bool(rc != 0))
}

pub(super) fn pg_connection_busy(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    if !set_nonblocking(&conn, true) {
        cx.docref(crate::E_NOTICE, NOT_NONBLOCKING);
        return Ok(FALSE);
    }
    conn.c.consume_input();
    let busy = unsafe { sys::PQisBusy(conn.c.ptr()) } != 0;
    conn.notices(cx);
    if !set_nonblocking(&conn, false) {
        cx.docref(crate::E_NOTICE, NOT_BLOCKING);
    }
    Ok(Value::Bool(busy))
}

/// What pg_send_query(), pg_send_query_params(), pg_send_prepare() and
/// pg_send_execute() share: `send` sends, once there is no result left.
fn send(
    cx: &mut Cx,
    conn: &PgConn,
    prepare: impl FnOnce(&mut Cx) -> Result<Params, Thrown>,
    send: impl Fn(&Conn, &Params) -> bool,
) -> R {
    let is_non_blocking = unsafe { sys::PQisnonblocking(conn.c.ptr()) } != 0;
    if !is_non_blocking && !set_nonblocking(conn, true) {
        cx.docref(crate::E_NOTICE, NOT_NONBLOCKING);
        return Ok(FALSE);
    }
    // _php_pgsql_link_has_results
    if conn.c.get_result().is_some() {
        conn.notices(cx);
        cx.docref(
            crate::E_NOTICE,
            "There are results on this connection. Call pg_get_result() until it returns FALSE",
        );
    }
    let params = prepare(cx)?;
    if !send(&conn.c, &params) {
        if is_non_blocking {
            return Ok(FALSE);
        }
        if auto_reset_persistent(2) && conn.c.status() != sys::CONNECTION_OK {
            conn.c.reset();
        }
        if !send(&conn.c, &params) {
            return Ok(FALSE);
        }
    }
    let flush = || unsafe { sys::PQflush(conn.c.ptr()) };
    let mut ret = flush();
    if !is_non_blocking {
        // Wait to finish sending buffer
        while ret > 0 {
            std::thread::sleep(Duration::from_micros(10000));
            ret = flush();
        }
        if ret == -1 {
            cx.docref(crate::E_NOTICE, "Could not empty PostgreSQL send buffer");
        }
        if !set_nonblocking(conn, false) {
            cx.docref(crate::E_NOTICE, NOT_BLOCKING);
        }
    }
    conn.notices(cx);
    Ok(match ret {
        0 => TRUE,
        -1 => FALSE,
        _ => Value::Int(0),
    })
}

pub(super) fn pg_send_query(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let query = bytes(args, 1);
    let none = |_: &mut Cx| Ok(Params::default());
    send(cx, &conn, none, |c, _| c.send_query(&query))
}

pub(super) fn pg_send_query_params(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let (query, values) = (bytes(args, 1), array(cx, args, 2)?);
    let params = |cx: &mut Cx| make_arguments(cx, &values);
    send(cx, &conn, params, |c, p| c.send_query_params(&query, p))
}

pub(super) fn pg_send_prepare(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let (name, query) = (bytes(args, 1), bytes(args, 2));
    let none = |_: &mut Cx| Ok(Params::default());
    send(cx, &conn, none, |c, _| c.send_prepare(&name, &query))
}

pub(super) fn pg_send_execute(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let (name, values) = (bytes(args, 1), array(cx, args, 2)?);
    let params = |cx: &mut Cx| make_arguments(cx, &values);
    send(cx, &conn, params, |c, p| c.send_query_prepared(&name, p))
}

pub(super) fn pg_get_result(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let res = conn.c.get_result();
    conn.notices(cx);
    Ok(res.map_or(FALSE, |res| new_result(cx, &conn, res)))
}

pub(super) fn pg_get_notify(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let result_type = long(args, 1, PGSQL_ASSOC);
    if result_type & PGSQL_BOTH == 0 {
        let msg = "must be one of PGSQL_ASSOC, PGSQL_NUM, or PGSQL_BOTH";
        return Err(value_error(cx, 2, msg));
    }
    conn.c.consume_input();
    let notify = conn.c.notifies();
    conn.notices(cx);
    let Some((relname, pid, extra)) = notify else {
        return Ok(FALSE);
    };
    let payload = server_version(&conn) >= 9.0;
    let mut out = PhpArray::new();
    if result_type & PGSQL_NUM != 0 {
        out.push(Value::str(relname.as_slice()));
        out.push(Value::Int(pid.into()));
        if payload {
            out.push(Value::str(extra.as_slice()));
        }
    }
    if result_type & PGSQL_ASSOC != 0 {
        out.insert(ArrayKey::from_bytes(b"message"), Value::str(relname));
        out.insert(ArrayKey::from_bytes(b"pid"), Value::Int(pid.into()));
        if payload {
            out.insert(ArrayKey::from_bytes(b"payload"), Value::str(extra));
        }
    }
    Ok(Value::Array(out))
}

pub(super) fn pg_consume_input(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let ok = conn.c.consume_input();
    conn.notices(cx);
    Ok(Value::Bool(ok))
}

pub(super) fn pg_flush(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let is_non_blocking = unsafe { sys::PQisnonblocking(conn.c.ptr()) } != 0;
    if !is_non_blocking && !set_nonblocking(&conn, true) {
        cx.docref(crate::E_NOTICE, NOT_NONBLOCKING);
        return Ok(FALSE);
    }
    let ret = unsafe { sys::PQflush(conn.c.ptr()) };
    if !is_non_blocking && !set_nonblocking(&conn, false) {
        cx.docref(
            crate::E_NOTICE,
            "Failed resetting connection to blocking mode",
        );
    }
    conn.notices(cx);
    Ok(match ret {
        0 => TRUE,
        1 => Value::Int(0),
        _ => FALSE,
    })
}

/// php_stream_pgsql_fd_ops
struct FdStream(Rc<PgConn>);

impl StreamOps for FdStream {
    fn label(&self) -> &'static str {
        "PostgreSQL link"
    }

    fn read(&mut self, _: &mut [u8], _: &mut bool, _: &mut Vec<(i64, String)>) -> isize {
        -1
    }

    fn write(&mut self, _: &[u8]) -> isize {
        -1
    }

    fn flush(&mut self) -> i32 {
        -1
    }

    fn set_blocking(&mut self, blocking: bool) -> Option<bool> {
        // (php hands libpq the option as it is, which turns it around.)
        Some(unsafe { sys::PQsetnonblocking(self.0.c.ptr(), blocking.into()) } == 0)
    }

    /// (Its set_option fails for every other option, this one too.)
    fn alive(&self) -> bool {
        false
    }

    fn fd(&self) -> Option<i32> {
        let fd = unsafe { sys::PQsocket(self.0.c.ptr()) };
        (fd != -1).then_some(fd)
    }

    fn close(&mut self, _: &mut dyn Host) -> Result<bool, Thrown> {
        Ok(false)
    }
}

pub(super) fn pg_socket(cx: &mut Cx, args: &[Value]) -> R {
    let conn = fetch_link(cx, args)?;
    let stream = OpsStream::new(Box::new(FdStream(conn)), b"r", Vec::new());
    Ok(cx.host.stream_from_ops(stream).unwrap_or(FALSE))
}

fn is_socket(fd: i32) -> bool {
    let mut st = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: fstat fills it when it answers 0.
    unsafe {
        libc::fstat(fd, st.as_mut_ptr()) == 0
            && st.assume_init().st_mode & libc::S_IFMT == libc::S_IFSOCK
    }
}

pub(super) fn pg_socket_poll(cx: &mut Cx, args: &[Value]) -> R {
    let (stream, _) = file::stream_param(&*cx.host, args, 0, cx.fname, "socket")?;
    let (read, write) = (int(cx, args, 1)?, int(cx, args, 2)?);
    let timeout = long(args, 3, -1);
    // PHP_STREAM_AS_SOCKETD
    let socket = cx.host.stream_fd(&stream).filter(|&fd| is_socket(fd));
    let Some(socket) = socket else {
        return Err(Thrown::type_error(format!(
            "{}(): Argument #1 ($socket) invalid resource socket",
            cx.fname
        )));
    };
    if let Err(e) = sys::open() {
        let msg = format!("{}(): {e}", cx.fname);
        return Err(cx.host.fatal_error(msg.as_bytes()));
    }
    let n = unsafe {
        sys::PQsocketPoll(
            socket,
            read as c_int,
            write as c_int,
            (timeout as c_int).into(),
        )
    };
    Ok(Value::Int(n.into()))
}

pub(super) fn pg_set_chunked_rows_size(cx: &mut Cx, args: &[Value]) -> R {
    let size = long(args, 1, 0);
    if !(1..=i64::from(i32::MAX)).contains(&size) {
        let msg = format!("must be between 1 and {}", i32::MAX);
        return Err(value_error(cx, 2, &msg));
    }
    let conn = fetch_link(cx, args)?;
    let ok = unsafe { sys::PQsetChunkedRowsMode(conn.c.ptr(), size as c_int) };
    Ok(Value::Bool(ok == 1))
}

pub(super) fn pg_close_stmt(cx: &mut Cx, args: &[Value]) -> R {
    let name = file::path_param(args, 1, cx.fname, "statement_name")?;
    if name.is_empty() {
        return Err(value_error(cx, 2, "must not be empty"));
    }
    let conn = fetch_link(cx, args)?;
    let res = conn.c.close_prepared(&name);
    conn.notices(cx);
    if res.status() != sys::PGRES_COMMAND_OK {
        return Ok(FALSE);
    }
    Ok(new_result(cx, &conn, res))
}

/// `atoi(PQgetvalue(…))`
pub(super) fn atoi(s: &[u8]) -> i64 {
    (conv::to_int(&Value::Int(crate::c_atol(s))) as i32).into()
}
