//! ext/mysqli: the port of php's mysqli on ext/mysqlnd. This file is
//! mysqli.c; every other C file has a file of its name here.
//!
//! The classes are PHP source ([`PRELUDE_PHP`]) with the parameter lists of
//! mysqli.stub.php. A method calls a helper `__<class>__<method>`, which
//! runs the Rust function of the C's `PHP_FUNCTION` ([`Func`]) as
//! `<class>::<method>`; a function runs the same one under its own name.

mod mysqli_api;
mod mysqli_driver;
mod mysqli_exception;
mod mysqli_nonapi;
pub(crate) use mysqli_nonapi::instantiable;
mod mysqli_prop;
mod mysqli_report;
mod mysqli_result_iterator;
mod mysqli_warning;
mod register;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{conv, ObjectHandle, PhpArray, PhpStr, Value};

use crate::ext::mysqlnd::connection::{self, ConnData, Mysqlnd};
use crate::ext::mysqlnd::enum_n_def::CloseType;
use crate::ext::mysqlnd::ps::{mysqlnd_stmt_init, Stmt, StmtData};
use crate::ext::mysqlnd::result::Res;
use crate::ext::mysqlnd::structs::Cx;
use crate::main::ini::{ini_parse_bool, ini_parse_quantity, ini_value};
use crate::zend::object_handlers::{self, ClassHandlers, CloneObj, ObjectHandlers, PropPurpose};
use crate::{Host, Thrown};

pub(crate) use register::{constant_deprecation, constants, register};

pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

const MYSQLI_STORE_RESULT: i64 = 0;
const MYSQLI_USE_RESULT: i64 = 1;
const MYSQLI_ASYNC: i64 = 8;
const MYSQLI_STORE_RESULT_COPY_DATA: i64 = 16;
const MYSQLI_ASSOC: i64 = 1;
const MYSQLI_NUM: i64 = 2;
const MYSQLI_BOTH: i64 = 3;
const MYSQLI_REPORT_ERROR: i64 = 1;
const MYSQLI_REPORT_STRICT: i64 = 2;
const MYSQLI_REPORT_INDEX: i64 = 4;

/// A `PHP_FUNCTION` that is a function and a method: the arguments with the
/// object first (`getThis()`, or the first argument), and `hasThis()`. An
/// exception is returned, or pending in the host while the C goes on.
type Func = fn(&mut Cx, &[Value], bool) -> Result<Value, Thrown>;

/// Runs `f` as the function `name`.
fn call(
    host: &mut dyn Host,
    name: &str,
    method: bool,
    f: Func,
    args: &[Value],
) -> Result<Value, Thrown> {
    let mut cx = Cx::new(host, name);
    match f(&mut cx, args, method) {
        Ok(v) => cx.finish(v),
        Err(t) => {
            cx.host.set_pending_throw(t);
            cx.finish(Value::Null)
        }
    }
}

// --- module globals ----------------------------------------------------------

/// `ZEND_BEGIN_MODULE_GLOBALS(mysqli)` without the ini settings.
struct Globals {
    num_links: Cell<i64>,
    num_active_persistent: Cell<i64>,
    num_inactive_persistent: Cell<i64>,
    error_no: Cell<i64>,
    error_msg: RefCell<Option<Vec<u8>>>,
    report_mode: Cell<i64>,
    /// The connections of `EG(persistent_list)` nobody uses, by hash key
    /// (`mysqli_plist_entry::free_links`).
    free_links: RefCell<Vec<(Vec<u8>, Vec<Mysqlnd>)>>,
    /// The class fetch_object() made its last object of.
    fetch_class: Cell<Option<u32>>,
    /// That class has no properties and no `__set`.
    fetch_class_is_plain: Cell<bool>,
}

thread_local! {
    static GLOBALS: Globals = const {
        Globals {
            num_links: Cell::new(0),
            num_active_persistent: Cell::new(0),
            num_inactive_persistent: Cell::new(0),
            error_no: Cell::new(0),
            error_msg: RefCell::new(None),
            report_mode: Cell::new(MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT),
            free_links: RefCell::new(Vec::new()),
            fetch_class: Cell::new(None),
            fetch_class_is_plain: Cell::new(false),
        }
    };
}

/// `MyG`.
fn my_g<T>(f: impl FnOnce(&Globals) -> T) -> T {
    GLOBALS.with(f)
}

fn add(counter: &Cell<i64>, n: i64) {
    counter.set(counter.get() + n);
}

fn report_mode() -> i64 {
    my_g(|g| g.report_mode.get())
}

/// PHP_RINIT_FUNCTION(mysqli). The persistent connections and the counters
/// stay, as in php.
pub(crate) fn reset_state() {
    my_g(|g| {
        g.error_no.set(0);
        g.error_msg.replace(None);
        g.fetch_class.set(None);
        g.report_mode
            .set(MYSQLI_REPORT_ERROR | MYSQLI_REPORT_STRICT);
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

/// PHP_MINFO_FUNCTION(mysqli), without the ini entries.
pub(crate) fn info_rows() -> Vec<(&'static str, String)> {
    my_g(|g| {
        vec![
            ("MysqlI Support", "enabled".into()),
            (
                "Client API library version",
                connection::mysqlnd_get_client_info(),
            ),
            (
                "Active Persistent Links",
                g.num_active_persistent.get().to_string(),
            ),
            (
                "Inactive Persistent Links",
                g.num_inactive_persistent.get().to_string(),
            ),
            ("Active Links", g.num_links.get().to_string()),
        ]
    })
}

// --- objects -----------------------------------------------------------------

/// `enum mysqli_status`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum ObjStatus {
    Initialized,
    Valid,
}

/// `MY_MYSQL`.
struct MyMysql {
    mysql: RefCell<Option<Mysqlnd>>,
    hash_key: RefCell<Option<Vec<u8>>>,
    persistent: Cell<bool>,
    async_result_fetch_type: Cell<i64>,
    multi_query: Cell<bool>,
}

impl MyMysql {
    fn new(mysql: Option<Mysqlnd>) -> MyMysql {
        MyMysql {
            mysql: RefCell::new(mysql),
            hash_key: RefCell::default(),
            persistent: Cell::default(),
            async_result_fetch_type: Cell::default(),
            multi_query: Cell::default(),
        }
    }

    /// `mysql->mysql->data`.
    fn conn(&self) -> Option<Rc<ConnData>> {
        self.mysql.borrow().as_ref().map(|m| m.data.clone())
    }
}

/// `MY_STMT`.
struct MyStmt {
    stmt: Stmt,
    /// For the report of a missing index.
    query: RefCell<Option<Vec<u8>>>,
}

impl MyStmt {
    fn new(stmt: Stmt) -> MyStmt {
        MyStmt {
            stmt,
            query: RefCell::default(),
        }
    }

    /// Keeps the query, if a report can need it.
    fn keep_query(&self, query: &[u8]) {
        if !query.is_empty() && report_mode() & MYSQLI_REPORT_INDEX != 0 {
            *self.query.borrow_mut() = Some(query.to_vec());
        }
    }
}

/// `MYSQLI_WARNING`, with the ones behind it.
struct MyWarning {
    reason: PhpStr,
    sqlstate: &'static str,
    errorno: i64,
    next: Option<Rc<MyWarning>>,
}

/// `MYSQLI_RESOURCE::ptr`.
#[derive(Clone)]
enum Ptr {
    Link(Rc<MyMysql>),
    Stmt(Rc<MyStmt>),
    Result(Rc<Res>),
    Warning(Rc<MyWarning>),
}

/// `mysqli_object`, the payload of an object. Its `ptr` is `None` once the
/// object is closed (and before it is constructed).
struct MysqliObject {
    /// `prop_handler`: the class whose properties it has.
    prop_handler: mysqli_prop::Class,
    ptr: RefCell<Option<(Ptr, ObjStatus)>>,
}

impl MysqliObject {
    fn set(&self, ptr: Ptr, status: ObjStatus) {
        let old = self.ptr.replace(Some((ptr, status)));
        drop(old);
    }

    fn set_status(&self, status: ObjStatus) {
        if let Some(p) = &mut *self.ptr.borrow_mut() {
            p.1 = status;
        }
    }
}

/// `Z_MYSQLI_P`: the payload, made at the first use (`mysqli_objects_new`).
fn mysqli_object(host: &dyn Host, h: &ObjectHandle) -> Rc<MysqliObject> {
    if let Some(o) = object_handlers::payload_of(h) {
        return o;
    }
    let class = h.borrow().class;
    let name = host.class_name(class).unwrap_or_default();
    let o = Rc::new(MysqliObject {
        prop_handler: mysqli_prop::Class::of(|c| host.reflect_is_a(&name, c)),
        ptr: RefCell::default(),
    });
    object_handlers::set_payload(h, o.clone());
    o
}

/// Whether `v` is an object of the class `of` or one derived from it.
fn is_a(host: &dyn Host, v: &Value, of: mysqli_prop::Class) -> bool {
    let Some(h) = object_handlers::object_of(v) else {
        return false;
    };
    match object_handlers::payload_of::<MysqliObject>(&h) {
        Some(o) => o.prop_handler == of,
        None => {
            let class = h.borrow().class;
            let class = host.class_name(class).unwrap_or_default();
            host.reflect_is_a(&class, of.name().as_bytes())
        }
    }
}

/// The `O` of a function's zpp: its first argument is an object of `class`
/// (or null, where that is allowed).
fn check_object(
    host: &dyn Host,
    fname: &str,
    args: &[Value],
    class: mysqli_prop::Class,
) -> Result<(), Thrown> {
    match args.first() {
        None => Ok(()),
        Some(v) if is_a(host, v, class) => Ok(()),
        Some(v) => {
            let param =
                rhp_bytecode::signatures::function(fname.as_bytes()).and_then(|f| f.params.first());
            if param.is_some_and(|p| p.ty.starts_with('?')) && matches!(deref(v), Value::Null) {
                return Ok(());
            }
            Err(Thrown::type_error(format!(
                "{fname}(): Argument #1 (${}) must be of type {}, {} given",
                param.map_or("", |p| p.name),
                param.map_or("", |p| p.ty),
                crate::zend::zpp::zval_value_name(host, v)
            )))
        }
    }
}

/// `zend_throw_error(NULL, "%pS …", ce->name)`.
fn object_error(host: &dyn Host, h: &ObjectHandle, what: &str) -> Thrown {
    let class = h.borrow().class;
    let name = host.class_name(class).unwrap_or_default();
    Thrown::error(
        "Error",
        format!("{} object is {what}", rhp_values::text::lossless(&name)),
    )
}

/// `MYSQLI_FETCH_RESOURCE`.
fn fetch_resource(cx: &Cx, v: &Value, check: ObjStatus) -> Result<(Rc<MysqliObject>, Ptr), Thrown> {
    let h = object_handlers::object_of(v)
        .ok_or_else(|| Thrown::error("Error", "Couldn't fetch mysqli"))?;
    let obj = mysqli_object(&*cx.host, &h);
    let ptr = obj.ptr.borrow().clone();
    let Some((ptr, status)) = ptr else {
        return Err(object_error(&*cx.host, &h, "already closed"));
    };
    if status < check {
        return Err(object_error(&*cx.host, &h, "not fully initialized"));
    }
    Ok((obj, ptr))
}

/// `MYSQLI_FETCH_RESOURCE_CONN`: the link and its connection.
fn fetch_link(cx: &Cx, v: &Value, check: ObjStatus) -> Result<(Rc<MyMysql>, Rc<ConnData>), Thrown> {
    if let (_, Ptr::Link(mysql)) = fetch_resource(cx, v, check)? {
        if let Some(conn) = mysql.conn() {
            return Ok((mysql, conn));
        }
    }
    let h = object_handlers::object_of(v)
        .ok_or_else(|| Thrown::error("Error", "Couldn't fetch mysqli"))?;
    Err(object_error(&*cx.host, &h, "not fully initialized"))
}

/// `MYSQLI_FETCH_RESOURCE(result, MYSQL_RES *, …, MYSQLI_STATUS_VALID)`.
fn fetch_result(cx: &Cx, v: &Value) -> Result<Rc<Res>, Thrown> {
    match fetch_resource(cx, v, ObjStatus::Valid)? {
        (_, Ptr::Result(r)) => Ok(r),
        _ => Err(Thrown::error("Error", "Couldn't fetch mysqli_result")),
    }
}

/// `MYSQLI_FETCH_RESOURCE_STMT`.
fn fetch_stmt(cx: &Cx, v: &Value, check: ObjStatus) -> Result<Rc<MyStmt>, Thrown> {
    match fetch_resource(cx, v, check)? {
        (_, Ptr::Stmt(s)) => Ok(s),
        _ => Err(Thrown::error("Error", "Couldn't fetch mysqli_stmt")),
    }
}

/// `MYSQLI_RETVAL_RESOURCE`: a new object of an internal class.
fn retval_resource(cx: &mut Cx, class: &str, ptr: Ptr) -> Result<Value, Thrown> {
    let v = cx
        .host
        .reflect_new_instance(class.as_bytes(), Vec::new(), false)?;
    if let Some(h) = object_handlers::object_of(&v) {
        mysqli_object(&*cx.host, &h).set(ptr, ObjStatus::Valid);
    }
    Ok(v)
}

/// `zend_argument_value_error(ERROR_ARG_POS(n), …)`.
fn arg_value_error(cx: &Cx, method: bool, n: usize, name: &str, msg: &str) -> Thrown {
    crate::zend::zpp::value_error(cx.fname, n - usize::from(method), name, msg)
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).map_or(Value::Null, deref)
}

fn arg_bytes(args: &[Value], i: usize) -> PhpStr {
    conv::to_str(&arg(args, i))
}

/// `s!`
fn arg_bytes_or_null(args: &[Value], i: usize) -> Option<PhpStr> {
    match arg(args, i) {
        Value::Null => None,
        v => Some(conv::to_str(&v)),
    }
}

fn arg_int(args: &[Value], i: usize) -> i64 {
    conv::to_int(&arg(args, i))
}

/// `MYSQLI_RETURN_LONG_INT`
fn long_or_string(n: u64) -> Value {
    match i64::try_from(n) {
        Ok(n) if n < i64::MAX => Value::Int(n),
        _ => Value::str(n.to_string()),
    }
}

/// `mysqli_link_free_storage`, `mysqli_stmt_free_storage`,
/// `mysqli_result_free_storage` and `mysqli_warning_free_storage`.
fn free_storage(host: &mut dyn Host, h: &ObjectHandle) -> Result<(), Thrown> {
    let Some(obj) = object_handlers::payload_of::<MysqliObject>(h) else {
        return Ok(());
    };
    let Some((ptr, status)) = obj.ptr.take() else {
        return Ok(());
    };
    let fname = host.active_function_name();
    let mut cx = Cx::new(host, &fname);
    match ptr {
        Ptr::Link(mysql) => {
            if mysql.mysql.borrow().is_some() {
                mysqli_api::php_mysqli_close(&mut cx, &mysql, CloseType::Explicit, status);
            }
        }
        Ptr::Result(result) => result.free_result(&mut cx, false),
        // php_clear_stmt_bind
        Ptr::Stmt(stmt) => {
            if stmt.stmt.close(&mut cx, true).is_err() {
                cx.warn("Error occurred while closing statement");
            }
        }
        Ptr::Warning(_) => {}
    }
    cx.finish(Value::Null).map(|_| ())
}

/// `mysqli_object_get_debug_info`: every property that can be read, and
/// nothing else of the object.
fn get_properties_for(
    host: &mut dyn Host,
    h: &ObjectHandle,
    purpose: PropPurpose,
) -> Result<Option<PhpArray>, Thrown> {
    let obj = mysqli_object(host, h);
    let mut out = PhpArray::new();
    if purpose != PropPurpose::Debug {
        // The slots, which the handlers never write: only the driver's
        // report_mode has a default value.
        if obj.prop_handler != mysqli_prop::Class::Driver {
            return Ok(None);
        }
        out.insert(
            rhp_values::ArrayKey::from_bytes(b"report_mode"),
            Value::Int(0),
        );
        return Ok(Some(out));
    }
    for name in obj.prop_handler.properties() {
        if let Some(v) = mysqli_prop::read(host, h, &obj, name, true)? {
            out.insert(
                rhp_values::ArrayKey::Str(PhpStr::from_bytes(name.as_bytes())),
                v,
            );
        }
    }
    Ok(Some(out))
}

/// `mysqli_object_has_property`: a property that cannot be read is not set.
fn has_property(
    host: &mut dyn Host,
    h: &ObjectHandle,
    name: &[u8],
    _check_empty: bool,
) -> Result<Option<bool>, Thrown> {
    let obj = mysqli_object(host, h);
    let Some(name) = obj.prop_handler.find(name) else {
        return Ok(None);
    };
    Ok(match mysqli_prop::read(host, h, &obj, name, true)? {
        None => Some(false),
        Some(_) => None,
    })
}

/// `mysqli_object_handlers`.
const HANDLERS: ObjectHandlers = ObjectHandlers {
    get_properties_for: Some(get_properties_for),
    hooks_replace_properties: true,
    hooks_leave_slot: true,
    has_property: Some(has_property),
    clone_obj: CloneObj::None,
    free_obj_host: Some(free_storage),
    ..ObjectHandlers::STD
};

const fn class(class: &'static str, handlers: &'static ObjectHandlers) -> ClassHandlers {
    ClassHandlers {
        class,
        handlers,
        create_object: true,
    }
}

pub(crate) static CLASSES: &[ClassHandlers] = &[
    class("mysqli_driver", &HANDLERS),
    class("mysqli", &HANDLERS),
    class("mysqli_warning", &HANDLERS),
    class(
        "mysqli_result",
        &ObjectHandlers {
            get_iterator: Some(mysqli_result_iterator::php_mysqli_result_get_iterator),
            ..HANDLERS
        },
    ),
    class("mysqli_stmt", &HANDLERS),
];

// --- the methods of mysqli.c -------------------------------------------------

/// PHP_METHOD(mysqli_stmt, __construct)
fn mysqli_stmt_construct(cx: &mut Cx, args: &[Value], _: bool) -> Result<Value, Thrown> {
    let (_, conn) = fetch_link(cx, &arg(args, 1), ObjStatus::Valid)?;
    let stmt = Rc::new(MyStmt::new(mysqlnd_stmt_init(&conn)));
    let Some(h) = object_handlers::object_of(&arg(args, 0)) else {
        return Ok(Value::Null);
    };
    let obj = mysqli_object(&*cx.host, &h);
    obj.set(Ptr::Stmt(stmt.clone()), ObjStatus::Initialized);
    let Some(query) = arg_bytes_or_null(args, 2) else {
        cx.error(
            crate::E_DEPRECATED,
            "Instantiation of mysqli_stmt without providing the $query parameter is deprecated",
        );
        return Ok(Value::Null);
    };
    if stmt.stmt.prepare(cx, &query).is_err() {
        mysqli_report::report_error(cx, &stmt.stmt.data().error_info);
        return Ok(Value::Bool(false));
    }
    obj.set_status(ObjStatus::Valid);
    Ok(Value::Null)
}

/// PHP_METHOD(mysqli_result, __construct)
fn mysqli_result_construct(cx: &mut Cx, args: &[Value], _: bool) -> Result<Value, Thrown> {
    let (_, conn) = fetch_link(cx, &arg(args, 1), ObjStatus::Valid)?;
    let result = match arg_int(args, 2) {
        MYSQLI_STORE_RESULT => conn.store_result(cx),
        MYSQLI_USE_RESULT => conn.use_result(cx),
        _ => {
            return Err(crate::zend::zpp::value_error(
                cx.fname,
                2,
                "result_mode",
                "must be either MYSQLI_STORE_RESULT or MYSQLI_USE_RESULT",
            ))
        }
    };
    let Some(result) = result else {
        mysqli_report::report_mysql_error(cx, &conn);
        return Ok(Value::Bool(false));
    };
    if report_mode() & MYSQLI_REPORT_INDEX != 0 {
        mysqli_report::php_mysqli_report_index(cx, b"from previous query", conn.server_status());
    }
    if let Some(h) = object_handlers::object_of(&arg(args, 0)) {
        mysqli_object(&*cx.host, &h).set(Ptr::Result(result), ObjStatus::Valid);
    }
    Ok(Value::Null)
}

/// PHP_METHOD(mysqli_result, getIterator)
fn mysqli_result_get_iterator(cx: &mut Cx, args: &[Value], _: bool) -> Result<Value, Thrown> {
    let h = object_handlers::object_of(&arg(args, 0))
        .ok_or_else(|| Thrown::error("Error", "Couldn't fetch mysqli_result"))?;
    mysqli_result_iterator::php_mysqli_result_get_iterator(cx.host, &h, false).map(Value::Object)
}

/// `php_mysqli_fetch_into_hash_aux`
fn php_mysqli_fetch_into_hash_aux(cx: &mut Cx, result: &Rc<Res>, fetchtype: i64) -> Value {
    // MYSQLI_ASSOC and MYSQLI_NUM are MYSQLND_FETCH_ASSOC and _NUM.
    let v = result.fetch_into(cx, (fetchtype & MYSQLI_BOTH) as u32);
    report_fetch(cx, result);
    v
}

/// The report of a failed fetch.
fn report_fetch(cx: &mut Cx, result: &Rc<Res>) {
    if report_mode() & MYSQLI_REPORT_ERROR != 0 {
        let failed = {
            let conn = result.conn.borrow();
            conn.as_ref().filter(|c| c.error_info.has_error()).cloned()
        };
        if let Some(conn) = failed {
            mysqli_report::report_mysql_error(cx, &conn);
        }
    }
}

/// `php_mysqli_fetch_into_hash`
fn php_mysqli_fetch_into_hash(
    cx: &mut Cx,
    args: &[Value],
    method: bool,
    override_flags: Option<i64>,
) -> Result<Value, Thrown> {
    let fetchtype = match override_flags {
        Some(f) => f,
        None => {
            let f = args.get(1).map_or(MYSQLI_BOTH, |v| conv::to_int(&deref(v)));
            if !(MYSQLI_ASSOC..=MYSQLI_BOTH).contains(&f) {
                return Err(arg_value_error(
                    cx,
                    method,
                    2,
                    "mode",
                    "must be one of MYSQLI_NUM, MYSQLI_ASSOC, or MYSQLI_BOTH",
                ));
            }
            f
        }
    };
    let result = fetch_result(cx, &arg(args, 0))?;
    Ok(php_mysqli_fetch_into_hash_aux(cx, &result, fetchtype))
}
