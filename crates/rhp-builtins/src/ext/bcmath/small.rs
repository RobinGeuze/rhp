//! Sums and products of numbers of up to 18 digits, without the limbs of
//! [`super::dec`]: most of what bcadd(), bcsub() and bcmul() are given.

use rhp_values::Value;

use crate::Thrown;

/// The most digits of an operand.
const DIGITS: usize = 18;
/// The largest scale of a result.
pub(super) const SCALE: usize = 40;

/// 10^`n`, for `n` up to 38.
fn ten_to(n: usize) -> i128 {
    const TENS: [i128; 39] = {
        let mut t = [1; 39];
        let mut i = 1;
        while i < 39 {
            t[i] = t[i - 1] * 10;
            i += 1;
        }
        t
    };
    TENS[n]
}

/// A number string of few digits: its digits as an integer, and how many
/// of them are decimals. `None`: another value, or [`super::dec`]'s to
/// read or refuse.
#[inline]
pub(super) fn parse(v: &Value) -> Option<(i128, usize)> {
    let Value::Str(s) = v else { return None };
    let s = s.as_bytes();
    let (neg, digits) = match s {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, s),
    };
    if digits.len() > DIGITS {
        return None;
    }
    let (mut n, mut frac, mut point) = (0i64, 0, false);
    for &c in digits {
        match c {
            b'0'..=b'9' => {
                n = n * 10 + i64::from(c - b'0');
                frac += usize::from(point);
            }
            b'.' if !point => point = true,
            _ => return None,
        }
    }
    Some((i128::from(if neg { -n } else { n }), frac))
}

/// The digits of `n` (see [`parse`]) with `frac` decimals, which it has at
/// most.
#[inline]
pub(super) fn at((n, has): (i128, usize), frac: usize) -> i128 {
    if has == frac {
        n
    } else {
        n * ten_to(frac - has)
    }
}

/// `a` and `b`, both with `frac` decimals, compared after they are cut to
/// `scale` decimals: -1, 0 or 1.
pub(super) fn compare(a: i128, b: i128, frac: usize, scale: usize) -> i64 {
    let cut = |n: i128| match frac.saturating_sub(scale) {
        0 => n,
        extra => n / ten_to(extra),
    };
    cut(a).cmp(&cut(b)) as i64
}

/// `n / 10^frac` as `Dec::format` writes it: cut to `scale` decimals or
/// padded to them, a zero without a sign.
pub(super) fn format(n: i128, frac: usize, scale: usize) -> Result<Value, Thrown> {
    let mut m = n.unsigned_abs();
    let kept = frac.min(scale);
    if frac > kept {
        m /= ten_to(frac - kept) as u128;
    }
    let negative = n < 0 && m != 0;
    // A sign, 39 digits, a point, the padding.
    let mut out = [b'0'; 42 + SCALE];
    let end = out.len();
    let mut i = end - (scale - kept);
    let mut left = kept;
    let mut digit = |d: u8, i: &mut usize| {
        *i -= 1;
        out[*i] = b'0' + d;
        if left > 0 {
            left -= 1;
            if left == 0 {
                *i -= 1;
                out[*i] = b'.';
            }
            return true;
        }
        false
    };
    // (With only padding after the point, the point goes before that.)
    if kept == 0 && scale > 0 {
        i -= 1;
    }
    while m > u128::from(u64::MAX) {
        digit((m % 10) as u8, &mut i);
        m /= 10;
    }
    let mut m = m as u64;
    // At least one digit before the point.
    while digit((m % 10) as u8, &mut i) || m >= 10 {
        m /= 10;
    }
    if kept == 0 && scale > 0 {
        out[end - scale - 1] = b'.';
    }
    if negative {
        i -= 1;
        out[i] = b'-';
    }
    Ok(Value::str(&out[i..]))
}

#[cfg(test)]
mod tests;
