//! The functions of a result.

use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, PhpArray, PhpStr, Value};

use super::connection::atoi;
use super::libpq::{c_string, Res};
use super::*;

const FALSE: Value = Value::Bool(false);
const TRUE: Value = Value::Bool(true);

pub(super) fn pg_num_rows(cx: &mut Cx, args: &[Value]) -> R {
    Ok(Value::Int(fetch_result(cx, args)?.1.ntuples().into()))
}

pub(super) fn pg_num_fields(cx: &mut Cx, args: &[Value]) -> R {
    Ok(Value::Int(fetch_result(cx, args)?.1.nfields().into()))
}

pub(super) fn pg_affected_rows(cx: &mut Cx, args: &[Value]) -> R {
    let (_, res) = fetch_result(cx, args)?;
    Ok(Value::Int((res.cmd_tuples() as i32).into()))
}

pub(super) fn pg_result_memory_size(cx: &mut Cx, args: &[Value]) -> R {
    let (_, res) = fetch_result(cx, args)?;
    Ok(Value::Int(res.memory_size() as i64))
}

fn oid(oid: Oid) -> Value {
    Value::Int(oid.into())
}

/// A field number zpp has checked, of argument 2.
fn field_number(cx: &Cx, args: &[Value], res: &Res) -> Result<i32, Thrown> {
    let field = long(args, 1, 0);
    if field < 0 {
        return Err(value_error(cx, 2, "must be greater than or equal to 0"));
    }
    if field >= res.nfields().into() {
        return Err(value_error(
            cx,
            2,
            "must be less than the number of fields for this result set",
        ));
    }
    Ok(field as i32)
}

pub(super) fn pg_field_table(cx: &mut Cx, args: &[Value]) -> R {
    let (slot, res) = fetch_result(cx, args)?;
    let field = field_number(cx, args, &res)?;
    let table = res.ftable(field);
    if table == 0 {
        return Ok(FALSE);
    }
    if conv::to_bool(&arg(args, 2)) {
        return Ok(oid(table));
    }
    if let Some(name) = pgg(|g| g.table_oids.borrow().get(&table).cloned()) {
        return Ok(Value::Str(name));
    }
    // Not found, lookup by querying PostgreSQL system tables
    let query = format!("select relname from pg_class where oid={table}");
    let tmp = slot.conn.exec(cx, query.as_bytes());
    if tmp.status() != sys::PGRES_TUPLES_OK || tmp.ntuples() == 0 {
        return Ok(FALSE);
    }
    let name = PhpStr::from_slice(tmp.value(0, 0));
    pgg(|g| g.table_oids.borrow_mut().insert(table, name.clone()));
    Ok(Value::Str(name))
}

/// `get_field_name`
fn type_name(cx: &mut Cx, conn: &PgConn, ty: Oid) -> PhpStr {
    let known = || pgg(|g| g.field_oids.borrow().get(&ty).cloned());
    if let Some(name) = known() {
        return name;
    }
    let res = conn.exec(cx, b"select oid,typname from pg_type");
    if res.status() != sys::PGRES_TUPLES_OK {
        return PhpStr::from_slice(b"");
    }
    let (oid_offset, name_offset) = (res.fnumber(b"oid"), res.fnumber(b"typname"));
    pgg(|g| {
        let mut oids = g.field_oids.borrow_mut();
        for i in 0..res.ntuples() {
            let oid = crate::c_atol(res.value(i, oid_offset)) as Oid;
            oids.insert(oid, PhpStr::from_slice(res.value(i, name_offset)));
        }
    });
    known().unwrap_or_else(|| PhpStr::from_slice(b""))
}

pub(super) fn pg_field_name(cx: &mut Cx, args: &[Value]) -> R {
    let (_, res) = fetch_result(cx, args)?;
    let field = field_number(cx, args, &res)?;
    Ok(Value::str(res.fname(field).unwrap_or_default()))
}

pub(super) fn pg_field_size(cx: &mut Cx, args: &[Value]) -> R {
    let (_, res) = fetch_result(cx, args)?;
    let field = field_number(cx, args, &res)?;
    Ok(Value::Int(res.fsize(field).into()))
}

pub(super) fn pg_field_type(cx: &mut Cx, args: &[Value]) -> R {
    let (slot, res) = fetch_result(cx, args)?;
    let field = field_number(cx, args, &res)?;
    Ok(Value::Str(type_name(cx, &slot.conn, res.ftype(field))))
}

pub(super) fn pg_field_type_oid(cx: &mut Cx, args: &[Value]) -> R {
    let (_, res) = fetch_result(cx, args)?;
    let field = field_number(cx, args, &res)?;
    Ok(oid(res.ftype(field)))
}

pub(super) fn pg_field_num(cx: &mut Cx, args: &[Value]) -> R {
    let (_, res) = fetch_result(cx, args)?;
    Ok(Value::Int(res.fnumber(&bytes(args, 1)).into()))
}

/// The row and the field of pg_fetch_result(), pg_field_prtlen() and
/// pg_field_is_null().
struct Cell2 {
    res: Rc<Res>,
    row: i32,
    field: i32,
}

/// Parses `(result, [row,] field)`; `None` when the row is not there.
/// `nullable_row`: the function is not one of the aliases of old, which
/// take no null and are deprecated themselves.
fn cell(
    cx: &mut Cx,
    args: &[Value],
    nullable_row: bool,
    fetch: bool,
) -> Result<Option<Cell2>, Thrown> {
    let two = args.len() == 2;
    if two && nullable_row {
        let msg = format!(
            "Calling {}() with 2 arguments is deprecated, use the 3-parameter signature \
             with a null $row parameter instead",
            cx.fname
        );
        cx.host
            .emit_diagnostic(crate::E_DEPRECATED, msg.as_bytes())?;
    }
    result_slot(cx, args)?;
    let row = match arg(args, 1) {
        _ if two => None,
        Value::Null if nullable_row => None,
        _ if nullable_row => match int(cx, args, 1) {
            Ok(n) => Some(n),
            Err(_) => return Err(type_error(cx, args, 1, "?int")),
        },
        _ => Some(int(cx, args, 1)?),
    };
    // Z_PARAM_STR_OR_LONG
    let at = args.len() - 1;
    let field = match arg(args, at) {
        v @ (Value::Str(_) | Value::Int(_)) => v,
        // (the stub gives this one a type: the deprecation is out)
        Value::Null if !two => Value::Int(0),
        _ => match string_or_long(cx, args, at)? {
            Some(v) => v,
            None => return Err(type_error(cx, args, at, "string|int")),
        },
    };
    let (slot, res) = fetch_result(cx, args)?;
    let row = match row {
        None => {
            if slot.row.get() < 0 {
                slot.row.set(0);
            }
            let row = slot.row.get();
            if row >= res.ntuples() {
                return Ok(None);
            }
            if fetch {
                slot.row.set(row + 1);
            }
            row
        }
        Some(row) => {
            if row < 0 {
                return Err(value_error(cx, 2, "must be greater than or equal to 0"));
            }
            if row >= res.ntuples().into() {
                cannot_jump(cx, args, row);
                return Ok(None);
            }
            row as i32
        }
    };
    // field_arg_to_offset
    let n = args.len();
    let wrong = |msg: &str| {
        // Avoid displaying the argument name, as the signature is overloaded
        // and the name might not line up.
        Err(Thrown::error(
            "ValueError",
            format!("Argument #{n} must be {msg}"),
        ))
    };
    let field = match &field {
        Value::Str(name) => match res.fnumber(name.as_bytes()) {
            f if f < 0 => return wrong("a field name from this result set"),
            f => f,
        },
        v => match conv::to_int(v) {
            f if f < 0 => return wrong("greater than or equal to 0"),
            f if f >= res.nfields().into() => {
                return wrong("less than the number of fields for this result set")
            }
            f => f as i32,
        },
    };
    Ok(Some(Cell2 { res, row, field }))
}

/// `Z_PARAM_STR_OR_LONG` of an argument that is neither.
fn string_or_long(cx: &mut Cx, args: &[Value], i: usize) -> Result<Option<Value>, Thrown> {
    if cx.host.arg_uses_strict_types() {
        return Ok(None);
    }
    Ok(match arg(args, i) {
        // zend_parse_arg_long_weak goes first.
        Value::Float(f) if !(f.is_finite() && crate::zend::operators::fits_long(f)) => {
            quiet_string(cx, args, i)?.map(Value::str)
        }
        Value::Float(_) | Value::Bool(_) | Value::Null => Some(Value::Int(int(cx, args, i)?)),
        _ => quiet_string(cx, args, i)?.map(Value::str),
    })
}

fn cannot_jump(cx: &mut Cx, args: &[Value], row: i64) {
    // (`Z_LVAL_P(result)`: php prints the address of the object.)
    let index = match object_handlers::object_of(&arg(args, 0)) {
        Some(h) => Rc::as_ptr(&h).cast::<u8>() as usize,
        None => 0,
    };
    cx.warn(format!(
        "Unable to jump to row {row} on PostgreSQL result index {index}"
    ));
}

pub(super) fn pg_fetch_result(cx: &mut Cx, args: &[Value]) -> R {
    let nullable = cx.fname == "pg_fetch_result";
    let Some(c) = cell(cx, args, nullable, true)? else {
        return Ok(FALSE);
    };
    if c.res.is_null_at(c.row, c.field) {
        return Ok(Value::Null);
    }
    Ok(Value::str(c.res.value(c.row, c.field)))
}

/// `php_pgsql_data_info`
fn data_length(cx: &mut Cx, args: &[Value], nullable: bool) -> R {
    let c = cell(cx, args, nullable, false)?;
    Ok(c.map_or(FALSE, |c| {
        Value::Int(c.res.value(c.row, c.field).len() as i64)
    }))
}

fn data_is_null(cx: &mut Cx, args: &[Value], nullable: bool) -> R {
    let c = cell(cx, args, nullable, false)?;
    Ok(c.map_or(FALSE, |c| {
        Value::Int(c.res.is_null_at(c.row, c.field).into())
    }))
}

pub(super) fn pg_field_prtlen(cx: &mut Cx, args: &[Value]) -> R {
    data_length(cx, args, true)
}

pub(super) fn pg_fieldprtlen(cx: &mut Cx, args: &[Value]) -> R {
    data_length(cx, args, false)
}

pub(super) fn pg_field_is_null(cx: &mut Cx, args: &[Value]) -> R {
    data_is_null(cx, args, true)
}

pub(super) fn pg_fieldisnull(cx: &mut Cx, args: &[Value]) -> R {
    data_is_null(cx, args, false)
}

/// One row. `packed`: php_pgsql_result2array, which puts the name before
/// the number.
fn row_array(res: &Res, row: i32, result_type: i64, name_first: bool) -> PhpArray {
    let mut out = PhpArray::new();
    for i in 0..res.nfields() {
        let v = if res.is_null_at(row, i) {
            Value::Null
        } else {
            let v = res.value(row, i);
            // (its strlen)
            let end = memchr::memchr(0, v).unwrap_or(v.len());
            Value::str(&v[..end])
        };
        let named = |out: &mut PhpArray, v| {
            if result_type & PGSQL_ASSOC != 0 {
                out.insert(ArrayKey::from_bytes(res.fname(i).unwrap_or_default()), v);
            }
        };
        if name_first {
            named(&mut out, v.clone());
            if result_type & PGSQL_NUM != 0 {
                out.push(v);
            }
        } else {
            if result_type & PGSQL_NUM != 0 {
                out.insert(ArrayKey::Int(i.into()), v.clone());
            }
            named(&mut out, v);
        }
    }
    out
}

/// `php_pgsql_result2array`
pub(super) fn result2array(res: &Res, result_type: i64) -> PhpArray {
    let mut out = PhpArray::with_capacity(res.ntuples() as usize);
    rhp_values::mem::hard_limited(|| {
        for row in 0..res.ntuples() {
            out.push(Value::Array(row_array(res, row, result_type, true)));
            if rhp_values::mem::hard_oom_pending() {
                break;
            }
        }
    });
    out
}

/// `php_pgsql_fetch_hash`: `None` is false, or a pending exception.
fn fetch_hash(cx: &mut Cx, args: &[Value], result_type: i64) -> Result<Option<PhpArray>, Thrown> {
    let row = match arg(args, 1) {
        Value::Null => None,
        v => Some(conv::to_int(&v)),
    };
    if row.is_some_and(|r| r < 0) {
        return Err(value_error(cx, 2, "must be greater than or equal to 0"));
    }
    if result_type & PGSQL_BOTH == 0 {
        let msg = "must be one of PGSQL_ASSOC, PGSQL_NUM, or PGSQL_BOTH";
        return Err(value_error(cx, 3, msg));
    }
    let (slot, res) = fetch_result(cx, args)?;
    let row = match row {
        Some(row) => {
            if row >= res.ntuples().into() {
                cannot_jump(cx, args, row);
                return Ok(None);
            }
            slot.row.set(row as i32);
            row as i32
        }
        // If 2nd param is NULL, use internal row counter to access next row
        None => {
            let row = slot.row.get();
            if !(0..res.ntuples()).contains(&row) {
                return Ok(None);
            }
            slot.row.set(row + 1);
            row
        }
    };
    Ok(Some(row_array(&res, row, result_type, false)))
}

fn row(cx: &mut Cx, args: &[Value], result_type: i64) -> R {
    Ok(fetch_hash(cx, args, result_type)?.map_or(FALSE, Value::Array))
}

pub(super) fn pg_fetch_row(cx: &mut Cx, args: &[Value]) -> R {
    row(cx, args, long(args, 2, PGSQL_NUM))
}

pub(super) fn pg_fetch_assoc(cx: &mut Cx, args: &[Value]) -> R {
    row(cx, args, PGSQL_ASSOC)
}

pub(super) fn pg_fetch_array(cx: &mut Cx, args: &[Value]) -> R {
    row(cx, args, long(args, 2, PGSQL_BOTH))
}

pub(super) fn pg_fetch_object(cx: &mut Cx, args: &[Value]) -> R {
    let class = match args.get(2) {
        Some(v) => zpp::class_param(cx.host, v, (cx.fname, 3, "class"), None, false)?,
        None => None,
    }
    .unwrap_or_else(|| b"stdClass".to_vec());
    let ctor_params = match args.get(3) {
        Some(_) => array(cx, args, 3)?,
        None => PhpArray::new(),
    };
    let std_class = class == b"stdClass";
    let id = cx.host.resolve_class(&class);
    // Rows are fetched in a loop, so the last class is kept.
    let mut plain = true;
    if let Some(id) = id.filter(|_| !std_class) {
        plain = match pgg(|g| g.fetch_class.get()) {
            Some((known, plain)) if known == id => plain,
            _ => {
                let Some(plain) = crate::ext::mysqli::instantiable(cx.host, id, &class)? else {
                    let kind = match cx.host.class_kind(id) {
                        Some(rhp_values::ClassKind::Interface) => "interface",
                        Some(rhp_values::ClassKind::Trait) => "trait",
                        Some(rhp_values::ClassKind::Enum) => "enum",
                        _ => "abstract class",
                    };
                    let class = String::from_utf8_lossy(&class);
                    return Err(Thrown::error(
                        "Error",
                        format!("Cannot instantiate {kind} {class}"),
                    ));
                };
                pgg(|g| g.fetch_class.set(Some((id, plain))));
                plain
            }
        };
    }
    let Some(dataset) = fetch_hash(cx, args, PGSQL_ASSOC)? else {
        return Ok(FALSE);
    };
    // What the get_constructor handler throws once the properties are set.
    let refused = match &class[..] {
        b"Closure" => "Instantiation of class Closure is not allowed",
        b"Directory" => "Cannot directly construct Directory, use dir() instead",
        b"Generator" => {
            "The \"Generator\" class is reserved for internal use and cannot be manually \
             instantiated"
        }
        _ => "",
    };
    if plain && !refused.is_empty() {
        return Err(Thrown::error("Error", refused));
    }
    let obj = if std_class {
        cx.host.make_object(Vec::new())
    } else {
        cx.host.reflect_new_instance(&class, Vec::new(), false)?
    };
    let name = |k: &ArrayKey| match k {
        ArrayKey::Int(n) => PhpStr::from_vec(n.to_string().into_bytes()),
        ArrayKey::Str(s) => s.clone(),
    };
    match object_handlers::object_of(&obj).filter(|_| plain) {
        // `properties = dataset`: no class has a say in them.
        Some(h) => {
            let mut h = h.borrow_mut();
            let props = h.props_mut();
            for (k, v) in dataset.iter() {
                props.insert(name(&k), v.clone());
            }
        }
        // zend_merge_properties, which leaves out the keys that are numbers
        None => {
            // (an exception does not end it, but no more PHP code runs)
            let sets = id.is_some_and(|id| cx.host.class_has_method(id, b"__set"));
            for (k, v) in dataset.iter() {
                let ArrayKey::Str(k) = k else {
                    continue;
                };
                let r = cx
                    .host
                    .reflect_set_prop(&obj, &class, k.as_bytes(), v.clone());
                if cx.hold(r).is_none() && sets {
                    break;
                }
            }
        }
    }
    if !refused.is_empty() {
        return Err(Thrown::error("Error", refused));
    }
    if cx.host.has_pending_throw() {
        return Ok(FALSE);
    }
    if id.is_some_and(|id| cx.host.class_has_method(id, b"__construct")) {
        let args = Value::Array(ctor_params);
        if let Err(t) = cx.host.reflect_invoke(&obj, &class, b"__construct", args) {
            // zend_object_store_ctor_failed
            if let Some(h) = object_handlers::object_of(&obj) {
                cx.host.mark_destructor_called(&h);
            }
            return Err(t);
        }
    } else if !ctor_params.is_empty() {
        let msg = format!(
            "must be empty when the specified class ({}) does not have a constructor",
            String::from_utf8_lossy(&class)
        );
        return Err(value_error(cx, 4, &msg));
    }
    Ok(obj)
}

pub(super) fn pg_fetch_all(cx: &mut Cx, args: &[Value]) -> R {
    let result_type = long(args, 1, PGSQL_ASSOC);
    if result_type & PGSQL_BOTH == 0 {
        let msg = "must be one of PGSQL_ASSOC, PGSQL_NUM, or PGSQL_BOTH";
        return Err(value_error(cx, 2, msg));
    }
    let (_, res) = fetch_result(cx, args)?;
    Ok(Value::Array(result2array(&res, result_type)))
}

pub(super) fn pg_fetch_all_columns(cx: &mut Cx, args: &[Value]) -> R {
    let (_, res) = fetch_result(cx, args)?;
    let field = field_number(cx, args, &res)?;
    let mut out = PhpArray::new();
    rhp_values::mem::hard_limited(|| {
        for row in 0..res.ntuples() {
            out.push(if res.is_null_at(row, field) {
                Value::Null
            } else {
                Value::str(c_string(res.value(row, field)).as_bytes())
            });
            if rhp_values::mem::hard_oom_pending() {
                break;
            }
        }
    });
    Ok(Value::Array(out))
}

pub(super) fn pg_result_seek(cx: &mut Cx, args: &[Value]) -> R {
    let (slot, res) = fetch_result(cx, args)?;
    let row = long(args, 1, 0);
    if !(0..i64::from(res.ntuples())).contains(&row) {
        return Ok(FALSE);
    }
    slot.row.set(row as i32);
    Ok(TRUE)
}

pub(super) fn pg_free_result(cx: &mut Cx, args: &[Value]) -> R {
    let (slot, _) = fetch_result(cx, args)?;
    slot.result.take();
    Ok(TRUE)
}

pub(super) fn pg_last_oid(cx: &mut Cx, args: &[Value]) -> R {
    let (_, res) = fetch_result(cx, args)?;
    Ok(match res.oid_value() {
        0 => FALSE,
        n => oid(n),
    })
}

pub(super) fn pg_result_error(cx: &mut Cx, args: &[Value]) -> R {
    let slot = result_slot(cx, args)?;
    let result = slot.result.borrow();
    Ok(match &*result {
        Some(res) => Value::str(res.error_message()),
        None => FALSE,
    })
}

pub(super) fn pg_result_error_field(cx: &mut Cx, args: &[Value]) -> R {
    // The PG_DIAG_* php tests for, or'ed.
    const CODES: i64 = {
        let mut all = 0;
        let mut i = 0;
        let codes = b"SCMDHPpqWFLR";
        while i < codes.len() {
            all |= codes[i] as i64;
            i += 1;
        }
        all
    };
    let slot = result_slot(cx, args)?;
    let result = slot.result.borrow();
    let code = long(args, 1, 0);
    let Some(res) = result.as_ref().filter(|_| code & CODES != 0) else {
        return Ok(FALSE);
    };
    let field = res.error_field(code as i32);
    Ok(field.map_or(Value::Null, Value::str))
}

pub(super) fn pg_result_status(cx: &mut Cx, args: &[Value]) -> R {
    let (_, res) = fetch_result(cx, args)?;
    match long(args, 1, PGSQL_STATUS_LONG) {
        PGSQL_STATUS_LONG => Ok(Value::Int(res.status().into())),
        PGSQL_STATUS_STRING => Ok(Value::str(res.cmd_status())),
        _ => Err(value_error(
            cx,
            2,
            "must be either PGSQL_STATUS_LONG or PGSQL_STATUS_STRING",
        )),
    }
}

/// `atoi` of a field.
pub(super) fn int_at(res: &Res, row: i32, field: i32) -> i64 {
    atoi(res.value(row, field))
}

/// A field as a string.
pub(super) fn string_at(res: &Res, row: i32, field: i32) -> Value {
    deref(&Value::str(res.value(row, field)))
}
