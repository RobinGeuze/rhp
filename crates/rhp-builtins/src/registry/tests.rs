use super::*;

/// Branches developed in parallel must not register the same builtin
/// twice: the later registration silently shadows the earlier one.
#[test]
fn no_duplicate_builtins() {
    let mut owner: HashMap<&'static str, &'static str> = HashMap::new();
    let mut dups = Vec::new();
    let sapis = crate::sapi::SAPIS.iter().map(|sapi| {
        let mut fns = sapi.functions.to_vec();
        fns.extend(sapi.module.map_or(&[][..], |(_, f)| f));
        (sapi.name, fns)
    });
    let modules = modules().iter().map(|md| {
        let mut m = HashMap::new();
        (md.functions)(&mut m);
        let fns: Vec<(&'static str, NativeFn)> =
            m.into_values().map(|b| (b.name, b.func)).collect();
        (md.name, fns)
    });
    for (owner_name, fns) in modules {
        for (name, _) in fns {
            if let Some(prev) = owner.insert(name, owner_name) {
                dups.push(format!("{name}: {prev} and {owner_name}"));
            }
        }
    }
    // Only one SAPI runs: two SAPIs may share a function (php-cli's and
    // php-cgi's `dl`), but not with a module.
    for (owner_name, fns) in sapis {
        let mut own: HashMap<&'static str, ()> = HashMap::new();
        for (name, _) in fns {
            if let Some(prev) = owner.get(name) {
                dups.push(format!("{name}: {prev} and {owner_name}"));
            }
            if own.insert(name, ()).is_some() {
                dups.push(format!("{name}: {owner_name} twice"));
            }
        }
    }
    dups.sort();
    assert!(dups.is_empty(), "duplicate builtins:\n{}", dups.join("\n"));
}

/// A module carries php's name for it: the modules and the loaded
/// extensions rhp reports agree, apart from the ones it deliberately
/// leaves unreported.
#[test]
fn modules_are_php_modules() {
    use crate::zend::builtin_functions::LOADED_EXTS;
    // Modules rhp has but does not report as loaded, until they are
    // complete enough that code testing `extension_loaded()` should use
    // them.
    const UNREPORTED_MODULES: &[&str] = &[];
    let names: Vec<&str> = modules().iter().map(|md| md.name).collect();
    let mut seen = std::collections::HashSet::new();
    for n in &names {
        assert!(seen.insert(n), "module {n} defined twice");
        assert!(
            LOADED_EXTS.contains(n) != UNREPORTED_MODULES.contains(n),
            "module {n}: in exactly one of LOADED_EXTS and UNREPORTED_MODULES"
        );
    }
    for e in LOADED_EXTS.iter().chain(UNREPORTED_MODULES) {
        assert!(names.contains(e), "{e} is not a module");
    }
}

/// Every constant has one definition. The engines load `constants()`
/// into a map, so a second definition silently overrides the first, and
/// a version bump made in one copy (version.rs) would not take effect.
#[test]
fn no_duplicate_constants() {
    let mut seen = std::collections::HashSet::new();
    let mut dups: Vec<&str> = constants()
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| !seen.insert(*name))
        .collect();
    dups.sort();
    assert!(dups.is_empty(), "constants defined twice: {dups:?}");
}

/// The golden lang/engine_helper_functions checks that user code can't
/// reach any engine helper (a builtin named `__…`), so its list must name
/// every one.
#[test]
fn engine_helper_golden_lists_every_helper() {
    let golden = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/lang/engine_helper_functions.php"
    );
    let src = std::fs::read_to_string(golden).expect("read the golden");
    let list = src
        .split_once("$helpers = [")
        .and_then(|(_, rest)| rest.split_once("];"))
        .expect("the golden's $helpers list")
        .0;
    let mut listed: Vec<&str> = list
        .split(',')
        .map(|s| s.trim().trim_matches('\''))
        .filter(|s| !s.is_empty())
        .collect();
    listed.sort_unstable();
    let mut registered: Vec<&str> = registry()
        .keys()
        .copied()
        .filter(|n| n.starts_with("__"))
        .collect();
    registered.sort_unstable();
    assert_eq!(listed, registered);
}

/// Every builtin registered under a php name has a stub row, so its arity
/// is php's ([`crate::register`] takes it from there); the `__` engine
/// helpers have none.
#[test]
fn php_builtins_have_stubs() {
    let mut bad: Vec<_> = crate::registry()
        .keys()
        .filter(|name| {
            rhp_bytecode::signatures::function(name.as_bytes()).is_some() == name.starts_with("__")
        })
        .copied()
        .collect();
    bad.sort();
    assert!(bad.is_empty(), "{bad:?}");
}

/// `ct_constant` (a table built once) agrees with a search of `constants`.
#[test]
fn ct_constant_matches_constants() {
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Int(x), Value::Int(y)) => x == y,
            (Value::Float(x), Value::Float(y)) => x.to_bits() == y.to_bits(),
            (Value::Bool(x), Value::Bool(y)) => x == y,
            (Value::Null, Value::Null) => true,
            (Value::Str(x), Value::Str(y)) => x.as_bytes() == y.as_bytes(),
            _ => std::mem::discriminant(a) == std::mem::discriminant(b),
        }
    }
    let all = constants();
    let mut first: HashMap<&str, &Value> = HashMap::new();
    for (n, v) in &all {
        first.entry(n).or_insert(v);
    }
    for (n, v) in first {
        match ct_constant(n.as_bytes()) {
            None => assert!(constant_deprecation(n.as_bytes()).is_some(), "{n}"),
            Some(got) => assert!(same(&got, v), "{n}"),
        }
    }
    assert!(ct_constant(b"NO_SUCH_CONSTANT").is_none());
}

/// `assert::constant_deprecation` matches on names instead of asking
/// `assert::constants`: the two lists agree.
#[test]
fn assert_constants_are_deprecated() {
    use crate::ext::standard::assert;
    for (n, _) in assert::constants() {
        assert_eq!(
            assert::constant_deprecation(n.as_bytes()),
            Some(format!(
                "Constant {n} is deprecated since 8.3, as assert_options() is deprecated"
            ))
        );
    }
    for n in ["ASSERT_", "ASSERT_BAILS", "assert_bail", "BAIL", ""] {
        assert_eq!(assert::constant_deprecation(n.as_bytes()), None, "{n}");
    }
}

/// The ini directives' lookup takes this instead of asking
/// `loaded_ext` on every read: no SAPI may disagree with it.
#[test]
fn always_loaded_modules_are_loaded_under_every_sapi() {
    for sapi in ["cli", "cgi-fcgi", "cli-server", "embed"] {
        crate::main::sapi::set_sapi(sapi, &[]);
        for e in crate::main::ini_table::INI_TABLE {
            if module_always_loaded(e.0) {
                assert!(crate::main::ini::module_loaded(e.0), "{} {sapi}", e.0);
            }
        }
    }
    crate::main::sapi::reset_state();
    assert!(module_always_loaded("core") && module_always_loaded("zend opcache"));
    assert!(!module_always_loaded("pcntl") && !module_always_loaded("cgi-fcgi"));
}

/// The constant table outlives requests: its values must hold nothing of
/// one (a resource, an object, an array a script could reach).
#[test]
fn shared_constants_are_plain_values() {
    let table = constant_table();
    assert_eq!(table.len(), constants().len());
    for (n, v) in table.iter() {
        assert!(
            matches!(
                v,
                Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_)
            ),
            "{}",
            String::from_utf8_lossy(n)
        );
    }
}

/// `constant_deprecation` answers by the name's first letter when it can:
/// no module's deprecated constant may begin with another.
#[test]
fn constant_deprecation_knows_the_first_letters() {
    let mut deprecated = 0;
    for (n, _) in constants() {
        let msg = module_constant_deprecation(n.as_bytes());
        deprecated += usize::from(msg.is_some());
        assert_eq!(constant_deprecation(n.as_bytes()), msg, "{n}");
    }
    assert!(deprecated > 50, "{deprecated}");
}
