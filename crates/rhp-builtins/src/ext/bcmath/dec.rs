//! The decimal arithmetic of the bc functions, on `num-bigint` integers.
//!
//! This is rhp's own implementation, not php's libbcmath, which is LGPL
//! (docs/design/libraries.md): every operation is exact integer arithmetic
//! on `mant / 10^scale`, cut toward zero at the scale asked for, which is
//! how the PHP manual defines the results. The php goldens, the phpt files
//! and the differential sweep (tools/rhp-difftest) check it against php.

use num_bigint::{BigInt, BigUint, Sign};
use num_integer::Integer;
use num_traits::{One, Signed, ToPrimitive, Zero};
use rhp_values::mem;

/// php's `RoundingMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rounding {
    HalfAwayFromZero,
    HalfTowardsZero,
    HalfEven,
    HalfOdd,
    TowardsZero,
    AwayFromZero,
    NegativeInfinity,
    PositiveInfinity,
}

/// Why a power has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PowError {
    /// Zero to a negative power.
    DivideByZero,
    /// The digits of the full power overflow a `size_t`.
    TooManyDigits,
}

/// Why a modular power has no result, in the order php checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PowModError {
    BaseHasFraction,
    ExponentHasFraction,
    ExponentIsNegative,
    ModulusHasFraction,
    ModulusIsZero,
}

/// `mant / 10^scale`, with the smallest `scale` that holds the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Dec {
    mant: BigInt,
    scale: usize,
}

fn ten_pow(n: usize) -> BigUint {
    BigUint::from(10u32).pow(n as u32)
}

/// Whether php could allocate a string of about `len` bytes: past its hard
/// memory limit the request ends (recorded for the VM), and the caller
/// must not compute it.
fn string_ok(len: usize) -> bool {
    mem::alloc_check(mem::zstr_size(len.saturating_add(2).min(usize::MAX / 2)))
}

/// [`string_ok`] for the buffers php takes for a power whose full result
/// has `words * exponent` groups of 8 digits.
fn power_ok(words: usize, exponent: usize) -> bool {
    match words.checked_mul(exponent) {
        Some(n) => match n.checked_mul(24) {
            Some(bytes) => mem::alloc_check(bytes),
            // Records php's "Possible integer overflow in memory
            // allocation".
            None => mem::reserve_safe(n, 24, 0),
        },
        None => mem::reserve_safe(words, exponent, 0),
    }
}

impl Dec {
    pub(super) fn zero() -> Dec {
        Dec {
            mant: BigInt::zero(),
            scale: 0,
        }
    }

    fn one() -> Dec {
        Dec {
            mant: BigInt::one(),
            scale: 0,
        }
    }

    pub(super) fn from_int(n: i64) -> Dec {
        Dec {
            mant: n.into(),
            scale: 0,
        }
    }

    /// `mant / 10^scale` in lowest terms: the zeros that end the fraction
    /// go, in steps of falling powers of ten.
    fn new(mut mant: BigInt, mut scale: usize) -> Dec {
        if mant.is_zero() {
            return Dec::zero();
        }
        // 10^k divides the mantissa only if 2^k does.
        let twos = |m: &BigInt| m.trailing_zeros().unwrap_or(0) as usize;
        let mut step = scale.min(twos(&mant));
        while step > 0 {
            let (q, r) = mant.div_rem(&ten_pow(step).into());
            if r.is_zero() {
                mant = q;
                scale -= step;
                step = step.min(scale).min(twos(&mant));
            } else {
                step /= 2;
            }
        }
        Dec { mant, scale }
    }

    /// A number string, `[+-]?[0-9]*(\.[0-9]*)?` over the whole string (an
    /// empty one is 0), and the digits written after its point.
    pub(super) fn parse(s: &[u8]) -> Option<(Dec, usize)> {
        let (neg, body) = match s {
            [b'-', rest @ ..] => (true, rest),
            [b'+', rest @ ..] => (false, rest),
            _ => (false, s),
        };
        let mut parts = body.splitn(2, |&c| c == b'.');
        let int = parts.next().unwrap_or_default();
        let frac = parts.next().unwrap_or_default();
        if !int.iter().chain(frac).all(u8::is_ascii_digit) {
            return None;
        }
        let used = frac.iter().rposition(|&c| c != b'0').map_or(0, |i| i + 1);
        let mut digits: Vec<u8> = int.iter().skip_while(|&&c| c == b'0').copied().collect();
        digits.extend_from_slice(&frac[..used]);
        if digits.iter().all(|&c| c == b'0') {
            return Some((Dec::zero(), frac.len()));
        }
        digits.iter_mut().for_each(|c| *c -= b'0');
        let sign = if neg { Sign::Minus } else { Sign::Plus };
        let mant = BigInt::from_radix_be(sign, &digits, 10)?;
        Some((Dec { mant, scale: used }, frac.len()))
    }

    pub(super) fn is_zero(&self) -> bool {
        self.mant.is_zero()
    }

    pub(super) fn is_negative(&self) -> bool {
        self.mant.is_negative()
    }

    /// The digits its fraction needs.
    pub(super) fn scale(&self) -> usize {
        self.scale
    }

    /// Cut toward zero to at most `scale` fractional digits.
    pub(super) fn trunc(&self, scale: usize) -> Dec {
        if self.scale <= scale {
            return self.clone();
        }
        let cut = &self.mant / BigInt::from(ten_pow(self.scale - scale));
        Dec::new(cut, scale)
    }

    /// The two mantissas at the larger of the scales, and that scale.
    fn align(&self, other: &Dec) -> (BigInt, BigInt, usize) {
        let scale = self.scale.max(other.scale);
        let at = |d: &Dec| match scale - d.scale {
            0 => d.mant.clone(),
            n => &d.mant * BigInt::from(ten_pow(n)),
        };
        (at(self), at(other), scale)
    }

    pub(super) fn add(&self, other: &Dec) -> Dec {
        let (a, b, scale) = self.align(other);
        Dec::new(a + b, scale)
    }

    pub(super) fn sub(&self, other: &Dec) -> Dec {
        let (a, b, scale) = self.align(other);
        Dec::new(a - b, scale)
    }

    pub(super) fn mul(&self, other: &Dec) -> Dec {
        Dec::new(&self.mant * &other.mant, self.scale + other.scale)
    }

    /// The quotient cut to `scale` digits; `None` for a zero divisor.
    pub(super) fn div(&self, other: &Dec, scale: usize) -> Option<Dec> {
        if other.is_zero() {
            return None;
        }
        if self.is_zero() || !string_ok(scale) {
            return Some(Dec::zero());
        }
        // a / 10^x over b / 10^y, times 10^scale.
        let (mut num, mut den) = (self.mant.clone(), other.mant.clone());
        let up = other.scale + scale;
        match up.cmp(&self.scale) {
            std::cmp::Ordering::Greater => num *= BigInt::from(ten_pow(up - self.scale)),
            std::cmp::Ordering::Less => den *= BigInt::from(ten_pow(self.scale - up)),
            std::cmp::Ordering::Equal => {}
        }
        Some(Dec::new(num / den, scale))
    }

    /// The integer quotient and the remainder (its sign is the dividend's)
    /// cut to `scale` digits; `None` for a zero divisor.
    pub(super) fn divmod(&self, other: &Dec, scale: usize) -> Option<(Dec, Dec)> {
        if other.is_zero() {
            return None;
        }
        let (a, b, common) = self.align(other);
        let (q, r) = a.div_rem(&b);
        Some((Dec::new(q, 0), Dec::new(r, common).trunc(scale)))
    }

    /// The exponent as php's `long`: 0 when its magnitude is above
    /// `LONG_MAX`.
    pub(super) fn to_long(&self) -> i64 {
        match self.trunc(0).mant.to_i64() {
            Some(i64::MIN) | None => 0,
            Some(n) => n,
        }
    }

    /// The digits before the point (at least one).
    fn int_digits(&self) -> usize {
        self.digits().len().saturating_sub(self.scale).max(1)
    }

    /// `self^exponent` cut to `scale` digits.
    pub(super) fn pow(&self, exponent: i64, scale: usize) -> Result<Dec, PowError> {
        if exponent == 0 {
            return Ok(Dec::one());
        }
        if self.is_zero() {
            return if exponent < 0 {
                Err(PowError::DivideByZero)
            } else {
                Ok(Dec::zero())
            };
        }
        let e = exponent.unsigned_abs() as usize;
        let int = self.int_digits();
        let full = int
            .checked_mul(e)
            .zip(self.scale.checked_mul(e))
            .and_then(|(i, f)| i.checked_add(f));
        let Some(full) = full else {
            return Err(PowError::TooManyDigits);
        };
        // The memory php asks for: three buffers of 8 bytes for every 8
        // digits of the full power. Past memory_limit the request ends here.
        let small = int + self.scale <= 8 && full <= 16;
        let words = self.digits().len().div_ceil(8);
        if !small && !power_ok(words, e) {
            return Ok(Dec::zero());
        }
        let Ok(e) = u32::try_from(e) else {
            // Only ±1 fits in memory: its power is ±1.
            let odd = e % 2 == 1;
            let one = Dec::one();
            return Ok(if odd && self.is_negative() {
                Dec::zero().sub(&one)
            } else {
                one
            });
        };
        let power = Dec {
            // In lowest terms like self: a mantissa that 10 does not divide
            // lacks 2 or 5, and so do its powers.
            mant: self.mant.pow(e),
            scale: self.scale * e as usize,
        };
        if exponent < 0 {
            // self is not zero.
            Ok(Dec::one().div(&power, scale).unwrap_or_else(Dec::zero))
        } else {
            Ok(power.trunc(scale))
        }
    }

    /// `self^exponent mod modulus`, with the sign of the full power.
    pub(super) fn powmod(&self, exponent: &Dec, modulus: &Dec) -> Result<Dec, PowModError> {
        if self.scale != 0 {
            return Err(PowModError::BaseHasFraction);
        }
        if exponent.scale != 0 {
            return Err(PowModError::ExponentHasFraction);
        }
        if exponent.is_negative() {
            return Err(PowModError::ExponentIsNegative);
        }
        if modulus.scale != 0 {
            return Err(PowModError::ModulusHasFraction);
        }
        if modulus.is_zero() {
            return Err(PowModError::ModulusIsZero);
        }
        let r = self
            .mant
            .magnitude()
            .modpow(exponent.mant.magnitude(), modulus.mant.magnitude());
        let neg = self.is_negative() && exponent.mant.is_odd();
        let r = BigInt::from(r);
        Ok(Dec::new(if neg { -r } else { r }, 0))
    }

    /// The square root cut to `scale` digits; `None` for a negative number.
    pub(super) fn sqrt(&self, scale: usize) -> Option<Dec> {
        if self.is_negative() {
            return None;
        }
        if self.is_zero() || !string_ok(scale) {
            return Some(Dec::zero());
        }
        // floor(sqrt(v) * 10^s) = floor(sqrt(v * 10^2s)), for an s that
        // keeps the radicand whole.
        let s = scale.max(self.scale.div_ceil(2));
        let radicand = &self.mant * BigInt::from(ten_pow(2 * s - self.scale));
        Some(Dec::new(radicand.sqrt(), s).trunc(scale))
    }

    /// Compare the numbers cut to `scale` digits: -1, 0 or 1.
    pub(super) fn cmp_at(&self, other: &Dec, scale: usize) -> i64 {
        let (a, b, _) = self.trunc(scale).align(&other.trunc(scale));
        a.cmp(&b) as i64
    }

    pub(super) fn floor(&self) -> Dec {
        self.round(0, Rounding::NegativeInfinity).0
    }

    pub(super) fn ceil(&self) -> Dec {
        self.round(0, Rounding::PositiveInfinity).0
    }

    /// Round to `precision` digits after the point (before it when
    /// negative): the number, and the digits php shows after its point.
    pub(super) fn round(&self, precision: i64, mode: Rounding) -> (Dec, usize) {
        let shown = usize::try_from(precision).unwrap_or(0);
        let cut = self.scale as i128 - i128::from(precision);
        if cut <= 0 || self.is_zero() {
            return (self.clone(), shown);
        }
        // Decide between the multiples of 10^-precision below and above the
        // magnitude: `rest` is how it compares with half the way.
        let digits = self.digits().len() as i128;
        let (low, exact, half) = if cut > digits {
            (BigUint::zero(), false, std::cmp::Ordering::Less)
        } else {
            let unit = ten_pow(cut as usize);
            let (q, r) = self.mant.magnitude().div_rem(&unit);
            let half = (&r * 2u32).cmp(&unit);
            (q, r.is_zero(), half)
        };
        let up = !exact
            && match mode {
                Rounding::TowardsZero => false,
                Rounding::AwayFromZero => true,
                Rounding::NegativeInfinity => self.is_negative(),
                Rounding::PositiveInfinity => !self.is_negative(),
                _ if half.is_ne() => half.is_gt(),
                Rounding::HalfAwayFromZero => true,
                Rounding::HalfTowardsZero => false,
                Rounding::HalfEven => low.is_odd(),
                Rounding::HalfOdd => low.is_even(),
            };
        let n = if up { low + 1u32 } else { low };
        if n.is_zero() {
            return (Dec::zero(), shown);
        }
        let mut n = BigInt::from(n);
        if self.is_negative() {
            n = -n;
        }
        if precision >= 0 {
            return (Dec::new(n, shown), shown);
        }
        // Past memory_limit the request ends here.
        let zeros = precision.unsigned_abs() as usize;
        if !string_ok(zeros) {
            return (Dec::zero(), 0);
        }
        (Dec::new(n * BigInt::from(ten_pow(zeros)), 0), 0)
    }

    /// The mantissa's decimal digits.
    fn digits(&self) -> Vec<u8> {
        self.mant.magnitude().to_str_radix(10).into_bytes()
    }

    /// The number with exactly `scale` digits after the point, cut or
    /// padded with zeros; what is cut to zero has no sign.
    pub(super) fn format(&self, scale: usize) -> Vec<u8> {
        let cut;
        let d = if self.scale > scale {
            cut = self.trunc(scale);
            &cut
        } else {
            self
        };
        let digits = d.digits();
        let int_len = digits.len().saturating_sub(d.scale);
        let (int, frac) = digits.split_at(int_len);
        if !string_ok(int_len + scale) {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(int_len.max(1) + scale + 2);
        if d.is_negative() {
            out.push(b'-');
        }
        out.extend_from_slice(if int.is_empty() { b"0" } else { int });
        if scale > 0 {
            out.push(b'.');
            let point = out.len();
            out.resize(point + d.scale - frac.len(), b'0');
            out.extend_from_slice(frac);
            out.resize(point + scale, b'0');
        }
        out
    }
}

#[cfg(test)]
#[path = "dec_tests.rs"]
mod tests;
