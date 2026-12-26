//! The decimal arithmetic of the bc functions.
//!
//! This is rhp's own implementation, not php's libbcmath, which is LGPL
//! (docs/design/libraries.md): every operation is exact arithmetic on
//! numbers in base 10^9, cut toward zero at the scale asked for, which is
//! how the PHP manual defines the results. In a decimal base, what only
//! reads, cuts, adds or prints digits takes time linear in them. Products of
//! two long numbers, their quotients, roots and modular powers go through
//! `num-bigint`. The php goldens, the phpt files and the differential sweep
//! (tools/rhp-difftest) check it against php.

use std::cmp::Ordering;

use num_bigint::BigUint;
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

/// The digits of a limb, and its base.
const DIGITS: usize = 9;
const BASE: u32 = 1_000_000_000;

/// The limbs the shorter factor has when a product goes through
/// `num-bigint`.
const LONG_PRODUCT: usize = 40;

const TENS: [u32; DIGITS] = [
    1,
    10,
    100,
    1_000,
    10_000,
    100_000,
    1_000_000,
    10_000_000,
    100_000_000,
];

/// The sum of `limbs[i] * BASE^(lo + i)`, negated when `neg`. No limb at
/// either end is zero, so that a number has one form and the zeros that end
/// it take no space; zero has no limb, `lo` 0 and no sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Dec {
    neg: bool,
    limbs: Vec<u32>,
    lo: i64,
}

/// The limb and the digit in it of the digit with the weight `10^at`.
fn place(at: i64) -> (i64, usize) {
    let digits = DIGITS as i64;
    (at.div_euclid(digits), at.rem_euclid(digits) as usize)
}

/// The value of up to [`DIGITS`] digits.
fn limb_of(digits: &[u8]) -> u32 {
    digits.iter().fold(0, |n, &c| n * 10 + u32::from(c - b'0'))
}

/// The digits of a limb, with its leading zeros.
fn limb_digits(mut limb: u32) -> [u8; DIGITS] {
    let mut out = [b'0'; DIGITS];
    for c in out.iter_mut().rev() {
        *c += (limb % 10) as u8;
        limb /= 10;
    }
    out
}

fn limb_len(limb: u32) -> usize {
    TENS.iter().take_while(|&&t| t <= limb).count()
}

/// `a * b`, limb by limb.
fn short_product(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry = 0u64;
        for (o, &y) in out[i..].iter_mut().zip(b) {
            let t = u64::from(*o) + u64::from(x) * u64::from(y) + carry;
            *o = (t % u64::from(BASE)) as u32;
            carry = t / u64::from(BASE);
        }
        out[i + b.len()] = carry as u32;
    }
    out
}

/// `a * b` as one product of binary integers that hold a limb in every 96
/// bits: room for the sum of 2^36 products of two limbs, so that no column
/// of the product runs into the next one.
fn long_product(a: &[u32], b: &[u32]) -> Vec<u32> {
    let spread = |v: &[u32]| BigUint::new(v.iter().flat_map(|&l| [l, 0, 0]).collect());
    let columns = (spread(a) * spread(b)).to_u32_digits();
    let mut out = Vec::with_capacity(a.len() + b.len());
    let mut carry = 0u128;
    for column in columns.chunks(3) {
        let sum = column
            .iter()
            .rev()
            .fold(0u128, |n, &w| n << 32 | u128::from(w));
        let t = sum + carry;
        out.push((t % u128::from(BASE)) as u32);
        carry = t / u128::from(BASE);
    }
    while carry > 0 {
        out.push((carry % u128::from(BASE)) as u32);
        carry /= u128::from(BASE);
    }
    out
}

/// `v * by`, one limb longer.
fn scaled_limbs(v: &[u32], by: u32) -> Vec<u32> {
    short_product(&[by], v)
}

/// The binary integer the limbs stand for: halves first, so that long
/// numbers gain from `num-bigint`'s fast products.
fn binary(limbs: &[u32]) -> BigUint {
    if limbs.len() <= LONG_PRODUCT {
        return limbs
            .iter()
            .rev()
            .fold(BigUint::ZERO, |n, &limb| n * BASE + limb);
    }
    let (low, high) = limbs.split_at(limbs.len() / 2);
    binary(high) * BigUint::from(BASE).pow(low.len() as u32) + binary(low)
}

/// Whether `num-bigint` divides `num` limbs by `den` limbs faster than the
/// loop in [`quotient`] does. That one takes a step for every limb of the
/// divisor and every limb of the quotient; what the other one takes is
/// mostly the change of base and back, measured to grow like the length to
/// the power 1.5, two steps for each.
fn long_division(num: usize, den: usize) -> bool {
    let steps = num.saturating_sub(den) as f64 * den as f64;
    den >= LONG_PRODUCT && steps > 2.0 * (num as f64).powf(1.5)
}

/// [`quotient`] as one division of binary integers.
fn long_quotient(num: &[u32], pad: usize, den: &[u32]) -> Vec<u32> {
    let num = [vec![0; pad].as_slice(), num].concat();
    let digits = (binary(&num) / binary(den)).to_str_radix(10).into_bytes();
    let mut limbs: Vec<u32> = digits.rchunks(DIGITS).map(limb_of).collect();
    limbs.reverse();
    limbs
}

/// The limbs of `num * BASE^pad / den`, the highest first, and how many
/// more there would be, all zero, when the division came out even.
fn quotient(num: &[u32], pad: usize, den: &[u32]) -> (Vec<u32>, usize) {
    if long_division(num.len() + pad, den.len()) {
        return (long_quotient(num, pad, den), 0);
    }
    let base = u64::from(BASE);
    let mut out = Vec::new();
    if let [den] = *den {
        let den = u64::from(den);
        let mut rem = 0u64;
        for i in (0..num.len() + pad).rev() {
            if rem == 0 && i < pad {
                return (out, i + 1);
            }
            let digit = if i < pad { 0 } else { num[i - pad] };
            let t = rem * base + u64::from(digit);
            out.push((t / den) as u32);
            rem = t % den;
        }
        return (out, 0);
    }
    // Long division (Knuth's algorithm D): with the top limb of the divisor
    // at least BASE / 2, the two top limbs of the remainder guess a limb of
    // the quotient at most two too high.
    let n = den.len();
    let by = BASE / (den[n - 1] + 1);
    let den = &scaled_limbs(den, by)[..n];
    let num = scaled_limbs(num, by);
    let len = num.len() + pad;
    if len < n {
        return (out, 0);
    }
    let digit = |i: usize| if i < pad { 0 } else { num[i - pad] };
    let (d1, d2) = (u64::from(den[n - 1]), u64::from(den[n - 2]));
    // The remainder, and the limb brought down below it.
    let mut rem = vec![0u32; n + 1];
    for (k, r) in rem[1..n].iter_mut().enumerate() {
        *r = digit(len - n + 1 + k);
    }
    for i in (0..=len - n).rev() {
        if i < pad && rem.iter().all(|&r| r == 0) {
            return (out, i + 1);
        }
        rem[0] = digit(i);
        let top = u64::from(rem[n]) * base + u64::from(rem[n - 1]);
        let (mut q, mut r) = (top / d1, top % d1);
        while q >= base || q * d2 > r * base + u64::from(rem[n - 2]) {
            q -= 1;
            r += d1;
            if r >= base {
                break;
            }
        }
        // rem -= q * den; `owed` is what the limbs above still lose.
        let mut owed = 0u64;
        for (r, &d) in rem.iter_mut().zip(den) {
            let t = q * u64::from(d) + owed;
            let low = (t % base) as u32;
            owed = t / base;
            if *r < low {
                *r += BASE;
                owed += 1;
            }
            *r -= low;
        }
        if u64::from(rem[n]) < owed {
            // One too high after all: the divisor goes back in.
            q -= 1;
            let mut carry = 0;
            for (r, &d) in rem.iter_mut().zip(den) {
                let t = *r + d + carry;
                carry = u32::from(t >= BASE);
                *r = t - carry * BASE;
            }
        }
        out.push(q as u32);
        rem.copy_within(..n, 1);
        rem[0] = 0;
    }
    (out, 0)
}

/// Whether php could allocate a string of about `len` bytes: past its hard
/// memory limit the request ends (recorded for the VM), and the caller
/// must not compute it.
fn string_ok(len: usize) -> bool {
    mem::alloc_check(mem::zstr_size(len.saturating_add(2).min(usize::MAX / 2)))
}

/// What php asks of its allocator for a power, as bcpow() shows it when
/// memory runs out ("tried to allocate N bytes", "Possible integer overflow
/// in memory allocation (E * 24 + 0)"): this many bytes, times the exponent,
/// for every started group of this many significant digits of the base.
const POWER_BLOCK: usize = 24;
const POWER_GROUP: usize = 8;

/// Whether php could allocate what a power takes. If not, the error is
/// recorded for the VM, and the caller must not compute the power, which
/// would run for hours. rhp's own numbers are smaller than php's and are
/// counted by the allocator as they grow.
fn power_ok(digits: usize, exponent: usize) -> bool {
    let block = digits.div_ceil(POWER_GROUP) * POWER_BLOCK;
    match exponent.checked_mul(block) {
        Some(bytes) => mem::alloc_check(bytes),
        None => mem::reserve_safe(digits.div_ceil(POWER_GROUP) * exponent, POWER_BLOCK, 0),
    }
}

impl Dec {
    pub(super) fn zero() -> Dec {
        Dec::new(false, Vec::new(), 0)
    }

    fn one() -> Dec {
        Dec::from_int(1)
    }

    pub(super) fn from_int(n: i64) -> Dec {
        let mut rest = n.unsigned_abs();
        let mut limbs = Vec::new();
        while rest > 0 {
            limbs.push((rest % u64::from(BASE)) as u32);
            rest /= u64::from(BASE);
        }
        Dec::new(n < 0, limbs, 0)
    }

    /// The number without the zero limbs at its ends.
    fn new(neg: bool, mut limbs: Vec<u32>, lo: i64) -> Dec {
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        let zeros = limbs.iter().take_while(|&&l| l == 0).count();
        limbs.drain(..zeros);
        if limbs.is_empty() {
            return Dec {
                neg: false,
                limbs,
                lo: 0,
            };
        }
        Dec {
            neg,
            limbs,
            lo: lo + zeros as i64,
        }
    }

    /// The number written with the digits `int`, a point and `frac`.
    fn from_digits(neg: bool, int: &[u8], frac: &[u8]) -> Dec {
        let used = frac.iter().rposition(|&c| c != b'0').map_or(0, |i| i + 1);
        let frac = frac[..used].chunks(DIGITS);
        let lo = -(frac.len() as i64);
        let mut limbs = Vec::with_capacity(frac.len() + int.len().div_ceil(DIGITS));
        limbs.extend(frac.rev().map(|c| match DIGITS - c.len() {
            0 => limb_of(c),
            missing => limb_of(c) * TENS[missing],
        }));
        limbs.extend(int.rchunks(DIGITS).map(limb_of));
        Dec::new(neg, limbs, lo)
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
        Some((Dec::from_digits(neg, int, frac), frac.len()))
    }

    pub(super) fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    pub(super) fn is_negative(&self) -> bool {
        self.neg
    }

    /// The position above the highest limb.
    fn hi(&self) -> i64 {
        self.lo + self.limbs.len() as i64
    }

    /// The digits its fraction needs.
    pub(super) fn scale(&self) -> usize {
        match self.limbs.first() {
            Some(low) if self.lo < 0 => {
                let zeros = TENS.iter().rposition(|t| low % t == 0).unwrap_or(0);
                self.lo.unsigned_abs() as usize * DIGITS - zeros
            }
            _ => 0,
        }
    }

    /// The digits before the point, less the zeros between the point and
    /// the first digit of a number below 0.1.
    fn magnitude(&self) -> i64 {
        self.limbs.last().map_or(0, |&top| {
            (self.hi() - 1) * DIGITS as i64 + limb_len(top) as i64
        })
    }

    /// The digits before the point (at least one).
    fn int_digits(&self) -> usize {
        self.magnitude().max(1) as usize
    }

    /// The digit with the weight `10^at`.
    fn digit(&self, at: i64) -> u32 {
        let (limb, digit) = place(at);
        usize::try_from(limb - self.lo)
            .ok()
            .and_then(|i| self.limbs.get(i))
            .map_or(0, |l| l / TENS[digit] % 10)
    }

    /// Cut toward zero to a multiple of `10^at`.
    fn cut(&self, at: i64) -> Dec {
        let (limb, digit) = place(at);
        if limb < self.lo {
            return self.clone();
        }
        if limb >= self.hi() {
            return Dec::zero();
        }
        let mut limbs = self.limbs[(limb - self.lo) as usize..].to_vec();
        limbs[0] -= limbs[0] % TENS[digit];
        Dec::new(self.neg, limbs, limb)
    }

    /// Cut toward zero to at most `scale` fractional digits.
    pub(super) fn trunc(&self, scale: usize) -> Dec {
        self.cut(-(scale as i64))
    }

    fn cmp_magnitude(&self, other: &Dec) -> Ordering {
        if self.is_zero() || other.is_zero() {
            return self.limbs.len().cmp(&other.limbs.len());
        }
        // Behind equal limbs, the number with more of them is larger: its
        // lowest one is not zero.
        self.hi()
            .cmp(&other.hi())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()))
    }

    /// `self + other`, `other` taken with the sign `neg`.
    fn sum(&self, other: &Dec, neg: bool) -> Dec {
        if other.is_zero() {
            return self.clone();
        }
        if self.is_zero() {
            return Dec {
                neg,
                ..other.clone()
            };
        }
        let same = self.neg == neg;
        let (big, big_neg, small) = if same || self.cmp_magnitude(other).is_ge() {
            (self, self.neg, other)
        } else {
            (other, neg, self)
        };
        let lo = big.lo.min(small.lo);
        let len = (big.hi().max(small.hi()) - lo) as usize + usize::from(same);
        let mut limbs = vec![0u32; len];
        let from = (big.lo - lo) as usize;
        limbs[from..from + big.limbs.len()].copy_from_slice(&big.limbs);
        let mut by = small.limbs.iter();
        let mut carry = 0;
        for limb in &mut limbs[(small.lo - lo) as usize..] {
            let n = match by.next() {
                Some(l) => l + carry,
                None if carry == 0 => break,
                None => carry,
            };
            if same {
                let t = *limb + n;
                carry = u32::from(t >= BASE);
                *limb = t - carry * BASE;
            } else {
                carry = u32::from(*limb < n);
                *limb = *limb + carry * BASE - n;
            }
        }
        Dec::new(big_neg, limbs, lo)
    }

    pub(super) fn add(&self, other: &Dec) -> Dec {
        self.sum(other, other.neg)
    }

    pub(super) fn sub(&self, other: &Dec) -> Dec {
        self.sum(other, !other.neg)
    }

    pub(super) fn mul(&self, other: &Dec) -> Dec {
        if self.is_zero() || other.is_zero() {
            return Dec::zero();
        }
        let (short, long) = if self.limbs.len() < other.limbs.len() {
            (&self.limbs, &other.limbs)
        } else {
            (&other.limbs, &self.limbs)
        };
        let limbs = if short.len() < LONG_PRODUCT {
            short_product(short, long)
        } else {
            long_product(short, long)
        };
        Dec::new(self.neg != other.neg, limbs, self.lo + other.lo)
    }

    /// The quotient cut to `scale` digits; `None` for a zero divisor.
    pub(super) fn div(&self, other: &Dec, scale: usize) -> Option<Dec> {
        if other.is_zero() {
            return None;
        }
        if self.is_zero() || !string_ok(scale) {
            return Some(Dec::zero());
        }
        // Limbs down to the one that holds the last digit: the dividend
        // gets zeros for them, or loses limbs that cannot matter.
        let (low, _) = place(-(scale as i64));
        let shift = self.lo - other.lo - low;
        let (pad, lost) = if shift >= 0 {
            (shift as usize, 0)
        } else {
            (0, shift.unsigned_abs() as usize)
        };
        let num = self.limbs.get(lost..).unwrap_or_default();
        if num.is_empty() {
            return Some(Dec::zero());
        }
        let (mut limbs, even) = quotient(num, pad, &other.limbs);
        limbs.reverse();
        let q = Dec::new(self.neg != other.neg, limbs, low + even as i64);
        Some(q.trunc(scale))
    }

    /// The integer quotient and the remainder (its sign is the dividend's)
    /// cut to `scale` digits; `None` for a zero divisor.
    pub(super) fn divmod(&self, other: &Dec, scale: usize) -> Option<(Dec, Dec)> {
        let q = self.div(other, 0)?;
        let r = self.sub(&q.mul(other)).trunc(scale);
        Some((q, r))
    }

    /// The exponent as php's `long`: 0 when its magnitude is above
    /// `LONG_MAX`.
    pub(super) fn to_long(&self) -> i64 {
        // Three limbs are above it already.
        if self.hi() > 3 {
            return 0;
        }
        let n = (0..self.hi()).rev().fold(0i128, |n, p| {
            let limb = usize::try_from(p - self.lo).ok().map(|i| self.limbs[i]);
            n * i128::from(BASE) + i128::from(limb.unwrap_or(0))
        });
        match i64::try_from(n) {
            Ok(n) if self.neg => -n,
            Ok(n) => n,
            Err(_) => 0,
        }
    }

    /// `self^exponent` cut to `scale` digits: the full power for an exponent
    /// of at least 0, and one divided by the full power for a negative one.
    pub(super) fn pow(&self, exponent: i64, scale: usize) -> Result<Dec, PowError> {
        if exponent == 0 {
            return Ok(Dec::one());
        }
        if self.is_zero() {
            return match exponent {
                1.. => Ok(Dec::zero()),
                _ => Err(PowError::DivideByZero),
            };
        }
        // The length the full power may have must fit a size_t: every factor
        // adds the digits before its point, at least one, and those after it.
        let e = exponent.unsigned_abs() as usize;
        let written = self.int_digits() + self.scale();
        if written.checked_mul(e).is_none() {
            return Err(PowError::TooManyDigits);
        }
        let significant = (self.magnitude() + self.scale() as i64) as usize;
        if !power_ok(significant, e) {
            return Ok(Dec::zero());
        }
        // Square for every bit of the exponent below the top one, and
        // multiply where it is set.
        let mut power = self.clone();
        for bit in (0..e.ilog2()).rev() {
            power = power.mul(&power);
            if e >> bit & 1 == 1 {
                power = power.mul(self);
            }
        }
        if exponent < 0 {
            return Ok(Dec::one().div(&power, scale).unwrap_or_else(Dec::zero));
        }
        Ok(power.trunc(scale))
    }

    /// `self * 10^digits` as an integer, without its sign: a whole number
    /// for `digits` of at least [`Dec::scale`].
    fn integer(&self, digits: usize) -> BigUint {
        let mut out = Vec::new();
        self.write(&mut out, digits, b"");
        BigUint::parse_bytes(&out, 10).unwrap_or_default()
    }

    /// `n / 10^scale`.
    fn from_integer(neg: bool, n: &BigUint, scale: usize) -> Dec {
        let mut digits = n.to_str_radix(10).into_bytes();
        if digits.len() < scale {
            let zeros = scale - digits.len();
            digits.splice(..0, std::iter::repeat_n(b'0', zeros));
        }
        let (int, frac) = digits.split_at(digits.len() - scale);
        Dec::from_digits(neg, int, frac)
    }

    /// `self^exponent mod modulus`, with the sign of the full power.
    pub(super) fn powmod(&self, exponent: &Dec, modulus: &Dec) -> Result<Dec, PowModError> {
        if self.scale() != 0 {
            return Err(PowModError::BaseHasFraction);
        }
        if exponent.scale() != 0 {
            return Err(PowModError::ExponentHasFraction);
        }
        if exponent.is_negative() {
            return Err(PowModError::ExponentIsNegative);
        }
        if modulus.scale() != 0 {
            return Err(PowModError::ModulusHasFraction);
        }
        if modulus.is_zero() {
            return Err(PowModError::ModulusIsZero);
        }
        let r = self
            .integer(0)
            .modpow(&exponent.integer(0), &modulus.integer(0));
        let neg = self.neg && exponent.digit(0) % 2 == 1;
        Ok(Dec::from_integer(neg, &r, 0))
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
        // keeps the radicand whole. A root that ends does so within the
        // smallest such s.
        let s = self.scale().div_ceil(2);
        let radicand = self.integer(2 * s);
        let root = radicand.sqrt();
        if s >= scale || &root * &root == radicand {
            return Some(Dec::from_integer(false, &root, s).trunc(scale));
        }
        let root = self.integer(2 * scale).sqrt();
        Some(Dec::from_integer(false, &root, scale))
    }

    /// Compare the numbers cut to `scale` digits: -1, 0 or 1.
    pub(super) fn cmp_at(&self, other: &Dec, scale: usize) -> i64 {
        let (a, b) = (self.trunc(scale), other.trunc(scale));
        let order = match (a.neg, b.neg) {
            (false, false) => a.cmp_magnitude(&b),
            (true, true) => b.cmp_magnitude(&a),
            (a_neg, b_neg) => b_neg.cmp(&a_neg),
        };
        order as i64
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
        // Decide between the multiples of 10^at next to the number: the one
        // toward zero, and the one after it.
        let at = precision.saturating_neg();
        let low = self.cut(at);
        if low == *self {
            // php takes the digits shown at once.
            return match string_ok(low.int_digits() + shown) {
                true => (low, shown),
                false => (Dec::zero(), 0),
            };
        }
        let half = self.digit(at - 1).cmp(&5).then_with(|| {
            if self.cut(at - 1) == *self {
                Ordering::Equal
            } else {
                Ordering::Greater
            }
        });
        let up = match mode {
            Rounding::TowardsZero => false,
            Rounding::AwayFromZero => true,
            Rounding::NegativeInfinity => self.is_negative(),
            Rounding::PositiveInfinity => !self.is_negative(),
            _ if half.is_ne() => half.is_gt(),
            Rounding::HalfAwayFromZero => true,
            Rounding::HalfTowardsZero => false,
            Rounding::HalfEven => self.digit(at) % 2 == 1,
            Rounding::HalfOdd => self.digit(at) % 2 != 1,
        };
        if !up && low.is_zero() {
            return (low, shown);
        }
        // Past memory_limit the request ends here.
        if precision < 0 && !string_ok(precision.unsigned_abs() as usize) {
            return (Dec::zero(), 0);
        }
        if !up {
            return (low, shown);
        }
        let (limb, digit) = place(at);
        let unit = Dec::new(self.neg, vec![TENS[digit]], limb);
        (low.add(&unit), shown)
    }

    /// Write the digits without a sign: those before the point (at least
    /// one), `point`, and `scale` digits, which must be enough, after it.
    fn write(&self, out: &mut Vec<u8>, scale: usize, point: &[u8]) {
        let (lo, hi) = (self.lo, self.hi());
        // The limbs before the point.
        let whole = usize::try_from(hi - lo.max(0)).unwrap_or(0);
        let mut limbs = self.limbs.iter().rev();
        match limbs.next().filter(|_| whole > 0) {
            Some(&top) => {
                out.extend_from_slice(&limb_digits(top)[DIGITS - limb_len(top)..]);
                for &l in limbs.by_ref().take(whole - 1) {
                    out.extend_from_slice(&limb_digits(l));
                }
                out.resize(out.len() + lo.max(0) as usize * DIGITS, b'0');
            }
            None => {
                out.push(b'0');
                limbs = self.limbs.iter().rev();
            }
        }
        if scale == 0 {
            return;
        }
        out.extend_from_slice(point);
        let end = out.len() + scale;
        if lo < 0 {
            out.resize(out.len() + hi.min(0).unsigned_abs() as usize * DIGITS, b'0');
            for &l in limbs {
                let room = (end - out.len()).min(DIGITS);
                out.extend_from_slice(&limb_digits(l)[..room]);
            }
        }
        out.resize(end, b'0');
    }

    /// The number with exactly `scale` digits after the point, cut or
    /// padded with zeros; what is cut to zero has no sign.
    pub(super) fn format(&self, scale: usize) -> Vec<u8> {
        let cut;
        let d = if self.scale() > scale {
            cut = self.trunc(scale);
            &cut
        } else {
            self
        };
        let int_len = d.magnitude().max(0) as usize;
        if !string_ok(int_len + scale) {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(int_len.max(1) + scale + 2);
        if d.is_negative() {
            out.push(b'-');
        }
        d.write(&mut out, scale, b".");
        out
    }
}

#[cfg(test)]
mod tests;
