use super::*;

/// The prelude is chosen at compile time from sodium.h's version, the
/// functions from its macros: both have to see the same libsodium.
#[test]
fn xof_classes_come_with_the_xof_functions() {
    assert_eq!(
        PRELUDE_PHP.contains("SodiumCryptoXofShake128State"),
        has(feat::XOF)
    );
}

#[test]
fn patch_versions() {
    for (v, xof) in [
        ("1.0.18", false),
        ("1.0.20", false),
        ("1.0.21", true),
        ("1.0.22", true),
        ("1.0.100", true),
        ("1.1.0", true),
        ("2.0.0", true),
        ("0.9.99", false),
    ] {
        assert_eq!(at_least_1_0_21(v), xof, "{v}");
    }
}
