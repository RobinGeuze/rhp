//! Port of mysqli_report.c, and the `MYSQLI_REPORT_*_ERROR` macros.

use rhp_values::Value;

use super::mysqli_exception::php_mysqli_throw_sql_exception;
use super::{arg_int, my_g, report_mode, MYSQLI_REPORT_ERROR};
use crate::ext::mysqlnd::connection::ConnData;
use crate::ext::mysqlnd::enum_n_def::*;
use crate::ext::mysqlnd::structs::{c_str, Cx, ErrorInfo};
use crate::Thrown;

/// PHP_FUNCTION(mysqli_report)
pub(super) fn mysqli_report(_: &mut Cx, args: &[Value], _: bool) -> Result<Value, Thrown> {
    my_g(|g| g.report_mode.set(arg_int(args, 0)));
    Ok(Value::Bool(true))
}

/// `MYSQLI_REPORT_MYSQL_ERROR`
pub(super) fn report_mysql_error(cx: &mut Cx, conn: &ConnData) {
    report_error(cx, &conn.error_info);
}

/// `MYSQLI_REPORT_MYSQL_ERROR` and `MYSQLI_REPORT_STMT_ERROR` (a statement
/// has an error info of its own).
pub(super) fn report_error(cx: &mut Cx, error_info: &ErrorInfo) {
    let error_no = error_info.error_no.get();
    if report_mode() & MYSQLI_REPORT_ERROR != 0 && error_no != 0 {
        let error = error_info.error.borrow().clone();
        php_mysqli_throw_sql_exception(cx, &error_info.sqlstate_or_null(), error_no, &error);
    }
}

/// `php_mysqli_report_index`
pub(super) fn php_mysqli_report_index(cx: &mut Cx, query: &[u8], status: u32) {
    let index: &[u8] = if status & SERVER_QUERY_NO_GOOD_INDEX_USED != 0 {
        b"Bad index"
    } else if status & SERVER_QUERY_NO_INDEX_USED != 0 {
        b"No index"
    } else {
        return;
    };
    let message = [index, b" used in query/prepared statement ", c_str(query)].concat();
    php_mysqli_throw_sql_exception(cx, b"00000", 0, &message);
}
