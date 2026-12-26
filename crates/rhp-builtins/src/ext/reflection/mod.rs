//! The `Reflection` extension. The `Reflection*` classes are PHP source
//! (`PRELUDE_PHP`) over `__reflect($op, ...)`, a metadata query the VM
//! answers (its `reflect` module), plus a few `__reflect_*` helpers for
//! instantiation, visibility-bypassing property access and invocation.
//! Only prelude code can call these `__` builtins.

use rhp_values::ops::deref;
use rhp_values::{conv, PhpStr, Value};

use crate::zend::object_handlers::{CloneObj, ObjectHandlers};
use crate::{Host, Thrown};

/// reflection_object_handlers.
pub static HANDLERS: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::None,
    write_property: Some(write_property),
    ..ObjectHandlers::STD
};

/// _reflection_write_property: a declared `$name` or `$class` is read-only
/// (a reference to it and unset() are not refused).
fn write_property(
    host: &mut dyn Host,
    h: &rhp_values::ObjectHandle,
    name: &[u8],
) -> Result<(), Thrown> {
    let class = h.borrow().class;
    if matches!(name, b"name" | b"class") && host.class_has_property(class, name) {
        return Err(Thrown::error(
            "ReflectionException",
            format!(
                "Cannot set read-only property {}::${}",
                String::from_utf8_lossy(&host.class_name(class).unwrap_or_default()),
                String::from_utf8_lossy(name)
            ),
        ));
    }
    Ok(())
}

fn str_arg(args: &[Value], i: usize) -> PhpStr {
    conv::to_str(&args[i])
}

fn fn_new_instance_noctor(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let name = str_arg(args, 0);
    host.reflect_new_instance(&name, Vec::new(), false)
}

/// `__reflect_get_prop($obj, $name, $class)`: read `$name` as `$class` sees it.
fn fn_get_prop(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let obj = deref(&args[0]);
    let name = str_arg(args, 1);
    let class = str_arg(args, 2);
    Ok(host
        .reflect_get_prop(&obj, &class, &name)?
        .unwrap_or(Value::Null))
}

/// `__reflect_set_prop($obj, $name, $value, $class)`.
fn fn_set_prop(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let obj = deref(&args[0]);
    let name = str_arg(args, 1);
    let val = deref(&args[2]);
    let class = str_arg(args, 3);
    host.reflect_set_prop(&obj, &class, &name, val)?;
    Ok(Value::Null)
}

/// `__reflect_invoke($object, $class, $method, $args)`: ReflectionMethod::
/// invoke(), which ignores visibility. For a static method `$object` is the
/// reflected class's name (the called scope) or null.
fn fn_invoke(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let obj = deref(&args[0]);
    let class = str_arg(args, 1);
    let method = str_arg(args, 2);
    let argv = match deref(&args[3]) {
        a @ Value::Array(_) => a,
        _ => Value::Array(rhp_values::PhpArray::new()),
    };
    host.reflect_invoke(&obj, &class, &method, argv)
}

/// `__reflect($op, ...$args)`: a metadata query answered by the host (see
/// `Host::reflect_op`).
fn fn_reflect(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let op = str_arg(args, 0);
    host.reflect_op(&op, &args[1..])
}

/// `__reflect_ext($op, $name)`: ReflectionExtension's view of loaded
/// module `$name` (php's module name): `info` prints its phpinfo section
/// (php_info_print_module), `constants` and `ini` list what its MINIT
/// registers.
fn fn_ext(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let op = str_arg(args, 0);
    let name = String::from_utf8_lossy(&str_arg(args, 1)).into_owned();
    let mut out = rhp_values::PhpArray::new();
    match op.as_bytes() {
        b"info" => {
            let text = crate::ext::standard::info::module_info(&name);
            host.write_out(&text);
            return Ok(Value::Null);
        }
        b"constants" => {
            if let Some(md) = crate::registry::modules()
                .iter()
                .find(|md| md.name.eq_ignore_ascii_case(&name))
            {
                // In the order the module registers them.
                let order: &str = crate::const_modules::CONST_MODULES
                    .iter()
                    .find(|(m, _)| *m == md.name)
                    .map_or("", |(_, names)| names);
                let mut rows = (md.constants)();
                for (k, _) in &mut rows {
                    use crate::zend::builtin_functions::declared_const_name;
                    if let Some(name) = declared_const_name(k.as_bytes()) {
                        *k = name;
                    }
                }
                rows.sort_by_cached_key(|(k, _)| {
                    order
                        .split(' ')
                        .position(|n| n == &**k)
                        .unwrap_or(usize::MAX)
                });
                for (k, v) in rows {
                    // (STDIN and its like hold what the request opened)
                    let v = host.get_const(k.as_bytes()).unwrap_or(v);
                    out.insert(rhp_values::ArrayKey::from_bytes(k.as_bytes()), v);
                }
            }
        }
        b"ini" => {
            let lc = name.to_ascii_lowercase();
            for d in crate::main::ini::module_directives(&lc) {
                let v = crate::main::ini::ini_value(d.as_bytes())
                    .flatten()
                    .map_or(Value::Null, Value::str);
                out.insert(rhp_values::ArrayKey::from_bytes(d.as_bytes()), v);
            }
        }
        // _extension_ini_string's rows: the access bits, the value and,
        // once ini_set() touched it, the original one.
        b"ini_rows" => {
            let lc = name.to_ascii_lowercase();
            let text = |v: Option<Option<Vec<u8>>>| Value::str(v.flatten().unwrap_or_default());
            for d in crate::main::ini::module_directives(&lc) {
                let access = crate::main::ini_table::INI_TABLE
                    .iter()
                    .find(|e| e.1 == d)
                    .map_or(0, |e| e.3);
                let mut row = rhp_values::PhpArray::new();
                row.push(Value::Int(access as i64));
                row.push(text(crate::main::ini::ini_value(d.as_bytes())));
                if crate::main::ini::ini_modified(d) {
                    row.push(text(crate::main::ini::ini_default_value(d.as_bytes())));
                }
                out.insert(
                    rhp_values::ArrayKey::from_bytes(d.as_bytes()),
                    Value::Array(row),
                );
            }
        }
        // The arguments of an internal function's or constant's
        // `#[\Deprecated]`, in its stub's order.
        b"deprecated_function" => {
            let row = rhp_bytecode::signatures::function(name.as_bytes())
                .and_then(rhp_bytecode::signatures::deprecation);
            if let Some((since, message)) = row {
                return Ok(deprecated_args(&name, since, message));
            }
        }
        b"deprecated_constant" | b"deprecated_class_constant" => {
            // "Constant X is deprecated since 8.4, the error level ..."
            let text = match name.split_once("::") {
                Some((class, c)) => {
                    crate::registry::class_constant_deprecation(class.as_bytes(), c.as_bytes())
                }
                None => crate::registry::builtin_constant_deprecation(name.as_bytes()),
            };
            if let Some((_, rest)) = text.as_deref().and_then(|t| t.split_once(" since ")) {
                let (since, message) = rest.split_once(", ").unwrap_or((rest, ""));
                return Ok(deprecated_args(&name, since, message));
            }
        }
        b"constant_module" => {
            let key = crate::zend::builtin_functions::const_key(name.as_bytes()).into_owned();
            let module = crate::registry::constant_module(&key);
            if let Some(m) = module {
                out.push(Value::str(m));
            }
        }
        _ => {}
    }
    Ok(Value::Array(out))
}

/// The stubs written for 8.6 name the message first.
const MESSAGE_FIRST: &[&str] = &[
    "SORT_LOCALE_STRING",
    "doubleval",
    "is_double",
    "is_integer",
    "is_long",
    "spl_classes",
    "spl_object_hash",
    "strcoll",
];

fn deprecated_args(name: &str, since: &str, message: &str) -> Value {
    let mut pairs = vec![("since", since), ("message", message)];
    if MESSAGE_FIRST.iter().any(|n| n.eq_ignore_ascii_case(name)) {
        pairs.reverse();
    }
    let mut out = rhp_values::PhpArray::new();
    for (k, v) in pairs.into_iter().filter(|(_, v)| !v.is_empty()) {
        out.insert(
            rhp_values::ArrayKey::from_bytes(k.as_bytes()),
            Value::str(v),
        );
    }
    Value::Array(out)
}

pub fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__reflect", fn_reflect, 1, None),
            (
                "__reflect_new_instance_noctor",
                fn_new_instance_noctor,
                1,
                Some(1),
            ),
            ("__reflect_get_prop", fn_get_prop, 3, Some(3)),
            ("__reflect_set_prop", fn_set_prop, 4, Some(4)),
            ("__reflect_invoke", fn_invoke, 4, Some(4)),
            ("__reflect_ext", fn_ext, 2, Some(2)),
        ],
    );
}

/// The `Reflection*` classes and the engine's attribute classes
/// (`Attribute`, `Override`, …), as PHP source over `__reflect()`.
pub const PRELUDE_PHP: &str = include_str!("prelude.php");
