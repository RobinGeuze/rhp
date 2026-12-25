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
    let n = Dec::new(BigInt::from(ten_pow(37)) * 3, 40);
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
}
