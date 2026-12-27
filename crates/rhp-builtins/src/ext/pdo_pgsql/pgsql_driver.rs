//! Port of pgsql_driver.c: the methods of a connection, and the methods
//! `Pdo\Pgsql` and (as `pgsql…`) a `PDO` of this driver have.

use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::{Rc, Weak};

use rhp_values::{conv, ArrayKey, PhpArray, ResourceData, Value};

use super::pgsql_statement::PdoPgsqlStmt;
use crate::ext::pdo::dbh::{construct_check, get_bool_param, get_long_param};
use crate::ext::pdo::driver::*;
use crate::ext::pdo::pdo_sql_parser::{parse_params, pdo_pgsql_scanner, Parsed, Scan};
use crate::ext::pdo::{deref, handle_dbh_err, throw_exception, Cx, Dbh, Stmt};
use crate::ext::pgsql::libpq::{c_string, Conn, Res};
use crate::ext::pgsql::sys::{self, Oid};
use crate::ext::pgsql::Rows;
use crate::main::streams::ops::{OpsStream, StreamOps};
use crate::{Host, Thrown};

pub(super) const ATTR_DISABLE_PREPARES: i64 = ATTR_DRIVER_SPECIFIC;
pub(super) const ATTR_RESULT_MEMORY_SIZE: i64 = ATTR_DRIVER_SPECIFIC + 1;
pub(super) const ATTR_CHUNK_SIZE: i64 = ATTR_DRIVER_SPECIFIC + 2;

/// PHP_PDO_PGSQL_CONNECTION_FAILURE_SQLSTATE
const CONNECTION_FAILURE_SQLSTATE: &str = "08006";

/// `_pdo_pgsql_trim_message`
fn trim_message(message: &[u8]) -> Vec<u8> {
    let eol = |i: usize| matches!(message[i], b'\r' | b'\n');
    let Some(mut i) = message.len().checked_sub(1) else {
        return Vec::new();
    };
    if i > 1 && eol(i - 1) && message[i] == b'.' {
        i -= 1;
    }
    while i > 0 && eol(i) {
        i -= 1;
    }
    message[..=i].to_vec()
}

/// `pdo_pgsql_db_handle` with its `pdo_pgsql_error_info`. (`pgoid`, which
/// nothing reads, is left out.)
pub(crate) struct Handle {
    pub(super) server: Conn,
    errcode: Cell<c_int>,
    errmsg: RefCell<Option<Vec<u8>>>,
    pub(super) stmt_counter: Cell<u32>,
    emulate_prepares: Cell<bool>,
    disable_prepares: Cell<bool>,
    default_fetching_laziness: Cell<bool>,
    default_chunk_size: Cell<i64>,
    pub(super) running_stmt: RefCell<Weak<PdoPgsqlStmt>>,
    lob_streams: RefCell<Vec<Weak<ResourceData>>>,
    /// The statements of a persistent connection the server still has.
    pub(super) prepared_stmts: Option<RefCell<Vec<String>>>,
    notice_callback: RefCell<Option<Value>>,
}

impl Handle {
    /// `_pdo_pgsql_error` of a connection that is set up; the SQLSTATE goes
    /// to `stmt`, or else to `dbh`.
    pub(super) fn error(
        &self,
        dbh: &Dbh,
        stmt: Option<&Stmt>,
        errcode: c_int,
        sqlstate: Option<&str>,
        msg: Option<&[u8]>,
    ) {
        self.errcode.set(errcode);
        let msg = match msg {
            Some(m) => m.to_vec(),
            None => trim_message(&self.server.error_message()),
        };
        *self.errmsg.borrow_mut() = Some(msg);
        let state = sqlstate
            .filter(|s| rhp_values::text::bytes(s).len() < 6)
            .unwrap_or("HY000");
        match stmt {
            Some(s) => s.set_error(state),
            None => dbh.set_error(state),
        }
    }

    /// `pdo_pgsql_error(dbh, status, pdo_pgsql_sqlstate(res))`
    fn result_error(&self, dbh: &Dbh, errcode: c_int, res: &Res) {
        self.error(dbh, None, errcode, res.sqlstate().as_deref(), None);
    }

    /// `_pdo_pgsql_notice` for the notices of the calls before. An
    /// exception waits until the method returns, and keeps the callback from
    /// running, as in php.
    pub(super) fn notices(&self, cx: &mut Cx) {
        while let Some(message) = self.server.next_notice() {
            let callback = self.notice_callback.borrow().clone();
            let Some(callback) = callback.filter(|_| !cx.exception()) else {
                continue;
            };
            if let Err(t) = cx.host.call_callable(&callback, &[Value::str(message)]) {
                cx.pending = Some(t);
            }
        }
    }

    pub(super) fn exec(&self, cx: &mut Cx, query: &[u8]) -> Res {
        let res = self.server.exec(query);
        self.notices(cx);
        res
    }

    /// `pgsql_handle_in_transaction`
    pub(super) fn in_trans(&self) -> bool {
        self.server.transaction_status() > sys::PQTRANS_IDLE
    }

    /// `pdo_pgsql_close_lob_streams`
    pub(super) fn close_lob_streams(&self, cx: &mut Cx) {
        let streams = std::mem::take(&mut *self.lob_streams.borrow_mut());
        for res in streams.iter().rev().filter_map(Weak::upgrade) {
            let res = Value::Resource(res);
            if cx.host.stream_is_open(&res) {
                cx.host.stream_close(&res);
            }
        }
    }

    /// `pdo_pgsql_transaction_cmd`
    fn transaction_cmd(&self, cx: &mut Cx, dbh: &Dbh, cmd: &[u8]) -> bool {
        let res = self.exec(cx, cmd);
        let status = res.status();
        if status != sys::PGRES_COMMAND_OK {
            self.result_error(dbh, status, &res);
            return false;
        }
        true
    }

    /// `pdo_pgsql_create_lob_stream`
    pub(super) fn create_lob_stream(
        self: &Rc<Self>,
        cx: &mut Cx,
        dbh: Value,
        lfd: c_int,
        oid: Oid,
    ) -> Option<Value> {
        let ops = LobStream {
            h: self.clone(),
            dbh,
            lfd,
            oid,
        };
        let stream = OpsStream::new(Box::new(ops), b"r+b", Vec::new());
        let res = cx.host.stream_from_ops(stream)?;
        if let Value::Resource(r) = &res {
            let mut streams = self.lob_streams.borrow_mut();
            streams.retain(|s| s.strong_count() > 0);
            streams.push(Rc::downgrade(r));
        }
        Some(res)
    }
}

/// `struct pdo_pgsql_lob_self` with pdo_pgsql_lob_stream_ops.
struct LobStream {
    h: Rc<Handle>,
    /// The PDO object, which its streams keep alive.
    dbh: Value,
    lfd: c_int,
    oid: Oid,
}

pub(super) const LOB_STREAM_LABEL: &str = "pdo_pgsql lob stream";

impl StreamOps for LobStream {
    fn label(&self) -> &'static str {
        LOB_STREAM_LABEL
    }

    fn read(&mut self, buf: &mut [u8], _eof: &mut bool, _diags: &mut Vec<(i64, String)>) -> isize {
        let conn = self.h.server.ptr();
        let n = unsafe { sys::lo_read(conn, self.lfd, buf.as_mut_ptr().cast(), buf.len()) };
        // (never more than was asked for, whatever the server sends)
        (n as isize).min(buf.len() as isize)
    }

    fn write(&mut self, data: &[u8]) -> isize {
        let conn = self.h.server.ptr();
        let n = unsafe { sys::lo_write(conn, self.lfd, data.as_ptr().cast(), data.len()) };
        (n as isize).min(data.len() as isize)
    }

    fn can_seek(&self) -> bool {
        true
    }

    fn seek(&mut self, offset: i64, whence: i32, newoffs: &mut i64) -> i32 {
        *newoffs = unsafe { sys::lo_lseek64(self.h.server.ptr(), self.lfd, offset, whence) };
        if *newoffs >= 0 {
            0
        } else {
            -1
        }
    }

    fn close(&mut self, _host: &mut dyn Host) -> Result<bool, Thrown> {
        unsafe { sys::lo_close(self.h.server.ptr(), self.lfd) };
        self.dbh = Value::Null;
        Ok(true)
    }

    fn close_runs_code(&self) -> bool {
        true
    }

    /// The object's OID, which binding the stream as a parameter needs.
    fn error(&self) -> Option<i64> {
        Some(self.oid.into())
    }
}

/// The connection of `dbh`, when its driver is pdo_pgsql.
pub(super) fn handle_of(dbh: &Dbh) -> Option<Rc<Handle>> {
    let drv: Rc<dyn std::any::Any> = dbh.driver()?.into_any();
    drv.downcast().ok()
}

/// `pdo_pgsql_check_chunk_size`
fn check_chunk_size(size: i64) -> Result<(), Thrown> {
    if !(0..=i64::from(i32::MAX)).contains(&size) {
        let msg = format!(
            "Pdo\\Pgsql::ATTR_CHUNK_SIZE must be between 0 and {}",
            i32::MAX
        );
        return Err(Thrown::error("ValueError", msg));
    }
    Ok(())
}

impl Handle {
    /// `pgsql_handle_preparer` after the statement's data is set.
    fn preparer(
        &self,
        cx: &mut Cx,
        dbh: &Dbh,
        sql: &[u8],
        stmt: &Stmt,
        s: &PdoPgsqlStmt,
        options: Option<&PhpArray>,
    ) -> Result<bool, Thrown> {
        let option = |attr| options.and_then(|o| o.get(&ArrayKey::Int(attr))).map(deref);
        let scrollable = attr_lval(options, ATTR_CURSOR, CURSOR_FWDONLY) == CURSOR_SCROLL;

        let prefetch = option(ATTR_PREFETCH);
        let prefetch_given = prefetch.is_some();
        let mut unbuffered = self.default_fetching_laziness.get();
        if let Some(v) = &prefetch {
            match get_long_param(cx, v) {
                Ok(n) => unbuffered = n == 0,
                Err(t) => cx.set_exception(t)?,
            }
        }

        let chunk = option(ATTR_CHUNK_SIZE);
        let mut chunk_size = match &chunk {
            Some(v) => get_long_param(cx, v)?,
            // the statement's own prefetch replaces an inherited chunk size
            None if prefetch_given => 0,
            None => self.default_chunk_size.get(),
        };
        check_chunk_size(chunk_size)?;
        if chunk_size >= 1 && scrollable {
            if chunk.is_some() {
                return Err(Thrown::error(
                    "ValueError",
                    "Pdo\\Pgsql::ATTR_CHUNK_SIZE cannot be combined with \
                     PDO::ATTR_CURSOR set to PDO::CURSOR_SCROLL",
                ));
            }
            chunk_size = 0;
        }
        s.chunk_size.set(chunk_size);
        s.is_unbuffered
            .set((unbuffered || chunk_size >= 1) && !scrollable);

        let next = || {
            let n = self.stmt_counter.get().wrapping_add(1);
            self.stmt_counter.set(n);
            n
        };
        let (emulate, execute_only) = if scrollable {
            *s.cursor_name.borrow_mut() = Some(format!("pdo_crsr_{:08x}", next()));
            (true, false)
        } else {
            let on = |attr, default: &Cell<bool>| {
                attr_lval(options, attr, i64::from(default.get())) == 1
            };
            (
                on(ATTR_EMULATE_PREPARES, &self.emulate_prepares),
                on(ATTR_DISABLE_PREPARES, &self.disable_prepares),
            )
        };
        if emulate {
            stmt.supports_placeholders.set(PLACEHOLDER_NONE);
        } else {
            stmt.supports_placeholders.set(PLACEHOLDER_NAMED);
            stmt.named_rewrite.set(true);
        }

        *s.query.borrow_mut() = match parse_params(cx, stmt, sql)? {
            Parsed::Failed => {
                // couldn't grok it
                dbh.set_error(&stmt.error_code.borrow());
                return Ok(false);
            }
            // query was re-written
            Parsed::Rewritten(nsql) => nsql,
            Parsed::Same => sql.to_vec(),
        };
        if !emulate && !execute_only {
            // prepared query: set the query name and defer the actual
            // prepare until the first execute call
            *s.stmt_name.borrow_mut() = Some(format!("pdo_stmt_{:08x}", next()));
        }
        Ok(true)
    }
}

impl DbhDriver for Handle {
    /// `pgsql_handle_preparer`
    fn prepare(
        &self,
        cx: &mut Cx,
        dbh: &Dbh,
        sql: &[u8],
        stmt: &Stmt,
        options: Option<&PhpArray>,
    ) -> bool {
        let Some(h) = handle_of(dbh) else {
            return false;
        };
        let s = PdoPgsqlStmt::new(h);
        *stmt.driver.borrow_mut() = Some(s.clone());
        match self.preparer(cx, dbh, sql, stmt, &s, options) {
            Ok(ok) => ok,
            Err(t) => {
                if let Err(t) = cx.set_exception(t) {
                    cx.pending = Some(t);
                }
                false
            }
        }
    }

    /// `pgsql_handle_doer`
    fn exec(&self, cx: &mut Cx, dbh: &Dbh, sql: &[u8]) -> i64 {
        let in_trans = self.in_trans();
        let res = Handle::exec(self, cx, sql);
        if res.is_null() {
            // fatal error
            self.error(dbh, None, sys::PGRES_FATAL_ERROR, None, None);
            return -1;
        }
        let status = res.status();
        let ret = match status {
            sys::PGRES_COMMAND_OK => res.cmd_tuples(),
            sys::PGRES_TUPLES_OK => 0,
            _ => {
                self.result_error(dbh, status, &res);
                return -1;
            }
        };
        drop(res);
        if in_trans && !self.in_trans() {
            self.close_lob_streams(cx);
        }
        ret
    }

    /// `pgsql_handle_quoter`
    fn quote(
        &self,
        _cx: &mut Cx,
        _dbh: &Dbh,
        unquoted: &[u8],
        paramtype: i64,
    ) -> Result<Option<Vec<u8>>, Thrown> {
        let escaped = if paramtype == PARAM_LOB {
            Conn::escape_bytea(Some(&self.server), unquoted)
        } else {
            let (escaped, failed) = Conn::escape_string(Some(&self.server), unquoted);
            (!failed).then_some(escaped)
        };
        Ok(escaped.map(|e| [b"'", &e[..], b"'"].concat()))
    }

    /// `pgsql_handle_begin`
    fn begin(&self, cx: &mut Cx, dbh: &Dbh) -> bool {
        self.transaction_cmd(cx, dbh, b"BEGIN")
    }

    /// `pgsql_handle_commit`
    fn commit(&self, cx: &mut Cx, dbh: &Dbh) -> bool {
        let ret = self.transaction_cmd(cx, dbh, b"COMMIT");
        // When deferred constraints are used the commit could fail, and a
        // ROLLBACK implicitly ran. See bug #67462
        if ret {
            self.close_lob_streams(cx);
        } else {
            dbh.in_txn.set(self.in_trans());
        }
        ret
    }

    /// `pgsql_handle_rollback`
    fn rollback(&self, cx: &mut Cx, dbh: &Dbh) -> bool {
        let ret = self.transaction_cmd(cx, dbh, b"ROLLBACK");
        if ret {
            self.close_lob_streams(cx);
        }
        ret
    }

    /// `pdo_pgsql_set_attr`
    fn set_attribute(&self, cx: &mut Cx, _dbh: &Dbh, attr: i64, v: &Value) -> Result<bool, Thrown> {
        match attr {
            ATTR_EMULATE_PREPARES => self.emulate_prepares.set(get_bool_param(cx, v)?),
            ATTR_DISABLE_PREPARES => self.disable_prepares.set(get_bool_param(cx, v)?),
            ATTR_PREFETCH => {
                self.default_fetching_laziness.set(!get_bool_param(cx, v)?);
                self.default_chunk_size.set(0);
            }
            ATTR_CHUNK_SIZE => {
                let lval = get_long_param(cx, v)?;
                check_chunk_size(lval)?;
                self.default_chunk_size.set(lval);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// `pdo_pgsql_last_insert_id`
    fn last_id(&self, dbh: &Dbh, name: Option<&[u8]>) -> Option<Vec<u8>> {
        let res = match name {
            None => self.server.exec(b"SELECT LASTVAL()"),
            Some(name) => {
                let mut p = crate::ext::pgsql::libpq::Params::default();
                p.push(Some(name), 0, 0);
                self.server.exec_params(b"SELECT CURRVAL($1)", &p.untyped())
            }
        };
        let status = res.status();
        if status == sys::PGRES_TUPLES_OK {
            return Some(res.value(0, 0).to_vec());
        }
        self.result_error(dbh, status, &res);
        None
    }

    /// `pdo_pgsql_fetch_error_func`
    fn fetch_err(&self, _dbh: &Dbh, _stmt: Option<&Stmt>, info: &mut PhpArray) {
        // Add null to respect expected info array structure
        info.push(match self.errcode.get() {
            0 => Value::Null,
            n => Value::Int(n.into()),
        });
        if let Some(m) = &*self.errmsg.borrow() {
            info.push(Value::str(m.as_slice()));
        }
    }

    /// `pdo_pgsql_get_attribute`
    fn get_attribute(&self, _cx: &mut Cx, _dbh: &Dbh, attr: i64) -> (i32, Value) {
        let param = |name: &str| {
            self.server
                .parameter_status(name.as_bytes())
                .unwrap_or_default()
        };
        let v = match attr {
            ATTR_EMULATE_PREPARES => Value::Bool(self.emulate_prepares.get()),
            ATTR_DISABLE_PREPARES => Value::Bool(self.disable_prepares.get()),
            ATTR_CHUNK_SIZE => Value::Int(self.default_chunk_size.get()),
            ATTR_CLIENT_VERSION => Value::str(sys::version_string(unsafe { sys::PQlibVersion() })),
            ATTR_SERVER_VERSION => Value::str(param("server_version")),
            ATTR_CONNECTION_STATUS => Value::str(match self.server.status() {
                sys::CONNECTION_STARTED => "Waiting for connection to be made.",
                sys::CONNECTION_MADE | sys::CONNECTION_OK => "Connection OK; waiting to send.",
                sys::CONNECTION_AWAITING_RESPONSE => "Waiting for a response from the server.",
                sys::CONNECTION_AUTH_OK => {
                    "Received authentication; waiting for backend start-up to finish."
                }
                sys::CONNECTION_SSL_STARTUP => "Negotiating SSL encryption.",
                sys::CONNECTION_SETENV => "Negotiating environment-driven parameter settings.",
                sys::CONNECTION_CONSUME => "Flushing send queue/consuming extra data.",
                _ => "Bad connection.",
            }),
            ATTR_SERVER_INFO => {
                let mut info = Vec::new();
                let pid = unsafe { sys::PQbackendPID(self.server.ptr()) };
                info.extend_from_slice(format!("PID: {pid}").as_bytes());
                for (label, name) in [
                    ("; Client Encoding: ", "client_encoding"),
                    ("; Is Superuser: ", "is_superuser"),
                    ("; Session Authorization: ", "session_authorization"),
                    ("; Date Style: ", "DateStyle"),
                ] {
                    info.extend_from_slice(label.as_bytes());
                    info.extend_from_slice(&param(name));
                }
                Value::str(info)
            }
            _ => return (0, Value::Null),
        };
        (1, v)
    }

    /// `pdo_pgsql_check_liveness`
    fn check_liveness(&self, _cx: &mut Cx) -> bool {
        if !self.server.consume_input() || self.server.status() == sys::CONNECTION_BAD {
            self.server.reset();
        }
        self.server.status() == sys::CONNECTION_OK
    }

    /// `pdo_pgsql_request_shutdown`
    fn persistent_shutdown(&self, cx: &mut Cx) {
        if !self.server.ptr().is_null() {
            if let Some(stmts) = &self.prepared_stmts {
                for name in std::mem::take(&mut *stmts.borrow_mut()) {
                    self.server.close_prepared(name.as_bytes());
                }
            }
            let res = self.exec(
                cx,
                b"CLOSE ALL; SET SESSION AUTHORIZATION DEFAULT; RESET ALL; UNLISTEN *; \
                  SELECT pg_advisory_unlock_all(); DISCARD TEMP; DISCARD SEQUENCES",
            );
            if res.status() != sys::PGRES_COMMAND_OK && self.server.status() == sys::CONNECTION_OK {
                self.server.reset();
            }
        }
        drop(self.notice_callback.take());
    }

    /// `pgsql_handle_in_transaction`
    fn in_transaction(&self, _dbh: &Dbh) -> bool {
        self.in_trans()
    }

    /// `pgsql_handle_closer`
    fn close(&self, cx: &mut Cx) {
        self.close_lob_streams(cx);
        drop(self.notice_callback.take());
        self.server.finish();
        self.errmsg.take();
    }

    fn scanner(&self) -> Scan {
        pdo_pgsql_scanner
    }

    fn gc_values(&self, out: &mut Vec<Value>) {
        out.extend(self.notice_callback.borrow().clone());
    }

    fn into_any(self: Rc<Self>) -> Rc<dyn std::any::Any> {
        self
    }
}

/// `_pdo_pgsql_escape_credentials`
fn escape_credentials(s: &[u8]) -> Vec<u8> {
    // (The mask's length counts its NUL.)
    let mut out = Vec::with_capacity(s.len());
    for &c in s {
        if matches!(c, b'\\' | b'\'') {
            out.push(b'\\');
        }
        out.push(c);
    }
    out
}

/// `pdo_pgsql_handle_factory`
pub(crate) fn handle_factory(
    cx: &mut Cx,
    dbh: &Dbh,
    options: Option<&PhpArray>,
) -> Result<Option<Rc<dyn DbhDriver>>, Thrown> {
    if let Err(e) = sys::open() {
        return Err(cx
            .host
            .fatal_error(format!("{}(): {e}", cx.fname).as_bytes()));
    }
    dbh.skip_param_evt
        .set(1 << PARAM_EVT_EXEC_POST | 1 << PARAM_EVT_FETCH_PRE | 1 << PARAM_EVT_FETCH_POST);

    // PostgreSQL wants params in the connect string to be separated by
    // spaces, if the PDO standard semicolons are used, we convert them to
    // spaces
    for b in dbh.data_source.borrow_mut().iter_mut() {
        if *b == b';' {
            *b = b' ';
        }
    }
    let connect_timeout = attr_lval(options, ATTR_TIMEOUT, 30);
    let mut conn_str = dbh.data_source.borrow().clone();
    let has = |name: &[u8]| memchr::memmem::find(c_string(&conn_str).as_bytes(), name).is_some();
    // escape username and password, if provided
    let credential = |name: &str, value: &RefCell<Option<Vec<u8>>>| {
        let value = value.borrow();
        let value = value.as_ref().filter(|_| !has(name.as_bytes()))?;
        Some(escape_credentials(c_string(value).as_bytes()))
    };
    let user = credential("user=", &dbh.username);
    let pass = credential("password=", &dbh.password);
    conn_str.extend_from_slice(format!(" connect_timeout={connect_timeout}").as_bytes());
    // support both full connection string & connection string + login and/or
    // password
    for (name, value) in [("user", user), ("password", pass)] {
        if let Some(value) = value {
            conn_str.extend_from_slice(format!(" {name}='").as_bytes());
            conn_str.extend_from_slice(&value);
            conn_str.push(b'\'');
        }
    }

    let server = Conn::connect(&conn_str);
    if server.status() != sys::CONNECTION_OK {
        let msg = trim_message(&server.error_message());
        dbh.set_error(CONNECTION_FAILURE_SQLSTATE);
        return Err(throw_exception(
            cx.host,
            sys::PGRES_FATAL_ERROR.into(),
            msg,
            CONNECTION_FAILURE_SQLSTATE,
        ));
    }
    server.queue_notices();
    dbh.alloc_own_columns.set(true);
    Ok(Some(Rc::new(Handle {
        server,
        errcode: Cell::new(0),
        errmsg: RefCell::new(None),
        stmt_counter: Cell::new(0),
        emulate_prepares: Cell::new(false),
        disable_prepares: Cell::new(false),
        default_fetching_laziness: Cell::new(false),
        default_chunk_size: Cell::new(0),
        running_stmt: RefCell::new(Weak::new()),
        lob_streams: RefCell::default(),
        prepared_stmts: dbh.is_persistent.get().then(RefCell::default),
        notice_callback: RefCell::new(None),
    })))
}

// --- the methods -------------------------------------------------------------

fn text(a: &[Value], i: usize) -> Vec<u8> {
    a.get(i)
        .map_or_else(Vec::new, |v| conv::to_string_bytes(&deref(v)))
}

/// The COPY statement of the four methods. `a` starts with the separator.
fn copy_query(table: &[u8], a: &[Value], from: bool) -> Vec<u8> {
    let delim = text(a, 0).first().copied().unwrap_or(b'\t');
    let null_as = match text(a, 1) {
        s if a.len() < 2 || s.is_empty() => b"\\\\N".to_vec(),
        s => s,
    };
    let c = |s: &[u8]| c_string(s).into_bytes();
    let mut q = [b"COPY ", &c(table)[..]].concat();
    if !matches!(a.get(2).map(deref), None | Some(Value::Null)) {
        q.extend_from_slice(b" (");
        q.extend_from_slice(&c(&text(a, 2)));
        q.push(b')');
    }
    q.extend_from_slice(if from { b" FROM STDIN" } else { b" TO STDIN" });
    // (A NUL ends the query for libpq: spprintf's %c writes it.)
    q.extend_from_slice(b" WITH DELIMITER E'");
    q.push(delim);
    q.extend_from_slice(b"' NULL AS E'");
    q.extend_from_slice(&c(&null_as));
    q.push(b'\'');
    q
}

/// A method's call: the connection it is for.
struct Call<'a> {
    dbh: &'a Dbh,
    h: &'a Rc<Handle>,
}

impl Call<'_> {
    /// `pdo_pgsql_error…; PDO_HANDLE_DBH_ERR(); RETURN_FALSE`
    fn fail(
        &self,
        cx: &mut Cx,
        sqlstate: Option<&str>,
        msg: Option<&str>,
    ) -> Result<Value, Thrown> {
        self.h.error(
            self.dbh,
            None,
            sys::PGRES_FATAL_ERROR,
            sqlstate,
            msg.map(str::as_bytes),
        );
        handle_dbh_err(cx, self.dbh)?;
        Ok(Value::Bool(false))
    }

    /// Starts a COPY; `Err` is what the method returns when it did not.
    fn start_copy(
        &self,
        cx: &mut Cx,
        query: &[u8],
        wanted: c_int,
    ) -> Result<(), Result<Value, Thrown>> {
        self.h.server.drain();
        let res = self.h.exec(cx, query);
        if !res.is_null() && res.status() == wanted {
            return Ok(());
        }
        let state = res.sqlstate();
        drop(res);
        Err(self.fail(cx, state.as_deref(), None))
    }

    /// The end of a COPY FROM.
    fn end_copy(&self, cx: &mut Cx) -> Result<Value, Thrown> {
        if self.h.server.put_copy_end(None) != 1 {
            return self.fail(cx, None, None);
        }
        let mut ok = true;
        while let Some(res) = self.h.server.get_result() {
            if res.status() != sys::PGRES_COMMAND_OK {
                self.h.result_error(self.dbh, sys::PGRES_FATAL_ERROR, &res);
                ok = false;
            }
            // (A server that stays in a COPY; php loops for ever.)
            if Res::is_copy(res.status()) {
                break;
            }
        }
        self.h.notices(cx);
        handle_dbh_err(cx, self.dbh)?;
        Ok(Value::Bool(ok))
    }

    /// `_pdo_pgsql_send_copy_data`
    fn send_copy_data(&self, cx: &mut Cx, line: &Value) -> Result<bool, Thrown> {
        let mut query = crate::zend::zpp::zval_get_string(cx.host, &deref(line))?;
        if !query.is_empty() && !query.ends_with(b"\n") {
            query.push(b'\n');
        }
        Ok(self.h.server.put_copy_data(&query) == 1)
    }

    fn copy_from_array(&self, cx: &mut Cx, a: &[Value]) -> Result<Value, Thrown> {
        let query = copy_query(&text(a, 0), a.get(2..).unwrap_or_default(), true);
        if let Err(r) = self.start_copy(cx, &query, sys::PGRES_COPY_IN) {
            return r;
        }
        let mut sent = true;
        match deref(&a[1]) {
            Value::Array(rows) => {
                for row in rows.values() {
                    sent = self.send_copy_data(cx, row)?;
                    if !sent {
                        break;
                    }
                }
            }
            rows => {
                let it = Rows::new(cx.host, &rows)?;
                it.rewind(cx.host)?;
                loop {
                    match it.next(cx.host) {
                        Ok(Some(row)) => sent = self.send_copy_data(cx, &row)?,
                        Ok(None) => break,
                        // It ends the rows, not the COPY.
                        Err(t) => {
                            cx.set_exception(t)?;
                            break;
                        }
                    }
                    if !sent {
                        break;
                    }
                }
                if let Err(t) = it.free(cx.host) {
                    cx.set_exception(t)?;
                }
            }
        }
        if !sent {
            return self.fail(cx, None, None);
        }
        self.end_copy(cx)
    }

    fn open(&self, cx: &mut Cx, file: &[u8], mode: &[u8]) -> Result<Option<Value>, Thrown> {
        if file.is_empty() {
            return Err(Thrown::error("ValueError", "Path must not be empty"));
        }
        let fname = cx.fname.clone();
        let r =
            crate::ext::zlib::gz_stream::open_quietly(cx.host, &fname, file, mode, &Value::Null)?;
        crate::flush_stream_diags(cx.host, &fname)?;
        Ok(r)
    }

    fn copy_from_file(&self, cx: &mut Cx, a: &[Value]) -> Result<Value, Thrown> {
        let Some(stream) = self.open(cx, &text(a, 1), b"rb")? else {
            return self.fail(cx, None, Some("Unable to open the file"));
        };
        let query = copy_query(&text(a, 0), a.get(2..).unwrap_or_default(), true);
        if let Err(r) = self.start_copy(cx, &query, sys::PGRES_COPY_IN) {
            cx.host.stream_close(&stream);
            return r;
        }
        while let Some(line) = cx.host.stream_gets(&stream) {
            if self.h.server.put_copy_data(&line) != 1 {
                let r = self.fail(cx, None, None);
                cx.host.stream_close(&stream);
                return r;
            }
        }
        cx.host.stream_close(&stream);
        self.end_copy(cx)
    }

    fn copy_to_file(&self, cx: &mut Cx, a: &[Value]) -> Result<Value, Thrown> {
        let Some(stream) = self.open(cx, &text(a, 1), b"wb")? else {
            return self.fail(cx, None, Some("Unable to open the file for writing"));
        };
        let query = copy_query(&text(a, 0), a.get(2..).unwrap_or_default(), false);
        if let Err(r) = self.start_copy(cx, &query, sys::PGRES_COPY_OUT) {
            cx.host.stream_close(&stream);
            return r;
        }
        loop {
            let msg = match self.h.server.get_copy_data() {
                Ok(csv) if cx.host.stream_write(&stream, &csv) == Some(csv.len()) => continue,
                Ok(_) => Some("Unable to write to file"),
                Err(-1) => break, // done
                Err(_) => None,
            };
            cx.host.stream_close(&stream);
            return self.fail(cx, None, msg);
        }
        cx.host.stream_close(&stream);
        self.h.server.drain();
        self.h.notices(cx);
        Ok(Value::Bool(true))
    }

    fn copy_to_array(&self, cx: &mut Cx, a: &[Value]) -> Result<Value, Thrown> {
        let query = copy_query(&text(a, 0), a.get(1..).unwrap_or_default(), false);
        if let Err(r) = self.start_copy(cx, &query, sys::PGRES_COPY_OUT) {
            return r;
        }
        let mut rows = PhpArray::new();
        loop {
            match self.h.server.get_copy_data() {
                Ok(csv) => rows.push(Value::str(csv)),
                Err(-1) => break, // copy done
                Err(_) => return self.fail(cx, None, None),
            };
        }
        self.h.server.drain();
        self.h.notices(cx);
        Ok(Value::Array(rows))
    }

    fn lob_open(&self, cx: &mut Cx, this: &Value, a: &[Value]) -> Result<Value, Thrown> {
        let oid = strtoul(&text(a, 0));
        let mode = c_string(&text(a, 1));
        let mode = if mode.as_bytes().iter().any(|b| matches!(b, b'+' | b'w')) {
            sys::INV_READ | sys::INV_WRITE
        } else {
            sys::INV_READ
        };
        let lfd = unsafe { sys::lo_open(self.h.server.ptr(), oid, mode) };
        if lfd < 0 {
            return self.fail(cx, None, None);
        }
        let stream = self.h.create_lob_stream(cx, this.clone(), lfd, oid);
        Ok(stream.unwrap_or(Value::Bool(false)))
    }

    /// `pgsqlGetNotify_internal`
    fn get_notify(&self, cx: &mut Cx, a: &[Value]) -> Result<Value, Thrown> {
        let long = |i| a.get(i).map_or(0, |v| conv::to_int(&deref(v)));
        let (mut result_type, mut ms_timeout) = (long(0), long(1));
        if result_type == FETCH_USE_DEFAULT {
            result_type = self.dbh.default_fetch_type.get();
        }
        if !matches!(result_type, FETCH_BOTH | FETCH_ASSOC | FETCH_NUM) {
            return Err(cx.value_error(
                1,
                "fetchMode",
                "must be one of PDO::FETCH_BOTH, PDO::FETCH_ASSOC, or PDO::FETCH_NUM",
            ));
        }
        if ms_timeout < 0 {
            let msg = "must be greater than or equal to 0";
            return Err(cx.value_error(2, "timeoutMilliseconds", msg));
        }
        if ms_timeout > i32::MAX.into() {
            cx.warn(format!("Timeout was shrunk to {}", i32::MAX))?;
            ms_timeout = i32::MAX.into();
        }
        let server = &self.h.server;
        if !server.consume_input() {
            return self.fail(cx, None, None);
        }
        let mut notify = server.notifies();
        if ms_timeout != 0 && notify.is_none() {
            let mut fd = libc::pollfd {
                fd: unsafe { sys::PQsocket(server.ptr()) },
                events: libc::POLLIN | libc::POLLERR | libc::POLLHUP,
                revents: 0,
            };
            unsafe { libc::poll(&mut fd, 1, ms_timeout as c_int) };
            if !server.consume_input() {
                return self.fail(cx, None, None);
            }
            notify = server.notifies();
        }
        self.h.notices(cx);
        let Some((relname, pid, extra)) = notify else {
            return Ok(Value::Bool(false));
        };
        let mut out = PhpArray::new();
        if result_type != FETCH_ASSOC {
            out.push(Value::str(relname.as_slice()));
            out.push(Value::Int(pid.into()));
            if !extra.is_empty() {
                out.push(Value::str(extra.as_slice()));
            }
        }
        if result_type != FETCH_NUM {
            out.insert(ArrayKey::from_bytes(b"message"), Value::str(relname));
            out.insert(ArrayKey::from_bytes(b"pid"), Value::Int(pid.into()));
            if !extra.is_empty() {
                out.insert(ArrayKey::from_bytes(b"payload"), Value::str(extra));
            }
        }
        Ok(Value::Array(out))
    }
}

/// `(Oid)strtoul(s, &end, 10)`
pub(crate) fn strtoul(s: &[u8]) -> Oid {
    // (C's strtoul saturates at ULONG_MAX, and the cast keeps the low half.)
    unsafe { libc::strtoul(c_string(s).as_ptr(), std::ptr::null_mut(), 10) as Oid }
}

/// The methods of `Pdo\Pgsql`, and with other names of `PDO`. The arguments
/// have their types.
pub(super) fn method(cx: &mut Cx, name: &str, this: &Value, a: &[Value]) -> Result<Value, Thrown> {
    let dbh = construct_check(&*cx.host, this)?;
    let Some(h) = handle_of(&dbh) else {
        return Err(Thrown::type_error("not a pgsql connection"));
    };
    if !matches!(name, "getNotify" | "getPid" | "setNoticeCallback") {
        dbh.clear_err(cx)?;
    }
    let call = Call { dbh: &dbh, h: &h };
    match name {
        "escapeIdentifier" => match h.server.escape_quoted(&text(a, 0), true) {
            Some(s) => Ok(Value::str(s)),
            None => call.fail(cx, None, None).map(|_| Value::Null),
        },
        "copyFromArray" => call.copy_from_array(cx, a),
        "copyFromFile" => call.copy_from_file(cx, a),
        "copyToArray" => call.copy_to_array(cx, a),
        "copyToFile" => call.copy_to_file(cx, a),
        "lobCreate" => {
            let mode = sys::INV_READ | sys::INV_WRITE;
            match unsafe { sys::lo_creat(h.server.ptr(), mode) } {
                0 => call.fail(cx, None, None),
                oid => Ok(Value::str(oid.to_string())),
            }
        }
        "lobOpen" => call.lob_open(cx, this, a),
        "lobUnlink" => {
            if unsafe { sys::lo_unlink(h.server.ptr(), strtoul(&text(a, 0))) } == 1 {
                return Ok(Value::Bool(true));
            }
            call.fail(cx, None, None)
        }
        "getNotify" => call.get_notify(cx, a),
        "getPid" => Ok(Value::Int(
            unsafe { sys::PQbackendPID(h.server.ptr()) }.into(),
        )),
        _ => {
            // setNoticeCallback
            let callback = match deref(&a[0]) {
                Value::Null => None,
                cb => Some(crate::ext::pdo_sqlite::keep_callback(&*cx.host, cb)),
            };
            let old = h.notice_callback.replace(callback);
            cx.free(old)?;
            Ok(Value::Null)
        }
    }
}
