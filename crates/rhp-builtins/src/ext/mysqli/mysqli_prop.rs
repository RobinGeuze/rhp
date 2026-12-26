//! Port of mysqli_prop.c: the properties of the classes, which are read
//! from the connection, the result or the statement each time.

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, ObjectHandle, PhpArray, Value};

use super::*;
use crate::ext::mysqlnd::structs::{c_str, ErrorInfo};

/// Which `*_property_entries` a class has.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Class {
    Link,
    Result,
    Stmt,
    Driver,
    Warning,
}

const LINK: &[&str] = &[
    "affected_rows",
    "client_info",
    "client_version",
    "connect_errno",
    "connect_error",
    "errno",
    "error",
    "error_list",
    "field_count",
    "host_info",
    "info",
    "insert_id",
    "server_info",
    "server_version",
    "sqlstate",
    "protocol_version",
    "thread_id",
    "warning_count",
];
const RESULT: &[&str] = &[
    "current_field",
    "field_count",
    "lengths",
    "num_rows",
    "type",
];
const STMT: &[&str] = &[
    "affected_rows",
    "insert_id",
    "num_rows",
    "param_count",
    "field_count",
    "errno",
    "error",
    "error_list",
    "sqlstate",
    "id",
];

impl Class {
    pub(super) fn name(self) -> &'static str {
        match self {
            Class::Link => "mysqli",
            Class::Result => "mysqli_result",
            Class::Stmt => "mysqli_stmt",
            Class::Driver => "mysqli_driver",
            Class::Warning => "mysqli_warning",
        }
    }

    /// The class an object's class `is_a`.
    pub(super) fn of(is_a: impl Fn(&[u8]) -> bool) -> Class {
        [Class::Link, Class::Result, Class::Stmt, Class::Driver]
            .into_iter()
            .find(|c| is_a(c.name().as_bytes()))
            .unwrap_or(Class::Warning)
    }

    pub(super) fn properties(self) -> &'static [&'static str] {
        match self {
            Class::Link => LINK,
            Class::Result => RESULT,
            Class::Stmt => STMT,
            Class::Driver => mysqli_driver::PROPERTIES,
            Class::Warning => mysqli_warning::PROPERTIES,
        }
    }

    pub(super) fn find(self, name: &[u8]) -> Option<&'static str> {
        self.properties()
            .iter()
            .find(|p| p.as_bytes() == name)
            .copied()
    }
}

/// `CHECK_STATUS`
fn not_allowed() -> Thrown {
    Thrown::error("Error", "Property access is not allowed yet")
}

/// A `read_func`: `Ok(None)` is its FAILURE when it is `quiet`.
pub(super) fn read(
    host: &mut dyn Host,
    h: &ObjectHandle,
    obj: &MysqliObject,
    name: &str,
    quiet: bool,
) -> Result<Option<Value>, Thrown> {
    let r = match obj.prop_handler {
        Class::Driver => return mysqli_driver::read(host, name, quiet),
        Class::Warning => mysqli_warning::read(host, h, obj, name),
        Class::Link => link_read(host, h, obj, name),
        Class::Result => result_read(host, h, obj, name),
        Class::Stmt => stmt_read(host, h, obj, name),
    };
    match r {
        Err(_) if quiet => Ok(None),
        r => r.map(Some),
    }
}

/// `add_assoc_*` for each of an `error_list`.
pub(super) fn error_list(error_info: &ErrorInfo) -> Value {
    let mut out = PhpArray::new();
    for e in error_info.error_list.borrow().iter() {
        let mut one = PhpArray::new();
        let mut add = |k: &[u8], v| one.insert(ArrayKey::from_bytes(k), v);
        add(b"errno", Value::Int(i64::from(e.error_no)));
        add(b"sqlstate", Value::str(c_str(&e.sqlstate)));
        add(b"error", Value::str(&*e.error));
        out.push(Value::Array(one));
    }
    Value::Array(out)
}

/// `mysql_affected_rows` as a value.
pub(super) fn affected_rows(n: u64) -> Value {
    if n == u64::MAX {
        return Value::Int(-1);
    }
    long_or_string(n)
}

fn link_read(
    host: &mut dyn Host,
    h: &ObjectHandle,
    obj: &MysqliObject,
    name: &str,
) -> Result<Value, Thrown> {
    match name {
        "client_version" => return Ok(Value::Int(connection::mysqlnd_get_client_version())),
        "client_info" => return Ok(Value::str(connection::mysqlnd_get_client_info())),
        "connect_errno" => return Ok(Value::Int(my_g(|g| g.error_no.get()))),
        "connect_error" => {
            return Ok(my_g(|g| {
                let e = g.error_msg.borrow();
                e.as_ref().map_or(Value::Null, Value::str)
            }))
        }
        _ => {}
    }
    // affected_rows and error_list only check the status.
    let quick = matches!(name, "affected_rows" | "error_list");
    let ptr = obj.ptr.borrow().clone();
    let Some((Ptr::Link(mysql), status)) = ptr else {
        return Err(if quick {
            not_allowed()
        } else {
            object_error(host, h, "already closed")
        });
    };
    let needs = match name {
        "errno" | "error" => ObjStatus::Initialized,
        _ => ObjStatus::Valid,
    };
    if status < needs {
        return Err(not_allowed());
    }
    let Some(conn) = mysql.conn() else {
        return Err(object_error(host, h, "not fully initialized"));
    };
    let int = |n: u64| Value::Int(n as i64);
    let string = |s: Option<&[u8]>| s.map_or(Value::str(""), Value::str);
    let upsert = &conn.upsert_status;
    Ok(match name {
        "affected_rows" => affected_rows(upsert.affected_rows.get()),
        "error_list" => error_list(&conn.error_info),
        "errno" => int(conn.error_info.error_no.get().into()),
        "error" => Value::str(&*conn.error_info.error.borrow()),
        "field_count" => int(conn.field_count.get().into()),
        "host_info" => string(conn.host_info.borrow().as_deref()),
        "info" => conn.info().map_or(Value::Null, Value::str),
        "insert_id" => long_or_string(upsert.last_insert_id.get()),
        "server_info" => string(conn.server_version.borrow().as_deref()),
        "server_version" => int(conn.get_server_version()),
        "sqlstate" => Value::str(c_str(&conn.error_info.sqlstate_or_null())),
        "protocol_version" => int(conn.protocol_version.get().into()),
        "thread_id" => int(conn.thread_id.get()),
        _ => int(upsert.warning_count.get().into()),
    })
}

fn result_read(
    host: &mut dyn Host,
    h: &ObjectHandle,
    obj: &MysqliObject,
    name: &str,
) -> Result<Value, Thrown> {
    let ptr = obj.ptr.borrow().clone();
    let Some((Ptr::Result(p), _)) = ptr else {
        return Err(if matches!(name, "type" | "lengths") {
            not_allowed()
        } else {
            object_error(host, h, "already closed")
        });
    };
    Ok(match name {
        "current_field" => {
            let meta = p.meta.borrow();
            Value::Int(meta.as_ref().map_or(0, |m| m.field_tell().into()))
        }
        "field_count" => Value::Int(p.field_count.into()),
        "num_rows" => long_or_string(p.num_rows()),
        "type" => Value::Int(if p.is_buffered() {
            MYSQLI_STORE_RESULT
        } else {
            MYSQLI_USE_RESULT
        }),
        _ => p.fetch_lengths().map_or(Value::Null, lengths),
    })
}

fn stmt_read(
    host: &mut dyn Host,
    h: &ObjectHandle,
    obj: &MysqliObject,
    name: &str,
) -> Result<Value, Thrown> {
    let ptr = obj.ptr.borrow().clone();
    let Some((Ptr::Stmt(p), status)) = ptr else {
        // These only check the status.
        return Err(if matches!(name, "affected_rows" | "error_list" | "id") {
            not_allowed()
        } else {
            object_error(host, h, "already closed")
        });
    };
    let needs = match name {
        "errno" | "error" | "error_list" | "sqlstate" => ObjStatus::Initialized,
        _ => ObjStatus::Valid,
    };
    if status < needs {
        return Err(not_allowed());
    }
    let stmt = p.stmt.data();
    let (upsert, error_info) = (&stmt.upsert_status, &stmt.error_info);
    let int = |n: u32| Value::Int(n.into());
    Ok(match name {
        "affected_rows" => affected_rows(upsert.affected_rows.get()),
        "insert_id" => long_or_string(upsert.last_insert_id.get()),
        "num_rows" => long_or_string(stmt.num_rows()),
        "param_count" => int(stmt.param_count.get()),
        "field_count" => int(stmt.field_count.get()),
        "errno" => int(error_info.error_no.get()),
        "error" => Value::str(&*error_info.error.borrow()),
        "error_list" => error_list(error_info),
        "sqlstate" => Value::str(c_str(&error_info.sqlstate_or_null())),
        _ => int(stmt.stmt_id.get()),
    })
}

/// The lengths of a row as an array.
pub(super) fn lengths(l: Vec<usize>) -> Value {
    let mut a = PhpArray::with_capacity(l.len());
    for n in l {
        a.push(Value::Int(n as i64));
    }
    Value::Array(a)
}

/// The class's entry of the property a hook asks for.
fn property(
    host: &dyn Host,
    args: &[Value],
) -> Option<(ObjectHandle, Rc<MysqliObject>, &'static str)> {
    let h = object_handlers::object_of(&deref(&args[0]))?;
    let obj = mysqli_object(host, &h);
    let name = obj.prop_handler.find(&arg_bytes(args, 1))?;
    Some((h, obj, name))
}

/// `mysqli_read_property`
pub(super) fn mysqli_read_property(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some((h, obj, name)) = property(host, args) else {
        return Ok(Value::Null);
    };
    Ok(read(host, &h, &obj, name, false)?.unwrap_or(Value::Null))
}

/// `mysqli_write_property`: only `mysqli_driver::$report_mode` has a
/// `write_func`.
pub(super) fn mysqli_write_property(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some((h, _, name)) = property(host, args) else {
        return Ok(Value::Null);
    };
    if name == "report_mode" {
        let v = deref(&args[2]);
        // zend_verify_property_type, which php runs before the handler.
        let strict = host.arg_uses_strict_types();
        let n = match &v {
            Value::Int(n) => Ok(*n),
            Value::Null => Err(Thrown::type_error("")),
            _ if strict => Err(Thrown::type_error("")),
            _ => crate::zend::zpp::long_value(host, &v, 1, "", "", "int"),
        };
        let n = n.map_err(|_| {
            Thrown::type_error(format!(
                "Cannot assign {} to property mysqli_driver::$report_mode of type int",
                crate::zend::zpp::zval_value_name(host, &v)
            ))
        })?;
        mysqli_driver::driver_report_write(n);
        return Ok(Value::Null);
    }
    let class = h.borrow().class;
    let class = host.class_name(class).unwrap_or_default();
    Err(Thrown::error(
        "Error",
        format!(
            "Cannot write read-only property {}::${name}",
            rhp_values::text::lossless(&class)
        ),
    ))
}
