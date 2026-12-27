//! php_pdo_driver.h: what a PDO driver implements (`pdo_dbh_methods`,
//! `pdo_stmt_methods`) and the constants both sides share.

use std::rc::Rc;

use rhp_values::{PhpArray, Value};

use super::pdo_sql_parser::{default_scanner, Scan};
use super::stmt::{BoundParam, Column, Stmt};
use super::{Cx, Dbh};
use crate::Thrown;

pub(crate) const PARAM_NULL: i64 = 0;
pub(crate) const PARAM_INT: i64 = 1;
pub(crate) const PARAM_STR: i64 = 2;
pub(crate) const PARAM_LOB: i64 = 3;
pub(crate) const PARAM_STMT: i64 = 4;
pub(crate) const PARAM_BOOL: i64 = 5;
pub(crate) const PARAM_FLAGS: i64 = 0xFFFF_0000;
pub(crate) const PARAM_INPUT_OUTPUT: i64 = 0x8000_0000;
pub(crate) const PARAM_STR_CHAR: i64 = 0x2000_0000;
pub(crate) const PARAM_STR_NATL: i64 = 0x4000_0000;

/// PDO_PARAM_TYPE
pub(crate) fn param_type(t: i64) -> i64 {
    t & !PARAM_FLAGS
}

pub(crate) const FETCH_USE_DEFAULT: i64 = 0;
pub(crate) const FETCH_LAZY: i64 = 1;
pub(crate) const FETCH_ASSOC: i64 = 2;
pub(crate) const FETCH_NUM: i64 = 3;
pub(crate) const FETCH_BOTH: i64 = 4;
pub(crate) const FETCH_OBJ: i64 = 5;
pub(crate) const FETCH_BOUND: i64 = 6;
pub(crate) const FETCH_COLUMN: i64 = 7;
pub(crate) const FETCH_CLASS: i64 = 8;
pub(crate) const FETCH_INTO: i64 = 9;
pub(crate) const FETCH_FUNC: i64 = 10;
pub(crate) const FETCH_NAMED: i64 = 11;
pub(crate) const FETCH_KEY_PAIR: i64 = 12;
pub(crate) const FETCH_FLAGS: i64 = 0xFFFF_FFF0;
pub(crate) const FETCH_GROUP: i64 = 1 << 5;
pub(crate) const FETCH_UNIQUE: i64 = 1 << 6;
pub(crate) const FETCH_CLASSTYPE: i64 = 1 << 7;
pub(crate) const FETCH_PROPS_LATE: i64 = 1 << 8;
pub(crate) const FETCH_SERIALIZE: i64 = 1 << 9;
pub(crate) const FIRST_INVALID_FLAG: i64 = 1 << 10;

pub(crate) const ATTR_AUTOCOMMIT: i64 = 0;
pub(crate) const ATTR_PREFETCH: i64 = 1;
pub(crate) const ATTR_TIMEOUT: i64 = 2;
pub(crate) const ATTR_ERRMODE: i64 = 3;
pub(crate) const ATTR_SERVER_VERSION: i64 = 4;
pub(crate) const ATTR_CLIENT_VERSION: i64 = 5;
pub(crate) const ATTR_SERVER_INFO: i64 = 6;
pub(crate) const ATTR_CONNECTION_STATUS: i64 = 7;
pub(crate) const ATTR_CASE: i64 = 8;
pub(crate) const ATTR_CURSOR: i64 = 10;
pub(crate) const ATTR_ORACLE_NULLS: i64 = 11;
pub(crate) const ATTR_PERSISTENT: i64 = 12;
pub(crate) const ATTR_STATEMENT_CLASS: i64 = 13;
pub(crate) const ATTR_FETCH_TABLE_NAMES: i64 = 14;
pub(crate) const ATTR_DRIVER_NAME: i64 = 16;
pub(crate) const ATTR_STRINGIFY_FETCHES: i64 = 17;
pub(crate) const ATTR_DEFAULT_FETCH_MODE: i64 = 19;
pub(crate) const ATTR_EMULATE_PREPARES: i64 = 20;
pub(crate) const ATTR_DEFAULT_STR_PARAM: i64 = 21;
pub(crate) const ATTR_DRIVER_SPECIFIC: i64 = 1000;

pub(crate) const ERRMODE_SILENT: i64 = 0;
pub(crate) const ERRMODE_WARNING: i64 = 1;
pub(crate) const ERRMODE_EXCEPTION: i64 = 2;

pub(crate) const CASE_NATURAL: i64 = 0;
pub(crate) const CASE_UPPER: i64 = 1;
pub(crate) const CASE_LOWER: i64 = 2;

pub(crate) const NULL_NATURAL: i64 = 0;
pub(crate) const NULL_EMPTY_STRING: i64 = 1;
pub(crate) const NULL_TO_STRING: i64 = 2;

pub(crate) const CURSOR_FWDONLY: i64 = 0;
pub(crate) const CURSOR_SCROLL: i64 = 1;

pub(crate) const FETCH_ORI_NEXT: i64 = 0;
pub(crate) const FETCH_ORI_PRIOR: i64 = 1;
pub(crate) const FETCH_ORI_FIRST: i64 = 2;
pub(crate) const FETCH_ORI_LAST: i64 = 3;
pub(crate) const FETCH_ORI_ABS: i64 = 4;
pub(crate) const FETCH_ORI_REL: i64 = 5;

pub(crate) const PARAM_EVT_EXEC_PRE: u32 = 2;
pub(crate) const PARAM_EVT_EXEC_POST: u32 = 3;
pub(crate) const PARAM_EVT_FETCH_PRE: u32 = 4;
pub(crate) const PARAM_EVT_FETCH_POST: u32 = 5;
pub(crate) const PARAM_EVT_NORMALIZE: u32 = 6;
pub(crate) const PARAM_EVT_ALLOC: u32 = 0;
pub(crate) const PARAM_EVT_FREE: u32 = 1;

pub(crate) const PLACEHOLDER_NONE: u8 = 0;
pub(crate) const PLACEHOLDER_NAMED: u8 = 1;
pub(crate) const PLACEHOLDER_POSITIONAL: u8 = 2;

pub(crate) const ERR_NONE: &str = "00000";

/// pdo_attr_lval
pub(crate) fn attr_lval(options: Option<&PhpArray>, attr: i64, def: i64) -> i64 {
    options
        .and_then(|o| o.get(&rhp_values::ArrayKey::Int(attr)))
        .map(|v| rhp_values::conv::to_int(&rhp_values::ops::deref(v)))
        .unwrap_or(def)
}

/// pdo_attr_strval: also `None`, with the exception pending, for what is no
/// string.
pub(crate) fn attr_strval(
    cx: &mut Cx,
    options: Option<&PhpArray>,
    attr: i64,
) -> Result<Option<Vec<u8>>, Thrown> {
    match options.and_then(|o| o.get(&rhp_values::ArrayKey::Int(attr))) {
        Some(v) => {
            let v = rhp_values::ops::deref(v);
            match crate::zend::zpp::zval_get_string(cx.host, &v) {
                Ok(s) => Ok(Some(s)),
                Err(t) => cx.set_exception(t).map(|()| None),
            }
        }
        None => Ok(None),
    }
}

/// `pdo_dbh_methods` (with the driver's `driver_data`).
pub(crate) trait DbhDriver {
    /// `preparer`: prepare `sql` for `stmt`; false with the error set.
    fn prepare(
        &self,
        cx: &mut Cx,
        dbh: &Dbh,
        sql: &[u8],
        stmt: &Stmt,
        options: Option<&PhpArray>,
    ) -> bool;
    /// `doer`: -1 on error.
    fn exec(&self, cx: &mut Cx, dbh: &Dbh, sql: &[u8]) -> i64;
    /// `quoter`: `None` on error.
    fn quote(&self, cx: &mut Cx, dbh: &Dbh, s: &[u8], ty: i64) -> Result<Option<Vec<u8>>, Thrown>;
    fn begin(&self, cx: &mut Cx, dbh: &Dbh) -> bool;
    fn commit(&self, cx: &mut Cx, dbh: &Dbh) -> bool;
    fn rollback(&self, cx: &mut Cx, dbh: &Dbh) -> bool;
    /// `set_attribute`
    fn set_attribute(&self, cx: &mut Cx, dbh: &Dbh, attr: i64, v: &Value) -> Result<bool, Thrown>;
    /// `last_id`
    fn last_id(&self, dbh: &Dbh, name: Option<&[u8]>) -> Option<Vec<u8>>;
    /// `fetch_err`: append the driver's code and message to `info`.
    fn fetch_err(&self, dbh: &Dbh, stmt: Option<&Stmt>, info: &mut PhpArray);
    /// `get_attribute`: -1 error, 0 unsupported, 1 with the value.
    fn get_attribute(&self, cx: &mut Cx, dbh: &Dbh, attr: i64) -> (i32, Value);
    /// `check_liveness`: whether a persistent connection still works.
    fn check_liveness(&self, _cx: &mut Cx) -> bool {
        true
    }
    /// `persistent_shutdown`: the last object of a persistent connection
    /// goes, and with it what the connection has of this request.
    fn persistent_shutdown(&self, _cx: &mut Cx) {}
    /// `in_transaction`
    fn in_transaction(&self, dbh: &Dbh) -> bool;
    /// `closer`. A driver that is dropped open closes itself too.
    fn close(&self, cx: &mut Cx);
    /// Whether `close` and a statement's `dtor` need the host.
    fn needs_host_to_free(&self) -> bool {
        true
    }
    /// `scanner`
    fn scanner(&self) -> Scan {
        default_scanner
    }
    /// For `get_gc`: the PHP values the driver holds (callbacks).
    fn gc_values(&self, _out: &mut Vec<Value>) {}
    /// For a downcast to the driver's type.
    fn into_any(self: Rc<Self>) -> Rc<dyn std::any::Any>;
}

/// `pdo_stmt_methods`.
pub(crate) trait StmtDriver {
    /// `executer`
    fn execute(&self, cx: &mut Cx, stmt: &Stmt) -> bool;
    /// `fetcher`, of the row `ori` (FETCH_ORI_*) and `offset` name.
    fn fetch(&self, cx: &mut Cx, stmt: &Stmt, ori: i64, offset: i64) -> bool;
    /// `describer`: `None` on error.
    fn describe(&self, cx: &mut Cx, stmt: &Stmt, col: i32) -> Option<Column>;
    /// `get_col`; `ty` is the type a bound column asks for. Null is also
    /// what a failure leaves.
    fn get_col(&self, cx: &mut Cx, stmt: &Stmt, col: i32, ty: Option<i64>) -> Value;
    /// `param_hook`
    fn param_hook(
        &self,
        cx: &mut Cx,
        stmt: &Stmt,
        param: &mut BoundParam,
        event: u32,
    ) -> Result<bool, Thrown>;
    /// Whether there are a `set_attribute` and a `get_attribute`.
    fn has_attributes(&self) -> bool {
        false
    }
    /// Whether the `set_attribute` is one of them.
    fn sets_attributes(&self) -> bool {
        self.has_attributes()
    }
    /// `set_attribute`
    fn set_attribute(&self, _: &mut Cx, _: &Stmt, _: i64, _: &Value) -> Result<bool, Thrown> {
        Ok(false)
    }
    /// `get_attribute`: -1 error, 0 unsupported, 1 with the value.
    fn get_attribute(&self, _: &Stmt, _: i64) -> Result<(i32, Value), Thrown> {
        Ok((0, Value::Null))
    }
    /// `get_column_meta`: `None` is FAILURE.
    fn column_meta(&self, cx: &mut Cx, stmt: &Stmt, col: i64) -> Option<PhpArray>;
    /// `cursor_closer`
    fn close_cursor(&self, cx: &mut Cx, stmt: &Stmt) -> bool;
    /// Whether there is a `next_rowset`.
    fn has_next_rowset(&self) -> bool {
        false
    }
    /// `next_rowset`
    fn next_rowset(&self, _cx: &mut Cx, _stmt: &Stmt) -> bool {
        false
    }
    /// `dtor`. A statement that is dropped without it frees what it has.
    fn dtor(&self, cx: &mut Cx, stmt: &Stmt);
    /// Downcast to the driver's type.
    fn as_any(&self) -> &dyn std::any::Any;
}
