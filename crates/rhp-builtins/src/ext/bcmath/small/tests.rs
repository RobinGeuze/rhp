use super::super::dec::Dec;
use super::*;

const NUMBERS: &[&str] = &[
    "",
    "0",
    "-0",
    "+0.0",
    ".",
    ".5",
    "-.5",
    "5.",
    "1",
    "-1",
    "9",
    "10",
    "0.1",
    "0.004",
    "-0.004",
    "00012.500",
    "-99.99",
    "99999999999999999",
    "-99999999999999999",
    "0.0000000000000001",
    "-0.9999999999999999",
    "123456789.98765432",
    "1000000000",
];

/// Every pair and scale: what the limbs of `Dec` give.
#[test]
fn as_dec() {
    let dec = |s: &str| Dec::parse(s.as_bytes()).unwrap().0;
    let short = |s: &str| parse(&Value::str(s)).unwrap();
    let show = |n: i128, frac: usize, scale: usize| match format(n, frac, scale) {
        Ok(Value::Str(s)) => s.as_bytes().to_vec(),
        _ => panic!("a string"),
    };
    for x in NUMBERS {
        for y in NUMBERS {
            for scale in [0, 1, 2, 3, 15, 16, 17, 34, SCALE] {
                let (a, b) = (short(x), short(y));
                let frac = a.1.max(b.1);
                let (l, r) = (at(a, frac), at(b, frac));
                let (p, q) = (dec(x), dec(y));
                let at = format!("{x} {y} {scale}");
                assert_eq!(compare(l, r, frac, scale), p.cmp_at(&q, scale), "{at}");
                assert_eq!(show(l + r, frac, scale), p.add(&q).format(scale), "{at}");
                assert_eq!(show(l - r, frac, scale), p.sub(&q).format(scale), "{at}");
                assert_eq!(
                    show(a.0 * b.0, a.1 + b.1, scale),
                    p.mul(&q).format(scale),
                    "{at}"
                );
            }
        }
    }
}

#[test]
fn left_to_dec() {
    for s in ["1e3", " 1", "1 ", "..", "--1", "a", "1234567890.123456789"] {
        assert!(parse(&Value::str(s)).is_none(), "{s:?}");
    }
    assert!(parse(&Value::Int(1)).is_none());
}
