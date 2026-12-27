//! The `PDO` extension: a port of ext/pdo (pdo.c, pdo_dbh.c, pdo_stmt.c,
//! pdo_sqlstate.c). `PDO`, `PDOStatement`, `PDORow` and `PDOException` are
//! declared in PHP ([`PRELUDE_PHP`]); their methods call `__pdo` /
//! `__pdo_stmt` with `$this`, and an object's state (php's `pdo_dbh_t` /
//! `pdo_stmt_t`) is its payload, created on first use. Drivers implement
//! [`driver::DbhDriver`] and [`driver::StmtDriver`]: pdo_mysql, pdo_pgsql
//! and pdo_sqlite.

pub(crate) mod dbh;
pub(crate) mod driver;
pub(crate) mod pdo_sql_parser;
mod persistent;
pub(crate) mod sqlstate;
pub(crate) mod stmt;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::{conv, ObjectHandle, PhpArray, Value};

use crate::ext::libxml::ffi;
use crate::zend::object_handlers::{self, ClassHandlers, ObjectHandlers};
use crate::{Host, Thrown};

use driver::*;
pub(crate) use rhp_values::ops::deref;
pub(crate) use stmt::Stmt;

pub const PRELUDE_PHP: &str = include_str!("prelude.php");

pub(crate) static CLASSES: &[ClassHandlers] = &[
    ClassHandlers {
        class: "PDO",
        handlers: &DBH_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "Pdo\\Sqlite",
        handlers: &DBH_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "PDOStatement",
        handlers: &stmt::STMT_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "PDORow",
        handlers: &stmt::ROW_HANDLERS,
        create_object: true,
    },
];

/// pdo_dbh_object_handlers
pub(crate) static DBH_HANDLERS: ObjectHandlers = ObjectHandlers {
    get_gc: Some(dbh_get_gc),
    free_obj_host: Some(dbh_free_storage),
    free_on_request: true,
    get_method: DRIVER_METHODS,
    ..ObjectHandlers::OPAQUE
};

/// dbh_method_get's driver methods (pdo_sqlite's and pdo_pgsql's
/// get_driver_methods): each runs its hidden prelude method.
const DRIVER_METHODS: &[(&str, &str)] = &[
    ("sqliteCreateFunction", "__sqliteCreateFunction"),
    ("sqliteCreateAggregate", "__sqliteCreateAggregate"),
    ("sqliteCreateCollation", "__sqliteCreateCollation"),
    ("pgsqlCopyFromArray", "__pgsqlCopyFromArray"),
    ("pgsqlCopyFromFile", "__pgsqlCopyFromFile"),
    ("pgsqlCopyToArray", "__pgsqlCopyToArray"),
    ("pgsqlCopyToFile", "__pgsqlCopyToFile"),
    ("pgsqlLOBCreate", "__pgsqlLOBCreate"),
    ("pgsqlLOBOpen", "__pgsqlLOBOpen"),
    ("pgsqlLOBUnlink", "__pgsqlLOBUnlink"),
    ("pgsqlGetNotify", "__pgsqlGetNotify"),
    ("pgsqlGetPid", "__pgsqlGetPid"),
];

/// dbh_get_gc
fn dbh_get_gc(h: &ObjectHandle, out: &mut Vec<Value>) {
    if let Some(d) = object_handlers::payload_of::<DbhObject>(h) {
        let d = d.inner();
        if let Some(v) = d.def_stmt_ctor_args.borrow().clone() {
            out.push(v);
        }
        if let Some(drv) = d.driver() {
            drv.gc_values(out);
        }
    }
}

/// `db_handle_factory`.
pub(crate) type Factory =
    fn(&mut Cx, &Dbh, Option<&PhpArray>) -> Result<Option<Rc<dyn DbhDriver>>, Thrown>;

/// A registered driver (`pdo_driver_t`).
pub(crate) struct DriverEntry {
    pub(crate) name: &'static str,
    /// `db_handle_factory`: the connection, or `None` with an error
    /// raised or thrown.
    pub(crate) factory: Factory,
    /// The driver-specific subclass (`php_pdo_register_driver_specific_ce`).
    pub(crate) class: &'static str,
}

/// pdo_driver_hash, in registration order.
pub(crate) fn drivers() -> &'static [DriverEntry] {
    static DRIVERS: [DriverEntry; 3] = [
        DriverEntry {
            name: "mysql",
            factory: crate::ext::pdo_mysql::mysql_driver::handle_factory,
            class: "Pdo\\Mysql",
        },
        DriverEntry {
            name: "pgsql",
            factory: crate::ext::pdo_pgsql::pgsql_driver::handle_factory,
            class: "Pdo\\Pgsql",
        },
        DriverEntry {
            name: "sqlite",
            factory: crate::ext::pdo_sqlite::sqlite_driver::handle_factory,
            class: "Pdo\\Sqlite",
        },
    ];
    &DRIVERS
}

/// `pdo_dbh_t`.
pub(crate) struct Dbh {
    /// The connection (`dbh->driver` with its `methods` and
    /// `driver_data`); `None` until a constructor succeeded.
    pub(crate) driver: RefCell<Option<Rc<dyn DbhDriver>>>,
    pub(crate) driver_name: Cell<&'static str>,
    pub(crate) data_source: RefCell<Vec<u8>>,
    pub(crate) username: RefCell<Option<Vec<u8>>>,
    pub(crate) password: RefCell<Option<Vec<u8>>>,
    pub(crate) error_code: RefCell<String>,
    pub(crate) error_mode: Cell<i64>,
    pub(crate) desired_case: Cell<i64>,
    pub(crate) native_case: Cell<i64>,
    pub(crate) oracle_nulls: Cell<i64>,
    pub(crate) default_fetch_type: Cell<i64>,
    pub(crate) stringify: Cell<bool>,
    pub(crate) auto_commit: Cell<bool>,
    pub(crate) in_txn: Cell<bool>,
    pub(crate) is_persistent: Cell<bool>,
    /// Of a persistent connection: its objects, and one for the list.
    refcount: Cell<u32>,
    persistent_id: RefCell<Vec<u8>>,
    pub(crate) alloc_own_columns: Cell<bool>,
    /// Bit `1 << event` set: the driver's param_hook skips that event.
    pub(crate) skip_param_evt: Cell<u32>,
    pub(crate) def_stmt_ce: RefCell<Vec<u8>>,
    pub(crate) def_stmt_ctor_args: RefCell<Option<Value>>,
    /// The statement of a failed `query()`, whose error `errorCode()` and
    /// `errorInfo()` report.
    pub(crate) query_stmt: RefCell<Option<(Value, Rc<Stmt>)>>,
}

impl Dbh {
    fn new() -> Dbh {
        Dbh {
            driver: RefCell::new(None),
            driver_name: Cell::new(""),
            data_source: RefCell::new(Vec::new()),
            username: RefCell::new(None),
            password: RefCell::new(None),
            error_code: RefCell::new(String::new()),
            error_mode: Cell::new(ERRMODE_SILENT),
            desired_case: Cell::new(CASE_NATURAL),
            native_case: Cell::new(CASE_NATURAL),
            oracle_nulls: Cell::new(0),
            default_fetch_type: Cell::new(FETCH_USE_DEFAULT),
            stringify: Cell::new(false),
            auto_commit: Cell::new(false),
            in_txn: Cell::new(false),
            is_persistent: Cell::new(false),
            refcount: Cell::new(0),
            persistent_id: RefCell::new(Vec::new()),
            alloc_own_columns: Cell::new(false),
            skip_param_evt: Cell::new(0),
            def_stmt_ce: RefCell::new(b"PDOStatement".to_vec()),
            def_stmt_ctor_args: RefCell::new(None),
            query_stmt: RefCell::new(None),
        }
    }

    pub(crate) fn driver(&self) -> Option<Rc<dyn DbhDriver>> {
        self.driver.borrow().clone()
    }

    pub(crate) fn set_error(&self, state: &str) {
        *self.error_code.borrow_mut() = state.to_string();
    }

    /// PDO_DBH_CLEAR_ERR
    pub(crate) fn clear_err(&self, cx: &mut Cx) -> Result<(), Thrown> {
        self.set_error(ERR_NONE);
        self.free_query_stmt(cx)
    }

    fn free_query_stmt(&self, cx: &mut Cx) -> Result<(), Thrown> {
        let q = self.query_stmt.borrow_mut().take();
        match q {
            Some(q) => cx.free(q),
            None => Ok(()),
        }
    }

    /// pdo_is_in_transaction
    pub(crate) fn in_transaction(&self) -> bool {
        match self.driver() {
            Some(d) => d.in_transaction(self),
            None => self.in_txn.get(),
        }
    }
}

/// `pdo_dbh_object_t`: a PDO object, whose connection a persistent one may
/// replace.
pub(crate) struct DbhObject {
    inner: RefCell<Rc<Dbh>>,
    freed: Cell<bool>,
}

impl DbhObject {
    fn inner(&self) -> Rc<Dbh> {
        self.inner.borrow().clone()
    }

    pub(crate) fn freed(&self) -> bool {
        self.freed.get()
    }

    /// Takes over the persistent connection `dbh`.
    fn switch(&self, dbh: &Rc<Dbh>) {
        dbh.refcount.set(dbh.refcount.get() + 1);
        let old = self.inner.replace(dbh.clone());
        if old.is_persistent.get() {
            old.refcount.set(old.refcount.get().saturating_sub(1));
        }
    }

    /// pdo_dbh_free_storage
    fn free_storage(&self, host: &mut dyn Host) -> Result<(), Thrown> {
        if self.freed.replace(true) {
            return Ok(());
        }
        let dbh = self.inner();
        let fname = host.active_function_name();
        let mut cx = Cx::new(host, fname);
        let drv = dbh.driver();
        let persistent = dbh.is_persistent.get();
        // The persistent list holds one reference, other objects may hold
        // the rest.
        let last = dbh.refcount.get() <= 2;
        if let Some(drv) = &drv {
            if (!persistent || last) && dbh.in_transaction() {
                drv.rollback(&mut cx, &dbh);
                dbh.in_txn.set(false);
            }
            if persistent && last {
                drv.persistent_shutdown(&mut cx);
            }
        }
        // dbh_free
        dbh.free_query_stmt(&mut cx)?;
        if persistent {
            dbh.refcount.set(dbh.refcount.get().saturating_sub(1));
        }
        if !persistent || dbh.refcount.get() == 0 {
            dbh.driver.take();
            if let Some(drv) = drv {
                drv.close(&mut cx);
            }
            drop(dbh.def_stmt_ctor_args.take());
        }
        cx.finish(Ok(Value::Null)).map(|_| ())
    }
}

impl Drop for DbhObject {
    /// An object that was not freed with a host: its connection closes
    /// itself, and nobody gets a persistent one again.
    fn drop(&mut self) {
        let dbh = self.inner.get_mut();
        if self.freed.get() || !dbh.is_persistent.get() {
            return;
        }
        drop(dbh.query_stmt.take());
        dbh.refcount.set(dbh.refcount.get().saturating_sub(1));
        persistent::remove(&dbh.persistent_id.borrow(), dbh);
    }
}

fn dbh_free_storage(host: &mut dyn Host, h: &ObjectHandle) -> Result<(), Thrown> {
    match object_handlers::payload_of::<DbhObject>(h) {
        Some(d) => d.free_storage(host),
        None => Ok(()),
    }
}

/// A PDO method call: the host, php's active function name for messages,
/// and an exception a callback threw (php's `EG(exception)`), which the
/// method rethrows when it returns.
pub(crate) struct Cx<'a> {
    pub(crate) host: &'a mut dyn Host,
    pub(crate) fname: std::borrow::Cow<'static, str>,
    pub(crate) pending: Option<Thrown>,
    /// zend_replace_error_handling(EH_THROW, pdo_exception_ce): a warning
    /// becomes a PDOException.
    pub(crate) eh_throw: bool,
}

impl<'a> Cx<'a> {
    pub(crate) fn new(
        host: &'a mut dyn Host,
        fname: impl Into<std::borrow::Cow<'static, str>>,
    ) -> Cx<'a> {
        Cx {
            host,
            fname: fname.into(),
            pending: None,
            eh_throw: false,
        }
    }

    /// Run C code whose callbacks may call PHP (sqlite3_step running a user
    /// function). `stop` interrupts it on `exit`.
    pub(crate) fn ffi<R>(&mut self, stop: impl Fn() + 'static, f: impl FnOnce() -> R) -> R {
        let fname = self.fname.clone();
        let (r, t) = ffi::with_host_keep(&mut *self.host, &fname, || {
            ffi::set_stop(stop);
            f()
        });
        if let Some(t) = t {
            if self.pending.is_none() {
                self.pending = Some(t);
            }
        }
        r
    }

    /// `EG(exception)`
    pub(crate) fn exception(&self) -> bool {
        self.pending.is_some()
    }

    /// `zend_throw_error(NULL, message)`: the pending exception, with the one
    /// pending before as its previous.
    pub(crate) fn throw_error(&mut self, message: &str) {
        let _ = self.set_exception(Thrown::error("Error", message.to_string()));
    }

    /// Makes `t` the pending exception as [`Cx::throw_error`] does; what is
    /// not an exception (exit, a fatal error) comes back.
    pub(crate) fn set_exception(&mut self, t: Thrown) -> Result<(), Thrown> {
        if !t.is_catchable() {
            return Err(t);
        }
        self.pending = Some(match self.pending.take() {
            None => t,
            Some(p) if p.is_catchable() => self.host.chain_thrown(t, p),
            Some(p) => p,
        });
        Ok(())
    }

    /// `zval_ptr_dtor` of a statement: when nothing else holds it, it is
    /// freed now, as its results are in the way of the next query.
    pub(crate) fn free<T>(&mut self, v: T) -> Result<(), Thrown> {
        drop(v);
        match self.host.run_released_destructors() {
            Ok(()) => Ok(()),
            Err(t) => self.set_exception(t),
        }
    }

    /// The method's result with the pending exception, as php returns it.
    pub(crate) fn finish(self, r: Result<Value, Thrown>) -> Result<Value, Thrown> {
        match (r, self.pending) {
            (Ok(_), Some(p)) => Err(p),
            (Err(t), Some(p)) if t.is_catchable() && p.is_catchable() => {
                Err(self.host.chain_thrown(t, p))
            }
            (Err(t), Some(p)) => Err(if p.is_catchable() { t } else { p }),
            (r, None) => r,
        }
    }

    /// php_error_docref(NULL, level, msg) for the running method. While a
    /// callback's exception is pending a user error handler is not called.
    pub(crate) fn docref(&mut self, level: i64, msg: impl AsRef<[u8]>) -> Result<(), Thrown> {
        if self.pending.is_some() {
            let handler = self.host.set_error_handler(Value::Null, 0);
            self.host.restore_error_handler();
            if !matches!(handler, Value::Null) {
                return Ok(());
            }
        }
        let m = [self.fname.as_bytes(), b"(): ", msg.as_ref()].concat();
        if self.eh_throw && level == crate::E_WARNING {
            return Err(exception(self.host, &m, Value::Int(0), None));
        }
        self.host.emit_diagnostic(level, &m)
    }

    pub(crate) fn warn(&mut self, msg: impl AsRef<[u8]>) -> Result<(), Thrown> {
        self.docref(crate::E_WARNING, msg)
    }

    pub(crate) fn value_error(&self, n: usize, pname: &str, msg: &str) -> Thrown {
        crate::zend::zpp::value_error(&self.fname, n, pname, msg)
    }

    pub(crate) fn type_error_arg(&self, n: usize, pname: &str, msg: &str) -> Thrown {
        Thrown::type_error(format!("{}(): Argument #{n} (${pname}) {msg}", self.fname))
    }

    pub(crate) fn value_name(&self, v: &Value) -> String {
        crate::zend::zpp::zval_value_name(&*self.host, v)
    }
}

/// A `PDOException` with `message` and `code` (php's object_init_ex and
/// property updates; no constructor runs).
pub(crate) fn exception(
    host: &mut dyn Host,
    message: impl AsRef<[u8]>,
    code: Value,
    error_info: Option<PhpArray>,
) -> Thrown {
    let message = message.as_ref();
    let obj = match host.reflect_new_instance(b"PDOException", Vec::new(), false) {
        Ok(o) => o,
        Err(t) => return t,
    };
    let r = (|| {
        host.reflect_set_prop(&obj, b"Exception", b"message", Value::str(message))?;
        host.reflect_set_prop(&obj, b"Exception", b"code", code)?;
        if let Some(info) = error_info {
            host.reflect_set_prop(&obj, b"PDOException", b"errorInfo", Value::Array(info))?;
        }
        Ok(())
    })();
    if let Err(t) = r {
        return t;
    }
    match obj {
        Value::Object(h) => Thrown::Object(h),
        _ => Thrown::error("Error", rhp_values::text::lossless(message).into_owned()),
    }
}

/// zend_throw_exception_ex(php_pdo_get_exception(), 0, ...)
pub(crate) fn throw(host: &mut dyn Host, message: &str) -> Thrown {
    exception(host, message, Value::Int(0), None)
}

/// pdo_throw_exception: a connection error before the driver is set up.
pub(crate) fn throw_exception(
    host: &mut dyn Host,
    code: i64,
    msg: impl AsRef<[u8]>,
    state: &str,
) -> Thrown {
    let msg = msg.as_ref();
    let mut info = PhpArray::new();
    info.push(state_value(state));
    info.push(Value::Int(code));
    info.push(Value::str(msg));
    exception(
        host,
        [format!("SQLSTATE[{state}] [{code}] ").as_bytes(), msg].concat(),
        Value::Int(code),
        Some(info),
    )
}

/// An SQLSTATE as a value. It is text here, with the bytes that are not kept
/// as `rhp_values::text` has them: a server may send any.
pub(crate) fn state_value(state: &str) -> Value {
    Value::str(&*rhp_values::text::bytes(state))
}

/// pdo_raise_impl_error
pub(crate) fn raise_impl_error(
    cx: &mut Cx,
    dbh: &Dbh,
    stmt: Option<&Stmt>,
    state: &str,
    supp: Option<&str>,
) -> Result<(), Thrown> {
    match stmt {
        Some(s) => s.set_error(state),
        None => dbh.set_error(state),
    }
    if dbh.error_mode.get() == ERRMODE_SILENT {
        return Ok(());
    }
    let msg = sqlstate::description(state).unwrap_or("<<Unknown error>>");
    let message = match supp {
        Some(s) => format!("SQLSTATE[{state}]: {msg}: {s}"),
        None => format!("SQLSTATE[{state}]: {msg}"),
    };
    if dbh.error_mode.get() != ERRMODE_EXCEPTION {
        return cx.warn(&message);
    }
    let mut info = PhpArray::new();
    info.push(state_value(state));
    info.push(Value::Int(0));
    Err(exception(cx.host, &message, state_value(state), Some(info)))
}

/// pdo_handle_error
pub(crate) fn handle_error(cx: &mut Cx, dbh: &Dbh, stmt: Option<&Stmt>) -> Result<(), Thrown> {
    if dbh.error_mode.get() == ERRMODE_SILENT {
        return Ok(());
    }
    let state = match stmt {
        Some(s) => s.error_code.borrow().clone(),
        None => dbh.error_code.borrow().clone(),
    };
    let msg = sqlstate::description(&state).unwrap_or("<<Unknown error>>");
    let mut info = PhpArray::new();
    info.push(state_value(&state));
    let mut native = 0;
    let mut supp = None;
    if let Some(d) = dbh.driver() {
        d.fetch_err(dbh, stmt, &mut info);
        if let Some(Value::Int(n)) = info.get(&rhp_values::ArrayKey::Int(1)) {
            native = *n;
        }
        if let Some(v) = info.get(&rhp_values::ArrayKey::Int(2)) {
            supp = Some(conv::to_string_bytes(v));
        }
    }
    let mut message = [
        b"SQLSTATE[",
        &*rhp_values::text::bytes(&state),
        b"]: ",
        msg.as_bytes(),
    ]
    .concat();
    if let Some(supp) = supp {
        message.extend_from_slice(b": ");
        if native != 0 {
            message.extend_from_slice(format!("{native} ").as_bytes());
        }
        message.extend_from_slice(&supp);
    }
    if dbh.error_mode.get() == ERRMODE_WARNING {
        return cx.warn(&message);
    }
    if cx.exception() {
        return Ok(());
    }
    Err(exception(
        cx.host,
        &message,
        state_value(&state),
        Some(info),
    ))
}

/// PDO_HANDLE_DBH_ERR
pub(crate) fn handle_dbh_err(cx: &mut Cx, dbh: &Dbh) -> Result<(), Thrown> {
    if *dbh.error_code.borrow() != ERR_NONE {
        return handle_error(cx, dbh, None);
    }
    Ok(())
}

/// The state of `this`, a PDO (or subclass) object, created on first use.
pub(crate) fn dbh_of(host: &dyn Host, this: &Value) -> Option<Rc<Dbh>> {
    if !object_handlers::has_handlers(host, this, &DBH_HANDLERS) {
        return None;
    }
    let h = object_handlers::object_of(this)?;
    if let Some(d) = object_handlers::payload_of::<DbhObject>(&h) {
        return Some(d.inner());
    }
    let d = Rc::new(Dbh::new());
    let object = DbhObject {
        inner: RefCell::new(d.clone()),
        freed: Cell::new(false),
    };
    object_handlers::set_payload(&h, Rc::new(object));
    Some(d)
}

/// The class name php's messages give an object.
pub(crate) fn class_of(host: &dyn Host, this: &Value) -> String {
    host.object_class_name(this)
        .map(|n| String::from_utf8_lossy(&n).into_owned())
        .unwrap_or_default()
}

/// `pdo_drivers()` and `PDO::getAvailableDrivers()`.
pub(crate) fn driver_names() -> Value {
    let mut a = PhpArray::new();
    for d in drivers() {
        a.push(Value::str(d.name));
    }
    Value::Array(a)
}

fn fn_pdo_drivers(_host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(driver_names())
}

/// `struct pdo_data_src_parser`: a variable's name and its value.
pub(crate) type DataSrcParser<'a> = (&'a [u8], Option<Vec<u8>>);

/// `php_pdo_parse_data_source`: `name=value;…`, where `;;` is a semicolon
/// of the value.
pub(crate) fn parse_data_source(data_source: &[u8], parsed: &mut [DataSrcParser]) {
    let data = crate::ext::mysqlnd::structs::c_str(data_source);
    let mut optstart = 0;
    let mut i = 0;
    while let Some(n) = data.get(i..).and_then(|d| memchr::memchr(b'=', d)) {
        let name = &data[optstart..i + n];
        i += n + 1;
        let mut value = Vec::new();
        while let Some(&c) = data.get(i) {
            i += 1;
            if c == b';' {
                if data.get(i) != Some(&b';') {
                    break;
                }
                i += 1;
            }
            value.push(c);
        }
        if let Some(var) = parsed.iter_mut().find(|v| v.0 == name) {
            var.1 = Some(value);
        }
        while data
            .get(i)
            .is_some_and(|&c| c == 0x0b || c.is_ascii_whitespace())
        {
            i += 1;
        }
        optstart = i;
    }
}

/// PHP_MINFO_FUNCTION(pdo)
pub fn info_rows() -> Vec<(String, String)> {
    let names: Vec<&str> = drivers().iter().map(|d| d.name).collect();
    vec![
        ("PDO support".into(), "enabled".into()),
        ("PDO drivers".into(), names.join(", ")),
    ]
}

pub fn register(m: &mut crate::Registry) {
    crate::register(m, &[("pdo_drivers", fn_pdo_drivers)]);
    crate::register_helpers(
        m,
        &[
            ("__pdo", dbh::fn_pdo, 2, None),
            ("__pdo_stmt", stmt::fn_pdo_stmt, 2, None),
            ("__pdo_row", stmt::fn_pdo_row, 3, None),
        ],
    );
}

/// The E_DEPRECATED of the `PDO::MYSQL_*`, `PDO::PGSQL_*` and
/// `PDO::SQLITE_*` constants the drivers declare on PDO
/// (REGISTER_PDO_CLASS_CONST_LONG_DEPRECATED_ALIAS_85, and without the alias
/// REGISTER_PDO_CLASS_CONST_LONG_DEPRECATED_85).
pub(crate) fn class_constant_deprecation(class: &[u8], name: &[u8]) -> Option<String> {
    if !class.eq_ignore_ascii_case(b"PDO") {
        return None;
    }
    let (prefix, class, base) = [("SQLITE", "Sqlite"), ("MYSQL", "Mysql"), ("PGSQL", "Pgsql")]
        .iter()
        .find_map(|&(prefix, class)| {
            let base = name.strip_prefix(prefix.as_bytes())?.strip_prefix(b"_")?;
            Some((prefix, class, base))
        })?;
    let base = String::from_utf8_lossy(base);
    if prefix == "PGSQL" && base.starts_with("TRANSACTION_") {
        return Some(format!(
            "Constant PDO::{prefix}_{base} is deprecated since 8.5"
        ));
    }
    Some(format!(
        "Constant PDO::{prefix}_{base} is deprecated since 8.5, use Pdo\\{class}::{base} instead"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(dsn: &[u8]) -> Vec<Option<String>> {
        let mut vars = [
            (b"host".as_slice(), Some(b"localhost".to_vec())),
            (b"port".as_slice(), None),
            (b"password".as_slice(), None),
        ];
        parse_data_source(dsn, &mut vars);
        vars.into_iter()
            .map(|v| v.1.map(|s| String::from_utf8(s).unwrap()))
            .collect()
    }

    #[test]
    fn data_source() {
        let s = |v: [Option<&str>; 3]| v.map(|v| v.map(String::from)).to_vec();
        assert_eq!(parse(b""), s([Some("localhost"), None, None]));
        assert_eq!(
            parse(b"host=a;port=1; password=x=y"),
            s([Some("a"), Some("1"), Some("x=y")])
        );
        // the last one counts, a name must match whole
        assert_eq!(
            parse(b"host=a;hos=b;hostt=c; \t\nhost="),
            s([Some(""), None, None])
        );
        assert_eq!(
            parse(b"password=a;;b;;;port=2"),
            s([Some("localhost"), Some("2"), Some("a;b;")])
        );
        // what has no `=` is part of the next name
        assert_eq!(parse(b"x;host=a"), s([Some("localhost"), None, None]));
        assert_eq!(parse(b"host=a\0;port=1"), s([Some("a"), None, None]));
    }
}
