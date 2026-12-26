use super::*;

fn d(s: &str) -> Dec {
    Dec::parse(s.as_bytes()).unwrap().0
}

fn f(d: &Dec, scale: usize) -> String {
    String::from_utf8(d.format(scale)).unwrap()
}

#[test]
fn parse_and_format() {
    for bad in ["1e3", " 1", "1 ", "1\0", "..", "1.2.3", "--1", "+-1", "a"] {
        assert!(Dec::parse(bad.as_bytes()).is_none(), "{bad:?}");
    }
    assert_eq!(Dec::parse(b"-0.00"), Some((Dec::zero(), 2)));
    assert_eq!(Dec::parse(b""), Some((Dec::zero(), 0)));
    let (n, full) = Dec::parse(b"-00012.500").unwrap();
    assert_eq!((n.scale(), full), (1, 3));
    assert_eq!(f(&n, 0), "-12");
    assert_eq!(f(&n, 4), "-12.5000");
    assert_eq!(f(&d("-0.004"), 2), "0.00");
    assert_eq!(f(&d("0.004"), 3), "0.004");
}

#[test]
fn trailing_zeros_go() {
    let n = d("1.25").mul(&d("80"));
    assert_eq!((n.scale(), f(&n, 1)), (0, "100.0".into()));
    let n = Dec::from_integer(false, &(BigUint::from(10u32).pow(37) * 3u32), 40);
    assert_eq!((n.scale(), f(&n, 3)), (3, "0.003".into()));
}

#[test]
fn powers() {
    assert_eq!(f(&d("0.5").pow(3, 3).unwrap(), 3), "0.125");
    assert_eq!(f(&d("-2").pow(-3, 4).unwrap(), 4), "-0.1250");
    assert_eq!(d("0").pow(-1, 0), Err(PowError::DivideByZero));
    assert_eq!(d("0").pow(i64::MAX, 0), Ok(Dec::zero()));
    assert_eq!(d("100").pow(i64::MAX, 0), Err(PowError::TooManyDigits));
    assert_eq!(d("9223372036854775808").to_long(), 0);
    assert_eq!(d("-9223372036854775807").to_long(), -i64::MAX);
    assert_eq!(f(&d("-2").powmod(&d("5"), &d("7")).unwrap(), 0), "-4");
}

#[test]
fn rounding() {
    use Rounding::*;
    let r = |s: &str, p, m| {
        let (n, scale) = d(s).round(p, m);
        f(&n, scale)
    };
    assert_eq!(r("2.5", 0, HalfEven), "2");
    assert_eq!(r("2.5", 0, HalfOdd), "3");
    assert_eq!(r("-2.5", 0, HalfAwayFromZero), "-3");
    assert_eq!(r("-2.5", 0, HalfTowardsZero), "-2");
    assert_eq!(r("55", -2, HalfEven), "100");
    assert_eq!(r("50", -2, HalfEven), "0");
    assert_eq!(r("1", -3, AwayFromZero), "1000");
    assert_eq!(r("-1", i64::MIN, HalfOdd), "0");
    assert_eq!(r("1.5", 3, HalfOdd), "1.500");
    assert_eq!(r("1.55000000000000000001", 1, HalfTowardsZero), "1.6");
    assert_eq!(
        r("999999999.9999999995", 9, HalfEven),
        "1000000000.000000000"
    );
}

/// The zeros of a number take no space, however many there are: a power of
/// ten past 2^32, and digits a division does not need.
#[test]
fn long_runs_of_zeros() {
    let precision = -4_294_967_297;
    let (n, _) = d("9").round(precision, Rounding::AwayFromZero);
    assert_eq!((n.magnitude(), n.limbs.len()), (4_294_967_298, 1));
    assert_eq!(d("9").round(precision, Rounding::HalfOdd).0, Dec::zero());
    let one = d("12345678901234567890");
    assert_eq!(one.div(&one, i32::MAX as usize), Some(Dec::one()));
    assert_eq!(d("16").sqrt(i32::MAX as usize), Some(d("4")));
}

/// Random numbers, many of their limbs at the ends of the range, against
/// integer arithmetic on `num-bigint`.
#[test]
fn matches_integers() {
    let mut state = 1u64;
    let mut random = move |below: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % below
    };
    let mut number = |long: bool| {
        let len = 1 + random(if long { 130 } else { 7 });
        let limbs = (0..len).map(|_| match random(5) {
            0 => 0,
            1 => BASE - 1,
            2 => BASE / 2,
            _ => random(u64::from(BASE)) as u32,
        });
        let limbs = limbs.collect();
        Dec::new(random(2) == 1, limbs, -(random(4) as i64))
    };
    for i in 0..4000 {
        let long = i % 20 == 0;
        let (a, b) = (number(long), number(long));
        // Both as integers at a scale that holds either.
        let s = a.scale().max(b.scale());
        let (x, y) = (a.integer(s), b.integer(s));
        let differ = a.neg != b.neg;
        let sum = if !differ {
            Dec::from_integer(a.neg, &(&x + &y), s)
        } else if x >= y {
            Dec::from_integer(a.neg, &(&x - &y), s)
        } else {
            Dec::from_integer(b.neg, &(&y - &x), s)
        };
        assert_eq!(a.add(&b), sum, "{a:?} + {b:?}");
        assert_eq!(sum.sub(&b), a, "{sum:?} - {b:?}");
        assert_eq!(a.cmp_at(&b, s), sum_sign(&a.sub(&b)), "{a:?} <=> {b:?}");
        let product = Dec::from_integer(differ, &(&x * &y), 2 * s);
        assert_eq!(a.mul(&b), product, "{a:?} * {b:?}");
        if b.is_zero() {
            continue;
        }
        for scale in [0, 5, 20] {
            let q = &x * BigUint::from(10u32).pow(scale) / &y;
            let q = Dec::from_integer(differ, &q, scale as usize);
            assert_eq!(a.div(&b, scale as usize), Some(q), "{a:?} / {b:?}");
        }
        let r = Dec::from_integer(a.neg, &(&x % &y), s);
        assert_eq!(a.divmod(&b, s).unwrap().1, r, "{a:?} % {b:?}");
    }
}

fn sum_sign(d: &Dec) -> i64 {
    match (d.is_zero(), d.is_negative()) {
        (true, _) => 0,
        (_, neg) => 1 - 2 * i64::from(neg),
    }
}

/// Both ways to divide long numbers give the same limbs.
#[test]
fn long_quotients() {
    let mut seed = 7u64;
    let mut number = |len: usize| -> Vec<u32> {
        let mut limbs: Vec<u32> = (0..len)
            .map(|_| {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                (seed >> 33) as u32 % BASE
            })
            .collect();
        limbs[len - 1] |= 1;
        limbs
    };
    for (n, pad, d) in [(200, 0, 100), (300, 7, 90), (50, 400, 120), (120, 0, 119)] {
        let (num, den) = (number(n), number(d));
        let long = long_quotient(&num, pad, &den);
        let num = binary(&num) * BigUint::from(BASE).pow(pad as u32);
        let q = binary(&long.iter().rev().copied().collect::<Vec<_>>());
        let den = binary(&den);
        assert!(&q * &den <= num && num < (q + 1u32) * den, "{n} {pad} {d}");
    }
    assert!(!long_division(200, 1) && !long_division(200, 199));
    assert!(long_division(2000, 1000) && !long_division(2000, 45));
}
