//! Port of mysqli_exception.c.

use rhp_values::Value;

use super::{arg, report_mode, MYSQLI_REPORT_STRICT};
use crate::ext::mysqlnd::structs::{c_str, Cx};
use crate::{Host, Thrown};

/// `php_mysqli_throw_sql_exception`: the exception becomes the pending one;
/// a warning when the report mode is not strict.
pub(super) fn php_mysqli_throw_sql_exception(
    cx: &mut Cx,
    sqlstate: &[u8],
    errorno: u32,
    message: &[u8],
) {
    let (sqlstate, message) = (c_str(sqlstate), c_str(message));
    if report_mode() & MYSQLI_REPORT_STRICT == 0 {
        let no = format!("/{}): ", errorno as i32);
        cx.warn([b"(", sqlstate, no.as_bytes(), message].concat());
        return;
    }
    let t = match exception(cx.host, sqlstate, errorno, message) {
        Ok(Value::Object(h)) => Thrown::Object(h),
        Ok(_) => return,
        Err(t) => t,
    };
    cx.host.set_pending_throw(t);
}

fn exception(
    host: &mut dyn Host,
    sqlstate: &[u8],
    errorno: u32,
    message: &[u8],
) -> Result<Value, Thrown> {
    const CLASS: &[u8] = b"mysqli_sql_exception";
    let ex = host.reflect_new_instance(CLASS, Vec::new(), false)?;
    host.reflect_set_prop(&ex, CLASS, b"message", Value::str(message))?;
    host.reflect_set_prop(&ex, CLASS, b"sqlstate", Value::str(sqlstate))?;
    let code = Value::Int(i64::from(errorno as i32));
    host.reflect_set_prop(&ex, CLASS, b"code", code)?;
    Ok(ex)
}

/// PHP_METHOD(mysqli_sql_exception, getSqlState)
pub(super) fn get_sql_state(cx: &mut Cx, args: &[Value], _: bool) -> Result<Value, Thrown> {
    let v = cx.host.object_prop(&arg(args, 0), b"sqlstate");
    let s = crate::zend::zpp::zval_get_string(cx.host, &v.unwrap_or(Value::Null))?;
    Ok(Value::str(s))
}
