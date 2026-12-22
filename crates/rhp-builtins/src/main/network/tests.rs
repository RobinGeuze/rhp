use super::*;

#[test]
fn round_trips() {
    assert_eq!(pton4(b"1.2.3.4"), Some([1, 2, 3, 4]));
    assert_eq!(pton4(b"1.2.3"), None);
    assert_eq!(pton4(b"1.2.3.4\0"), None);
    assert_eq!(ntop(&[10, 0, 0, 255]).unwrap(), b"10.0.0.255");
    let a = pton6(b"2001:db8::1").unwrap();
    assert_eq!(ntop(&a).unwrap(), b"2001:db8::1");
    assert_eq!(ntop(&[0; 5]), None);
}

#[test]
fn ports_fit_in_16_bits() {
    assert_eq!(
        parse_ip_address(b"127.0.0.1:65535"),
        Ok((b"127.0.0.1".to_vec(), 65535))
    );
    assert_eq!(parse_ip_address(b"[::1]:80"), Ok((b"::1".to_vec(), 80)));
    assert_eq!(parse_ip_address(b"h:80x"), Ok((b"h".to_vec(), 80)));
    for a in ["h:65536", "h:-1", "h:4294967376", "[::1]:65536"] {
        assert_eq!(
            parse_ip_address(a.as_bytes()),
            Err(format!("Failed to parse port of address \"{a}\""))
        );
    }
}
