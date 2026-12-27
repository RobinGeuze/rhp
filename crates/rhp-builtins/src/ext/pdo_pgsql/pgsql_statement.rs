//! Port of pgsql_statement.c: the methods of a statement, which the server
//! prepared (`stmt_name`), which has a cursor there (`cursor_name`), or
//! which is sent with its values.

use std::cell::{Cell, RefCell};
use std::ffi::c_int;
use std::rc::{Rc, Weak};

use rhp_values::{ArrayKey, PhpArray, PhpStr, Value};

use super::pgsql_driver::{
    strtoul, Handle, ATTR_CHUNK_SIZE, ATTR_RESULT_MEMORY_SIZE, LOB_STREAM_LABEL,
};
use crate::ext::pdo::driver::*;
use crate::ext::pdo::stmt::{copy_to_mem, memory_stream, ActiveQuery, BoundParam, Column, PKey};
use crate::ext::pdo::{Cx, Stmt};
use crate::ext::pgsql::libpq::{unescape_bytea, Params, Res};
use crate::ext::pgsql::sys::{self, Oid};
use crate::Thrown;

// from postgresql/src/include/catalog/pg_type.h
const BOOLOID: Oid = 16;
const BYTEAOID: Oid = 17;
const INT8OID: Oid = 20;
const INT2OID: Oid = 21;
const INT4OID: Oid = 23;
const TEXTOID: Oid = 25;
const OIDOID: Oid = 26;
const FLOAT4OID: Oid = 700;
const FLOAT8OID: Oid = 701;
const VARCHAROID: Oid = 1043;
const DATEOID: Oid = 1082;
const TIMESTAMPOID: Oid = 1114;

/// The labels of the types whose name the server need not be asked for.
const LABELS: &[(Oid, &str)] = &[
    (BOOLOID, "bool"),
    (BYTEAOID, "bytea"),
    (INT8OID, "int8"),
    (INT2OID, "int2"),
    (INT4OID, "int4"),
    (FLOAT4OID, "float4"),
    (FLOAT8OID, "float8"),
    (TEXTOID, "text"),
    (VARCHAROID, "varchar"),
    (DATEOID, "date"),
    (TIMESTAMPOID, "timestamp"),
];

const FIN_CLOSE: u8 = 2;
const FIN_ABORT: u8 = 4;

/// `pgsql_result_status_ok`
fn status_ok(status: c_int) -> bool {
    matches!(
        status,
        sys::PGRES_COMMAND_OK
            | sys::PGRES_TUPLES_OK
            | sys::PGRES_SINGLE_TUPLE
            | sys::PGRES_TUPLES_CHUNK
    )
}

/// A parameter's value, format and type.
#[derive(Clone, Default)]
struct Param {
    value: Option<Vec<u8>>,
    format: c_int,
    ty: Oid,
}

/// `pdo_pgsql_stmt`
pub(super) struct PdoPgsqlStmt {
    me: Weak<PdoPgsqlStmt>,
    h: Rc<Handle>,
    result: RefCell<Option<Res>>,
    /// The type of each column.
    cols: RefCell<Vec<Oid>>,
    pub(super) cursor_name: RefCell<Option<String>>,
    pub(super) stmt_name: RefCell<Option<String>>,
    pub(super) query: RefCell<Vec<u8>>,
    params: RefCell<Vec<Param>>,
    current_row: Cell<i64>,
    is_prepared: Cell<bool>,
    pub(super) is_unbuffered: Cell<bool>,
    is_running_unbuffered: Cell<bool>,
    is_cursor_declared: Cell<bool>,
    pub(super) chunk_size: Cell<i64>,
}

impl PdoPgsqlStmt {
    pub(super) fn new(h: Rc<Handle>) -> Rc<PdoPgsqlStmt> {
        Rc::new_cyclic(|me| PdoPgsqlStmt {
            me: me.clone(),
            h,
            result: RefCell::new(None),
            cols: RefCell::default(),
            cursor_name: RefCell::new(None),
            stmt_name: RefCell::new(None),
            query: RefCell::default(),
            params: RefCell::default(),
            current_row: Cell::new(0),
            is_prepared: Cell::new(false),
            is_unbuffered: Cell::new(false),
            is_running_unbuffered: Cell::new(false),
            is_cursor_declared: Cell::new(false),
            chunk_size: Cell::new(0),
        })
    }

    /// `S->H->running_stmt == S`
    fn is_running(&self) -> bool {
        self.h.running_stmt.borrow().ptr_eq(&self.me)
    }

    /// `pdo_pgsql_error_stmt(stmt, status, pdo_pgsql_sqlstate(S->result))`
    fn result_error(&self, stmt: &Stmt, status: c_int) {
        let state = self.result.borrow().as_ref().and_then(Res::sqlstate);
        self.h
            .error(&stmt.dbh(), Some(stmt), status, state.as_deref(), None);
    }

    fn message(&self, stmt: &Stmt, state: &str, msg: &[u8]) {
        self.h
            .error(&stmt.dbh(), Some(stmt), 0, Some(state), Some(msg));
    }

    /// `pgsql_stmt_finish`
    fn finish(&self, cx: &mut Cx, mode: u8) {
        let server = &self.h.server;
        // a buffered query may have already drained this statement's stream
        if self.is_running_unbuffered.get()
            && self.is_running()
            && self.result.borrow().is_some()
            && mode & FIN_ABORT != 0
        {
            unsafe {
                let cancel = sys::PQgetCancel(server.ptr());
                let mut errbuf = [0; 256];
                sys::PQcancel(cancel, errbuf.as_mut_ptr(), 256);
                sys::PQfreeCancel(cancel);
            }
        }
        // free the resource
        self.result.take();
        if self.is_running_unbuffered.get() && self.is_running() {
            // https://postgresql.org/docs/current/libpq-async.html:
            // "PQsendQuery cannot be called again until PQgetResult has
            // returned NULL"
            // And as all single-row functions are connection-wise instead of
            // statement-wise, any new single-row query has to make sure no
            // preceding one is still running.
            while let Some(res) = server.get_result() {
                let status = res.status();
                drop(res);
                // PQgetResult() keeps handing out the same result while the
                // connection is copying: only these calls can end it
                let copies = |s| status == s || status == sys::PGRES_COPY_BOTH;
                if copies(sys::PGRES_COPY_IN) {
                    // fail a copy in, so that abandoning a statement cannot
                    // commit it; a replication stream only accepts a clean
                    // end
                    let error =
                        (status == sys::PGRES_COPY_IN).then_some(&b"COPY terminated by PDO"[..]);
                    if server.put_copy_end(error) < 0 {
                        break;
                    }
                }
                if copies(sys::PGRES_COPY_OUT) {
                    let end = loop {
                        if let Err(n) = server.get_copy_data() {
                            break n;
                        }
                    };
                    if end < -1 {
                        break;
                    }
                }
            }
            self.is_running_unbuffered.set(false);
        }
        if mode & FIN_CLOSE != 0 && self.is_prepared.get() {
            if let Some(name) = &*self.stmt_name.borrow() {
                let res = server.close_prepared(name.as_bytes());
                if res.status() == sys::PGRES_COMMAND_OK {
                    if let Some(stmts) = &self.h.prepared_stmts {
                        stmts.borrow_mut().retain(|s| s != name);
                    }
                }
                self.is_prepared.set(false);
            }
        }
        self.h.notices(cx);
    }

    /// The first `n` parameters, as many as are bound.
    fn params(&self, n: usize) -> Params {
        let mut out = Params::default();
        let params = self.params.borrow();
        for i in 0..n {
            match params.get(i) {
                Some(p) => out.push(p.value.as_deref(), p.format, p.ty),
                None => out.push(None, 0, 0),
            }
        }
        // (none for a query without placeholders)
        if params.is_empty() {
            return out.untyped();
        }
        out
    }

    /// Declares the cursor and looks at it.
    fn execute_cursor(&self, cx: &mut Cx, stmt: &Stmt, name: &str) -> bool {
        let server = &self.h.server;
        if self.is_cursor_declared.get() {
            let res = server.close_portal(name.as_bytes());
            if res.status() == sys::PGRES_COMMAND_OK {
                self.is_cursor_declared.set(false);
            }
        }
        let mut q = format!("DECLARE {name} SCROLL CURSOR WITH HOLD FOR ").into_bytes();
        q.extend_from_slice(&active_query(stmt));
        let res = self.h.exec(cx, &q);
        // check if declare failed
        let status = res.status();
        *self.result.borrow_mut() = Some(res);
        if status != sys::PGRES_COMMAND_OK && status != sys::PGRES_TUPLES_OK {
            self.result_error(stmt, status);
            return false;
        }
        // the cursor was declared correctly
        self.is_cursor_declared.set(true);
        // fetch to be able to get the number of tuples later, but don't
        // advance the cursor pointer
        let q = format!("FETCH FORWARD 0 FROM {name}");
        *self.result.borrow_mut() = Some(self.h.exec(cx, q.as_bytes()));
        true
    }

    /// Prepares the statement now that the parameters' types are known.
    fn prepare(&self, cx: &mut Cx, stmt: &Stmt, name: &str, nparams: usize) -> bool {
        let server = &self.h.server;
        let mut retried = false;
        loop {
            let types = self.params(nparams);
            let res = server.prepare(name.as_bytes(), &self.query.borrow(), &types);
            self.h.notices(cx);
            let status = res.status();
            if matches!(status, sys::PGRES_COMMAND_OK | sys::PGRES_TUPLES_OK) {
                // it worked
                self.is_prepared.set(true);
                if let Some(stmts) = &self.h.prepared_stmts {
                    let mut stmts = stmts.borrow_mut();
                    if !stmts.iter().any(|s| s == name) {
                        stmts.push(name.to_string());
                    }
                }
                return true;
            }
            let state = res.sqlstate();
            *self.result.borrow_mut() = Some(res);
            // 42P05 means that the prepared statement already existed. this
            // can happen if you use a connection pooling software line
            // pgpool which doesn't close the db-connection once php
            // disconnects. (The C retries for as long as the server says
            // so.)
            if state.as_deref() != Some("42P05") || retried {
                self.result_error(stmt, status);
                return false;
            }
            retried = true;
            server.close_prepared(name.as_bytes());
        }
    }
}

/// `stmt->active_query_string`
fn active_query(stmt: &Stmt) -> Vec<u8> {
    match &*stmt.active_query_string.borrow() {
        ActiveQuery::None => Vec::new(),
        ActiveQuery::Same => stmt.query_string.borrow().clone(),
        ActiveQuery::Sent(q) => q.clone(),
    }
}

impl StmtDriver for PdoPgsqlStmt {
    /// `pgsql_stmt_execute`
    fn execute(&self, cx: &mut Cx, stmt: &Stmt) -> bool {
        let server = &self.h.server;
        let in_trans = self.h.in_trans();
        let unbuffered = self.is_unbuffered.get();

        // in unbuffered mode, finish any running statement: libpq
        // explicitely prohibits this and returns a PGRES_FATAL_ERROR when
        // PQgetResult gets called for stmt 2 if DEALLOCATE was called for
        // stmt 1 inbetween
        if unbuffered {
            let running = self.h.running_stmt.take().upgrade();
            if let Some(running) = running {
                *self.h.running_stmt.borrow_mut() = running.me.clone();
                running.finish(cx, FIN_CLOSE);
                self.h.running_stmt.take();
            }
        }
        // ensure that we free any previous unfetched results
        self.finish(cx, 0);
        self.current_row.set(0);

        let nparams = stmt.bound_params.borrow().as_ref().map_or(0, |p| p.len());
        let cursor = self.cursor_name.borrow().clone();
        let name = self.stmt_name.borrow().clone();
        // what is sent, when the result is to be read row by row
        let mut dispatched = true;
        let mut result = None;
        if let Some(cursor) = cursor {
            if !self.execute_cursor(cx, stmt, &cursor) {
                return false;
            }
        } else if let Some(name) = name {
            // using a prepared statement
            if !self.is_prepared.get() && !self.prepare(cx, stmt, &name, nparams) {
                return false;
            }
            let params = self.params(nparams);
            if unbuffered {
                dispatched = server.send_query_prepared(name.as_bytes(), &params);
            } else {
                result = Some(server.exec_prepared(name.as_bytes(), &params));
            }
        } else if stmt.supports_placeholders.get() == PLACEHOLDER_NAMED {
            // execute query with parameters
            let params = self.params(nparams);
            let query = self.query.borrow();
            if unbuffered {
                dispatched = server.send_query_params(&query, &params);
            } else {
                result = Some(server.exec_params(&query, &params));
            }
        } else {
            // execute plain query (with embedded parameters)
            let query = active_query(stmt);
            if unbuffered {
                dispatched = server.send_query(&query);
            } else {
                result = Some(server.exec(&query));
            }
        }
        *self.h.running_stmt.borrow_mut() = self.me.clone();

        if unbuffered {
            if !dispatched {
                self.h.error(&stmt.dbh(), Some(stmt), 0, None, None);
                self.h.running_stmt.take();
                return false;
            }
            self.is_running_unbuffered.set(true);
            // no matter if they return 0: PQ then transparently fallbacks to
            // full result fetching
            let chunk = self.chunk_size.get();
            unsafe {
                if chunk >= 1 {
                    sys::PQsetChunkedRowsMode(server.ptr(), chunk as c_int);
                } else {
                    sys::PQsetSingleRowMode(server.ptr());
                }
            }
            // try a first fetch to at least have column names and so on
            result = server.get_result();
        }
        if result.is_some() || unbuffered {
            *self.result.borrow_mut() = result;
        }
        self.h.notices(cx);

        let (status, nfields) = match &*self.result.borrow() {
            Some(res) => (res.status(), res.nfields()),
            None => (sys::PGRES_FATAL_ERROR, 0),
        };
        if !status_ok(status) {
            self.result_error(stmt, status);
            return false;
        }
        stmt.column_count.set(nfields);
        self.cols.borrow_mut().resize(nfields as usize, 0);
        if let Some(res) = &*self.result.borrow() {
            stmt.row_count.set(if status == sys::PGRES_COMMAND_OK {
                res.cmd_tuples()
            } else {
                res.ntuples().into()
            });
        }
        if in_trans && !self.h.in_trans() {
            self.h.close_lob_streams(cx);
        }
        true
    }

    /// `pgsql_stmt_param_hook`
    fn param_hook(
        &self,
        cx: &mut Cx,
        stmt: &Stmt,
        param: &mut BoundParam,
        event: u32,
    ) -> Result<bool, Thrown> {
        let native = stmt.supports_placeholders.get() == PLACEHOLDER_NAMED;
        let ty = param_type(param.param_type);
        if !param.is_param {
            return Ok(true);
        }
        if !native {
            // We need to manually convert to a pg native boolean value
            if event == PARAM_EVT_NORMALIZE
                && ty == PARAM_BOOL
                && param.param_type & PARAM_INPUT_OUTPUT == 0
            {
                let v = rhp_values::conv::to_bool(&param.value());
                param.param_type = PARAM_STR;
                param.parameter = Value::str(if v { "t" } else { "f" });
            }
            return Ok(true);
        }
        let map = stmt.rewrite_map.borrow();
        match event {
            PARAM_EVT_NORMALIZE => {
                // decode name from $1, $2 into 0, 1 etc.
                let Some(name) = &param.name else {
                    return Ok(true);
                };
                if name.first() == Some(&b'$') {
                    param.paramno = crate::c_atol(&name[1..]);
                    return Ok(true);
                }
                // resolve parameter name to rewritten name
                let known = map.as_ref().and_then(|m| m.get(&PKey::Name(name.clone())));
                match known {
                    Some(n) => param.paramno = *n as i64 - 1,
                    None => {
                        self.message(stmt, "HY093", crate::ext::mysqlnd::structs::c_str(name));
                        return Ok(false);
                    }
                }
            }
            PARAM_EVT_ALLOC => {
                if let Some(map) = &*map {
                    if !map.contains_key(&PKey::Num(param.paramno)) {
                        self.message(stmt, "HY093", b"parameter was not defined");
                        return Ok(false);
                    }
                }
            }
            PARAM_EVT_EXEC_PRE => {
                let Some(len) = map.as_ref().map(|m| m.len()) else {
                    return Ok(true);
                };
                drop(map);
                let Some(i) = usize::try_from(param.paramno).ok().filter(|&i| i < len) else {
                    return Ok(true);
                };
                let mut out = Param::default();
                if !self.param_value(cx, stmt, param, ty, &mut out) {
                    return Ok(false);
                }
                let mut params = self.params.borrow_mut();
                if params.len() < len {
                    params.resize(len, Param::default());
                }
                params[i] = out;
            }
            _ => {}
        }
        Ok(true)
    }

    /// `pgsql_stmt_fetch`
    fn fetch(&self, cx: &mut Cx, stmt: &Stmt, ori: i64, offset: i64) -> bool {
        if let Some(cursor) = &*self.cursor_name.borrow() {
            let ori = match ori {
                FETCH_ORI_NEXT => "NEXT".to_string(),
                FETCH_ORI_PRIOR => "BACKWARD".to_string(),
                FETCH_ORI_FIRST => "FIRST".to_string(),
                FETCH_ORI_LAST => "LAST".to_string(),
                FETCH_ORI_ABS => format!("ABSOLUTE {offset}"),
                FETCH_ORI_REL => format!("RELATIVE {offset}"),
                _ => return false,
            };
            self.result.take();
            let res = self
                .h
                .exec(cx, format!("FETCH {ori} FROM {cursor}").as_bytes());
            let status = res.status();
            let rows = res.ntuples();
            *self.result.borrow_mut() = Some(res);
            if status != sys::PGRES_COMMAND_OK && status != sys::PGRES_TUPLES_OK {
                self.result_error(stmt, status);
                return false;
            }
            if rows == 0 {
                return false;
            }
            self.current_row.set(1);
            return true;
        }
        if self.is_running_unbuffered.get()
            && self.is_running()
            && self.current_row.get() >= stmt.row_count.get()
        {
            self.result.take();
            let res = self.h.server.get_result();
            self.h.notices(cx);
            let Some(res) = res else {
                self.is_running_unbuffered.set(false);
                stmt.row_count.set(0);
                self.current_row.set(0);
                return false;
            };
            let status = res.status();
            let rows = res.ntuples();
            *self.result.borrow_mut() = Some(res);
            if !status_ok(status) {
                self.result_error(stmt, status);
                return false;
            }
            stmt.row_count.set(rows.into());
            self.current_row.set(0);
            if rows == 0 {
                // libpq requires looping until getResult returns null
                self.finish(cx, 0);
            }
        }
        // another statement may have taken over and freed the result
        if self.result.borrow().is_some() && self.current_row.get() < stmt.row_count.get() {
            self.current_row.set(self.current_row.get() + 1);
            return true;
        }
        false
    }

    /// `pgsql_stmt_describe`
    fn describe(&self, _cx: &mut Cx, _stmt: &Stmt, col: i32) -> Option<Column> {
        let result = self.result.borrow();
        let res = result.as_ref()?;
        if let Some(ty) = self.cols.borrow_mut().get_mut(col as usize) {
            *ty = res.ftype(col);
        }
        Some(Column::new(
            PhpStr::from_slice(res.fname(col).unwrap_or_default()),
            res.fsize(col).into(),
            res.fmod(col).into(),
        ))
    }

    /// `pgsql_stmt_get_col`
    fn get_col(&self, cx: &mut Cx, stmt: &Stmt, col: i32, ty: Option<i64>) -> Value {
        let result = self.result.borrow();
        // (fetch() has counted this row)
        let row = (self.current_row.get() - 1) as c_int;
        let Some(res) = result.as_ref().filter(|r| !r.is_null_at(row, col)) else {
            return Value::Null;
        };
        let v = res.value(row, col);
        let column_type = self.cols.borrow().get(col as usize).copied().unwrap_or(0);
        match column_type {
            BOOLOID => Value::Bool(v.first() == Some(&b't')),
            INT2OID | INT4OID | INT8OID => Value::Int(crate::c_atol(v)),
            FLOAT4OID | FLOAT8OID => Value::Float(match v {
                // (strncmp of the value's length: "" is the first, too)
                v if b"Infinity".starts_with(v) => f64::INFINITY,
                v if b"-Infinity".starts_with(v) => f64::NEG_INFINITY,
                v if b"NaN".starts_with(v) => f64::NAN,
                v => rhp_values::conv::scan_number(v).map_or(0.0, |(n, _)| n.as_f64()),
            }),
            OIDOID => {
                let oid = strtoul(v);
                if ty != Some(PARAM_LOB) {
                    // Otherwise return OID as integer.
                    return Value::Int(oid.into());
                }
                // If column was bound as LOB, return a stream.
                drop(result);
                let loid = unsafe { sys::lo_open(self.h.server.ptr(), oid, sys::INV_READ) };
                let dbh = stmt.database_object.borrow().clone();
                match dbh.filter(|_| loid >= 0) {
                    Some(dbh) => self
                        .h
                        .create_lob_stream(cx, dbh, loid, oid)
                        .unwrap_or(Value::Null),
                    None => Value::Null,
                }
            }
            BYTEAOID => match unescape_bytea(v) {
                Some(s) => memory_stream(cx, &s),
                // PQunescapeBytea returned an error
                None => Value::Null,
            },
            _ => Value::str(v),
        }
    }

    fn has_attributes(&self) -> bool {
        true
    }

    fn sets_attributes(&self) -> bool {
        false
    }

    /// `pgsql_stmt_get_attr`
    fn get_attribute(&self, stmt: &Stmt, attr: i64) -> Result<(i32, Value), Thrown> {
        Ok(match attr {
            ATTR_RESULT_MEMORY_SIZE => {
                if stmt.executed.get() {
                    let result = self.result.borrow();
                    let size = result.as_ref().map_or(0, Res::memory_size);
                    return Ok((1, Value::Int(size as i64)));
                }
                let name = self.stmt_name.borrow();
                let msg = format!(
                    "statement '{}' has not been executed yet",
                    name.as_deref().unwrap_or("(null)")
                );
                self.message(stmt, "HY000", msg.as_bytes());
                (1, Value::Null)
            }
            ATTR_CHUNK_SIZE => (1, Value::Int(self.chunk_size.get())),
            _ => (0, Value::Null),
        })
    }

    /// `pgsql_stmt_get_column_meta`
    fn column_meta(&self, cx: &mut Cx, stmt: &Stmt, col: i64) -> Option<PhpArray> {
        let table = self.result.borrow().as_ref()?.ftable(col as c_int);
        if col >= stmt.column_count.get().into() {
            return None;
        }
        let ty = self.cols.borrow().get(col as usize).copied().unwrap_or(0);
        let mut out = PhpArray::new();
        let mut add = |k: &str, v| out.insert(ArrayKey::from_bytes(k.as_bytes()), v);
        add("pgsql:oid", Value::Int(ty.into()));
        add("pgsql:table_oid", Value::Int(table.into()));
        // The first field of a query of the catalogue.
        let mut ask = |q: String| {
            let res = self.h.exec(cx, q.as_bytes());
            let found = res.status() == sys::PGRES_TUPLES_OK && !res.is_null_at(0, 0);
            found.then(|| (res.ntuples(), Value::str(res.value(0, 0))))
        };
        let q = format!("SELECT RELNAME FROM PG_CLASS WHERE OID={}", table as i32);
        if let Some((_, name)) = ask(q) {
            add("table", name);
        }
        match LABELS.iter().find(|l| l.0 == ty) {
            Some((_, label)) => {
                add("native_type", Value::str(*label));
            }
            None => {
                // Fetch metadata from Postgres system catalogue
                let q = format!("SELECT TYPNAME FROM PG_TYPE WHERE OID={ty}");
                if let Some((1, name)) = ask(q) {
                    add("native_type", name);
                }
            }
        }
        let pdo_type = match ty {
            BOOLOID => PARAM_BOOL,
            INT2OID | INT4OID | INT8OID => PARAM_INT,
            OIDOID | BYTEAOID => PARAM_LOB,
            _ => PARAM_STR,
        };
        add("pdo_type", Value::Int(pdo_type));
        Some(out)
    }

    /// `pdo_pgsql_stmt_cursor_closer`
    fn close_cursor(&self, _cx: &mut Cx, _stmt: &Stmt) -> bool {
        true
    }

    /// `pgsql_stmt_dtor`
    fn dtor(&self, cx: &mut Cx, stmt: &Stmt) {
        let usable = stmt.valid_db_obj_handle();
        self.finish(cx, if usable { FIN_CLOSE | FIN_ABORT } else { 0 });
        if (usable || stmt.database_object.borrow().is_none()) && self.is_running() {
            self.h.running_stmt.take();
        }
        if let Some(cursor) = self.cursor_name.take() {
            if usable && self.is_cursor_declared.get() {
                self.h.server.close_portal(cursor.as_bytes());
            }
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl PdoPgsqlStmt {
    /// PDO_PARAM_EVT_EXEC_PRE: what is sent for `param`; false with the
    /// error set.
    fn param_value(
        &self,
        cx: &mut Cx,
        stmt: &Stmt,
        param: &mut BoundParam,
        ty: i64,
        out: &mut Param,
    ) -> bool {
        let mut v = param.value();
        if ty == PARAM_LOB && matches!(v, Value::Resource(_)) {
            let lob = cx
                .host
                .stream_meta(&v)
                .is_some_and(|m| m.stream_type == LOB_STREAM_LABEL);
            if let Some(oid) = lob.then(|| cx.host.stream_ops_error(&v)).flatten() {
                out.value = Some((oid as Oid).to_be_bytes().to_vec());
                out.format = 1;
                out.ty = OIDOID;
                return true;
            }
            let Some(s) = copy_to_mem(cx, &v) else {
                // expected a stream resource
                let status = sys::PGRES_FATAL_ERROR;
                self.h
                    .error(&stmt.dbh(), Some(stmt), status, Some("HY105"), None);
                return false;
            };
            v = Value::str(s);
            param.set_value(v.clone());
        }
        match &v {
            _ if ty == PARAM_NULL => {}
            Value::Null => {}
            Value::Bool(b) => out.value = Some(if *b { b"t" } else { b"f" }.to_vec()),
            Value::Str(s) => out.value = Some(s.as_bytes().to_vec()),
            v => {
                let s = match crate::zend::zpp::zval_get_string(cx.host, v) {
                    Ok(s) => s,
                    Err(t) => {
                        // (convert_to_string leaves an empty one)
                        if let Err(t) = cx.set_exception(t) {
                            cx.pending = Some(t);
                        }
                        Vec::new()
                    }
                };
                param.set_value(Value::str(s.as_slice()));
                out.value = Some(s);
            }
        }
        if ty == PARAM_LOB {
            out.format = 1;
        }
        true
    }
}
