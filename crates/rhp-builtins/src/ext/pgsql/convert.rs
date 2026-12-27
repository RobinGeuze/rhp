//! pg_meta_data(), pg_convert(), and the functions that write SQL:
//! pg_insert(), pg_update(), pg_delete(), pg_select().

use rhp_values::fmt::zend_gcvt;
use rhp_values::{ArrayKey, PhpArray, Value};

use super::connection::{flush_query, run};
use super::result::{int_at, result2array, string_at};
use super::*;
use crate::ext::pcre::php_pcre::fixed_pattern_matches;
use crate::ext::standard::file;

const FALSE: Value = Value::Bool(false);

/// `FAILURE`: what went wrong is reported, or a pending exception.
struct Failure;

/// `php_pgsql_meta_data`: the columns of a table.
fn meta_data(
    cx: &mut Cx,
    conn: &PgConn,
    table: &[u8],
    extended: bool,
) -> Result<PhpArray, Failure> {
    // php_strtok_r(src, ".", &tmp_name2)
    let start = table.iter().position(|&b| b != b'.');
    let Some(name) = start.map(|i| &table[i..]) else {
        let msg = [b"must be specified (", table, b")"].concat();
        let msg = String::from_utf8_lossy(&msg);
        let e = value_error(cx, 2, &msg);
        cx.host.set_pending_throw(e);
        return Err(Failure);
    };
    let (schema, name) = match name.iter().position(|&b| b == b'.') {
        Some(dot) if dot + 1 < name.len() => (&name[..dot], &name[dot + 1..]),
        // Default schema
        Some(dot) => (&b"public"[..], &name[..dot]),
        None => (&b"public"[..], name),
    };
    let mut query = if extended {
        b"SELECT a.attname, a.attnum, t.typname, a.attlen, a.attnotNULL, a.atthasdef, a.attndims, t.typtype, \
          d.description \
          FROM pg_class as c \x20\
          JOIN pg_attribute a ON (a.attrelid = c.oid) \x20\
          JOIN pg_type t ON (a.atttypid = t.oid) \x20\
          JOIN pg_namespace n ON (c.relnamespace = n.oid) \x20\
          LEFT JOIN pg_description d ON (d.objoid=a.attrelid AND d.objsubid=a.attnum AND c.oid=d.objoid) \
          WHERE a.attnum > 0  AND c.relname = '"
            .to_vec()
    } else {
        b"SELECT a.attname, a.attnum, t.typname, a.attlen, a.attnotnull, a.atthasdef, a.attndims, t.typtype \
          FROM pg_class as c \x20\
          JOIN pg_attribute a ON (a.attrelid = c.oid) \x20\
          JOIN pg_type t ON (a.atttypid = t.oid) \x20\
          JOIN pg_namespace n ON (c.relnamespace = n.oid) \
          WHERE a.attnum > 0 AND c.relname = '"
            .to_vec()
    };
    for (what, part, end) in [
        ("name", name, &b"' AND n.nspname = '"[..]),
        ("namespace", schema, b"' ORDER BY a.attnum;"),
    ] {
        let (escaped, failed) = Conn::escape_string(Some(&conn.c), part);
        if failed {
            let start = format!("Escaping table {what} '");
            cx.warn([start.as_bytes(), table, b"' failed"].concat());
            return Err(Failure);
        }
        query.extend_from_slice(&escaped);
        query.extend_from_slice(end);
    }
    let res = conn.exec(cx, &query);
    if res.status() != sys::PGRES_TUPLES_OK || res.ntuples() == 0 {
        cx.warn([b"Table '", table, b"' doesn't exists"].concat());
        return Err(Failure);
    }
    let mut meta = PhpArray::new();
    for i in 0..res.ntuples() {
        let is = |field, s: &[u8]| Value::Bool(res.value(i, field) == s);
        let int = |field| Value::Int(int_at(&res, i, field));
        let mut elem = PhpArray::new();
        let mut add = |k: &str, v| elem.insert(ArrayKey::from_bytes(k.as_bytes()), v);
        add("num", int(1));
        add("type", string_at(&res, i, 2));
        add("len", int(3));
        add("not null", is(4, b"t"));
        add("has default", is(5, b"t"));
        add("array dims", int(6));
        add("is enum", is(7, b"e"));
        if extended {
            add("is base", is(7, b"b"));
            add("is composite", is(7, b"c"));
            add("is pseudo", is(7, b"p"));
            add("description", string_at(&res, i, 8));
        }
        meta.insert(ArrayKey::from_bytes(res.value(i, 0)), Value::Array(elem));
    }
    Ok(meta)
}

/// The table name of argument 2, which must not be empty.
fn table_name(cx: &Cx, args: &[Value]) -> Result<Vec<u8>, Thrown> {
    file::path_param(args, 1, cx.fname, "table_name")
}

fn not_empty(cx: &Cx, table: &[u8]) -> Result<(), Thrown> {
    if table.is_empty() {
        return Err(value_error(cx, 2, "must not be empty"));
    }
    Ok(())
}

pub(super) fn pg_meta_data(cx: &mut Cx, args: &[Value]) -> R {
    let table = table_name(cx, args)?;
    let conn = fetch_link(cx, args)?;
    not_empty(cx, &table)?;
    let extended = conv::to_bool(&arg(args, 2));
    Ok(meta_data(cx, &conn, &table, extended).map_or(FALSE, Value::Array))
}

// --- php_pgsql_convert -------------------------------------------------------

/// Whether the value is one of a pattern (`php_pgsql_convert_match`).
fn matches(cx: &mut Cx, s: &[u8], pattern: &'static [u8]) -> bool {
    // Check invalid chars for POSIX regex
    if s.iter().any(|b| matches!(b, b'\n' | b'\r' | 0)) {
        return false;
    }
    let fname = cx.fname;
    let r = fixed_pattern_matches(cx.host, fname, pattern, s);
    cx.hold(r).unwrap_or(false)
}

/// `php_pgsql_data_type`, as far as the conversions differ.
#[derive(Clone, Copy, PartialEq)]
enum DataType {
    Bool,
    Int,
    Float {
        money: bool,
    },
    /// Everything that is written as a string, and what php does not know.
    Text,
    UnixTime,
    Inet,
    Timestamp,
    Date,
    Time,
    Interval,
    Bytea,
    MacAddr,
}

/// `php_pgsql_get_data_type`
fn data_type(name: &[u8]) -> DataType {
    match name {
        b"bool" | b"boolean" => DataType::Bool,
        b"oid" | b"int2" | b"smallint" | b"int4" | b"integer" | b"int8" | b"bigint" => {
            DataType::Int
        }
        b"float4" | b"real" | b"float8" | b"double precision" | b"numeric" => {
            DataType::Float { money: false }
        }
        b"money" => DataType::Float { money: true },
        b"abstime" | b"reltime" | b"tinterval" => DataType::UnixTime,
        b"date" => DataType::Date,
        b"time" => DataType::Time,
        b"time with time zone"
        | b"timetz"
        | b"timestamp without time zone"
        | b"timestamp"
        | b"timestamp with time zone"
        | b"timestamptz" => DataType::Timestamp,
        b"interval" => DataType::Interval,
        b"bytea" => DataType::Bytea,
        b"cidr" | b"inet" => DataType::Inet,
        b"macaddr" => DataType::MacAddr,
        _ => DataType::Text,
    }
}

/// `php_pgsql_add_quotes`
fn quoted(s: &[u8]) -> Value {
    Value::str([b"'", s, b"'"].concat())
}

/// Why a value has no conversion.
enum Reason {
    /// Of a wrong type, or not matching.
    Type,
    /// A string that says no boolean.
    Boolean,
    /// A string that is no address.
    Address,
    /// PQescapeStringConn failed.
    Escape,
}

fn convert_value(
    cx: &mut Cx,
    conn: &PgConn,
    ty: DataType,
    (type_name, field): (&[u8], &[u8]),
    val: &Value,
    opt: i64,
) -> Result<Value, Reason> {
    let null = || Ok(Value::str("NULL"));
    let bool = |b| Ok(Value::str(if b { "'t'" } else { "'f'" }));
    // (An exception of the error handler waits: the value is converted.)
    let long = |cx: &mut Cx| {
        let n = zpp::zval_get_long(cx.host, val);
        Ok(Value::Int(cx.hold(n).unwrap_or_else(|| conv::to_int(val))))
    };
    let s = match val {
        Value::Null => return null(),
        Value::Str(s) => s.as_bytes(),
        Value::Bool(b) if ty == DataType::Bool => return bool(*b),
        Value::Int(n) => {
            return match ty {
                DataType::Bool => bool(*n != 0),
                DataType::Int | DataType::Float { .. } | DataType::UnixTime => Ok(Value::Int(*n)),
                DataType::Text | DataType::Bytea => Ok(Value::str(n.to_string())),
                _ => Err(Reason::Type),
            }
        }
        Value::Float(f) => {
            return match ty {
                DataType::Int | DataType::UnixTime => long(cx),
                DataType::Float { .. } => Ok(Value::Float(*f)),
                DataType::Text | DataType::Bytea => {
                    let s = zpp::zval_get_string(cx.host, val);
                    let s = cx.hold(s).unwrap_or_else(|| conv::to_string_bytes(val));
                    Ok(Value::str(s))
                }
                _ => Err(Reason::Type),
            }
        }
        _ => return Err(Reason::Type),
    };
    if s.is_empty() {
        return if ty == DataType::Text && opt & PGSQL_CONV_FORCE_NULL == 0 {
            Ok(Value::str("''"))
        } else {
            null()
        };
    }
    let pattern = match ty {
        DataType::Bool => {
            return match s {
                b"t" | b"T" | b"y" | b"Y" | b"true" | b"True" | b"yes" | b"Yes" | b"1" => {
                    bool(true)
                }
                b"f" | b"F" | b"n" | b"N" | b"false" | b"False" | b"no" | b"No" | b"0" => {
                    bool(false)
                }
                _ => Err(Reason::Boolean),
            }
        }
        DataType::Int => {
            return if matches(cx, s, INTEGER) {
                Ok(val.clone())
            } else {
                Err(Reason::Type)
            }
        }
        DataType::Float { .. } => {
            return if matches(cx, s, FLOAT) {
                Ok(val.clone())
            } else if matches(cx, s, INFINITY) {
                Ok(quoted(s))
            } else {
                Err(Reason::Type)
            }
        }
        // Exotic types are handled as string also. Invalid query fails at
        // execution anyway.
        DataType::Text => {
            // PostgreSQL ignores \0
            let (s, failed) = Conn::escape_string(Some(&conn.c), s);
            return if failed {
                Err(Reason::Escape)
            } else {
                Ok(quoted(&s))
            };
        }
        DataType::UnixTime => {
            return if matches(cx, s, DIGITS) {
                long(cx)
            } else {
                Err(Reason::Type)
            }
        }
        DataType::Inet => {
            return if matches(cx, s, IPV4) || matches(cx, s, IPV6) {
                Ok(quoted(s))
            } else {
                Err(Reason::Address)
            }
        }
        DataType::Bytea => {
            return match Conn::escape_bytea(Some(&conn.c), s) {
                Some(s) => Ok(quoted(&s)),
                None => {
                    let msg = [
                        b"Escaping value failed for ",
                        type_name,
                        b" field (",
                        field,
                        b")",
                    ];
                    cx.docref(crate::E_NOTICE, msg.concat());
                    Err(Reason::Type)
                }
            }
        }
        DataType::Timestamp if s.eq_ignore_ascii_case(b"now()") => {
            return Ok(Value::str("NOW()"));
        }
        DataType::Timestamp => TIMESTAMP,
        DataType::Date => DATE,
        DataType::Time => TIME,
        DataType::Interval => INTERVAL,
        DataType::MacAddr => MACADDR,
    };
    if matches(cx, s, pattern) {
        Ok(quoted(s))
    } else {
        Err(Reason::Type)
    }
}

/// Raises a value's error; one that is pending becomes its previous one.
fn conversion_error(
    cx: &mut Cx,
    ty: DataType,
    (type_name, field): (&[u8], &[u8]),
    val: &Value,
    reason: Reason,
) {
    let start = format!("{}(): Field \"", cx.fname);
    let given = || conv::to_string_bytes(val);
    let mut throw = |class: &'static str, rest: &[&[u8]]| {
        let msg = [&[start.as_bytes()], rest].concat().concat();
        let msg = rhp_values::text::lossless(&msg).into_owned();
        cx.host.set_pending_throw(Thrown::error(class, msg));
    };
    const STRING: &[u8] = b"\" must be of type string|null, ";
    match (reason, ty) {
        (Reason::Escape, _) => {
            let msg = [
                b"String value escaping failed for PostgreSQL '",
                type_name,
                b"' (",
                field,
                b")",
            ];
            cx.docref(crate::E_NOTICE, msg.concat());
            return;
        }
        (Reason::Address, _) => {
            let want = b"\" must be a valid IPv4 or IPv6 address string, \"";
            throw("ValueError", &[field, want, &given(), b"\" given"]);
            return;
        }
        (Reason::Boolean, _) => {
            let want = b"\" must be of type bool, invalid PostgreSQL string boolean value \"";
            throw("ValueError", &[field, want, &given(), b"\" given"]);
        }
        _ => {}
    }
    let value = zpp::zval_value_name(&*cx.host, val);
    let value = value.as_bytes();
    let mut throw = |rest: &[&[u8]]| {
        let msg = [&[start.as_bytes()], rest].concat().concat();
        let msg = rhp_values::text::lossless(&msg).into_owned();
        cx.host.set_pending_throw(Thrown::error("TypeError", msg));
    };
    match ty {
        DataType::Bool => {
            let want = b"\" must be of type string|null|int|bool, ";
            throw(&[field, want, type_name, b" given"]);
        }
        DataType::Int => throw(&[
            field,
            b"\" must be of type int|null, ",
            type_name,
            b" given",
        ]),
        DataType::Float { money } => {
            let name: &[u8] = if money { b"money" } else { b"float" };
            let want = b"\" must be of type ";
            throw(&[name, want, field, b"|int|null, ", type_name, b" given"]);
        }
        DataType::UnixTime => throw(&[field, b"\" must be of type int|null, ", value, b" given"]),
        DataType::Inet => {
            throw(&[field, b"\" must be of type string|null, given ", value]);
        }
        _ => throw(&[field, STRING, type_name, b" given"]),
    }
}

/// `php_pgsql_convert`
fn convert(
    cx: &mut Cx,
    conn: &PgConn,
    table: &[u8],
    values: &PhpArray,
    opt: i64,
) -> Result<PhpArray, Failure> {
    let meta = meta_data(cx, conn, table, false)?;
    let mut result = PhpArray::new();
    for (field, val) in values.iter() {
        let val = &rhp_values::ops::deref(val);
        let ArrayKey::Str(field) = field else {
            no_string_key(cx);
            return Err(Failure);
        };
        let field = field.as_bytes();
        let Some(Value::Array(def)) = meta.get(&ArrayKey::from_bytes(field)) else {
            cx.docref(
                crate::E_NOTICE,
                [b"Invalid field name (", field, b") in values"].concat(),
            );
            return Err(Failure);
        };
        if let Value::Array(_) | Value::Object(_) | Value::Resource(_) = val {
            let e = Thrown::type_error(format!(
                "Values must be of type string|int|float|bool|null, {} given",
                zpp::zval_value_name(&*cx.host, val)
            ));
            cx.host.set_pending_throw(e);
            return Err(Failure);
        }
        let def = |k: &str| def.get(&ArrayKey::from_bytes(k.as_bytes()));
        let is = |k: &str| matches!(def(k), Some(Value::Bool(true)));
        let type_name = def("type").map_or_else(Vec::new, conv::to_string_bytes);
        let ty = if is("is enum") {
            // enums need to be treated like strings
            DataType::Text
        } else {
            data_type(&type_name)
        };
        let names = (&type_name[..], field);
        let new_val = match convert_value(cx, conn, ty, names, val, opt) {
            Ok(v) => v,
            Err(reason) => {
                conversion_error(cx, ty, names, val, reason);
                return Err(Failure);
            }
        };
        // PGSQL_CONV_CHECK_IGNORE
        if matches!(&new_val, Value::Str(s) if s.as_bytes() == b"NULL") {
            // if new_value is string "NULL" and field has default value,
            // remove element to use default value
            if opt & PGSQL_CONV_IGNORE_DEFAULT == 0 && is("has default") {
                continue;
            }
            // raise error if it's not null and cannot be ignored
            if opt & PGSQL_CONV_IGNORE_NOT_NULL == 0 && is("not null") {
                let msg = [b"Detected NULL for 'NOT NULL' field '", field, b"'"];
                cx.docref(crate::E_NOTICE, msg.concat());
                conversion_error(cx, ty, names, val, Reason::Type);
                return Err(Failure);
            }
        }
        if identifier_is_escaped(field) {
            // (zend_hash_update: the key stays a string)
            result.insert(ArrayKey::Str(PhpStr::from_slice(field)), new_val);
            continue;
        }
        let Some(escaped) = conn.c.escape_quoted(field, true) else {
            let msg = [b"Escaping field '", field, b"' failed"];
            cx.docref(crate::E_NOTICE, msg.concat());
            return Err(Failure);
        };
        result.insert(ArrayKey::from_bytes(&escaped), new_val);
    }
    Ok(result)
}

/// `_php_pgsql_identifier_is_escaped`
fn identifier_is_escaped(id: &[u8]) -> bool {
    // Handle edge case. Cannot be a escaped string
    if id.len() <= 2 || !id.starts_with(b"\"") || !id.ends_with(b"\"") {
        return false;
    }
    // Detect wrong format of " inside of escaped string
    let mut i = 1;
    while i < id.len() - 1 {
        if id[i] == b'"' {
            i += 1;
            if id[i] != b'"' || i == id.len() - 1 {
                return false;
            }
        }
        i += 1;
    }
    true
}

fn unhandled_results(cx: &mut Cx, conn: &PgConn) {
    if flush_query(cx, conn) != 0 {
        cx.docref(
            crate::E_NOTICE,
            "Detected unhandled result(s) in connection",
        );
    }
}

pub(super) fn pg_convert(cx: &mut Cx, args: &[Value]) -> R {
    let table = table_name(cx, args)?;
    let values = array(cx, args, 2)?;
    let option = long(args, 3, 0);
    not_empty(cx, &table)?;
    if option & !PGSQL_CONV_OPTS != 0 {
        let msg = "must be a valid bit mask of PGSQL_CONV_IGNORE_DEFAULT, \
                   PGSQL_CONV_FORCE_NULL, and PGSQL_CONV_IGNORE_NOT_NULL";
        return Err(value_error(cx, 4, msg));
    }
    let conn = fetch_link(cx, args)?;
    unhandled_results(cx, &conn);
    Ok(convert(cx, &conn, &table, &values, option).map_or(FALSE, Value::Array))
}

// --- the SQL -----------------------------------------------------------------

/// `do_exec` of a command, whose error is a warning.
fn do_exec(cx: &mut Cx, conn: &PgConn, query: &[u8]) -> bool {
    let res = conn.exec(cx, query);
    if res.status() == sys::PGRES_COMMAND_OK {
        return true;
    }
    cx.warn(res.error_message());
    false
}

/// `build_tablename`
fn build_tablename(
    cx: &mut Cx,
    query: &mut Vec<u8>,
    conn: &PgConn,
    table: &[u8],
) -> Result<(), Failure> {
    // schema.table should be "schema"."table"
    for (i, part) in table.splitn(2, |&b| b == b'.').enumerate() {
        if i > 0 {
            query.push(b'.');
        }
        if identifier_is_escaped(part) {
            query.extend_from_slice(part);
            continue;
        }
        let Some(escaped) = conn.c.escape_quoted(part, true) else {
            let msg = [b"Failed to escape table name '", table, b"'"];
            cx.docref(crate::E_NOTICE, msg.concat());
            return Err(Failure);
        };
        query.extend_from_slice(&escaped);
    }
    Ok(())
}

fn no_string_key(cx: &mut Cx) {
    let msg = "Array of values must be an associative array with string keys";
    cx.host.set_pending_throw(Thrown::error("ValueError", msg));
}

/// A field's name in the SQL.
fn append_field(
    cx: &mut Cx,
    query: &mut Vec<u8>,
    conn: &PgConn,
    field: &ArrayKey,
    opt: i64,
) -> Result<(), Failure> {
    let ArrayKey::Str(field) = field else {
        no_string_key(cx);
        return Err(Failure);
    };
    let field = field.as_bytes();
    if opt & PGSQL_DML_ESCAPE == 0 {
        query.extend_from_slice(field);
        return Ok(());
    }
    let Some(escaped) = conn.c.escape_quoted(field, true) else {
        let msg = [b"Failed to escape field '", field, b"'"];
        cx.docref(crate::E_NOTICE, msg.concat());
        return Err(Failure);
    };
    query.extend_from_slice(&escaped);
    Ok(())
}

/// A value in the SQL.
fn append_value(
    cx: &mut Cx,
    query: &mut Vec<u8>,
    conn: &PgConn,
    (field, val): (&ArrayKey, &Value),
    opt: i64,
) -> Result<(), Failure> {
    match val {
        Value::Str(s) if opt & PGSQL_DML_ESCAPE != 0 => {
            let (escaped, failed) = Conn::escape_string(Some(&conn.c), s.as_bytes());
            if failed {
                let field = match field {
                    ArrayKey::Str(s) => s.as_bytes(),
                    ArrayKey::Int(_) => b"",
                };
                let msg = [b"Failed to escape field '", field, b"' value"];
                cx.docref(crate::E_NOTICE, msg.concat());
                return Err(Failure);
            }
            query.push(b'\'');
            query.extend_from_slice(&escaped);
            query.push(b'\'');
        }
        Value::Str(s) => query.extend_from_slice(s.as_bytes()),
        Value::Int(n) => query.extend_from_slice(n.to_string().as_bytes()),
        Value::Float(f) => query.extend_from_slice(&zend_gcvt(*f, 6, b'E')),
        Value::Null => query.extend_from_slice(b"NULL"),
        val => {
            let e = Thrown::type_error(format!(
                "Value must be of type string|int|float|null, {} given",
                zpp::zval_value_name(&*cx.host, val)
            ));
            cx.host.set_pending_throw(e);
            return Err(Failure);
        }
    }
    Ok(())
}

/// The values to write: converted, unless an option says not to.
fn converted(
    cx: &mut Cx,
    conn: &PgConn,
    table: &[u8],
    values: PhpArray,
    opt: i64,
) -> Result<PhpArray, Failure> {
    if opt & (PGSQL_DML_NO_CONV | PGSQL_DML_ESCAPE) != 0 {
        return Ok(values);
    }
    convert(cx, conn, table, &values, opt & PGSQL_CONV_OPTS)
}

/// The SQL of `php_pgsql_insert`.
fn insert_sql(
    cx: &mut Cx,
    conn: &PgConn,
    table: &[u8],
    values: PhpArray,
    opt: i64,
) -> Result<Vec<u8>, Failure> {
    let mut query = b"INSERT INTO ".to_vec();
    if values.is_empty() {
        build_tablename(cx, &mut query, conn, table)?;
        query.extend_from_slice(b" DEFAULT VALUES");
        return Ok(query);
    }
    let values = converted(cx, conn, table, values, opt)?;
    build_tablename(cx, &mut query, conn, table)?;
    query.extend_from_slice(b" (");
    for (field, _) in values.iter() {
        append_field(cx, &mut query, conn, &field, opt)?;
        query.push(b',');
    }
    query.pop();
    query.extend_from_slice(b") VALUES (");
    for (field, val) in values.iter() {
        append_value(cx, &mut query, conn, (&field, val), opt)?;
        query.push(b',');
    }
    // Remove the trailing ","
    query.pop();
    query.extend_from_slice(b");");
    Ok(query)
}

pub(super) fn pg_insert(cx: &mut Cx, args: &[Value]) -> R {
    let table = table_name(cx, args)?;
    let values = array(cx, args, 2)?;
    let option = long(args, 3, PGSQL_DML_EXEC);
    not_empty(cx, &table)?;
    let valid = PGSQL_CONV_OPTS
        | PGSQL_DML_NO_CONV
        | PGSQL_DML_EXEC
        | PGSQL_DML_ASYNC
        | PGSQL_DML_STRING
        | PGSQL_DML_ESCAPE;
    if option & !valid != 0 {
        let msg = "must be a valid bit mask of PGSQL_CONV_IGNORE_DEFAULT, PGSQL_CONV_FORCE_NULL, \
                   PGSQL_CONV_IGNORE_NOT_NULL, PGSQL_DML_NO_CONV, PGSQL_DML_ESCAPE, \
                   PGSQL_DML_EXEC, PGSQL_DML_ASYNC, and PGSQL_DML_STRING";
        return Err(value_error(cx, 4, msg));
    }
    let conn = fetch_link(cx, args)?;
    unhandled_results(cx, &conn);
    let Ok(sql) = insert_sql(cx, &conn, &table, values, option) else {
        return Ok(FALSE);
    };
    // (do_exec does not get to see PGSQL_DML_ASYNC.)
    let done = option & PGSQL_DML_ASYNC != 0 && do_exec(cx, &conn, &sql);
    if option & PGSQL_DML_EXEC != 0 {
        // return object when executed
        return run(cx, &conn, |c| c.exec(&sql));
    }
    Ok(if option & PGSQL_DML_STRING != 0 {
        Value::str(sql)
    } else {
        Value::Bool(done)
    })
}

/// `build_assignment_string`
fn build_assignment_string(
    cx: &mut Cx,
    query: &mut Vec<u8>,
    conn: &PgConn,
    values: &PhpArray,
    where_cond: bool,
    opt: i64,
) -> Result<(), Failure> {
    let pad: &[u8] = if where_cond { b" AND " } else { b"," };
    for (field, val) in values.iter() {
        append_field(cx, query, conn, &field, opt)?;
        let is = where_cond
            && match val {
                Value::Bool(_) => true,
                Value::Str(s) => s.as_bytes() == b"NULL",
                _ => false,
            };
        query.extend_from_slice(if is { b" IS " } else { b"=" });
        append_value(cx, query, conn, (&field, val), opt)?;
        query.extend_from_slice(pad);
    }
    query.truncate(query.len().saturating_sub(pad.len()));
    Ok(())
}

/// The SQL of `php_pgsql_update`.
fn update_sql(
    cx: &mut Cx,
    conn: &PgConn,
    table: &[u8],
    (values, ids): (PhpArray, PhpArray),
    opt: i64,
) -> Result<Vec<u8>, Failure> {
    if values.is_empty() || ids.is_empty() {
        return Err(Failure);
    }
    let values = converted(cx, conn, table, values, opt)?;
    let ids = converted(cx, conn, table, ids, opt)?;
    let mut query = b"UPDATE ".to_vec();
    build_tablename(cx, &mut query, conn, table)?;
    query.extend_from_slice(b" SET ");
    build_assignment_string(cx, &mut query, conn, &values, false, opt)?;
    query.extend_from_slice(b" WHERE ");
    build_assignment_string(cx, &mut query, conn, &ids, true, opt)?;
    query.push(b';');
    Ok(query)
}

/// The end of pg_update() and pg_delete().
fn finish(cx: &mut Cx, conn: &PgConn, sql: Result<Vec<u8>, Failure>, option: i64) -> R {
    let Ok(sql) = sql else {
        return Ok(FALSE);
    };
    let done = option & PGSQL_DML_EXEC != 0 && do_exec(cx, conn, &sql);
    Ok(if option & PGSQL_DML_STRING != 0 {
        Value::str(sql)
    } else {
        Value::Bool(done)
    })
}

pub(super) fn pg_update(cx: &mut Cx, args: &[Value]) -> R {
    let table = table_name(cx, args)?;
    let (values, ids) = (array(cx, args, 2)?, array(cx, args, 3)?);
    let option = long(args, 4, PGSQL_DML_EXEC);
    not_empty(cx, &table)?;
    let valid =
        PGSQL_CONV_OPTS | PGSQL_DML_NO_CONV | PGSQL_DML_EXEC | PGSQL_DML_STRING | PGSQL_DML_ESCAPE;
    if option & !valid != 0 {
        let msg = "must be a valid bit mask of PGSQL_CONV_IGNORE_DEFAULT, PGSQL_CONV_FORCE_NULL, \
                   PGSQL_CONV_IGNORE_NOT_NULL, PGSQL_DML_NO_CONV, PGSQL_DML_ESCAPE, \
                   PGSQL_DML_EXEC, and PGSQL_DML_STRING";
        return Err(value_error(cx, 5, msg));
    }
    let conn = fetch_link(cx, args)?;
    unhandled_results(cx, &conn);
    let sql = update_sql(cx, &conn, &table, (values, ids), option);
    finish(cx, &conn, sql, option)
}

/// The SQL of `php_pgsql_delete`.
fn delete_sql(
    cx: &mut Cx,
    conn: &PgConn,
    table: &[u8],
    ids: PhpArray,
    opt: i64,
) -> Result<Vec<u8>, Failure> {
    if ids.is_empty() {
        return Err(Failure);
    }
    let ids = converted(cx, conn, table, ids, opt)?;
    let mut query = b"DELETE FROM ".to_vec();
    build_tablename(cx, &mut query, conn, table)?;
    query.extend_from_slice(b" WHERE ");
    build_assignment_string(cx, &mut query, conn, &ids, true, opt)?;
    query.push(b';');
    Ok(query)
}

pub(super) fn pg_delete(cx: &mut Cx, args: &[Value]) -> R {
    let table = table_name(cx, args)?;
    let ids = array(cx, args, 2)?;
    let option = long(args, 3, PGSQL_DML_EXEC);
    not_empty(cx, &table)?;
    let valid = PGSQL_CONV_FORCE_NULL
        | PGSQL_DML_NO_CONV
        | PGSQL_DML_EXEC
        | PGSQL_DML_STRING
        | PGSQL_DML_ESCAPE;
    if option & !valid != 0 {
        let msg = "must be a valid bit mask of PGSQL_CONV_FORCE_NULL, PGSQL_DML_NO_CONV, \
                   PGSQL_DML_ESCAPE, PGSQL_DML_EXEC, and PGSQL_DML_STRING";
        return Err(value_error(cx, 4, msg));
    }
    let conn = fetch_link(cx, args)?;
    unhandled_results(cx, &conn);
    let sql = delete_sql(cx, &conn, &table, ids, option);
    finish(cx, &conn, sql, option)
}

/// `php_pgsql_select`: the rows and the SQL.
fn select(
    cx: &mut Cx,
    conn: &PgConn,
    table: &[u8],
    ids: PhpArray,
    (opt, result_type): (i64, i64),
) -> Result<(PhpArray, Vec<u8>), Failure> {
    let ids = if ids.is_empty() {
        None
    } else {
        Some(converted(cx, conn, table, ids, opt)?)
    };
    let mut query = b"SELECT * FROM ".to_vec();
    build_tablename(cx, &mut query, conn, table)?;
    if let Some(ids) = ids {
        query.extend_from_slice(b" WHERE ");
        build_assignment_string(cx, &mut query, conn, &ids, true, opt)?;
    }
    query.push(b';');
    let res = conn.exec(cx, &query);
    if res.status() != sys::PGRES_TUPLES_OK {
        let msg = [b"Failed to execute '", &query[..], b"'"];
        cx.docref(crate::E_NOTICE, msg.concat());
        return Err(Failure);
    }
    Ok((result2array(&res, result_type), query))
}

pub(super) fn pg_select(cx: &mut Cx, args: &[Value]) -> R {
    let table = table_name(cx, args)?;
    let ids = match args.get(2) {
        Some(_) => array(cx, args, 2)?,
        None => PhpArray::new(),
    };
    let option = long(args, 3, PGSQL_DML_EXEC);
    let result_type = long(args, 4, PGSQL_ASSOC);
    not_empty(cx, &table)?;
    let valid = PGSQL_CONV_FORCE_NULL
        | PGSQL_DML_NO_CONV
        | PGSQL_DML_EXEC
        | PGSQL_DML_ASYNC
        | PGSQL_DML_STRING
        | PGSQL_DML_ESCAPE;
    if option & !valid != 0 {
        let msg = "must be a valid bit mask of PGSQL_CONV_FORCE_NULL, PGSQL_DML_NO_CONV, \
                   PGSQL_DML_ESCAPE, PGSQL_DML_EXEC, PGSQL_DML_ASYNC, and PGSQL_DML_STRING";
        return Err(value_error(cx, 4, msg));
    }
    if result_type & PGSQL_BOTH == 0 {
        let msg = "must be one of PGSQL_ASSOC, PGSQL_NUM, or PGSQL_BOTH";
        return Err(value_error(cx, 5, msg));
    }
    let conn = fetch_link(cx, args)?;
    unhandled_results(cx, &conn);
    let Ok((rows, sql)) = select(cx, &conn, &table, ids, (option, result_type)) else {
        return Ok(FALSE);
    };
    Ok(if option & PGSQL_DML_STRING != 0 {
        Value::str(sql)
    } else {
        Value::Array(rows)
    })
}

// --- the regexes of `PGG(regexes)` -------------------------------------------

const INTEGER: &[u8] = b"#^([+-]{0,1}[0-9]+)$#n";
const FLOAT: &[u8] = b"#^[-+]?[0-9]*\\.?[0-9]+([eE][-+]?[0-9]+)?$#n";
const INFINITY: &[u8] = b"#^[+-]{0,1}(inf)(inity){0,1}$#ni";
const DIGITS: &[u8] = b"#^[0-9]+$#n";
const IPV4: &[u8] = b"#^((25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])\\.){3,3}(25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])(\\/[0-9]{1,3})?$#n";
const IPV6: &[u8] = b"#^(([0-9a-fA-F]{1,4}:){7,7}[0-9a-fA-F]{1,4}|([0-9a-fA-F]{1,4}:){1,7}:|([0-9a-fA-F]{1,4}:){1,6}:[0-9a-fA-F]{1,4}|([0-9a-fA-F]{1,4}:){1,5}(:[0-9a-fA-F]{1,4}){1,2}|([0-9a-fA-F]{1,4}:){1,4}(:[0-9a-fA-F]{1,4}){1,3}|([0-9a-fA-F]{1,4}:){1,3}(:[0-9a-fA-F]{1,4}){1,4}|([0-9a-fA-F]{1,4}:){1,2}(:[0-9a-fA-F]{1,4}){1,5}|[0-9a-fA-F]{1,4}:((:[0-9a-fA-F]{1,4}){1,6})|:((:[0-9a-fA-F]{1,4}){1,7}|:)|fe80:(:[0-9a-fA-F]{0,4}){0,4}%[0-9a-zA-Z]{1,}|::(ffff(:0{1,4}){0,1}:){0,1}((25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])\\.){3,3}(25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])|([0-9a-fA-F]{1,4}:){1,4}:((25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9])\\.){3,3}(25[0-5]|(2[0-4]|1{0,1}[0-9]){0,1}[0-9]))(\\/[0-9]{1,3})?$#n";
const TIMESTAMP: &[u8] = b"#^([0-9]{4}[/-][0-9]{1,2}[/-][0-9]{1,2})(([ \\t]+|T)(([0-9]{1,2}:[0-9]{1,2}){1}(:[0-9]{1,2}){0,1}(\\.[0-9]+){0,1}([ \\t]*([+-][0-9]{1,4}(:[0-9]{1,2}){0,1}|[-a-zA-Z_/+]{1,50})){0,1})){0,1}$#ni";
const DATE: &[u8] = b"#^([0-9]{4}[/-][0-9]{1,2}[/-][0-9]{1,2})$#ni";
const TIME: &[u8] = b"#^(([0-9]{1,2}:[0-9]{1,2}){1}(:[0-9]{1,2}){0,1}){0,1}$#ni";
const INTERVAL: &[u8] = b"#^(@?[ \\t]+)?((([-+]?[ \\t]+)?[0-9]+(\\.[0-9]*)?[ \\t]*(millenniums|millennia|millennium|mil|mils|centuries|century|cent|c|decades|decade|dec|decs|years|year|y|months|month|mon|weeks|week|w|days|day|d|hours|hour|hr|hrs|h|minutes|minute|mins|min|m|seconds|second|secs|sec|s))+|((([-+]?[ \\t]+)?[0-9]+(\\.[0-9]*)?[ \\t]*(millenniums|millennia|millennium|mil|mils|centuries|century|cent|c|decades|decade|dec|decs|years|year|y|months|month|mon|weeks|week|w|days|day|d))+([-+]?[ \\t]+([0-9]+[ \\t]+)+(([0-9]{1,2}:){0,2}[0-9]{0,2}))?))([ \\t]+ago)?$#ni";
const MACADDR: &[u8] = b"#^([0-9a-f]{2,2}:){5,5}[0-9a-f]{2,2}$#ni";
