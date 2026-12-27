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

#[test]
fn a_descriptor_select_cannot_take() {
    let mut h = crate::test_support::TestHost::new();
    fd_setsize_warning(&mut h, "stream_select", 1105).unwrap();
    assert_eq!(
        h.diags,
        [
            "Warning: stream_select(): You MUST recompile PHP with a larger value of FD_SETSIZE.\n\
          It is set to 1024, but you have descriptors numbered at least as high as 1105.\n \
          --enable-fd-setsize=2048 is recommended, but you may want to set it\n\
          to equal the maximum number of open files supported by your system,\n\
          in order to avoid seeing this error again at a later date."
        ]
    );
}
