use super::*;

/// A hard exit deletes what is still tracked, and nothing else.
#[test]
fn unlinks_only_tracked_files() {
    let file = |n: &str| {
        let p = std::env::temp_dir().join(format!("rhp_tracked_{}_{n}", std::process::id()));
        std::fs::write(&p, "x").unwrap();
        p
    };
    let (a, b, c) = (file("a"), file("b"), file("c"));
    let bytes = |p: &std::path::Path| p.to_str().unwrap().as_bytes().to_vec();
    for p in [&a, &b, &c] {
        track(&bytes(p));
    }
    untrack(&bytes(&b));
    untrack(b"/not/tracked");
    unlink_tracked_in_handler();
    assert!(!a.exists() && b.exists() && !c.exists());
    untrack(&bytes(&a));
    untrack(&bytes(&c));
    std::fs::remove_file(&b).unwrap();
}
