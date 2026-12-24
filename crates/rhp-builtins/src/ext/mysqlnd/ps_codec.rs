//! Port of mysqlnd_ps_codec.c: the values of the binary protocol. What it
//! has for the parameters of an execute belongs here too
//! (`mysqlnd_stmt_execute_generate_request`), with prepared statements.

use rhp_values::{conv, fmt, PhpStr, Value};

use super::enum_n_def::*;
use super::structs::{Diags, Field};
use super::wireprotocol::net_field_length;

/// `mysqlnd_perm_bind::php_type`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PhpType {
    Null,
    Long,
    Double,
    String,
}

/// `mysqlnd_perm_bind::func`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FetchFunc {
    /// No such type.
    None,
    Null,
    Int(u8),
    Float,
    Double,
    Time,
    Date,
    Datetime,
    String,
    Bit,
}

/// `struct st_mysqlnd_perm_bind`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PermBind {
    func: FetchFunc,
    pub(crate) pack_len: i32,
    pub(crate) php_type: PhpType,
}

const MYSQLND_PS_SKIP_RESULT_W_LEN: i32 = -1;
const MYSQLND_PS_SKIP_RESULT_STR: i32 = -2;

/// `mysqlnd_ps_fetch_functions[type]`.
pub(crate) fn perm_bind(type_: u8) -> PermBind {
    use FetchFunc as F;
    use PhpType::{Double, Long, Null, String};
    let (func, pack_len, php_type) = match type_ {
        MYSQL_TYPE_NULL => (F::Null, 0, Null),
        MYSQL_TYPE_TINY => (F::Int(1), 1, Long),
        MYSQL_TYPE_SHORT | MYSQL_TYPE_YEAR => (F::Int(2), 2, Long),
        MYSQL_TYPE_INT24 | MYSQL_TYPE_LONG => (F::Int(4), 4, Long),
        MYSQL_TYPE_LONGLONG => (F::Int(8), 8, Long),
        MYSQL_TYPE_FLOAT => (F::Float, 4, Double),
        MYSQL_TYPE_DOUBLE => (F::Double, 8, Double),
        MYSQL_TYPE_TIME => (F::Time, MYSQLND_PS_SKIP_RESULT_W_LEN, String),
        MYSQL_TYPE_DATE => (F::Date, MYSQLND_PS_SKIP_RESULT_W_LEN, String),
        MYSQL_TYPE_NEWDATE => (F::String, MYSQLND_PS_SKIP_RESULT_W_LEN, String),
        MYSQL_TYPE_DATETIME | MYSQL_TYPE_TIMESTAMP => {
            (F::Datetime, MYSQLND_PS_SKIP_RESULT_W_LEN, String)
        }
        MYSQL_TYPE_BIT => (F::Bit, 8, Long),
        MYSQL_TYPE_VECTOR
        | MYSQL_TYPE_JSON
        | MYSQL_TYPE_TINY_BLOB
        | MYSQL_TYPE_BLOB
        | MYSQL_TYPE_MEDIUM_BLOB
        | MYSQL_TYPE_LONG_BLOB
        | MYSQL_TYPE_VAR_STRING
        | MYSQL_TYPE_VARCHAR
        | MYSQL_TYPE_STRING
        | MYSQL_TYPE_DECIMAL
        | MYSQL_TYPE_NEWDECIMAL
        | MYSQL_TYPE_ENUM
        | MYSQL_TYPE_SET
        | MYSQL_TYPE_GEOMETRY => (F::String, MYSQLND_PS_SKIP_RESULT_STR, String),
        _ => (F::None, 0, Null),
    };
    PermBind {
        func,
        pack_len,
        php_type,
    }
}

/// Whether a server may send a column of this type.
pub(crate) fn known_type(type_: u8) -> bool {
    perm_bind(type_).func != FetchFunc::None
}

/// `zend_strtod` of a value of the text protocol.
pub(crate) fn strtod(s: &[u8]) -> f64 {
    conv::scan_number(s).map_or(0.0, |(n, _)| n.as_f64())
}

/// `mysql_float_to_double`: a float is printed and read again, so that the
/// double shows the digits the float has.
fn mysql_float_to_double(f: f32, decimals: Option<u32>) -> f64 {
    if !f.is_finite() {
        return 0.0;
    }
    let f = f64::from(f);
    let s = match decimals {
        None => fmt::zend_gcvt(f, 6, b'e'),
        Some(n) => format!("{f:.*}", n as usize).into_bytes(),
    };
    std::str::from_utf8(&s)
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.0)
}

/// `ps_fetch_from_1_to_8_bytes` for the bytes of a value: a BIT is
/// big-endian, the rest little-endian. More than 8 bytes give 0.
pub(crate) fn ps_fetch_from_1_to_8_bytes(field: &Field, b: &[u8]) -> Value {
    let is_bit = field.type_ == MYSQL_TYPE_BIT;
    let little = |sign: u8| {
        let mut x = [sign; 8];
        x[..b.len()].copy_from_slice(b);
        x
    };
    if field.flags & UNSIGNED_FLAG != 0 {
        let v = match b.len() {
            0 | 9.. => 0,
            1..=4 | 8 if !is_bit => u64::from_le_bytes(little(0)),
            _ => b.iter().fold(0, |v, c| v << 8 | u64::from(*c)),
        };
        if field.flags & ZEROFILL_FLAG != 0 {
            // The display width is at most 255 in MySQL; a server that lies
            // gets no more.
            let width = field.length.min(255) as usize;
            return Value::str(format!("{v:0width$}"));
        }
        return match i64::try_from(v) {
            Ok(n) => Value::Int(n),
            Err(_) => Value::str(v.to_string()),
        };
    }
    Value::Int(match b.len() {
        1..=4 | 8 => {
            let sign = if b[b.len() - 1] & 0x80 != 0 { 0xFF } else { 0 };
            i64::from_le_bytes(little(sign))
        }
        _ => 0,
    })
}

/// `ps_fetch_over_read_error`.
fn over_read(diags: &mut Diags) -> Fail {
    diags.docref("Malformed server packet. Field length pointing after the end of packet");
    Fail
}

/// The next `n` bytes of the row.
fn take<'a>(row: &'a [u8], p: &mut usize, n: u64, diags: &mut Diags) -> Result<&'a [u8], Fail> {
    let b = usize::try_from(n)
        .ok()
        .and_then(|n| row.get(*p..)?.get(..n))
        .ok_or_else(|| over_read(diags))?;
    *p += b.len();
    Ok(b)
}

/// A value with its length in front.
fn take_with_length<'a>(row: &'a [u8], p: &mut usize, diags: &mut Diags) -> Result<&'a [u8], Fail> {
    let length = net_field_length(row, p);
    take(row, p, length, diags)
}

/// `ps_fetch_is_length_too_short`: an empty value has no fields to read.
fn enough(b: &[u8], min_length: usize, diags: &mut Diags) -> Status {
    if !b.is_empty() && b.len() < min_length {
        diags.docref("Malformed server packet. Field length is too short for the field type");
        return Err(Fail);
    }
    Ok(())
}

/// `sint2korr`, `sint4korr` read as the C's unsigned int.
fn uint_at(b: &[u8], at: usize, n: usize) -> u32 {
    match (b.get(at..at + n), n) {
        (Some(b), 2) => i32::from(i16::from_le_bytes([b[0], b[1]])) as u32,
        (Some(b), 4) => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        (Some(b), _) => u32::from(b[0]),
        _ => 0,
    }
}

/// `.%0*u` of the microseconds, for a column that has a fraction.
fn fraction(decimals: u32, second_part: u32) -> String {
    match decimals {
        1..=6 => {
            // sint4korr, then a double: a negative one has no unsigned value.
            let v = f64::from(second_part as i32) / 10f64.powi(6 - decimals as i32);
            format!(".{:0w$}", v as u32, w = decimals as usize)
        }
        _ => String::new(),
    }
}

/// `mysqlnd_ps_fetch_functions[field->type].func`: the value at `p`.
pub(crate) fn ps_fetch(
    field: &Field,
    row: &[u8],
    p: &mut usize,
    diags: &mut Diags,
) -> Result<Value, Fail> {
    Ok(match perm_bind(field.type_).func {
        FetchFunc::None | FetchFunc::Null => Value::Null,
        FetchFunc::Int(n) => ps_fetch_from_1_to_8_bytes(field, take(row, p, u64::from(n), diags)?),
        FetchFunc::Float => {
            const NOT_FIXED_DEC: u32 = 31;
            let b = take(row, p, 4, diags)?;
            let f = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let decimals = (field.decimals < NOT_FIXED_DEC).then_some(field.decimals);
            Value::Float(mysql_float_to_double(f, decimals))
        }
        FetchFunc::Double => {
            let b = take(row, p, 8, diags)?;
            Value::Float(f64::from_le_bytes(b.try_into().map_err(|_| Fail)?))
        }
        FetchFunc::Time => {
            let b = take_with_length(row, p, diags)?;
            enough(b, 8, diags)?;
            let days = uint_at(b, 1, 4);
            let hour = uint_at(b, 5, 1).wrapping_add(days.wrapping_mul(24));
            let neg = if b.first().is_some_and(|n| *n != 0) {
                "-"
            } else {
                ""
            };
            let us = if b.len() >= 12 { uint_at(b, 8, 4) } else { 0 };
            Value::str(format!(
                "{neg}{hour:02}:{:02}:{:02}{}",
                uint_at(b, 6, 1),
                uint_at(b, 7, 1),
                fraction(field.decimals, us)
            ))
        }
        FetchFunc::Date => {
            let b = take_with_length(row, p, diags)?;
            enough(b, 4, diags)?;
            Value::str(date(b))
        }
        FetchFunc::Datetime => {
            let b = take_with_length(row, p, diags)?;
            enough(b, 4, diags)?;
            let at = |n: usize| if b.len() >= 7 { uint_at(b, n, 1) } else { 0 };
            let us = if b.len() >= 11 { uint_at(b, 7, 4) } else { 0 };
            Value::str(format!(
                "{} {:02}:{:02}:{:02}{}",
                date(b),
                at(4),
                at(5),
                at(6),
                fraction(field.decimals, us)
            ))
        }
        FetchFunc::String => Value::Str(PhpStr::from_slice(take_with_length(row, p, diags)?)),
        FetchFunc::Bit => ps_fetch_from_1_to_8_bytes(field, take_with_length(row, p, diags)?),
    })
}

fn date(b: &[u8]) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        uint_at(b, 0, 2),
        uint_at(b, 2, 1),
        uint_at(b, 3, 1)
    )
}
