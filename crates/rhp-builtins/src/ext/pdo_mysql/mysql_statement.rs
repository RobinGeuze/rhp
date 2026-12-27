//! Port of mysql_statement.c: the methods of a statement, one that the
//! server prepared (`stmt`) or one whose values are in the query.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::{ArrayKey, PhpArray, PhpStr, Value};

use super::mysql_driver::{ErrorInfo, Handle};
use super::nd;
use crate::ext::mysqlnd::enum_n_def::*;
use crate::ext::mysqlnd::ps;
use crate::ext::mysqlnd::result::Res;
use crate::ext::mysqlnd::structs::{c_str, Field};
use crate::ext::pdo::driver::*;
use crate::ext::pdo::stmt::{copy_to_mem, ActiveQuery, BoundParam, Column};
use crate::ext::pdo::{raise_impl_error, Cx, Stmt};
use crate::Thrown;

/// `pdo_mysql_stmt`
pub(super) struct PdoMysqlStmt {
    h: Rc<Handle>,
    result: RefCell<Option<Rc<Res>>>,
    fields: RefCell<Option<Rc<[Field]>>>,
    current_row: RefCell<Vec<Value>>,
    pub(super) einfo: ErrorInfo,
    pub(super) stmt: RefCell<Option<Rc<ps::Stmt>>>,
    pub(super) num_params: Cell<u32>,
    /// All of its results were read.
    done: Cell<bool>,
}

impl PdoMysqlStmt {
    pub(super) fn new(h: Rc<Handle>) -> PdoMysqlStmt {
        PdoMysqlStmt {
            h,
            result: RefCell::new(None),
            fields: RefCell::new(None),
            current_row: RefCell::default(),
            einfo: ErrorInfo::default(),
            stmt: RefCell::new(None),
            num_params: Cell::new(0),
            done: Cell::new(false),
        }
    }

    fn prepared(&self) -> Option<Rc<ps::Stmt>> {
        self.stmt.borrow().clone()
    }

    /// `pdo_mysql_error_stmt`
    fn error(&self, stmt: &Stmt) {
        let conn = self.h.conn();
        let more_results = || conn.as_ref().is_some_and(|c| c.more_results());
        let state = match (self.prepared(), &conn) {
            (Some(s), _) => self.einfo.set(&s.data().error_info, more_results),
            (None, Some(conn)) => self.einfo.set(&conn.error_info, more_results),
            (None, None) => return,
        };
        stmt.set_error(&state);
    }

    /// `pdo_mysql_free_result`
    fn free_result(&self, cx: &mut Cx) {
        let result = self.result.borrow_mut().take();
        if let Some(result) = result {
            drop(self.current_row.take());
            nd(cx, |cx| result.free_result(cx, false));
        }
    }

    /// `pdo_mysql_fill_stmt_from_result`
    fn fill_stmt_from_result(&self, cx: &mut Cx, stmt: &Stmt) -> bool {
        let Some(conn) = self.h.conn() else {
            return false;
        };
        let row_count = conn.upsert_status.affected_rows.get();
        if row_count != u64::MAX {
            // this was a DML or DDL query (INSERT, UPDATE, DELETE, ...
            stmt.row_count.set(row_count as i64);
            return true;
        }
        // we either have a query that returned a result set or an error
        // occurred lets see if we have access to a result set
        let buffered = self.h.buffered.get();
        let result = nd(cx, |cx| {
            if buffered {
                conn.store_result(cx)
            } else {
                conn.use_result(cx)
            }
        });
        let Some(result) = result else {
            self.error(stmt);
            return false;
        };
        stmt.row_count.set(result.num_rows() as i64);
        stmt.set_column_count(result.field_count as i32);
        *self.fields.borrow_mut() = result.fields();
        *self.result.borrow_mut() = Some(result);
        true
    }

    /// `pdo_mysql_stmt_after_execute_prepared`
    fn after_execute_prepared(&self, cx: &mut Cx, stmt: &Stmt, s: &ps::Stmt) -> bool {
        let data = s.data();
        // For SHOW/DESCRIBE and others the column/field count is not
        // available before execute.
        let field_count = data.field_count.get();
        stmt.set_column_count(field_count as i32);
        for i in 0..field_count {
            let _ = data.bind_one_result(i);
        }
        let result = data.result_metadata();
        let has_result = result.is_some();
        if let Some(result) = &result {
            *self.fields.borrow_mut() = result.fields();
        }
        *self.result.borrow_mut() = result;
        // If buffered, pre-fetch all the data
        if has_result
            && self.h.buffered.get()
            && nd(cx, |cx| data.mysqlnd_stmt_store_result(cx)).is_err()
        {
            self.error(stmt);
            return false;
        }
        // pdo_mysql_stmt_set_row_count
        let row_count = data.upsert_status.affected_rows.get();
        if row_count != u64::MAX {
            stmt.row_count.set(row_count as i64);
        }
        true
    }

    /// The column `colno` of a result.
    fn field(&self, stmt: &Stmt, colno: i64) -> Option<(Rc<[Field]>, usize)> {
        if self.result.borrow().is_none() || colno >= i64::from(stmt.column_count.get()) {
            return None;
        }
        let fields = self.fields.borrow().clone()?;
        let n = usize::try_from(colno).ok()?;
        (n < fields.len()).then_some((fields, n))
    }
}

impl StmtDriver for PdoMysqlStmt {
    /// `pdo_mysql_stmt_dtor`
    fn dtor(&self, cx: &mut Cx, stmt: &Stmt) {
        self.free_result(cx);
        let prepared = self.stmt.borrow_mut().take();
        if let Some(s) = prepared {
            let _ = nd(cx, |cx| s.close(cx, false));
        }
        if !self.done.replace(true) && stmt.valid_db_obj_handle() {
            if let Some(conn) = self.h.conn() {
                self.h.eat_results(cx, &conn);
            }
        }
    }

    /// `pdo_mysql_stmt_execute`
    fn execute(&self, cx: &mut Cx, stmt: &Stmt) -> bool {
        // ensure that we free any previous unfetched results
        self.free_result(cx);
        self.done.set(false);

        if let Some(s) = self.prepared() {
            let bound = stmt.bound_params.borrow().as_ref().map_or(0, |p| p.len());
            if bound < self.num_params.get() as usize {
                // too few parameter bound
                stmt.set_error("HY093");
                return false;
            }
            // pdo_mysql_stmt_execute_prepared_mysqlnd
            let data = s.data();
            if nd(cx, |cx| data.execute(cx)).is_err() {
                self.error(stmt);
                return false;
            }
            return self.after_execute_prepared(cx, stmt, &s);
        }

        let Some(conn) = self.h.conn() else {
            return false;
        };
        let query = match &*stmt.active_query_string.borrow() {
            ActiveQuery::Sent(query) => query.clone(),
            _ => stmt.query_string.borrow().clone(),
        };
        if nd(cx, |cx| conn.query(cx, &query)).is_err() {
            self.error(stmt);
            return false;
        }
        self.fill_stmt_from_result(cx, stmt)
    }

    fn has_next_rowset(&self) -> bool {
        true
    }

    /// `pdo_mysql_stmt_next_rowset`
    fn next_rowset(&self, cx: &mut Cx, stmt: &Stmt) -> bool {
        // ensure that we free any previous unfetched results
        self.free_result(cx);
        if let Some(s) = self.prepared() {
            let data = s.data();
            let r = nd(cx, |cx| {
                let _ = data.free_result(cx);
                data.next_result(cx)
            });
            if r.is_ok() {
                return self.after_execute_prepared(cx, stmt, &s);
            }
        } else if let Some(conn) = self.h.conn() {
            if nd(cx, |cx| conn.next_result(cx)).is_ok() {
                return self.fill_stmt_from_result(cx, stmt);
            }
        }
        self.error(stmt);
        self.done.set(true);
        false
    }

    /// `pdo_mysql_stmt_param_hook`
    fn param_hook(
        &self,
        cx: &mut Cx,
        stmt: &Stmt,
        param: &mut BoundParam,
        event: u32,
    ) -> Result<bool, Thrown> {
        let Some(s) = self.prepared().filter(|_| param.is_param) else {
            return Ok(true);
        };
        if event == PARAM_EVT_ALLOC {
            // sanity check parameter number range
            if param.paramno < 0 || param.paramno >= i64::from(self.num_params.get()) {
                stmt.set_error("HY093");
                return Ok(false);
            }
            return Ok(true);
        }
        if event != PARAM_EVT_EXEC_PRE {
            return Ok(true);
        }
        let bind = |cx: &mut Cx, param: &BoundParam, type_| {
            // An error of it is not looked at.
            let _ = nd(cx, |cx| {
                let (no, v) = (param.paramno as u32, param.parameter.clone());
                s.data().bind_one_parameter(cx, no, v, type_)
            });
            Ok(true)
        };
        let ty = param_type(param.param_type);
        let parameter = param.value();
        if ty == PARAM_NULL || matches!(parameter, Value::Null) {
            return bind(cx, param, MYSQL_TYPE_NULL);
        }
        if ty == PARAM_STMT {
            return Ok(false);
        }
        if ty == PARAM_LOB && matches!(parameter, Value::Resource(_)) {
            let Some(mem) = copy_to_mem(cx, &parameter) else {
                let dbh = stmt.dbh();
                let msg = "Expected a stream resource";
                raise_impl_error(cx, &dbh, Some(stmt), "HY105", Some(msg))?;
                return Ok(false);
            };
            param.set_value(Value::str(mem));
        }
        let type_ = match param.value() {
            Value::Str(_) => MYSQL_TYPE_VAR_STRING,
            Value::Int(_) => MYSQL_TYPE_LONGLONG,
            Value::Bool(_) => MYSQL_TYPE_TINY,
            Value::Float(_) => MYSQL_TYPE_DOUBLE,
            _ => return Ok(false),
        };
        bind(cx, param, type_)
    }

    /// `pdo_mysql_stmt_fetch`
    fn fetch(&self, cx: &mut Cx, stmt: &Stmt, _ori: i64, _offset: i64) -> bool {
        let result = self.result.borrow().clone();
        let Some(result) = result else {
            return false;
        };
        if let Some(s) = self.prepared() {
            let data = s.data();
            let fetched = nd(cx, |cx| data.fetch(cx));
            if !matches!(fetched, Ok(true)) {
                self.error(stmt);
                return false;
            }
            return true;
        }
        // Not borrowed: a warning on the way may run PHP code.
        let mut row = self.current_row.take();
        row.resize(result.field_count as usize, Value::Null);
        let fetched = nd(cx, |cx| {
            result.fetch_row(cx, |i, v| {
                if let Some(slot) = row.get_mut(i) {
                    *slot = v;
                }
            })
        });
        *self.current_row.borrow_mut() = row;
        if fetched.is_err() {
            self.error(stmt);
        }
        matches!(fetched, Ok(true))
    }

    /// `pdo_mysql_stmt_describe`
    fn describe(&self, _cx: &mut Cx, stmt: &Stmt, colno: i32) -> Option<Column> {
        let (fields, n) = self.field(stmt, colno.into())?;
        let f = &fields[n];
        let name = if self.h.fetch_table_names.get() {
            let (table, name) = (c_str(f.table.as_bytes()), c_str(f.name.as_bytes()));
            PhpStr::from_vec([table, b".", name].concat())
        } else {
            f.name.clone()
        };
        Some(Column::new(name, f.length as i64, f.decimals.into()))
    }

    /// `pdo_mysql_stmt_get_col`
    fn get_col(&self, _cx: &mut Cx, _stmt: &Stmt, colno: i32, _ty: Option<i64>) -> Value {
        if self.result.borrow().is_none() {
            return Value::Null;
        }
        let n = colno as usize;
        if let Some(s) = &*self.stmt.borrow() {
            return s.data().bound_value(n).unwrap_or(Value::Null);
        }
        let row = self.current_row.borrow();
        row.get(n).cloned().unwrap_or(Value::Null)
    }

    /// `pdo_mysql_stmt_col_meta`
    fn column_meta(&self, _cx: &mut Cx, stmt: &Stmt, colno: i64) -> Option<PhpArray> {
        let (fields, n) = self.field(stmt, colno)?;
        let f = &fields[n];
        let mut out = PhpArray::new();
        let mut put = |k: &str, v: Value| {
            out.insert(ArrayKey::from_bytes(k.as_bytes()), v);
        };
        let mut flags = PhpArray::new();
        for (flag, name) in [
            (NOT_NULL_FLAG, "not_null"),
            (PRI_KEY_FLAG, "primary_key"),
            (MULTIPLE_KEY_FLAG, "multiple_key"),
            (UNIQUE_KEY_FLAG, "unique_key"),
            (BLOB_FLAG, "blob"),
        ] {
            if f.flags & flag != 0 {
                flags.push(Value::str(name));
            }
        }
        if let Some(name) = type_to_name_native(f.type_) {
            put("native_type", Value::str(name));
        }
        let param_type = match f.type_ {
            MYSQL_TYPE_BIT | MYSQL_TYPE_YEAR | MYSQL_TYPE_TINY | MYSQL_TYPE_SHORT
            | MYSQL_TYPE_INT24 | MYSQL_TYPE_LONG | MYSQL_TYPE_LONGLONG => PARAM_INT,
            _ => PARAM_STR,
        };
        put("pdo_type", Value::Int(param_type));
        put("flags", Value::Array(flags));
        put("table", Value::str(c_str(f.table.as_bytes())));
        Some(out)
    }

    /// `pdo_mysql_stmt_cursor_closer`
    fn close_cursor(&self, cx: &mut Cx, stmt: &Stmt) -> bool {
        self.done.set(true);
        self.free_result(cx);
        if let Some(s) = self.prepared() {
            let _ = nd(cx, |cx| s.data().free_result(cx));
        }
        if let Some(conn) = self.h.conn() {
            if !self.h.eat_results(cx, &conn) {
                self.error(stmt);
                return false;
            }
        }
        true
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `type_to_name_native`
fn type_to_name_native(type_: u8) -> Option<&'static str> {
    Some(match type_ {
        MYSQL_TYPE_STRING => "STRING",
        MYSQL_TYPE_VAR_STRING => "VAR_STRING",
        MYSQL_TYPE_TINY => "TINY",
        MYSQL_TYPE_BIT => "BIT",
        MYSQL_TYPE_SHORT => "SHORT",
        MYSQL_TYPE_LONG => "LONG",
        MYSQL_TYPE_LONGLONG => "LONGLONG",
        MYSQL_TYPE_INT24 => "INT24",
        MYSQL_TYPE_FLOAT => "FLOAT",
        MYSQL_TYPE_DOUBLE => "DOUBLE",
        MYSQL_TYPE_DECIMAL => "DECIMAL",
        MYSQL_TYPE_NEWDECIMAL => "NEWDECIMAL",
        MYSQL_TYPE_GEOMETRY => "GEOMETRY",
        MYSQL_TYPE_TIMESTAMP => "TIMESTAMP",
        MYSQL_TYPE_YEAR => "YEAR",
        MYSQL_TYPE_SET => "SET",
        MYSQL_TYPE_ENUM => "ENUM",
        MYSQL_TYPE_DATE => "DATE",
        MYSQL_TYPE_NEWDATE => "NEWDATE",
        MYSQL_TYPE_VECTOR => "VECTOR",
        MYSQL_TYPE_JSON => "JSON",
        MYSQL_TYPE_TIME => "TIME",
        MYSQL_TYPE_DATETIME => "DATETIME",
        MYSQL_TYPE_TINY_BLOB => "TINY_BLOB",
        MYSQL_TYPE_MEDIUM_BLOB => "MEDIUM_BLOB",
        MYSQL_TYPE_LONG_BLOB => "LONG_BLOB",
        MYSQL_TYPE_BLOB => "BLOB",
        MYSQL_TYPE_NULL => "NULL",
        _ => return None,
    })
}
