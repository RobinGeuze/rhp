//! bcmath.c's `BcMath\Number`: the object's native state, its handlers and
//! methods. The prelude declares the class; every method body is one
//! `__bcmath_number($method, $this, ...)` call into [`fn_bcmath_number`],
//! which parses the parameters itself (php's zpp).

use std::cell::OnceCell;
use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, ObjectHandle, PhpArray, PhpStr, Value};

use super::dec::{Dec, PowModError};
use super::{check_scale, pow_error, precision_arg, rounding_mode_arg, INT_MAX};
use crate::ext::gmp::long_weak;
use crate::zend::object_handlers::{
    self, CastTarget, ClassHandlers, CloneObj, ObjectHandlers, Op, PropPurpose,
};
use crate::zend::zpp;
use crate::{Host, Thrown};

const CLASS: &str = "BcMath\\Number";
/// The arginfo type of the `Number|string|int` parameters.
const NUM_TYPE: &str = "BcMath\\Number|string|int";
/// `BC_MATH_NUMBER_EXPAND_SCALE`: the digits a division, a root or a
/// negative power may add to the scale.
const EXPAND_SCALE: usize = 10;

/// `bcmath_number_obj_t`: the number, the scale it is shown with, and its
/// string once something asked for it. An object has none until its
/// constructor (or `__unserialize`) ran, and then keeps it.
struct Num {
    num: Dec,
    scale: usize,
    value: OnceCell<PhpStr>,
}

impl Num {
    fn new(num: Dec, scale: usize) -> Rc<Num> {
        Rc::new(Num {
            num,
            scale,
            value: OnceCell::new(),
        })
    }

    /// `bcmath_number_value_to_str`.
    fn value(&self) -> PhpStr {
        self.value
            .get_or_init(|| PhpStr::from_bytes(self.num.format(self.scale)))
            .clone()
    }
}

/// `get_bcmath_number_from_obj` (0 while the object has no number).
fn number_of(h: &ObjectHandle) -> Rc<Num> {
    object_handlers::payload_of::<Num>(h).unwrap_or_else(|| Num::new(Dec::zero(), 0))
}

/// `bcmath_number_new_obj`.
fn new_obj(host: &mut dyn Host, num: Dec, scale: usize) -> Result<Value, Thrown> {
    let v = host
        .instantiate(CLASS.as_bytes(), Vec::new())
        .ok_or_else(|| Thrown::unsupported("bcmath", "no object model in this host"))?;
    if let Some(h) = object_handlers::object_of(&v) {
        object_handlers::set_payload(&h, Num::new(num, scale));
    }
    Ok(v)
}

fn value_error(msg: impl Into<String>) -> Thrown {
    Thrown::error("ValueError", msg.into())
}

fn division_by_zero(msg: &str) -> Thrown {
    Thrown::error("DivisionByZeroError", msg)
}

fn readonly_error(name: &str) -> Thrown {
    Thrown::error(
        "Error",
        format!("Cannot modify readonly property {CLASS}::${name}"),
    )
}

// --- handlers -------------------------------------------------------------------

static HANDLERS: ObjectHandlers = ObjectHandlers {
    get_properties_for: Some(get_properties_for),
    properties_copied: true,
    clone_obj: CloneObj::Custom(clone_obj),
    compare: Some(compare),
    do_operation: Some(do_operation),
    cast_object: Some(cast_object),
    has_property: Some(has_property),
    unset_property: Some(unset_property),
    ..ObjectHandlers::STD
};

pub(crate) static CLASSES: &[ClassHandlers] = &[ClassHandlers {
    class: CLASS,
    handlers: &HANDLERS,
    create_object: true,
}];

/// `bcmath_number_clone`.
fn clone_obj(_: &mut dyn Host, src: &ObjectHandle, dst: &ObjectHandle) -> Result<(), Thrown> {
    object_handlers::set_payload(dst, number_of(src));
    Ok(())
}

/// `bcmath_number_get_properties_for`.
fn get_properties_for(
    _: &mut dyn Host,
    h: &ObjectHandle,
    _: PropPurpose,
) -> Result<Option<PhpArray>, Thrown> {
    let n = number_of(h);
    let mut props = PhpArray::new();
    props.insert(ArrayKey::Str("value".into()), Value::Str(n.value()));
    props.insert(ArrayKey::Str("scale".into()), Value::Int(n.scale as i64));
    Ok(Some(props))
}

/// `bcmath_number_has_property`: a zero is empty also with decimals.
fn has_property(
    _: &mut dyn Host,
    h: &ObjectHandle,
    name: &[u8],
    check_empty: bool,
) -> Result<Option<bool>, Thrown> {
    let n = number_of(h);
    Ok(match name {
        b"value" => Some(!check_empty || !n.num.is_zero()),
        b"scale" => Some(!check_empty || n.scale != 0),
        _ => Some(false),
    })
}

/// `bcmath_number_unset_property`.
fn unset_property(_: &mut dyn Host, _: &ObjectHandle, name: &[u8]) -> Result<(), Thrown> {
    if matches!(name, b"value" | b"scale") {
        return Err(Thrown::error(
            "Error",
            format!(
                "Cannot unset readonly property {CLASS}::${}",
                rhp_values::text::lossless(name)
            ),
        ));
    }
    Ok(())
}

/// `bcmath_number_cast_object`.
fn cast_object(
    host: &mut dyn Host,
    h: &ObjectHandle,
    target: CastTarget,
) -> Result<Option<Value>, Thrown> {
    match target {
        CastTarget::Bool => Ok(Some(Value::Bool(!number_of(h).num.is_zero()))),
        _ => host.std_cast_object(h, target),
    }
}

/// `v` as an object of the (final) class.
fn number_object(host: &dyn Host, v: &Value) -> Option<Rc<Num>> {
    let h = object_handlers::object_of(v)?;
    object_handlers::has_handlers(host, v, &HANDLERS).then(|| number_of(&h))
}

/// An operand or argument: `obj`, `str` or `lval`.
enum Input {
    Obj(Rc<Num>),
    Str(PhpStr),
    Long(i64),
}

impl Input {
    /// `bc_num_from_obj_or_str_or_long`: the number and its full scale;
    /// `None` when a string is not well-formed.
    fn number(&self) -> Option<(Dec, usize)> {
        match self {
            Input::Obj(n) => Some((n.num.clone(), n.scale)),
            Input::Str(s) => Dec::parse(s.as_bytes()),
            Input::Long(n) => Some((Dec::from_int(*n), 0)),
        }
    }
}

/// `bcmath_number_parse_num`: an operand, or `None` for a value that is
/// neither a Number, a string nor (coerced) an int.
fn parse_num(host: &mut dyn Host, v: &Value) -> Result<Option<Input>, Thrown> {
    let v = deref(v);
    Ok(match &v {
        Value::Object(_) => number_object(host, &v).map(Input::Obj),
        Value::Int(n) => Some(Input::Long(*n)),
        Value::Str(s) => Some(Input::Str(s.clone())),
        Value::Bool(_) | Value::Float(_) if !host.arg_uses_strict_types() => {
            long_weak(host, &v, None, NUM_TYPE)?.map(Input::Long)
        }
        _ => None,
    })
}

/// Both operands' numbers with their full scales.
struct Pair {
    n1: Dec,
    n1_scale: usize,
    n2: Dec,
    n2_scale: usize,
}

impl Pair {
    fn check(self) -> Result<Pair, Thrown> {
        if self.n1_scale > INT_MAX || self.n2_scale > INT_MAX {
            return Err(value_error(format!(
                "scale must be between 0 and {INT_MAX}"
            )));
        }
        Ok(self)
    }
}

/// `bcmath_number_do_operation`.
fn do_operation(
    host: &mut dyn Host,
    op: Op,
    a: &Value,
    b: Option<&Value>,
) -> Result<Option<Value>, Thrown> {
    let (Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Mod | Op::Pow, Some(b)) = (op, b) else {
        return Ok(None);
    };
    let Some(a) = parse_num(host, a)? else {
        return Ok(None);
    };
    let Some(b) = parse_num(host, b)? else {
        return Ok(None);
    };
    let convert = |v: &Input, side: &str| {
        v.number().ok_or_else(|| {
            value_error(format!(
                "{side} string operand cannot be converted to {CLASS}"
            ))
        })
    };
    let (n1, n1_scale) = convert(&a, "Left")?;
    let (n2, n2_scale) = convert(&b, "Right")?;
    let p = Pair {
        n1,
        n1_scale,
        n2,
        n2_scale,
    };
    let (num, scale) = calculate(op, &p.check()?, None, None)?;
    new_obj(host, num, scale).map(Some)
}

/// `bcmath_number_compare`.
fn compare(host: &mut dyn Host, a: &Value, b: &Value) -> Result<Option<i32>, Thrown> {
    const UNCOMPARABLE: Option<i32> = Some(1);
    let Some(a) = parse_num(host, a)? else {
        return Ok(UNCOMPARABLE);
    };
    let Some(b) = parse_num(host, b)? else {
        return Ok(UNCOMPARABLE);
    };
    let (Some((n1, n1_scale)), Some((n2, n2_scale))) = (a.number(), b.number()) else {
        return Ok(UNCOMPARABLE);
    };
    let p = Pair {
        n1,
        n1_scale,
        n2,
        n2_scale,
    }
    .check()?;
    let scale = p.n1.scale().max(p.n2.scale());
    Ok(Some(p.n1.cmp_at(&p.n2, scale) as i32))
}

// --- calculations ---------------------------------------------------------------

/// `CHECK_RET_SCALE_OVERFLOW`.
fn result_scale(scale: Option<usize>) -> Result<usize, Thrown> {
    scale
        .filter(|&s| s <= INT_MAX)
        .ok_or_else(|| value_error("scale of the result is too large"))
}

/// Take back the digits an expanded scale did not need.
fn shrink_scale(scale: usize, num: &Dec) -> usize {
    scale - (scale - num.scale()).min(EXPAND_SCALE)
}

/// `bcmath_number_{add,sub,mul,div,mod,pow}_internal`: the result and its
/// scale (`scale`, or the operation's own when it is `None`). `at` is the
/// method whose argument an exponent's error names; an operator has none.
fn calculate(
    op: Op,
    p: &Pair,
    scale: Option<usize>,
    at: Option<&str>,
) -> Result<(Dec, usize), Thrown> {
    let auto = scale.is_none();
    let widest = p.n1_scale.max(p.n2_scale);
    let expanded = || result_scale(p.n1_scale.checked_add(EXPAND_SCALE));
    Ok(match op {
        Op::Add | Op::Sub => {
            let scale = scale.unwrap_or(widest);
            let n = if op == Op::Add {
                p.n1.add(&p.n2)
            } else {
                p.n1.sub(&p.n2)
            };
            (n.trunc(scale), scale)
        }
        Op::Mul => {
            let scale = match scale {
                Some(s) => s,
                None => result_scale(p.n1_scale.checked_add(p.n2_scale))?,
            };
            (p.n1.mul(&p.n2).trunc(scale), scale)
        }
        Op::Div => {
            let scale = match scale {
                Some(s) => s,
                None => expanded()?,
            };
            let n =
                p.n1.div(&p.n2, scale)
                    .ok_or_else(|| division_by_zero("Division by zero"))?;
            let scale = if auto { shrink_scale(scale, &n) } else { scale };
            (n, scale)
        }
        Op::Mod => {
            let scale = scale.unwrap_or(widest);
            let (_, n) =
                p.n1.divmod(&p.n2, scale)
                    .ok_or_else(|| division_by_zero("Modulo by zero"))?;
            (n, scale)
        }
        _ => {
            let error = |msg: &str| match at {
                Some(f) => zpp::value_error(f, 1, "exponent", msg),
                None => value_error(msg),
            };
            if p.n2.scale() != 0 {
                return Err(error("exponent cannot have a fractional part"));
            }
            let exponent = p.n2.to_long();
            let expand = auto && exponent < 0;
            let scale = match scale {
                Some(s) => s,
                None if exponent > 0 => result_scale(p.n1_scale.checked_mul(exponent as usize))?,
                None if exponent < 0 => expanded()?,
                None => 0,
            };
            if exponent == 0 && !p.n2.is_zero() {
                return Err(error("exponent is too large"));
            }
            let n =
                p.n1.pow(exponent, scale)
                    .map_err(|e| pow_error(e, &error))?;
            let scale = if expand {
                shrink_scale(scale, &n)
            } else {
                scale
            };
            (n, scale)
        }
    })
}

// --- parameters -----------------------------------------------------------------

/// `zend_parse_arg_str_or_long`; `None` when `v` is neither.
fn str_or_long(
    host: &mut dyn Host,
    v: &Value,
    f: &str,
    n: usize,
    name: &str,
    ty: &str,
) -> Result<Option<Input>, Thrown> {
    match v {
        Value::Int(n) => return Ok(Some(Input::Long(*n))),
        Value::Str(s) => return Ok(Some(Input::Str(s.clone()))),
        _ if host.caller_strict_types() => return Ok(None),
        Value::Null => {
            host.emit_diagnostic(
                crate::E_DEPRECATED,
                &rhp_values::text::bytes(&format!(
                    "{f}(): Passing null to parameter #{n} (${name}) of type {ty} is deprecated"
                )),
            )?;
            return Ok(Some(Input::Long(0)));
        }
        Value::Object(_) | Value::Closure(_) => {
            // zend_parse_arg_str_weak: the object's string cast.
            let s = object_handlers::to_string(host, v)?;
            return Ok(s.map(|s| Input::Str(PhpStr::from_bytes(s))));
        }
        Value::Bool(_) | Value::Float(_) => {}
        _ => return Ok(None),
    }
    Ok(Some(match long_weak(host, v, None, ty)? {
        Some(n) => Input::Long(n),
        // A float out of the int range is a string.
        None => Input::Str(PhpStr::from_bytes(zpp::zval_get_string(host, v)?)),
    }))
}

/// `BCMATH_PARAM_NUMBER_OR_STR_OR_LONG`.
fn number_param(
    host: &mut dyn Host,
    args: &[Value],
    i: usize,
    f: &str,
    name: &str,
) -> Result<Input, Thrown> {
    let v = args.get(i).map(deref).unwrap_or(Value::Null);
    if let Some(n) = number_object(host, &v) {
        return Ok(Input::Obj(n));
    }
    str_or_long(host, &v, f, i + 1, name, NUM_TYPE)?.ok_or_else(|| {
        Thrown::type_error(format!(
            "{f}(): Argument #{} (${name}) must be of type int, string, or {CLASS}, {} given",
            i + 1,
            zpp::zval_value_name(host, &v)
        ))
    })
}

/// `bc_num_from_obj_or_str_or_long_with_err`.
fn number_or_error(v: &Input, f: &str, n: usize, name: &str) -> Result<(Dec, usize), Thrown> {
    let (num, scale) = v
        .number()
        .ok_or_else(|| zpp::value_error(f, n, name, "is not well-formed"))?;
    if scale > INT_MAX {
        return Err(zpp::value_error(
            f,
            n,
            name,
            &format!("must be between 0 and {INT_MAX}"),
        ));
    }
    Ok((num, scale))
}

/// The `?int $scale` parameter; [`check_scale`] checks it later, as php.
fn scale_param(
    host: &mut dyn Host,
    args: &[Value],
    i: usize,
    f: &str,
) -> Result<Option<i64>, Thrown> {
    zpp::opt_long_arg(host, args, i, f, "scale")
}

fn checked_scale(scale: Option<i64>, f: &str, n: usize) -> Result<Option<usize>, Thrown> {
    scale.map(|s| check_scale(s, f, n)).transpose()
}

// --- methods --------------------------------------------------------------------

/// `__bcmath_number($method, $this, ...)`.
pub(super) fn fn_bcmath_number(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (Some(Value::Str(method)), Some(Value::Object(this))) =
        (args.first().map(deref), args.get(1).map(deref))
    else {
        return Ok(Value::Null);
    };
    let args = &args[2..];
    let method = String::from_utf8_lossy(method.as_bytes()).into_owned();
    let f = format!("{CLASS}::{method}");
    let f = f.as_str();
    match method.as_str() {
        "value" => return Ok(Value::Str(number_of(&this).value())),
        "scale" => return Ok(Value::Int(number_of(&this).scale as i64)),
        // bcmath_number_write_property
        "set" => {
            let name = args.first().map(conv::to_string_bytes).unwrap_or_default();
            return Err(readonly_error(&rhp_values::text::lossless(&name)));
        }
        // zend_std_read_property and zend_std_write_property of a name the
        // class does not have
        "get" => {
            let name = args.first().map(conv::to_string_bytes).unwrap_or_default();
            let msg = [b"Undefined property: ", CLASS.as_bytes(), b"::$", &name].concat();
            host.emit_diagnostic(crate::E_WARNING, &msg)?;
            return Ok(Value::Null);
        }
        "create" => {
            let name = args.first().map(conv::to_string_bytes).unwrap_or_default();
            return Err(Thrown::error(
                "Error",
                format!(
                    "Cannot create dynamic property {CLASS}::${}",
                    rhp_values::text::lossless(&name)
                ),
            ));
        }
        "__construct" => {
            let v = args.first().map(deref).unwrap_or(Value::Null);
            let num = str_or_long(host, &v, f, 1, "num", "string|int")?.ok_or_else(|| {
                Thrown::type_error(format!(
                    "{f}(): Argument #1 ($num) must be of type string|int, {} given",
                    zpp::zval_value_name(host, &v)
                ))
            })?;
            if object_handlers::payload_of::<Num>(&this).is_some() {
                return Err(readonly_error("value"));
            }
            let (num, scale) = number_or_error(&num, f, 1, "num")?;
            object_handlers::set_payload(&this, Num::new(num, scale));
            return Ok(Value::Null);
        }
        "__unserialize" => {
            unserialize(host, &this, args, f)?;
            return Ok(Value::Null);
        }
        _ => {}
    }
    let n1 = number_of(&this);
    let (num, scale) = match method.as_str() {
        "add" | "sub" | "mul" | "div" | "mod" | "pow" => {
            let (op, name) = match method.as_str() {
                "add" => (Op::Add, "num"),
                "sub" => (Op::Sub, "num"),
                "mul" => (Op::Mul, "num"),
                "div" => (Op::Div, "num"),
                "mod" => (Op::Mod, "num"),
                _ => (Op::Pow, "exponent"),
            };
            let num = number_param(host, args, 0, f, name)?;
            let scale = scale_param(host, args, 1, f)?;
            let (n2, n2_scale) = number_or_error(&num, f, 1, name)?;
            let scale = checked_scale(scale, f, 2)?;
            let p = Pair {
                n1: n1.num.clone(),
                n1_scale: n1.scale,
                n2,
                n2_scale,
            };
            calculate(op, &p, scale, Some(f))?
        }
        "divmod" => {
            let num = number_param(host, args, 0, f, "num")?;
            let scale = scale_param(host, args, 1, f)?;
            let (n2, n2_scale) = number_or_error(&num, f, 1, "num")?;
            let scale = checked_scale(scale, f, 2)?.unwrap_or(n1.scale.max(n2_scale));
            let (quot, rem) = n1
                .num
                .divmod(&n2, scale)
                .ok_or_else(|| division_by_zero("Division by zero"))?;
            let mut pair = PhpArray::new();
            pair.push(new_obj(host, quot, 0)?);
            pair.push(new_obj(host, rem, scale)?);
            return Ok(Value::Array(pair));
        }
        "powmod" => {
            let exponent = number_param(host, args, 0, f, "exponent")?;
            let modulus = number_param(host, args, 1, f, "modulus")?;
            let scale = scale_param(host, args, 2, f)?;
            let (exponent, _) = number_or_error(&exponent, f, 1, "exponent")?;
            let (modulus, _) = number_or_error(&modulus, f, 2, "modulus")?;
            let scale = checked_scale(scale, f, 3)?.unwrap_or(0);
            let num = n1.num.powmod(&exponent, &modulus).map_err(|e| match e {
                PowModError::BaseHasFraction => {
                    value_error("Base number cannot have a fractional part")
                }
                e => super::powmod_error(e, f, 1),
            })?;
            (num, scale)
        }
        "sqrt" => {
            let scale = scale_param(host, args, 0, f)?;
            let given = checked_scale(scale, f, 1)?;
            let scale = match given {
                Some(s) => s,
                None => result_scale(n1.scale.checked_add(EXPAND_SCALE))?,
            };
            let num = n1
                .num
                .sqrt(scale)
                .ok_or_else(|| value_error("Base number must be greater than or equal to 0"))?;
            let scale = match given {
                Some(s) => s,
                None => shrink_scale(scale, &num),
            };
            (num, scale)
        }
        "floor" => (n1.num.floor(), 0),
        "ceil" => (n1.num.ceil(), 0),
        "round" => {
            let precision = super::precision_or_0(host, args, 0, f)?;
            let mode = rounding_mode_arg(host, args, 1, f)?;
            precision_arg(precision, f, 1)?;
            n1.num.round(precision, mode)
        }
        _ => {
            let num = number_param(host, args, 0, f, "num")?;
            let scale = scale_param(host, args, 1, f)?;
            let (n2, _) = number_or_error(&num, f, 1, "num")?;
            let scale = checked_scale(scale, f, 2)?.unwrap_or(n1.num.scale().max(n2.scale()));
            return Ok(Value::Int(n1.num.cmp_at(&n2, scale)));
        }
    };
    new_obj(host, num, scale)
}

/// `BcMath\Number::__unserialize`.
fn unserialize(
    host: &mut dyn Host,
    this: &ObjectHandle,
    args: &[Value],
    f: &str,
) -> Result<(), Thrown> {
    let v = args.first().map(deref).unwrap_or(Value::Null);
    let Value::Array(props) = &v else {
        return Err(Thrown::type_error(format!(
            "{f}(): Argument #1 ($data) must be of type array, {} given",
            zpp::zval_value_name(host, &v)
        )));
    };
    let invalid = || {
        Thrown::error(
            "Exception",
            format!("Invalid serialization data for {CLASS} object"),
        )
    };
    let value = match props.get(&ArrayKey::Str("value".into())) {
        Some(Value::Str(s)) if !s.as_bytes().is_empty() => s.clone(),
        _ => return Err(invalid()),
    };
    if object_handlers::payload_of::<Num>(this).is_some() {
        return Err(readonly_error("value"));
    }
    let (num, scale) = Dec::parse(value.as_bytes())
        .filter(|(_, scale)| *scale <= INT_MAX)
        .ok_or_else(invalid)?;
    object_handlers::set_payload(this, Num::new(num, scale));
    Ok(())
}
