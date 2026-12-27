//! ext/pgsql: the port of php's pgsql on libpq. This file is what the parts
//! of pgsql.c share: the module's globals, its objects, the argument
//! parsing of its overloaded functions. [`connection`] has the functions of
//! a connection and the queries, [`result`] those of a result, [`lob`] the
//! large objects, [`convert`] pg_meta_data(), pg_convert() and the
//! functions that write SQL.
//!
//! [`sys`] declares libpq and [`libpq`] owns its pointers; ext/pdo_pgsql
//! uses both. A `PGresult` does not need its connection, but the functions
//! that ask the server about a result do: a [`ResultSlot`] and a
//! [`LobSlot`] share the [`PgConn`] of their link, whose pointer is NULL
//! once pg_close() ran (php keeps the freed pointer).

mod connection;
mod convert;
pub(crate) mod libpq;
mod libpq_trace;
mod lob;
mod register;
mod result;
pub(crate) mod sys;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use indexmap::IndexMap;
use rhp_values::ops::deref;
use rhp_values::{conv, ObjectData, ObjectHandle, PhpArray, PhpStr, Value};

use self::libpq::{c_string, Conn, Res};
use self::libpq_trace::Trace;
use self::sys::Oid;
use crate::ext::mysqlnd::structs::Cx;
use crate::main::ini::{ini_parse_bool, ini_parse_quantity, ini_value};
use crate::zend::object_handlers::{self, ClassHandlers, ObjectHandlers};
use crate::zend::zpp;
use crate::{Host, Thrown};

pub(crate) use register::{constant_deprecation, constants, register};

pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

type R = Result<Value, Thrown>;

const PGSQL_CONNECT_FORCE_NEW: i64 = 1 << 1;
const PGSQL_CONNECT_ASYNC: i64 = 1 << 2;
const PGSQL_ASSOC: i64 = 1;
const PGSQL_NUM: i64 = 1 << 1;
const PGSQL_BOTH: i64 = PGSQL_ASSOC | PGSQL_NUM;
const PGSQL_NOTICE_LAST: i64 = 1;
const PGSQL_NOTICE_ALL: i64 = 2;
const PGSQL_NOTICE_CLEAR: i64 = 3;
const PGSQL_STATUS_LONG: i64 = 1;
const PGSQL_STATUS_STRING: i64 = 2;
const PGSQL_CONV_IGNORE_DEFAULT: i64 = 1 << 1;
const PGSQL_CONV_FORCE_NULL: i64 = 1 << 2;
const PGSQL_CONV_IGNORE_NOT_NULL: i64 = 1 << 3;
const PGSQL_CONV_OPTS: i64 =
    PGSQL_CONV_IGNORE_DEFAULT | PGSQL_CONV_FORCE_NULL | PGSQL_CONV_IGNORE_NOT_NULL;
const PGSQL_DML_NO_CONV: i64 = 1 << 8;
const PGSQL_DML_EXEC: i64 = 1 << 9;
const PGSQL_DML_ASYNC: i64 = 1 << 10;
const PGSQL_DML_STRING: i64 = 1 << 11;
const PGSQL_DML_ESCAPE: i64 = 1 << 12;

// --- module globals ----------------------------------------------------------

/// `ZEND_BEGIN_MODULE_GLOBALS(pgsql)` without the ini settings and the
/// regexes.
struct Globals {
    num_links: Cell<i64>,
    num_persistent: Cell<i64>,
    /// The connection of the functions that got none.
    default_link: RefCell<Option<ObjectHandle>>,
    /// The connections pg_connect() finds again. It does not own them.
    connections: RefCell<HashMap<Vec<u8>, Weak<RefCell<ObjectData>>>>,
    /// The connections of `EG(persistent_list)`.
    persistent: RefCell<IndexMap<Vec<u8>, Rc<PgConn>>>,
    field_oids: RefCell<HashMap<Oid, PhpStr>>,
    table_oids: RefCell<HashMap<Oid, PhpStr>>,
    /// The class pg_fetch_object() made its last object of, and whether it
    /// has no properties and no `__set`.
    fetch_class: Cell<Option<(u32, bool)>>,
}

thread_local! {
    static GLOBALS: Globals = Globals {
        num_links: Cell::new(0),
        num_persistent: Cell::new(0),
        default_link: RefCell::new(None),
        connections: RefCell::default(),
        persistent: RefCell::default(),
        field_oids: RefCell::default(),
        table_oids: RefCell::default(),
        fetch_class: Cell::new(None),
    };
}

/// `PGG`
fn pgg<T>(f: impl FnOnce(&Globals) -> T) -> T {
    GLOBALS.with(f)
}

fn add(counter: &Cell<i64>, n: i64) {
    counter.set(counter.get() + n);
}

/// PHP_RSHUTDOWN_FUNCTION(pgsql) and PHP_RINIT_FUNCTION(pgsql)
pub(crate) fn reset_state() {
    let default_link = pgg(|g| g.default_link.take());
    drop(default_link);
    pgg(|g| {
        g.connections.take();
        g.field_oids.take();
        g.table_oids.take();
        g.fetch_class.set(None);
        for conn in g.persistent.borrow().values() {
            conn.rollback_transactions();
        }
        g.num_links.set(g.num_persistent.get());
    });
}

fn ini_string(name: &str) -> Option<Vec<u8>> {
    ini_value(name.as_bytes()).flatten()
}

fn ini_long(name: &str) -> i64 {
    ini_string(name).map_or(0, |v| ini_parse_quantity(&v))
}

fn ini_bool(name: &str) -> bool {
    ini_string(name).is_some_and(|v| ini_parse_bool(&v))
}

/// `PGG(auto_reset_persistent) & bit`
fn auto_reset_persistent(bit: i64) -> bool {
    ini_long("pgsql.auto_reset_persistent") & bit != 0
}

/// PHP_MINFO_FUNCTION(pgsql), without the ini entries.
pub(crate) fn info_rows() -> Vec<(&'static str, String)> {
    let (persistent, links) = pgg(|g| (g.num_persistent.get(), g.num_links.get()));
    vec![
        ("PostgreSQL Support", "enabled".into()),
        ("PostgreSQL (libpq) Version", sys::version()),
        ("Multibyte character support", "enabled".into()),
        ("Active Persistent Links", persistent.to_string()),
        ("Active Links", links.to_string()),
    ]
}

// --- objects -----------------------------------------------------------------

/// A connection, which its link, its results, its large objects and its
/// socket streams share.
struct PgConn {
    /// (Dropped before the trace it writes to.)
    c: Conn,
    trace: Trace,
    /// The link its notices go to: the context of php's notice processor.
    link: RefCell<Weak<Link>>,
}

impl PgConn {
    fn new(c: Conn) -> Rc<PgConn> {
        Rc::new(PgConn {
            c,
            trace: Trace::default(),
            link: RefCell::new(Weak::new()),
        })
    }

    /// `_php_pgsql_notice_handler`, for the notices of the calls before.
    fn notices(&self, cx: &mut Cx) {
        while let Some(message) = self.c.next_notice() {
            let link = self.link.borrow().upgrade();
            let Some(link) = link.filter(|_| !ini_bool("pgsql.ignore_notice")) else {
                continue;
            };
            let message = trim_message(&message);
            if ini_bool("pgsql.log_notice") {
                cx.docref(crate::E_NOTICE, &message);
            }
            let mut notices = link.notices.borrow_mut();
            notices
                .get_or_insert_with(PhpArray::new)
                .push(Value::str(message));
        }
    }

    /// `PQexec`, and its notices.
    fn exec(&self, cx: &mut Cx, query: &[u8]) -> Res {
        let res = self.c.exec(query);
        self.notices(cx);
        res
    }

    fn untrace(&self) {
        if !self.c.ptr().is_null() {
            unsafe { sys::PQuntrace(self.c.ptr()) };
        }
        self.trace.close();
    }

    /// `_rollback_transactions` of a persistent connection.
    fn rollback_transactions(&self) {
        *self.link.borrow_mut() = Weak::new();
        self.untrace();
        if self.c.ptr().is_null() || unsafe { sys::PQsetnonblocking(self.c.ptr(), 0) } != 0 {
            return;
        }
        self.c.drain();
        if self.c.transaction_status() != sys::PQTRANS_IDLE {
            drop(self.c.exec(b"ROLLBACK;"));
        }
        while self.c.next_notice().is_some() {}
    }

    /// `PHP_PQ_ERROR`
    fn error(&self, cx: &mut Cx, text: &str) {
        let msg = trim_message(&self.c.error_message());
        cx.warn([text.as_bytes(), &msg].concat());
    }
}

/// `pgsql_link_handle`
struct Link {
    /// `None` once it is closed.
    conn: RefCell<Option<Rc<PgConn>>>,
    hash: Vec<u8>,
    notices: RefCell<Option<PhpArray>>,
    persistent: bool,
}

impl Link {
    /// `pgsql_link_free`
    fn free(&self) {
        let Some(conn) = self.conn.take() else {
            return;
        };
        conn.c.drain();
        if !self.persistent {
            conn.untrace();
            conn.c.finish();
        }
        self.notices.take();
        // (The thread may be ending.)
        let _ = GLOBALS.try_with(|g| {
            add(&g.num_links, -1);
            if let Ok(mut c) = g.connections.try_borrow_mut() {
                c.remove(&self.hash);
            }
        });
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.free();
    }
}

/// `pgsql_result_handle`
struct ResultSlot {
    conn: Rc<PgConn>,
    /// `None` once it is freed.
    result: RefCell<Option<Rc<Res>>>,
    row: Cell<i32>,
}

/// `pgLofp`
struct LobSlot {
    conn: Rc<PgConn>,
    lofd: i32,
}

pub(crate) static CLASSES: &[ClassHandlers] = &[
    ClassHandlers {
        class: "PgSql\\Connection",
        handlers: &ObjectHandlers::OPAQUE,
        create_object: true,
    },
    ClassHandlers {
        class: "PgSql\\Result",
        handlers: &ObjectHandlers::OPAQUE,
        create_object: true,
    },
    ClassHandlers {
        class: "PgSql\\Lob",
        handlers: &ObjectHandlers::OPAQUE,
        create_object: true,
    },
];

fn new_object<T: 'static>(cx: &mut Cx, class: &str, payload: Rc<T>) -> Value {
    let v = cx
        .host
        .instantiate(class.as_bytes(), Vec::new())
        .expect("the prelude declares the class");
    let h = object_handlers::object_of(&v).expect("an object");
    object_handlers::set_payload(&h, payload);
    v
}

fn new_result(cx: &mut Cx, conn: &Rc<PgConn>, result: Res) -> Value {
    let slot = ResultSlot {
        conn: conn.clone(),
        result: RefCell::new(Some(Rc::new(result))),
        row: Cell::new(0),
    };
    new_object(cx, "PgSql\\Result", Rc::new(slot))
}

/// `_php_pgsql_trim_message`
fn trim_message(message: &[u8]) -> Vec<u8> {
    let eol = |b: u8| matches!(b, b'\r' | b'\n');
    let mut i = message.len();
    if i > 2 && eol(message[i - 2]) && message[i - 1] == b'.' {
        i -= 1;
    }
    while i > 1 && eol(message[i - 1]) {
        i -= 1;
    }
    message[..i].to_vec()
}

/// The `zend_object_iterator` COPY FROM reads the rows of a Traversable
/// with, one at a time: each is sent before the next is asked for. (A
/// generator of the prelude drives it.)
pub(crate) struct Rows(Value);

impl Rows {
    /// `ce->get_iterator`
    pub(crate) fn new(host: &mut dyn Host, rows: &Value) -> Result<Rows, Thrown> {
        let f = Value::str("PgSql\\Connection::__rows");
        let rows = Rows(host.call_callable(&f, std::slice::from_ref(rows))?);
        rows.step(host, true)?;
        Ok(rows)
    }

    fn step(&self, host: &mut dyn Host, first: bool) -> Result<Value, Thrown> {
        let f = Value::str("PgSql\\Connection::__row");
        host.call_callable(&f, &[self.0.clone(), Value::Bool(first)])
    }

    /// `iter->funcs->rewind`
    pub(crate) fn rewind(&self, host: &mut dyn Host) -> Result<(), Thrown> {
        self.step(host, false).map(|_| ())
    }

    /// The next row, or `None` at the end.
    pub(crate) fn next(&self, host: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(match self.step(host, false)? {
            Value::Array(row) => row.values().next().cloned(),
            _ => None,
        })
    }

    /// `zend_iterator_dtor`
    pub(crate) fn free(self, host: &mut dyn Host) -> Result<(), Thrown> {
        drop(self);
        host.run_released_destructors()
    }
}

// --- arguments ---------------------------------------------------------------

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).map_or(Value::Null, deref)
}

/// The name of a parameter.
fn param(cx: &Cx, i: usize) -> &'static str {
    rhp_bytecode::signatures::function(cx.fname.as_bytes())
        .and_then(|f| f.params.get(i))
        .map_or("", |p| p.name)
}

fn type_error(cx: &Cx, args: &[Value], i: usize, want: &str) -> Thrown {
    Thrown::type_error(format!(
        "{}(): Argument #{} (${}) must be of type {want}, {} given",
        cx.fname,
        i + 1,
        param(cx, i),
        zpp::zval_value_name(&*cx.host, &arg(args, i))
    ))
}

/// `zend_wrong_parameters_count_error`, whose bound is `expected`.
fn wrong_count(cx: &Cx, args: &[Value], expected: &str) -> Thrown {
    Thrown::error(
        "ArgumentCountError",
        format!("{}() expects {expected}, {} given", cx.fname, args.len()),
    )
}

/// `zend_argument_value_error(n, msg)`
fn value_error(cx: &Cx, n: usize, msg: &str) -> Thrown {
    zpp::value_error(cx.fname, n, param(cx, n - 1), msg)
}

fn closed(what: &str) -> Thrown {
    Thrown::error(
        "Error",
        format!("PostgreSQL {what} has already been closed"),
    )
}

/// `Z_PARAM_STRING`, as zend_parse_parameters_ex with
/// ZEND_PARSE_PARAMS_QUIET asks it: `None` when the argument is no string.
fn quiet_string(cx: &mut Cx, args: &[Value], i: usize) -> Result<Option<Vec<u8>>, Thrown> {
    let strict = cx.host.arg_uses_strict_types();
    Ok(match arg(args, i) {
        Value::Str(s) => Some(s.as_bytes().to_vec()),
        _ if strict => None,
        v @ (Value::Int(_) | Value::Float(_) | Value::Bool(_)) => {
            Some(zpp::zval_get_string(cx.host, &v)?)
        }
        Value::Null if i < args.len() => {
            let msg = format!(
                "{}(): Passing null to parameter #{} (${}) of type string is deprecated",
                cx.fname,
                i + 1,
                param(cx, i)
            );
            cx.host
                .emit_diagnostic(crate::E_DEPRECATED, msg.as_bytes())?;
            Some(Vec::new())
        }
        v @ Value::Object(_) => object_handlers::to_string(cx.host, &v)?,
        _ => None,
    })
}

/// A string the function parses itself.
fn string(cx: &mut Cx, args: &[Value], i: usize) -> Result<Vec<u8>, Thrown> {
    match quiet_string(cx, args, i)? {
        Some(s) => Ok(s),
        None => Err(type_error(cx, args, i, "string")),
    }
}

/// An int the function parses itself.
fn int(cx: &mut Cx, args: &[Value], i: usize) -> Result<i64, Thrown> {
    let name = param(cx, i);
    let fname = cx.fname;
    zpp::long_arg(cx.host, args, i, fname, name)
}

/// An array the function parses itself.
fn array(cx: &Cx, args: &[Value], i: usize) -> Result<PhpArray, Thrown> {
    match arg(args, i) {
        Value::Array(a) => Ok(a),
        _ => Err(type_error(cx, args, i, "array")),
    }
}

/// An int argument zpp has checked.
fn long(args: &[Value], i: usize, default: i64) -> i64 {
    args.get(i).map_or(default, |v| conv::to_int(&deref(v)))
}

/// A string argument zpp has checked.
fn bytes(args: &[Value], i: usize) -> Vec<u8> {
    args.get(i)
        .map_or_else(Vec::new, |v| conv::to_string_bytes(&deref(v)))
}

fn link_of(v: &Value) -> Option<Rc<Link>> {
    object_handlers::payload::<Link>(v)
}

/// The link a function works on, before `CHECK_PGSQL_LINK`.
enum LinkArg {
    /// `FETCH_DEFAULT_LINK()`
    Default,
    Given(Rc<Link>),
}

impl LinkArg {
    /// `Z_PARAM_OBJECT_OF_CLASS(_OR_NULL)` of argument `i`.
    fn at(cx: &Cx, args: &[Value], i: usize) -> Result<LinkArg, Thrown> {
        match arg(args, i) {
            Value::Null if i >= args.len() || nullable(cx, i) => Ok(LinkArg::Default),
            v => link_of(&v)
                .map(LinkArg::Given)
                .ok_or_else(|| type_error(cx, args, i, "PgSql\\Connection")),
        }
    }

    /// The overload with the connection has `full` arguments: the link, and
    /// where the arguments behind it start.
    fn overloaded(cx: &Cx, args: &[Value], full: usize) -> Result<(LinkArg, usize), Thrown> {
        if args.len() < full {
            return Ok((LinkArg::Default, 0));
        }
        LinkArg::at(cx, args, 0).map(|l| (l, 1))
    }

    /// The link of the default connection, deprecated; `None` when there is
    /// no connection.
    fn default_link(cx: &mut Cx) -> Option<Rc<Link>> {
        let link = pgg(|g| {
            let link = g.default_link.borrow();
            link.as_ref().and_then(object_handlers::payload_of::<Link>)
        });
        cx.docref(
            crate::E_DEPRECATED,
            "Automatic fetching of PostgreSQL connection is deprecated",
        );
        link
    }

    fn link(self, cx: &mut Cx) -> Result<Rc<Link>, Thrown> {
        match self {
            LinkArg::Given(l) => Ok(l),
            LinkArg::Default => LinkArg::default_link(cx)
                .ok_or_else(|| Thrown::error("Error", "No PostgreSQL connection opened yet")),
        }
    }

    /// The connection, which must be open.
    fn conn(self, cx: &mut Cx) -> Result<Rc<PgConn>, Thrown> {
        let link = self.link(cx)?;
        let conn = link.conn.borrow().clone();
        conn.ok_or_else(|| closed("connection"))
    }
}

fn nullable(cx: &Cx, i: usize) -> bool {
    rhp_bytecode::signatures::function(cx.fname.as_bytes())
        .and_then(|f| f.params.get(i))
        .is_some_and(|p| p.ty.starts_with('?'))
}

/// The open connection of argument 1, which is required.
fn fetch_link(cx: &mut Cx, args: &[Value]) -> Result<Rc<PgConn>, Thrown> {
    LinkArg::at(cx, args, 0)?.conn(cx)
}

/// The result of argument 1 and its `PGresult`.
fn fetch_result(cx: &Cx, args: &[Value]) -> Result<(Rc<ResultSlot>, Rc<Res>), Thrown> {
    let slot = result_slot(cx, args)?;
    let result = slot.result.borrow().clone();
    let result = result.ok_or_else(|| closed("result"))?;
    Ok((slot, result))
}

fn result_slot(cx: &Cx, args: &[Value]) -> Result<Rc<ResultSlot>, Thrown> {
    object_handlers::payload::<ResultSlot>(&arg(args, 0))
        .ok_or_else(|| type_error(cx, args, 0, "PgSql\\Result"))
}

/// `is_valid_oid_string`
fn oid_string(s: &[u8]) -> Option<Oid> {
    let c = c_string(s);
    let mut end = std::ptr::null_mut();
    let oid = unsafe { libc::strtoul(c.as_ptr(), &mut end, 10) };
    let read = end as usize - c.as_ptr() as usize;
    (read == s.len()).then_some(oid as Oid)
}

/// Runs `f` as the function `name`: what it throws first, or what a
/// handler threw while it went on.
fn call(host: &mut dyn Host, name: &str, f: fn(&mut Cx, &[Value]) -> R, args: &[Value]) -> R {
    let mut cx = Cx::new(host, name);
    match f(&mut cx, args) {
        Ok(v) => cx.finish(v),
        Err(t) => {
            cx.host.set_pending_throw(t);
            cx.finish(Value::Null)
        }
    }
}
