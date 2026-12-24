//! Partial function application (Zend/zend_partial.c): `f(?, 2)`.
//!
//! Like php, `MakePartial` writes a closure that calls the function and
//! compiles it: `f(?, 2)` for `function f(int $a, $b)` is
//!
//! ```php
//! static function (int $a) use ($b) { return \f($a, $b); }
//! ```
//!
//! php builds an AST and hands it to its compiler; this module writes the
//! source and hands it to the includer the SAPI gave the engine, so the body
//! gets the same instructions as code in a file. What source can not say is
//! put in afterwards ([`Vm::finish_partial`]): the name, file and line, the
//! default values of user functions, and the attributes.
//!
//! The body is compiled once per place in the code and function called
//! ([`PartialCache`], php's run-time cache slots) and belongs to one engine:
//! bytecode opcache shares between requests is never changed.

use std::cell::RefCell;
use std::rc::Rc;

use rhp_bytecode::signatures as sigs;
use rhp_bytecode::{
    FunctionProto, Instr, ParamDefault, ProtoFlags, Reg, TypeKind, PARTIAL_CALL, PARTIAL_CONST,
    PARTIAL_INLINED, PARTIAL_PLACEHOLDER, PARTIAL_VAL,
};
use rhp_values::ops::deref;
use rhp_values::{ArrayKey, ClassId, ClosureData, ObjectHandle, PhpArray, PhpStr, Thrown, Value};

use crate::calls::Callee;
use crate::reflect::FnSubject;
use crate::{UnitFn, UnitId, Vm};

/// The constants that stand for default values in the source.
const MARKER: &str = "RHP_PARTIAL_DEFAULT_";
/// The variable that stands for `$this` when that is a Closure.
const THIS: &[u8] = b"RHP_PARTIAL_THIS";

/// A default value (zp_get_param_default_value).
enum Dflt {
    /// A required parameter.
    None,
    /// The default is not known.
    Unknown,
    /// An internal function's, from its stub.
    Text(&'static str),
    Value(Value),
    /// A user function's constant expression.
    Thunk(UnitFn),
}

/// A parameter (zend_arg_info).
struct Param {
    name: Vec<u8>,
    /// The type as source, empty when none.
    ty: String,
    by_ref: bool,
    sensitive: bool,
    default: Dflt,
}

/// How the body calls the function (zp_compile_forwarding_call).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Via {
    /// `\f()`.
    Function,
    /// `$fn()`; whether the Closure is static.
    Closure(bool),
    /// `$this->m()`.
    This,
    /// `static::m()`.
    Static,
    /// `$this->__invoke()`, `$this` being a Closure.
    ClosureMethod,
}

/// The function a partial application calls (zend_function, and the call
/// frame's `This`).
struct Target {
    id: TargetId,
    via: Via,
    name: Vec<u8>,
    /// The function's scope; a trampoline's is the caller's.
    scope: Option<ClassId>,
    /// `C::m` for messages.
    display: String,
    params: Vec<Param>,
    variadic: Option<Param>,
    required: usize,
    ret: String,
    returns_ref: bool,
    /// The user function's code and unit.
    proto: Option<(Rc<FunctionProto>, UnitId)>,
    this: Option<ObjectHandle>,
    called: Option<ClassId>,
    /// The Closure called, or whose method is.
    closure: Option<Rc<ClosureData>>,
}

/// What must be the same for a compiled body to be used again.
#[derive(Clone, PartialEq, Eq, Hash)]
enum TargetId {
    Proto(*const FunctionProto, Via),
    Builtin(&'static str, Via),
    Method(ClassId, Vec<u8>, Via),
}

/// A bound argument, by parameter position.
enum Arg {
    Undef,
    Placeholder,
    Value(Value, i64),
}

/// A compiled body.
struct Compiled {
    fnidx: u32,
    /// A function with all parameters of the target, for their types.
    types: Rc<FunctionProto>,
    /// The arguments that are constants in the body.
    burned: Vec<usize>,
}

/// The bodies compiled so far, by (address of the declaring proto, pc,
/// function called): php's run-time cache slot and, for a place that calls
/// several functions, EG(partial_function_application_cache).
#[derive(Default)]
pub(crate) struct PartialCache {
    sites: rustc_hash::FxHashMap<(usize, usize, TargetId), Site>,
    /// `Instr::PartialDefault`'s table.
    defaults: Vec<UnitFn>,
}

struct Site {
    compiled: Rc<Compiled>,
    /// Keep the addresses in the key from being used again.
    _keep: (Rc<FunctionProto>, Option<Rc<FunctionProto>>),
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// A name in source: an identifier, or `{'...'}`.
fn member(name: &[u8]) -> Vec<u8> {
    let ident = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_' || *b >= 0x80;
    if name.iter().all(ident) && name.first().is_some_and(|b| !b.is_ascii_digit()) {
        return name.to_vec();
    }
    let mut out = b"{'".to_vec();
    for &b in name {
        if matches!(b, b'\'' | b'\\') {
            out.push(b'\\');
        }
        out.push(b);
    }
    out.extend_from_slice(b"'}");
    out
}

/// zend_forbid_dynamic_call's functions (ZEND_ACC2_FORBID_DYN_CALLS).
fn forbids_dynamic_calls(name: &str) -> bool {
    matches!(
        name,
        "compact"
            | "extract"
            | "func_get_arg"
            | "func_get_args"
            | "func_num_args"
            | "get_defined_vars"
    )
}

/// The names of the body's variables (zp_assign_names).
struct Names {
    params: Vec<Option<Vec<u8>>>,
    variadic: Option<Vec<u8>>,
    extra: Option<Vec<u8>>,
    inner: Option<Vec<u8>>,
}

impl Names {
    fn exists(&self, n: &[u8]) -> bool {
        self.params
            .iter()
            .chain([&self.variadic, &self.extra, &self.inner])
            .any(|p| p.as_deref() == Some(n))
    }

    /// `name`, or else with the first number from `n` that makes it free.
    fn unique(&self, name: &[u8], n: u32) -> Vec<u8> {
        if !self.exists(name) {
            return name.to_vec();
        }
        self.numbered(name, n)
    }

    fn numbered(&self, name: &[u8], mut n: u32) -> Vec<u8> {
        loop {
            let mut s = name.to_vec();
            s.extend_from_slice(n.to_string().as_bytes());
            if !self.exists(&s) {
                return s;
            }
            n += 1;
        }
    }

    fn assign(t: &Target, argv: &[Arg], dots: bool, extra: bool, burned: &[usize]) -> Names {
        let mut names = Names {
            params: vec![None; argv.len()],
            variadic: None,
            extra: None,
            inner: None,
        };
        // Placeholders keep the parameter's name.
        for (i, p) in t.params.iter().enumerate().take(argv.len()) {
            if matches!(argv[i], Arg::Placeholder) {
                names.params[i] = Some(p.name.clone());
            }
        }
        if let (true, Some(v)) = (dots, &t.variadic) {
            names.variadic = Some(v.name.clone());
        }
        // Placeholders for the variadic parameter: `$args0`, `$args1`.
        for (i, a) in argv.iter().enumerate().skip(t.params.len()) {
            if let (Arg::Placeholder, Some(v)) = (a, &t.variadic) {
                names.params[i] = Some(names.numbered(&v.name, 0));
            }
        }
        // Bound arguments.
        for (i, a) in argv.iter().enumerate() {
            if matches!(a, Arg::Value(..)) && !burned.contains(&i) {
                let p = t.param(i).map_or(&b""[..], |p| &p.name);
                names.params[i] = Some(names.unique(p, 2));
            }
        }
        if extra {
            names.extra = Some(names.unique(b"extra_named_params", 2));
        }
        match t.via {
            Via::Closure(_) => names.inner = Some(names.unique(b"fn", 2)),
            Via::ClosureMethod => names.inner = Some(THIS.to_vec()),
            _ => {}
        }
        names
    }
}

impl Target {
    /// The parameter argument `i` goes to.
    fn param(&self, i: usize) -> Option<&Param> {
        self.params.get(i).or(self.variadic.as_ref())
    }

    /// zend_argument_error's start: `f(): Argument #1 ($a)`.
    fn arg_label(&self, i: usize) -> String {
        let name = self
            .params
            .get(i)
            .map_or(String::new(), |p| format!(" (${})", lossy(&p.name)));
        format!("{}(): Argument #{}{name}", self.display, i + 1)
    }

    fn count_error(&self, i: usize, msg: &str) -> Thrown {
        Thrown::error("ArgumentCountError", format!("{} {msg}", self.arg_label(i)))
    }

    /// zp_args_check.
    fn check(&self, argc: usize, extra: &[(PhpStr, Arg)], dots: bool) -> Result<(), Thrown> {
        if let Some((n, _)) = extra.iter().find(|(_, a)| matches!(a, Arg::Placeholder)) {
            return Err(Thrown::error(
                "Error",
                format!(
                    "Cannot use named placeholder for unknown or variadic parameter ${}",
                    lossy(n.as_bytes())
                ),
            ));
        }
        let (limit, expected) = if argc < self.required {
            // (`...` turns missing arguments into placeholders.)
            if dots {
                return Ok(());
            }
            let exact = self.params.len() <= self.required;
            (if exact { "exactly" } else { "at least" }, self.required)
        } else if argc > self.params.len() && self.variadic.is_none() {
            ("at most", self.params.len())
        } else {
            return Ok(());
        };
        Err(Thrown::error(
            "ArgumentCountError",
            format!(
                "Partial application of {}() expects {limit} {expected} arguments, {argc} given",
                self.display
            ),
        ))
    }
}

/// `MakePartial`'s description of the arguments.
struct Desc {
    name: PhpStr,
    dots: bool,
    kinds: PhpArray,
    names: PhpArray,
}

impl Desc {
    fn of(proto: &FunctionProto, desc: u32) -> Desc {
        let Value::Array(desc) = &proto.consts[desc as usize] else {
            unreachable!("MakePartial's description")
        };
        let at = |i: i64| desc.get(&ArrayKey::Int(i)).cloned();
        match (at(0), at(1), at(2), at(3)) {
            (
                Some(Value::Str(name)),
                Some(Value::Bool(dots)),
                Some(Value::Array(kinds)),
                Some(Value::Array(names)),
            ) => Desc {
                name,
                dots,
                kinds,
                names,
            },
            _ => unreachable!("MakePartial's description"),
        }
    }
}

fn arg_kind(v: &Value) -> i64 {
    match v {
        Value::Int(k) => *k,
        _ => PARTIAL_PLACEHOLDER,
    }
}

/// The parameters sent so far, by their kinds (zend_handle_named_arg).
#[derive(Default)]
struct Places {
    params: Vec<Option<i64>>,
    extra: Vec<(PhpStr, i64)>,
}

impl Places {
    /// The position of the next argument; `None` for an extra named one.
    fn place(&mut self, t: &Target, kind: i64, name: &Value) -> Result<Option<usize>, Thrown> {
        let Value::Str(n) = name else {
            self.params.push(Some(kind));
            return Ok(Some(self.params.len() - 1));
        };
        let shown = || lossy(n.as_bytes());
        let overwrites = |old: i64| {
            let what = match old {
                PARTIAL_PLACEHOLDER => "placeholder",
                _ => "argument",
            };
            let msg = format!("Named parameter ${} overwrites previous {what}", shown());
            Thrown::error("Error", msg)
        };
        if let Some(i) = t.params.iter().position(|p| p.name == n.as_bytes()) {
            if self.params.len() <= i {
                self.params.resize(i + 1, None);
            }
            if let Some(old) = self.params[i].replace(kind) {
                return Err(overwrites(old));
            }
            return Ok(Some(i));
        }
        if t.variadic.is_none() {
            let msg = format!("Unknown named parameter ${}", shown());
            return Err(Thrown::error("Error", msg));
        }
        if let Some((_, old)) = self.extra.iter().find(|(k, _)| k == n) {
            return Err(overwrites(*old));
        }
        self.extra.push((n.clone(), kind));
        Ok(None)
    }
}

/// What a marker in the source stands for.
#[derive(Clone)]
enum Mark {
    Value(Value),
    Thunk(UnitFn),
    /// The constant argument at this position.
    Burned(usize),
}

/// The source of a body and its markers.
#[derive(Default)]
struct Source {
    text: Vec<u8>,
    markers: Vec<Mark>,
    /// The default value of an internal function that was used names a
    /// constant: compiling that sets php's CG(zend_lineno) to 1, the line
    /// the body has then (zend_compile_const_expr_const).
    first_line: bool,
}

/// Whether the source of a default value names a constant that is not a
/// class's. (`null`, `true` and `false` alone are not compiled.)
fn names_constant(text: &str) -> bool {
    if text.starts_with(['"', '\'']) || matches!(text, "null" | "true" | "false") {
        return false;
    }
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '\\' | ':');
    let mut words = text.split(|c| !word(c));
    words.any(|w| w.starts_with(|c: char| c.is_alphabetic() || c == '_') && !w.contains("::"))
}

impl Source {
    fn s(&mut self, s: impl AsRef<[u8]>) {
        self.text.extend_from_slice(s.as_ref());
    }

    fn var(&mut self, name: &Option<Vec<u8>>) {
        self.s("$");
        self.s(name.as_deref().unwrap_or_default());
    }

    /// The default value `d` of argument `i`.
    fn default_value(&mut self, t: &Target, i: usize, d: &Dflt) -> Result<(), Thrown> {
        match d {
            Dflt::None | Dflt::Unknown => {
                return Err(t.count_error(
                    i,
                    "must be passed explicitly, because the default value is not known",
                ))
            }
            Dflt::Text(s) => {
                self.first_line |= names_constant(s);
                self.s(s)
            }
            Dflt::Value(v) => self.marker(Mark::Value(v.clone())),
            Dflt::Thunk(f) => self.marker(Mark::Thunk(f.clone())),
        }
        Ok(())
    }

    fn marker(&mut self, m: Mark) {
        self.s(format!("\\{MARKER}{}", self.markers.len()));
        self.markers.push(m);
    }

    fn param(&mut self, p: &Param, name: &Option<Vec<u8>>, dots: bool) {
        if p.sensitive {
            self.s("#[\\SensitiveParameter] ");
        }
        self.s(&p.ty);
        self.s(if p.by_ref { " &" } else { " " });
        if dots {
            self.s("...");
        }
        self.var(name);
    }
}

impl Vm {
    /// `MakePartial`.
    #[inline(never)]
    pub(crate) fn make_partial(
        &mut self,
        top: usize,
        proto: &Rc<FunctionProto>,
        dst: Reg,
        func: Reg,
        args: Reg,
        desc: u32,
    ) -> Result<(), Thrown> {
        let func = self.reg_take(top, func);
        let args = self.reg_take(top, args);
        let Desc {
            name,
            dots,
            kinds,
            names,
        } = Desc::of(proto, desc);
        let target = self.partial_target(top, &func)?;

        // The arguments by position (zend_handle_named_arg for named ones).
        let mut given = match args {
            Value::Array(a) => a.values().map(Value::copy_slot).collect::<Vec<_>>(),
            _ => Vec::new(),
        }
        .into_iter();
        let mut argv: Vec<Arg> = Vec::new();
        let mut extra: Vec<(PhpStr, Arg)> = Vec::new();
        // The names of the placeholders sent by name, in order.
        let mut named_positions: Vec<PhpStr> = Vec::new();
        let mut places = Places::default();
        for (kind, arg_name) in kinds.values().zip(names.values()) {
            let kind = arg_kind(kind);
            let mut arg = if kind == PARTIAL_PLACEHOLDER {
                Arg::Placeholder
            } else {
                Arg::Value(given.next().unwrap_or(Value::Null), kind)
            };
            match (places.place(&target, kind, arg_name)?, arg_name) {
                (Some(i), _) => {
                    self.send_partial_arg(&target, i, &mut arg)?;
                    if let (Value::Str(n), Arg::Placeholder) = (arg_name, &arg) {
                        named_positions.push(n.clone());
                    }
                    if argv.len() <= i {
                        argv.resize_with(i + 1, || Arg::Undef);
                    }
                    argv[i] = arg;
                }
                (None, Value::Str(n)) => {
                    self.send_partial_arg(&target, target.params.len(), &mut arg)?;
                    extra.push((n.clone(), arg));
                }
                (None, _) => unreachable!("a positional argument has a position"),
            }
        }

        let key = (
            Rc::as_ptr(proto) as usize,
            self.stack[top].pc,
            target.id.clone(),
        );
        let found = self.partials.sites.get(&key).map(|s| s.compiled.clone());
        let compiled = match found {
            Some(c) => c,
            None => {
                let c = Rc::new(self.compile_partial(
                    top,
                    &target,
                    &argv,
                    &extra,
                    &named_positions,
                    dots,
                    &name,
                )?);
                let site = Site {
                    compiled: c.clone(),
                    _keep: (proto.clone(), target.proto.as_ref().map(|p| p.0.clone())),
                };
                self.partials.sites.insert(key, site);
                c
            }
        };
        let v = self.bind_partial(&target, &compiled, argv, extra)?;
        self.reg_set(top, dst, v);
        Ok(())
    }

    /// `SendPartial`: argument `idx` is sent before the later ones run.
    #[inline(never)]
    pub(crate) fn send_partial(
        &mut self,
        top: usize,
        proto: &Rc<FunctionProto>,
        (func, args): (Reg, Reg),
        desc: u32,
        idx: u16,
    ) -> Result<(), Thrown> {
        let func = self.reg_get(top, func);
        let desc = Desc::of(proto, desc);
        let at = |a: &PhpArray, i: usize| a.get(&ArrayKey::Int(i as i64)).cloned();
        let name = at(&desc.names, usize::from(idx)).unwrap_or(Value::Null);
        // Only a by-reference parameter refuses a positional argument.
        if !matches!(name, Value::Str(_)) && !self.value_arg_is_ref(&func, idx) {
            return Ok(());
        }
        let target = self.partial_target(top, &func)?;
        let mut places = Places::default();
        let mut place = None;
        let mut bound = 0;
        let mut kind = PARTIAL_PLACEHOLDER;
        for (k, name) in desc
            .kinds
            .values()
            .zip(desc.names.values())
            .take(usize::from(idx) + 1)
        {
            kind = arg_kind(k);
            place = places.place(&target, kind, name)?;
            bound += i64::from(kind != PARTIAL_PLACEHOLDER);
        }
        if kind == PARTIAL_PLACEHOLDER {
            return Ok(());
        }
        let key = ArrayKey::Int(bound - 1);
        let sent = match &self.stack[top].regs[args as usize] {
            Value::Array(a) => a.get(&key).map(Value::copy_slot),
            _ => None,
        };
        let mut arg = Arg::Value(sent.unwrap_or(Value::Null), kind);
        let i = place.unwrap_or(target.params.len());
        self.send_partial_arg(&target, i, &mut arg)?;
        // (A reference now, which MakePartial takes as it is.)
        if let (Value::Array(a), Arg::Value(v @ Value::Ref(_), _)) =
            (&mut self.stack[top].regs[args as usize], arg)
        {
            a.insert(key, v);
        }
        Ok(())
    }

    /// `InitMethodPair`: the checks of `$obj->$name(...)` that an array
    /// callable words differently.
    #[inline(never)]
    pub(crate) fn init_method_pair(
        &mut self,
        top: usize,
        obj: Reg,
        name: Reg,
    ) -> Result<(), Thrown> {
        let name = self.reg_r(top, name)?;
        let name = crate::calls::dyn_method_name(&name)?;
        match self.reg_r(top, obj)? {
            Value::Object(_) | Value::Closure(_) => Ok(()),
            v => Err(Thrown::error(
                "Error",
                format!(
                    "Call to a member function {}() on {}",
                    lossy(&name),
                    rhp_builtins::zval_value_name(self, &v)
                ),
            )),
        }
    }

    /// `InitUserCall`: call_user_func's callback, before its arguments run.
    pub(crate) fn init_user_call(&mut self, callee: &Value, name: &PhpStr) -> Result<(), Thrown> {
        if matches!(callee, Value::Closure(_)) {
            return Ok(());
        }
        let error = |why: &str| {
            Thrown::type_error(format!(
                "{}(): Argument #1 ($callback) must be a valid callback, {why}",
                lossy(name.as_bytes())
            ))
        };
        self.callable_refused = None;
        match self.check_callable_ex(callee, false) {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(why)) => Err(error(&why)),
            Err(t) => Err(match self.callable_refused.take() {
                Some(why) => {
                    let e = error(why.as_deref().unwrap_or("(null)"));
                    rhp_builtins::Host::chain_thrown(self, e, t)
                }
                None => t,
            }),
        }
    }

    /// Move a register's value out.
    fn reg_take(&mut self, top: usize, r: Reg) -> Value {
        match std::mem::replace(&mut self.stack[top].regs[r as usize], Value::Null) {
            Value::Ref(rc) => rc.borrow().clone(),
            v => v,
        }
    }

    /// SEND_*'s by-reference rules for the argument going to position `i`.
    fn send_partial_arg(&mut self, t: &Target, i: usize, arg: &mut Arg) -> Result<(), Thrown> {
        let Arg::Value(v, kind) = arg else {
            return Ok(());
        };
        if !t.param(i).is_some_and(|p| p.by_ref) {
            *v = deref(v);
            return Ok(());
        }
        if matches!(v, Value::Ref(_)) {
            return Ok(());
        }
        match *kind {
            PARTIAL_VAL | PARTIAL_CONST => {
                return Err(Thrown::error(
                    "Error",
                    format!("{} could not be passed by reference", t.arg_label(i)),
                ))
            }
            PARTIAL_CALL | PARTIAL_INLINED => self.diag(
                rhp_builtins::E_NOTICE,
                "Only variables should be passed by reference",
            )?,
            _ => {}
        }
        *v = Value::Ref(Rc::new(RefCell::new(std::mem::replace(v, Value::Null))));
        Ok(())
    }

    /// The function `func` (from `InitPartial`) stands for.
    fn partial_target(&mut self, top: usize, func: &Value) -> Result<Target, Thrown> {
        let Value::Closure(cd) = func else {
            return Err(Thrown::error("Error", "Value not callable"));
        };
        let gone = || Thrown::error("Error", "Value not callable");
        // A handle-less Closure stands for the function it wraps.
        let direct = match &cd.wrapped {
            Some(w) if cd.id == 0 => Some((**w).clone()),
            _ => None,
        };
        let Some(w) = direct else {
            let sub = self.fn_subject(func)?.ok_or_else(gone)?;
            let is_static = match &sub {
                FnSubject::Closure { proto, .. } => proto.is_static,
                FnSubject::Method { m, .. } => m.is_static,
                FnSubject::EnumBuiltin { .. } => true,
                FnSubject::Trampoline { this, .. } => this.is_none(),
                FnSubject::Func(_) | FnSubject::Builtin(_) => false,
            };
            let mut t = self.describe(&sub, Via::Closure(is_static));
            t.this = cd.bound_this.clone();
            t.called = cd.bound_static;
            t.closure = Some(cd.clone());
            return Ok(t);
        };
        if let Some(Value::Closure(inner)) = rhp_builtins::zend::closures::closure_invoke_of(&w) {
            return self.invoke_target(inner);
        }
        let mut callee = match self.hidden_callable(&w) {
            Some((h, m)) => {
                let cls = h.borrow().class;
                Callee::Method(m, Some(h), cls)
            }
            None => self.resolve_dynamic_call(&w)?,
        };
        if let Callee::Method(_, None, called) | Callee::Magic(_, None, called, _) = &mut callee {
            *called = cd.bound_static.unwrap_or(*called);
        }
        let via = |this: &Option<ObjectHandle>| {
            if this.is_some() {
                Via::This
            } else {
                Via::Static
            }
        };
        Ok(match callee {
            Callee::Function(f) => self.describe(&FnSubject::Func(f), Via::Function),
            Callee::Builtin(n) => {
                let b = rhp_builtins::lookup_lc(&n.to_ascii_lowercase()).ok_or_else(gone)?;
                self.describe(&FnSubject::Builtin(b.name), Via::Function)
            }
            Callee::Method(m, this, called) => {
                let this = this.filter(|_| !m.is_static);
                let sub = FnSubject::Method { class: called, m };
                let mut t = self.describe(&sub, via(&this));
                (t.this, t.called) = (this, Some(called));
                t
            }
            Callee::Magic(_, this, called, name) => {
                let via = via(&this);
                Target {
                    id: TargetId::Method(called, name.clone(), via),
                    via,
                    display: format!("{}::{}", self.class_name_lossy(called), lossy(&name)),
                    name,
                    // (Magic methods are resolved from the actual scope.)
                    scope: self.stack[top].defining_class,
                    params: Vec::new(),
                    variadic: Some(trampoline_param()),
                    required: 0,
                    ret: String::new(),
                    returns_ref: false,
                    proto: None,
                    this,
                    called: Some(called),
                    closure: None,
                }
            }
            Callee::EnumStatic(cls, lc) => {
                let name = self
                    .enum_builtin_names(cls)
                    .into_iter()
                    .find(|n| n.as_bytes().eq_ignore_ascii_case(&lc))
                    .ok_or_else(gone)?;
                let sub = FnSubject::EnumBuiltin { class: cls, name };
                let mut t = self.describe(&sub, Via::Static);
                t.called = Some(cls);
                t
            }
            Callee::ClosureMethod(cd, lc) => {
                let sig = sigs::method(b"Closure", &lc).ok_or_else(gone)?;
                let class = self.resolve_class_by_name(b"Closure").ok();
                let mut t = Target {
                    id: TargetId::Builtin(sig.name, Via::ClosureMethod),
                    via: Via::ClosureMethod,
                    name: sig.name.as_bytes().to_vec(),
                    scope: class,
                    display: format!("Closure::{}", sig.name),
                    params: Vec::new(),
                    variadic: None,
                    required: 0,
                    ret: sig.ret.to_string(),
                    returns_ref: false,
                    proto: None,
                    this: None,
                    called: class,
                    closure: Some(cd),
                };
                t.stub_params(sig.params);
                t
            }
            // An invokable object's class may answer with a Closure.
            Callee::Closure(cd) => {
                let v = Value::Closure(cd);
                return self.partial_target(top, &v);
            }
        })
    }

    /// zend_get_closure_invoke_method's function.
    fn invoke_target(&mut self, cd: Rc<ClosureData>) -> Result<Target, Thrown> {
        let sub = self
            .fn_subject(&Value::Closure(cd.clone()))?
            .ok_or_else(|| Thrown::error("Error", "Value not callable"))?;
        let mut t = self.describe(&sub, Via::ClosureMethod);
        t.name = b"__invoke".to_vec();
        t.display = "Closure::__invoke".to_string();
        t.scope = self.resolve_class_by_name(b"Closure").ok();
        t.called = t.scope;
        t.closure = Some(cd);
        // (ZEND_ACC_USER_ARG_INFO: no RECV_INIT to read them from.)
        if t.proto.take().is_some() {
            for p in &mut t.params {
                if !matches!(p.default, Dflt::None) {
                    p.default = Dflt::Unknown;
                }
            }
        }
        Ok(t)
    }

    /// A function's zend_function; `this`, `called` and `closure` are the
    /// caller's to fill in.
    fn describe(&self, sub: &FnSubject, via: Via) -> Target {
        let mut t = Target {
            id: TargetId::Builtin("", via),
            via,
            name: Vec::new(),
            scope: None,
            display: String::new(),
            params: Vec::new(),
            variadic: None,
            required: 0,
            ret: String::new(),
            returns_ref: false,
            proto: None,
            this: None,
            called: None,
            closure: None,
        };
        match sub {
            FnSubject::Func(f) => {
                t.name = f.proto.name.as_bytes().to_vec();
                t.id = TargetId::Proto(Rc::as_ptr(&f.proto), via);
            }
            FnSubject::Builtin(n) => {
                t.name = n.as_bytes().to_vec();
                t.id = TargetId::Builtin(n, via);
            }
            FnSubject::Method { m, .. } => {
                t.name = self
                    .public_method_name(m.defining_class, m.proto.name.as_bytes())
                    .to_vec();
                t.scope = Some(m.defining_class);
                t.id = TargetId::Proto(Rc::as_ptr(&m.proto), via);
            }
            FnSubject::Closure { cd, proto } => {
                t.name = proto.name.as_bytes().to_vec();
                t.scope = cd.bound_class;
                t.id = TargetId::Proto(Rc::as_ptr(proto), via);
            }
            FnSubject::EnumBuiltin { class, name } => {
                t.name = name.as_bytes().to_vec();
                t.scope = Some(*class);
                t.id = TargetId::Method(*class, t.name.clone(), via);
                let ret = match *name {
                    "cases" => "array",
                    "from" => "static",
                    _ => "?static",
                };
                t.ret = ret.to_string();
                if *name != "cases" {
                    t.required = 1;
                    t.params.push(Param {
                        name: b"value".to_vec(),
                        ty: "string|int".to_string(),
                        by_ref: false,
                        sensitive: false,
                        default: Dflt::None,
                    });
                }
            }
            FnSubject::Trampoline { class, name, .. } => {
                t.name = name.clone();
                t.scope = Some(*class);
                t.id = TargetId::Method(*class, t.name.clone(), via);
                t.variadic = Some(trampoline_param());
            }
        }
        let name = lossy(&t.name);
        t.display = match t.scope {
            Some(c) => format!("{}::{name}", self.class_name_lossy(c)),
            None => name,
        };
        // (Kept alive by the cache, for its address in `id`.)
        t.proto = self.subject_proto(sub).map(|p| (p, self.subject_unit(sub)));
        if let Some(sig) = self.subject_stub_sig(sub) {
            t.ret = sig.ret.to_string();
            t.stub_params(sig.params);
            return t;
        }
        let Some((proto, unit)) = t.proto.clone() else {
            return t;
        };
        let types = self.type_scope(sub);
        let text = |ty: &rhp_bytecode::TypeHint| self.type_string_resolved(ty, types, None);
        t.returns_ref = proto.returns_ref;
        t.ret = proto.return_type.as_ref().map(text).unwrap_or_default();
        for (i, p) in proto.params.iter().enumerate() {
            let default = match (&p.default, &p.default_thunk) {
                _ if p.variadic => Dflt::Unknown,
                (None, _) => Dflt::None,
                (Some(ParamDefault::Const(k)), _) => Dflt::Value(proto.consts[*k as usize].clone()),
                (Some(_), Some(thunk)) => Dflt::Thunk(UnitFn {
                    proto: thunk.clone(),
                    unit,
                }),
                (Some(_), None) => Dflt::Unknown,
            };
            if matches!(default, Dflt::None) {
                t.required = i + 1;
            }
            let param = Param {
                name: proto.names[p.name as usize].as_bytes().to_vec(),
                ty: p.type_hint.as_ref().map(text).unwrap_or_default(),
                by_ref: p.by_ref,
                sensitive: crate::attributes::param_is_sensitive(&proto, i),
                default,
            };
            if p.variadic {
                t.variadic = Some(param);
            } else {
                t.params.push(param);
            }
        }
        t
    }

    /// zp_compile.
    #[allow(clippy::too_many_arguments)] // php's, less what `Vm` knows
    fn compile_partial(
        &mut self,
        top: usize,
        t: &Target,
        argv: &[Arg],
        extra: &[(PhpStr, Arg)],
        named_positions: &[PhpStr],
        dots: bool,
        pfa_name: &PhpStr,
    ) -> Result<Compiled, Thrown> {
        if t.scope.is_none() && t.proto.is_none() && forbids_dynamic_calls(&lossy(&t.name)) {
            return Err(Thrown::error(
                "Error",
                format!("Cannot call {}() dynamically", lossy(&t.name)),
            ));
        }
        t.check(argv.len(), extra, dots)?;
        // `...` is a placeholder for every argument not given.
        let argc = if dots {
            argv.len().max(t.params.len())
        } else {
            argv.len()
        };
        let mut full: Vec<Arg> = Vec::with_capacity(argc);
        // The parameter each placeholder is: the positional ones, then the
        // named ones as written, then the implicit ones.
        let mut order: Vec<Option<usize>> = vec![None; argc];
        let (mut num_params, mut positional) = (0, 0);
        for (i, a) in argv.iter().enumerate() {
            full.push(match a {
                Arg::Undef => Arg::Undef,
                Arg::Placeholder => {
                    num_params += 1;
                    let named = t
                        .param(i)
                        .and_then(|p| named_positions.iter().position(|n| n.as_bytes() == p.name));
                    order[i] = Some(match named {
                        Some(n) => positional + n,
                        None => {
                            positional += 1;
                            positional - 1
                        }
                    });
                    Arg::Placeholder
                }
                Arg::Value(_, kind) => Arg::Value(Value::Null, *kind),
            });
        }
        full.resize_with(argc, || Arg::Undef);
        let mut required = num_params;
        if dots {
            for (i, a) in full.iter_mut().enumerate() {
                if matches!(a, Arg::Undef) {
                    *a = Arg::Placeholder;
                    order[i] = Some(num_params);
                    num_params += 1;
                    if i < t.required {
                        required = required.max(num_params);
                    }
                }
            }
        }

        // Constant arguments go into the body, their types checked now.
        let mut burned = Vec::new();
        if self.partial_burns_constants(top) {
            for (i, a) in argv.iter().enumerate().take(32) {
                if matches!(a, Arg::Value(_, PARTIAL_CONST | PARTIAL_INLINED)) {
                    burned.push(i);
                }
            }
        }
        let names = Names::assign(t, &full, dots, !extra.is_empty(), &burned);

        let mut src = Source::default();
        // The target's own parameters, for zp_bind's type checks.
        src.s("<?php static function(");
        for (i, p) in t.params.iter().chain(&t.variadic).enumerate() {
            src.s(&p.ty);
            src.s(format!(" $a{i},"));
        }
        src.s(") {};\n");
        let is_static = matches!(t.via, Via::Function | Via::Static | Via::Closure(true));
        src.s(if is_static {
            "static function "
        } else {
            "function "
        });
        src.s(if t.returns_ref { "&(" } else { "(" });
        let mut placeholders: Vec<(usize, usize)> = order
            .iter()
            .enumerate()
            .filter_map(|(i, o)| o.map(|o| (o, i)))
            .collect();
        placeholders.sort_unstable();
        for &(at, i) in &placeholders {
            let p = t.param(i).expect("a placeholder's parameter");
            src.param(p, &names.params[i], false);
            if at >= required {
                src.s(" = ");
                src.default_value(t, i, &p.default)?;
            }
            src.s(", ");
        }
        if let (true, Some(v)) = (dots, &t.variadic) {
            src.param(v, &names.variadic, true);
        }
        src.s(")");
        let mut uses = Vec::new();
        uses.extend(names.inner.as_ref().map(|n| (n.clone(), false)));
        for (i, a) in full.iter().enumerate() {
            if let (Arg::Value(..), Some(n)) = (a, &names.params[i]) {
                uses.push((n.clone(), t.param(i).is_some_and(|p| p.by_ref)));
            }
        }
        uses.extend(names.extra.as_ref().map(|n| (n.clone(), false)));
        for (i, (n, by_ref)) in uses.iter().enumerate() {
            src.s(if i == 0 { " use (" } else { ", " });
            src.s(if *by_ref { "&$" } else { "$" });
            src.s(n);
        }
        if !uses.is_empty() {
            src.s(")");
        }
        if !t.ret.is_empty() {
            src.s(": ");
            src.s(&t.ret);
        }
        src.s(" {\n");
        let call = |src: &mut Source, forward: bool| -> Result<(), Thrown> {
            // Void and never functions can not `return $expr`.
            if !matches!(t.ret.as_str(), "void" | "never") {
                src.s("return ");
            }
            let assert = t.scope.is_none() && t.via == Via::Function && t.name == b"assert";
            match t.via {
                // Not a call of assert(), which would show the source.
                Via::Function if assert => src.s("\\call_user_func('assert', "),
                Via::Function => {
                    if !matches!(&t.name[..], b"exit" | b"die" | b"clone") {
                        src.s("\\");
                    }
                    src.s(&t.name);
                    src.s("(");
                }
                Via::Closure(_) => {
                    src.var(&names.inner);
                    src.s("(");
                }
                Via::This => {
                    src.s("$this->");
                    src.s(member(&t.name));
                    src.s("(");
                }
                Via::Static => {
                    src.s("static::");
                    src.s(member(&t.name));
                    src.s("(");
                }
                Via::ClosureMethod => {
                    src.var(&names.inner);
                    src.s("->");
                    src.s(&t.name);
                    src.s("(");
                }
            }
            let mut comma = false;
            let mut sep = |src: &mut Source| {
                if std::mem::replace(&mut comma, true) {
                    src.s(", ");
                }
            };
            for (i, a) in full.iter().enumerate() {
                sep(src);
                match a {
                    Arg::Undef if i < t.required => return Err(t.count_error(i, "not passed")),
                    Arg::Undef => {
                        let d = t.params.get(i).map_or(&Dflt::Unknown, |p| &p.default);
                        src.default_value(t, i, d)?;
                    }
                    _ if burned.contains(&i) => src.marker(Mark::Burned(i)),
                    _ => src.var(&names.params[i]),
                }
            }
            if names.extra.is_some() {
                sep(src);
                src.s("...");
                src.var(&names.extra);
            }
            if names.variadic.is_some() {
                sep(src);
                src.s("...");
                src.var(&names.variadic);
            } else if forward {
                sep(src);
                src.s(format!("...\\array_slice(\\func_get_args(), {num_params})"));
            }
            src.s(");");
            Ok(())
        };
        if dots && t.variadic.is_none() {
            // Superfluous arguments are passed on.
            src.s(format!("if (\\func_num_args() <= {num_params}) {{ "));
            call(&mut src, false)?;
            src.s(" } else { ");
            call(&mut src, true)?;
            src.s(" }");
        } else {
            call(&mut src, false)?;
        }
        src.s("\n};");

        let (types, body) = self.compile_partial_source(top, &src.text)?;
        let first_line = src.first_line;
        let mut markers = src.markers;
        for m in &mut markers {
            if let Mark::Burned(i) = *m {
                let Arg::Value(v, _) = &argv[i] else {
                    unreachable!("a bound argument")
                };
                *m = Mark::Value(self.check_partial_arg(t, &types, i, v.clone())?);
            }
        }
        let line = if first_line {
            1
        } else {
            self.current_line(top)
        };
        let file = self.stack[top].proto.debug.file.clone();
        let params: Vec<usize> = placeholders.iter().map(|&(_, i)| i).collect();
        let body = self.finish_partial(t, body, &markers, &params, (pfa_name, file, line));
        let unit = match &t.proto {
            Some((_, unit)) => *unit,
            None => self.stack[top].unit,
        };
        let fnidx = self.closures.len() as u32;
        self.closures.push(UnitFn {
            proto: Rc::new(body),
            unit,
        });
        Ok(Compiled {
            fnidx,
            types,
            burned,
        })
    }

    /// Compile a body's source: the function with the target's parameters,
    /// and the body.
    fn compile_partial_source(
        &mut self,
        top: usize,
        source: &[u8],
    ) -> Result<(Rc<FunctionProto>, FunctionProto), Thrown> {
        let file = lossy(&self.current_file(top));
        let mut compile = self
            .includer
            .take()
            .ok_or_else(|| Thrown::error("Error", "Partial application is not available"))?;
        let r = compile(&file, source);
        self.includer = Some(compile);
        let program = r.map_err(|e| self.include_error(e, &file, true))?;
        // The body's (its parameters are also in the first line) are
        // reported where it is compiled.
        for (level, msg, _) in program.compile_diags.iter().filter(|d| d.2 > 1) {
            self.diag(*level, msg)?;
        }
        let mut closures = program.closures;
        match (closures.pop(), closures.pop()) {
            (Some(body), Some(types)) => Ok((types, Rc::unwrap_or_clone(body))),
            _ => unreachable!("two functions"),
        }
    }

    /// Put into a compiled body what its source could not say. `params` is
    /// the target's parameter for each of the body's.
    fn finish_partial(
        &mut self,
        t: &Target,
        mut f: FunctionProto,
        markers: &[Mark],
        params: &[usize],
        (name, file, line): (&PhpStr, PhpStr, u32),
    ) -> FunctionProto {
        for pc in 0..f.code.len() {
            match f.code[pc] {
                Instr::FetchConst { dst, name, .. } => {
                    let n = lossy(f.names[name as usize].as_bytes());
                    let Some(m) = n
                        .strip_prefix(MARKER)
                        .and_then(|i| markers.get(i.parse::<usize>().ok()?))
                    else {
                        continue;
                    };
                    f.code[pc] = match m {
                        Mark::Value(v) => {
                            f.consts.push(v.clone());
                            Instr::LoadConst {
                                dst,
                                k: (f.consts.len() - 1) as rhp_bytecode::CIdx,
                            }
                        }
                        Mark::Thunk(thunk) => {
                            self.partials.defaults.push(thunk.clone());
                            Instr::PartialDefault {
                                dst,
                                idx: (self.partials.defaults.len() - 1) as u32,
                            }
                        }
                        Mark::Burned(_) => unreachable!("replaced by its value"),
                    };
                }
                // The marker is a constant, what it stands for may not be.
                Instr::RecvInitCached { .. } | Instr::RecvInitStore { .. } => {
                    f.code[pc] = Instr::Nop;
                }
                _ => {}
            }
        }
        if let Some((proto, _)) = &t.proto {
            for (p, &i) in f.params.iter_mut().zip(params) {
                let Some(from) = proto.params.get(i).filter(|_| p.default.is_some()) else {
                    continue;
                };
                if let Some(ParamDefault::Const(k)) = &from.default {
                    f.consts.push(proto.consts[*k as usize].clone());
                    p.default = Some(ParamDefault::Const(
                        (f.consts.len() - 1) as rhp_bytecode::CIdx,
                    ));
                }
                p.default_thunk.clone_from(&from.default_thunk);
                p.default_const.clone_from(&from.default_const);
                p.default_text.clone_from(&from.default_text);
            }
            // Inherit the NoDiscard attribute.
            if proto.flags.contains(ProtoFlags::NODISCARD) {
                f.flags.insert(ProtoFlags::NODISCARD);
                f.meta.attributes = proto
                    .meta
                    .attributes
                    .iter()
                    .filter(|a| a.name.as_bytes().eq_ignore_ascii_case(b"nodiscard"))
                    .cloned()
                    .collect();
            }
        }
        for p in &mut f.params {
            p.line = line;
        }
        if t.via == Via::ClosureMethod {
            f.cv_var_names[0] = PhpStr::from("this");
            f.this_cv = Some(0);
        }
        f.name = name.clone();
        f.meta.start_line = line;
        f.meta.end_line = line;
        f.debug.file = file;
        f.debug.lines = vec![(0, line)];
        f.flags.insert(ProtoFlags::PARTIAL);
        if matches!(t.via, Via::Closure(_)) {
            f.flags.insert(ProtoFlags::PARTIAL_OF_CLOSURE);
        }
        f
    }

    /// Whether constant arguments become constants of the body: php's
    /// optimizer (zend_dfa_optimize_calls) marks them.
    fn partial_burns_constants(&mut self, top: usize) -> bool {
        let f = &self.stack[top].proto;
        // (No function with `try` has its data flow analyzed.)
        f.exception_table.is_empty()
            && !f.flags.contains(ProtoFlags::CONST_EXPR)
            && self.opcache_optimizes()
    }

    /// zp_bind's type check of argument `i`, which may convert it.
    fn check_partial_arg(
        &mut self,
        t: &Target,
        types: &FunctionProto,
        i: usize,
        v: Value,
    ) -> Result<Value, Thrown> {
        let Some(ty) = types
            .params
            .get(i.min(t.params.len()))
            .and_then(|p| p.type_hint.as_ref())
        else {
            return Ok(v);
        };
        let strict = self.caller_strict();
        let cur = deref(&v);
        if ty.kinds.contains(&TypeKind::Callable) {
            self.autoload_callable_class(&cur)?;
        }
        let cur = self.coerce_stringable(cur, ty, strict, t.scope)?;
        let checked = match self.check_one(&cur, ty, strict, t.scope) {
            Ok(None) => cur,
            Ok(Some(new)) => {
                self.coercion_diag(&cur, &new)?;
                new
            }
            Err(()) => {
                return Err(Thrown::type_error(format!(
                    "{} must be of type {}, {} given",
                    t.arg_label(i),
                    self.type_string_resolved(ty, t.scope, None),
                    rhp_builtins::zval_value_name(self, &cur)
                )))
            }
        };
        Ok(match v {
            Value::Ref(rc) => {
                *rc.borrow_mut() = checked;
                Value::Ref(rc)
            }
            _ => checked,
        })
    }

    /// zend_partial_create's Closure over a compiled body, and zp_bind.
    fn bind_partial(
        &mut self,
        t: &Target,
        c: &Compiled,
        argv: Vec<Arg>,
        extra: Vec<(PhpStr, Arg)>,
    ) -> Result<Value, Thrown> {
        let mut captures = Vec::new();
        if matches!(t.via, Via::Closure(_) | Via::ClosureMethod) {
            captures.extend(t.closure.clone().map(Value::Closure));
        }
        for (i, a) in argv.into_iter().enumerate() {
            if let Arg::Value(v, _) = a {
                if !c.burned.contains(&i) {
                    captures.push(self.check_partial_arg(t, &c.types, i, v)?);
                }
            }
        }
        if !extra.is_empty() {
            let mut a = PhpArray::new();
            for (k, v) in extra {
                if let Arg::Value(v, _) = v {
                    a.insert(ArrayKey::Str(k), v);
                }
            }
            captures.push(Value::Array(a));
        }
        // zend_create_closure: with an object, but no scope.
        let scope = match t.scope {
            None if t.this.is_some() => self.resolve_class_by_name(b"Closure").ok(),
            scope => scope,
        };
        let statics = rhp_values::ClosureStatics::default();
        statics
            .own_cache
            .set(self.closure_own_cache(c.fnidx, scope));
        Ok(Value::Closure(Rc::new(ClosureData {
            fnidx: c.fnidx,
            captures,
            bound_this: t.this.clone().filter(|_| t.via != Via::Closure(true)),
            bound_class: scope,
            bound_static: t.called,
            wrapped: None,
            id: rhp_values::alloc_object_id(),
            statics,
            weakly_referenced: Default::default(),
            gc_buffered: Default::default(),
        })))
    }

    /// `PartialDefault`: a user function's default value that is a constant
    /// expression, evaluated in the scope of the partial application in
    /// frame `top`: its body is shared by the classes that use a trait.
    pub(crate) fn partial_default(&mut self, top: usize, idx: u32) -> Result<Value, Thrown> {
        let f = self.partials.defaults[idx as usize].clone();
        let scope = self.stack[top].defining_class;
        self.run_proto_sync(f, None, scope, scope, Vec::new(), None)
    }

    /// `ValueArgIsRef`: whether parameter `idx` of `callee` is by reference.
    pub(crate) fn value_arg_is_ref(&self, callee: &Value, idx: u16) -> bool {
        match self.callable_proto(callee) {
            Some((p, _)) => crate::calls::param_is_ref(&p, idx),
            // A builtin's by-reference positions (its stub).
            None => self.builtin_callable_arg_is_ref(callee, idx),
        }
    }

    /// `NamedArgIsRef`: whether the parameter `name` of `callee` (or the
    /// variadic one) is by reference.
    pub(crate) fn named_arg_is_ref(&self, callee: &Value, name: &[u8]) -> bool {
        let proto = match callee {
            // (what `ResolveFunc` found)
            Value::Int(i) => usize::try_from(*i)
                .ok()
                .map(|i| self.functions[i].proto.clone()),
            c => self.callable_proto(c).map(|(p, _)| p),
        };
        if let Some(p) = proto {
            let named = |q: &&rhp_bytecode::ParamInfo| {
                !q.variadic && p.names[q.name as usize].as_bytes() == name
            };
            let found = p.params.iter().find(named);
            return found
                .or_else(|| p.params.last().filter(|q| q.variadic))
                .is_some_and(|q| q.by_ref);
        }
        let wrapped = match callee {
            Value::Closure(cd) => cd.wrapped.as_deref(),
            Value::Int(_) => None,
            c => Some(c),
        };
        let Some(Ok(Callee::Builtin(n))) = wrapped.map(|w| self.resolve_callable(w)) else {
            return false;
        };
        sigs::function(n.as_bytes()).is_some_and(|f| {
            f.params
                .iter()
                .find(|p| !p.variadic() && p.name.as_bytes() == name)
                .or_else(|| f.params.last().filter(|p| p.variadic()))
                .is_some_and(sigs::Param::by_ref)
        })
    }
}

/// zend_get_call_trampoline_func's `mixed ...$arguments`.
fn trampoline_param() -> Param {
    Param {
        name: b"arguments".to_vec(),
        ty: "mixed".to_string(),
        by_ref: false,
        sensitive: false,
        default: Dflt::Unknown,
    }
}

impl Target {
    fn stub_params(&mut self, params: &'static [sigs::Param]) {
        for (i, p) in params.iter().enumerate() {
            let default = match p.default() {
                _ if p.variadic() => Dflt::Unknown,
                Some(text) => Dflt::Text(text),
                None if p.flags & sigs::U != 0 => Dflt::Unknown,
                None => Dflt::None,
            };
            if matches!(default, Dflt::None) {
                self.required = i + 1;
            }
            let param = Param {
                name: p.name.as_bytes().to_vec(),
                ty: p.ty.to_string(),
                by_ref: p.flags & sigs::R != 0,
                sensitive: p.sensitive(),
                default,
            };
            if p.variadic() {
                self.variadic = Some(param);
            } else {
                self.params.push(param);
            }
        }
    }
}
