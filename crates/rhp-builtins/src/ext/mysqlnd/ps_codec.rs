//! Port of mysqlnd_ps_codec.c: the values of the binary protocol, and the
//! request that executes a statement with its parameters.

use rhp_values::ops::deref;
use rhp_values::{conv, fmt, PhpStr, Value};

use super::alloc::{self, collect_memory_statistics, Block};
use super::enum_n_def::*;
use super::ps::{ParamBind, StmtData};
use super::structs::{Cx, Diags, Field};
use super::wireprotocol::{net_field_length, net_store_length};
use crate::ext::standard::formatted_print::zval_get_double;
use crate::zend::zpp;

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

/// `%0*u`
fn pad(out: &mut Vec<u8>, v: u32, width: usize) {
    let start = out.len();
    out.resize(start + width, b'0');
    let (mut v, mut at) = (v, out.len());
    while v != 0 {
        if at == start {
            out.insert(start, b'0');
            at += 1;
        }
        at -= 1;
        out[at] = b'0' + (v % 10) as u8;
        v /= 10;
    }
}

/// `%04u-%02u-%02u`
fn date(out: &mut Vec<u8>, b: &[u8]) {
    pad(out, uint_at(b, 0, 2), 4);
    out.push(b'-');
    pad(out, uint_at(b, 2, 1), 2);
    out.push(b'-');
    pad(out, uint_at(b, 3, 1), 2);
}

/// `%02u:%02u:%02u`, and `.%0*u` of the microseconds for a column that has a
/// fraction.
fn time(out: &mut Vec<u8>, [hour, minute, second]: [u32; 3], decimals: u32, second_part: u32) {
    pad(out, hour, 2);
    out.push(b':');
    pad(out, minute, 2);
    out.push(b':');
    pad(out, second, 2);
    if (1..=6).contains(&decimals) {
        // sint4korr, then a double: a negative one has no unsigned value.
        let v = f64::from(second_part as i32) / 10f64.powi(6 - decimals as i32);
        out.push(b'.');
        pad(out, v as u32, decimals as usize);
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
            let us = if b.len() >= 12 { uint_at(b, 8, 4) } else { 0 };
            let mut out = Vec::with_capacity(32);
            if b.first().is_some_and(|n| *n != 0) {
                out.push(b'-');
            }
            let hms = [hour, uint_at(b, 6, 1), uint_at(b, 7, 1)];
            time(&mut out, hms, field.decimals, us);
            Value::str(out)
        }
        FetchFunc::Date => {
            let b = take_with_length(row, p, diags)?;
            enough(b, 4, diags)?;
            let mut out = Vec::with_capacity(16);
            date(&mut out, b);
            Value::str(out)
        }
        FetchFunc::Datetime => {
            let b = take_with_length(row, p, diags)?;
            enough(b, 4, diags)?;
            let at = |n: usize| if b.len() >= 7 { uint_at(b, n, 1) } else { 0 };
            let us = if b.len() >= 11 { uint_at(b, 7, 4) } else { 0 };
            let mut out = Vec::with_capacity(32);
            date(&mut out, b);
            out.push(b' ');
            time(&mut out, [at(4), at(5), at(6)], field.decimals, us);
            Value::str(out)
        }
        FetchFunc::String => Value::Str(PhpStr::from_slice(take_with_length(row, p, diags)?)),
        FetchFunc::Bit => ps_fetch_from_1_to_8_bytes(field, take_with_length(row, p, diags)?),
    })
}

/// The parameters while a request is made. `copies` are the values that had
/// to be converted: the script's variables stay as they are.
struct Params {
    /// The array of the C's copies, made for the first one.
    copies_block: Option<Block>,
    binds: Vec<ParamBind>,
    copies: Vec<Option<Value>>,
}

impl Params {
    /// The variable's value now.
    fn parameter(&self, i: usize) -> Value {
        self.binds[i].zv.as_ref().map_or(Value::Null, deref)
    }

    /// `mysqlnd_stmt_copy_it`, as far as it allocates.
    fn copy_it(&mut self) {
        self.copies_block
            .get_or_insert_with(|| Block::ecalloc(alloc::SIZEOF_ZVAL));
    }

    /// Whether `calculate_param_values_size` of the C copies a value that is
    /// not NULL: one bound twice, or not of the type it is bound as.
    fn copied(&self, i: usize, v: &Value) -> bool {
        let same = |b: &ParamBind| match (&b.zv, &self.binds[i].zv) {
            (Some(Value::Ref(a)), Some(Value::Ref(b))) => std::rc::Rc::ptr_eq(a, b),
            _ => false,
        };
        let type_ = self.binds[i].type_;
        type_ == MYSQL_TYPE_DOUBLE && !matches!(v, Value::Float(_))
            || type_ == MYSQL_TYPE_VAR_STRING && !matches!(v, Value::Str(_))
            || self.binds[i + 1..].iter().any(same)
    }

    /// `copies && !Z_ISUNDEF(copies[i]) ? &copies[i] : parameter`.
    fn data(&self, i: usize) -> Value {
        match &self.copies[i] {
            Some(v) => v.clone(),
            None => self.parameter(i),
        }
    }

    /// `mysqlnd_stmt_execute_prepare_param_types`: values for integers. One
    /// that does not fit is sent as a string (bug #52891), and the types have
    /// to be sent again next time, which is what this returns.
    fn prepare_param_types(&mut self, stmt: &StmtData, cx: &mut Cx) -> bool {
        let mut resend_types_next_time = false;
        for i in 0..self.binds.len() {
            if !matches!(
                self.binds[i].type_,
                MYSQL_TYPE_LONG | MYSQL_TYPE_LONGLONG | MYSQL_TYPE_TINY
            ) {
                continue;
            }
            let parameter = self.parameter(i);
            if matches!(parameter, Value::Null | Value::Int(_)) {
                continue;
            }
            self.copy_it();
            // An error handler's exception does not stop the C.
            let d = zval_get_double(cx.host, &parameter);
            let d = cx.hold(d).unwrap_or_else(|| conv::to_float(&parameter));
            let v = if d >= i64::MAX as f64 || d < i64::MIN as f64 {
                resend_types_next_time = true;
                stmt.send_types_to_server.set(true);
                let s = zpp::zval_get_string(cx.host, &parameter);
                Value::str(cx.hold(s).unwrap_or_default())
            } else {
                let n = zpp::zval_get_long(cx.host, &parameter);
                Value::Int(cx.hold(n).unwrap_or_else(|| conv::to_int(&parameter)))
            };
            self.copies[i] = Some(v);
        }
        resend_types_next_time
    }

    /// `mysqlnd_stmt_execute_store_types`.
    fn store_types(&self, request: &mut Vec<u8>) {
        for (i, bind) in self.binds.iter().enumerate() {
            // The integers are 64 bits wide.
            let type_ = match bind.type_ {
                MYSQL_TYPE_LONG | MYSQL_TYPE_LONGLONG => match self.data(i) {
                    Value::Str(_) => MYSQL_TYPE_VAR_STRING,
                    _ => MYSQL_TYPE_LONGLONG,
                },
                t => t,
            };
            request.extend_from_slice(&u16::from(type_).to_le_bytes());
        }
    }

    /// `mysqlnd_stmt_execute_calculate_param_values_size`: how much room the
    /// values need, and the ones that are not strings yet as strings.
    fn calculate_param_values_size(&mut self, cx: &mut Cx) -> Result<usize, Fail> {
        let mut data_size = 0;
        for i in 0..self.binds.len() {
            let bind = &self.binds[i];
            let v = self.parameter(i);
            if bind.type_ != MYSQL_TYPE_LONG_BLOB && matches!(v, Value::Null) {
                continue;
            }
            if collect_memory_statistics() && self.copied(i, &v) {
                self.copy_it();
            }
            let bind = &self.binds[i];
            match bind.type_ {
                MYSQL_TYPE_DOUBLE => data_size += 8,
                MYSQL_TYPE_LONGLONG | MYSQL_TYPE_LONG => {
                    data_size += match self.data(i) {
                        Value::Str(s) => 8 + s.len(),
                        _ => 8,
                    }
                }
                MYSQL_TYPE_LONG_BLOB => data_size += usize::from(!bind.blob_used),
                MYSQL_TYPE_VAR_STRING => {
                    // At most 8 bytes for the length.
                    data_size += 8;
                    data_size += if let Value::Str(s) = &v {
                        s.len()
                    } else {
                        let s = zpp::zval_get_string(cx.host, &v);
                        let s = cx.hold(s).ok_or(Fail)?;
                        let len = s.len();
                        self.copies[i] = Some(Value::str(s));
                        len
                    };
                }
                _ => {}
            }
        }
        Ok(data_size)
    }

    /// `mysqlnd_stmt_execute_store_param_values`.
    fn store_param_values(
        &self,
        stmt: &StmtData,
        cx: &mut Cx,
        request: &mut Vec<u8>,
        null_byte_offset: usize,
    ) {
        fn send_string(request: &mut Vec<u8>, s: &[u8]) {
            net_store_length(request, s.len() as u64);
            request.extend_from_slice(s);
        }
        for (i, bind) in self.binds.iter().enumerate() {
            match (bind.type_, self.data(i)) {
                (_, Value::Null) => request[null_byte_offset + i / 8] |= 1 << (i & 7),
                (MYSQL_TYPE_DOUBLE, v) => {
                    let d = zval_get_double(cx.host, &v);
                    let d = cx.hold(d).unwrap_or_else(|| conv::to_float(&v));
                    request.extend_from_slice(&d.to_le_bytes());
                }
                (
                    MYSQL_TYPE_LONGLONG | MYSQL_TYPE_LONG | MYSQL_TYPE_TINY | MYSQL_TYPE_VAR_STRING,
                    Value::Str(s),
                ) => send_string(request, s.as_bytes()),
                (MYSQL_TYPE_LONGLONG, v) => {
                    request.extend_from_slice(&conv::to_int(&v).to_le_bytes())
                }
                (MYSQL_TYPE_LONG, v) => {
                    request.extend_from_slice(&(conv::to_int(&v) as i32).to_le_bytes())
                }
                (MYSQL_TYPE_TINY, v) => request.push(conv::to_int(&v) as u8),
                (MYSQL_TYPE_LONG_BLOB, _) => {
                    if bind.blob_used {
                        // The server has the data already.
                        let mut binds = stmt.param_bind.borrow_mut();
                        if let Some(b) = binds.as_mut().and_then(|b| b.get_mut(i)) {
                            b.blob_used = false;
                        }
                    } else {
                        net_store_length(request, 0);
                    }
                }
                // Only when PHP code changed the variable since it was
                // converted.
                (MYSQL_TYPE_VAR_STRING, v) => send_string(request, &conv::to_string_bytes(&v)),
                _ => request[null_byte_offset + i / 8] |= 1 << (i & 7),
            }
        }
    }
}

/// `mysqlnd_stmt_execute_check_n_enlarge_buffer`: the buffer the C would
/// have to allocate because the statement's own is too small.
struct Buffer {
    len: usize,
    block: Block,
}

impl Buffer {
    fn check_n_enlarge(&mut self, offset: usize, needed_bytes: usize) {
        const OVERALLOC: usize = 5;
        if self.len - offset < needed_bytes + OVERALLOC {
            self.len = offset + needed_bytes + OVERALLOC;
            self.block = Block::emalloc(self.len);
        }
    }
}

/// `mysqlnd_stmt_execute_generate_request`, with
/// `mysqlnd_stmt_execute_store_params`. Returns what stands for the memory of
/// a request that does not fit the statement's buffer.
pub(super) fn execute_generate_request(
    stmt: &StmtData,
    cx: &mut Cx,
    request: &mut Vec<u8>,
) -> Result<Block, Fail> {
    request.extend_from_slice(&stmt.stmt_id.get().to_le_bytes());
    request.push(stmt.flags.get() as u8);
    // The iteration count.
    request.extend_from_slice(&1u32.to_le_bytes());
    let mut buffer = Buffer {
        len: MYSQLND_NET_CMD_BUFFER_MIN_SIZE,
        block: Block::default(),
    };
    if stmt.param_count.get() == 0 {
        return Ok(buffer.block);
    }
    // Converting a parameter can run PHP code that binds others.
    let binds = stmt.param_bind.borrow().clone().ok_or(Fail)?;
    let null_byte_offset = request.len();
    buffer.check_n_enlarge(null_byte_offset, binds.len().div_ceil(8));
    request.resize(null_byte_offset + binds.len().div_ceil(8), 0);
    let mut params = Params {
        copies_block: None,
        copies: vec![None; binds.len()],
        binds,
    };
    let resend_types_next_time = params.prepare_param_types(stmt, cx);
    let send_types = stmt.send_types_to_server.get();
    request.push(send_types.into());
    if send_types {
        buffer.check_n_enlarge(request.len(), 2 * params.binds.len());
        params.store_types(request);
    }
    stmt.send_types_to_server.set(resend_types_next_time);
    let data_size = params.calculate_param_values_size(cx)?;
    buffer.check_n_enlarge(request.len(), data_size);
    request.reserve_exact(data_size);
    params.store_param_values(stmt, cx, request, null_byte_offset);
    Ok(buffer.block)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pads_like_printf() {
        for (v, width) in [
            (0, 2),
            (7, 2),
            (59, 2),
            (838, 2),
            (u32::MAX, 2),
            (0, 6),
            (12, 4),
        ] {
            let mut out = b"x".to_vec();
            pad(&mut out, v, width);
            assert_eq!(out, format!("x{v:0width$}").into_bytes());
        }
    }
}
