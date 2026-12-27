//! ext/pdo_pgsql: the port of php's pdo_pgsql on libpq
//! ([`crate::ext::pgsql::libpq`]). This file is pdo_pgsql.c;
//! pgsql_driver.c and pgsql_statement.c have files of their names here, and
//! the scanner (pgsql_sql_parser.re) is with PDO's own in
//! [`crate::ext::pdo::pdo_sql_parser`]. The driver plugs into ext/pdo
//! ([`crate::ext::pdo::driver`]); `Pdo\Pgsql` is declared in PHP
//! ([`PRELUDE_PHP`]) and its methods call `__pdo_pgsql`.

pub(crate) mod pgsql_driver;
mod pgsql_statement;

use rhp_values::{conv, Value};

use crate::ext::pdo::{class_of, dbh_of, deref, Cx};
use crate::ext::pgsql::sys;
use crate::zend::zpp;
use crate::{Host, Thrown};

pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

/// PHP_MINFO_FUNCTION(pdo_pgsql)
pub(crate) fn info_rows() -> Vec<(&'static str, String)> {
    vec![
        ("PDO Driver for PostgreSQL", "enabled".into()),
        ("PostgreSQL(libpq) Version", sys::version()),
    ]
}

pub(crate) fn register(m: &mut crate::Registry) {
    crate::register_helpers(m, &[("__pdo_pgsql", fn_pdo_pgsql, 2, None)]);
}

/// `__pdo_pgsql($method, $this, ...$args)`: Pdo\Pgsql's methods, and the
/// `pgsql…` ones of a PDO.
fn fn_pdo_pgsql(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let method = String::from_utf8_lossy(&conv::to_string_bytes(&deref(&args[0]))).into_owned();
    let this = deref(&args[1]);
    let a: Vec<Value> = args[2..].iter().map(deref).collect();
    if method.starts_with("pgsql") {
        let mut cx = Cx::new(host, format!("PDO::{method}"));
        let r = driver_method(&mut cx, &method, &this, a);
        return cx.finish(r);
    }
    let mut cx = Cx::new(host, format!("Pdo\\Pgsql::{method}"));
    let r = check(&mut cx, &method, &a)
        .and_then(|()| pgsql_driver::method(&mut cx, &method, &this, &a));
    cx.finish(r)
}

/// What the parameter types of the prelude do not check.
fn check(cx: &mut Cx, method: &str, a: &[Value]) -> Result<(), Thrown> {
    match method {
        "copyFromArray" => iterable(cx, a),
        "copyFromFile" | "copyToFile" => {
            if conv::to_string_bytes(&a[1]).contains(&0) {
                return Err(cx.value_error(2, "filename", "must not contain any null bytes"));
            }
            Ok(())
        }
        "setNoticeCallback" => {
            if matches!(a[0], Value::Null) {
                return Ok(());
            }
            match cx.host.check_callable(&a[0])? {
                Some(why) => Err(Thrown::type_error(format!(
                    "{}(): Argument #1 ($callback) must be a valid callback or null, {why}",
                    cx.fname
                ))),
                None => Ok(()),
            }
        }
        _ => Ok(()),
    }
}

/// Z_PARAM_ITERABLE of `$rows`
fn iterable(cx: &mut Cx, a: &[Value]) -> Result<(), Thrown> {
    let ok = match &a[1] {
        Value::Array(_) => true,
        v @ Value::Object(_) => cx
            .host
            .object_class_name(v)
            .is_some_and(|c| cx.host.reflect_is_a(&c, b"Traversable")),
        _ => false,
    };
    if ok {
        return Ok(());
    }
    let given = cx.value_name(&a[1]);
    let msg = format!("must be of type Traversable|array, {given} given");
    Err(cx.type_error_arg(2, "rows", &msg))
}

/// The driver methods (PDO_PGSql_Ext): name, the new method, the parameters
/// (`s` string, `n` ?string, `l` int, `i` iterable) with how many are
/// required.
const METHODS: &[(&str, &str, &str, usize, &[&str])] = &[
    (
        "pgsqlCopyFromArray",
        "copyFromArray",
        "sissn",
        2,
        &["tableName", "rows", "separator", "nullAs", "fields"],
    ),
    (
        "pgsqlCopyFromFile",
        "copyFromFile",
        "ssssn",
        2,
        &["tableName", "filename", "separator", "nullAs", "fields"],
    ),
    (
        "pgsqlCopyToArray",
        "copyToArray",
        "sssn",
        1,
        &["tableName", "separator", "nullAs", "fields"],
    ),
    (
        "pgsqlCopyToFile",
        "copyToFile",
        "ssssn",
        2,
        &["tableName", "filename", "separator", "nullAs", "fields"],
    ),
    ("pgsqlLOBCreate", "lobCreate", "", 0, &[]),
    ("pgsqlLOBOpen", "lobOpen", "ss", 1, &["oid", "mode"]),
    ("pgsqlLOBUnlink", "lobUnlink", "s", 1, &["oid"]),
    (
        "pgsqlGetNotify",
        "getNotify",
        "ll",
        0,
        &["fetchMode", "timeoutMilliseconds"],
    ),
    ("pgsqlGetPid", "getPid", "", 0, &[]),
];

/// A driver method, which pdo_hash_methods marks deprecated: the
/// deprecation, the method's own parameter parsing, then Pdo\Pgsql's
/// implementation.
fn driver_method(
    cx: &mut Cx,
    method: &str,
    this: &Value,
    mut a: Vec<Value>,
) -> Result<Value, Thrown> {
    let fname = cx.fname.clone();
    // A connection of another driver (or none) has no such method.
    let connected = dbh_of(&*cx.host, this).and_then(|d| pgsql_driver::handle_of(&d));
    let found = METHODS.iter().find(|m| m.0 == method);
    let (Some(_), Some(&(_, new, types, min, names))) = (connected, found) else {
        let class = class_of(&*cx.host, this);
        let msg = format!("Call to undefined method {class}::{method}()");
        return Err(Thrown::error("Error", msg));
    };
    cx.host.emit_diagnostic(
        crate::E_DEPRECATED,
        format!("Method {fname}() is deprecated since 8.5, use Pdo\\Pgsql::{new}() instead")
            .as_bytes(),
    )?;
    let max = types.len();
    if a.len() < min || a.len() > max {
        let (which, n) = match (a.len() < min, min == max) {
            (_, true) => ("exactly", min),
            (true, false) => ("at least", min),
            (false, false) => ("at most", max),
        };
        return Err(Thrown::error(
            "ArgumentCountError",
            format!(
                "{fname}() expects {which} {n} argument{}, {} given",
                if n == 1 { "" } else { "s" },
                a.len()
            ),
        ));
    }
    for (i, (ty, name)) in types.bytes().zip(names).enumerate().take(a.len()) {
        a[i] = match ty {
            b'n' if matches!(a[i], Value::Null) => Value::Null,
            b's' | b'n' => Value::Str(zpp::zstr_param(cx.host, &a, i, &fname, name)?),
            b'l' => Value::Int(zpp::int_param(&*cx.host, &a, i, &fname, name, 0)?),
            _ => {
                iterable(cx, &a)?;
                a[i].clone()
            }
        };
    }
    check(cx, new, &a)?;
    pgsql_driver::method(cx, new, this, &a)
}
