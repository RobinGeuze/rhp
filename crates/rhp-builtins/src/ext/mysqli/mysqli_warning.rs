//! Port of mysqli_warning.c.

use rhp_values::{ArrayKey, ObjectHandle};

use super::*;
use crate::ext::mysqlnd::enum_n_def::MYSQLND_FETCH_NUM;

pub(super) const PROPERTIES: &[&str] = &["message", "sqlstate", "errno"];

/// `php_get_warnings`: SHOW WARNINGS on the connection.
pub(super) fn php_get_warnings(
    cx: &mut Cx,
    conn: &Rc<ConnData>,
) -> Result<Option<Rc<MyWarning>>, Thrown> {
    if conn.query(cx, b"SHOW WARNINGS").is_err() {
        return Ok(None);
    }
    let Some(result) = conn.use_result(cx) else {
        return Ok(None);
    };
    let mut rows = Vec::new();
    while let Value::Array(row) = result.fetch_into(cx, MYSQLND_FETCH_NUM) {
        // 0 is the level.
        let col = |i| row.get(&ArrayKey::Int(i)).cloned().unwrap_or(Value::Null);
        rows.push((conv::to_int(&col(1)) as i32, conv::to_string_bytes(&col(2))));
    }
    result.free_result(cx, false);
    let mut first = None;
    for (errorno, reason) in rows.into_iter().rev() {
        first = Some(Rc::new(MyWarning {
            reason: PhpStr::from_vec(reason),
            sqlstate: "HY000",
            errorno: errorno.into(),
            next: first,
        }));
    }
    Ok(first)
}

/// PHP_METHOD(mysqli_warning, next)
pub(super) fn next(cx: &mut Cx, args: &[Value], _: bool) -> Result<Value, Thrown> {
    let Some(h) = object_handlers::object_of(&arg(args, 0)) else {
        return Ok(Value::Bool(false));
    };
    let obj = mysqli_object(&*cx.host, &h);
    let ptr = obj.ptr.borrow().clone();
    if let Some((Ptr::Warning(w), _)) = ptr {
        if let Some(next) = &w.next {
            obj.set(Ptr::Warning(next.clone()), ObjStatus::Valid);
            return Ok(Value::Bool(true));
        }
    }
    Ok(Value::Bool(false))
}

/// PHP_METHOD(mysqli_warning, __construct)
pub(super) fn construct(_: &mut Cx, _: &[Value], _: bool) -> Result<Value, Thrown> {
    Err(Thrown::error(
        "Error",
        "Cannot directly construct mysqli_warning",
    ))
}

/// The `read_func`s of `mysqli_warning_property_entries`.
pub(super) fn read(
    host: &mut dyn Host,
    h: &ObjectHandle,
    obj: &MysqliObject,
    name: &str,
) -> Result<Value, Thrown> {
    let ptr = obj.ptr.borrow().clone();
    let Some((Ptr::Warning(w), _)) = ptr else {
        return Err(object_error(host, h, "already closed"));
    };
    Ok(match name {
        "message" => Value::Str(w.reason.clone()),
        "sqlstate" => Value::str(w.sqlstate),
        _ => Value::Int(w.errorno),
    })
}
