use super::{cwd_expand, make_relative_path};

#[test]
fn extraction_paths_stay_below_the_target() {
    let rel = |p: &[u8]| make_relative_path(&cwd_expand(p).unwrap()).unwrap();
    assert_eq!(rel(b"../../a/b.txt"), b"a/b.txt");
    assert_eq!(rel(b"/etc/passwd"), b"etc/passwd");
    assert_eq!(rel(b"dir/"), b"dir/");
    assert_eq!(rel(b"a/./b/../c"), b"a/c");
    // Every short name of these characters: no `..` directory is left.
    for len in 1..=9u32 {
        for n in 0..3usize.pow(len) {
            let name: Vec<u8> = (0..len).map(|i| b"a./"[n / 3usize.pow(i) % 3]).collect();
            let r = rel(&name);
            assert!(
                r == b".." || r.split(|&b| b == b'/').all(|s| s != b".."),
                "{name:?} gives {r:?}"
            );
        }
    }
}
