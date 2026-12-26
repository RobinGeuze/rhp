use super::{bytes, lossless, Message};
use std::borrow::Cow;

#[test]
fn plain_text_is_borrowed() {
    assert!(matches!(lossless("aé\0漢".as_bytes()), Cow::Borrowed(_)));
    assert!(matches!(bytes("aé\u{FFFD}"), Cow::Borrowed(_)));
}

#[test]
fn any_bytes_come_back() {
    let all: Vec<u8> = (0..=255).collect();
    for b in [
        &all[..],
        b"a\xff",
        b"\xe6\xbc",
        b"\xf4\x8f\xbf",
        "x\u{10FF80}y\u{10FFFF}\u{10FF7F}".as_bytes(),
        b"\xf4\x8f\xbf\xbf\xf4",
    ] {
        let s = format!("Call to {}()", lossless(b));
        let mut want = b"Call to ".to_vec();
        want.extend_from_slice(b);
        want.extend_from_slice(b"()");
        assert_eq!(s.message(), want);
    }
}

#[test]
fn bytes_stand_for_themselves() {
    let b = "\u{10FFFF}".as_bytes();
    assert_eq!(b.message(), b);
}
