use super::*;

#[test]
fn wildcard_names() {
    assert!(matches_wildcard_name(b"a.example.com", b"*.example.com"));
    assert!(!matches_wildcard_name(b"a.b.example.com", b"*.example.com"));
    assert!(matches_wildcard_name(b"Example.COM", b"example.com"));
    assert!(matches_wildcard_name(
        b"foo-bar.example.com",
        b"foo*.example.com"
    ));
    assert!(!matches_wildcard_name(b"example.com", b"*.example.com"));
    assert!(!matches_wildcard_name(b"a.example.com", b"a.*.com"));
}

#[test]
fn alpn_parse() {
    assert_eq!(
        alpn_protos_parse(b"h2,http/1.1").unwrap(),
        b"\x02h2\x08http/1.1"
    );
    assert_eq!(alpn_protos_parse(b"").unwrap(), b"\x00");
}

#[test]
fn url_names() {
    let mut host = crate::test_support::TestHost::default();
    let parser = uri::get_parser(None).unwrap();
    let mut url_name = |resource: &[u8]| url_name(&mut host, parser, resource);
    assert_eq!(
        url_name(b"127.0.0.1:443").as_deref(),
        Some(&b"127.0.0.1"[..])
    );
    assert_eq!(
        url_name(b"example.com.:443").as_deref(),
        Some(&b"example.com"[..])
    );
    assert_eq!(url_name(b"[::1]:443"), None);
}

/// Whether a certificate with the common names `cns` matches `subject`, and
/// the warnings that gave.
fn cn_match(cns: &[&[u8]], subject: &[u8]) -> (bool, Vec<String>) {
    let ok = unsafe {
        let cert = sys::X509_new();
        let name = sys::X509_get_subject_name(cert);
        for cn in cns {
            let added = sys::X509_NAME_add_entry_by_txt(
                name,
                c"CN".as_ptr(),
                0x1000, // MBSTRING_UTF8
                cn.as_ptr(),
                cn.len() as c_int,
                -1,
                0,
            );
            assert_eq!(added, 1);
        }
        let ok = matches_common_name(cert, subject);
        super::super::backend::x509_free(cert);
        ok
    };
    let errors = crate::main::streams::stream_errors::abort();
    let text = |m: Vec<u8>| String::from_utf8(m).unwrap();
    (ok, errors.into_iter().map(|e| text(e.message)).collect())
}

#[test]
fn common_names() {
    assert_eq!(
        cn_match(&[b"a.example.com"], b"a.example.com"),
        (true, vec![])
    );
    // the first one counts
    assert_eq!(
        cn_match(&[b"one.test", b"two.test"], b"two.test"),
        (
            false,
            vec!["Peer certificate CN=`one.test' did not match expected CN=`two.test'".into()]
        )
    );
    assert_eq!(
        cn_match(&[b"a.test\0.evil"], b"a.test"),
        (
            false,
            vec!["Peer certificate CN=`a.test' is malformed".into()]
        )
    );
    assert_eq!(
        cn_match(&[], b"a.test"),
        (false, vec!["Unable to locate peer certificate CN".into()])
    );
}
