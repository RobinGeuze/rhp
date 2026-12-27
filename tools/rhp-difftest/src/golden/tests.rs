use super::*;

#[test]
fn paths_of_one_machine_are_found() {
    let dir = Path::new("/srv/checkout/tests/golden");
    let find = |out: &str| machine_path(out.as_bytes(), dir);
    assert_eq!(
        find("ok\nWarning: x in /srv/checkout/tests/golden/a.php on line 1\nok\n").as_deref(),
        Some("Warning: x in /srv/checkout/tests/golden/a.php on line 1")
    );
    assert_eq!(
        find("#0 /Users/some.one/rhp/a.php(1)").as_deref(),
        Some("#0 /Users/some.one/rhp/a.php(1)")
    );
    assert!(find("/home/runner/work/a.php").is_some());
    assert!(find("(include_path='.:/usr/share/php')").is_some());
    assert!(find("(include_path='.:/opt/homebrew/Cellar/php/8.6.1/share/php/pear')").is_some());
    assert!(find(r#"{"file":"\/srv\/checkout\/a.php"}"#).is_some());
    // Paths that are the same everywhere, or made up by a fixture.
    for fine in [
        "/nonexistent-dir/x.txt",
        "/usr/share/zoneinfo",
        "/home",
        "/Users/",
        "http://localhost/home.php",
        "/srv/other/a.php",
    ] {
        assert_eq!(find(fine), None, "{fine}");
    }
}
