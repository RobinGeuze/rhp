//! Closure objects (Zend/zend_closures.c): debug info, binding checks and
//! `Closure::getCurrent()`.

use std::rc::Rc;

use rhp_bytecode::{FunctionProto, Instr};
use rhp_values::ops::{copy_elem, deref};
use rhp_values::text::lossless;
use rhp_values::{ClassId, ClosureData, PhpArray, PhpStr, Thrown, Value};

use crate::Vm;

/// One parameter as the debug info lists it: name, by reference, optional.
type DebugParam = (Vec<u8>, bool, bool);

fn put(a: &mut PhpArray, k: &str, v: Value) {
    a.insert(rhp_values::ArrayKey::Str(PhpStr::from(k)), v);
}

/// The parameters of a user function (`arg_info`, `required_num_args`).
fn proto_params(p: &FunctionProto) -> Vec<DebugParam> {
    let required = p
        .params
        .iter()
        .rposition(|q| q.default.is_none() && !q.variadic)
        .map_or(0, |i| i + 1);
    p.params
        .iter()
        .enumerate()
        .map(|(i, q)| {
            let name = p.names[q.name as usize].as_bytes().to_vec();
            (name, q.by_ref, i >= required)
        })
        .collect()
}

/// The parameters of a native function from its stub.
fn stub_params(ps: &[rhp_bytecode::signatures::Param]) -> Vec<DebugParam> {
    use rhp_bytecode::signatures::{PR, R, U, V};
    let required = ps
        .iter()
        .rposition(|q| q.default.is_empty() && q.flags & (U | V) == 0)
        .map_or(0, |i| i + 1);
    ps.iter()
        .enumerate()
        .map(|(i, q)| {
            (
                q.name.as_bytes().to_vec(),
                q.flags & (R | PR) != 0,
                i >= required,
            )
        })
        .collect()
}

/// A closure body's static variables in declaration order, with their
/// declared initial values (php's `op_array.static_variables`).
fn declared_statics(p: &FunctionProto) -> Vec<(PhpStr, Value)> {
    let mut out: Vec<(PhpStr, Value)> = Vec::new();
    for ins in &p.code {
        let (name, init) = match *ins {
            Instr::BindStatic { name, init, .. } => (
                name,
                if init == u32::MAX {
                    Value::Null
                } else {
                    p.consts[init as usize].clone()
                },
            ),
            Instr::BindStaticOrJmp { name, .. } | Instr::BindStaticInit { name, .. } => {
                (name, Value::Null)
            }
            _ => continue,
        };
        let n = &p.names[name as usize];
        if !out.iter().any(|(k, _)| k == n) {
            out.push((n.clone(), init));
        }
    }
    out
}

/// A static variable's cell as zend_array_dup copies it: a reference
/// nothing else holds becomes its value.
fn dup_cell(c: &rhp_values::PhpRef) -> Value {
    if Rc::strong_count(c) == 1 {
        c.borrow().clone()
    } else {
        Value::Ref(c.clone())
    }
}

/// Closure objects php makes once: they live until the request ends
/// (EG(lambda_cache), EG(callable_convert_cache)).
#[derive(Default)]
pub(crate) struct ClosureCache {
    /// ZEND_DECLARE_LAMBDA_FUNCTION's cache slots.
    lambdas: rustc_hash::FxHashMap<LambdaKey, LambdaSlot>,
    /// By closure proto: the scope its first Closure object was made in,
    /// which its shared run-time cache is for (the outer None: no Closure
    /// yet).
    scopes: Vec<Option<Option<ClassId>>>,
    /// By lowercase name: the Closure of a function called by name.
    functions: rustc_hash::FxHashMap<Vec<u8>, Rc<ClosureData>>,
}

/// Which run-time cache a slot is in: php has one per function, one per
/// copy of a trait's method, and one of its own for a Closure object
/// rebound to another scope.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct LambdaKey {
    /// The closure proto declared there (one instruction makes it).
    fnidx: u32,
    /// The declaring function: a trait method and its aliases share the
    /// closure proto, not the cache.
    func: *const FunctionProto,
    /// The declaring function's scope.
    scope: Option<ClassId>,
    /// The address of the declaring Closure object, when it has a run-time
    /// cache of its own; else 0.
    owner: usize,
}

struct LambdaSlot {
    /// The closure and the called scope it is bound to: another called
    /// scope gets a new Closure each time (GH-23911). None: not cached.
    closure: Option<(Option<ClassId>, Rc<ClosureData>)>,
    /// Keeps the address in [`LambdaKey::owner`] from being used again.
    _owner: Option<std::rc::Weak<ClosureData>>,
}

/// What [`Vm::lambda_cached`] found.
pub(crate) enum LambdaCache {
    Hit(Rc<ClosureData>),
    /// Make it, then [`Vm::lambda_fill`].
    Fill(LambdaKey),
    Off,
}

impl Vm {
    /// ZEND_DECLARE_LAMBDA_FUNCTION's cache lookup for the static closure
    /// `fnidx`, which captures nothing, declared by the running instruction
    /// of frame `top`.
    pub(crate) fn lambda_cached(&mut self, top: usize, fnidx: u32) -> LambdaCache {
        let f = &self.stack[top];
        let (scope, called) = (f.defining_class, f.called_class);
        let owner = f.closure.as_ref();
        let owner = owner.filter(|cd| cd.statics.own_cache.get()).cloned();
        let key = LambdaKey {
            fnidx,
            func: Rc::as_ptr(&f.proto),
            scope,
            owner: owner.as_ref().map_or(0, |cd| Rc::as_ptr(cd) as usize),
        };
        if let Some(slot) = self.closure_cache.lambdas.get(&key) {
            return match &slot.closure {
                Some((c, cd)) if *c == called => LambdaCache::Hit(cd.clone()),
                _ => LambdaCache::Off,
            };
        }
        if self.lambda_cacheable(top, fnidx) {
            return LambdaCache::Fill(key);
        }
        let slot = LambdaSlot {
            closure: None,
            _owner: owner.as_ref().map(Rc::downgrade),
        };
        self.closure_cache.lambdas.insert(key, slot);
        LambdaCache::Off
    }

    /// Whether a Closure of proto `fnidx` declared in `scope` gets a
    /// run-time cache of its own (zend_create_closure_ex): the first one
    /// decides which scope the shared cache is for.
    pub(crate) fn closure_own_cache(&mut self, fnidx: u32, scope: Option<ClassId>) -> bool {
        let scopes = &mut self.closure_cache.scopes;
        let at = fnidx as usize;
        if scopes.len() <= at {
            scopes.resize(self.closures.len().max(at + 1), None);
        }
        *scopes[at].get_or_insert(scope) != scope
    }

    /// Whether the compiler gives the declaration a cache slot
    /// (zend_compile_func_decl_ex): not in a file's own code, not in a
    /// constant expression, and not for a closure with static variables.
    fn lambda_cacheable(&self, top: usize, fnidx: u32) -> bool {
        use rhp_bytecode::ProtoFlags;
        let f = &self.stack[top];
        let flags = ProtoFlags::INTERNAL.union(ProtoFlags::CONST_EXPR);
        if f.global_scope || f.include_kind().is_some() || f.proto.flags.intersects(flags) {
            return false;
        }
        // A parameter's default value is a constant expression.
        let pc = f.pc() - 1;
        let in_default = f.proto.code[..pc]
            .iter()
            .any(|i| matches!(i, Instr::JmpIfArg { target, .. } if *target as usize > pc));
        !in_default && declared_statics(&self.closures[fnidx as usize].proto).is_empty()
    }

    /// Keep the closure made for [`LambdaCache::Fill`].
    pub(crate) fn lambda_fill(&mut self, key: LambdaKey, cd: &Rc<ClosureData>) {
        let owner = match &self.stack[self.stack.len() - 1].closure {
            Some(o) if key.owner != 0 => Some(Rc::downgrade(o)),
            _ => None,
        };
        let slot = LambdaSlot {
            closure: Some((cd.bound_static, cd.clone())),
            _owner: owner,
        };
        self.closure_cache.lambdas.insert(key, slot);
    }

    /// The one Closure of function `name` (ZEND_CALLABLE_CONVERT's cache).
    pub(crate) fn fcc_shared(&mut self, name: PhpStr) -> Rc<ClosureData> {
        let n = name.as_bytes();
        let key = n.strip_prefix(b"\\").unwrap_or(n).to_ascii_lowercase();
        let make = || {
            Rc::new(ClosureData {
                fnidx: u32::MAX,
                captures: Vec::new(),
                bound_this: None,
                bound_class: None,
                bound_static: None,
                wrapped: Some(Box::new(Value::Str(name))),
                id: rhp_values::alloc_object_id(),
                statics: Default::default(),
                weakly_referenced: Default::default(),
                gc_buffered: Default::default(),
            })
        };
        let cache = &mut self.closure_cache.functions;
        cache.entry(key).or_insert_with(make).clone()
    }

    /// zend_closure_get_debug_info: what `var_dump`/`print_r` show for a
    /// Closure.
    pub(crate) fn closure_debug_info(&self, cd: &ClosureData) -> PhpArray {
        let mut a = PhpArray::new();
        let mut this = cd.bound_this.clone().map(Value::Object);
        let params = match &cd.wrapped {
            Some(w) => {
                let (name, params, fcc_this) = self.fcc_debug_target(w, cd).unwrap_or_default();
                put(&mut a, "function", Value::str(name));
                // A user function's static variables (shared with it).
                if let Some(st) = self.fcc_function_statics(w) {
                    put(&mut a, "static", Value::Array(st));
                }
                if this.is_none() {
                    this = fcc_this;
                }
                params
            }
            None => {
                let Some(f) = self.closures.get(cd.fnidx as usize) else {
                    return a;
                };
                let p = &f.proto;
                put(&mut a, "name", Value::Str(p.name.clone()));
                put(&mut a, "file", Value::Str(p.debug.file.clone()));
                put(&mut a, "line", Value::Int(p.meta.start_line as i64));
                // `$this` captured like a variable.
                if this.is_none() {
                    this = p
                        .this_cv
                        .and_then(|r| cd.captures.get(r as usize))
                        .map(deref)
                        .filter(|v| matches!(v, Value::Object(_) | Value::Closure(_)));
                }
                let st = self.closure_statics(cd);
                if !st.is_empty() {
                    put(&mut a, "static", Value::Array(st));
                }
                proto_params(p)
            }
        };
        if let Some(v) = this {
            put(&mut a, "this", v);
        }
        if !params.is_empty() {
            let mut ps = PhpArray::new();
            for (name, by_ref, optional) in params {
                let key = [if by_ref { &b"&$"[..] } else { b"$" }, &name].concat();
                let v = if optional { "<optional>" } else { "<required>" };
                ps.insert(
                    rhp_values::ArrayKey::Str(PhpStr::from_bytes(key)),
                    Value::str(v),
                );
            }
            put(&mut a, "parameter", Value::Array(ps));
        }
        a
    }

    /// The function a first-class-callable Closure wraps: its name as the
    /// debug info shows it (`Class::method` for a method), its parameters
    /// and the bound object.
    fn fcc_debug_target(
        &self,
        w: &Value,
        cd: &ClosureData,
    ) -> Option<(Vec<u8>, Vec<DebugParam>, Option<Value>)> {
        // A method __call() or __callStatic() stands in for: the
        // trampoline's one parameter is variadic.
        if let Some((rm, this, _, name)) = self.callable_magic_in(w, cd) {
            let cname = self.classes[rm.defining_class as usize].name.as_bytes();
            let params = vec![(b"arguments".to_vec(), false, true)];
            let name = [cname, b"::", &name].concat();
            return Some((name, params, this.map(Value::Object)));
        }
        let method = |cid: u32, m: &[u8], this: Option<Value>| {
            let hook = || self.hook_method(cd.bound_class?, m).map(|(m, _)| m);
            let Some(rm) = self.lookup_method(cid, m).or_else(hook) else {
                let names = self.enum_builtin_names(cid);
                let m = names
                    .iter()
                    .find(|n| n.as_bytes().eq_ignore_ascii_case(m))?;
                let sig = rhp_bytecode::signatures::method(b"BackedEnum", m.as_bytes())
                    .or_else(|| rhp_bytecode::signatures::method(b"UnitEnum", m.as_bytes()))?;
                let cname = self.classes[cid as usize].name.as_bytes();
                let name = [cname, b"::", m.as_bytes()].concat();
                return Some((name, stub_params(sig.params), None));
            };
            let cname = self.classes[rm.defining_class as usize].name.as_bytes();
            let mname = self.public_method_name(rm.defining_class, rm.proto.name.as_bytes());
            let name = [cname, b"::", mname].concat();
            let params = match rhp_bytecode::signatures::method(cname, mname) {
                Some(sig) if self.is_internal_class(rm.defining_class) => stub_params(sig.params),
                _ => proto_params(&rm.proto),
            };
            let this = if rm.is_static { None } else { this };
            Some((name, params, this))
        };
        match deref(w) {
            Value::Str(s) => {
                let n = s.as_bytes();
                let n = n.strip_prefix(b"\\").unwrap_or(n);
                if let Some(i) = n.windows(2).position(|p| p == b"::") {
                    let cid = self.scoped_class(&n[..i], cd)?;
                    return method(cid, &n[i + 2..], None);
                }
                let lc = n.to_ascii_lowercase();
                if let Some(&i) = self.fn_names.get(&lc) {
                    let p = &self.functions[i].proto;
                    let params = match rhp_bytecode::signatures::function(&lc) {
                        Some(sig) if p.is_internal() => stub_params(sig.params),
                        _ => proto_params(p),
                    };
                    return Some((p.name.as_bytes().to_vec(), params, None));
                }
                let sig = rhp_bytecode::signatures::function(&lc)?;
                Some((sig.name.as_bytes().to_vec(), stub_params(sig.params), None))
            }
            Value::Array(a) => {
                let v: Vec<Value> = a.values().map(deref).collect();
                let [target, m] = &v[..] else { return None };
                let m = rhp_values::conv::to_string_bytes(m);
                match target {
                    Value::Object(h) => {
                        let cid = h.borrow().class;
                        method(cid, &m, Some(target.clone()))
                    }
                    Value::Closure(c) if m.eq_ignore_ascii_case(b"__invoke") => {
                        self.closure_invoke_target(c)
                    }
                    Value::Closure(_) => {
                        let cid = self.scoped_class(b"Closure", cd)?;
                        method(cid, &m, Some(target.clone()))
                    }
                    other => {
                        let n = rhp_values::conv::to_string_bytes(other);
                        let cid = self.scoped_class(&n, cd)?;
                        method(cid, &m, None)
                    }
                }
            }
            Value::Object(h) => {
                let cid = h.borrow().class;
                method(cid, b"__invoke", Some(Value::Object(h)))
            }
            Value::Closure(c) => self.closure_invoke_target(&c),
            _ => None,
        }
    }

    /// The static variables of the user function a first-class callable
    /// wraps, if it has any.
    fn fcc_function_statics(&self, w: &Value) -> Option<PhpArray> {
        let Value::Str(n) = deref(w) else { return None };
        let n = n.as_bytes();
        let n = n.strip_prefix(b"\\").unwrap_or(n);
        let f = &self.functions[*self.fn_names.get(&n.to_ascii_lowercase())?];
        if f.proto.is_internal() {
            return None;
        }
        let st = self.function_statics(&f.proto, f.unit, None);
        (!st.is_empty()).then_some(st)
    }

    /// A user function's or method's static variables (zend_array_dup of
    /// `static_variables_ptr`): current values, the declared initial value
    /// for one not bound yet. `cls` is a method's class.
    pub(crate) fn function_statics(
        &self,
        proto: &Rc<FunctionProto>,
        unit: crate::UnitId,
        cls: Option<rhp_values::ClassId>,
    ) -> PhpArray {
        let mut st = PhpArray::new();
        for (name, init) in declared_statics(proto) {
            let key = (
                Rc::as_ptr(proto) as usize,
                unit,
                cls,
                name.as_bytes().to_vec(),
            );
            let v = match self.statics.get(&key) {
                Some(c) => dup_cell(c),
                None => init,
            };
            st.insert(rhp_values::ArrayKey::Str(name), v);
        }
        st
    }

    /// A closure's static variables: its captured variables (php binds
    /// them as static variables), then the declared ones.
    pub(crate) fn closure_statics(&self, cd: &ClosureData) -> PhpArray {
        let mut st = PhpArray::new();
        let Some(f) = self.closures.get(cd.fnidx as usize) else {
            return st;
        };
        let p = &f.proto;
        for (i, v) in cd.captures.iter().enumerate() {
            if p.this_cv == Some(i as u16) || matches!(v, Value::Undef) {
                continue;
            }
            if let Some(n) = p.cv_var_names.get(i) {
                // zend_array_dup of the static variables.
                st.insert(rhp_values::ArrayKey::Str(n.clone()), copy_elem(v));
            }
        }
        let own = cd.statics.borrow();
        for (n, init) in declared_statics(p) {
            let v = match own.iter().find(|(k, _)| *k == n) {
                Some((_, c)) => dup_cell(c),
                None => init,
            };
            st.insert(rhp_values::ArrayKey::Str(n), v);
        }
        st
    }

    /// A class named in a first-class callable: `self`, `parent` and
    /// `static` resolve against the scope the closure was created in.
    fn scoped_class(&self, name: &[u8], cd: &ClosureData) -> Option<u32> {
        let name = name.strip_prefix(b"\\").unwrap_or(name);
        match name.to_ascii_lowercase().as_slice() {
            b"self" => cd.bound_class,
            b"static" => cd.bound_static,
            b"parent" => self.classes[cd.bound_class? as usize].parent,
            _ => self.resolve_class_by_name(name).ok(),
        }
    }

    /// `Closure::__invoke` as a first-class callable target.
    fn closure_invoke_target(
        &self,
        c: &Rc<ClosureData>,
    ) -> Option<(Vec<u8>, Vec<DebugParam>, Option<Value>)> {
        let params = match &c.wrapped {
            Some(w) => self.fcc_debug_target(w, c)?.1,
            None => proto_params(&self.closures.get(c.fnidx as usize)?.proto),
        };
        Some((b"Closure::__invoke".to_vec(), params, None))
    }
}

/// How a closure is rebound: `bind`/`bindTo` make a new Closure object,
/// `call` runs a temporary one (php's fake closure, no object handle).
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum BindMode {
    Bind,
    Call,
}

impl Vm {
    /// The method a first-class-callable Closure wraps (its scope is the
    /// closure's scope), if it wraps one.
    fn fcc_method(&self, w: &Value, cd: &ClosureData) -> Option<crate::classes::ResolvedMethod> {
        match deref(w) {
            Value::Str(s) => {
                let n = s.as_bytes();
                let i = n.windows(2).position(|p| p == b"::")?;
                let cid = self.scoped_class(&n[..i], cd)?;
                self.lookup_method(cid, &n[i + 2..])
            }
            Value::Array(a) => {
                let v: Vec<Value> = a.values().map(deref).collect();
                let [target, m] = &v[..] else { return None };
                let m = rhp_values::conv::to_string_bytes(m);
                let cid = match target {
                    Value::Object(h) => h.borrow().class,
                    Value::Closure(_) => return None,
                    other => self.scoped_class(&rhp_values::conv::to_string_bytes(other), cd)?,
                };
                let hook = || self.hook_method(cd.bound_class?, &m).map(|(m, _)| m);
                self.lookup_method(cid, &m).or_else(hook)
            }
            Value::Object(h) => {
                let cid = h.borrow().class;
                self.lookup_method(cid, b"__invoke")
            }
            _ => None,
        }
    }

    /// `Closure::bind`, `bindTo` and `call` (do_closure_bind,
    /// zend_valid_closure_binding): a warning and null for a binding php
    /// refuses. `func` names the method for argument errors; `first` is the
    /// argument number of `$newThis`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn bind_closure(
        &mut self,
        func: &str,
        first: usize,
        closure: &Value,
        new_this: &Value,
        scope: Option<&Value>,
        mode: BindMode,
    ) -> Result<Value, Thrown> {
        let type_err = |vm: &Self, n: usize, name: &str, ty: &str, v: &Value| {
            Thrown::type_error(format!(
                "{func}(): Argument #{n} (${name}) must be of type {ty}, {} given",
                rhp_builtins::zval_value_name(vm, v)
            ))
        };
        let cd = match deref(closure) {
            Value::Closure(cd) => cd,
            other => return Err(type_err(self, 1, "closure", "Closure", &other)),
        };
        let new_this_h = match deref(new_this) {
            Value::Object(h) => Some(h),
            Value::Null if mode == BindMode::Bind => None,
            other => {
                let ty = if mode == BindMode::Call {
                    "object"
                } else {
                    "?object"
                };
                return Err(type_err(self, first, "newThis", ty, &other));
            }
        };
        let closure_cls = self.resolve_class_by_name(b"Closure").ok();
        // The function's own scope: the closure's, or the wrapped method's.
        let fake = cd.wrapped.as_ref().map(|w| self.fcc_method(w, &cd));
        let (func_scope, func_static) = match &fake {
            Some(Some(m)) => (Some(m.defining_class), m.is_static),
            Some(None) => (None, false),
            None => (
                cd.bound_class,
                self.closures
                    .get(cd.fnidx as usize)
                    .is_some_and(|f| f.proto.is_static),
            ),
        };
        let mut scope_cls = match mode {
            BindMode::Call => new_this_h.as_ref().map(|h| h.borrow().class),
            BindMode::Bind => match scope.map(deref) {
                None => func_scope,
                Some(Value::Null) => None,
                Some(Value::Object(h)) => Some(h.borrow().class),
                Some(Value::Closure(_)) => closure_cls,
                Some(v @ (Value::Int(_) | Value::Float(_) | Value::Bool(_)))
                    if rhp_builtins::Host::caller_strict_types(self) =>
                {
                    return Err(type_err(
                        self,
                        first + 1,
                        "newScope",
                        "object|string|null",
                        &v,
                    ))
                }
                Some(v @ (Value::Str(_) | Value::Int(_) | Value::Float(_) | Value::Bool(_))) => {
                    let name = rhp_values::conv::to_string_bytes(&v);
                    if name == b"static" {
                        func_scope
                    } else {
                        match rhp_builtins::Host::resolve_class_autoload(self, &name)? {
                            Some(c) => Some(c),
                            None => {
                                self.diag(
                                    rhp_builtins::E_WARNING,
                                    &format!("Class \"{}\" not found", lossless(&name)),
                                )?;
                                return Ok(Value::Null);
                            }
                        }
                    }
                }
                Some(other) => {
                    return Err(type_err(
                        self,
                        first + 1,
                        "newScope",
                        "object|string|null",
                        &other,
                    ))
                }
            },
        };
        // zend_valid_closure_binding: a partial application binds like the
        // first-class callable of its function.
        use rhp_bytecode::ProtoFlags;
        let has_this = cd.bound_this.is_some();
        let body = match &cd.wrapped {
            None => self
                .closures
                .get(cd.fnidx as usize)
                .map(|f| f.proto.clone()),
            Some(_) => None,
        };
        let flag = |f: ProtoFlags| body.as_ref().is_some_and(|p| p.flags.contains(f));
        let uses_this = flag(ProtoFlags::USES_THIS);
        let partial_of_closure = flag(ProtoFlags::PARTIAL_OF_CLOSURE);
        let is_fake = fake.is_some() || flag(ProtoFlags::PARTIAL);
        let refuse = if let Some(nt) = &new_this_h {
            let nt_cls = nt.borrow().class;
            if func_static {
                Some("Cannot bind an instance to a static closure".to_string())
            } else if let (true, Some(s)) = (is_fake, func_scope) {
                (nt_cls != s && !self.class(nt_cls).ancestors.contains(&s)).then(|| {
                    format!(
                        "Cannot bind method {}::{}() to object of class {}",
                        self.class_name_str(s),
                        lossless(
                            fake.as_ref()
                                .and_then(|m| m.as_ref())
                                .map(|m| &m.proto)
                                .or(body.as_ref())
                                .map_or(&b""[..], |p| p.name.as_bytes())
                        ),
                        self.class_name_str(nt_cls)
                    )
                })
            } else {
                None
            }
        } else if is_fake && func_scope.is_some() && !func_static {
            Some("Cannot unbind $this of method".to_string())
        } else if !is_fake && has_this && uses_this {
            Some("Cannot unbind $this of closure using $this".to_string())
        } else {
            None
        };
        let refuse = refuse.or_else(|| match scope_cls {
            Some(s) if Some(s) != func_scope && self.is_internal_class(s) => Some(format!(
                "Cannot bind closure to scope of internal class {}",
                self.class_name_str(s)
            )),
            _ => None,
        });
        let refuse = refuse.or_else(|| {
            (is_fake && scope_cls != func_scope).then(|| {
                if func_scope.is_none() {
                    "Cannot rebind scope of closure created from function".to_string()
                } else {
                    "Cannot rebind scope of closure created from method".to_string()
                }
            })
        });
        if let Some(msg) = refuse {
            self.diag(
                rhp_builtins::E_WARNING,
                format!("{msg}, this will be an error in PHP 9").as_bytes(),
            )?;
            return Ok(Value::Null);
        }
        // zend_create_closure: binding an object without a scope uses the
        // dummy scope Closure.
        if scope_cls.is_none() && new_this_h.is_some() && cd.wrapped.is_none() {
            scope_cls = closure_cls;
        }
        // zend_create_closure_ex: an internal free function keeps no `$this`.
        let mut new_this_h = new_this_h;
        if matches!(fake, Some(None)) && self.wraps_internal_function(&cd) {
            new_this_h = None;
        }
        let called = new_this_h.as_ref().map(|h| h.borrow().class).or(scope_cls);
        // A method's first-class callable runs on the new object.
        let wrapped = cd.wrapped.as_ref().map(|w| match (deref(w), &new_this_h) {
            (Value::Array(a), Some(nt))
                if matches!(a.iter().next(), Some((_, Value::Object(_)))) =>
            {
                let mut pair = PhpArray::new();
                pair.push(Value::Object(nt.clone()));
                pair.push(
                    a.iter()
                        .nth(1)
                        .map(|(_, v)| v.clone())
                        .unwrap_or(Value::Null),
                );
                Box::new(Value::Array(pair))
            }
            _ => w.clone(),
        });
        let (id, statics) = match mode {
            BindMode::Bind => (rhp_values::alloc_object_id(), cd.statics_copy()),
            // php's fake closure shares the static variables and has no handle.
            BindMode::Call => (0, cd.statics.share()),
        };
        if scope_cls != cd.bound_class {
            statics.own_cache.set(true);
        }
        // A nested arrow function's `$this` is captured: it follows the
        // new binding (gone when unbound).
        let mut captures: Vec<Value> = cd.captures.iter().map(Value::copy_slot).collect();
        // do_closure_bind: the Closure a partial application calls follows.
        if let (true, BindMode::Bind, Some(inner)) =
            (partial_of_closure, mode, captures.first_mut())
        {
            *inner = self.bind_closure(func, first, inner, new_this, scope, mode)?;
        }
        if cd.wrapped.is_none() {
            let this_cv = self
                .closures
                .get(cd.fnidx as usize)
                .and_then(|f| f.proto.this_cv);
            if let Some(slot) = this_cv.and_then(|cv| captures.get_mut(cv as usize)) {
                *slot = new_this_h.clone().map_or(Value::Null, Value::Object);
            }
        }
        Ok(Value::Closure(Rc::new(ClosureData {
            fnidx: cd.fnidx,
            captures,
            bound_this: new_this_h,
            bound_class: scope_cls,
            bound_static: called,
            wrapped,
            id,
            statics,
            weakly_referenced: Default::default(),
            gc_buffered: Default::default(),
        })))
    }

    /// Whether a first-class callable wraps a function that is not a user
    /// function (`strlen(...)`).
    fn wraps_internal_function(&self, cd: &ClosureData) -> bool {
        let Some(Value::Str(n)) = cd.wrapped.as_deref().map(deref) else {
            return false;
        };
        let n = n.as_bytes();
        let n = n.strip_prefix(b"\\").unwrap_or(n);
        if n.windows(2).any(|p| p == b"::") {
            return false;
        }
        self.fn_names
            .get(&n.to_ascii_lowercase())
            .is_none_or(|&i| self.functions[i].proto.is_internal())
    }

    fn class_name_str(&self, c: u32) -> String {
        lossless(self.classes[c as usize].name.as_bytes()).into_owned()
    }
}

impl Vm {
    /// `Closure::call($newThis)`: the temporary closure bound to `$newThis`
    /// and its class, or null when php refuses the binding.
    pub(crate) fn closure_call_target(
        &mut self,
        closure: &Value,
        new_this: &Value,
    ) -> Result<Value, Thrown> {
        self.bind_closure("Closure::call", 1, closure, new_this, None, BindMode::Call)
    }

    /// After `Closure::call`: static variables the temporary closure
    /// created become the closure's own (php's fake closure shares them).
    pub(crate) fn closure_call_done(&self, closure: &Value, bound: &Value) {
        let (Value::Closure(cd), Value::Closure(tmp)) = (deref(closure), bound) else {
            return;
        };
        let mut own = cd.statics.borrow_mut();
        for (k, c) in tmp.statics.borrow().iter() {
            if !own.iter().any(|(n, _)| n == k) {
                own.push((k.clone(), c.clone()));
            }
        }
    }
}
