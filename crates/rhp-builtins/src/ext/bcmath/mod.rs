//! The `bcmath` extension: php-src's ext/bcmath/bcmath.c, the bc functions
//! here and `BcMath\Number` in `number.rs` (`prelude.php` declares it). The
//! arithmetic under them is rhp's own, in base 10^9 (`dec.rs`): php's
//! libbcmath is LGPL and is neither compiled nor translated
//! (docs/design/libraries.md).
//!
//! The default scale is the `bcmath.scale` ini setting, as in php: `bcscale()`
//! changes it like `ini_set()` does, and it resets with the request's ini.

mod dec;
mod number;
mod small;

use std::cell::Cell;

use rhp_values::ops::deref;
use rhp_values::{conv, PhpArray, Value};

use crate::zend::zpp;
use crate::{Host, Thrown};
use dec::{Dec, PowError, PowModError, Rounding};
pub(crate) use number::CLASSES;

/// The class, over `__bcmath_number`.
pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

const INT_MAX: usize = i32::MAX as usize;

// --- parameters -----------------------------------------------------------------

/// `php_str2num`: string argument `n` as a number.
fn operand(args: &[Value], func: &str, n: usize, name: &str) -> Result<Dec, Thrown> {
    let parsed = match &args[n - 1] {
        Value::Str(s) => Dec::parse(s.as_bytes()),
        v => Dec::parse(&conv::to_string_bytes(v)),
    };
    parsed
        .map(|(num, _)| num)
        .ok_or_else(|| zpp::value_error(func, n, name, "is not well-formed"))
}

/// `bcmath_check_scale`.
fn check_scale(scale: i64, func: &str, n: usize) -> Result<usize, Thrown> {
    usize::try_from(scale)
        .ok()
        .filter(|&s| s <= INT_MAX)
        .ok_or_else(|| {
            let msg = format!("must be between 0 and {INT_MAX}");
            zpp::value_error(func, n, "scale", &msg)
        })
}

/// The `?int $scale` argument number `n`, or the default scale. php parses
/// and checks it before it reads the operands.
fn scale_arg(host: &mut dyn Host, args: &[Value], func: &str, n: usize) -> Result<usize, Thrown> {
    match zpp::opt_long_arg(host, args, n - 1, func, "scale")? {
        Some(s) => check_scale(s, func, n),
        None => Ok(default_scale() as usize),
    }
}

/// The optional `$precision` argument.
fn precision_or_0(
    host: &mut dyn Host,
    args: &[Value],
    i: usize,
    func: &str,
) -> Result<i64, Thrown> {
    if i < args.len() {
        zpp::long_arg(host, args, i, func, "precision")
    } else {
        Ok(0)
    }
}

/// `bcmath_check_precision`.
fn precision_arg(precision: i64, func: &str, n: usize) -> Result<(), Thrown> {
    if precision > INT_MAX as i64 {
        let msg = format!("must be between {} and {INT_MAX}", i64::MIN);
        return Err(zpp::value_error(func, n, "precision", &msg));
    }
    Ok(())
}

/// `Z_PARAM_ENUM(rounding_mode, rounding_mode_ce)`, by default
/// `HalfAwayFromZero`.
fn rounding_mode_arg(
    host: &mut dyn Host,
    args: &[Value],
    i: usize,
    func: &str,
) -> Result<Rounding, Thrown> {
    let Some(v) = args.get(i).map(deref) else {
        return Ok(Rounding::HalfAwayFromZero);
    };
    let is_mode = matches!(v, Value::Object(_))
        && host
            .object_class_name(&v)
            .is_some_and(|c| c.eq_ignore_ascii_case(b"RoundingMode"));
    if !is_mode {
        return Err(Thrown::type_error(format!(
            "{func}(): Argument #{} ($mode) must be of type RoundingMode, {} given",
            i + 1,
            zpp::zval_value_name(host, &v)
        )));
    }
    let name = host
        .object_prop(&v, b"name")
        .map(|n| conv::to_string_bytes(&n))
        .unwrap_or_default();
    Ok(match name.as_slice() {
        b"HalfTowardsZero" => Rounding::HalfTowardsZero,
        b"HalfEven" => Rounding::HalfEven,
        b"HalfOdd" => Rounding::HalfOdd,
        b"TowardsZero" => Rounding::TowardsZero,
        b"AwayFromZero" => Rounding::AwayFromZero,
        b"NegativeInfinity" => Rounding::NegativeInfinity,
        b"PositiveInfinity" => Rounding::PositiveInfinity,
        _ => Rounding::HalfAwayFromZero,
    })
}

// --- errors ---------------------------------------------------------------------

fn division_by_zero(msg: &str) -> Thrown {
    Thrown::error("DivisionByZeroError", msg)
}

/// `bc_pow_err`; `error` names the exponent's argument, if it is one.
fn pow_error(e: PowError, error: &dyn Fn(&str) -> Thrown) -> Thrown {
    match e {
        PowError::DivideByZero => division_by_zero("Negative power of zero"),
        PowError::TooManyDigits => error("exponent is too large, the number of digits overflowed"),
    }
}

/// What `bc_raisemod` refuses, for a function whose exponent is argument
/// `n` and its modulus the next one (and a base before them).
fn powmod_error(e: PowModError, func: &str, n: usize) -> Thrown {
    let fraction = "cannot have a fractional part";
    match e {
        PowModError::BaseHasFraction => zpp::value_error(func, n - 1, "num", fraction),
        PowModError::ExponentHasFraction => zpp::value_error(func, n, "exponent", fraction),
        PowModError::ExponentIsNegative => {
            zpp::value_error(func, n, "exponent", "must be greater than or equal to 0")
        }
        PowModError::ModulusHasFraction => zpp::value_error(func, n + 1, "modulus", fraction),
        PowModError::ModulusIsZero => division_by_zero("Modulo by zero"),
    }
}

// --- functions ------------------------------------------------------------------

/// The two operands and the scale of `func`.
fn operands(host: &mut dyn Host, args: &[Value], func: &str) -> Result<(Dec, Dec, usize), Thrown> {
    let scale = scale_arg(host, args, func, 3)?;
    let a = operand(args, func, 1, "num1")?;
    let b = operand(args, func, 2, "num2")?;
    Ok((a, b, scale))
}

/// The operands of a call with two short numbers, as integers of the same
/// (returned) number of decimals, and the scale.
fn small_pair(args: &[Value]) -> Option<(i128, i128, usize, usize)> {
    let scale = small_scale(args)?;
    let (a, b) = (small::parse(&args[0])?, small::parse(&args[1])?);
    let frac = a.1.max(b.1);
    Some((small::at(a, frac), small::at(b, frac), frac, scale))
}

/// The scale of a call with two operands, if it is a small one.
fn small_scale(args: &[Value]) -> Option<usize> {
    let scale = match args.get(2) {
        Some(Value::Int(s)) => *s,
        None | Some(Value::Null) => default_scale(),
        _ => return None,
    };
    usize::try_from(scale).ok().filter(|&s| s <= small::SCALE)
}

fn fn_bcadd(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    if let Some((a, b, frac, scale)) = small_pair(args) {
        return small::format(a + b, frac, scale);
    }
    let (a, b, scale) = operands(host, args, "bcadd")?;
    Ok(Value::str(a.add(&b).format(scale)))
}

fn fn_bcsub(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    if let Some((a, b, frac, scale)) = small_pair(args) {
        return small::format(a - b, frac, scale);
    }
    let (a, b, scale) = operands(host, args, "bcsub")?;
    Ok(Value::str(a.sub(&b).format(scale)))
}

fn fn_bcmul(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    if let Some(scale) = small_scale(args) {
        if let (Some(a), Some(b)) = (small::parse(&args[0]), small::parse(&args[1])) {
            return small::format(a.0 * b.0, a.1 + b.1, scale);
        }
    }
    let (a, b, scale) = operands(host, args, "bcmul")?;
    Ok(Value::str(a.mul(&b).format(scale)))
}

fn fn_bcdiv(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (a, b, scale) = operands(host, args, "bcdiv")?;
    let q = a
        .div(&b, scale)
        .ok_or_else(|| division_by_zero("Division by zero"))?;
    Ok(Value::str(q.format(scale)))
}

fn fn_bcmod(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (a, b, scale) = operands(host, args, "bcmod")?;
    let (_, r) = a
        .divmod(&b, scale)
        .ok_or_else(|| division_by_zero("Modulo by zero"))?;
    Ok(Value::str(r.format(scale)))
}

fn fn_bcdivmod(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (a, b, scale) = operands(host, args, "bcdivmod")?;
    let (q, r) = a
        .divmod(&b, scale)
        .ok_or_else(|| division_by_zero("Division by zero"))?;
    let mut pair = PhpArray::new();
    pair.push(Value::str(q.format(0)));
    pair.push(Value::str(r.format(scale)));
    Ok(Value::Array(pair))
}

fn fn_bcpowmod(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "bcpowmod";
    let scale = scale_arg(host, args, f, 4)?;
    let base = operand(args, f, 1, "num")?;
    let exponent = operand(args, f, 2, "exponent")?;
    let modulus = operand(args, f, 3, "modulus")?;
    let r = base
        .powmod(&exponent, &modulus)
        .map_err(|e| powmod_error(e, f, 2))?;
    Ok(Value::str(r.format(scale)))
}

fn fn_bcpow(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "bcpow";
    let scale = scale_arg(host, args, f, 3)?;
    let base = operand(args, f, 1, "num")?;
    let exponent = operand(args, f, 2, "exponent")?;
    let error = |msg: &str| zpp::value_error(f, 2, "exponent", msg);
    if exponent.scale() != 0 {
        return Err(error("cannot have a fractional part"));
    }
    let e = exponent.to_long();
    if e == 0 && !exponent.is_zero() {
        return Err(error("is too large"));
    }
    let r = base.pow(e, scale).map_err(|e| pow_error(e, &error))?;
    Ok(Value::str(r.format(scale)))
}

fn fn_bcsqrt(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "bcsqrt";
    let scale = scale_arg(host, args, f, 2)?;
    let r = operand(args, f, 1, "num")?
        .sqrt(scale)
        .ok_or_else(|| zpp::value_error(f, 1, "num", "must be greater than or equal to 0"))?;
    Ok(Value::str(r.format(scale)))
}

fn fn_bccomp(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    if let Some((a, b, frac, scale)) = small_pair(args) {
        return Ok(Value::Int(small::compare(a, b, frac, scale)));
    }
    let (a, b, scale) = operands(host, args, "bccomp")?;
    Ok(Value::Int(a.cmp_at(&b, scale)))
}

fn fn_bcfloor(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let num = operand(args, "bcfloor", 1, "num")?;
    Ok(Value::str(num.floor().format(0)))
}

fn fn_bcceil(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let num = operand(args, "bcceil", 1, "num")?;
    Ok(Value::str(num.ceil().format(0)))
}

fn fn_bcround(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "bcround";
    let precision = precision_or_0(host, args, 1, f)?;
    let mode = rounding_mode_arg(host, args, 2, f)?;
    precision_arg(precision, f, 2)?;
    let (num, scale) = operand(args, f, 1, "num")?.round(precision, mode);
    Ok(Value::str(num.format(scale)))
}

thread_local! {
    /// php's `BCG(bc_precision)`: the `bcmath.scale` setting as a number,
    /// kept by [`set_default_scale`] whenever the setting changes.
    static DEFAULT_SCALE: Cell<i64> = const { Cell::new(0) };
}

/// OnUpdateScale's store: `scale` is the setting's quantity, which its
/// handler only accepts within 0..=INT_MAX.
pub(crate) fn set_default_scale(scale: i64) {
    DEFAULT_SCALE.with(|s| s.set(scale));
}

/// A new request: back to the default `bcmath.scale` of 0.
pub(crate) fn reset_state() {
    set_default_scale(0);
}

/// The default scale: the `bcmath.scale` setting.
fn default_scale() -> i64 {
    DEFAULT_SCALE.with(Cell::get)
}

/// `bcscale(?int $scale = null)`: the old default scale; a new one is set
/// through the ini entry (`zend_alter_ini_entry`).
fn fn_bcscale(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let old = default_scale();
    if let Some(new) = crate::zend::zpp::opt_long_arg(host, args, 0, "bcscale", "scale")? {
        check_scale(new, "bcscale", 1)?;
        let new = new.to_string().into_bytes();
        crate::main::ini::alter_ini_entry(host, b"bcmath.scale", new, "bcscale")?;
    }
    Ok(Value::Int(old))
}

// ---------------------------------------------------------------------------
// registration
// ---------------------------------------------------------------------------

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("bcadd", fn_bcadd),
            ("bcsub", fn_bcsub),
            ("bcmul", fn_bcmul),
            ("bcdiv", fn_bcdiv),
            ("bcmod", fn_bcmod),
            ("bcdivmod", fn_bcdivmod),
            ("bcpow", fn_bcpow),
            ("bcpowmod", fn_bcpowmod),
            ("bcsqrt", fn_bcsqrt),
            ("bccomp", fn_bccomp),
            ("bcfloor", fn_bcfloor),
            ("bcceil", fn_bcceil),
            ("bcround", fn_bcround),
            ("bcscale", fn_bcscale),
        ],
    );
    crate::register_helpers(m, &[("__bcmath_number", number::fn_bcmath_number, 2, None)]);
}
