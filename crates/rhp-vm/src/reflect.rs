//! Reflection metadata queries (`Host::reflect_op`): the native half of the
//! PHP-source `Reflection*` classes (see `rhp-builtins/src/ext/reflection`)
//! and of the class/function introspection builtins (`get_declared_classes`,
//! `get_class_methods`, …). Each op returns plain php arrays describing a
//! class, function/method/closure, property, constant or attribute; the PHP
//! side wraps them in the Reflection objects.

use std::cell::RefCell;
use std::rc::Rc;

use rhp_bytecode::{AttributeProto, ConstInitProto, DeclMeta, FunctionProto, TypeHint, TypeKind};
use rhp_values::text::lossless;
use rhp_values::{
    ArrayKey, ClassId, ClassKind, ObjectHandle, PhpArray, PhpStr, Thrown, Value, Visibility,
};

use rustc_hash::FxHashMap;

use crate::classes::ResolvedMethod;
use crate::{deref, UnitFn, UnitId, Vm};

use rhp_bytecode::signatures::{self as sigs, Signature};

thread_local! {
    /// The descriptors' keys, by the address of the literal: every array has
    /// the same few dozen, which share their strings (and those their hash).
    static KEYS: RefCell<FxHashMap<(usize, usize), PhpStr>> = RefCell::default();
}

fn put(a: &mut PhpArray, k: &'static str, v: Value) {
    let key = KEYS.with_borrow_mut(|keys| {
        keys.entry((k.as_ptr() as usize, k.len()))
            .or_insert_with(|| PhpStr::from(k))
            .clone()
    });
    // (No key is a number.)
    a.insert(ArrayKey::Str(key), v);
}

/// The class and method of a `[class, method]` locator of names.
fn method_locator(loc: &Value) -> Option<(PhpStr, PhpStr)> {
    let Value::Array(a) = loc else { return None };
    let name = |i| match a.get(&ArrayKey::Int(i)).map(deref) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    };
    if a.len() != 2 {
        return None;
    }
    Some((name(0)?, name(1)?))
}

fn s(b: &[u8]) -> Value {
    Value::str(b)
}

fn lc(b: &[u8]) -> Vec<u8> {
    b.to_ascii_lowercase()
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).map(deref).unwrap_or(Value::Null)
}

fn arg_bytes(args: &[Value], i: usize) -> Vec<u8> {
    rhp_values::conv::to_string_bytes(&arg(args, i))
}

fn vis_flag(v: Visibility) -> i64 {
    match v {
        Visibility::Public => 1,
        Visibility::Protected => 2,
        Visibility::Private => 4,
    }
}

fn opt_str(v: &Option<PhpStr>) -> Value {
    match v {
        Some(s) => Value::Str(s.clone()),
        None => Value::Bool(false),
    }
}

/// Attribute target flags (php's `ZEND_ATTRIBUTE_TARGET_*`).
pub(crate) const T_CLASS: i64 = 1;
pub(crate) const T_FUNCTION: i64 = 2;
pub(crate) const T_METHOD: i64 = 4;
pub(crate) const T_PROPERTY: i64 = 8;
pub(crate) const T_CLASS_CONST: i64 = 16;
pub(crate) const T_PARAMETER: i64 = 32;
pub(crate) const T_CONST: i64 = 64;

/// A resolved function-like reflection subject.
#[derive(Clone)]
pub(crate) enum FnSubject {
    /// A user (or prelude) function.
    Func(UnitFn),
    /// A builtin (native) function.
    Builtin(&'static str),
    /// A method, as found on `class` (the reflected class).
    Method { class: ClassId, m: ResolvedMethod },
    /// An enum's engine-provided static method (`cases` / `from` / `tryFrom`).
    EnumBuiltin { class: ClassId, name: &'static str },
    /// A first-class callable of a method that only `__call` /
    /// `__callStatic` answers (zend_get_call_trampoline_func).
    Trampoline {
        cd: Rc<rhp_values::ClosureData>,
        class: ClassId,
        name: Vec<u8>,
        /// The object `__call` runs on (None for `__callStatic`).
        this: Option<Value>,
    },
    /// A closure object (`proto` is its body).
    Closure {
        cd: Rc<rhp_values::ClosureData>,
        proto: Rc<FunctionProto>,
    },
}

/// The property and object of an isReadable() / isWritable() call.
struct AccessTarget {
    name: PhpStr,
    obj: Option<ObjectHandle>,
    /// `None`: a dynamic property.
    prop: Option<AccessProp>,
    /// The object's class, else the reflected one.
    cls: ClassId,
}

/// A declared property's access rules (zend_property_info).
struct AccessProp {
    /// The slot; `None` for a static property.
    key: Option<PhpStr>,
    decl: ClassId,
    vis: Visibility,
    set_vis: Option<Visibility>,
    /// Whether it has a `get` and a `set` hook, when it has hooks.
    hooks: Option<(bool, bool)>,
    virt: bool,
    readonly: bool,
}

impl AccessProp {
    fn is_static(&self) -> bool {
        self.key.is_none()
    }
}

impl Vm {
    /// Dispatch one reflection metadata op (see the module docs).
    pub(crate) fn reflect_op(&mut self, op: &[u8], args: &[Value]) -> Result<Value, Thrown> {
        if op.starts_with(b"lazy_") {
            return self.lazy_reflect_op(op, args);
        }
        match op {
            b"class" => {
                let name = arg_bytes(args, 0);
                let autoload = rhp_values::conv::to_bool(&arg(args, 1));
                let cid = if autoload {
                    match self.resolve_class_by_name(&name) {
                        Ok(c) => Some(c),
                        Err(_) => {
                            if self.try_autoload(&name)? {
                                self.resolve_class_by_name(&name).ok()
                            } else {
                                None
                            }
                        }
                    }
                } else {
                    self.resolve_class_by_name(&name).ok()
                };
                Ok(match cid {
                    Some(c) => self.class_info_memo(c),
                    None => Value::Null,
                })
            }
            b"class_of" => match arg(args, 0) {
                Value::Object(h) => {
                    let c = h.borrow().class;
                    Ok(s(self.classes[c as usize].name.as_bytes()))
                }
                Value::Closure(_) => Ok(s(b"Closure")),
                _ => Ok(Value::Null),
            },
            // getMethods([filter]): the ReflectionMethod objects.
            b"method_objects" => {
                let cid = self.refl_class(args)?;
                let filter = match arg(args, 1) {
                    Value::Int(f) => Some(f),
                    _ => None,
                };
                self.method_objects(cid, filter)
            }
            // getMethod(), getConstructor(): the object, null without one.
            b"method_object" => {
                let cid = self.refl_class(args)?;
                let name = rhp_values::conv::to_str(&arg(args, 1));
                if name.as_bytes().starts_with(b"$") {
                    return Ok(Value::Null); // a hook is in no function table
                }
                match self.method_memo(cid, &name)? {
                    Some(m) => self.method_object(cid, &m),
                    None => Ok(Value::Null),
                }
            }
            b"has_method" => {
                let cid = self.refl_class(args)?;
                if arg_bytes(args, 1).starts_with(b"$") {
                    return Ok(Value::Bool(false)); // (as in method_object)
                }
                let mut pair = PhpArray::new();
                pair.push(Value::Str(self.classes[cid as usize].name.clone()));
                pair.push(arg(args, 1));
                Ok(Value::Bool(self.fn_subject(&Value::Array(pair))?.is_some()))
            }
            b"method_prototype" => {
                let cid = self.refl_class(args)?;
                let mut lname = arg_bytes(args, 1);
                if !lname.starts_with(b"$") {
                    lname.make_ascii_lowercase();
                }
                Ok(match self.method_prototype(cid, &lname) {
                    Some(c) => Value::Str(self.classes[c as usize].name.clone()),
                    None => Value::Null,
                })
            }
            b"param_objects" => self.param_objects(&arg(args, 0), &arg(args, 1)),
            b"methods_visible" => {
                // get_class_methods(): names callable from the calling scope.
                let cid = self.refl_class(args)?;
                let scope = self.stack.last().and_then(|f| f.defining_class);
                let internal = self.is_internal_class(cid);
                let mut out = PhpArray::new();
                for m in self.classes[cid as usize].methods.values() {
                    if internal && self.hidden_method(m.defining_class, m.proto.name.as_bytes()) {
                        continue;
                    }
                    if m.visibility == Visibility::Private && m.defining_class != cid {
                        if scope != Some(m.defining_class) {
                            continue;
                        }
                    } else if !self.check_access(scope, m.defining_class, m.visibility) {
                        continue;
                    }
                    out.push(Value::Str(m.proto.name.clone()));
                }
                for n in self.enum_builtin_names(cid) {
                    out.push(s(n.as_bytes()));
                }
                Ok(Value::Array(out))
            }
            b"ref_id" => {
                // ReflectionReference::fromArrayElement: an id for a reference
                // element, null for a plain value.
                let Value::Array(a) = arg(args, 0) else {
                    return Ok(Value::Null);
                };
                let key = match arg(args, 1) {
                    Value::Int(i) => ArrayKey::Int(i),
                    other => ArrayKey::from_bytes(&rhp_values::conv::to_string_bytes(&other)),
                };
                // is_ignorable_reference: one nothing else holds, unless
                // it is the array itself.
                let alone = |r: &Rc<RefCell<Value>>| {
                    Rc::strong_count(r) == 1
                        && !matches!(&*r.borrow(), Value::Array(i) if i.data_ptr() == a.data_ptr())
                };
                Ok(match a.get(&key) {
                    Some(Value::Ref(r)) if !alone(r) => {
                        let p = Rc::as_ptr(r) as usize as u64;
                        s(format!("{:040x}", p.wrapping_mul(0x9E37_79B9_7F4A_7C15)).as_bytes())
                    }
                    _ => Value::Null,
                })
            }
            b"props" => {
                let cid = self.refl_class(args)?;
                let mut out = PhpArray::new();
                for (name, decl, is_static) in self.prop_order(cid) {
                    let mut d = PhpArray::new();
                    d.push(Value::Str(name));
                    d.push(s(self.classes[decl as usize].name.as_bytes()));
                    d.push(Value::Bool(is_static));
                    out.push(Value::Array(d));
                }
                Ok(Value::Array(out))
            }
            b"consts" => {
                let cid = self.refl_class(args)?;
                let mut out = PhpArray::new();
                let e = &self.classes[cid as usize];
                let mut names: Vec<(Vec<u8>, ClassId)> = e
                    .constants
                    .iter()
                    // A parent's private constants are not inherited.
                    .filter(|(_, c)| {
                        c.declaring_class == cid
                            || !matches!(c.visibility, Visibility::Private)
                            || e.traits.contains(&c.declaring_class)
                    })
                    .map(|(k, c)| (k.clone(), c.declaring_class))
                    .collect();
                // Own constants and enum cases in declaration order first.
                let own_off = |k: &[u8]| -> Option<u32> {
                    e.proto
                        .constants
                        .iter()
                        .find(|c| c.name.as_bytes() == k)
                        .map(|c| c.meta.offset)
                        .or_else(|| {
                            e.proto
                                .enum_cases
                                .iter()
                                .find(|c| c.name.as_bytes() == k)
                                .map(|c| c.meta.offset)
                        })
                };
                #[allow(clippy::type_complexity)]
                let mut keyed: Vec<(u8, u32, usize, (Vec<u8>, ClassId))> = names
                    .drain(..)
                    .enumerate()
                    .map(|(i, n)| match own_off(&n.0) {
                        Some(o) => (0, o, i, n),
                        None => (1, 0, i, n),
                    })
                    .collect();
                // (an internal class's come after its parent's, as in the table)
                if !self.is_internal_class(cid) || !e.proto.enum_cases.is_empty() {
                    keyed.sort_by_key(|(a, b, c, _)| (*a, *b, *c));
                }
                let names: Vec<(Vec<u8>, ClassId)> = keyed.into_iter().map(|t| t.3).collect();
                for (k, decl) in names {
                    let mut d = PhpArray::new();
                    d.push(s(&k));
                    d.push(s(self.classes[decl as usize].name.as_bytes()));
                    out.push(Value::Array(d));
                }
                Ok(Value::Array(out))
            }
            b"const" => {
                let cid = self.refl_class(args)?;
                let name = arg_bytes(args, 1);
                self.const_info(cid, &name)
            }
            b"const_value" => {
                let cid = self.refl_class(args)?;
                let name = arg_bytes(args, 1);
                let display = self.classes[cid as usize].name.clone();
                let v = self.class_const_value(cid, &name, display.as_bytes(), false)?;
                Ok(v.unwrap_or(Value::Null))
            }
            b"prop" => {
                let cid = self.refl_class(args)?;
                let name = rhp_values::conv::to_str(&arg(args, 1));
                Ok(self.prop_info_memo(cid, &name))
            }
            // getProperties([filter]) without the object's dynamic ones.
            b"prop_objects" => {
                let cid = self.refl_class(args)?;
                let filter = match arg(args, 1) {
                    Value::Int(f) => Some(f),
                    _ => None,
                };
                self.prop_objects(cid, filter)
            }
            b"has_prop" => {
                let cid = self.refl_class(args)?;
                let name = rhp_values::conv::to_str(&arg(args, 1));
                let found = self.prop_order(cid).iter().any(|(n, ..)| *n == name);
                Ok(Value::Bool(found))
            }
            // ReflectionProperty::getDefaultValue of a default not yet
            // evaluated: php's zval_update_constant_ex on a copy.
            b"prop_default" => {
                let cid = self.refl_class(args)?;
                let name = arg_bytes(args, 1);
                self.prop_default(cid, &name)
            }
            b"fn" => {
                let loc = arg(args, 0);
                if let Some((class, name)) = method_locator(&loc) {
                    let Ok(cid) = self.resolve_class_by_name(class.as_bytes()) else {
                        return Ok(Value::Null);
                    };
                    let m = self.method_memo(cid, &name)?;
                    return Ok(m.map_or(Value::Null, |m| m.info.clone()));
                }
                match self.fn_subject(&loc)? {
                    Some(sub) => {
                        let mut info = self.fn_info(&sub);
                        if let (
                            Value::Closure(_),
                            FnSubject::EnumBuiltin { class, .. },
                            Value::Array(a),
                        ) = (&loc, &sub, &mut info)
                        {
                            let name = s(self.classes[*class as usize].name.as_bytes());
                            a.insert(ArrayKey::from_bytes(b"scope"), name.clone());
                            a.insert(ArrayKey::from_bytes(b"calledScope"), name);
                        }
                        // A method's first-class callable: the method's
                        // class is its scope, the class it was named on
                        // the called scope (zend_create_fake_closure).
                        // Its `$this` is the object it was made on.
                        if let (
                            Value::Closure(cd),
                            FnSubject::Method { class, m },
                            Value::Array(a),
                        ) = (&loc, &sub, &mut info)
                        {
                            let name = |c: ClassId| s(self.classes[c as usize].name.as_bytes());
                            a.insert(ArrayKey::from_bytes(b"scope"), name(m.defining_class));
                            a.insert(ArrayKey::from_bytes(b"calledScope"), name(*class));
                            let this = match (&cd.bound_this, cd.wrapped.as_deref().map(deref)) {
                                (Some(h), _) => Some(Value::Object(h.clone())),
                                (None, Some(Value::Array(w))) => match w.get(&ArrayKey::Int(0)) {
                                    Some(v) => match deref(v) {
                                        o @ (Value::Object(_) | Value::Closure(_)) => Some(o),
                                        _ => None,
                                    },
                                    None => None,
                                },
                                _ => None,
                            };
                            if let (Some(o), false) = (this, m.is_static) {
                                a.insert(ArrayKey::from_bytes(b"this"), o);
                            }
                        }
                        Ok(info)
                    }
                    None => Ok(Value::Null),
                }
            }
            // getStaticVariables(): a closure's bound variables, then the
            // function's static variables.
            b"statics" => {
                let st = match self.fn_subject(&arg(args, 0))? {
                    Some(FnSubject::Func(f)) => self.function_statics(&f.proto, f.unit, None),
                    Some(FnSubject::Method { m, .. }) => {
                        self.function_statics(&m.proto, m.unit, Some(m.defining_class))
                    }
                    Some(FnSubject::Closure { cd, .. }) => self.closure_statics(&cd),
                    _ => PhpArray::new(),
                };
                Ok(Value::Array(st))
            }
            b"attr_args" => self.attr_args(args),
            b"attr_show" => self.attr_show(args),
            b"attr_new" => self.attr_new(args),
            // A global constant's attributes (`#[A] const X = 1;`).
            b"gconst_attrs" => {
                let name = arg_bytes(args, 0);
                let key = rhp_builtins::zend::builtin_functions::const_key(&name).into_owned();
                let attrs = self.const_attrs.get(&key).map(|c| c.attrs.clone());
                Ok(match attrs {
                    Some(a) => self.attrs_desc(&a, T_CONST, |i| {
                        let mut k = PhpArray::new();
                        k.push(s(b"gconst"));
                        k.push(s(&key));
                        k.push(Value::Int(i as i64));
                        Value::Array(k)
                    }),
                    None => Value::Array(PhpArray::new()),
                })
            }
            // (name): a global constant's value and its flags as
            // ReflectionConstant::__toString() names them.
            b"gconst" => {
                let name = arg_bytes(args, 0);
                let key = rhp_builtins::zend::builtin_functions::const_key(&name).into_owned();
                let user = self
                    .user_const_order
                    .iter()
                    .position(|n| *rhp_builtins::zend::builtin_functions::const_key(n) == *key);
                let mut flags = PhpArray::new();
                // php-cli registers its own per request.
                if user.is_none()
                    && !matches!(
                        &key[..],
                        b"STDIN" | b"STDOUT" | b"STDERR" | b"PHP_CLI_PROCESS_TITLE"
                    )
                {
                    flags.push(s(b"persistent"));
                    if key == b"PHP_SAPI" || key == b"PHP_BINARY" {
                        flags.push(s(b"no_file_cache"));
                    }
                }
                let attr = self.const_attrs.get(&key).is_some_and(|c| {
                    c.attrs
                        .iter()
                        .any(|a| a.name.as_bytes().eq_ignore_ascii_case(b"deprecated"))
                });
                if attr || self.internal_const_deprecation(&key).is_some() {
                    flags.push(s(b"deprecated"));
                }
                let v = rhp_builtins::Host::get_const(self, &name).unwrap_or(Value::Null);
                let mut out = PhpArray::new();
                out.push(v);
                out.push(Value::Array(flags));
                // Its name as declared.
                out.push(match user {
                    Some(i) => s(&self.user_const_order[i]),
                    None if ["true", "false", "null"]
                        .iter()
                        .any(|w| name.eq_ignore_ascii_case(w.as_bytes())) =>
                    {
                        s(&name.to_ascii_uppercase())
                    }
                    None => {
                        use rhp_builtins::zend::builtin_functions::declared_const_name;
                        declared_const_name(&name).map_or_else(|| s(&name), |n| s(n.as_bytes()))
                    }
                });
                out.push(match user.and_then(|i| self.user_const_files[i].as_ref()) {
                    Some(f) => s(f),
                    None => Value::Bool(false),
                });
                Ok(Value::Array(out))
            }
            b"deprecated" => {
                let msg = arg_bytes(args, 0);
                self.raise_error(rhp_builtins::E_DEPRECATED, &msg);
                match self.pending_throw.take() {
                    Some(t) => Err(t),
                    None => Ok(Value::Null),
                }
            }
            b"param_default" => {
                let Some(sub) = self.fn_subject(&arg(args, 0))? else {
                    return Ok(Value::Null);
                };
                let idx = rhp_values::conv::to_int(&arg(args, 1)) as usize;
                self.param_default(&sub, idx)
            }
            b"declared" => {
                let want = arg_bytes(args, 0);
                // Built-in classes first, in php's order, then class-table
                // (compile) order; a class_alias() entry lists under its
                // lowercased key, at the point it was added.
                let mut ids: Vec<(bool, usize, usize, Option<Vec<u8>>)> = self
                    .internal_class_table()
                    .into_iter()
                    .map(|(rank, id, alias)| (false, rank, id, alias))
                    .chain(
                        (self.internal_classes..)
                            .zip(self.compiled_at(self.internal_classes))
                            .map(|(id, at)| (true, 2 * at + 1, id, None)),
                    )
                    .collect();
                for (alias, cid, at) in &self.class_aliases {
                    ids.push((true, 2 * at, *cid as usize, Some(alias.clone())));
                }
                ids.sort();
                let mut out = PhpArray::new();
                for (_, _, id, alias) in ids {
                    let e = &self.classes[id];
                    let ok = match want.as_slice() {
                        b"interface" => e.kind == ClassKind::Interface,
                        b"trait" => e.kind == ClassKind::Trait,
                        _ => matches!(e.kind, ClassKind::Class | ClassKind::Enum),
                    };
                    if ok {
                        out.push(match alias {
                            Some(alias) => Value::str(alias),
                            None => Value::Str(e.name.clone()),
                        });
                    }
                }
                Ok(Value::Array(out))
            }
            b"gen" => match arg(args, 1) {
                Value::Object(h) => {
                    let opts = rhp_values::conv::to_int(&arg(args, 2));
                    self.gen_reflect(&arg_bytes(args, 0), &h, opts)
                }
                _ => Ok(Value::Null),
            },
            // ReflectionExtension::getFunctions(): the names of the
            // internal functions of module `name` (lowercased).
            b"ext_functions" => {
                let want = arg_bytes(args, 0);
                let mut names: Vec<Vec<u8>> = rhp_builtins::functions()
                    .map(|b| b.name)
                    .filter(|n| crate::calls::user_visible_builtin(n.as_bytes()))
                    .map(|n| n.as_bytes().to_ascii_lowercase())
                    .chain(
                        self.functions
                            .iter()
                            .filter(|f| f.proto.is_internal())
                            .map(|f| lc(f.proto.name.as_bytes())),
                    )
                    .filter(|n| {
                        let n_str = std::str::from_utf8(n).unwrap_or("");
                        let ext = rhp_builtins::sapi_function_module(n_str)
                            .or(sigs::function(n).map(|f| f.ext))
                            .unwrap_or("standard");
                        ext.as_bytes().eq_ignore_ascii_case(&want)
                    })
                    .collect();
                names.sort();
                names.dedup();
                let mut out = PhpArray::new();
                for n in names {
                    out.push(s(&n));
                }
                Ok(Value::Array(out))
            }
            // ReflectionExtension::getClasses(): the internal classes of
            // module `name`, in registration order.
            b"ext_classes" => {
                let want = arg_bytes(args, 0);
                let mut out = PhpArray::new();
                for (_, id, alias) in self.internal_class_table() {
                    if self
                        .class_extension(id as ClassId)
                        .is_some_and(|x| x.as_bytes().eq_ignore_ascii_case(&want))
                    {
                        out.push(match alias {
                            Some(alias) => Value::str(alias),
                            None => Value::Str(self.classes[id].name.clone()),
                        });
                    }
                }
                Ok(Value::Array(out))
            }
            b"functions" => {
                let mut internal: Vec<Vec<u8>> = rhp_builtins::functions()
                    .map(|b| b.name)
                    .filter(|n| crate::calls::user_visible_builtin(n.as_bytes()))
                    .map(|n| n.as_bytes().to_ascii_lowercase())
                    .collect();
                let mut user = PhpArray::new();
                for f in &self.functions {
                    let name = lc(f.proto.name.as_bytes());
                    if f.proto.is_internal() {
                        internal.push(name);
                    } else {
                        user.push(s(&name));
                    }
                }
                internal.sort();
                internal.dedup();
                let mut i = PhpArray::new();
                for n in internal {
                    i.push(s(&n));
                }
                let mut out = PhpArray::new();
                put(&mut out, "internal", Value::Array(i));
                put(&mut out, "user", Value::Array(user));
                Ok(Value::Array(out))
            }
            b"included" => {
                let mut out = PhpArray::new();
                let main = self.main_included_path();
                if let Some(m) = &main {
                    out.push(s(m));
                }
                for f in &self.included_files {
                    if Some(f) != main.as_ref() {
                        out.push(s(f));
                    }
                }
                Ok(Value::Array(out))
            }
            b"is_a" => {
                // (class, other): instanceof between class names.
                let a = self.resolve_class_by_name(&arg_bytes(args, 0)).ok();
                let b = self.resolve_class_by_name(&arg_bytes(args, 1)).ok();
                Ok(Value::Bool(match (a, b) {
                    (Some(a), Some(b)) => self.classes[a as usize].ancestors.contains(&b),
                    _ => false,
                }))
            }
            b"scope" => {
                // The calling user frame's class scope (for visibility filters).
                let scope = self.stack.last().and_then(|f| f.defining_class);
                Ok(match scope {
                    Some(c) => s(self.classes[c as usize].name.as_bytes()),
                    None => Value::Null,
                })
            }
            b"static_props" => {
                let cid = self.refl_class(args)?;
                self.update_class_constants(cid)?;
                let mut out = PhpArray::new();
                let e = &self.classes[cid as usize];
                for (n, _, st) in self.prop_order(cid) {
                    if !st {
                        continue;
                    }
                    // (An uninitialized typed static is left out.)
                    if let Some(sp) = e.static_props.get(n.as_bytes()) {
                        if !sp.cell.borrow().is_undef() {
                            out.insert(ArrayKey::from_php_str(&n), deref(&sp.cell.borrow()));
                        }
                    }
                }
                Ok(Value::Array(out))
            }
            b"set_static" => {
                let cid = self.refl_class(args)?;
                self.update_class_constants(cid)?;
                let name = arg_bytes(args, 1);
                let v = arg(args, 2);
                // setStaticPropertyValue checks a typed reference first;
                // ReflectionProperty::setValue (zend_update_static_property_ex,
                // 4th argument true) the property's own type, then the
                // reference's. Coercive as from internal code.
                let prop_first = matches!(arg(args, 3), Value::Bool(true));
                let Some(sp) = self.classes[cid as usize].static_props.get(&name) else {
                    return Ok(Value::Bool(false));
                };
                let (cell, ty, decl) = (sp.cell.clone(), sp.ty.clone(), sp.declaring_class);
                self.dtor_check |= self.release_pending(); // (the old value)
                let held = cell.borrow().clone();
                match held {
                    Value::Ref(r) => {
                        let v = match &ty {
                            Some(ty) if prop_first => {
                                self.verify_type_for_prop(ty, decl, cid, &name, v, false)?
                            }
                            _ => v,
                        };
                        self.assign_to_ref(&r, v, false)?;
                    }
                    _ => {
                        let v = match &ty {
                            Some(ty) => {
                                self.verify_type_for_prop(ty, decl, cid, &name, v, false)?
                            }
                            None => v,
                        };
                        *cell.borrow_mut() = v;
                    }
                }
                Ok(Value::Bool(true))
            }
            b"raw_get" | b"raw_set" => {
                // (object, class, name[, value]): ReflectionProperty's raw
                // access, as php's hook trampolines: the backing value.
                let obj = arg(args, 0);
                let cid = self.refl_class(args.get(1..).unwrap_or(&[]))?;
                let name = PhpStr::from_bytes(arg_bytes(args, 2));
                // A prelude class's hooks stand in for php's handlers, which
                // the raw access goes through.
                let ocls = match &obj {
                    Value::Object(h) => h.borrow().class,
                    _ => cid,
                };
                let handler = self.decl_prop_key(ocls, &name).is_some_and(|k| {
                    let pe = &self.classes[ocls as usize].props[&k];
                    pe.has_handlers() || self.is_internal_class(pe.declaring_class)
                });
                let saved = std::mem::replace(&mut self.hook_bypass, !handler);
                let r = if op == b"raw_get" {
                    self.prop_fetch_as(obj, name, Some(cid))
                } else {
                    let top = self.reflecting_frame();
                    self.prop_store_as(top, obj, name, arg(args, 3), Some(cid), Some(cid), false)
                        .map(|()| Value::Null)
                };
                self.hook_bypass = saved;
                r
            }
            // (class, name, object): whether the property in effect for the
            // object (reflection_property_get_effective_prop) is static.
            b"static_in" => {
                let rcls = self.refl_class(args)?;
                let name = PhpStr::from_bytes(arg_bytes(args, 1));
                let mut prop = self.access_prop(rcls, &name);
                let ocls = match arg(args, 2) {
                    Value::Object(h) => Some(h.borrow().class),
                    Value::Closure(_) => self.resolve_class_by_name(b"Closure").ok(),
                    _ => None,
                };
                if let Some(o) = ocls {
                    if o != rcls && !prop.as_ref().is_some_and(|p| p.vis == Visibility::Private) {
                        prop = self.access_prop(o, &name);
                    }
                }
                Ok(Value::Bool(prop.is_some_and(|p| p.is_static())))
            }
            b"readable" => self.prop_readable(args).map(Value::Bool),
            b"writable" => self.prop_writable(args).map(Value::Bool),
            b"default_props" => {
                let cid = self.refl_class(args)?;
                self.update_class_constants(cid)?;
                Ok(self.default_props(cid, rhp_values::conv::to_bool(&arg(args, 1))))
            }
            b"is_init" => {
                // (object, class, name): is the declared slot initialized?
                let obj = arg(args, 0);
                let Value::Object(h) = obj else {
                    return Ok(Value::Bool(false));
                };
                let cid = self.refl_class(args.get(1..).unwrap_or(&[]))?;
                let name = PhpStr::from_bytes(arg_bytes(args, 2));
                let key = self.decl_prop_key(cid, &name);
                // A virtual property is always initialized.
                if key
                    .as_ref()
                    .and_then(|k| self.classes[cid as usize].props.get(k))
                    .is_some_and(|pe| pe.virt || pe.has_handlers())
                {
                    return Ok(Value::Bool(true));
                }
                // zend_std_has_property(ZEND_PROPERTY_EXISTS): an absent slot
                // initializes a lazy object.
                let slot = key.as_ref().unwrap_or(&name);
                if h.borrow().props().contains_key(slot) {
                    return Ok(Value::Bool(true));
                }
                if !self.lazy_slot(&h, key.as_ref()) {
                    return Ok(Value::Bool(false));
                }
                let inst = self.lazy_props_object(&h)?;
                let found = inst.borrow().props().contains_key(slot);
                Ok(Value::Bool(found))
            }
            b"obj_props" => {
                // Dynamic property names of an object (for ReflectionObject).
                let Value::Object(h) = arg(args, 0) else {
                    return Ok(Value::Array(PhpArray::new()));
                };
                let mut out = PhpArray::new();
                // A get_properties that puts values over the declared slots
                // (ZipArchive): php takes those for dynamic ones too.
                let cls = h.borrow().class;
                let made = self
                    .class(cls)
                    .handlers
                    .filter(|t| t.foreach_properties)
                    .and_then(|t| t.get_properties_for);
                if let Some(f) = made {
                    use rhp_builtins::zend::object_handlers::PropPurpose;
                    let table = f(self, &h, PropPurpose::ArrayCast)?.unwrap_or_default();
                    for (k, _) in table.iter() {
                        let ArrayKey::Str(k) = k else { continue };
                        if self.hooked_entry(cls, &k).is_some() {
                            out.push(Value::Str(k.clone()));
                        }
                    }
                }
                let b = h.borrow();
                let entry = &self.classes[b.class as usize];
                for k in b.props().keys() {
                    if !entry.props.contains_key(k) && k.as_bytes().first() != Some(&0) {
                        out.push(Value::Str(k.clone()));
                    }
                }
                Ok(Value::Array(out))
            }
            // (class, name): whether properties_info has the name, a parent's
            // private included.
            b"prop_known" => {
                let cid = self.refl_class(args)?;
                let name = PhpStr::from_bytes(arg_bytes(args, 1));
                let mut c = Some(cid);
                let mut known = false;
                while let (Some(id), false) = (c, known) {
                    let e = self.class(id);
                    known = e.own_private.contains_key(&name)
                        || e.static_props.contains_key(name.as_bytes());
                    c = e.parent;
                }
                Ok(Value::Bool(known))
            }
            // (class, args): the constructor's arguments as
            // zend_call_function takes them (a value for a by-reference
            // parameter warns).
            b"ctor_args" => {
                let cid = self.refl_class(args)?;
                let given = arg(args, 1);
                let Some(m) = self.lookup_method(cid, b"__construct") else {
                    return Ok(given);
                };
                let (Value::Array(mut a), true) =
                    (given.clone(), m.proto.params.iter().any(|p| p.by_ref))
                else {
                    return Ok(given);
                };
                let positional = |(k, v): (ArrayKey, &Value)| match k {
                    ArrayKey::Int(_) => Some(v.clone()),
                    ArrayKey::Str(_) => None,
                };
                let vals: Vec<Value> = a.iter().filter_map(positional).collect();
                let given = vals.len();
                let name = format!(
                    "{}::{}",
                    lossless(self.class(m.defining_class).name.as_bytes()),
                    lossless(m.proto.name.as_bytes())
                );
                let vals = self.wrap_by_ref_args(&m.proto, &name, vals)?;
                for (i, v) in vals.into_iter().enumerate() {
                    a.insert(ArrayKey::Int(i as i64), v);
                }
                let name = crate::calls::must_be_ref_name(&name);
                let params = &m.proto.params;
                let pname = |i: usize| &m.proto.names[params[i].name as usize];
                for key in a.keys().collect::<Vec<_>>() {
                    let ArrayKey::Str(arg) = &key else { continue };
                    let named = (0..params.len()).find(|&i| !params[i].variadic && pname(i) == arg);
                    let collects = || params.iter().position(|p| p.variadic);
                    let Some(i) = named.or_else(collects) else {
                        break; // (`new` throws)
                    };
                    if named.is_some_and(|i| i < given) {
                        break; // (here too)
                    }
                    let Some(v) = a.get(&key).cloned() else {
                        continue;
                    };
                    if !params[i].by_ref || matches!(v, Value::Ref(_)) {
                        continue;
                    }
                    let label = match named {
                        Some(i) => format!(" (${})", lossless(pname(i).as_bytes())),
                        None => String::new(),
                    };
                    let msg = format!(
                        "{name}(): Argument #{}{label} must be passed by reference, value given",
                        i + 1,
                    );
                    self.diag(rhp_builtins::E_WARNING, &msg)?;
                    a.insert(key, Value::Ref(Rc::new(RefCell::new(v))));
                }
                Ok(Value::Array(a))
            }
            b"eager_check" => self.eager_check(args),
            b"same_closure" => {
                let same = self.closure_identity(&arg(args, 0))?
                    == self.closure_identity(&arg(args, 1))?;
                Ok(Value::Bool(same))
            }
            b"closure" => {
                // A Closure for a method (bound to the object) or function.
                let sub = self.fn_subject(&arg(args, 0))?;
                let this = match arg(args, 1) {
                    Value::Object(h) => Some(h),
                    _ => None,
                };
                Ok(match sub {
                    Some(FnSubject::Closure { cd, .. } | FnSubject::Trampoline { cd, .. }) => {
                        Value::Closure(cd)
                    }
                    // A static method's closure has no `$this`; its scope and
                    // called scope are the method's class (zend_create_fake_closure).
                    Some(FnSubject::Method { m, .. }) if m.is_static => {
                        let decl = m.defining_class;
                        self.method_closure(&m, None, decl)
                    }
                    Some(FnSubject::Method { class, m }) => {
                        let called = this.as_ref().map(|h| h.borrow().class).unwrap_or(class);
                        self.method_closure(&m, this, called)
                    }
                    Some(FnSubject::Func(f)) => self.fcc_value(Value::Str(f.proto.name.clone())),
                    Some(FnSubject::EnumBuiltin { class, name }) => {
                        let mut a = PhpArray::new();
                        a.push(Value::Str(self.classes[class as usize].name.clone()));
                        a.push(s(name.as_bytes()));
                        self.fcc_value(Value::Array(a))
                    }
                    Some(FnSubject::Builtin(n)) => self.fcc_value(s(n.as_bytes())),
                    None => Value::Null,
                })
            }
            _ => Err(Thrown::error(
                "Error",
                format!("unknown reflection op {}", lossless(op)),
            )),
        }
    }

    /// A first-class-callable Closure wrapping `callable`.
    fn fcc_value(&self, callable: Value) -> Value {
        Value::Closure(Rc::new(rhp_values::ClosureData {
            fnidx: 0,
            captures: Vec::new(),
            bound_this: None,
            bound_class: None,
            bound_static: None,
            wrapped: Some(Box::new(callable)),
            id: rhp_values::alloc_object_id(),
            statics: Default::default(),
            weakly_referenced: Default::default(),
            gc_buffered: Default::default(),
        }))
    }

    /// `ReflectionMethod::getClosure($obj)`: a closure over the method body.
    fn method_closure(
        &mut self,
        m: &ResolvedMethod,
        this: Option<rhp_values::ObjectHandle>,
        called: ClassId,
    ) -> Value {
        let mut pair = PhpArray::new();
        match &this {
            Some(h) => pair.push(Value::Object(h.clone())),
            None => pair.push(Value::Str(self.classes[called as usize].name.clone())),
        }
        pair.push(Value::Str(m.proto.name.clone()));
        Value::Closure(Rc::new(rhp_values::ClosureData {
            fnidx: 0,
            captures: Vec::new(),
            bound_this: this,
            bound_class: Some(m.defining_class),
            bound_static: Some(called),
            wrapped: Some(Box::new(Value::Array(pair))),
            id: rhp_values::alloc_object_id(),
            statics: Default::default(),
            weakly_referenced: Default::default(),
            gc_buffered: Default::default(),
        }))
    }

    fn refl_class(&self, args: &[Value]) -> Result<ClassId, Thrown> {
        let name = arg_bytes(args, 0);
        self.resolve_class_by_name(&name)
    }

    pub(crate) fn is_internal_class(&self, cid: ClassId) -> bool {
        (cid as usize) < self.internal_classes
    }

    /// The internal classes and their aliases (under the lowercased key) in
    /// the order of php's class table: (rank, class, alias).
    fn internal_class_table(&self) -> Vec<(usize, usize, Option<Vec<u8>>)> {
        let mut rows: Vec<_> = (0..self.internal_classes)
            .map(|id| {
                let rank = rhp_builtins::class_rank(self.classes[id].name.as_bytes());
                (rank, id, None)
            })
            .collect();
        for (alias, class) in rhp_builtins::zend::object_handlers::class_aliases() {
            match self.class_ids.get(class.to_ascii_lowercase().as_bytes()) {
                Some(&id) if (id as usize) < self.internal_classes => {
                    let alias = alias.to_ascii_lowercase().into_bytes();
                    rows.push((rhp_builtins::class_rank(&alias), id as usize, Some(alias)));
                }
                _ => {}
            }
        }
        rows.sort();
        rows
    }

    /// Reflection's extension name for a built-in class.
    fn class_extension(&self, cid: ClassId) -> Option<&'static str> {
        if !self.is_internal_class(cid) {
            return None;
        }
        let n = self.classes[cid as usize].name.as_bytes();
        Some(sigs::class(n).map_or("Core", |c| c.ext))
    }

    pub(crate) fn class_info(&self, cid: ClassId) -> Value {
        let e = &self.classes[cid as usize];
        let p = &e.proto;
        let full = e.name.as_bytes().to_vec();
        let (short, ns) = match full.iter().rposition(|&b| b == b'\\') {
            Some(i) => (full[i + 1..].to_vec(), full[..i].to_vec()),
            None => (full.clone(), Vec::new()),
        };
        let internal = self.is_internal_class(cid);
        let mut a = PhpArray::new();
        put(&mut a, "name", s(&full));
        put(&mut a, "short", s(&short));
        put(&mut a, "ns", s(&ns));
        let kind = match e.kind {
            ClassKind::Class => "class",
            ClassKind::Interface => "interface",
            ClassKind::Trait => "trait",
            ClassKind::Enum => "enum",
        };
        put(&mut a, "kind", s(kind.as_bytes()));
        put(&mut a, "internal", Value::Bool(internal));
        if internal {
            put(&mut a, "file", Value::Bool(false));
            put(&mut a, "start", Value::Bool(false));
            put(&mut a, "end", Value::Bool(false));
            put(&mut a, "doc", Value::Bool(false));
        } else {
            put(&mut a, "file", Value::Str(p.decl_file.clone()));
            put(&mut a, "start", Value::Int(p.meta.start_line as i64));
            put(&mut a, "end", Value::Int(p.meta.end_line as i64));
            put(&mut a, "doc", opt_str(&p.meta.doc_comment));
        }
        let anon = full.windows(10).any(|w| w == b"@anonymous");
        put(&mut a, "anon", Value::Bool(anon));
        put(&mut a, "create_object", Value::Bool(e.create_object));
        // php: ZEND_ACC_EXPLICIT_ABSTRACT_CLASS (64) for `abstract class`,
        // ZEND_ACC_IMPLICIT_ABSTRACT_CLASS (16) for a class with abstract
        // methods / an interface / a trait; final 32; readonly 65536.
        let has_abstract = e.methods.values().any(|m| m.is_abstract);
        let explicit = e.flags.is_abstract;
        let mut mods = 0i64;
        if explicit {
            mods |= 64;
        } else if e.kind == ClassKind::Interface || e.kind == ClassKind::Trait || has_abstract {
            // getModifiers() masks to the explicit flags only.
        }
        // An internal enum is not final (zend_register_internal_enum).
        let is_final = e.flags.is_final
            && e.kind != ClassKind::Interface
            && !(e.kind == ClassKind::Enum && self.is_internal_class(cid));
        if is_final {
            mods |= 32;
        }
        if e.flags.is_readonly {
            mods |= 65536;
        }
        put(&mut a, "modifiers", Value::Int(mods));
        put(&mut a, "abstract", Value::Bool(explicit || has_abstract));
        put(&mut a, "final", Value::Bool(is_final));
        put(&mut a, "readonly", Value::Bool(e.flags.is_readonly));
        put(&mut a, "hooked_iter", Value::Bool(e.hooked_iter));
        let instantiable = e.kind == ClassKind::Class
            && !explicit
            && !has_abstract
            && match e.methods.get(&b"__construct"[..]) {
                Some(m) => m.visibility == Visibility::Public,
                None => true,
            };
        put(&mut a, "instantiable", Value::Bool(instantiable));
        let cloneable = e.kind == ClassKind::Class
            && !explicit
            && !has_abstract
            && match e.methods.get(&b"__clone"[..]) {
                Some(m) => m.visibility == Visibility::Public,
                // (php's Exception / Error declare a private __clone.)
                None => !self.uncloneable_class(cid),
            };
        put(&mut a, "cloneable", Value::Bool(cloneable));
        put(
            &mut a,
            "parent",
            match e.parent {
                Some(pid) => s(self.classes[pid as usize].name.as_bytes()),
                None => Value::Bool(false),
            },
        );
        let mut ifaces = PhpArray::new();
        for &i in e.interfaces.iter() {
            ifaces.push(s(self.classes[i as usize].name.as_bytes()));
        }
        put(&mut a, "interfaces", Value::Array(ifaces));
        let mut traits = PhpArray::new();
        for &t in e.traits.iter() {
            traits.push(s(self.classes[t as usize].name.as_bytes()));
        }
        put(&mut a, "traits", Value::Array(traits));
        // getTraitAliases: alias => "Trait::method", the trait as written or
        // the first used trait that has the method.
        let mut aliases = PhpArray::new();
        for al in e.proto.trait_rules.iter().flat_map(|r| r.aliases.iter()) {
            let Some(alias) = &al.alias else { continue };
            let lcm = al.method.as_bytes().to_ascii_lowercase();
            let cn = al
                .trait_name
                .as_ref()
                .map(|n| n.as_bytes().to_vec())
                .or_else(|| {
                    e.traits
                        .iter()
                        .map(|&t| &self.classes[t as usize])
                        .find(|t| t.methods.contains_key(&lcm[..]))
                        .map(|t| t.name.as_bytes().to_vec())
                });
            let mut v = cn.unwrap_or_default();
            v.extend_from_slice(b"::");
            v.extend_from_slice(al.method.as_bytes());
            aliases.insert(ArrayKey::from_php_str(alias), s(&v));
        }
        put(&mut a, "trait_aliases", Value::Array(aliases));
        put(
            &mut a,
            "ext",
            match self.class_extension(cid) {
                Some(x) => s(x.as_bytes()),
                None => Value::Bool(false),
            },
        );
        put(
            &mut a,
            "backing",
            match e.enum_backing {
                Some(rhp_bytecode::EnumBacking::Int) => s(b"int"),
                Some(rhp_bytecode::EnumBacking::Str) => s(b"string"),
                None => Value::Null,
            },
        );
        let traversable = self
            .resolve_class_by_name(b"Traversable")
            .is_ok_and(|t| e.ancestors.contains(&t));
        put(
            &mut a,
            "iterable",
            Value::Bool(traversable && e.kind == ClassKind::Class && !explicit && !has_abstract),
        );
        let mut cases = PhpArray::new();
        for c in &p.enum_cases {
            cases.push(Value::Str(c.name.clone()));
        }
        put(&mut a, "cases", Value::Array(cases));
        put(
            &mut a,
            "attrs",
            self.attrs_desc(&p.meta.attributes, T_CLASS, |i| {
                let mut k = PhpArray::new();
                k.push(s(b"class"));
                k.push(Value::Str(e.name.clone()));
                k.push(Value::Int(i as i64));
                Value::Array(k)
            }),
        );
        Value::Array(a)
    }

    /// A prelude class's method php's class does not have: an engine
    /// helper (`__x`) or a stand-in for a handler (`__get`, `__call`,
    /// `offsetGet`… where the stub has none). Reflection,
    /// get_class_methods() and method_exists() do not see it.
    pub(crate) fn hidden_method(&self, defining_class: ClassId, name: &[u8]) -> bool {
        self.is_internal_class(defining_class)
            && (crate::calls::is_engine_helper_name(name)
                || crate::calls::is_handler_accessor(
                    self.classes[defining_class as usize].name.as_bytes(),
                    name,
                ))
    }

    /// The names of `getMethods()`, in php's order (own, trait, inherited; a
    /// parent's private methods are not listed).
    pub(crate) fn class_method_names(&self, cid: ClassId) -> Vec<PhpStr> {
        let mut out = Vec::new();
        for m in self.classes[cid as usize].methods.values() {
            if m.visibility == Visibility::Private && m.defining_class != cid {
                // php does not list a parent's private methods.
                continue;
            }
            if self.hidden_method(m.defining_class, m.proto.name.as_bytes()) {
                continue; // engine plumbing of a prelude class
            }
            out.push(m.proto.name.clone());
        }
        for n in self.enum_builtin_names(cid) {
            out.push(PhpStr::from(n));
        }
        out
    }

    /// The engine-provided static methods of an enum.
    pub(crate) fn enum_builtin_names(&self, cid: ClassId) -> Vec<&'static str> {
        let e = &self.classes[cid as usize];
        if e.kind != ClassKind::Enum {
            return Vec::new();
        }
        if e.enum_backing.is_some() {
            vec!["cases", "from", "tryFrom"]
        } else {
            vec!["cases"]
        }
    }

    /// php's `properties_info` order for `cid`: own declarations (instance and
    /// static interleaved in declaration order), trait properties, then the
    /// parent's (minus redeclared names and the parent's privates).
    pub(crate) fn prop_order(&self, cid: ClassId) -> Vec<(PhpStr, ClassId, bool)> {
        self.prop_order_ex(cid, false)
    }

    /// [`Vm::prop_order`]; `with_private` also keeps the ancestors' private
    /// properties (php's `properties_info` holds them; `get_class_vars`
    /// shows them to their declaring scope).
    fn prop_order_ex(&self, cid: ClassId, with_private: bool) -> Vec<(PhpStr, ClassId, bool)> {
        let e = &self.classes[cid as usize];
        let mut out: Vec<(PhpStr, ClassId, bool)> = Vec::new();
        // An enum's `name` / `value` come first (zend_enum_register_props).
        if e.kind == rhp_values::ClassKind::Enum {
            for n in ["name", "value"] {
                if e.prop_visible.contains_key(&PhpStr::from(n)) {
                    out.push((PhpStr::from(n), cid, false));
                }
            }
        }
        let own = own_props_ordered(&e.proto);
        let internal = self.is_internal_class(cid);
        // A built-in class's table is filled by inheritance first.
        if internal {
            if let Some(p) = e.parent {
                out = self.prop_order_ex(p, with_private);
                // A parent's private properties are not inherited.
                if !with_private {
                    out.retain(|(n, decl, st)| {
                        self.prop_vis(*decl, n, *st) != Some(Visibility::Private)
                    });
                }
            }
        }
        for (n, st) in own {
            // A prelude class's `__` state slots are engine-internal.
            if internal && crate::calls::is_engine_slot_name(n.as_bytes()) {
                continue;
            }
            if !out.iter().any(|(x, _, _)| *x == n) {
                out.push((n, cid, st));
            }
        }
        for &t in e.traits.iter() {
            for (n, _, st) in self.prop_order(t) {
                if !out.iter().any(|(x, _, _)| *x == n) {
                    out.push((n, cid, st));
                }
            }
        }
        if let Some(p) = e.parent {
            for (n, decl, st) in self.prop_order_ex(p, with_private) {
                if out.iter().any(|(x, _, _)| *x == n) {
                    continue;
                }
                if !with_private && self.prop_vis(decl, &n, st) == Some(Visibility::Private) {
                    continue;
                }
                out.push((n, decl, st));
            }
        }
        // Interface properties come last (do_interface_implementation
        // appends the ones the class does not declare).
        for &i in e.interfaces.iter() {
            for (n, decl, st) in self.prop_order(i) {
                if !out.iter().any(|(x, _, _)| *x == n) {
                    out.push((n, decl, st));
                }
            }
        }
        out
    }

    /// The type of an enum's built-in `name` / `value` property.
    fn enum_prop_type(&self, cid: ClassId, name: &[u8]) -> Option<TypeHint> {
        let e = &self.classes[cid as usize];
        if e.kind != ClassKind::Enum {
            return None;
        }
        let kind = match (name, e.enum_backing) {
            (b"name", _) => TypeKind::String,
            (b"value", Some(rhp_bytecode::EnumBacking::Int)) => TypeKind::Int,
            (b"value", Some(rhp_bytecode::EnumBacking::Str)) => TypeKind::String,
            _ => return None,
        };
        Some(TypeHint {
            nullable: false,
            intersection: false,
            kinds: vec![kind],
            groups: Vec::new(),
            group_pos: Vec::new(),
            explicit_null: false,
        })
    }

    /// Declared visibility of property `name` on its declaring class.
    fn prop_vis(&self, decl: ClassId, name: &PhpStr, is_static: bool) -> Option<Visibility> {
        let e = &self.classes[decl as usize];
        if is_static {
            e.static_props.get(name.as_bytes()).map(|sp| sp.visibility)
        } else {
            let key = e.prop_visible.get(name)?;
            e.props.get(key).map(|p| p.visibility)
        }
    }

    /// The storage key of the declared instance property `name` as seen on
    /// class `cid` (a private of `cid` itself wins).
    pub(crate) fn decl_prop_key(&self, cid: ClassId, name: &PhpStr) -> Option<PhpStr> {
        let e = &self.classes[cid as usize];
        if let Some(k) = e.own_private.get(name) {
            return Some(k.clone());
        }
        e.prop_visible.get(name).cloned()
    }

    /// The frame a Reflection write is on behalf of: the innermost one of
    /// the user's code (a dynamic property it creates is reported).
    pub(crate) fn reflecting_frame(&self) -> usize {
        self.stack
            .iter()
            .rposition(|f| !f.proto.is_internal())
            .unwrap_or(self.stack.len() - 1)
    }

    /// The property ReflectionProperty::isReadable() / isWritable() asks
    /// about: `(class, name, object or null)`, with the errors for an object
    /// the property is not of.
    fn access_target(&mut self, args: &[Value]) -> Result<AccessTarget, Thrown> {
        let rcls = self.refl_class(args)?;
        let name = PhpStr::from_bytes(arg_bytes(args, 1));
        let obj = match arg(args, 2) {
            Value::Object(h) => Some(h),
            _ => None,
        };
        let mut prop = self.access_prop(rcls, &name);
        if let (Some(p), Some(h)) = (&prop, &obj) {
            if p.is_static() {
                return Err(Thrown::error(
                    "ReflectionException",
                    "null is expected as object argument for static properties",
                ));
            }
            let ocls = h.borrow().class;
            if ocls != p.decl && !self.class(ocls).ancestors.contains(&p.decl) {
                return Err(Thrown::error(
                    "ReflectionException",
                    "Given object is not an instance of the class this property was declared in",
                ));
            }
            // reflection_property_get_effective_prop
            if ocls != rcls && p.vis != Visibility::Private {
                prop = self.access_prop(ocls, &name);
            }
        }
        let cls = obj.as_ref().map_or(rcls, |h| h.borrow().class);
        Ok(AccessTarget {
            name,
            obj,
            prop,
            cls,
        })
    }

    /// What decides the access to property `name` of class `cid`, unless it
    /// is undeclared (or a parent's private one).
    fn access_prop(&self, cid: ClassId, name: &PhpStr) -> Option<AccessProp> {
        let e = &self.classes[cid as usize];
        let found = if let Some(key) = self.decl_prop_key(cid, name) {
            let pe = &e.props[&key];
            let hooks = pe
                .declared_hooks()
                .map(|h| (h[0].is_some(), h[1].is_some()));
            AccessProp {
                key: Some(key),
                decl: pe.declaring_class,
                vis: pe.visibility,
                set_vis: pe.set_visibility,
                hooks,
                virt: pe.virt,
                readonly: pe.readonly,
            }
        } else if self.enum_prop_type(cid, name.as_bytes()).is_some() {
            // public protected(set) readonly
            AccessProp {
                key: Some(name.clone()),
                decl: cid,
                vis: Visibility::Public,
                set_vis: Some(Visibility::Protected),
                hooks: None,
                virt: false,
                readonly: true,
            }
        } else {
            let sp = e.static_props.get(name.as_bytes())?;
            AccessProp {
                key: None,
                decl: sp.declaring_class,
                vis: sp.visibility,
                set_vis: sp.set_visibility,
                hooks: None,
                virt: false,
                readonly: false,
            }
        };
        (found.vis != Visibility::Private || found.decl == cid).then_some(found)
    }

    /// reflection_property_check_lazy_compatible: `(class, name, object,
    /// method)`.
    fn eager_check(&mut self, args: &[Value]) -> Result<Value, Thrown> {
        let rcls = self.refl_class(args)?;
        let name = PhpStr::from_bytes(arg_bytes(args, 1));
        let Value::Object(h) = arg(args, 2) else {
            return Ok(Value::Null);
        };
        let ocls = self.lazy_target(&h).borrow().class;
        let mut prop = self.access_prop(rcls, &name);
        if ocls != rcls && !prop.as_ref().is_some_and(|p| p.vis == Visibility::Private) {
            prop = self.access_prop(ocls, &name);
        }
        let cname = |c: ClassId| lossless(self.class(c).name.as_bytes()).into_owned();
        let shown = lossless(name.as_bytes());
        let what = match &prop {
            None => format!("dynamic property {}::${shown}", cname(rcls)),
            Some(p) if p.is_static() => format!("static property {}::${shown}", cname(p.decl)),
            Some(p) if p.virt => format!("virtual property {}::${shown}", cname(p.decl)),
            Some(_) if self.own_write_handler(ocls) => format!("internal class {}", cname(ocls)),
            Some(_) => return Ok(Value::Null),
        };
        Err(Thrown::error(
            "ReflectionException",
            format!("Cannot use {}() on {what}", lossless(&arg_bytes(args, 3))),
        ))
    }

    /// Whether `cid` is or extends a class whose C handlers replace
    /// zend_std_write_property.
    fn own_write_handler(&self, cid: ClassId) -> bool {
        const CLASSES: &[&str] = &[
            "ArrayObject",
            "ArrayIterator",
            "Closure",
            "DateInterval",
            "DatePeriod",
            "PDORow",
            "PDOStatement",
            "SimpleXMLElement",
            "XMLReader",
        ];
        let mut c = Some(cid);
        while let Some(id) = c {
            let e = self.class(id);
            if self.is_internal_class(id) {
                let n = e.name.as_bytes();
                return n.starts_with(b"Reflection")
                    || n.starts_with(b"DOM")
                    || n.starts_with(b"Dom\\")
                    || CLASSES.iter().any(|x| x.as_bytes() == n);
            }
            c = e.parent;
        }
        false
    }

    /// get_ce_from_scope_name of the scope argument.
    fn access_scope(&mut self, args: &[Value]) -> Result<Option<ClassId>, Thrown> {
        if matches!(arg(args, 3), Value::Null) {
            return Ok(None);
        }
        let name = arg_bytes(args, 3);
        let found = rhp_builtins::Host::resolve_class_autoload(self, &name);
        if let Ok(Some(c)) = found {
            return Ok(Some(c));
        }
        let e = Thrown::error("Error", format!("Class \"{}\" not found", lossless(&name)));
        // What the autoloader threw becomes the previous exception.
        Err(match found {
            Err(t) => rhp_builtins::Host::chain_thrown(self, e, t),
            Ok(_) => e,
        })
    }

    /// php_reflection.c's check_visibility.
    fn access_visible(&self, vis: Visibility, decl: ClassId, scope: Option<ClassId>) -> bool {
        match (vis, scope) {
            (Visibility::Public, _) => true,
            (_, None) => false,
            (_, Some(s)) if s == decl => true,
            (Visibility::Private, _) => false,
            (Visibility::Protected, Some(s)) => {
                self.class(s).ancestors.contains(&decl) || self.class(decl).ancestors.contains(&s)
            }
        }
    }

    /// ReflectionProperty::isReadable: `(class, name, object, scope)`.
    fn prop_readable(&mut self, args: &[Value]) -> Result<bool, Thrown> {
        let t = self.access_target(args)?;
        let Some(prop) = &t.prop else {
            if let Some(h) = &t.obj {
                if h.borrow().props().contains_key(&t.name) {
                    return Ok(true);
                }
            }
            return self.magic_readable(t.obj, t.cls, &t.name);
        };
        let scope = self.access_scope(args)?;
        if !self.access_visible(prop.vis, prop.decl, scope) {
            if prop.is_static() {
                return Ok(false);
            }
            return self.magic_readable(t.obj, t.cls, &t.name);
        }
        let Some(key) = &prop.key else {
            self.update_class_constants(t.cls)?;
            let sp = self.class(t.cls).static_props.get(t.name.as_bytes());
            return Ok(sp.is_some_and(|sp| match &*sp.cell.borrow() {
                Value::Ref(r) => !r.borrow().is_undef(),
                v => !v.is_undef(),
            }));
        };
        let get = prop.hooks.map(|h| h.0);
        if prop.virt {
            return Ok(get != Some(false));
        }
        let Some(mut h) = t.obj else {
            return Ok(true);
        };
        if get == Some(true) {
            return Ok(true);
        }
        if !h.borrow().props().contains_key(key) && self.lazy_slot(&h, Some(key)) {
            h = self.lazy_props_object(&h)?;
        }
        if h.borrow().props().contains_key(key) {
            return Ok(true);
        }
        if self.uninit_typed(&h, key) {
            return Ok(false);
        }
        self.magic_readable(Some(h), t.cls, &t.name)
    }

    /// isReadable()'s handle_magic_get: what `__get()` and `__isset()` say.
    fn magic_readable(
        &mut self,
        obj: Option<ObjectHandle>,
        cls: ClassId,
        name: &PhpStr,
    ) -> Result<bool, Thrown> {
        if self.lookup_method(cls, b"__get").is_some() {
            if let Some(h) = &obj {
                if let Some(m) = self.magic(h, cls, b"__isset", name) {
                    let arg = vec![Value::Str(name.clone())];
                    let r = self.with_guard(h, true, b"__isset", name, |vm| {
                        vm.call_sync(&m, Some(h.clone()), cls, arg)
                    })?;
                    return Ok(rhp_values::conv::to_bool(&deref(&r)));
                }
            }
            return Ok(true);
        }
        if let Some(h) = obj {
            if h.borrow().is_lazy_uninit() {
                let inst = self.lazy_init(&h)?;
                // Only `obj->properties`, the dynamic ones.
                let found = inst.borrow().props().contains_key(name);
                return Ok(found && self.decl_prop_key(cls, name).is_none());
            }
        }
        Ok(false)
    }

    /// The object and hidden method a callable pair names, if it does
    /// ([`Vm::public_method_name`]).
    pub(crate) fn hidden_callable(
        &self,
        callable: &Value,
    ) -> Option<(ObjectHandle, ResolvedMethod)> {
        let Value::Array(a) = callable else {
            return None;
        };
        let (Some(o), Some(n)) = (a.get(&ArrayKey::Int(0)), a.get(&ArrayKey::Int(1))) else {
            return None;
        };
        let (Value::Object(h), Value::Str(n)) = (deref(o), deref(n)) else {
            return None;
        };
        let cls = h.borrow().class;
        let m = self.lookup_method(cls, n.as_bytes())?;
        let name = m.proto.name.as_bytes();
        (self.public_method_name(m.defining_class, name) != name).then_some((h, m))
    }

    /// The public name of [`Vm::hidden_callable`].
    fn hidden_method_name(&self, callable: &Value) -> Option<Value> {
        let (_, m) = self.hidden_callable(callable)?;
        let name = m.proto.name.as_bytes();
        Some(Value::str(self.public_method_name(m.defining_class, name)))
    }

    /// ReflectionProperty::isWritable: `(class, name, object, scope)`.
    fn prop_writable(&mut self, args: &[Value]) -> Result<bool, Thrown> {
        let t = self.access_target(args)?;
        let magic = |vm: &Self| vm.lookup_method(t.cls, b"__set").is_some();
        let Some(prop) = &t.prop else {
            let e = self.class(t.cls);
            let none = e.kind == ClassKind::Enum || e.flags.is_readonly || e.flags.no_dynamic;
            return Ok(!none || magic(self));
        };
        let scope = self.access_scope(args)?;
        if !self.access_visible(prop.vis, prop.decl, scope) {
            return Ok(!prop.is_static() && magic(self));
        }
        if !self.access_visible(prop.set_vis.unwrap_or(prop.vis), prop.decl, scope) {
            return Ok(false);
        }
        if prop.virt {
            return Ok(match prop.hooks {
                Some((_, set)) => set,
                None => !prop.readonly,
            });
        }
        let (true, Some(mut h), Some(key)) = (prop.readonly, t.obj.clone(), &prop.key) else {
            return Ok(true);
        };
        if !h.borrow().props().contains_key(key) && self.lazy_slot(&h, Some(key)) {
            h = self.lazy_props_object(&h)?;
        }
        let b = h.borrow();
        // A slot __clone() may still write once is IS_PROP_REINITABLE.
        Ok(!b.props().contains_key(key)
            || self
                .readonly_reinit
                .get(&b.id)
                .is_some_and(|(_, keys)| keys.contains(key)))
    }

    /// Find the compiled declaration of property `name` of class `cid`
    /// (searching its traits for a trait-imported one). The last field is
    /// the class or trait that declares it.
    fn find_prop_meta(&self, cid: ClassId, name: &[u8]) -> Option<(DeclMeta, bool, bool, ClassId)> {
        let p = &self.classes[cid as usize].proto;
        if let Some(pp) = p.props.iter().find(|pp| pp.name.as_bytes() == name) {
            return Some((
                pp.meta.clone(),
                pp.promoted,
                !matches!(pp.default, rhp_bytecode::PropDefaultProto::None),
                cid,
            ));
        }
        if let Some(sp) = p.static_props.iter().find(|sp| sp.name.as_bytes() == name) {
            return Some((sp.meta.clone(), false, sp.has_default, cid));
        }
        for &t in self.classes[cid as usize].traits.iter() {
            if let Some(r) = self.find_prop_meta(t, name) {
                return Some(r);
            }
        }
        None
    }

    /// [`Vm::find_prop_meta`] for a class constant or enum case.
    fn find_const_meta(&self, cid: ClassId, name: &[u8]) -> Option<(DeclMeta, bool, ClassId)> {
        let p = &self.classes[cid as usize].proto;
        if let Some(c) = p.constants.iter().find(|c| c.name.as_bytes() == name) {
            return Some((c.meta.clone(), c.is_final, cid));
        }
        if let Some(c) = p.enum_cases.iter().find(|c| c.name.as_bytes() == name) {
            return Some((c.meta.clone(), false, cid));
        }
        for &t in self.classes[cid as usize].traits.iter() {
            if let Some(r) = self.find_const_meta(t, name) {
                return Some(r);
            }
        }
        None
    }

    /// A property's default value, evaluating a pending initializer
    /// (`public E $e = E::A;`) in the declaring class's scope without
    /// storing it.
    fn prop_default(&mut self, cid: ClassId, name: &[u8]) -> Result<Value, Thrown> {
        let e = &self.classes[cid as usize];
        let pname = PhpStr::from_bytes(name);
        let (thunk, decl) = if let Some(key) = self.decl_prop_key(cid, &pname) {
            let pe = &e.props[&key];
            match &pe.init {
                Some(t) => (t.clone(), pe.declaring_class),
                None => return Ok(pe.default.clone()),
            }
        } else if let Some(sp) = e.static_props.get(name) {
            match &sp.init {
                Some(t) => (t.clone(), sp.declaring_class),
                None => return Ok(deref(&sp.default.borrow())),
            }
        } else {
            return Ok(Value::Null);
        };
        self.run_init_thunk(&thunk, decl)
    }

    pub(crate) fn prop_info(&self, cid: ClassId, name: &[u8]) -> Value {
        let e = &self.classes[cid as usize];
        let pname = PhpStr::from_bytes(name);
        // (declaring class, visibility, set visibility, type, readonly, static, default)
        let found = if let Some(key) = self.decl_prop_key(cid, &pname) {
            let pe = &e.props[&key];
            Some((
                pe.declaring_class,
                pe.visibility,
                pe.set_visibility,
                pe.ty.clone(),
                pe.readonly,
                false,
                if pe.init.is_some() {
                    Value::Null
                } else {
                    pe.default.clone()
                },
            ))
        } else if let Some(ty) = self.enum_prop_type(cid, name) {
            // public protected(set) readonly
            Some((
                cid,
                Visibility::Public,
                Some(Visibility::Protected),
                Some(Rc::new(ty)),
                true,
                false,
                Value::Null,
            ))
        } else {
            e.static_props.get(name).map(|sp| {
                (
                    sp.declaring_class,
                    sp.visibility,
                    sp.set_visibility,
                    sp.ty.clone(),
                    false,
                    true,
                    deref(&sp.default.borrow()),
                )
            })
        };
        let Some((decl, vis, setvis, ty, readonly, is_static, default)) = found else {
            return Value::Null;
        };
        // A parent's private property is not visible from the child.
        if vis == Visibility::Private && decl != cid {
            return Value::Null;
        }
        let (meta, promoted, has_default_decl, _) =
            self.find_prop_meta(decl, name).unwrap_or_default();
        let internal = self.is_internal_class(decl);
        let mut a = PhpArray::new();
        put(&mut a, "name", s(name));
        put(
            &mut a,
            "class",
            s(self.classes[decl as usize].name.as_bytes()),
        );
        put(&mut a, "static", Value::Bool(is_static));
        put(&mut a, "vis", Value::Int(vis_flag(vis)));
        let mut mods = vis_flag(vis);
        if is_static {
            mods |= 16;
            if e.static_props.get(name).is_some_and(|sp| sp.is_final) {
                mods |= 32;
            }
        }
        if readonly {
            mods |= 128;
        }
        match setvis {
            Some(Visibility::Private) => mods |= 4096,
            Some(Visibility::Protected) => mods |= 2048,
            _ => {}
        }
        let mut hooks = PhpArray::new();
        // getSettableType()'s own type: `never` without a way to write it,
        // else the set hook's parameter type.
        let mut settable: Option<Option<TypeHint>> = None;
        if let Some(pe) = self
            .decl_prop_key(cid, &pname)
            .and_then(|k| e.props.get(&k))
        {
            if pe.virt {
                mods |= 512;
            }
            if pe.is_abstract {
                mods |= 64;
            }
            if pe.is_final {
                mods |= 32;
            }
            for (kind, h) in pe
                .declared_hooks()
                .iter()
                .flat_map(|h| h.iter().enumerate())
            {
                if h.is_some() {
                    hooks.push(s(if kind == 0 { b"get" } else { b"set" }));
                }
            }
            match pe.declared_hooks().map(|h| &**h) {
                Some([_, Some(set)]) => {
                    settable = Some(set.proto.params.first().and_then(|p| p.type_hint.clone()));
                }
                Some([_, None]) if pe.virt => {
                    settable = Some(Some(TypeHint {
                        nullable: false,
                        intersection: false,
                        kinds: vec![TypeKind::Never],
                        groups: Vec::new(),
                        group_pos: Vec::new(),
                        explicit_null: false,
                    }));
                }
                _ => {}
            }
        }
        put(&mut a, "hooks", Value::Array(hooks));
        put(&mut a, "modifiers", Value::Int(mods));
        put(&mut a, "readonly", Value::Bool(readonly));
        put(&mut a, "promoted", Value::Bool(promoted));
        let own = self.classes[decl as usize]
            .proto
            .props
            .iter()
            .any(|pp| pp.name.as_bytes() == name)
            || self.classes[decl as usize]
                .proto
                .static_props
                .iter()
                .any(|sp| sp.name.as_bytes() == name);
        let ctx = own.then_some(decl).and_then(|c| self.known_scope(c));
        put(
            &mut a,
            "type",
            match &ty {
                Some(t) => self.type_desc(t, ctx),
                None => Value::Null,
            },
        );
        if let Some(t) = settable {
            let t = t.map_or(Value::Null, |t| self.type_desc(&t, ctx));
            put(&mut a, "settable", t);
        }
        // property_get_default: an untyped property always has a (null)
        // default, a promoted one too; a typed one only when declared with
        // an initializer. A virtual one has no slot.
        let created = self
            .decl_prop_key(cid, &pname)
            .is_some_and(|k| self.set_by_create_object(&e.props[&k]));
        let has_default =
            mods & 512 == 0 && !created && (ty.is_none() || has_default_decl && !promoted);
        put(&mut a, "hasDefault", Value::Bool(has_default));
        let pending = if is_static {
            e.static_props.get(name).is_some_and(|sp| sp.init.is_some())
        } else {
            self.decl_prop_key(cid, &pname)
                .is_some_and(|k| e.props[&k].init.is_some())
        };
        put(&mut a, "pending", Value::Bool(has_default && pending));
        // php updates a static's value, not its default table entry.
        if let (true, Some(t)) = (has_default && (pending || is_static), &meta.default_text) {
            put(&mut a, "defaultAst", Value::Str(t.clone()));
        }
        put(
            &mut a,
            "default",
            if has_default { default } else { Value::Null },
        );
        put(
            &mut a,
            "doc",
            if internal {
                Value::Bool(false)
            } else {
                opt_str(&meta.doc_comment)
            },
        );
        let owner = self.classes[decl as usize].name.clone();
        put(
            &mut a,
            "attrs",
            self.attrs_desc(&meta.attributes, T_PROPERTY, |i| {
                let mut k = PhpArray::new();
                k.push(s(b"prop"));
                k.push(Value::Str(owner.clone()));
                k.push(s(name));
                k.push(Value::Int(i as i64));
                Value::Array(k)
            }),
        );
        Value::Array(a)
    }

    fn const_info(&mut self, cid: ClassId, name: &[u8]) -> Result<Value, Thrown> {
        let Some(c) = self.classes[cid as usize].constants.get(name).cloned() else {
            return Ok(Value::Null);
        };
        let decl = c.declaring_class;
        if decl != cid
            && matches!(c.visibility, Visibility::Private)
            && !self.classes[cid as usize].traits.contains(&decl)
        {
            return Ok(Value::Null);
        }
        let (meta, is_final, _) = self.find_const_meta(decl, name).unwrap_or_default();
        let is_case = self.classes[decl as usize]
            .proto
            .enum_cases
            .iter()
            .any(|ec| ec.name.as_bytes() == name);
        let internal = self.is_internal_class(decl);
        let mut a = PhpArray::new();
        put(&mut a, "name", s(name));
        put(
            &mut a,
            "class",
            s(self.classes[decl as usize].name.as_bytes()),
        );
        let of = self.classes[cid as usize].name.clone();
        put(&mut a, "of", Value::Str(of));
        put(&mut a, "vis", Value::Int(vis_flag(c.visibility)));
        let mut mods = vis_flag(c.visibility);
        // A case is public only (ZEND_CLASS_CONST_IS_CASE is not final).
        if is_final {
            mods |= 32;
        }
        put(&mut a, "modifiers", Value::Int(mods));
        put(&mut a, "final", Value::Bool(is_final));
        put(&mut a, "case", Value::Bool(is_case));
        put(
            &mut a,
            "type",
            match &c.ty {
                Some(t) => self.type_desc(t, self.known_scope(decl)),
                None => Value::Null,
            },
        );
        put(
            &mut a,
            "doc",
            if internal {
                Value::Bool(false)
            } else {
                opt_str(&meta.doc_comment)
            },
        );
        let owner = self.classes[decl as usize].name.clone();
        put(
            &mut a,
            "attrs",
            self.attrs_desc(&meta.attributes, T_CLASS_CONST, |i| {
                let mut k = PhpArray::new();
                k.push(s(b"const"));
                k.push(Value::Str(owner.clone()));
                k.push(s(name));
                k.push(Value::Int(i as i64));
                Value::Array(k)
            }),
        );
        Ok(Value::Array(a))
    }

    /// Whether the value a prelude class declares for `pe` is one that php's
    /// `create_object` sets, so that php's class has no default for it.
    fn set_by_create_object(&self, pe: &crate::classes::PropEntry) -> bool {
        pe.has_handlers()
            && self
                .class(pe.declaring_class)
                .handlers
                .is_some_and(|t| t.write_fetch.is_some())
    }

    /// `getDefaultProperties()` (statics first) / `get_class_vars()`
    /// (`vars` = true: instance first, visibility-filtered by the caller).
    fn default_props(&self, cid: ClassId, vars: bool) -> Value {
        let order = self.prop_order_ex(cid, vars);
        let scope = self.stack.last().and_then(|f| f.defining_class);
        let mut statics = PhpArray::new();
        let mut inst = PhpArray::new();
        for (name, decl, is_static) in order {
            let vis = self.prop_vis(decl, &name, is_static);
            if vis.is_none() {
                continue;
            }
            if vars {
                let ok = match vis {
                    Some(Visibility::Public) => true,
                    Some(Visibility::Protected) => scope.is_some_and(|sc| {
                        self.classes[sc as usize].ancestors.contains(&decl)
                            || self.classes[decl as usize].ancestors.contains(&sc)
                    }),
                    _ => scope == Some(decl),
                };
                if !ok {
                    continue;
                }
            }
            let e = &self.classes[cid as usize];
            // A typed property without a default is uninitialized:
            // get_class_vars lists it as null, getDefaultProperties skips it.
            if is_static {
                if let Some(sp) = e.static_props.get(name.as_bytes()) {
                    let uninit = sp.ty.is_some()
                        && !self
                            .find_prop_meta(sp.declaring_class, name.as_bytes())
                            .is_some_and(|(_, _, has, _)| has);
                    if uninit && !vars {
                        continue;
                    }
                    statics.insert(
                        ArrayKey::from_php_str(&name),
                        if uninit {
                            Value::Null
                        } else {
                            deref(&sp.default.borrow())
                        },
                    );
                }
            } else if let Some(key) = self.decl_prop_key(cid, &name) {
                let pe = &e.props[&key];
                if pe.virt {
                    continue; // no default table slot
                }
                let v = if pe.starts_uninit() || self.set_by_create_object(pe) {
                    if !vars {
                        continue;
                    }
                    Value::Null
                } else {
                    pe.default.clone()
                };
                inst.insert(ArrayKey::from_php_str(&name), v);
            }
        }
        let (first, second) = if vars {
            (inst, statics)
        } else {
            (statics, inst)
        };
        let mut out = first;
        for (k, v) in second.iter() {
            out.insert(k.clone(), v.clone());
        }
        Value::Array(out)
    }

    /// Attribute descriptors: `[name, target, repeated, key]` where `key`
    /// locates the attribute again for `attr_args`.
    fn attrs_desc(
        &self,
        attrs: &[AttributeProto],
        target: i64,
        key: impl Fn(usize) -> Value,
    ) -> Value {
        let mut out = PhpArray::new();
        for (i, at) in attrs.iter().enumerate() {
            let repeated = attrs
                .iter()
                .filter(|o| o.name.as_bytes().eq_ignore_ascii_case(at.name.as_bytes()))
                .count()
                > 1;
            let mut d = PhpArray::new();
            d.push(Value::Str(at.name.clone()));
            d.push(Value::Int(target));
            d.push(Value::Bool(repeated));
            d.push(key(i));
            d.push(match &at.validation_error {
                Some(e) => Value::Str(e.clone()),
                None => Value::Null,
            });
            out.push(Value::Array(d));
        }
        Value::Array(out)
    }

    /// Evaluate an attribute's argument array; `args[0]` is its key
    /// (`[kind, owner…, index]`).
    fn attr_args(&mut self, args: &[Value]) -> Result<Value, Thrown> {
        let Some((at, scope, unit)) = self.attr_lookup(&arg(args, 0))? else {
            return Ok(Value::Array(PhpArray::new()));
        };
        self.attr_eval_args(&at, scope, unit)
    }

    /// `ReflectionAttribute::__toString()`'s arguments: `[name, is_ast,
    /// value or exported text]` each.
    fn attr_show(&mut self, args: &[Value]) -> Result<Value, Thrown> {
        let mut out = PhpArray::new();
        let Some((at, _, _)) = self.attr_lookup(&arg(args, 0))? else {
            return Ok(Value::Array(out));
        };
        for (name, show) in &at.arg_show {
            let mut a = PhpArray::new();
            a.push(name.clone().map_or(Value::Null, Value::Str));
            match show {
                rhp_bytecode::AttrArgShow::Value(v) => {
                    a.push(Value::Bool(false));
                    a.push(v.clone());
                }
                rhp_bytecode::AttrArgShow::Ast(t) => {
                    a.push(Value::Bool(true));
                    a.push(Value::Str(t.clone()));
                }
            }
            out.push(Value::Array(a));
        }
        Ok(Value::Array(out))
    }

    fn attr_eval_args(
        &mut self,
        at: &AttributeProto,
        scope: Option<ClassId>,
        unit: UnitId,
    ) -> Result<Value, Thrown> {
        match &at.args {
            None => Ok(Value::Array(PhpArray::new())),
            Some(ConstInitProto::Const(v)) => Ok(v.clone()),
            Some(ConstInitProto::Thunk(proto)) => {
                let f = UnitFn {
                    proto: proto.clone(),
                    unit,
                };
                self.run_proto_sync(f, None, scope, scope, Vec::new(), None)
            }
        }
    }

    /// `ReflectionAttribute::newInstance()`'s last step
    /// (zend_get_attribute_object): with a dummy frame standing for the
    /// attribute's file, line and `strict_types` as the caller, evaluate the
    /// arguments and run object_init_with_constructor for class `args[1]`.
    fn attr_new(&mut self, args: &[Value]) -> Result<Value, Thrown> {
        let Some((at, scope, unit)) = self.attr_lookup(&arg(args, 0))? else {
            return Ok(Value::Null);
        };
        let cls = arg_bytes(args, 1);
        let mut p = FunctionProto::new(PhpStr::from(""));
        p.debug.file = at.file.clone();
        p.debug.lines = vec![(0, at.line)];
        p.strict_types = at.strict_types;
        p.flags.insert(rhp_bytecode::ProtoFlags::CALL_SITE);
        let base = self.stack.len();
        self.stack
            .push(crate::Frame::new(Rc::new(p), unit, rhp_bytecode::Reg::MAX));
        let r = self.attr_construct(&at, scope, unit, &cls, base);
        // Errors get their file, line and trace while the frame is there.
        let r = r.map_err(|t| self.materialize(t, None));
        self.stack.truncate(base);
        r
    }

    fn attr_construct(
        &mut self,
        at: &AttributeProto,
        scope: Option<ClassId>,
        unit: UnitId,
        cls: &[u8],
        top: usize,
    ) -> Result<Value, Thrown> {
        let argv = self.attr_eval_args(at, scope, unit)?;
        let cid = self.resolve_class_by_name(cls)?;
        let entry = self.class(cid);
        if entry.kind != ClassKind::Class || entry.flags.is_abstract {
            let what = if entry.flags.is_abstract {
                "abstract class"
            } else {
                match entry.kind {
                    ClassKind::Enum => "enum",
                    ClassKind::Interface => "interface",
                    ClassKind::Trait => "trait",
                    ClassKind::Class => "class",
                }
            };
            return Err(Thrown::error(
                "Error",
                format!(
                    "Cannot instantiate {what} {}",
                    lossless(entry.name.as_bytes())
                ),
            ));
        }
        self.update_class_constants(cid)?;
        let obj = self.new_object(cid);
        self.check_ctor_access(top, cid)?;
        let (argv, named) = self.split_call_args(argv)?;
        match self.lookup_method(cid, b"__construct") {
            Some(m) => {
                let argv = self.place_named_args(
                    &m.proto,
                    (Some(m.defining_class), Some(&obj)),
                    argv,
                    named,
                )?;
                let strict = self.caller_strict();
                self.call_sync_mode(&m, Some(obj.clone()), cid, argv, Some(strict))?;
            }
            None => {
                if let Some((name, _)) = named.first() {
                    return Err(Thrown::error(
                        "Error",
                        format!("Unknown named parameter ${}", lossless(name.as_bytes())),
                    ));
                }
            }
        }
        Ok(Value::Object(obj))
    }

    /// The attribute a `[kind, owner…, index]` key names, with the class
    /// scope and unit its arguments evaluate in.
    fn attr_lookup(
        &mut self,
        key: &Value,
    ) -> Result<Option<(AttributeProto, Option<ClassId>, UnitId)>, Thrown> {
        let Value::Array(key) = key else {
            return Ok(None);
        };
        let mut k: Vec<Value> = key.values().cloned().collect();
        // A forged key (the prelude's helpers are callable from PHP) must
        // not index out of bounds.
        if k.len() < 4 {
            k.resize(4, Value::Null);
        }
        let kind = rhp_values::conv::to_string_bytes(&k[0]);
        let idx_of = |v: &Value| rhp_values::conv::to_int(v) as usize;
        // (attribute, scope class, unit)
        let found: Option<(AttributeProto, Option<ClassId>, UnitId)> = match kind.as_slice() {
            b"class" => {
                let cid = self.resolve_class_by_name(&rhp_values::conv::to_string_bytes(&k[1]))?;
                self.classes[cid as usize]
                    .proto
                    .meta
                    .attributes
                    .get(idx_of(&k[2]))
                    .cloned()
                    .map(|a| (a, Some(cid), self.classes[cid as usize].unit))
            }
            b"prop" | b"const" => {
                let cid = self.resolve_class_by_name(&rhp_values::conv::to_string_bytes(&k[1]))?;
                let name = rhp_values::conv::to_string_bytes(&k[2]);
                // A trait member's thunks run in the trait's unit.
                let meta = if kind == b"prop" {
                    self.find_prop_meta(cid, &name).map(|m| (m.0, m.3))
                } else {
                    self.find_const_meta(cid, &name).map(|m| (m.0, m.2))
                };
                meta.and_then(|(m, owner)| {
                    let a = m.attributes.get(idx_of(&k[3])).cloned()?;
                    Some((a, Some(cid), self.classes[owner as usize].unit))
                })
            }
            b"gconst" => {
                let name = rhp_values::conv::to_string_bytes(&k[1]);
                self.const_attrs.get(&name).and_then(|c| {
                    let a = c.attrs.get(idx_of(&k[2])).cloned()?;
                    Some((a, None, c.unit))
                })
            }
            b"fn" | b"param" => {
                let sub = self.fn_subject(&k[1])?;
                let scope = match &sub {
                    Some(FnSubject::Method { m, .. }) => Some(m.defining_class),
                    Some(FnSubject::Closure { cd, .. }) => cd.bound_class,
                    _ => None,
                };
                let unit = sub.as_ref().map_or(0, |s| self.subject_unit(s));
                let proto = sub.as_ref().and_then(|s| self.subject_proto(s));
                proto
                    .and_then(|p| {
                        if kind == b"fn" {
                            p.meta.attributes.get(idx_of(&k[2])).cloned()
                        } else {
                            p.params
                                .get(idx_of(&k[2]))
                                .and_then(|pi| pi.attributes.get(idx_of(&k[3])).cloned())
                        }
                    })
                    .map(|a| (a, scope, unit))
            }
            _ => None,
        };
        Ok(found)
    }

    /// Resolve a function locator: a function name, a Closure, or a
    /// `[class|object, method]` pair.
    pub(crate) fn fn_subject(&mut self, loc: &Value) -> Result<Option<FnSubject>, Thrown> {
        Ok(match loc {
            // A `Class::method` string (a Closure::fromCallable() target).
            Value::Str(n) if n.as_bytes().windows(2).any(|w| w == b"::") => {
                let b = n.as_bytes();
                let at = b.windows(2).position(|w| w == b"::").unwrap_or(0);
                let mut pair = PhpArray::new();
                pair.push(Value::str(&b[..at]));
                pair.push(Value::str(&b[at + 2..]));
                self.fn_subject(&Value::Array(pair))?
            }
            Value::Str(n) => {
                let name = n.as_bytes();
                let name = name.strip_prefix(b"\\").unwrap_or(name);
                if let Some(&i) = self.fn_names.get(&lc(name)) {
                    Some(FnSubject::Func(self.functions[i].clone()))
                } else if crate::calls::user_visible_builtin(name) {
                    rhp_builtins::lookup_lc(lossless(&lc(name)).as_ref())
                        .map(|b| FnSubject::Builtin(b.name))
                } else {
                    None
                }
            }
            Value::Closure(cd) => match &cd.wrapped {
                Some(w) => {
                    let mut w = (**w).clone();
                    // `$closure->__invoke(...)`: the closure's own function.
                    if let Some(inner) = rhp_builtins::zend::closures::closure_invoke_of(&w) {
                        w = inner;
                    }
                    let public = self.hidden_method_name(&w);
                    let instance_form = public.is_some();
                    // `self::m(...)`: the class the closure was made in.
                    if let Value::Array(a) = &mut w {
                        if let Some(name) = public {
                            a.insert(ArrayKey::Int(1), name);
                        }
                        let named = match a.get(&ArrayKey::Int(0)) {
                            Some(Value::Str(n)) => {
                                match n.as_bytes().to_ascii_lowercase().as_slice() {
                                    b"self" => cd.bound_class,
                                    b"static" => cd.bound_static.or(cd.bound_class),
                                    b"parent" => {
                                        cd.bound_class.and_then(|c| self.classes[c as usize].parent)
                                    }
                                    _ => None,
                                }
                            }
                            _ => None,
                        };
                        if let Some(c) = named {
                            let n = self.classes[c as usize].name.clone();
                            a.insert(ArrayKey::Int(0), Value::Str(n));
                        }
                    }
                    // `Closure::fromCallable($invokable)`: its `__invoke`.
                    if let Value::Object(_) = &w {
                        let mut pair = PhpArray::new();
                        pair.push(w);
                        pair.push(Value::str("__invoke"));
                        w = Value::Array(pair);
                    }
                    if let Value::Str(n) = &w {
                        let b = n.as_bytes();
                        if let Some(at) = b.windows(2).position(|x| x == b"::") {
                            let mut pair = PhpArray::new();
                            pair.push(Value::str(&b[..at]));
                            pair.push(Value::str(&b[at + 2..]));
                            w = Value::Array(pair);
                        }
                    }
                    match self.fn_subject(&w)? {
                        // (The class declares it static.)
                        Some(FnSubject::Method { class, mut m }) if instance_form => {
                            m.is_static = false;
                            Some(FnSubject::Method { class, m })
                        }
                        Some(sub) => Some(sub),
                        None => self.trampoline_subject(cd, &w),
                    }
                }
                None => self
                    .closures
                    .get(cd.fnidx as usize)
                    .map(|f| FnSubject::Closure {
                        cd: cd.clone(),
                        proto: f.proto.clone(),
                    }),
            },
            Value::Array(a) if a.len() == 3 => {
                // [class, property, "get"|"set"]: a property hook.
                let v: Vec<Value> = a.values().map(deref).collect();
                let n = rhp_values::conv::to_string_bytes(&v[0]);
                let Ok(cid) = self.resolve_class_by_name(&n) else {
                    return Ok(None);
                };
                let pname = PhpStr::from_bytes(rhp_values::conv::to_string_bytes(&v[1]));
                let kind = usize::from(rhp_values::conv::to_string_bytes(&v[2]) == b"set");
                self.decl_prop_key(cid, &pname)
                    .and_then(|k| self.classes[cid as usize].props.get(&k))
                    .and_then(|pe| pe.declared_hooks())
                    .and_then(|h| h[kind].clone())
                    .map(|m| FnSubject::Method {
                        class: m.defining_class,
                        m,
                    })
            }
            Value::Array(a) => {
                let v: Vec<Value> = a.values().map(deref).collect();
                if v.len() != 2 {
                    return Ok(None);
                }
                let cid = match &v[0] {
                    Value::Object(h) => h.borrow().class,
                    other => {
                        let n = rhp_values::conv::to_string_bytes(other);
                        match self.resolve_class_by_name(&n) {
                            Ok(c) => c,
                            Err(_) => return Ok(None),
                        }
                    }
                };
                let mname = rhp_values::conv::to_string_bytes(&v[1]);
                if mname.starts_with(b"$") {
                    return Ok(self
                        .hook_method(cid, &mname)
                        .map(|(m, _)| FnSubject::Method {
                            class: m.defining_class,
                            m,
                        }));
                }
                match self.lookup_method(cid, &mname) {
                    // An engine-internal helper of a prelude class is not a
                    // user-visible method.
                    Some(m) if self.hidden_method(m.defining_class, m.proto.name.as_bytes()) => {
                        None
                    }
                    Some(m) => Some(FnSubject::Method { class: cid, m }),
                    None => self
                        .enum_builtin_names(cid)
                        .into_iter()
                        .find(|n| n.as_bytes().eq_ignore_ascii_case(&mname))
                        .map(|name| FnSubject::EnumBuiltin { class: cid, name }),
                }
            }
            _ => None,
        })
    }

    /// The property hook a hook's own name (`$prop::get`) names in class
    /// `cid`, with the property's visibility.
    pub(crate) fn hook_method(
        &self,
        cid: ClassId,
        name: &[u8],
    ) -> Option<(ResolvedMethod, Visibility)> {
        let rest = name.strip_prefix(b"$")?;
        let (prop, kind) = match rest.split_at(rest.len().checked_sub(5)?) {
            (p, b"::get") => (p, 0),
            (p, b"::set") => (p, 1),
            _ => return None,
        };
        let key = self.decl_prop_key(cid, &PhpStr::from_bytes(prop))?;
        let pe = self.classes[cid as usize].props.get(&key)?;
        let m = pe.declared_hooks()?[kind].clone()?;
        Some((m, pe.visibility))
    }

    /// What two closures must share for a ReflectionMethod of one's
    /// `__invoke()` to invoke the other (reflection_method_invoke): the
    /// code, or the scope and name of a fake closure.
    fn closure_identity(&mut self, closure: &Value) -> Result<(usize, usize, Vec<u8>), Thrown> {
        let scope = |c: ClassId| c as usize + 1;
        Ok(match self.fn_subject(closure)? {
            Some(FnSubject::Closure { proto, .. }) => (Rc::as_ptr(&proto) as usize, 0, Vec::new()),
            Some(FnSubject::Func(f)) => (0, 0, lc(f.proto.name.as_bytes())),
            Some(FnSubject::Builtin(n)) => (0, 0, n.as_bytes().to_vec()),
            Some(FnSubject::Method { m, .. }) => {
                (0, scope(m.defining_class), lc(m.proto.name.as_bytes()))
            }
            Some(FnSubject::EnumBuiltin { class, name }) => (0, scope(class), lc(name.as_bytes())),
            Some(FnSubject::Trampoline { class, name, .. }) => (0, scope(class), lc(&name)),
            None => (0, 0, Vec::new()),
        })
    }

    pub(crate) fn subject_proto(&self, sub: &FnSubject) -> Option<Rc<FunctionProto>> {
        match sub {
            FnSubject::Func(f) => Some(f.proto.clone()),
            FnSubject::Method { m, .. } => Some(m.proto.clone()),
            FnSubject::Closure { proto, .. } => Some(proto.clone()),
            FnSubject::Builtin(_)
            | FnSubject::EnumBuiltin { .. }
            | FnSubject::Trampoline { .. } => None,
        }
    }

    /// The unit a user function's nested thunks (parameter defaults,
    /// attribute arguments) run in.
    pub(crate) fn subject_unit(&self, sub: &FnSubject) -> UnitId {
        match sub {
            FnSubject::Func(f) => f.unit,
            FnSubject::Method { m, .. } => m.unit,
            FnSubject::Closure { cd, .. } => self.closures[cd.fnidx as usize].unit,
            FnSubject::Builtin(_)
            | FnSubject::EnumBuiltin { .. }
            | FnSubject::Trampoline { .. } => 0,
        }
    }

    /// The stub row of an internal function (native or prelude) or of a
    /// built-in class's method.
    pub(crate) fn subject_stub_sig(&self, sub: &FnSubject) -> Option<StubSig> {
        match sub {
            FnSubject::Builtin(name) => sigs::function(name.as_bytes()).map(StubSig::of_fn),
            FnSubject::Func(f) if f.proto.is_internal() => {
                sigs::function(f.proto.name.as_bytes()).map(StubSig::of_fn)
            }
            FnSubject::Method { m, .. } if self.is_internal_class(m.defining_class) => {
                sigs::method(
                    self.classes[m.defining_class as usize].name.as_bytes(),
                    self.public_method_name(m.defining_class, m.proto.name.as_bytes()),
                )
                .map(|m| StubSig {
                    ret: m.ret,
                    tentative: m.tentative(),
                    deprecated: m.deprecated(),
                    params: m.params,
                })
            }
            _ => None,
        }
    }

    fn subject_stub(&self, sub: &FnSubject) -> Option<&'static [sigs::Param]> {
        self.subject_stub_sig(sub).map(|s| s.params)
    }

    /// A stub default's value (zend_get_default_from_internal_arg_info).
    pub(crate) fn stub_default(&mut self, text: &str) -> Result<Value, Thrown> {
        crate::stub_default::eval(text, &mut |n| match n {
            crate::stub_default::Name::Const(c) => {
                let c = c.trim_start_matches('\\');
                rhp_builtins::Host::const_fetch_deprecation(self, c.as_bytes())?;
                self.constants
                    .get(c.as_bytes())
                    .cloned()
                    .ok_or_else(|| Thrown::error("Error", format!("Undefined constant \"{c}\"")))
            }
            crate::stub_default::Name::ClassConst(c, k) => {
                let c = c.trim_start_matches('\\');
                let cid = self.resolve_class_by_name(c.as_bytes())?;
                self.class_const_value(cid, k.as_bytes(), c.as_bytes(), false)?
                    .ok_or_else(|| Thrown::error("Error", format!("Undefined constant {c}::{k}")))
            }
        })
    }

    fn param_default(&mut self, sub: &FnSubject, idx: usize) -> Result<Value, Thrown> {
        if let Some(ps) = self.subject_stub(sub) {
            return match ps.get(idx).and_then(sigs::Param::default) {
                Some(text) => self.stub_default(text),
                None => Ok(Value::Null),
            };
        }
        let Some(proto) = self.subject_proto(sub) else {
            return Ok(Value::Null);
        };
        let Some(p) = proto.params.get(idx) else {
            return Ok(Value::Null);
        };
        match &p.default {
            Some(rhp_bytecode::ParamDefault::Const(k)) => Ok(proto.consts[*k as usize].clone()),
            _ => match &p.default_thunk {
                Some(t) => {
                    let scope = match sub {
                        FnSubject::Method { m, .. } => Some(m.defining_class),
                        FnSubject::Closure { cd, .. } => cd.bound_class,
                        _ => None,
                    };
                    let f = UnitFn {
                        proto: t.clone(),
                        unit: self.subject_unit(sub),
                    };
                    self.run_proto_sync(f, None, scope, scope, Vec::new(), None)
                }
                None => Ok(Value::Null),
            },
        }
    }

    pub(crate) fn fn_info(&self, sub: &FnSubject) -> Value {
        let mut a = PhpArray::new();
        let (proto, internal) = match sub {
            FnSubject::Builtin(name) => return self.builtin_fn_info(name),
            FnSubject::EnumBuiltin { class, name } => return self.enum_builtin_info(*class, name),
            FnSubject::Trampoline {
                cd,
                class,
                name,
                this,
            } => return self.trampoline_info(cd, *class, name, this),
            FnSubject::Func(f) => (f.proto.clone(), f.proto.is_internal()),
            FnSubject::Method { m, .. } => {
                (m.proto.clone(), self.is_internal_class(m.defining_class))
            }
            FnSubject::Closure { proto, .. } => (proto.clone(), false),
        };
        let name: Vec<u8> = match sub {
            FnSubject::Closure { .. } => {
                // php 8.4+: `{closure:scope:line}` (the proto carries it).
                proto.name.as_bytes().to_vec()
            }
            _ => proto.name.as_bytes().to_vec(),
        };
        let (short, ns) = match sub {
            FnSubject::Func(_) => match name.iter().rposition(|&b| b == b'\\') {
                Some(i) => (name[i + 1..].to_vec(), name[..i].to_vec()),
                None => (name.clone(), Vec::new()),
            },
            _ => (name.clone(), Vec::new()),
        };
        // `self` / `parent` in a method's types resolve at compile time when
        // the scope is known (not a trait method, closure or anonymous class).
        let scope_ctx = self.type_scope(sub);
        put(&mut a, "name", s(&name));
        put(&mut a, "short", s(&short));
        put(&mut a, "ns", s(&ns));
        put(&mut a, "internal", Value::Bool(internal));
        let ext = match sub {
            _ if !internal => None,
            FnSubject::Method { m, .. } => self.class_extension(m.defining_class),
            _ => Some(sigs::function(&name).map_or("standard", |f| f.ext)),
        };
        put(
            &mut a,
            "ext",
            ext.map_or(Value::Bool(false), |x| s(x.as_bytes())),
        );
        if internal {
            put(&mut a, "file", Value::Bool(false));
            put(&mut a, "start", Value::Bool(false));
            put(&mut a, "end", Value::Bool(false));
            put(&mut a, "doc", Value::Bool(false));
        } else {
            put(&mut a, "file", Value::Str(proto.debug.file.clone()));
            put(&mut a, "start", Value::Int(proto.meta.start_line as i64));
            put(&mut a, "end", Value::Int(proto.meta.end_line as i64));
            put(&mut a, "doc", opt_str(&proto.meta.doc_comment));
        }
        put(&mut a, "returnsRef", Value::Bool(proto.returns_ref));
        put(&mut a, "generator", Value::Bool(proto.is_generator));
        put(
            &mut a,
            "variadic",
            Value::Bool(proto.params.iter().any(|p| p.variadic)),
        );
        let ret = match &proto.return_type {
            Some(t) => self.type_desc(t, scope_ctx),
            None => Value::Null,
        };
        // A prelude function's or built-in class method's signature is
        // php's, from its stub.
        let stub = self.subject_stub_sig(sub);
        if let Some(st) = &stub {
            let ret = match st.ret {
                "" => Value::Null,
                r => self.stub_type_desc(r, false),
            };
            let (r, t) = if st.tentative {
                (Value::Null, ret)
            } else {
                (ret, Value::Null)
            };
            put(&mut a, "ret", r);
            put(&mut a, "tentative", t);
            put(&mut a, "deprecated", Value::Bool(st.deprecated));
            put(
                &mut a,
                "variadic",
                Value::Bool(st.params.last().is_some_and(sigs::Param::variadic)),
            );
        }
        // Without a stub row, an internal interface method's return type is
        // tentative, except in the interfaces php 8.0 introduced with real
        // types.
        let tentative = internal
            && matches!(sub, FnSubject::Method { m, .. } if m.is_abstract
            && !matches!(
                self.classes[m.defining_class as usize].name.as_bytes(),
                b"Stringable" | b"Throwable" | b"Reflector"
            ));
        if stub.is_some() {
            // (set above)
        } else if tentative {
            put(&mut a, "ret", Value::Null);
            put(&mut a, "tentative", ret);
        } else {
            put(&mut a, "ret", ret);
            put(&mut a, "tentative", Value::Null);
        }
        let mut is_static = proto.is_static;
        match sub {
            FnSubject::Method { m, .. } => {
                is_static = m.is_static;
                put(
                    &mut a,
                    "class",
                    s(self.classes[m.defining_class as usize].name.as_bytes()),
                );
                put(&mut a, "vis", Value::Int(vis_flag(m.visibility)));
                let mut mods = vis_flag(m.visibility);
                if m.is_static {
                    mods |= 16;
                }
                if m.is_final {
                    mods |= 32;
                }
                if m.is_abstract {
                    mods |= 64;
                }
                put(&mut a, "modifiers", Value::Int(mods));
                put(&mut a, "abstract", Value::Bool(m.is_abstract));
                put(&mut a, "final", Value::Bool(m.is_final));
            }
            FnSubject::Closure { cd, proto } => {
                put(&mut a, "closure", Value::Bool(true));
                put(
                    &mut a,
                    "this",
                    match &cd.bound_this {
                        Some(h) => Value::Object(h.clone()),
                        None => {
                            // `$this` captured like a variable.
                            match proto.this_cv {
                                Some(r) if (r as usize) < cd.captures.len() => {
                                    match deref(&cd.captures[r as usize]) {
                                        // (A partially applied method of a
                                        // Closure has that as `$this`.)
                                        o @ (Value::Object(_) | Value::Closure(_)) => o,
                                        _ => Value::Null,
                                    }
                                }
                                _ => Value::Null,
                            }
                        }
                    },
                );
                put(
                    &mut a,
                    "scope",
                    match cd.bound_class {
                        Some(c) => s(self.classes[c as usize].name.as_bytes()),
                        None => Value::Null,
                    },
                );
                put(
                    &mut a,
                    "calledScope",
                    match cd.bound_static.or(cd.bound_class) {
                        Some(c) => s(self.classes[c as usize].name.as_bytes()),
                        None => Value::Null,
                    },
                );
                let mut used = PhpArray::new();
                for i in 0..proto.num_captures as usize {
                    let n = proto
                        .cv_var_names
                        .get(i)
                        .map(|n| n.as_bytes().to_vec())
                        .unwrap_or_default();
                    if n == b"this" || matches!(cd.captures.get(i), Some(Value::Undef)) {
                        continue;
                    }
                    let v = cd
                        .captures
                        .get(i)
                        .map(rhp_values::ops::copy_elem)
                        .unwrap_or(Value::Null);
                    used.insert(ArrayKey::from_bytes(&n), v);
                }
                put(&mut a, "used", Value::Array(used));
            }
            _ => {}
        }
        put(&mut a, "static", Value::Bool(is_static));
        let loc = self.subject_locator(sub);
        let target = match sub {
            FnSubject::Method { .. } => T_METHOD,
            _ => T_FUNCTION,
        };
        let loc2 = loc.clone();
        put(
            &mut a,
            "attrs",
            self.attrs_desc(&proto.meta.attributes, target, move |i| {
                let mut k = PhpArray::new();
                k.push(s(b"fn"));
                k.push(loc2.clone());
                k.push(Value::Int(i as i64));
                Value::Array(k)
            }),
        );
        if let Some(st) = &stub {
            let (params, nreq) = self.stub_params_desc(st.params);
            put(&mut a, "params", Value::Array(params));
            put(&mut a, "nreq", Value::Int(nreq as i64));
            put(&mut a, "loc", loc);
            return Value::Array(a);
        }
        let mut params = PhpArray::new();
        let nreq = proto
            .params
            .iter()
            .rposition(|p| p.default.is_none() && !p.variadic)
            .map(|i| i + 1)
            .unwrap_or(0);
        for (i, p) in proto.params.iter().enumerate() {
            let mut d = PhpArray::new();
            put(
                &mut d,
                "name",
                Value::Str(proto.names[p.name as usize].clone()),
            );
            put(&mut d, "pos", Value::Int(i as i64));
            // php: a parameter with a default before a required one is not
            // optional.
            put(&mut d, "optional", Value::Bool(i >= nreq));
            put(&mut d, "variadic", Value::Bool(p.variadic));
            put(&mut d, "byref", Value::Bool(p.by_ref));
            put(&mut d, "promoted", Value::Bool(p.promoted));
            put(&mut d, "doc", opt_str(&p.doc_comment));
            let has_default = p.default.is_some();
            put(&mut d, "hasDefault", Value::Bool(has_default));
            put(
                &mut d,
                "defaultConst",
                match &p.default_const {
                    // (`self::class` is no ZEND_AST_CLASS_CONST)
                    Some(n) if !n.as_bytes().to_ascii_lowercase().ends_with(b"::class") => {
                        Value::Str(n.clone())
                    }
                    _ => Value::Null,
                },
            );
            if let Some(t) = &p.default_text {
                put(&mut d, "defaultAst", Value::Str(t.clone()));
            }
            put(
                &mut d,
                "type",
                match &p.type_hint {
                    // (a `= null` default made the type nullable already)
                    Some(t) => self.type_desc(t, scope_ctx),
                    None => Value::Null,
                },
            );
            let loc3 = loc.clone();
            put(
                &mut d,
                "attrs",
                self.attrs_desc(&p.attributes, T_PARAMETER, move |j| {
                    let mut k = PhpArray::new();
                    k.push(s(b"param"));
                    k.push(loc3.clone());
                    k.push(Value::Int(i as i64));
                    k.push(Value::Int(j as i64));
                    Value::Array(k)
                }),
            );
            params.push(Value::Array(d));
        }
        put(&mut a, "params", Value::Array(params));
        put(&mut a, "nreq", Value::Int(nreq as i64));
        put(&mut a, "loc", loc);
        Value::Array(a)
    }

    /// A value that `fn_subject` resolves back to `sub`.
    fn subject_locator(&self, sub: &FnSubject) -> Value {
        match sub {
            FnSubject::Func(f) => Value::Str(f.proto.name.clone()),
            FnSubject::Builtin(n) => s(n.as_bytes()),
            FnSubject::EnumBuiltin { class, name } => {
                let mut a = PhpArray::new();
                a.push(Value::Str(self.classes[*class as usize].name.clone()));
                a.push(s(name.as_bytes()));
                Value::Array(a)
            }
            FnSubject::Closure { cd, .. } | FnSubject::Trampoline { cd, .. } => {
                Value::Closure(cd.clone())
            }
            FnSubject::Method { m, .. } => {
                let mut a = PhpArray::new();
                a.push(s(self.classes[m.defining_class as usize].name.as_bytes()));
                a.push(Value::Str(m.proto.name.clone()));
                Value::Array(a)
            }
        }
    }

    /// `Enum::cases()` / `from()` / `tryFrom()`.
    /// php's `common.prototype` of method `lname` as class `r` holds it
    /// (do_inheritance_check_on_method, do_interface_implementation): the
    /// parent's prototype (or the parent's method) for an override, the
    /// shared function's for an inherited one, then the last interface `r`
    /// itself declares (not one inherited through another) that has the
    /// method. Interface methods never get one, nor do inherited ones.
    fn method_prototype(&self, r: ClassId, lname: &[u8]) -> Option<ClassId> {
        let method = |c: ClassId| match lname {
            [b'$', ..] => self.hook_method(c, lname),
            _ => {
                let m = self.classes[c as usize].methods.get(lname)?;
                Some((m.clone(), m.visibility))
            }
        };
        let e = &self.classes[r as usize];
        if e.kind == ClassKind::Interface {
            return None;
        }
        let (m, _) = method(r)?;
        if self.classes[m.defining_class as usize].kind == ClassKind::Interface {
            return None; // the interface's own function, shared
        }
        let mut p = None;
        if let Some(pc) = e.parent {
            if let Some((pm, vis)) = method(pc) {
                if m.defining_class != r {
                    p = self.method_prototype(pc, lname);
                } else if vis != Visibility::Private {
                    let proto = self
                        .method_prototype(pc, lname)
                        .unwrap_or(pm.defining_class);
                    // A constructor only has an abstract one as prototype.
                    let abstract_proto = method(proto).is_some_and(|(m, _)| m.is_abstract);
                    if lname != b"__construct" || abstract_proto {
                        p = Some(proto);
                    }
                }
            }
        }
        // zend_do_implement_interfaces: only the declared interfaces, minus
        // the parent's, get do_interface_implementation.
        let inherited: &[ClassId] = match e.parent {
            Some(pc) => &self.classes[pc as usize].interfaces,
            None => &[],
        };
        for iname in &e.proto.interfaces {
            let Some(&i) = self.class_ids.get(&lc(iname.as_bytes())[..]) else {
                continue;
            };
            if inherited.contains(&i) {
                continue;
            }
            if let Some((im, _)) = method(i) {
                p = Some(im.defining_class);
            }
        }
        p
    }

    /// The `[class or object, name]` a closure wraps, when only `__call`
    /// (an object) or `__callStatic` (a class) answers it.
    fn trampoline_subject(
        &mut self,
        cd: &Rc<rhp_values::ClosureData>,
        w: &Value,
    ) -> Option<FnSubject> {
        let Value::Array(a) = w else { return None };
        let v: Vec<Value> = a.values().map(deref).collect();
        let [target, name] = &v[..] else { return None };
        let (class, this) = match target {
            Value::Object(h) => (h.borrow().class, Some(target.clone())),
            other => (
                self.resolve_class_by_name(&rhp_values::conv::to_string_bytes(other))
                    .ok()?,
                None,
            ),
        };
        let magic: &[u8] = if this.is_none() {
            b"__callStatic"
        } else {
            b"__call"
        };
        self.lookup_method(class, magic)?;
        Some(FnSubject::Trampoline {
            cd: cd.clone(),
            class,
            name: rhp_values::conv::to_string_bytes(name),
            this,
        })
    }

    /// zend_get_call_trampoline_func's function: public, variadic
    /// `mixed ...$arguments`, static for `__callStatic`.
    fn trampoline_info(
        &self,
        cd: &Rc<rhp_values::ClosureData>,
        cid: ClassId,
        name: &[u8],
        this: &Option<Value>,
    ) -> Value {
        let is_static = this.is_none();
        let magic: &[u8] = if is_static {
            b"__callStatic"
        } else {
            b"__call"
        };
        let scope = self
            .lookup_method(cid, magic)
            .map_or(cid, |m| m.defining_class);
        let cname = self.classes[scope as usize].name.clone();
        let called = self.classes[cid as usize].name.clone();
        let mut a = PhpArray::new();
        put(&mut a, "ext", Value::Bool(false));
        put(&mut a, "name", s(name));
        put(&mut a, "short", s(name));
        put(&mut a, "ns", s(b""));
        put(&mut a, "internal", Value::Bool(true));
        put(&mut a, "file", Value::Bool(false));
        put(&mut a, "start", Value::Bool(false));
        put(&mut a, "end", Value::Bool(false));
        put(&mut a, "doc", Value::Bool(false));
        put(&mut a, "returnsRef", Value::Bool(false));
        put(&mut a, "generator", Value::Bool(false));
        put(&mut a, "variadic", Value::Bool(true));
        put(&mut a, "static", Value::Bool(is_static));
        put(&mut a, "class", Value::Str(cname.clone()));
        put(&mut a, "scope", Value::Str(cname));
        put(&mut a, "calledScope", Value::Str(called));
        put(&mut a, "vis", Value::Int(1));
        put(
            &mut a,
            "modifiers",
            Value::Int(if is_static { 17 } else { 1 }),
        );
        put(&mut a, "abstract", Value::Bool(false));
        put(&mut a, "final", Value::Bool(false));
        // zend_get_call_trampoline_func: the magic method's attributes.
        let magic: &[u8] = if is_static {
            b"__callstatic"
        } else {
            b"__call"
        };
        let attrs = match self.lookup_method(cid, magic) {
            Some(m) => {
                let owner = self.class(m.defining_class).name.clone();
                self.attrs_desc(&m.proto.meta.attributes, T_METHOD, |i| {
                    let mut l = PhpArray::new();
                    l.push(Value::Str(owner.clone()));
                    l.push(Value::Str(m.proto.name.clone()));
                    let mut k = PhpArray::new();
                    k.push(s(b"fn"));
                    k.push(Value::Array(l));
                    k.push(Value::Int(i as i64));
                    Value::Array(k)
                })
            }
            None => Value::Array(PhpArray::new()),
        };
        put(&mut a, "attrs", attrs);
        put(&mut a, "tentative", Value::Null);
        put(&mut a, "ret", Value::Null);
        let mut d = PhpArray::new();
        put(&mut d, "name", s(b"arguments"));
        put(&mut d, "pos", Value::Int(0));
        put(&mut d, "optional", Value::Bool(true));
        put(&mut d, "variadic", Value::Bool(true));
        put(&mut d, "byref", Value::Bool(false));
        put(&mut d, "promoted", Value::Bool(false));
        put(&mut d, "hasDefault", Value::Bool(false));
        put(&mut d, "defaultConst", Value::Null);
        put(&mut d, "type", self.stub_type_desc("mixed", false));
        put(&mut d, "attrs", Value::Array(PhpArray::new()));
        let mut params = PhpArray::new();
        params.push(Value::Array(d));
        put(&mut a, "params", Value::Array(params));
        put(&mut a, "nreq", Value::Int(0));
        put(&mut a, "closure", Value::Bool(true));
        put(&mut a, "this", this.clone().unwrap_or(Value::Null));
        put(&mut a, "loc", Value::Closure(cd.clone()));
        Value::Array(a)
    }

    fn enum_builtin_info(&self, cid: ClassId, name: &'static str) -> Value {
        let cname = self.classes[cid as usize].name.clone();
        let mut a = PhpArray::new();
        // zend_enum_register_funcs: the module being started, none for a
        // user's enum.
        let ext = self.class_extension(cid);
        put(
            &mut a,
            "ext",
            ext.map_or(Value::Bool(false), |x| s(x.as_bytes())),
        );
        put(&mut a, "name", s(name.as_bytes()));
        put(&mut a, "short", s(name.as_bytes()));
        put(&mut a, "ns", s(b""));
        put(&mut a, "internal", Value::Bool(true));
        put(&mut a, "file", Value::Bool(false));
        put(&mut a, "start", Value::Bool(false));
        put(&mut a, "end", Value::Bool(false));
        put(&mut a, "doc", Value::Bool(false));
        put(&mut a, "returnsRef", Value::Bool(false));
        put(&mut a, "generator", Value::Bool(false));
        put(&mut a, "variadic", Value::Bool(false));
        put(&mut a, "static", Value::Bool(true));
        put(&mut a, "class", Value::Str(cname.clone()));
        put(&mut a, "vis", Value::Int(1));
        put(&mut a, "modifiers", Value::Int(17));
        put(&mut a, "abstract", Value::Bool(false));
        put(&mut a, "final", Value::Bool(false));
        let iface: &[u8] = if name == "cases" {
            b"UnitEnum"
        } else {
            b"BackedEnum"
        };
        put(&mut a, "prototype", s(iface));
        put(&mut a, "attrs", Value::Array(PhpArray::new()));
        put(&mut a, "tentative", Value::Null);
        let ret = match name {
            "cases" => named_desc(b"array", false, true),
            "from" => named_desc(b"static", false, false),
            _ => named_desc(b"static", true, false),
        };
        put(&mut a, "ret", ret);
        let mut params = PhpArray::new();
        if name != "cases" {
            let mut d = PhpArray::new();
            put(&mut d, "name", s(b"value"));
            put(&mut d, "pos", Value::Int(0));
            put(&mut d, "optional", Value::Bool(false));
            put(&mut d, "variadic", Value::Bool(false));
            put(&mut d, "byref", Value::Bool(false));
            put(&mut d, "promoted", Value::Bool(false));
            put(&mut d, "hasDefault", Value::Bool(false));
            put(&mut d, "defaultConst", Value::Null);
            put(&mut d, "type", self.stub_type_desc("string|int", false));
            put(&mut d, "attrs", Value::Array(PhpArray::new()));
            params.push(Value::Array(d));
        }
        let n = params.len();
        put(&mut a, "params", Value::Array(params));
        put(&mut a, "nreq", Value::Int(n as i64));
        let mut loc = PhpArray::new();
        loc.push(Value::Str(cname));
        loc.push(s(name.as_bytes()));
        put(&mut a, "loc", Value::Array(loc));
        Value::Array(a)
    }

    /// Parameter descriptors for a stub row, and the required count.
    fn stub_params_desc(&self, ps: &'static [sigs::Param]) -> (PhpArray, usize) {
        let nreq = ps
            .iter()
            .rposition(|p| p.default.is_empty() && p.flags & (sigs::V | sigs::U) == 0)
            .map_or(0, |i| i + 1);
        let mut params = PhpArray::new();
        for (i, p) in ps.iter().enumerate() {
            let mut d = PhpArray::new();
            put(&mut d, "name", s(p.name.as_bytes()));
            put(&mut d, "pos", Value::Int(i as i64));
            put(&mut d, "optional", Value::Bool(i >= nreq));
            put(&mut d, "variadic", Value::Bool(p.variadic()));
            put(&mut d, "byref", Value::Bool(p.by_ref()));
            put(&mut d, "preferRef", Value::Bool(p.prefer_ref()));
            put(&mut d, "promoted", Value::Bool(false));
            put(&mut d, "hasDefault", Value::Bool(p.default().is_some()));
            put(
                &mut d,
                "defaultConst",
                match p.default().and_then(crate::stub_default::constant_name) {
                    Some(c) => s(c.as_bytes()),
                    None => Value::Null,
                },
            );
            // Internal parameters print their arginfo default text.
            put(
                &mut d,
                "defaultText",
                match p.default() {
                    Some(t) => s(t.as_bytes()),
                    None => Value::Null,
                },
            );
            put(
                &mut d,
                "type",
                match p.ty {
                    "" => Value::Null,
                    t => self.stub_type_desc(t, false),
                },
            );
            let mut attrs = PhpArray::new();
            if p.sensitive() {
                attrs.push(sensitive_attr_desc());
            }
            put(&mut d, "attrs", Value::Array(attrs));
            params.push(Value::Array(d));
        }
        (params, nreq)
    }

    /// A native builtin's descriptor, from its stub row when there is one.
    fn builtin_fn_info(&self, name: &'static str) -> Value {
        let b = rhp_builtins::lookup_lc(name);
        let sig = sigs::function(name.as_bytes());
        let mut a = PhpArray::new();
        let ext = rhp_builtins::sapi_function_module(name).or(sig.map(|f| f.ext));
        put(&mut a, "ext", s(ext.unwrap_or("standard").as_bytes()));
        put(&mut a, "name", s(sig.map_or(name, |f| f.name).as_bytes()));
        if let Some(f) = sig {
            put(&mut a, "short", s(name.as_bytes()));
            put(&mut a, "ns", s(b""));
            put(&mut a, "internal", Value::Bool(true));
            put(&mut a, "file", Value::Bool(false));
            put(&mut a, "start", Value::Bool(false));
            put(&mut a, "end", Value::Bool(false));
            put(&mut a, "doc", Value::Bool(false));
            put(&mut a, "returnsRef", Value::Bool(false));
            put(&mut a, "generator", Value::Bool(false));
            put(&mut a, "static", Value::Bool(false));
            put(&mut a, "deprecated", Value::Bool(f.deprecated()));
            put(
                &mut a,
                "ret",
                match f.ret {
                    "" => Value::Null,
                    r => self.stub_type_desc(r, false),
                },
            );
            put(&mut a, "tentative", Value::Null);
            put(&mut a, "attrs", Value::Array(PhpArray::new()));
            put(&mut a, "variadic", Value::Bool(f.max_args().is_none()));
            let loc = s(name.as_bytes());
            let (params, nreq) = self.stub_params_desc(f.params);
            put(&mut a, "params", Value::Array(params));
            put(&mut a, "nreq", Value::Int(nreq as i64));
            put(&mut a, "loc", loc);
            return Value::Array(a);
        }
        put(&mut a, "short", s(name.as_bytes()));
        put(&mut a, "ns", s(b""));
        put(&mut a, "internal", Value::Bool(true));
        put(&mut a, "file", Value::Bool(false));
        put(&mut a, "start", Value::Bool(false));
        put(&mut a, "end", Value::Bool(false));
        put(&mut a, "doc", Value::Bool(false));
        put(&mut a, "returnsRef", Value::Bool(false));
        put(&mut a, "generator", Value::Bool(false));
        put(&mut a, "static", Value::Bool(false));
        put(&mut a, "ret", Value::Null);
        put(&mut a, "attrs", Value::Array(PhpArray::new()));
        // An rhp-only builtin: the registration's arity, unnamed parameters.
        let min = b.map(|b| b.min_args).unwrap_or(0);
        let max = b.and_then(|b| b.max_args);
        let n = max.unwrap_or(min + 1);
        let mut params = PhpArray::new();
        let mut variadic = false;
        for i in 0..n {
            let pv = max.is_none() && i + 1 == n;
            variadic |= pv;
            let mut d = PhpArray::new();
            put(&mut d, "name", s(format!("arg{i}").as_bytes()));
            put(&mut d, "pos", Value::Int(i as i64));
            put(&mut d, "optional", Value::Bool(i >= min || pv));
            put(&mut d, "variadic", Value::Bool(pv));
            put(&mut d, "byref", Value::Bool(false));
            put(&mut d, "promoted", Value::Bool(false));
            put(&mut d, "hasDefault", Value::Bool(i >= min && !pv));
            put(&mut d, "defaultConst", Value::Null);
            put(&mut d, "type", Value::Null);
            put(&mut d, "attrs", Value::Array(PhpArray::new()));
            params.push(Value::Array(d));
        }
        put(&mut a, "variadic", Value::Bool(variadic));
        put(&mut a, "params", Value::Array(params));
        put(&mut a, "nreq", Value::Int(min as i64));
        put(&mut a, "loc", s(name.as_bytes()));
        Value::Array(a)
    }

    /// A type descriptor from a stub type string (`int|string`, `?array`).
    fn stub_type_desc(&self, ty: &str, nullable: bool) -> Value {
        let t = ty.trim_start_matches('?');
        let parts: Vec<&str> = t.split('|').collect();
        let nullable = nullable || ty.starts_with('?') || parts.contains(&"null");
        let parts: Vec<&str> = parts.into_iter().filter(|p| *p != "null").collect();
        // php counts `static` as a class type for isBuiltin().
        let builtin = |p: &str| {
            matches!(
                p,
                "int"
                    | "float"
                    | "string"
                    | "bool"
                    | "false"
                    | "true"
                    | "array"
                    | "callable"
                    | "iterable"
                    | "object"
                    | "mixed"
                    | "void"
                    | "never"
            )
        };
        if parts.len() == 1 {
            let p = parts[0];
            return named_desc(p.as_bytes(), nullable || p == "mixed", builtin(p));
        }
        let mut types = PhpArray::new();
        for p in &parts {
            types.push(named_desc(p.as_bytes(), false, builtin(p)));
        }
        if nullable {
            types.push(named_desc(b"null", true, true));
        }
        let mut d = PhpArray::new();
        put(&mut d, "kind", s(b"union"));
        put(&mut d, "types", Value::Array(types));
        put(&mut d, "nullable", Value::Bool(nullable));
        Value::Array(d)
    }

    /// `cid` when php resolves `self`/`parent` types against it at compile
    /// time (a class or interface or enum, not a trait / anonymous class).
    fn known_scope(&self, cid: ClassId) -> Option<ClassId> {
        let e = &self.classes[cid as usize];
        let anon = e.name.as_bytes().windows(10).any(|w| w == b"@anonymous");
        (e.kind != ClassKind::Trait && !anon).then_some(cid)
    }

    /// The class `self` and `parent` in a function's types were resolved
    /// against when it was compiled, if they were.
    pub(crate) fn type_scope(&self, sub: &FnSubject) -> Option<ClassId> {
        let FnSubject::Method { m, .. } = sub else {
            return None;
        };
        let own = &self.classes[m.defining_class as usize].proto.methods;
        own.iter()
            .any(|mp| Rc::ptr_eq(&mp.proto, &m.proto))
            .then(|| self.known_scope(m.defining_class))
            .flatten()
    }

    /// A Reflection type descriptor (`kind` = named / union / intersection)
    /// following php's `reflection_type_factory` rules.
    pub(crate) fn type_desc(&self, ty: &TypeHint, ctx: Option<ClassId>) -> Value {
        use TypeKind as K;
        let has = |k: &K| ty.kinds.contains(k);
        if has(&K::Mixed) {
            return named_desc(b"mixed", true, true);
        }
        if ty.intersection && ty.groups.is_empty() {
            let mut types = PhpArray::new();
            for k in &ty.kinds {
                let n = match k {
                    K::Named(n) => n.clone(),
                    K::SelfType => match ctx {
                        Some(c) => self.classes[c as usize].name.clone(),
                        None => PhpStr::from("self"),
                    },
                    K::Parent => match ctx.and_then(|c| self.classes[c as usize].parent) {
                        Some(p) => self.classes[p as usize].name.clone(),
                        None => PhpStr::from("parent"),
                    },
                    _ => continue,
                };
                types.push(named_desc(n.as_bytes(), false, false));
            }
            let mut d = PhpArray::new();
            put(&mut d, "kind", s(b"intersection"));
            put(&mut d, "types", Value::Array(types));
            put(&mut d, "nullable", Value::Bool(false));
            return Value::Array(d);
        }
        // Members in php's getTypes() order: class-likes (declaration order),
        // then static, callable, object, array, string, int, float, bool /
        // false / true, void, never.
        let mut groups: Vec<Value> = Vec::new();
        for g in &ty.groups {
            let mut types = PhpArray::new();
            for n in g {
                types.push(named_desc(n.as_bytes(), false, false));
            }
            let mut d = PhpArray::new();
            put(&mut d, "kind", s(b"intersection"));
            put(&mut d, "types", Value::Array(types));
            put(&mut d, "nullable", Value::Bool(false));
            groups.push(Value::Array(d));
        }
        let iterable_alone = has(&K::Iterable) && ty.kinds.len() == 1 && ty.groups.is_empty();
        let mut names: Vec<(Vec<u8>, bool)> = Vec::new();
        for k in &ty.kinds {
            match k {
                K::Named(n) => names.push((n.as_bytes().to_vec(), false)),
                K::SelfType => names.push((
                    match ctx {
                        Some(c) => self.classes[c as usize].name.as_bytes().to_vec(),
                        None => b"self".to_vec(),
                    },
                    false,
                )),
                K::Parent => names.push((
                    match ctx.and_then(|c| self.classes[c as usize].parent) {
                        Some(p) => self.classes[p as usize].name.as_bytes().to_vec(),
                        None => b"parent".to_vec(),
                    },
                    false,
                )),
                K::Iterable if !iterable_alone => names.push((b"Traversable".to_vec(), false)),
                _ => {}
            }
        }
        let bool_ = has(&K::Bool) || (has(&K::True) && has(&K::False));
        for (on, n) in [
            (has(&K::StaticType), &b"static"[..]),
            (iterable_alone, b"iterable"),
            (has(&K::Callable), b"callable"),
            (has(&K::Object), b"object"),
            (
                (has(&K::Array) || has(&K::Iterable)) && !iterable_alone,
                b"array",
            ),
            (has(&K::String), b"string"),
            (has(&K::Int), b"int"),
            (has(&K::Float), b"float"),
            (bool_, b"bool"),
            (!bool_ && has(&K::False), b"false"),
            (!bool_ && has(&K::True), b"true"),
            (has(&K::Void), b"void"),
            (has(&K::Never), b"never"),
        ] {
            if on {
                // php treats `static` as a class type for isBuiltin().
                names.push((n.to_vec(), n != b"static"));
            }
        }
        let nullable = ty.nullable || has(&K::Null);
        if groups.is_empty() && names.is_empty() {
            return named_desc(b"null", true, true);
        }
        if groups.is_empty() && names.len() == 1 {
            let (n, builtin) = &names[0];
            return named_desc(n, nullable, *builtin);
        }
        let mut members: Vec<Value> = names
            .into_iter()
            .map(|(n, builtin)| named_desc(&n, false, builtin))
            .collect();
        crate::types::interleave_groups(&mut members, groups, &ty.group_pos);
        if nullable {
            members.push(named_desc(b"null", true, true));
        }
        let mut types = PhpArray::new();
        for m in members {
            types.push(m);
        }
        let mut d = PhpArray::new();
        put(&mut d, "kind", s(b"union"));
        put(&mut d, "types", Value::Array(types));
        put(&mut d, "nullable", Value::Bool(nullable));
        Value::Array(d)
    }
}

/// What Reflection takes from a stub row.
pub(crate) struct StubSig {
    pub(crate) ret: &'static str,
    tentative: bool,
    deprecated: bool,
    pub(crate) params: &'static [sigs::Param],
}

impl StubSig {
    fn of_fn(f: &'static sigs::Func) -> StubSig {
        StubSig {
            ret: f.ret,
            tentative: false,
            deprecated: f.deprecated(),
            params: f.params,
        }
    }
}

/// The descriptor of an internal parameter's `#[\SensitiveParameter]`.
fn sensitive_attr_desc() -> Value {
    let mut at = PhpArray::new();
    at.push(s(b"internal"));
    at.push(Value::Array(PhpArray::new()));
    let mut d = PhpArray::new();
    d.push(s(b"SensitiveParameter"));
    d.push(Value::Int(T_PARAMETER));
    d.push(Value::Bool(false));
    d.push(Value::Array(at));
    d.push(Value::Null);
    Value::Array(d)
}

fn named_desc(name: &[u8], nullable: bool, builtin: bool) -> Value {
    let mut d = PhpArray::new();
    put(&mut d, "kind", s(b"named"));
    put(&mut d, "name", s(name));
    put(&mut d, "nullable", Value::Bool(nullable));
    put(&mut d, "builtin", Value::Bool(builtin));
    Value::Array(d)
}

/// A class's own instance + static property declarations in declaration
/// order (by source line; instance first on a tie).
fn own_props_ordered(p: &rhp_bytecode::ClassProto) -> Vec<(PhpStr, bool)> {
    let mut v: Vec<(u32, usize, PhpStr, bool)> = Vec::new();
    for (i, pp) in p.props.iter().enumerate() {
        v.push((pp.meta.offset, i, pp.name.clone(), false));
    }
    let n = p.props.len();
    for (i, sp) in p.static_props.iter().enumerate() {
        v.push((sp.meta.offset, n + i, sp.name.clone(), true));
    }
    v.sort_by_key(|(l, i, _, _)| (*l, *i));
    v.into_iter().map(|(_, _, n, st)| (n, st)).collect()
}
