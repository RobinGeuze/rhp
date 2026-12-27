//! Calls: user frames and returns, argument binding, methods, callables and
//! builtins.

use std::cell::Cell;
use std::rc::Rc;

use rhp_builtins::main::streams::stream_errors;
use rhp_builtins::{self as builtins};
use rhp_bytecode::{ClassRef, FunctionProto, NIdx, ParamDefault, Reg};
use rhp_values::text::lossless;
use rhp_values::{
    conv, ArrayKey, ClassId, ClassKind, ObjectHandle, PhpArray, PhpStr, Thrown, Value,
};

use crate::callables::{trampoline_name, Found};
use crate::direct::{CallRegs, Target, This};
use crate::errors::UnwindResult;
use crate::sites::{BuiltinTarget, CallTarget, NewTarget, Site};
use crate::streams::PhpLevel;
use crate::{classes, deref, Frame, UnitFn, UnitId, Vm};

/// An internal function's minimum and maximum argument counts.
pub(crate) type ArgRange = (usize, Option<usize>);

/// Named call arguments, in call order.
pub(crate) type NamedArgs = Vec<(PhpStr, Value)>;

/// A resolved callable (see `Vm::resolve_callable`).
#[derive(Clone)]
pub(crate) enum Callee {
    Closure(Rc<rhp_values::ClosureData>),
    Function(UnitFn),
    Builtin(String),
    /// A method with its `$this` (None: static) and called class.
    Method(classes::ResolvedMethod, Option<ObjectHandle>, ClassId),
    /// `__call` (with `$this`) / `__callStatic` for an unknown method name.
    Magic(
        classes::ResolvedMethod,
        Option<ObjectHandle>,
        ClassId,
        Vec<u8>,
    ),
    /// An enum's built-in `cases`/`from`/`tryFrom` (lowercased).
    EnumStatic(ClassId, Vec<u8>),
    /// `[$closure, 'bindTo' | 'call']` (lowercased): Closure's own method
    /// on that closure.
    ClosureMethod(Rc<rhp_values::ClosureData>, Vec<u8>),
}

/// What a `C::m()` call runs (see `Vm::static_call_target`).
enum StaticTarget {
    Method(classes::ResolvedMethod, Option<ObjectHandle>, ClassId),
    /// `__call` / `__callStatic` with the method name.
    Magic(classes::ResolvedMethod, Option<ObjectHandle>, ClassId),
    /// An enum's built-in `cases`/`from`/`tryFrom` (lowercased).
    Enum(Vec<u8>),
}

/// What a call that is still sending its arguments will run, as far as the
/// sends need it (see `Vm::send_undef_var`).
pub(crate) enum SendTo {
    /// A user function or method, with its scope.
    Proto(Rc<FunctionProto>, Option<ClassId>),
    /// A callable value (`$f()`, `Closure::__invoke`).
    Callable(Value),
    /// Something without by-reference parameters.
    Values,
}

impl SendTo {
    pub(crate) fn method(m: classes::ResolvedMethod) -> SendTo {
        SendTo::Proto(m.proto.clone(), Some(m.defining_class))
    }
}

/// A call's arguments: a slice, or the caller's argument window (`argc`
/// registers from `base` in frame `top`, read raw: by-reference arguments
/// are `Value::Ref`s), bound without copying it first.
#[derive(Clone, Copy)]
pub(crate) enum Args<'a> {
    Slice(&'a [Value]),
    Window { top: usize, base: Reg, argc: u16 },
}

impl Args<'_> {
    fn len(&self) -> usize {
        match self {
            Args::Slice(s) => s.len(),
            Args::Window { argc, .. } => *argc as usize,
        }
    }
}

/// A builtin (native) call in progress, for exception traces: php shows the
/// internal function as its own trace frame, called from `caller`'s line, and
/// any user callback it invokes as `[internal function]`.
pub(crate) struct NativeCall {
    pub(crate) name: &'static str,
    /// The running builtin's argument slice, borrowed rather than copied so
    /// tracking a call costs nothing until a trace is actually built.
    /// Invariant: the entry is pushed just before the builtin is called and
    /// popped right after it returns, while its owner is alive and
    /// unmodified — so the pointer is valid whenever it is in `native_calls`.
    /// The owner is a `Vec` (a local of `run_builtin`, only shared-borrowed
    /// by the builtin) or the caller's argument window
    /// ([`crate::builtin_calls`]).
    pub(crate) args: *const [Value],
    /// Bit `i`: argument `i` is a scalar zpp converted to a string in
    /// place, so a trace shows it as one (the builtin got the scalar).
    pub(crate) shown_str: u64,
    /// Index of the frame that made the call.
    pub(crate) caller: usize,
    /// php 8.4 runs the call without a frame of its own
    /// (ZEND_FRAMELESS_ICALL), though traces still list it.
    pub(crate) frameless_icall: bool,
    /// Unknown named arguments a variadic builtin was passed (zpp refuses
    /// them; a trace shows them), borrowed like `args`.
    pub(crate) named: *const [(PhpStr, Value)],
    /// A method of an internal class run without a frame (the `Generator`
    /// methods, `Closure::call`): its class and object.
    pub(crate) method_of: Option<(std::borrow::Cow<'static, str>, Value)>,
    /// The name a trace shows instead of `name` (`$p::get`, a parent
    /// property hook's trampoline).
    pub(crate) hook: Option<PhpStr>,
}

impl NativeCall {
    /// The end of its arguments (only to compare).
    pub(crate) fn args_end(&self) -> *const Value {
        self.args.cast::<Value>().wrapping_add(self.args.len())
    }

    /// `Closure::__invoke()`, which php calls through a trampoline
    /// (ZEND_ACC_CALL_VIA_TRAMPOLINE).
    pub(crate) fn is_closure_invoke(&self) -> bool {
        self.method_of.is_some() && self.name == "__invoke"
    }

    /// What prelude code can run as its callback: a builtin function (its
    /// direct calls of builtins are not in `native_calls`), an enum's
    /// `from()` or a closure.
    pub(crate) fn is_callback(&self) -> bool {
        match &self.method_of {
            None => self.hook.is_none(),
            Some((_, this)) => matches!(this, Value::Null) || self.is_closure_invoke(),
        }
    }
}

/// The classes whose constructors do not count their arguments: in php they
/// throw without parsing any (the private `__clone`s too), or parse them
/// quietly (DatePeriod's three signatures). IntlGregorianCalendar's counts
/// them itself.
const UNCOUNTED_CTORS: &[&str] = &[
    "Closure",
    "DatePeriod",
    "Dom\\Node",
    "FiberError",
    "HashContext",
    "InternalIterator",
    "IntlGregorianCalendar",
    "Io\\Poll\\Watcher",
    "ReflectionAttribute",
    "ReflectionReference",
    "SQLite3Result",
    "Time\\Duration",
    "WeakReference",
];

/// The native stack nested runs may take, in stacks of php's size: a level
/// (a callback, a magic method, a getIterator()) needs up to 11 times what
/// php's does.
pub(crate) const NESTED_SHARE: usize = if cfg!(debug_assertions) { 96 } else { 12 };

/// [`NESTED_SHARE`] of call_user_func(), call_user_func_array() and `$f()`,
/// which php nests up to its memory limit.
pub(crate) const USER_CALL_SHARE: usize = 64;

impl Vm {
    /// Whether parameter `idx` of the function `Instr::ResolveFunc` left in
    /// register `func` is by reference.
    pub(crate) fn resolved_param_is_ref(
        &self,
        top: usize,
        func: Reg,
        idx: u16,
    ) -> Result<bool, Thrown> {
        match self.stack[top].regs[func as usize] {
            Value::Int(f) if f >= 0 => self.arg_is_ref(top, &self.functions[f as usize].proto, idx),
            // (The call to an undefined function fails: no warning first.)
            _ => Ok(self.failing_arg_is_ref(top, None, idx)),
        }
    }

    /// Whether the argument an `*ArgIsRef` of frame `top` asks about binds to
    /// a by-reference parameter of `p`: the one at `idx`, or the one named
    /// by the [`Instr::ArgName`] that follows (zend_get_arg_num: an unknown
    /// name is the variadic's; without one zend_handle_named_arg throws,
    /// before the argument is fetched).
    pub(crate) fn arg_is_ref(
        &self,
        top: usize,
        p: &FunctionProto,
        idx: u16,
    ) -> Result<bool, Thrown> {
        let Some((name, args)) = self.asked_arg_name(top, idx) else {
            return Ok(param_is_ref(p, idx));
        };
        let pos = p
            .params
            .iter()
            .position(|q| !q.variadic && p.names[q.name as usize].as_bytes() == name.as_bytes());
        let to = match pos {
            Some(i) => Some(&p.params[i]),
            None => p.params.last().filter(|q| q.variadic),
        };
        self.check_arg_name(top, name, args, pos, to.is_some())?;
        Ok(to.is_some_and(|q| q.by_ref))
    }

    /// [`Vm::arg_is_ref`] for a method called statically. An unknown name is
    /// not the error of a method that the scope cannot call.
    pub(crate) fn static_arg_is_ref(
        &self,
        top: usize,
        m: Option<classes::ResolvedMethod>,
        idx: u16,
    ) -> Result<bool, Thrown> {
        let scope = self.stack[top].defining_class;
        match m {
            Some(m) if self.method_accessible(&m, scope) => self.arg_is_ref(top, &m.proto, idx),
            Some(m)
                if self
                    .lookup_method(m.defining_class, b"__callStatic")
                    .is_none() =>
            {
                Ok(self.failing_arg_is_ref(top, Some(m), idx))
            }
            _ => Ok(false),
        }
    }

    /// [`Vm::arg_is_ref`] where the call will fail: `m` is not accessible, or
    /// there is no such function or method. php has failed already: a variable
    /// sent by name does not warn first.
    pub(crate) fn failing_arg_is_ref(
        &self,
        top: usize,
        m: Option<classes::ResolvedMethod>,
        idx: u16,
    ) -> bool {
        let variable = matches!(self.asked_arg_name(top, idx),
            Some((_, args)) if args != rhp_bytecode::NO_ARGS);
        variable || m.is_some_and(|m| matches!(self.arg_is_ref(top, &m.proto, idx), Ok(true)))
    }

    /// zend_handle_named_arg's errors for the variable sent as `name` after
    /// the arguments in register `args`, for the parameter at `pos` or, if
    /// `known`, the variadic one.
    fn check_arg_name(
        &self,
        top: usize,
        name: &PhpStr,
        args: Reg,
        pos: Option<usize>,
        known: bool,
    ) -> Result<(), Thrown> {
        if args == rhp_bytecode::NO_ARGS {
            return Ok(());
        }
        if !known {
            return Err(unknown_named_param(name));
        }
        let Value::Array(sent) = &self.stack[top].regs[args as usize] else {
            return Ok(());
        };
        if pos.is_some_and(|i| sent.get(&ArrayKey::Int(i as i64)).is_some())
            || sent.get(&ArrayKey::Str(name.clone())).is_some()
        {
            return Err(overwrites_param(name));
        }
        Ok(())
    }

    /// The name an `*ArgIsRef` with `idx` [`rhp_bytecode::NAMED_ARG`] asks
    /// about, and its `args`: the next instruction's.
    pub(crate) fn asked_arg_name(&self, top: usize, idx: u16) -> Option<(&PhpStr, Reg)> {
        if idx != rhp_bytecode::NAMED_ARG {
            return None;
        }
        let f = &self.stack[top];
        match f.proto.code.get(f.pc()) {
            Some(rhp_bytecode::Instr::ArgName { name, args }) => {
                Some((&f.proto.names[*name as usize], *args))
            }
            _ => None,
        }
    }

    /// `name(...)` / `$name(...)` where `name` is an engine helper's: php
    /// looks the function up when the closure is made (`ns_name`, the
    /// namespaced name `name` fell back from, first), and user code has no
    /// such function (see [`is_helper_function`]). Returns the namespaced
    /// name when that is the function found. Other names are still resolved
    /// when the closure is called.
    pub(crate) fn check_fcc_name(
        &self,
        top: usize,
        name: &PhpStr,
        ns_name: NIdx,
    ) -> Result<Option<PhpStr>, Thrown> {
        let b = name.as_bytes();
        let n = b.strip_prefix(b"\\").unwrap_or(b);
        if !is_helper_function(n)
            || n.windows(2).any(|w| w == b"::")
            || self.stack[top].proto.is_internal()
        {
            return Ok(None);
        }
        let ns = (ns_name != rhp_bytecode::NO_NAME)
            .then(|| &self.stack[top].proto.names[ns_name as usize]);
        if let Some(ns) = ns.filter(|ns| {
            self.fn_names
                .contains_key(&ns.as_bytes().to_ascii_lowercase())
        }) {
            return Ok(Some(ns.clone()));
        }
        if self.fn_names.contains_key(&n.to_ascii_lowercase()) {
            return Ok(None);
        }
        Err(undefined_function(ns.unwrap_or(name)))
    }

    /// Name user function `idx` in php's function table.
    pub(crate) fn add_fn_name(&mut self, lc: Vec<u8>, idx: usize) {
        self.fn_names.insert(lc, idx);
    }

    /// The user function a direct call from `caller` to `name` (resolved by
    /// [`Vm::resolve_call`] to `user`) runs, `None` for a builtin, or `Err`
    /// when the call must fail as undefined. For an engine helper's name
    /// (see [`is_helper_function`]) prelude code always gets the builtin (a
    /// user function of that name doesn't shadow it), user code never does.
    pub(crate) fn engine_helper_call(
        caller: &FunctionProto,
        user: Option<usize>,
        name: &[u8],
    ) -> Result<Option<usize>, ()> {
        if !is_helper_function(name) {
            Ok(user)
        } else if caller.is_internal() {
            Ok(None)
        } else {
            user.map(Some).ok_or(())
        }
    }

    /// Dispatch a method call on `h` by name (generator methods, user method with
    /// visibility check, `__call` fallback, else errors). Shared by `CallMethod`
    /// and `CallMethodDyn`.
    #[allow(clippy::too_many_arguments)] // VM call-dispatch frame setup
    pub(crate) fn invoke_method(
        &mut self,
        top: usize,
        h: ObjectHandle,
        cls: ClassId,
        mname: &[u8],
        key: Option<&PhpStr>,
        dst: Reg,
        base: Reg,
        argc: u16,
    ) -> Result<(), Thrown> {
        let gid = h.borrow().id;
        if !self.generators.is_empty() && self.generators.contains_key(&gid) {
            let lc = mname.to_ascii_lowercase();
            if crate::generators::generator_method_name(&lc).is_some() {
                let args = self.builtin_window(top, None, base, argc);
                // A generator in a temporary is released by the call.
                let r = self.generator_method_call(top, h, &lc, &args);
                if self.release_pending() {
                    self.dtor_check = true;
                }
                let r = r?;
                self.reg_set(top, dst, r);
                return Ok(());
            }
        }
        let scope = self.stack[top].defining_class;
        let found = match self.method_check(cls, scope) {
            Some(check) => check(self, &h),
            None => Ok(()),
        };
        let found = match found.and_then(|()| self.get_method_by(cls, mname, key, scope)) {
            Ok(m) => m,
            Err(t) => {
                self.note_drop(&Value::Object(h));
                return Err(t);
            }
        };
        match found {
            Some(Found::Method(m)) => {
                let this = if m.is_static {
                    // ZEND_INIT_METHOD_CALL lets go of the object already.
                    let o = Value::Object(h);
                    self.note_drop(&o);
                    None
                } else {
                    Some(h)
                };
                self.enter_method(top, &m, this, cls, dst, base, argc)?;
            }
            Some(Found::Call(magic) | Found::CallStatic(magic)) => {
                let args = self.trampoline_args(top, mname, base, argc);
                self.push_trampoline(&magic, Some(h), cls, args, dst)?;
            }
            None if Some(cls) == self.incomplete_class => {
                return Err(self.incomplete_error(&h, "call a method"))
            }
            Some(Found::Enum(lc)) => {
                self.note_drop(&Value::Object(h));
                let args = (0..argc).map(|i| self.reg_get(top, base + i)).collect();
                let strict = self.stack[top].proto.strict_types;
                let r = self.enum_builtin_static(cls, &lc, args, strict)?;
                self.reg_set(top, dst, r);
            }
            None => {
                self.note_drop(&Value::Object(h));
                return Err(self.undefined_method(cls, mname));
            }
        }
        Ok(())
    }

    /// The arguments of `__call` / `__callStatic` for a call of `mname`
    /// (zend_copy_parameters_array). They leave the caller's registers, so
    /// that they are freed with the method's variables, before its `$this`.
    fn trampoline_args(&mut self, top: usize, mname: &[u8], base: Reg, argc: u16) -> [Value; 2] {
        let mut arr = rhp_values::PhpArray::new();
        for i in 0..argc {
            let v = std::mem::replace(&mut self.stack[top].regs[(base + i) as usize], Value::Null);
            arr.push(deref(&v));
        }
        [Value::str(trampoline_name(mname)), Value::Array(arr)]
    }

    /// Push the frame of the `__call` or `__callStatic` `m`.
    fn push_trampoline(
        &mut self,
        m: &classes::ResolvedMethod,
        this: Option<ObjectHandle>,
        called: ClassId,
        mut args: [Value; 2],
        dst: Reg,
    ) -> Result<(), Thrown> {
        let f = UnitFn {
            proto: m.proto.clone(),
            unit: m.unit,
        };
        let t = self.target(&f, Some(m.defining_class));
        if self.enter_trampoline(t, this.as_ref(), called, &mut args, dst) {
            return Ok(());
        }
        self.push_method_frame(m, this, called, Args::Slice(&args), dst)
    }

    /// [`Vm::push_trampoline`] for a call of `mname` with the arguments in
    /// the array `arr`.
    fn push_trampoline_args(
        &mut self,
        m: &classes::ResolvedMethod,
        this: Option<ObjectHandle>,
        called: ClassId,
        mname: &[u8],
        arr: Value,
        dst: Reg,
    ) -> Result<(), Thrown> {
        let args = trampoline_arg_array(&arr);
        drop(arr);
        let mut named = PhpArray::new();
        if let Value::Array(a) = &args {
            for (k, v) in a.iter().filter(|(k, _)| matches!(k, ArrayKey::Str(_))) {
                named.insert(k, v.clone());
            }
        }
        let args = [Value::str(trampoline_name(mname)), args];
        if named.is_empty() {
            return self.push_trampoline(m, this, called, args, dst);
        }
        let depth = self.stack.len();
        self.push_method_frame(m, this, called, Args::Slice(&args), dst)?;
        if self.stack.len() > depth {
            self.stack[depth].variadic_args = Some(named);
        }
        Ok(())
    }

    /// The common `C::m()`: an accessible method of a class that needs no
    /// fallback, with its `$this` and called class. A non-static method
    /// (`parent::m()`) takes the caller's `$this` when it is-a `cls`.
    /// `None`: take [`Vm::static_call_target`].
    #[inline(always)]
    fn static_call_fast(
        &self,
        top: usize,
        class: ClassRef,
        cls: ClassId,
        mname: &[u8],
        key: Option<&PhpStr>,
        ctor: bool,
    ) -> Option<(classes::ResolvedMethod, Option<ObjectHandle>, ClassId)> {
        let m = match key {
            Some(k) => self.lookup_method_str(cls, k)?,
            None => self.lookup_method(cls, if ctor { b"__construct" } else { mname })?,
        };
        let ok = !m.is_abstract
            && !self.hidden_to(self.stack[top].defining_class, &m)
            && (m.visibility == rhp_values::Visibility::Public
                || (!ctor && Some(m.defining_class) == self.stack[top].defining_class))
            && self.classes[m.defining_class as usize].kind != ClassKind::Trait;
        if !ok {
            return None;
        }
        if !m.is_static {
            let h = self
                .current_this(top)
                .filter(|h| self.class(h.borrow().class).ancestors.contains(&cls))?;
            let oc = h.borrow().class;
            return Some((m, Some(h), oc));
        }
        let called = match class {
            ClassRef::SelfClass | ClassRef::ParentClass | ClassRef::StaticClass => {
                self.stack[top].called_class.unwrap_or(cls)
            }
            _ => cls,
        };
        Some((m, None, called))
    }

    /// What `C::m()` run by frame `top` calls (ZEND_INIT_STATIC_METHOD_CALL):
    /// the method or magic method, its `$this` and called class. `ctor`:
    /// the call names `__construct` literally (php's CONSTRUCTOR operand).
    #[inline(never)]
    fn static_call_target(
        &mut self,
        top: usize,
        class: ClassRef,
        cls: ClassId,
        mname: &[u8],
        ctor: bool,
    ) -> Result<StaticTarget, Thrown> {
        let (fbc, magic) = if ctor {
            let Some(c) = self.lookup_method(cls, b"__construct") else {
                return Err(Thrown::error("Error", "Cannot call constructor"));
            };
            if let Some(h) = &self.current_this(top) {
                if h.borrow().class != c.defining_class
                    && c.visibility == rhp_values::Visibility::Private
                {
                    return Err(Thrown::error(
                        "Error",
                        format!(
                            "Cannot call private {}::__construct()",
                            lossless(self.class(cls).name.as_bytes())
                        ),
                    ));
                }
            }
            (c, None)
        } else {
            if self.class(cls).kind == ClassKind::Enum && self.lookup_method(cls, mname).is_none() {
                let lc = mname.to_ascii_lowercase();
                if self.is_enum_builtin(cls, &lc) {
                    return Ok(StaticTarget::Enum(lc));
                }
            }
            match self.get_static_method(cls, mname, top)? {
                None => return Err(self.undefined_method(cls, mname)),
                Some(Found::Method(m)) => (m, None),
                Some(Found::Call(m)) => (m, Some(false)),
                Some(Found::CallStatic(m)) => (m, Some(true)),
                Some(Found::Enum(lc)) => return Ok(StaticTarget::Enum(lc)),
            }
        };
        let is_static = magic.unwrap_or(fbc.is_static);
        let (this, called) = if !is_static {
            match self
                .current_this(top)
                .filter(|h| self.class(h.borrow().class).ancestors.contains(&cls))
            {
                Some(h) => {
                    let oc = h.borrow().class;
                    (Some(h), oc)
                }
                None => {
                    let name = if magic.is_some() {
                        mname
                    } else {
                        fbc.proto.name.as_bytes()
                    };
                    return Err(self.non_static_method_call(fbc.defining_class, name));
                }
            }
        } else {
            // LSB: self/parent forward the called class.
            let called = match class {
                ClassRef::SelfClass | ClassRef::ParentClass | ClassRef::StaticClass => {
                    self.stack[top].called_class.unwrap_or(cls)
                }
                _ => cls,
            };
            (None, called)
        };
        Ok(match magic {
            Some(_) => StaticTarget::Magic(fbc, this, called),
            None => StaticTarget::Method(fbc, this, called),
        })
    }

    /// Shared body for `C::m()` / `C::$m()` static dispatch (`ctor`: see
    /// [`Vm::static_call_target`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn do_call_static(
        &mut self,
        top: usize,
        class: ClassRef,
        mname: &[u8],
        key: Option<&PhpStr>,
        site: Option<&Cell<Site>>,
        dst: Reg,
        base: Reg,
        argc: u16,
        ctor: bool,
    ) -> Result<(), Thrown> {
        let cls = self.resolve_class_autoload(top, class)?;
        let named = (class, cls);
        if let Some((m, this, called)) = self.static_call_fast(top, class, cls, mname, key, ctor) {
            if let Some(site) = site {
                self.remember_static(top, site, named, &m, (this.as_ref(), called));
            }
            return self.enter_method(top, &m, this, called, dst, base, argc);
        }
        match self.static_call_target(top, class, cls, mname, ctor)? {
            StaticTarget::Enum(lc) => {
                let args: Vec<Value> = (0..argc).map(|i| self.reg_get(top, base + i)).collect();
                let strict = self.stack[top].proto.strict_types;
                let r = self.enum_builtin_static(cls, &lc, args, strict)?;
                self.reg_set(top, dst, r);
                Ok(())
            }
            StaticTarget::Magic(m, this, called) => {
                let args = self.trampoline_args(top, mname, base, argc);
                self.push_trampoline(&m, this, called, args, dst)
            }
            StaticTarget::Method(m, this, called) => {
                if let Some(site) = site {
                    self.remember_static(top, site, named, &m, (this.as_ref(), called));
                }
                self.enter_method(top, &m, this, called, dst, base, argc)
            }
        }
    }

    /// `InitMethod`: what [`Vm::invoke_method`] would throw for the method
    /// `name` of the value in `obj`, before the arguments run.
    #[inline(never)]
    pub(crate) fn init_method(
        &mut self,
        top: usize,
        obj: Reg,
        name: NIdx,
        site: &Cell<Site>,
    ) -> Result<(), Thrown> {
        let o = self.reg_r(top, obj)?;
        // An object of another class than the last one's. (An empty site is
        // filled at the call, which knows more.)
        if let (Value::Object(h), false) = (&o, site.get().is_empty()) {
            let cls = h.borrow().class;
            if self.find_method(top, site, (h, cls), name).is_some() {
                return Ok(());
            }
        }
        let name = self.stack[top].proto.names[name as usize].clone();
        self.method_callable(top, &o, name.as_bytes(), Some(&name))
    }

    /// `InitMethodDyn`.
    #[inline(never)]
    pub(crate) fn init_method_dyn(
        &mut self,
        top: usize,
        obj: Reg,
        name: Reg,
    ) -> Result<(), Thrown> {
        let o = self.reg_r(top, obj)?;
        let mname = dyn_method_name(&self.reg_r(top, name)?)?;
        self.method_callable(top, &o, &mname, None)
    }

    /// Whether `o->mname()` can be called from frame `top`.
    fn method_callable(
        &mut self,
        top: usize,
        o: &Value,
        mname: &[u8],
        key: Option<&PhpStr>,
    ) -> Result<(), Thrown> {
        let h = match o {
            Value::Object(h) => h,
            // (`__construct` reports the frame it is called from.)
            Value::Closure(_) => {
                let known: [&[u8]; 7] = [
                    b"__invoke",
                    b"bindTo",
                    b"call",
                    b"bind",
                    b"fromCallable",
                    b"getCurrent",
                    b"__construct",
                ];
                if known.iter().any(|n| n.eq_ignore_ascii_case(mname)) {
                    return Ok(());
                }
                return Err(Thrown::error(
                    "Error",
                    format!("Call to undefined method Closure::{}()", lossless(mname)),
                ));
            }
            o => {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Call to a member function {}() on {}",
                        lossless(mname),
                        rhp_builtins::zval_value_name(self, o)
                    ),
                ))
            }
        };
        let (cls, id) = {
            let o = h.borrow();
            (o.class, o.id)
        };
        if self.generators.contains_key(&id)
            && crate::generators::generator_method_name(&mname.to_ascii_lowercase()).is_some()
        {
            return Ok(());
        }
        let scope = self.stack[top].defining_class;
        if let Some(check) = self.method_check(cls, scope) {
            check(self, h)?;
        }
        if self.get_method_by(cls, mname, key, scope)?.is_none() {
            if Some(cls) == self.incomplete_class {
                return Err(self.incomplete_error(h, "call a method"));
            }
            return Err(self.undefined_method(cls, mname));
        }
        Ok(())
    }

    /// `InitStatic`: what [`Vm::do_call_static`] would throw for the method
    /// `name` of `class`, before the arguments run.
    #[inline(never)]
    pub(crate) fn init_static(
        &mut self,
        top: usize,
        class: ClassRef,
        name: &PhpStr,
        ctor: bool,
    ) -> Result<(), Thrown> {
        let mname = name.as_bytes();
        let cls = self.resolve_class_autoload(top, class)?;
        if self
            .static_call_fast(top, class, cls, mname, Some(name), ctor)
            .is_none()
        {
            self.static_call_target(top, class, cls, mname, ctor)?;
        }
        Ok(())
    }

    /// `$o->m(...)` with the arguments in an array (spread / named arguments):
    /// register `args` holds positional entries then named (string-keyed)
    /// ones. An undefined or inaccessible method goes to `__call` with the
    /// arguments array as is (php collects named arguments into it).
    pub(crate) fn call_method_args(
        &mut self,
        top: usize,
        obj: Reg,
        mname: Vec<u8>,
        args: Reg,
        dst: Reg,
    ) -> Result<(), Thrown> {
        let o = self.reg_r(top, obj)?;
        let arr = self.take_args(top, args);
        if let Value::Closure(_) = o {
            let (argv, named) = self.split_call_args(arr)?;
            let r = self.closure_method_named(&o, &mname, argv, named)?;
            self.reg_set(top, dst, r);
            return Ok(());
        }
        let Value::Object(h) = o else {
            return Err(Thrown::error(
                "Error",
                format!(
                    "Call to a member function {}() on {}",
                    lossless(&mname),
                    rhp_builtins::zval_value_name(self, &o)
                ),
            ));
        };
        let gid = h.borrow().id;
        if self.generators.contains_key(&gid) {
            let (argv, named) = self.split_call_args(arr.clone())?;
            let argv = if named.is_empty() {
                argv
            } else {
                self.place_method_named_args(
                    "Generator",
                    &Value::Object(h.clone()),
                    &mname,
                    argv,
                    named,
                )?
                .0
            };
            let lc = mname.to_ascii_lowercase();
            if crate::generators::generator_method_name(&lc).is_some() {
                let r = self.generator_method_call(top, h, &lc, &argv);
                let r = r?;
                self.reg_set(top, dst, r);
                return Ok(());
            }
        }
        let cls = h.borrow().class;
        let scope = self.stack[top].defining_class;
        if let Some(check) = self.method_check(cls, scope) {
            check(self, &h)?;
        }
        match self.get_method(cls, &mname, scope)? {
            Some(Found::Method(m)) => {
                let (argv, named) = self.split_call_args(arr)?;
                let of = (Some(m.defining_class), Some(&h));
                let argv = self.place_named_args(&m.proto, of, argv, named)?;
                self.push_method_frame(&m, Some(h.clone()), cls, Args::Slice(&argv), dst)
            }
            Some(Found::Call(magic) | Found::CallStatic(magic)) => {
                self.push_trampoline_args(&magic, Some(h.clone()), cls, &mname, arr, dst)
            }
            Some(Found::Enum(lc)) => {
                let (argv, named) = self.split_call_args(arr)?;
                let argv = self.enum_builtin_args(cls, &lc, argv, named)?;
                let strict = self.stack[top].proto.strict_types;
                let r = self.enum_builtin_static(cls, &lc, argv, strict)?;
                self.reg_set(top, dst, r);
                Ok(())
            }
            None => Err(self.undefined_method(cls, &mname)),
        }
    }

    /// `C::m(...)` with the arguments in an array (see [`Self::call_method_args`]):
    /// LSB and `$this` forwarding as for a window call; enum built-ins; an
    /// undefined or inaccessible method goes to `__callStatic`.
    pub(crate) fn call_static_args(
        &mut self,
        top: usize,
        class: ClassRef,
        mname: Vec<u8>,
        args: Reg,
        dst: Reg,
        ctor: bool,
    ) -> Result<(), Thrown> {
        let cls = self.resolve_class_autoload(top, class)?;
        let arr = self.take_args(top, args);
        match self.static_call_target(top, class, cls, &mname, ctor)? {
            StaticTarget::Enum(lc) => {
                let (argv, named) = self.split_call_args(arr)?;
                let argv = self.enum_builtin_args(cls, &lc, argv, named)?;
                let strict = self.stack[top].proto.strict_types;
                let r = self.enum_builtin_static(cls, &lc, argv, strict)?;
                self.reg_set(top, dst, r);
                Ok(())
            }
            StaticTarget::Magic(m, this, called) => {
                self.push_trampoline_args(&m, this, called, &mname, arr, dst)
            }
            StaticTarget::Method(m, this, called) => {
                let (argv, named) = self.split_call_args(arr)?;
                let of = (Some(m.defining_class), this.as_ref());
                let argv = self.place_named_args(&m.proto, of, argv, named)?;
                self.push_method_frame(&m, this, called, Args::Slice(&argv), dst)
            }
        }
    }

    /// The strict-types mode of the current caller (top of stack), for argument
    /// coercion of a call about to be made.
    pub(crate) fn caller_strict(&self) -> bool {
        self.stack
            .last()
            .map(|f| f.proto.strict_types)
            .unwrap_or(false)
    }

    /// Bind `args` into `frame` (which already carries its `$this`/scope) and
    /// enforce declared parameter types. On failure php raises the
    /// ArgumentCountError / TypeError from *inside* the callee: at the failing
    /// parameter's line, with the callee on the trace.
    pub(crate) fn bind_frame(
        &mut self,
        frame: &mut Frame,
        args: Args<'_>,
        caller: Option<bool>,
    ) -> Result<(), Thrown> {
        let proto = frame.proto.clone();
        // A named-argument call armed `pending_named` for this frame.
        let named = self.pending_named.take();
        if proto.flags.intersects(
            rhp_bytecode::ProtoFlags::DEPRECATED
                .union(rhp_bytecode::ProtoFlags::NODISCARD)
                .union(rhp_bytecode::ProtoFlags::BEFORE_ZPP),
        ) {
            let first = match &args {
                Args::Slice(s) => s.first().cloned(),
                Args::Window { top, base, argc } => {
                    (*argc > 0).then(|| self.stack[*top].regs[*base as usize].clone())
                }
            };
            self.call_attr_checks(frame, first.as_ref(), args.len())?;
        }
        let argc = args.len();
        frame.argc = argc as u32;
        if argc > proto.params.len() {
            frame.rare.reuse(&mut self.spare_rare);
        }
        let count_error = self.internal_arg_count_error(&proto, frame, argc);
        let bound = match args {
            Args::Slice(s) => bind_params(
                &proto,
                s.len(),
                |i, by_ref| if by_ref { s[i].clone() } else { deref(&s[i]) },
                frame,
            ),
            Args::Window { top, base, argc } => {
                if proto.params.iter().any(|p| p.by_ref) {
                    if !self.stack[top].proto.sent_vars.is_empty() {
                        self.refer_sent_vars(top, base, |i| param_is_ref(&proto, i));
                    }
                    if !self.stack[top].proto.send_kinds.is_empty() {
                        self.check_sends(top, &proto, frame.defining_class, None, base, argc)?;
                    }
                }
                // The window's temporaries move into the callee (php moves
                // arguments into the callee's frame, so they die with it).
                let f = &mut self.stack[top];
                let movable = base as usize >= f.proto.num_cvs as usize;
                let w = &mut f.regs[base as usize..base as usize + argc as usize];
                bind_params(
                    &proto,
                    argc as usize,
                    |i, by_ref| {
                        if !movable {
                            return if by_ref { w[i].clone() } else { deref(&w[i]) };
                        }
                        match std::mem::replace(&mut w[i], Value::Null) {
                            Value::Ref(rc) if !by_ref => rc.borrow().clone(),
                            Value::Undef => Value::Null,
                            v => v,
                        }
                    },
                    frame,
                )
            }
        };
        let failed = if count_error.is_some() {
            count_error.map(|e| (0, e))
        } else {
            if let Some((holes, extra)) = named {
                // (A trace of the count error shows them too.)
                if let (Err(_), Some(p)) = (&bound, proto.params.last().filter(|p| p.variadic)) {
                    frame.regs[p.cv as usize] = Value::Array(PhpArray::new());
                }
                bind_named_extra(&proto, frame, holes, extra);
            }
            // php's RECV checks the passed arguments' types in order before
            // the first missing one raises the count error.
            let typed = if proto.params.iter().any(|p| p.type_hint.is_some()) {
                let scope = frame.defining_class;
                self.check_arg_types(&proto, frame, caller, scope).err()
            } else {
                None
            };
            match bound {
                Err(missing) if typed.is_none() => {
                    Some((missing, self.arg_count_error(&proto, frame, argc)))
                }
                _ => typed,
            }
        };
        let Some((idx, err)) = failed else {
            if let Some(p) = proto.params.last().filter(|p| p.variadic) {
                if let Value::Array(a) = &frame.regs[p.cv as usize] {
                    if !a.is_empty() {
                        frame.variadic_args = Some(a.clone());
                    }
                }
            }
            return Ok(());
        };
        // A prelude callee has no file of its own: like an internal function,
        // the error belongs to the calling user frame (the throw site).
        let at = (!proto.is_internal()).then(|| {
            let line = proto.params.get(idx).map(|p| p.line).unwrap_or(0);
            (proto.debug.file.as_bytes().to_vec(), line)
        });
        let mut pushed = Frame::new(proto.clone(), frame.unit, Reg::MAX);
        std::mem::swap(&mut pushed, frame);
        self.stack.push(pushed);
        let t = self.materialize(err, at);
        // (`frame` is the empty one made for the swap.)
        let popped = self.stack.pop().expect("pushed frame");
        self.release_left_frame(popped);
        Err(t)
    }

    /// php's SEND_VAL_EX / SEND_VAR_NO_REF_EX for the call frame `top` is
    /// making to `proto` (its `send_kinds`): a temporary for a by-reference
    /// parameter throws, a call result that is no reference notices. The
    /// arguments below `end` are checked.
    #[cold]
    #[inline(never)]
    pub(crate) fn check_sends(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        scope: Option<ClassId>,
        shown: Option<&str>,
        base: Reg,
        end: u16,
    ) -> Result<(), Thrown> {
        let label = |i: u16| match proto.params.get(i as usize) {
            Some(p) if !p.variadic => {
                format!(" (${})", lossless(proto.names[p.name as usize].as_bytes()))
            }
            _ => String::new(),
        };
        let fname = match shown {
            Some(name) => name.to_string(),
            None => self.func_display_name(proto, scope),
        };
        let is_ref = |i: u16| i < end && param_is_ref(proto, i);
        self.check_sends_with(top, base, &fname, is_ref, label)
    }

    /// [`Vm::check_sends`] for a builtin called through a callable value.
    #[cold]
    #[inline(never)]
    pub(crate) fn check_sends_builtin(
        &mut self,
        top: usize,
        sig: &rhp_bytecode::signatures::Func,
        shown: Option<&str>,
        base: Reg,
        end: u16,
    ) -> Result<(), Thrown> {
        let param = |i: u16| {
            sig.params
                .get(i as usize)
                .or_else(|| sig.params.last().filter(|p| p.variadic()))
        };
        let is_ref = |i: u16| i < end && param(i).is_some_and(|p| p.by_ref() && !p.prefer_ref());
        let label = |i: u16| match param(i) {
            Some(p) if !p.variadic() => format!(" (${})", p.name),
            _ => String::new(),
        };
        self.check_sends_with(top, base, shown.unwrap_or(sig.name), is_ref, label)
    }

    /// [`Vm::check_sends`] for what the callable `c` runs.
    pub(crate) fn check_dyn_sends(
        &mut self,
        top: usize,
        c: &Value,
        base: Reg,
        end: u16,
    ) -> Result<(), Thrown> {
        // (Closure::__invoke stands for the closure, under its own name.)
        let invoked = builtins::zend::closures::closure_invoke_of(c);
        let (c, shown) = match &invoked {
            Some(closure) => (closure, Some("Closure::__invoke")),
            None => (c, None),
        };
        self.check_closure_sends(top, c, shown, base, end)
    }

    /// [`Vm::check_dyn_sends`] for a callable that is not `[$closure,
    /// '__invoke']`; `shown`: the name to report.
    pub(crate) fn check_closure_sends(
        &mut self,
        top: usize,
        c: &Value,
        shown: Option<&str>,
        base: Reg,
        end: u16,
    ) -> Result<(), Thrown> {
        if let Some((p, scope)) = self.callable_proto(c) {
            if p.params.iter().any(|q| q.by_ref) {
                self.check_sends(top, &p, scope, shown, base, end)?;
            }
        } else if let Some((_, sig)) = self.callable_builtin(c) {
            self.check_sends_builtin(top, sig, shown, base, end)?;
        }
        Ok(())
    }

    /// The arguments a call unpacked: values for by-reference parameters of
    /// `callable` go in references of their own (ZEND_SEND_UNPACK).
    fn refer_unpacked(&self, callable: &Value, args: &mut [Value]) {
        let refs = self.by_ref_args(callable, args.len());
        for (a, is_ref) in args.iter_mut().zip(refs) {
            if is_ref {
                refer_value(a);
            }
        }
    }

    fn check_sends_with(
        &mut self,
        top: usize,
        base: Reg,
        fname: &str,
        is_ref: impl Fn(u16) -> bool,
        label: impl Fn(u16) -> String,
    ) -> Result<(), Thrown> {
        let caller = self.stack[top].proto.clone();
        let pc = self.stack[top].pc() as u32 - 1;
        let start = caller.send_kinds.partition_point(|e| e.0 < pc);
        for &(at, idx, kind) in &caller.send_kinds[start..] {
            if at != pc {
                break;
            }
            if !is_ref(idx) || matches!(self.stack[top].regs[(base + idx) as usize], Value::Ref(_))
            {
                continue;
            }
            if kind == rhp_bytecode::SEND_VAR {
                self.diag(
                    builtins::E_NOTICE,
                    "Only variables should be passed by reference",
                )?;
                // sent in a reference of its own
                let slot = &mut self.stack[top].regs[(base + idx) as usize];
                let v = std::mem::replace(slot, Value::Null);
                *slot = Value::Ref(Rc::new(std::cell::RefCell::new(v)));
                continue;
            }
            // (Its operand goes first, FREE_OP1.)
            self.reg_set(top, base + idx, Value::Null);
            return Err(Thrown::error(
                "Error",
                format!(
                    "{fname}(): Argument #{}{} could not be passed by reference",
                    idx + 1,
                    label(idx)
                ),
            ));
        }
        Ok(())
    }

    /// The variables the caller, frame `top`, sent as copies
    /// ([`rhp_bytecode::Instr::SendVar`]) in the window at `base` to
    /// parameters that turn out to be by reference: each becomes a
    /// reference, and the window holds that.
    #[cold]
    #[inline(never)]
    pub(crate) fn refer_sent_vars(&mut self, top: usize, base: Reg, by_ref: impl Fn(u16) -> bool) {
        let caller = self.stack[top].proto.clone();
        for s in caller.sent_to(self.stack[top].pc() as u32 - 1) {
            let at = (base + s.idx) as usize;
            // (A reference already: the variable was undefined.)
            if by_ref(s.idx) && !matches!(self.stack[top].regs[at], Value::Ref(_)) {
                let rc = self.promote(top, s.cv);
                self.stack[top].regs[at] = Value::Ref(rc);
            }
        }
    }

    /// `SendVar` of a variable that is undefined. php's SEND_VAR_EX knows
    /// the callee: a by-reference parameter creates the variable as null, a
    /// by-value one reads it ("Undefined variable $x").
    #[cold]
    #[inline(never)]
    pub(crate) fn send_undef_var(&mut self, top: usize, dst: Reg, cv: Reg) -> Result<(), Thrown> {
        let proto = self.stack[top].proto.clone();
        let send = self.stack[top].pc() as u32 - 1;
        let sent = proto.sent_vars.iter().find(|s| s.send == send);
        let v = match sent {
            Some(s) => match self.sent_to(top, &proto.code[s.call as usize], s.call)? {
                Some(to) if self.send_is_ref(top, &to, s, dst - s.idx)? => {
                    Value::Ref(self.promote(top, cv))
                }
                Some(_) => self.undef_cv(top, cv)?,
                // php's call has failed already.
                None => Value::Null,
            },
            None => self.undef_cv(top, cv)?,
        };
        self.reg_set(top, dst, v);
        Ok(())
    }

    /// Whether the argument `s` goes to a by-reference parameter of `to`.
    /// php has checked the arguments sent before it (the window at `base`).
    fn send_is_ref(
        &mut self,
        top: usize,
        to: &SendTo,
        s: &rhp_bytecode::SentVar,
        base: Reg,
    ) -> Result<bool, Thrown> {
        let checked = !self.stack[top].proto.send_kinds.is_empty();
        match to {
            SendTo::Proto(p, scope) => {
                if checked && p.params.iter().any(|p| p.by_ref) {
                    self.at_call(top, s.call, |vm| {
                        vm.check_sends(top, p, *scope, None, base, s.idx)
                    })?;
                }
                Ok(param_is_ref(p, s.idx))
            }
            SendTo::Callable(c) => {
                if checked {
                    self.at_call(top, s.call, |vm| vm.check_dyn_sends(top, c, base, s.idx))?;
                }
                self.value_arg_is_ref(top, c, s.idx)
            }
            SendTo::Values => Ok(false),
        }
    }

    /// What the call `instr` at `call`, which frame `top` is sending
    /// arguments to, will run. `None`: it will fail.
    fn sent_to(
        &mut self,
        top: usize,
        instr: &rhp_bytecode::Instr,
        call: u32,
    ) -> Result<Option<SendTo>, Thrown> {
        use rhp_bytecode::Instr;
        let proto = self.stack[top].proto.clone();
        let name = |n: NIdx| proto.names[n as usize].as_bytes();
        Ok(match *instr {
            Instr::CallMethod { obj, name: n, .. } => self.method_sent_to(top, obj, name(n)),
            Instr::CallMethodDyn { obj, name: n, .. } => match self.reg_get(top, n) {
                Value::Str(n) => self.method_sent_to(top, obj, n.as_bytes()),
                _ => None,
            },
            Instr::CallStatic { class, name: n, .. } => {
                let ctor = name(n).eq_ignore_ascii_case(b"__construct");
                self.static_sent_to(top, call, class, name(n), ctor)?
            }
            Instr::CallStaticDyn { class, name: n, .. } => match self.reg_get(top, n) {
                Value::Str(n) => self.static_sent_to(top, call, class, n.as_bytes(), false)?,
                _ => None,
            },
            Instr::CallDyn { callee, .. } => {
                // (The call would fail the same way.)
                Some(SendTo::Callable(self.at_call(top, call, |vm| {
                    let c = vm.reg_r(top, callee)?;
                    if !matches!(c, Value::Closure(_)) {
                        vm.resolve_dynamic_call(&c)?;
                    }
                    Ok(c)
                })?))
            }
            Instr::NewCall { dst, .. } => {
                let m = match self.reg_get(top, dst) {
                    Value::Object(h) => self.lookup_method(h.borrow().class, b"__construct"),
                    _ => None,
                };
                // (Without a constructor php sends to a function that takes
                // anything.)
                Some(m.map_or(SendTo::Values, SendTo::method))
            }
            // A parent hook's parameter.
            _ => Some(SendTo::Values),
        })
    }

    /// Run `f` with frame `top` at the call at `call`, whose error it is if
    /// it fails.
    fn at_call<T>(
        &mut self,
        top: usize,
        call: u32,
        f: impl FnOnce(&mut Self) -> Result<T, Thrown>,
    ) -> Result<T, Thrown> {
        let pc = self.stack[top].pc();
        self.stack[top].set_pc(call as usize + 1);
        let r = f(self);
        // (An error is raised where the frame stands.)
        if r.is_ok() {
            self.stack[top].set_pc(pc);
        }
        r
    }

    /// [`Vm::sent_to`] for `$o->m()`, `$o` in register `obj`.
    pub(crate) fn method_sent_to(&self, top: usize, obj: Reg, name: &[u8]) -> Option<SendTo> {
        match self.reg_get(top, obj) {
            Value::Object(h) => {
                let scope = self.stack[top].defining_class;
                match self.get_method(h.borrow().class, name, scope).ok()?? {
                    Found::Method(m) => Some(SendTo::method(m)),
                    _ => Some(SendTo::Values),
                }
            }
            c @ Value::Closure(_) => {
                if name.eq_ignore_ascii_case(b"__invoke") {
                    return Some(SendTo::Callable(c));
                }
                let mut pair = PhpArray::new();
                pair.push(c);
                pair.push(Value::str(name));
                let found = self.resolve_callable(&Value::Array(pair)).is_ok();
                found.then_some(SendTo::Values)
            }
            _ => None,
        }
    }

    /// [`Vm::sent_to`] for the `C::m()` at `call`.
    fn static_sent_to(
        &mut self,
        top: usize,
        call: u32,
        class: ClassRef,
        name: &[u8],
        ctor: bool,
    ) -> Result<Option<SendTo>, Thrown> {
        self.at_call(top, call, |vm| vm.static_sent_now(top, class, name, ctor))
    }

    /// [`Vm::sent_to`] for a `C::m()`, asked by the running instruction.
    pub(crate) fn static_sent_now(
        &mut self,
        top: usize,
        class: ClassRef,
        name: &[u8],
        ctor: bool,
    ) -> Result<Option<SendTo>, Thrown> {
        let cls = self.resolve_class_autoload(top, class)?;
        Ok(match self.static_call_target(top, class, cls, name, ctor) {
            Ok(StaticTarget::Method(m, ..)) => Some(SendTo::method(m)),
            Ok(_) => Some(SendTo::Values),
            Err(_) => None,
        })
    }

    /// zend_std_get_constructor's visibility check for `new C` run by frame
    /// `top`: "Call to private C::__construct() from global scope".
    /// Engine-internal (prelude) code may construct anything.
    pub(crate) fn check_ctor_access(&self, top: usize, cls: ClassId) -> Result<(), Thrown> {
        let Some(m) = self.lookup_method(cls, b"__construct") else {
            return Ok(());
        };
        if m.visibility == rhp_values::Visibility::Public || self.stack[top].proto.is_internal() {
            return Ok(());
        }
        let scope = self.stack[top].defining_class;
        if self.method_accessible(&m, scope) {
            return Ok(());
        }
        let v = if m.visibility == rhp_values::Visibility::Private {
            "private"
        } else {
            "protected"
        };
        let from = match scope {
            Some(c) => format!("scope {}", lossless(self.class(c).name.as_bytes())),
            None => "global scope".to_string(),
        };
        Err(Thrown::error(
            "Error",
            format!(
                "Call to {v} {}::{}() from {from}",
                lossless(self.class(m.defining_class).name.as_bytes()),
                lossless(m.proto.name.as_bytes())
            ),
        ))
    }

    /// zpp's ArgumentCountError for a prelude function or a built-in class's
    /// prelude method called with an argument count its stub signature
    /// rejects (prelude code calling it is not checked, a callback is).
    #[inline]
    fn internal_arg_count_error(
        &mut self,
        proto: &FunctionProto,
        frame: &Frame,
        passed: usize,
    ) -> Option<Thrown> {
        if !proto.is_internal() {
            return None;
        }
        let caller = self.stack.len().checked_sub(1)?;
        if self.is_internal_frame(caller) && !frame.capture {
            return None;
        }
        // The signature's counts, looked up once per method or function
        // (a binary search of the signature table by name otherwise).
        let key = (
            frame.defining_class.unwrap_or(ClassId::MAX),
            proto.name.clone(),
        );
        let range = match self.arg_counts.get(&key) {
            Some(r) => *r,
            None => {
                let r = self
                    .internal_arg_counts(proto, frame.defining_class)
                    .map(|(_, _, range)| range);
                // Engine data (php reads the counts off the function).
                self.mem.uncounted(|| self.arg_counts.insert(key, r));
                r
            }
        };
        let (min, max) = range?;
        if passed >= min && max.is_none_or(|m| passed <= m) && passed <= proto.params.len() {
            return None;
        }
        self.internal_arg_count_slow(proto, frame, passed)
    }

    /// The signature an internal call is counted against: class and
    /// function name, minimum and maximum arguments; `None`: not counted.
    pub(crate) fn internal_arg_counts(
        &self,
        proto: &FunctionProto,
        class: Option<ClassId>,
    ) -> Option<(Option<&[u8]>, &'static str, ArgRange)> {
        use rhp_bytecode::signatures::Signature;
        Some(match class {
            Some(cls) if self.is_internal_class(cls) => {
                let cname = self.class(cls).name.as_bytes();
                let is = |name: &str| proto.name.as_bytes().eq_ignore_ascii_case(name.as_bytes());
                if is("__clone")
                    || is("__construct")
                        && UNCOUNTED_CTORS
                            .iter()
                            .any(|c| cname.eq_ignore_ascii_case(c.as_bytes()))
                {
                    return None;
                }
                // reflection_method_invoke refuses an abstract method before
                // zpp; the bodies count.
                if cname == b"ReflectionMethod" && (is("invoke") || is("invokeArgs")) {
                    return None;
                }
                let name = self.public_method_name(cls, proto.name.as_bytes());
                let st = rhp_bytecode::signatures::method(cname, name)?;
                // IntlCalendar::set() deprecates more than 2 arguments
                // before zpp counts them; its body checks the maximum.
                let max = if cname.eq_ignore_ascii_case(b"IntlCalendar")
                    && proto.name.as_bytes().eq_ignore_ascii_case(b"set")
                {
                    None
                } else {
                    st.max_args()
                };
                (Some(cname), st.name, (st.min_args(), max))
            }
            Some(_) => return None,
            None => {
                if proto.name.as_bytes() == b"intlgregcal_create_instance" {
                    return None;
                }
                let f = rhp_bytecode::signatures::function(proto.name.as_bytes())?;
                (None, f.name, (f.min_args(), f.max_args()))
            }
        })
    }

    #[cold]
    #[inline(never)]
    fn internal_arg_count_slow(
        &self,
        proto: &FunctionProto,
        frame: &Frame,
        passed: usize,
    ) -> Option<Thrown> {
        let (cname, fname, (min, max)) = self.internal_arg_counts(proto, frame.defining_class)?;
        let fits = passed >= min && max.is_none_or(|m| passed <= m);
        if fits && passed <= proto.params.len() {
            return None;
        }
        // The message name, built only on the way to an error.
        let name = match (cname, fname) {
            (Some(c), n) => format!("{}::{n}", lossless(c)),
            (None, n) => n.to_string(),
        };
        if let Some(e) = zpp_count_error(&name, min, max, passed) {
            return Some(e);
        }
        // php takes the argument but the prelude body declares no such
        // parameter (and reads none through func_get_args): refuse it rather
        // than ignore it.
        if passed > proto.params.len() && !proto.params.iter().any(|p| p.variadic) {
            return Some(Thrown::unsupported(
                format!("{name}() argument #{}", proto.params.len() + 1),
                "not implemented",
            ));
        }
        None
    }

    /// "Too few arguments to function f(), N passed[ in F on line L] and
    /// {exactly|at least} M expected" (zend_missing_arg_error).
    fn arg_count_error(&self, proto: &FunctionProto, frame: &Frame, passed: usize) -> Thrown {
        let required = required_params(proto);
        let declared = proto.params.iter().filter(|p| !p.variadic).count();
        let which = if required == declared {
            "exactly"
        } else {
            "at least"
        };
        let name = self.func_display_name(proto, frame.defining_class);
        if proto.is_internal() {
            let name = self.func_display_name(proto, frame.defining_class);
            // A built-in implemented in the PHP prelude reports like an
            // internal function (zend_wrong_parameters_count_error).
            let which = if proto.params.iter().any(|p| p.variadic) {
                "at least"
            } else {
                which
            };
            return Thrown::error(
                "ArgumentCountError",
                format!(
                    "{name}() expects {which} {required} argument{}, {passed} given",
                    if required == 1 { "" } else { "s" }
                ),
            );
        }
        let msg = match self.user_call_site() {
            Some((file, line)) => format!(
                "Too few arguments to function {name}(), {passed} passed in {} on line {line} and {which} {required} expected",
                lossless(&file)
            ),
            None => format!(
                "Too few arguments to function {name}(), {passed} passed and {which} {required} expected"
            ),
        };
        Thrown::error("ArgumentCountError", msg)
    }

    /// The `$this` of the current frame, if it is bound to an object.
    pub(crate) fn current_this(&self, top: usize) -> Option<ObjectHandle> {
        let Some(cv) = self.stack[top].proto.this_cv else {
            // An include or eval runs with its caller's `$this`.
            if let Some(caller) = self.stack[top].include_caller() {
                return self.current_this(caller);
            }
            // A closure whose body has no `$this` slot still has the bound
            // object (traces show `A->{closure}`).
            return self.stack[top].closure.as_ref()?.bound_this.clone();
        };
        match &self.stack[top].regs[cv as usize] {
            Value::Object(h) => Some(h.clone()),
            // Passed to a by-reference-capable argument slot, the register
            // was promoted to a reference cell.
            Value::Ref(rc) => match &*rc.borrow() {
                Value::Object(h) => Some(h.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// Synchronously call a method and return its value (re-entrant: used by
    /// magic methods like `__toString`/`__get` mid-opcode). Exceptions thrown
    /// inside are handled within the sub-run; if uncaught there, they propagate.
    pub(crate) fn call_sync(
        &mut self,
        method: &classes::ResolvedMethod,
        this: Option<ObjectHandle>,
        called_class: ClassId,
        args: Vec<Value>,
    ) -> Result<Value, Thrown> {
        self.call_sync_mode(method, this, called_class, args, None)
    }

    /// [`Self::call_sync`] with the caller's `strict_types` mode for the
    /// argument checks (an internal caller is always coercive).
    pub(crate) fn call_sync_mode(
        &mut self,
        method: &classes::ResolvedMethod,
        this: Option<ObjectHandle>,
        called_class: ClassId,
        args: Vec<Value>,
        caller: Option<bool>,
    ) -> Result<Value, Thrown> {
        let f = UnitFn {
            proto: method.proto.clone(),
            unit: method.unit,
        };
        self.run_proto_sync(
            f,
            this,
            Some(method.defining_class),
            Some(called_class),
            args,
            caller,
        )
    }

    /// Push a capture frame for `proto` and drive it to completion, returning
    /// its value (re-entrant; exceptions handled within the sub-run). The
    /// call takes the pending magic fetch mode, which then holds for its
    /// own frame only ([`Host::magic_fetch`]).
    pub(crate) fn run_proto_sync(
        &mut self,
        f: UnitFn,
        this: Option<ObjectHandle>,
        defining_class: Option<ClassId>,
        called_class: Option<ClassId>,
        args: Vec<Value>,
        caller: Option<bool>,
    ) -> Result<Value, Thrown> {
        let mode = std::mem::take(&mut self.pending_magic_fetch);
        if self.hold_throw {
            return Ok(Value::Null); // zend_call_function with an exception set
        }
        if self.closing_resources && self.stack.len() <= 1 && self.mem.oom_handled() {
            return self.closing_call_refused(&f.proto, defining_class);
        }
        let saved = std::mem::replace(&mut self.magic_fetch, (self.stack.len(), mode));
        let r = self.run_proto_frame(f, this, defining_class, called_class, args, caller);
        self.magic_fetch = saved;
        if self.closing_resources && self.stack.len() <= 1 {
            return self.closing_call_done(r);
        }
        r
    }

    /// zend_call_known_function: once the request is out of memory
    /// zend_call_function refuses every call, which is a fatal error; nothing
    /// more runs for this resource.
    #[cold]
    #[inline(never)]
    fn closing_call_refused(
        &mut self,
        proto: &FunctionProto,
        class: Option<ClassId>,
    ) -> Result<Value, Thrown> {
        let mut msg = b"Couldn't execute method ".to_vec();
        if let Some(c) = class {
            msg.extend_from_slice(self.class(c).name.as_bytes());
            msg.extend_from_slice(b"::");
        }
        msg.extend_from_slice(proto.name.as_bytes());
        let backtraces =
            rhp_builtins::Host::ini_get(self, b"fatal_error_backtraces").unwrap_or_default();
        let trace: &[u8] = if crate::ini_bool(&backtraces) {
            b"#0 {main}"
        } else {
            b""
        };
        self.last_error = Some((16, msg.clone(), b"Unknown".to_vec(), 0));
        self.display_error_trace(16, "Fatal error", &msg, b"Unknown", 0, trace);
        self.closing_status = Some(255);
        self.unclean_shutdown = true;
        self.hold_throw = true;
        Ok(Value::Null)
    }

    /// A call the closing resource list made has ended. No code is running
    /// that could catch its exception, so zend_call_function reports it at
    /// once (zend_throw_exception_internal). Unless the exception handler
    /// takes it that bails out, and nothing more runs for this resource.
    #[cold]
    #[inline(never)]
    pub(crate) fn closing_call_done(&mut self, r: Result<Value, Thrown>) -> Result<Value, Thrown> {
        let Some(t) = r
            .as_ref()
            .err()
            .cloned()
            .or_else(|| self.pending_throw.take())
        else {
            return r;
        };
        self.closing_resources = false;
        let ended = self.top_level_throw(t);
        self.closing_resources = true;
        self.enter_shutdown_scope();
        if let Some(status) = ended? {
            self.closing_status = Some(status);
            self.unclean_shutdown = true;
            self.hold_throw = true;
        }
        Ok(Value::Null)
    }

    #[inline(always)]
    fn run_proto_frame(
        &mut self,
        f: UnitFn,
        this: Option<ObjectHandle>,
        defining_class: Option<ClassId>,
        called_class: Option<ClassId>,
        args: Vec<Value>,
        caller: Option<bool>,
    ) -> Result<Value, Thrown> {
        let t = self.target(&f, defining_class);
        let args = match self.run_direct(t, this.as_ref(), called_class, None, args) {
            Ok(r) => return r,
            Err(args) => args,
        };
        match self.push_proto_frame(f, this, defining_class, called_class, args, caller)? {
            Ok(level) => self.run_nested(level),
            Err(generator) => Ok(generator),
        }
    }

    /// Bind a call's frame and push it (`Ok`: [`Vm::enter_php`]'s level), or
    /// make the generator the call returns (`Err`). A function of its own:
    /// the frame it builds must not stay on the native stack while the call
    /// runs, where nested calls count against zend.max_allowed_stack_size.
    #[inline(never)]
    fn push_proto_frame(
        &mut self,
        f: UnitFn,
        this: Option<ObjectHandle>,
        defining_class: Option<ClassId>,
        called_class: Option<ClassId>,
        args: Vec<Value>,
        caller: Option<bool>,
    ) -> Result<Result<Option<Box<PhpLevel>>, Value>, Thrown> {
        let proto = f.proto;
        let mut frame = self.new_frame(proto.clone(), f.unit, 0);
        if let (Some(cv), Some(obj)) = (proto.this_cv, this) {
            frame.regs[cv as usize] = Value::Object(obj);
        }
        frame.defining_class = defining_class;
        frame.called_class = called_class;
        frame.capture = true;
        self.bind_frame(&mut frame, Args::Slice(&args), caller)?;
        // The frame holds the arguments now: what only it holds is freed
        // before its `$this`.
        drop(args);
        self.bind_superglobals(&mut frame);
        if proto.starts_as_generator() {
            frame.capture = false;
            return Ok(Err(self.make_generator(frame)));
        }
        let level = self.enter_php(self.stack.len());
        self.stack.push(frame);
        Ok(Ok(level))
    }

    /// Call `t`, or the closure `cd` whose body it is, on the arena and run
    /// it to its end. The arguments come back when the general path has to
    /// make the call.
    #[inline(always)]
    pub(crate) fn run_direct(
        &mut self,
        t: &'static Target,
        this: Option<&ObjectHandle>,
        called: Option<ClassId>,
        cd: Option<&Rc<rhp_values::ClosureData>>,
        mut args: Vec<Value>,
    ) -> Result<Result<Value, Thrown>, Vec<Value>> {
        // (`pending_named`: a call with named arguments.)
        if self.pending_named.is_some()
            || !self.enters_quietly(self.stack.len())
            || !self.enter_captured(t, this, called, cd, &mut args)
        {
            return Err(args);
        }
        drop(args);
        Ok(self.run_nested(None))
    }

    /// Run the frame just pushed to its end from Rust code (`level` is
    /// [`Vm::enter_php`]'s); exceptions are handled within.
    #[inline(always)]
    fn run_nested(&mut self, level: Option<Box<PhpLevel>>) -> Result<Value, Thrown> {
        let r = self.run_from(self.stack.len() - 1);
        if let Some(level) = level {
            self.leave_php(*level);
        }
        r
    }

    #[inline(always)]
    fn run_from(&mut self, base: usize) -> Result<Value, Thrown> {
        rhp_values::stack::deep_within(NESTED_SHARE, || self.run_from_here(base))
    }

    #[inline(always)]
    fn run_from_here(&mut self, base: usize) -> Result<Value, Thrown> {
        self.check_stack_limit_entered()?;
        loop {
            match self.run_frames() {
                Ok(v) => return Ok(v),
                Err(thrown) => self.catch_nested(thrown, base)?,
            }
        }
    }

    /// Unwind the nested run whose first frame is `base` to a `catch` or a
    /// `finally`; an error leaves the run.
    #[inline(never)]
    fn catch_nested(&mut self, thrown: Thrown, base: usize) -> Result<(), Thrown> {
        if !thrown.is_catchable() {
            // php's unwind_exit pops the callback's frames, so what the
            // calling builtin raises next is its own.
            return match self.unwind_exit(thrown, base, false)? {
                UnwindResult::Caught => Ok(()),
                UnwindResult::Escaped(t) => Err(t),
            };
        }
        match self.unwind(thrown, base)? {
            UnwindResult::Caught => Ok(()),
            UnwindResult::Escaped(t) => Err(t),
        }
    }

    /// zend_execute_ex's stack limit check for the frame just pushed by a
    /// nested run (a nested run takes machine stack): the Error is raised
    /// in that frame before its first instruction, so its trace shows the
    /// frame and no `catch` in it applies.
    #[inline(always)]
    fn check_stack_limit_entered(&mut self) -> Result<(), Thrown> {
        if rhp_builtins::zend::call_stack::overflowed() {
            return Err(self.stack_limit_entered_error());
        }
        Ok(())
    }

    #[cold]
    #[inline(never)]
    fn stack_limit_entered_error(&mut self) -> Thrown {
        let t = self.materialize(rhp_builtins::zend::call_stack::size_error(), None);
        self.stack.pop();
        t
    }

    /// A frame for a call of the closure `cd`, the general way: the captures
    /// are its first variables, then come the parameters.
    fn closure_frame(
        &mut self,
        cd: &Rc<rhp_values::ClosureData>,
        args: Args<'_>,
        caller: Option<bool>,
        dst: Reg,
    ) -> Result<Frame, Thrown> {
        let f = &self.closures[cd.fnidx as usize];
        let proto = f.proto.clone();
        let mut frame = self.new_frame(proto.clone(), f.unit, dst);
        for (i, cap) in cd.captures.iter().enumerate() {
            frame.regs[i] = cap.copy_slot();
        }
        // A rebound closure (`Closure::bind`/`bindTo`) overrides the captured
        // `$this` with the new object.
        if let (Some(cv), Some(obj)) = (proto.this_cv, &cd.bound_this) {
            frame.regs[cv as usize] = Value::Object(obj.clone());
        }
        frame.defining_class = cd.bound_class;
        frame.called_class = cd.bound_static;
        frame.closure = Some(cd.clone());
        self.bind_frame(&mut frame, args, caller)?;
        self.bind_superglobals(&mut frame);
        Ok(frame)
    }

    /// Run a closure to its end from Rust code (re-entrant; exceptions
    /// handled within).
    pub(crate) fn run_closure_sync(
        &mut self,
        cd: &Rc<rhp_values::ClosureData>,
        args: Args<'_>,
        caller: Option<bool>,
    ) -> Result<Value, Thrown> {
        let frame = self.closure_frame(cd, args, caller, 0)?;
        self.run_closure_frame(frame)
    }

    fn run_closure_frame(&mut self, mut frame: Frame) -> Result<Value, Thrown> {
        if frame.proto.starts_as_generator() {
            return Ok(self.make_generator(frame));
        }
        frame.capture = true;
        let level = self.enter_php(self.stack.len());
        self.stack.push(frame);
        self.run_nested(level)
    }

    /// [`Vm::run_closure_sync`] with arguments to give away.
    #[inline(never)]
    pub(crate) fn run_closure(
        &mut self,
        cd: &Rc<rhp_values::ClosureData>,
        args: Vec<Value>,
        caller: Option<bool>,
    ) -> Result<Value, Thrown> {
        let t = self.closure_target(cd);
        match self.run_direct(t, None, cd.bound_static, Some(cd), args) {
            Ok(r) => r,
            Err(args) => {
                let frame = self.closure_frame(cd, Args::Slice(&args), caller, 0)?;
                // The frame holds the arguments now.
                drop(args);
                self.run_closure_frame(frame)
            }
        }
    }

    /// Enter a closure that the PHP code of frame `top` calls.
    pub(crate) fn enter_closure_call(
        &mut self,
        top: usize,
        cd: &Rc<rhp_values::ClosureData>,
        call: CallRegs,
    ) -> Result<(), Thrown> {
        let fp: *mut Frame = &mut self.stack[top];
        // SAFETY: `fp` is the running frame.
        if unsafe { self.enter_closure(fp, cd, call) } {
            return Ok(());
        }
        let CallRegs { dst, base, argc } = call;
        let args = Args::Window { top, base, argc };
        let strict = self.caller_strict();
        let frame = self.closure_frame(cd, args, Some(strict), dst)?;
        if frame.proto.starts_as_generator() {
            self.deliver_generator(frame);
        } else {
            self.stack.push(frame);
        }
        Ok(())
    }

    /// `lc` names a built-in static method of enum `cls`: `cases()`, and
    /// `from()`/`tryFrom()` of a backed enum.
    pub(crate) fn is_enum_builtin(&self, cls: ClassId, lc: &[u8]) -> bool {
        match lc {
            b"cases" => true,
            b"from" | b"tryfrom" => self.class(cls).enum_backing.is_some(),
            _ => false,
        }
    }

    /// Built-in enum static methods: `cases()`, `from()`, `tryFrom()`,
    /// called from code in strict mode when `strict`.
    fn enum_builtin_static(
        &mut self,
        cls: ClassId,
        method_lc: &[u8],
        args: Vec<Value>,
        strict: bool,
    ) -> Result<Value, Thrown> {
        let (name, of) = self.enum_method(cls, method_lc);
        let of = |v| Some((of.clone().into(), v));
        // zend_enum_from_base parses its argument (int for an int-backed
        // enum, else string, or int|string in coercive mode) before it
        // loads the class.
        let int = self.class(cls).enum_backing == Some(rhp_bytecode::EnumBacking::Int);
        let parsed = self.in_native_call(name, of(Value::Null), &args, &[], |vm| {
            let want = usize::from(name != "cases");
            let fname = vm.enum_method_name(cls, name);
            if let Some(e) = zpp_count_error(&fname, want, Some(want), args.len()) {
                return Err(e);
            }
            args.first()
                .map(|v| vm.zpp_enum_value(&fname, int, &deref(v), strict))
                .transpose()
        })?;
        // A conversion to string is made in the argument itself.
        let shown = match (args.first().map(deref), &parsed) {
            (Some(v @ Value::Float(f)), Some(s @ Value::Str(b)))
                if f.fract() != 0.0 && b.as_bytes() == conv::to_string_bytes(&v) =>
            {
                vec![s.clone()]
            }
            (Some(Value::Object(_)), Some(s @ Value::Str(_))) => vec![s.clone()],
            _ => args,
        };
        self.in_native_call(name, of(Value::Null), &shown, &[], |vm| {
            vm.run_enum_builtin(cls, method_lc, parsed)
        })
    }

    /// The name of an enum's built-in method, and of its class.
    fn enum_method(&self, cls: ClassId, method_lc: &[u8]) -> (&'static str, String) {
        let m = match method_lc {
            b"from" => "from",
            b"tryfrom" => "tryFrom",
            _ => "cases",
        };
        (m, lossless(self.class(cls).name.as_bytes()).into_owned())
    }

    fn enum_method_name(&self, cls: ClassId, name: &str) -> String {
        format!("{}::{name}", lossless(self.class(cls).name.as_bytes()))
    }

    /// The arguments of an enum's built-in method, the named ones placed.
    pub(crate) fn enum_builtin_args(
        &mut self,
        cls: ClassId,
        method_lc: &[u8],
        args: Vec<Value>,
        named: NamedArgs,
    ) -> Result<Vec<Value>, Thrown> {
        use rhp_bytecode::signatures::{self, Signature};
        if named.is_empty() {
            return Ok(args);
        }
        let stub: &[u8] = if method_lc == b"cases" {
            b"UnitEnum"
        } else {
            b"BackedEnum"
        };
        let m = signatures::method(stub, method_lc).expect("the enum interfaces' stubs");
        let (name, class) = self.enum_method(cls, method_lc);
        let of = Some((class.into(), Value::Null));
        Ok(self
            .place_stub_named_args(name, of, m.params, m.min_args(), args, named)?
            .0)
    }

    /// The enum method itself; `input`: its parsed argument.
    fn run_enum_builtin(
        &mut self,
        cls: ClassId,
        method_lc: &[u8],
        input: Option<Value>,
    ) -> Result<Value, Thrown> {
        // Case values may be pending constant expressions: cases() evaluates
        // just the pending case constants (php's zend_enum_cases_func), while
        // from()/tryFrom() load the whole class (building the value table).
        if method_lc == b"cases" {
            let pending: Vec<Vec<u8>> = self
                .class(cls)
                .constants
                .iter()
                .filter(|(_, c)| matches!(c.init, Some(classes::ConstInit::EnumCase(_))))
                .map(|(k, _)| k.clone())
                .collect();
            let display = self.class(cls).name.as_bytes().to_vec();
            for name in pending {
                self.class_const_value(cls, &name, &display, false)?;
            }
        } else {
            self.update_class_constants(cls)?;
        }
        self.touch_enum_cases(cls);
        let enum_name = || lossless(self.class(cls).name.as_bytes()).into_owned();
        match method_lc {
            b"cases" => {
                let mut arr = rhp_values::PhpArray::new();
                for obj in &self.class(cls).enum_cases {
                    arr.push(Value::Object(obj.clone()));
                }
                Ok(Value::Array(arr))
            }
            b"from" | b"tryfrom" => {
                let is_try = method_lc == b"tryfrom";
                let backing = self.class(cls).enum_backing.ok_or_else(|| {
                    Thrown::error(
                        "Error",
                        format!(
                            "{}::{} is not a backed enum",
                            enum_name(),
                            if is_try { "tryFrom()" } else { "from()" }
                        ),
                    )
                })?;
                let input = input.unwrap_or(Value::Null);
                // The declared parameter type is int|string; other types are a TypeError.
                use rhp_bytecode::EnumBacking;
                let matches = |cv: &Value| -> bool {
                    match (backing, &input) {
                        (EnumBacking::Int, Value::Int(n)) => matches!(cv, Value::Int(m) if m == n),
                        (EnumBacking::Str, Value::Str(s)) => {
                            matches!(cv, Value::Str(cs) if cs.as_bytes() == s.as_bytes())
                        }
                        // Cross-type (e.g. int value against a string backing) never matches.
                        _ => false,
                    }
                };
                let cases = self.class(cls).enum_cases.clone();
                let value_key = rhp_values::PhpStr::from("value");
                for obj in &cases {
                    let val = obj.borrow().props().get(&value_key).cloned();
                    if let Some(v) = val {
                        if matches(&v) {
                            return Ok(Value::Object(obj.clone()));
                        }
                    }
                }
                if is_try {
                    return Ok(Value::Null);
                }
                // from(): no match -> ValueError.
                let shown = match &input {
                    Value::Str(s) => format!("\"{}\"", lossless(s.as_bytes())),
                    other => lossless(&conv::to_string_bytes(other)).into_owned(),
                };
                Err(Thrown::error(
                    "ValueError",
                    format!(
                        "{} is not a valid backing value for enum {}",
                        shown,
                        enum_name()
                    ),
                ))
            }
            _ => unreachable!("enum_builtin_static called with {:?}", method_lc),
        }
    }

    /// Invoke a PHP callable value synchronously (string function name,
    /// `[obj_or_class, method]`, an `__invoke` object, or a closure).
    /// Instance methods of a `Closure` value: `bindTo`, `call`, `__invoke`.
    /// [`Vm::closure_method`] with named arguments too.
    pub(crate) fn closure_method_named(
        &mut self,
        o: &Value,
        mname: &[u8],
        argv: Vec<Value>,
        named: Vec<(PhpStr, Value)>,
    ) -> Result<Value, Thrown> {
        // __invoke() takes the closure's own parameters; the variadic
        // `$args` of call() collects unknown names for the closure.
        let invoke = mname.eq_ignore_ascii_case(b"__invoke");
        let (argv, named) = if named.is_empty() || invoke {
            (argv, named)
        } else {
            self.place_method_named_args("Closure", o, mname, argv, named)?
        };
        Ok(match mname.to_ascii_lowercase().as_slice() {
            b"__invoke" if !named.is_empty() => {
                let args = argv.clone();
                self.in_closure_call("__invoke", o, &argv, &named, |vm| {
                    vm.call_named(o, args, named.clone(), None)
                })?
            }
            b"call" if !named.is_empty() && !argv.is_empty() => {
                let bound = self.in_closure_call("call", o, &argv, &named, |vm| {
                    vm.closure_call_target(o, &argv[0])
                })?;
                if matches!(bound, Value::Null) {
                    Value::Null
                } else {
                    let rest = argv[1..].to_vec();
                    let r = self.in_closure_call("call", o, &argv, &named, |vm| {
                        vm.call_named(&bound, rest, named.clone(), None)
                    });
                    self.closure_call_done(o, &bound);
                    r?
                }
            }
            _ => self.closure_method(o, mname, argv)?,
        })
    }

    /// Run `f` with `Closure->call(...)` or `Closure->__invoke(...)` on the
    /// trace: php runs the closure from that method's internal frame.
    pub(crate) fn in_closure_call(
        &mut self,
        name: &'static str,
        closure: &Value,
        args: &[Value],
        named: &[(PhpStr, Value)],
        f: impl FnOnce(&mut Self) -> Result<Value, Thrown>,
    ) -> Result<Value, Thrown> {
        let of = Some(("Closure".into(), closure.clone()));
        self.in_native_call(name, of, args, named, f)
    }

    /// Run `f` as the internal function `name`, or as that method of
    /// `method_of` (its class and object; null for a static one): a frame
    /// of the trace.
    pub(crate) fn in_native_call<R>(
        &mut self,
        name: &'static str,
        method_of: Option<(std::borrow::Cow<'static, str>, Value)>,
        args: &[Value],
        named: &[(PhpStr, Value)],
        f: impl FnOnce(&mut Self) -> Result<R, Thrown>,
    ) -> Result<R, Thrown> {
        self.native_calls.push(NativeCall {
            name,
            args: args as *const [Value],
            shown_str: 0,
            caller: self.stack.len() - 1,
            frameless_icall: false,
            named: named as *const [(PhpStr, Value)],
            method_of,
            hook: None,
        });
        let r = match f(self) {
            // An engine error is created with the call still on the trace.
            Err(e @ Thrown::Error { .. }) => Err(self.materialize(e, None)),
            r => r,
        };
        self.native_calls.pop();
        r
    }

    pub(crate) fn closure_method(
        &mut self,
        closure: &Value,
        mname: &[u8],
        args: Vec<Value>,
    ) -> Result<Value, Thrown> {
        let lc = mname.to_ascii_lowercase();
        if let Some(e) = native_method_count_error("Closure", &lc, args.len()) {
            return Err(e);
        }
        match lc.as_slice() {
            b"bindto" => {
                let new_this = args.first().cloned().unwrap_or(Value::Null);
                let scope = args.get(1).cloned().unwrap_or_else(|| Value::str("static"));
                self.in_closure_call("bindTo", closure, &args, &[], |vm| {
                    vm.bind_closure(
                        "Closure::bindTo",
                        1,
                        closure,
                        &new_this,
                        Some(&scope),
                        crate::closures::BindMode::Bind,
                    )
                })
            }
            b"call" => {
                // Temporarily binds `$this` AND the scope to the new object.
                let bound = self.in_closure_call("call", closure, &args, &[], |vm| {
                    vm.closure_call_target(closure, &args[0])
                })?;
                if matches!(bound, Value::Null) {
                    return Ok(Value::Null);
                }
                let rest = args[1..].to_vec();
                let r = self.in_closure_call("call", closure, &args, &[], |vm| {
                    vm.call_callable_value(&bound, rest)
                });
                self.closure_call_done(closure, &bound);
                drop(bound);
                if self.release_pending() {
                    self.note_drops(args.iter());
                }
                r
            }
            b"__invoke" => {
                let mut args = args;
                self.refer_unpacked(closure, &mut args);
                let shown = args.clone();
                self.in_closure_call("__invoke", closure, &shown, &[], |vm| {
                    vm.call_callable_value(closure, args)
                })
            }
            // zend_bad_method_call on Closure's private constructor.
            b"__construct" => {
                let from = match self.stack.last().and_then(|f| f.defining_class) {
                    Some(c) => format!("scope {}", lossless(self.class(c).name.as_bytes())),
                    None => "global scope".to_string(),
                };
                Err(Thrown::error(
                    "Error",
                    format!("Call to private method Closure::__construct() from {from}"),
                ))
            }
            _ => Err(Thrown::error(
                "Error",
                format!("Call to undefined method Closure::{}()", lossless(mname)),
            )),
        }
    }

    /// The calling scope a callable resolves against (zend_is_callable's
    /// `scope` / called scope / `$this`): the innermost frame.
    pub(crate) fn callable_scope(
        &self,
    ) -> (Option<ClassId>, Option<ClassId>, Option<ObjectHandle>) {
        if let Some((scope, called)) = self.fcc_scope.get() {
            return (scope, called, self.fcc_this.borrow().clone());
        }
        // Prelude (internal) methods act for their caller, as php's internal
        // functions do: the scope is the innermost user frame's.
        let n = self.stack.len();
        let user = (0..n).rev().find(|&i| !self.is_internal_frame(i));
        match user.or(n.checked_sub(1)) {
            Some(top) => (
                self.stack[top].defining_class,
                self.stack[top].called_class,
                self.current_this(top),
            ),
            None => (None, None, None),
        }
    }

    /// Autoload the class half of a callable that names an unloaded class
    /// (php's zend_is_callable looks classes up with autoloading).
    pub(crate) fn autoload_callable_class(&mut self, callable: &Value) -> Result<(), Thrown> {
        let class_of = |b: &[u8]| {
            (2..b.len())
                .rev()
                .find(|&i| b[i] == b':' && b[i - 1] == b':')
                .map(|i| b[..i - 1].to_vec())
        };
        let mut classes: Vec<Vec<u8>> = Vec::new();
        match deref(callable) {
            Value::Str(s) => classes.extend(class_of(s.as_bytes())),
            Value::Array(a) if a.len() == 2 => {
                if let Some(Value::Str(s)) = a.get(&ArrayKey::Int(0)).map(deref) {
                    classes.push(s.as_bytes().to_vec());
                }
                // `[C, "A::m"]`: the method half names a class too.
                if let Some(Value::Str(m)) = a.get(&ArrayKey::Int(1)).map(deref) {
                    classes.extend(class_of(m.as_bytes()));
                }
            }
            _ => {}
        }
        for c in classes {
            let lc = c.to_ascii_lowercase();
            if !matches!(lc.as_slice(), b"self" | b"parent" | b"static")
                && self.resolve_class_by_name(&c).is_err()
                && !self.try_autoload(&c)?
            {
                // php stops at a class it can't find: `[C, "A::m"]` with no
                // C never looks A up.
                break;
            }
        }
        Ok(())
    }

    /// Invoke a PHP callable value synchronously (string function name,
    /// `Class::method`, `[obj_or_class, method]`, an `__invoke` object, or a
    /// closure). A value that is not callable raises the Error php's dynamic
    /// call (`$f()`) does.
    pub(crate) fn call_callable_value(
        &mut self,
        callable: &Value,
        args: Vec<Value>,
    ) -> Result<Value, Thrown> {
        self.call_callable_value_mode(callable, args, None)
    }

    /// [`Vm::call_callable_value`] with the caller's mode for the argument
    /// checks: `Some(strict_types)` for a dynamic call from user code, `None`
    /// for a callback invoked by a builtin (always coercive, like php's
    /// internal callers, and no call site in the error).
    pub(crate) fn call_callable_value_mode(
        &mut self,
        callable: &Value,
        mut args: Vec<Value>,
        caller: Option<bool>,
    ) -> Result<Value, Thrown> {
        // `$f()` (CallDyn) resolves as a dynamic call, not a callable check.
        let dynamic = std::mem::take(&mut self.dyn_call);
        // A callback that is a closure: there is nothing to look up.
        if let (Value::Closure(cd), false) = (callable, dynamic) {
            if cd.wrapped.is_none() {
                // (It may change the variable it is called through.)
                let cd = cd.clone();
                self.fcc_scope.set(None);
                let t = self.closure_target(&cd);
                args = match self.run_direct(t, None, cd.bound_static, Some(&cd), args) {
                    Ok(r) => return r,
                    Err(args) => args,
                };
            }
        }
        if !dynamic && caller.is_none() {
            args = match self.call_checked(callable, args) {
                Ok(r) => return r,
                Err(args) => args,
            };
        }
        let c = deref(callable);
        // `[$closure, '__invoke']`: Closure::__invoke is internal, so the
        // closure runs as called from internal code.
        if let Some(cl) = builtins::zend::closures::closure_invoke_of(&c) {
            if dynamic {
                let refs = self.by_ref_args(&cl, args.len());
                self.refer_args(&mut args, |i| refs[i as usize]);
                self.refer_unpacked(&cl, &mut args);
            }
            let args = match self.callable_proto(&cl) {
                Some((proto, _)) => self.wrap_by_ref_args(&proto, "Closure::__invoke", args)?,
                None => match self.callable_builtin(&cl) {
                    Some((_, sig)) => self.wrap_builtin_ref_args(sig, "Closure::__invoke", args)?,
                    None => args,
                },
            };
            let shown = args.clone();
            return self.in_closure_call("__invoke", &cl, &shown, &[], |vm| {
                vm.call_callable_value_mode(&cl, args, None)
            });
        }
        // First-class callable: forward to the wrapped callable.
        if let Value::Closure(cd) = &c {
            if let Some(w) = &cd.wrapped {
                let w = (**w).clone();
                // Resolve it in the scope the callable was created in.
                let saved = self
                    .fcc_scope
                    .replace(Some((cd.bound_class, cd.bound_static)));
                let saved_this = self.fcc_this.replace(cd.bound_this.clone());
                // A dynamic call's raw arguments: references for the
                // wrapped callee's by-reference parameters, else values.
                let args = if dynamic {
                    let refs = self.by_ref_args(&w, args.len());
                    self.refer_args(&mut args, |i| refs[i as usize]);
                    self.refer_unpacked(&w, &mut args);
                    args.into_iter()
                        .zip(refs)
                        .map(|(a, is_ref)| if is_ref { a } else { deref(&a) })
                        .collect()
                } else {
                    args
                };
                let r = self.call_callable_value_mode(&w, args, caller);
                self.fcc_scope.set(saved);
                *self.fcc_this.borrow_mut() = saved_this;
                return r;
            }
        }
        let zpp = self.checked(callable).map(|c| c.callee.clone());
        let callee = if let Some(callee) = zpp {
            // The running builtin's zpp resolved this very argument.
            callee
        } else if dynamic && matches!(c, Value::Str(_) | Value::Array(_)) {
            self.resolve_dynamic_call(&c)?
        } else {
            let fcc = self.fcc_scope.take();
            self.autoload_callable_class(&c)?;
            self.fcc_scope.set(fcc);
            let resolved = self.resolve_callable(&c);
            // A first-class callable's creation scope applies to resolving it
            // only, not to whatever it then runs.
            self.fcc_scope.set(None);
            match resolved {
                Ok(callee) => callee,
                // Not callable: the Error php's dynamic call raises.
                Err(_) => self.resolve_dynamic_call(&c)?,
            }
        };
        // zend_call_function: a value for a by-reference parameter.
        let args = if dynamic {
            self.refer_dyn_args(&callee, &mut args);
            args
        } else {
            self.callee_by_ref_args(&callee, args)?
        };
        // A dynamic call's arguments come raw: whatever does not bind
        // parameters itself gets plain values.
        let args = if dynamic
            && matches!(
                callee,
                Callee::Magic(..) | Callee::EnumStatic(..) | Callee::ClosureMethod(..)
            ) {
            args.iter().map(deref).collect()
        } else {
            args
        };
        self.run_callee(callee, args, caller, dynamic)
    }

    /// Which of the first `n` parameters of `callable` are by reference.
    pub(crate) fn by_ref_args(&self, callable: &Value, n: usize) -> Vec<bool> {
        let proto = self.callable_proto(callable).map(|(p, _)| p);
        (0..n as u16)
            .map(|i| match &proto {
                Some(p) => param_is_ref(p, i),
                None => matches!(
                    self.builtin_callable_arg_is_ref(callable, i, 0, None),
                    Ok(true)
                ),
            })
            .collect()
    }

    /// Run a resolved callable (zend_call_known_function) with arguments
    /// already settled for its by-reference parameters; `dynamic`: a `$f()`
    /// call's raw arguments.
    pub(crate) fn run_callee(
        &mut self,
        callee: Callee,
        args: Vec<Value>,
        caller: Option<bool>,
        dynamic: bool,
    ) -> Result<Value, Thrown> {
        match callee {
            Callee::Closure(cd) => self.run_closure(&cd, args, caller),
            Callee::Function(f) => self.run_proto_sync(f, None, None, None, args, caller),
            Callee::Builtin(name) => {
                self.dyn_raw_args = dynamic;
                let r = self.invoke_builtin(&name, args, caller == Some(true));
                self.dyn_raw_args = false;
                r
            }
            Callee::Method(m, this, called) => self.call_sync_mode(&m, this, called, args, caller),
            Callee::Magic(m, this, called, name) => {
                let mut arr = PhpArray::new();
                for a in args {
                    arr.push(a);
                }
                self.call_sync_mode(
                    &m,
                    this,
                    called,
                    vec![Value::str(name), Value::Array(arr)],
                    caller,
                )
            }
            Callee::EnumStatic(cls, lc) => {
                self.enum_builtin_static(cls, &lc, args, caller == Some(true))
            }
            Callee::ClosureMethod(cd, lc) if lc == b"__invoke" => {
                let mut pair = PhpArray::new();
                pair.push(Value::Closure(cd));
                pair.push(Value::str("__invoke"));
                self.call_callable_value_mode(&Value::Array(pair), args, caller)
            }
            Callee::ClosureMethod(cd, lc) => {
                let args = args.iter().map(deref).collect();
                self.closure_method(&Value::Closure(cd), &lc, args)
            }
        }
    }

    /// `forward_static_call`: call `callable` as `call_user_func` does, but
    /// a static method whose class the caller's called scope extends runs
    /// with that called scope (late static binding forwarded).
    pub(crate) fn call_callable_forward(
        &mut self,
        callable: &Value,
        args: Vec<Value>,
    ) -> Result<Value, Thrown> {
        let c = deref(callable);
        let fwd = self.stack.last().and_then(|f| f.called_class);
        if let (Some(fwd), false) = (fwd, matches!(c, Value::Closure(_))) {
            self.autoload_callable_class(&c)?;
            let forwarded = |vm: &Self, called: ClassId| {
                if vm.classes[fwd as usize].ancestors.contains(&called) {
                    fwd
                } else {
                    called
                }
            };
            match self.resolve_callable(&c) {
                Ok(Callee::Method(m, None, called)) => {
                    let called = forwarded(self, called);
                    return self.call_sync_mode(&m, None, called, args, None);
                }
                Ok(Callee::Magic(m, None, called, name)) => {
                    let called = forwarded(self, called);
                    let mut arr = PhpArray::new();
                    for a in args {
                        arr.push(a);
                    }
                    let argv = vec![Value::str(name), Value::Array(arr)];
                    return self.call_sync_mode(&m, None, called, argv, None);
                }
                _ => {}
            }
        }
        self.call_callable_value_mode(callable, args, None)
    }

    /// A dynamic call's raw arguments (`$f($x)`), moved out of the window:
    /// a variable sent as a copy to a by-reference parameter of `callee`
    /// becomes a reference (as [`Vm::refer_sent_vars`]).
    fn refer_dyn_args(&mut self, callee: &Callee, args: &mut [Value]) {
        let proto = match callee {
            Callee::Closure(cd) => self.closures[cd.fnidx as usize].proto.clone(),
            Callee::Function(f) => f.proto.clone(),
            Callee::Method(m, ..) => m.proto.clone(),
            Callee::Builtin(name) => {
                use rhp_bytecode::signatures::Signature;
                if let Some(sig) = rhp_bytecode::signatures::function(name.as_bytes()) {
                    self.refer_args(args, |i| sig.by_ref(i as usize));
                    // (What is no reference still was unpacked.)
                    for (i, a) in args.iter_mut().enumerate() {
                        if sig.by_ref(i) {
                            refer_value(a);
                        }
                    }
                }
                return;
            }
            Callee::Magic(..) | Callee::EnumStatic(..) | Callee::ClosureMethod(..) => return,
        };
        if proto.params.iter().any(|p| p.by_ref) {
            self.refer_args(args, |i| param_is_ref(&proto, i));
        }
    }

    /// The variables the running frame sent as copies to the call it is at,
    /// for by-reference parameters: `args` gets references to them.
    fn refer_args(&mut self, args: &mut [Value], by_ref: impl Fn(u16) -> bool) {
        let Some(top) = self.stack.len().checked_sub(1) else {
            return;
        };
        let caller = self.stack[top].proto.clone();
        for s in caller.sent_to((self.stack[top].pc() as u32).wrapping_sub(1)) {
            let Some(a) = args.get_mut(s.idx as usize) else {
                break;
            };
            if by_ref(s.idx) && !matches!(a, Value::Ref(_)) {
                *a = Value::Ref(self.promote(top, s.cv));
            }
        }
    }

    /// [`Vm::wrap_by_ref_args`] for a resolved callee.
    pub(crate) fn callee_by_ref_args(
        &mut self,
        callee: &Callee,
        args: Vec<Value>,
    ) -> Result<Vec<Value>, Thrown> {
        if args.iter().all(|a| matches!(a, Value::Ref(_))) {
            return Ok(args);
        }
        let has_ref = |p: &FunctionProto| p.params.iter().any(|p| p.by_ref);
        match callee {
            Callee::Closure(cd) => {
                let proto = &self.closures[cd.fnidx as usize].proto;
                if !has_ref(proto) {
                    return Ok(args);
                }
                let proto = proto.clone();
                let name = lossless(proto.name.as_bytes()).into_owned();
                self.wrap_by_ref_args(&proto, &name, args)
            }
            Callee::Function(f) => {
                if !has_ref(&f.proto) {
                    return Ok(args);
                }
                let proto = f.proto.clone();
                let name = lossless(proto.name.as_bytes()).into_owned();
                self.wrap_by_ref_args(&proto, &name, args)
            }
            Callee::Method(m, ..) => {
                if !has_ref(&m.proto) {
                    return Ok(args);
                }
                let proto = m.proto.clone();
                let name = format!(
                    "{}::{}",
                    lossless(self.class(m.defining_class).name.as_bytes()),
                    lossless(proto.name.as_bytes())
                );
                self.wrap_by_ref_args(&proto, &name, args)
            }
            Callee::Builtin(name) => {
                let Some(sig) = rhp_bytecode::signatures::function(name.as_bytes()) else {
                    return Ok(args);
                };
                self.wrap_builtin_ref_args(sig, sig.name, args)
            }
            Callee::Magic(..) | Callee::EnumStatic(..) | Callee::ClosureMethod(..) => Ok(args),
        }
    }

    /// [`Vm::wrap_by_ref_args`] for a builtin.
    fn wrap_builtin_ref_args(
        &mut self,
        sig: &rhp_bytecode::signatures::Func,
        name: &str,
        mut args: Vec<Value>,
    ) -> Result<Vec<Value>, Thrown> {
        for (i, a) in args.iter_mut().enumerate() {
            let p = sig
                .params
                .get(i)
                .or_else(|| sig.params.last().filter(|p| p.variadic()));
            let Some(p) = p else { break };
            if !p.by_ref() || p.prefer_ref() || matches!(a, Value::Ref(_)) {
                continue;
            }
            let label = if p.variadic() {
                String::new()
            } else {
                format!(" (${})", p.name)
            };
            self.diag(
                builtins::E_WARNING,
                &format!(
                    "{}(): Argument #{}{label} must be passed by reference, value given",
                    name,
                    i + 1
                ),
            )?;
            let v = std::mem::replace(a, Value::Null);
            *a = Value::Ref(Rc::new(std::cell::RefCell::new(v)));
        }
        Ok(args)
    }

    /// zend_call_function's by-reference check for named arguments to a
    /// builtin, numbered by the parameter each one names.
    fn named_by_ref_args(
        &mut self,
        sig: &rhp_bytecode::signatures::Func,
        mut named: Vec<(PhpStr, Value)>,
    ) -> Result<Vec<(PhpStr, Value)>, Thrown> {
        for (name, a) in named.iter_mut() {
            let Some(i) = sig
                .params
                .iter()
                .position(|p| p.name.as_bytes() == name.as_bytes())
            else {
                continue;
            };
            let p = &sig.params[i];
            if !p.by_ref() || p.prefer_ref() || p.variadic() || matches!(a, Value::Ref(_)) {
                continue;
            }
            self.diag(
                builtins::E_WARNING,
                &format!(
                    "{}(): Argument #{} (${}) must be passed by reference, value given",
                    sig.name,
                    i + 1,
                    p.name
                ),
            )?;
            let v = std::mem::replace(a, Value::Null);
            *a = Value::Ref(Rc::new(std::cell::RefCell::new(v)));
        }
        Ok(named)
    }

    /// zend_call_function's by-reference parameters: a plain value passed
    /// to one is "f(): Argument #N ($x) must be passed by reference, value
    /// given", then passed in a fresh reference.
    pub(crate) fn wrap_by_ref_args(
        &mut self,
        proto: &FunctionProto,
        name: &str,
        mut args: Vec<Value>,
    ) -> Result<Vec<Value>, Thrown> {
        if !proto.params.iter().any(|p| p.by_ref) {
            return Ok(args);
        }
        let name = &*must_be_ref_name(name);
        for i in 0..args.len() {
            if matches!(args[i], Value::Ref(_)) || !param_is_ref(proto, i as u16) {
                continue;
            }
            // get_function_arg_name: a variadic position has no name.
            let label = match proto.params.get(i) {
                Some(p) if !p.variadic => {
                    format!(" (${})", lossless(proto.names[p.name as usize].as_bytes()))
                }
                _ => String::new(),
            };
            self.diag(
                builtins::E_WARNING,
                &format!(
                    "{name}(): Argument #{}{label} must be passed by reference, value given",
                    i + 1
                ),
            )?;
            let v = std::mem::replace(&mut args[i], Value::Null);
            args[i] = Value::Ref(Rc::new(std::cell::RefCell::new(v)));
        }
        Ok(args)
    }

    /// A frame for a call to `proto`, its registers from the pool.
    #[inline]
    pub(crate) fn new_frame(
        &mut self,
        proto: Rc<FunctionProto>,
        unit: UnitId,
        ret_dst: Reg,
    ) -> Frame {
        let regs = self.reg_pool.take(proto.num_registers as usize, self.mem);
        Frame::with_regs(proto, unit, ret_dst, regs)
    }

    /// Drop a returned frame as php's leave helper frees it, keeping its
    /// register file for the next call.
    #[inline]
    pub(crate) fn recycle_frame(&mut self, mut frame: Frame) {
        if !self.release_pending() {
            frame.release(self.gc);
        } else if !self.release_frame_held(&mut frame) {
            self.release_frame_noted(&mut frame, false);
        }
        let mut regs = frame.regs.take_vec();
        // The temporaries go before the rest of the frame (field order).
        regs.clear();
        if frame.rare.get().is_some() {
            self.spare_rare = frame.rare.emptied();
        }
        drop(frame);
        self.reg_pool.give(regs, self.mem);
    }

    /// Pop the current frame and deliver `value`. Returns `Some(value)` when the
    /// outermost frame returns (program done), else delivers to the caller.
    pub(crate) fn do_return(&mut self, value: Value) -> Option<Value> {
        let frame = self.stack.pop().expect("non-empty stack");
        if self
            .ctor_frames
            .last()
            .is_some_and(|c| c.0 == self.stack.len())
        {
            self.ctor_frames.pop();
        }
        if !self.readonly_reinit.is_empty() {
            self.close_reinit(self.stack.len());
        }
        self.include_writeback(&frame);
        // A synchronous (re-entrant) call returns its value to the Rust caller.
        if frame.capture {
            // The caller's copies of the arguments and of the result go
            // unseen.
            if self.release_pending() {
                self.dtor_check = true;
            }
            self.recycle_frame(frame);
            return Some(value);
        }
        match self.stack.len().checked_sub(1) {
            Some(caller) => {
                // Reg::MAX means "discard" (constructor / __clone return value).
                if frame.ret_dst != Reg::MAX {
                    if matches!(
                        value,
                        Value::Object(_) | Value::Array(_) | Value::Closure(_)
                    ) && self.frame_at_discarded_call(caller)
                    {
                        if frame.proto.is_internal() {
                            let (dst, mut frame) = (frame.ret_dst, frame);
                            let this = frame.proto.this_cv;
                            let this = this.map(|cv| {
                                std::mem::replace(&mut frame.regs[cv as usize], Value::Null)
                            });
                            self.recycle_frame(frame);
                            self.release_unused_internal(value, this.unwrap_or(Value::Null));
                            self.reg_set(caller, dst, Value::Null);
                            return None;
                        }
                        // ZEND_RETURN frees an unused result before the
                        // callee's variables and `$this` (the handles come
                        // back in that order).
                        let dst = frame.ret_dst;
                        let mut frame = frame;
                        if self.release_pending() {
                            let temps = frame.regs.iter().skip(frame.proto.num_cvs as usize);
                            self.note_drops(std::iter::once(&value).chain(temps));
                        }
                        drop(value);
                        // The returned temporary still holds it.
                        let n = (frame.proto.num_cvs as usize).min(frame.regs.len());
                        for slot in &mut frame.regs[n..] {
                            if let Value::Object(_) | Value::Array(_) | Value::Closure(_) = slot {
                                *slot = Value::Null;
                            }
                        }
                        self.recycle_frame(frame);
                        self.reg_set(caller, dst, Value::Null);
                        return None;
                    }
                    self.reg_set(caller, frame.ret_dst, value);
                }
                self.recycle_frame(frame);
                None
            }
            None => {
                // {main} finished: keep its globals for the shutdown sequence.
                self.finished_main = Some(frame);
                Some(value)
            }
        }
    }

    /// ZEND_GENERATOR_CREATE: the running frame leaves the stack and is the
    /// generator that its call returns ([`Vm::do_return`]'s result).
    #[cold]
    #[inline(never)]
    pub(crate) fn create_generator(&mut self) -> Option<Value> {
        let mut frame = self.stack.pop().expect("a running frame");
        let depth = self.stack.len();
        if self.ctor_frames.last().is_some_and(|c| c.0 == depth) {
            self.ctor_frames.pop();
        }
        if !self.readonly_reinit.is_empty() {
            self.close_reinit(depth);
        }
        if std::mem::replace(&mut frame.capture, false) {
            return Some(self.make_generator(frame));
        }
        self.deliver_generator(frame);
        None
    }

    /// The call of `frame`, a generator function's, returns to the frame on
    /// top. When that does not use the result (`new C` never does), no
    /// generator is made: the frame just goes.
    pub(crate) fn deliver_generator(&mut self, frame: Frame) {
        let caller = self.stack.len() - 1;
        let dst = frame.ret_dst;
        if dst == Reg::MAX {
            self.recycle_frame(frame);
        } else if self.frame_at_discarded_call(caller) {
            self.recycle_frame(frame);
            self.reg_set(caller, dst, Value::Null);
        } else {
            let gen = self.make_generator(frame);
            self.reg_set(caller, dst, gen);
        }
    }

    /// Enter the user function `t` on the general path: bind the arguments to
    /// the callee's CV registers and push. (The window is raw: arguments by
    /// reference arrive as `Value::Ref` and stay so, `bind_params` reads the
    /// others.)
    pub(crate) fn enter_known(
        &mut self,
        top: usize,
        t: &'static Target,
        CallRegs { dst, base, argc }: CallRegs,
    ) -> Result<(), Thrown> {
        let args = Args::Window { top, base, argc };
        self.push_user_frame(t.f.clone(), args, dst, t.sites)
    }

    /// Push a frame for a user function. `sites`: the body's, or null when
    /// they have to be looked up.
    fn push_user_frame(
        &mut self,
        callee: UnitFn,
        args: Args<'_>,
        dst: Reg,
        sites: *const Cell<Site>,
    ) -> Result<(), Thrown> {
        let is_generator = callee.proto.starts_as_generator();
        let mut frame = self.new_frame(callee.proto, callee.unit, dst);
        frame.sites = sites;
        self.bind_frame(&mut frame, args, Some(self.caller_strict()))?;
        self.bind_superglobals(&mut frame);
        if is_generator {
            self.deliver_generator(frame);
            return Ok(());
        }
        self.stack.push(frame);
        Ok(())
    }

    /// Take a call's argument array out of its register: the arguments go
    /// with the call, as those of a window do.
    pub(crate) fn take_args(&mut self, top: usize, r: Reg) -> Value {
        let f = &mut self.stack[top];
        if r < f.proto.num_cvs {
            return self.reg_get(top, r);
        }
        let v = std::mem::replace(&mut f.regs[r as usize], Value::Null);
        self.note_drop(&v);
        v
    }

    /// Split a call's argument array (a spread / named-argument call) into
    /// positional arguments and named ones (string keys).
    pub(crate) fn split_call_args(&self, arr: Value) -> Result<(Vec<Value>, NamedArgs), Thrown> {
        let mut pos = Vec::new();
        let mut named: NamedArgs = Vec::new();
        if let Value::Array(a) = if let Value::Ref(_) = arr {
            deref(&arr)
        } else {
            arr
        } {
            // (What places the named ones uses the room for them.)
            pos.reserve_exact(a.len());
            for (k, v) in a.iter() {
                match k {
                    ArrayKey::Int(_) => {
                        if !named.is_empty() {
                            return Err(Thrown::error(
                                "Error",
                                "Cannot use positional argument after named argument during unpacking",
                            ));
                        }
                        pos.push(v.clone());
                    }
                    ArrayKey::Str(s) => named.push((s.clone(), v.clone())),
                }
            }
        }
        Ok((pos, named))
    }

    /// `SliceArgs`: ZEND_SEND_ARRAY with a length.
    #[inline(never)]
    pub(crate) fn slice_args(
        &mut self,
        top: usize,
        dst: Reg,
        (arr, len): (Reg, Reg),
        skip: u32,
        callee: Reg,
    ) -> Result<(), Thrown> {
        let mut r = self.sliced_args(top, arr, len, skip as usize);
        if callee != rhp_bytecode::NO_ARGS {
            if let Ok(a) = &mut r {
                // (Warned about while the array is whole.)
                let args = a.iter().map(|(_, v)| v.clone()).collect();
                let c = self.reg_get(top, callee);
                let args = match self.callable_proto(&c) {
                    Some((p, scope)) if p.params.iter().any(|q| q.by_ref) => {
                        let name = self.func_display_name(&p, scope);
                        self.wrap_by_ref_args(&p, &name, args)?
                    }
                    Some(_) => args,
                    None => match self.callable_builtin(&c) {
                        Some((b, sig)) => self.wrap_builtin_ref_args(sig, b.name, args)?,
                        None => args,
                    },
                };
                *a = args
                    .into_iter()
                    .zip(0..)
                    .map(|(v, i)| (rhp_values::ArrayKey::Int(i), v))
                    .collect();
            }
        }
        // FREE_OP2, FREE_OP1: temporaries go before the call.
        self.free_operand(top, len);
        self.free_operand(top, arr);
        self.reg_set(top, dst, Value::Array(r?));
        Ok(())
    }

    /// Drop the temporary in register `r`; a variable stays.
    fn free_operand(&mut self, top: usize, r: Reg) {
        if r >= self.stack[top].proto.num_cvs {
            drop(self.take_args(top, r));
        }
    }

    fn sliced_args(
        &mut self,
        top: usize,
        arr: Reg,
        len: Reg,
        skip: usize,
    ) -> Result<PhpArray, Thrown> {
        let a = match self.reg_r(top, arr)? {
            Value::Array(a) => a,
            v => {
                return Err(Thrown::type_error(format!(
                    "call_user_func_array(): Argument #2 ($args) must be of type array, {} given",
                    rhp_builtins::zval_value_name(self, &v)
                )))
            }
        };
        let rest = a.len() as i64 - skip as i64;
        let mut n = match self.reg_r(top, len)? {
            Value::Int(n) => n,
            Value::Null => rest,
            v => {
                let strict = self.stack[top].proto.strict_types;
                let n = if strict { None } else { self.long_weak(&v)? };
                n.ok_or_else(|| {
                    Thrown::type_error(format!(
                        "array_slice(): Argument #3 ($length) must be of type ?int, {} given",
                        rhp_builtins::zval_value_name(self, &v)
                    ))
                })?
            }
        };
        if n < 0 {
            n += rest;
        }
        let mut out = PhpArray::new();
        for (_, v) in a.iter().skip(skip).take(n.clamp(0, rest.max(0)) as usize) {
            out.push(v.clone());
        }
        Ok(out)
    }

    /// php's `zend_handle_named_arg` + `zend_handle_undef_args`: place named
    /// arguments into `proto`'s parameter slots. Skipped parameters take
    /// their default (a constant one directly; a non-constant one through the
    /// prologue, via the hole mask); unknown names go to a variadic
    /// parameter. Arms `pending_named` for the frame push that must follow,
    /// if there is anything of the two.
    /// `of`: the method's class and object.
    pub(crate) fn place_named_args(
        &mut self,
        proto: &Rc<FunctionProto>,
        of: (Option<ClassId>, Option<&ObjectHandle>),
        args: Vec<Value>,
        named: Vec<(PhpStr, Value)>,
    ) -> Result<Vec<Value>, Thrown> {
        use rhp_bytecode::signatures::{Signature, U};
        if named.is_empty() {
            return Ok(args);
        }
        // A prelude method's parameters are those of its stub.
        let stub = of.0.filter(|_| proto.is_internal()).and_then(|c| {
            let name = self.public_method_name(c, proto.name.as_bytes());
            rhp_bytecode::signatures::method(self.class(c).name.as_bytes(), name)
        });
        let own = proto.params.iter().position(|p| p.variadic);
        let variadic = match stub {
            Some(m) => m.params.last().is_some_and(|p| p.variadic()),
            None => own.is_some(),
        };
        let find = |name: &[u8]| match stub {
            Some(m) => m
                .params
                .iter()
                .position(|p| !p.variadic() && p.name.as_bytes() == name),
            None => proto
                .params
                .iter()
                .position(|p| !p.variadic && proto.names[p.name as usize].as_bytes() == name),
        };
        let mut slots: Vec<Option<Value>> = args.into_iter().map(Some).collect();
        let mut extra: Vec<(PhpStr, Value)> = Vec::new();
        for (name, v) in named {
            let taken = || {
                Err(Thrown::error(
                    "Error",
                    format!(
                        "Named parameter ${} overwrites previous argument",
                        lossless(name.as_bytes())
                    ),
                ))
            };
            match find(name.as_bytes()) {
                Some(i) if i < slots.len() && slots[i].is_some() => return taken(),
                Some(i) => {
                    if slots.len() <= i {
                        slots.resize(i + 1, None);
                    }
                    slots[i] = Some(v);
                }
                None if variadic => {
                    if extra.iter().any(|(k, _)| k.as_bytes() == name.as_bytes()) {
                        return taken();
                    }
                    extra.push((name, v));
                }
                None => return Err(unknown_named_param(&name)),
            }
        }
        let mut holes = 0u64;
        for i in 0..slots.len() {
            if slots[i].is_some() {
                continue;
            }
            // (What a prelude method takes as `...$args` has only the
            // stub's default.)
            let default = match proto.params.get(i).filter(|p| !p.variadic) {
                _ if stub.is_some_and(|m| i < m.min_args()) => None,
                Some(p) => match &p.default {
                    Some(ParamDefault::Const(k)) => Some(proto.consts[*k as usize].clone()),
                    Some(ParamDefault::Init) => Some(Value::Null),
                    None => None,
                },
                None => match stub.and_then(|m| m.params.get(i)).and_then(|p| p.default()) {
                    Some(text) => Some(self.stub_default(text)?),
                    None => None,
                },
            };
            let unknown = stub
                .and_then(|m| m.params.get(i).filter(|_| i >= m.min_args()))
                .is_some_and(|p| p.flags & U != 0 || p.default().is_none());
            let v = match default {
                Some(v) if !unknown => v,
                _ => return Err(self.arg_not_passed(proto, of, &slots, (i, unknown))),
            };
            slots[i] = Some(v);
            if i < 64 && proto.params.get(i).is_some_and(|p| !p.variadic) {
                holes |= 1u64 << i;
            }
        }
        if holes != 0 || !extra.is_empty() {
            self.pending_named = Some((holes, extra));
        }
        Ok(slots.into_iter().flatten().collect())
    }

    /// zend_handle_undef_args' error for the argument `at.0`, thrown with
    /// the call on the trace. `at.1`: only its default is unknown.
    #[cold]
    fn arg_not_passed(
        &mut self,
        proto: &Rc<FunctionProto>,
        (class, this): (Option<ClassId>, Option<&ObjectHandle>),
        slots: &[Option<Value>],
        at: (usize, bool),
    ) -> Thrown {
        let (i, unknown) = at;
        let stub = class.filter(|_| proto.is_internal()).and_then(|c| {
            rhp_bytecode::signatures::method(self.class(c).name.as_bytes(), proto.name.as_bytes())
        });
        let param = match stub.and_then(|m| m.params.get(i)) {
            Some(p) => p.name.into(),
            None => lossless(proto.names[proto.params[i].name as usize].as_bytes()),
        };
        let what = if unknown {
            "must be passed explicitly, because the default value is not known"
        } else {
            "not passed"
        };
        let fname = self.func_display_name(proto, class);
        let err = Thrown::error(
            "ArgumentCountError",
            format!("{fname}(): Argument #{} (${param}) {what}", i + 1),
        );
        let unit = self.stack.last().map_or(0, |f| f.unit);
        let mut frame = Frame::new(proto.clone(), unit, Reg::MAX);
        frame.argc = slots.len() as u32;
        frame.defining_class = class;
        for (p, v) in proto.params.iter().zip(slots).filter(|(p, _)| !p.variadic) {
            frame.regs[p.cv as usize] = v.clone().unwrap_or(Value::Null);
        }
        if let (Some(cv), Some(o)) = (proto.this_cv, this) {
            frame.regs[cv as usize] = Value::Object(o.clone());
        }
        let at = (!proto.is_internal())
            .then(|| (proto.debug.file.as_bytes().to_vec(), proto.params[i].line));
        self.stack.push(frame);
        let t = self.materialize(err, at);
        self.stack.pop();
        t
    }

    /// [`Vm::place_named_args`] for a builtin, from its stub arginfo
    /// (zend_handle_named_arg, then zend_handle_undef_args for an internal
    /// function): a skipped optional parameter takes its stub default, and
    /// unknown names go to a variadic builtin's extra named arguments (which
    /// zpp then refuses). Parameters after the last one passed stay
    /// unpassed.
    pub(crate) fn place_builtin_named_args(
        &mut self,
        sig: &'static rhp_bytecode::signatures::Func,
        args: Vec<Value>,
        named: NamedArgs,
    ) -> Result<(Vec<Value>, NamedArgs), Thrown> {
        use rhp_bytecode::signatures::Signature;
        self.place_stub_named_args(sig.name, None, sig.params, sig.min_args(), args, named)
    }

    /// [`Vm::place_builtin_named_args`] for a native method's stub row.
    fn place_method_named_args(
        &mut self,
        class: &'static str,
        this: &Value,
        method: &[u8],
        args: Vec<Value>,
        named: NamedArgs,
    ) -> Result<(Vec<Value>, NamedArgs), Thrown> {
        use rhp_bytecode::signatures::Signature;
        let Some(m) = rhp_bytecode::signatures::method(class.as_bytes(), method) else {
            return Err(Thrown::unsupported(
                "named arguments to a method without arginfo",
                "deferred",
            ));
        };
        let of = Some((class.into(), this.clone()));
        self.place_stub_named_args(m.name, of, m.params, m.min_args(), args, named)
    }

    /// `name`, `of`: the function, as [`Vm::in_native_call`] takes it.
    fn place_stub_named_args(
        &mut self,
        name: &'static str,
        of: Option<(std::borrow::Cow<'static, str>, Value)>,
        params: &'static [rhp_bytecode::signatures::Param],
        required: usize,
        args: Vec<Value>,
        named: NamedArgs,
    ) -> Result<(Vec<Value>, NamedArgs), Thrown> {
        use rhp_bytecode::signatures::U;
        let variadic = params.last().is_some_and(|p| p.variadic());
        let mut slots: Vec<Option<Value>> = args.into_iter().map(Some).collect();
        let mut extra: NamedArgs = Vec::new();
        for (name, v) in named {
            let lossy = || lossless(name.as_bytes()).into_owned();
            let idx = params
                .iter()
                .position(|p| !p.variadic() && p.name.as_bytes() == name.as_bytes());
            match idx {
                Some(i) if i < slots.len() && slots[i].is_some() => {
                    return Err(Thrown::error(
                        "Error",
                        format!("Named parameter ${} overwrites previous argument", lossy()),
                    ));
                }
                Some(i) => {
                    if slots.len() <= i {
                        slots.resize(i + 1, None);
                    }
                    slots[i] = Some(v);
                }
                None if variadic => {
                    if extra.iter().any(|(k, _)| k.as_bytes() == name.as_bytes()) {
                        return Err(Thrown::error(
                            "Error",
                            format!("Named parameter ${} overwrites previous argument", lossy()),
                        ));
                    }
                    extra.push((name, v));
                }
                None => return Err(unknown_named_param(&name)),
            }
        }
        let by_ref = |i: usize| {
            params
                .get(i)
                .or_else(|| params.last().filter(|p| p.variadic()))
                .is_some_and(|p| p.by_ref())
        };
        // A call site that did not know the callee passes variables as
        // references; a by-value parameter takes the value.
        for (k, (_, v)) in extra.iter_mut().enumerate() {
            if !by_ref(params.len() + k) {
                *v = deref(v);
            }
        }
        // The call is on the trace already, a missing argument as null.
        let holes: Vec<bool> = slots.iter().map(Option::is_none).collect();
        let mut out: Vec<Value> = slots
            .into_iter()
            .enumerate()
            .map(|(i, v)| match v {
                Some(v) if by_ref(i) => v,
                Some(v) => deref(&v),
                None => Value::Null,
            })
            .collect();
        for (i, _) in holes.iter().enumerate().filter(|(_, hole)| **hole) {
            let p = &params[i];
            let v = self.in_native_call(name, of.clone(), &out, &extra, |vm| {
                match (i < required, p.default()) {
                    (false, Some(text)) if p.flags & U == 0 => vm.stub_default(text),
                    (missing, _) => {
                        let class = of.as_ref().map_or("", |(c, _)| c);
                        let sep = if of.is_some() { "::" } else { "" };
                        let what = if missing {
                            "not passed"
                        } else {
                            "must be passed explicitly, because the default value is not known"
                        };
                        Err(Thrown::error(
                            "ArgumentCountError",
                            format!(
                                "{class}{sep}{name}(): Argument #{} (${}) {what}",
                                i + 1,
                                p.name
                            ),
                        ))
                    }
                }
            })?;
            out[i] = if p.by_ref() {
                Value::Ref(Rc::new(std::cell::RefCell::new(v)))
            } else {
                v
            };
        }
        Ok((out, extra))
    }

    /// The builtin a callable value names, with its stub signature.
    pub(crate) fn callable_builtin(
        &self,
        c: &Value,
    ) -> Option<(
        &'static builtins::Builtin,
        &'static rhp_bytecode::signatures::Func,
    )> {
        if let Value::Closure(cd) = deref(c) {
            let w = cd.wrapped.as_ref()?;
            let saved = self
                .fcc_scope
                .replace(Some((cd.bound_class, cd.bound_static)));
            let r = self.callable_builtin(w);
            self.fcc_scope.set(saved);
            return r;
        }
        match self.resolve_callable(c).ok()? {
            Callee::Builtin(name) => {
                let b = builtins::lookup(&name)?;
                Some((b, rhp_bytecode::signatures::function(b.name.as_bytes())?))
            }
            _ => None,
        }
    }

    /// The `__call` / `__callStatic` a callable value reaches for a method
    /// it does not have.
    #[allow(clippy::type_complexity)]
    fn callable_magic(
        &self,
        c: &Value,
    ) -> Option<(
        classes::ResolvedMethod,
        Option<ObjectHandle>,
        ClassId,
        Vec<u8>,
    )> {
        if let Value::Closure(cd) = deref(c) {
            return self.callable_magic_in(cd.wrapped.as_ref()?, &cd);
        }
        match self.resolve_callable(c).ok()? {
            Callee::Magic(m, this, called, name) => Some((m, this, called, name)),
            _ => None,
        }
    }

    /// [`Vm::callable_magic`] for the callable `w` first-class callable
    /// `cd` wraps, in the scope it was made in.
    #[allow(clippy::type_complexity)]
    pub(crate) fn callable_magic_in(
        &self,
        w: &Value,
        cd: &rhp_values::ClosureData,
    ) -> Option<(
        classes::ResolvedMethod,
        Option<ObjectHandle>,
        ClassId,
        Vec<u8>,
    )> {
        let saved = self
            .fcc_scope
            .replace(Some((cd.bound_class, cd.bound_static)));
        let r = self.callable_magic(w);
        self.fcc_scope.set(saved);
        r
    }

    /// `NewV`: `new C(...)` with unpacked or named arguments.
    #[inline(never)]
    pub(crate) fn exec_new_v(
        &mut self,
        top: usize,
        dst: Reg,
        class: ClassRef,
        args: Reg,
    ) -> Result<(), Thrown> {
        let obj = self.new_alloc(top, class, None);
        let obj = self.new_or_none(top, dst, obj)?;
        self.reg_set(top, dst, Value::Object(obj));
        self.exec_new_call_v(top, dst, args)
    }

    /// `NewCallV`: [`Vm::exec_new_call`] with the arguments in an array.
    pub(crate) fn exec_new_call_v(
        &mut self,
        top: usize,
        dst: Reg,
        args: Reg,
    ) -> Result<(), Thrown> {
        let Value::Object(obj) = self.reg_get(top, dst) else {
            return Ok(());
        };
        let r = self.new_construct_v(top, &obj, args);
        if r.is_err() {
            self.ctor_failed(&obj);
        }
        r
    }

    /// `exit` leaves the frames from `base` on (php's unwind_exit): the
    /// objects whose constructor or its arguments still run are not
    /// destructed.
    #[cold]
    #[inline(never)]
    pub(crate) fn forget_unmade(&mut self, base: usize) {
        while let Some((_, ptr)) = self.ctor_frames.pop_if(|c| c.0 >= base) {
            self.destructibles.retain(|d| Rc::as_ptr(d) as usize != ptr);
        }
        for i in base..self.stack.len() {
            let f = &self.stack[i];
            let at = (f.pc() as rhp_bytecode::Pc).saturating_sub(1);
            for &(start, end, dst) in &f.proto.new_ranges {
                if let (true, Value::Object(h)) = (at > start && at < end, &f.regs[dst as usize]) {
                    self.destructibles.retain(|d| !Rc::ptr_eq(d, h));
                }
            }
        }
    }

    /// zend_object_store_ctor_failed: `obj` will not be destructed.
    #[cold]
    pub(crate) fn ctor_failed(&mut self, obj: &ObjectHandle) {
        self.destructibles.retain(|d| !Rc::ptr_eq(d, obj));
    }

    fn new_construct_v(&mut self, top: usize, obj: &ObjectHandle, args: Reg) -> Result<(), Thrown> {
        let cls = obj.borrow().class;
        if let Some(m) = self.lookup_method(cls, b"__construct") {
            let arr = self.take_args(top, args);
            let (argv, named) = self.split_call_args(arr)?;
            let of = (Some(m.defining_class), Some(obj));
            let argv = self.place_named_args(&m.proto, of, argv, named)?;
            // As new_construct: a constructor that throws skips __destruct.
            let tracked = !self.destructibles.is_empty()
                && self.destructibles.iter().rev().any(|d| Rc::ptr_eq(d, obj));
            let ptr = Rc::as_ptr(obj) as usize;
            self.push_method_frame(&m, Some(obj.clone()), cls, Args::Slice(&argv), Reg::MAX)?;
            // (A generator's body has no frame yet.)
            if tracked && self.stack.len() > top + 1 {
                self.ctor_frames.push((self.stack.len() - 1, ptr));
            }
        } else {
            self.new_without_ctor(top, args)?;
        }
        Ok(())
    }

    /// `new C(...)` of a class without a constructor: php calls
    /// zend_pass_function, which has no parameters.
    #[cold]
    pub(crate) fn new_without_ctor(&mut self, top: usize, args: Reg) -> Result<(), Thrown> {
        let arr = self.take_args(top, args);
        let (_, named) = self.split_call_args(arr)?;
        match named.first() {
            Some((name, _)) => Err(unknown_named_param(name)),
            None => Ok(()),
        }
    }

    /// Call a callable value with positional and named arguments.
    pub(crate) fn call_named(
        &mut self,
        c: &Value,
        mut args: Vec<Value>,
        named: Vec<(PhpStr, Value)>,
        caller: Option<bool>,
    ) -> Result<Value, Thrown> {
        if !named.is_empty() {
            // `[$closure, '__invoke']` of a builtin's closure: the
            // arguments bind as Closure::__invoke's.
            if let Some(cl) = builtins::zend::closures::closure_invoke_of(c) {
                if let Some((b, sig)) = self.callable_builtin(&cl) {
                    use rhp_bytecode::signatures::Signature;
                    let (args, extra) = self.place_stub_named_args(
                        "__invoke",
                        Some(("Closure".into(), cl.clone())),
                        sig.params,
                        sig.min_args(),
                        args,
                        named,
                    )?;
                    return self.run_builtin_sig(b, Some(sig), args, &extra, false, false, false);
                }
            }
            self.autoload_callable_class(c)?;
            match self.callable_proto(c) {
                Some((p, cls)) => {
                    let this = self.callable_this(c);
                    args = self.place_named_args(&p, (cls, this.as_ref()), args, named)?
                }
                None => match self.callable_builtin(c) {
                    Some((b, sig)) => {
                        let args =
                            self.callee_by_ref_args(&Callee::Builtin(b.name.to_string()), args)?;
                        let named = if self.dyn_call {
                            // (`$f(...['array' => []])`: unpacked.)
                            let by_ref = |n: &PhpStr| {
                                let mut params = sig.params.iter();
                                params.any(|p| p.by_ref() && p.name.as_bytes() == n.as_bytes())
                            };
                            let mut named = named;
                            for (n, v) in &mut named {
                                if by_ref(n) {
                                    refer_value(v);
                                }
                            }
                            named
                        } else {
                            self.named_by_ref_args(sig, named)?
                        };
                        let (args, extra) = self.place_builtin_named_args(sig, args, named)?;
                        // Z_PARAM_VARIADIC_WITH_NAMED: forwarded.
                        if b.name == "call_user_func" && !args.is_empty() {
                            let r = self.in_native_call(b.name, None, &args, &extra, |vm| {
                                vm.call_named(&args[0], args[1..].to_vec(), extra.clone(), None)
                            });
                            if self.release_pending() {
                                self.note_drops(args.iter().chain(extra.iter().map(|(_, v)| v)));
                            }
                            return r;
                        }
                        let strict = caller == Some(true);
                        return self.run_builtin_sig(
                            b,
                            Some(sig),
                            args,
                            &extra,
                            false,
                            false,
                            strict,
                        );
                    }
                    None => match self.callable_magic(c) {
                        // A trampoline: __call gets the named arguments
                        // under their names in its $args array.
                        Some((m, this, called, name)) => {
                            let mut arr = PhpArray::new();
                            for a in args {
                                arr.push(deref(&a));
                            }
                            for (k, v) in named {
                                arr.insert(ArrayKey::Str(k), deref(&v));
                            }
                            let argv = vec![Value::str(name), Value::Array(arr)];
                            return self.call_sync_mode(&m, this, called, argv, caller);
                        }
                        None => {
                            // `E::from(...)` holds the callable it was made of.
                            let wrapped = match c {
                                Value::Closure(cd) => cd.wrapped.as_deref(),
                                _ => None,
                            };
                            let Ok(callee) = self.resolve_callable(wrapped.unwrap_or(c)) else {
                                return self.call_callable_value_mode(c, args, caller);
                            };
                            return match callee {
                                Callee::ClosureMethod(cd, lc) => {
                                    let args = args.iter().map(deref).collect();
                                    let cl = Value::Closure(cd);
                                    self.closure_method_named(&cl, &lc, args, named)
                                }
                                Callee::EnumStatic(cls, lc) => {
                                    let args = self.enum_builtin_args(cls, &lc, args, named)?;
                                    self.run_callee(
                                        Callee::EnumStatic(cls, lc),
                                        args,
                                        caller,
                                        false,
                                    )
                                }
                                _ => Err(Thrown::unsupported(
                                    "named arguments to this callable",
                                    "deferred",
                                )),
                            };
                        }
                    },
                },
            }
        }
        self.call_callable_value_mode(c, args, caller)
    }

    /// Whether the builtin callable `c` takes the argument by reference
    /// (see [`Vm::arg_is_ref`]).
    #[inline(never)]
    pub(crate) fn builtin_callable_arg_is_ref(
        &self,
        c: &Value,
        idx: u16,
        top: usize,
        name: Option<(&PhpStr, Reg)>,
    ) -> Result<bool, Thrown> {
        use rhp_bytecode::signatures::Signature;
        if let Value::Closure(cd) = c {
            return match cd.wrapped.as_deref() {
                Some(w) => self.builtin_callable_arg_is_ref(w, idx, top, name),
                None => Ok(false),
            };
        }
        let Ok(Callee::Builtin(n)) = self.resolve_callable(c) else {
            return Ok(false);
        };
        let Some(s) = rhp_bytecode::signatures::function(n.as_bytes()) else {
            return Ok(false);
        };
        match name {
            None => Ok(s.by_ref(idx as usize)),
            Some((name, args)) => {
                let pos = s
                    .params
                    .iter()
                    .position(|q| !q.variadic() && q.name.as_bytes() == name.as_bytes());
                let to = match pos {
                    Some(i) => Some(&s.params[i]),
                    None => s.params.last().filter(|q| q.variadic()),
                };
                self.check_arg_name(top, name, args, pos, to.is_some())?;
                Ok(to.is_some_and(|q| q.by_ref()))
            }
        }
    }

    /// The object the callable value `c` runs on.
    fn callable_this(&self, c: &Value) -> Option<ObjectHandle> {
        if let Value::Closure(cd) = deref(c) {
            return match &cd.wrapped {
                Some(w) => self.callable_this(w),
                None => cd.bound_this.clone(),
            };
        }
        match self.resolve_callable(c).ok()? {
            Callee::Method(_, this, _) => this,
            _ => None,
        }
    }

    /// The user-code proto a callable value would run (for named-argument
    /// placement before a dynamic call), with its scope class.
    pub(crate) fn callable_proto(&self, c: &Value) -> Option<(Rc<FunctionProto>, Option<ClassId>)> {
        if let Value::Closure(cd) = deref(c) {
            return match &cd.wrapped {
                Some(w) => {
                    // A first-class callable resolves in its creation scope.
                    let saved = self
                        .fcc_scope
                        .replace(Some((cd.bound_class, cd.bound_static)));
                    let r = self.callable_proto(w);
                    self.fcc_scope.set(saved);
                    r
                }
                None => Some((
                    self.closures[cd.fnidx as usize].proto.clone(),
                    cd.bound_class,
                )),
            };
        }
        match self.resolve_callable(c).ok()? {
            Callee::Function(f) => Some((f.proto, None)),
            Callee::Method(m, _, _) => Some((m.proto.clone(), Some(m.defining_class))),
            _ => None,
        }
    }

    /// See [`Vm::cuf_args`]; `name` is the builtin with the arguments `args`.
    #[inline(never)]
    fn take_cuf_args(&mut self, name: &str, args: &mut Vec<Value>) {
        let taken = match (name, &mut args[..]) {
            ("call_user_func", [_, ..]) => Some((args.split_off(1), Vec::new())),
            ("call_user_func_array", [_, a @ Value::Array(_)]) => {
                // (An error is the builtin's to raise.)
                let split = self.split_call_args(a.clone());
                if split.is_ok() {
                    *a = Value::Array(PhpArray::new());
                }
                split.ok()
            }
            _ => None,
        };
        self.cuf_args = taken;
    }

    // Out of line: a builtin call costs far more than the call, and keeping
    // it out of run_frames keeps the dispatch loop's code steady.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    pub(crate) fn call_builtin(
        &mut self,
        top: usize,
        builtin: &'static builtins::Builtin,
        sig: Option<&'static rhp_bytecode::signatures::Func>,
        base: Reg,
        argc: u16,
        frameless: bool,
        icall: bool,
    ) -> Result<Value, Thrown> {
        // By-ref builtins (sort/array_push/preg_match/…) need their by-reference
        // positions kept as the `Value::Ref` the call site built, so they can
        // write back to the caller's variable. Other args deref to plain values.
        let args = self.builtin_window(top, sig, base, argc);
        if self.cuf_caller.is_some() {
            return self.call_user_func(top, builtin, sig, args, frameless, icall);
        }
        // A moved-in object or array dies when the call returns: check for
        // released destructible objects then, as a register overwrite would.
        if self.release_pending() {
            if frameless && builtin.name == "array_key_exists" {
                // (ZEND_ARRAY_KEY_EXISTS frees its second operand first.)
                self.note_drops(args.iter().rev());
            } else {
                self.note_builtin_args(top, &args);
            }
        }
        let strict = self.stack[top].proto.strict_types;
        self.call_direct = true;
        self.run_builtin_sig(builtin, sig, args, &[], frameless, icall, strict)
    }

    /// [`Vm::call_builtin`] for `call_user_func` and `call_user_func_array`.
    /// (Apart: the frame of every other call is smaller without it.)
    #[inline(never)]
    fn call_user_func(
        &mut self,
        top: usize,
        builtin: &'static builtins::Builtin,
        sig: Option<&'static rhp_bytecode::signatures::Func>,
        mut args: Vec<Value>,
        frameless: bool,
        icall: bool,
    ) -> Result<Value, Thrown> {
        // ZEND_INIT_USER_CALL: the callback is what is called, not an
        // argument, and goes after them.
        let callback = if self.release_pending() {
            args.first()
                .filter(|v| !crate::dispatch::is_scalar(v))
                .cloned()
        } else {
            None
        };
        if self.cuf_checked || self.cuf_direct {
            self.take_cuf_args(builtin.name, &mut args);
        }
        if self.release_pending() {
            self.note_builtin_args(top, &args);
        }
        let strict = self.stack[top].proto.strict_types;
        self.call_direct = true;
        let unused = self.unused_call_depth == self.stack.len();
        // (php's opcodes for this call take no native stack.)
        let mut r = rhp_values::stack::deep_ahead(USER_CALL_SHARE, || {
            self.run_builtin_sig(builtin, sig, args, &[], frameless, icall, strict)
        });
        if let Some(c) = callback {
            // (A result nobody uses goes as the callee returns.)
            if let (true, Ok(v)) = (unused, &mut r) {
                let v = std::mem::replace(v, Value::Null);
                self.note_drop(&v);
            }
            self.note_drop(&c);
        }
        r
    }

    /// The arguments of a builtin call, from the registers they are sent in.
    /// (Out of line: the call itself keeps no stack for it.)
    #[inline(never)]
    pub(crate) fn builtin_window(
        &mut self,
        top: usize,
        sig: Option<&'static rhp_bytecode::signatures::Func>,
        base: Reg,
        argc: u16,
    ) -> Vec<Value> {
        use rhp_bytecode::signatures::Signature;
        // Arguments in temporaries move to the call (php frees them when the
        // call returns, so their object handles come back then).
        let ncv = self.stack[top].proto.num_cvs as usize;
        (0..argc)
            .map(|i| {
                let r = (base + i) as usize;
                let by_ref = sig.is_some_and(|s| s.by_ref(i as usize));
                if r >= ncv {
                    let v = std::mem::replace(&mut self.stack[top].regs[r], Value::Null);
                    match v {
                        Value::Ref(rc) if !by_ref => rc.borrow().clone(),
                        Value::Undef => Value::Null,
                        v => v,
                    }
                } else if by_ref {
                    self.stack[top].regs[r].clone()
                } else {
                    self.reg_get(top, base + i)
                }
            })
            .collect()
    }

    /// The releases of a builtin call: its arguments, dropped when it
    /// returns. What it takes out of a variable it gets by reference, or
    /// (called by the prelude) out of an object, is dropped unseen.
    #[inline(never)]
    pub(crate) fn note_builtin_args(&mut self, top: usize, args: &[Value]) {
        let held = |v: &Value| matches!(v, Value::Object(_) | Value::Array(_) | Value::Closure(_));
        let unseen = args.iter().any(|a| match a {
            Value::Ref(rc) => rc.try_borrow().map_or(true, |v| held(&v)),
            _ => false,
        }) || (self.stack[top].proto.is_internal() && args.iter().any(held));
        if unseen {
            self.dtor_check = true;
            return;
        }
        // A handle whose native state holds values: the call may take some
        // out (a curl option). Dropped itself, it goes in php's order.
        let state = args.iter().any(|a| match a {
            Value::Object(h) => h.try_borrow().map_or(true, |o| {
                self.class(o.class)
                    .handlers
                    .is_some_and(|t| t.get_gc.is_some())
            }),
            _ => false,
        });
        self.dtor_check |= state;
        if !state || args.iter().any(|a| self.release_matters(a)) {
            self.note_drops(args.iter());
        }
    }

    /// Call a builtin by name with a pre-collected argument vector, its
    /// arguments parsed in strict mode when `strict` (a call from a
    /// `strict_types` file, not from another builtin).
    /// The frame a builtin runs on when it is a function's (php's
    /// prev_execute_data without ZEND_CALL_CODE): not the script, an
    /// include or eval.
    pub(crate) fn caller_function_frame(&self) -> Option<&Frame> {
        self.stack
            .last()
            .filter(|f| f.include_kind().is_none() && f.proto.name.as_bytes() != b"{main}")
    }

    pub(crate) fn invoke_builtin(
        &mut self,
        name: &str,
        args: Vec<Value>,
        strict: bool,
    ) -> Result<Value, Thrown> {
        self.invoke_builtin_ex(name, args, false, strict)
    }

    /// Call a builtin. Unless `frameless` (php compiled the call to an opcode),
    /// the call is tracked as a native frame while it runs, and an engine error
    /// it raises is materialized with that frame on the trace.
    fn invoke_builtin_ex(
        &mut self,
        name: &str,
        args: Vec<Value>,
        frameless: bool,
        strict: bool,
    ) -> Result<Value, Thrown> {
        let Some(builtin) = builtins::lookup(name) else {
            return Err(Thrown::error(
                "Error",
                format!("Call to undefined function {name}()"),
            ));
        };
        self.run_builtin(builtin, args, frameless, strict)
    }

    /// [`Vm::invoke_builtin_ex`] for an already looked-up builtin.
    fn run_builtin(
        &mut self,
        builtin: &'static builtins::Builtin,
        args: Vec<Value>,
        frameless: bool,
        strict: bool,
    ) -> Result<Value, Thrown> {
        let sig = rhp_bytecode::signatures::function(builtin.name.as_bytes());
        self.run_builtin_sig(builtin, sig, args, &[], frameless, false, strict)
    }

    /// [`Vm::run_builtin`] with the builtin's stub signature, and the
    /// unknown named arguments a call to a variadic builtin collected.
    /// The arguments go when it returns: a destructor check made meanwhile,
    /// in a callback, came too early for them.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn run_builtin_sig(
        &mut self,
        builtin: &'static builtins::Builtin,
        sig: Option<&'static rhp_bytecode::signatures::Func>,
        args: Vec<Value>,
        extra: &[(PhpStr, Value)],
        frameless: bool,
        icall: bool,
        strict: bool,
    ) -> Result<Value, Thrown> {
        let checks = self.releases.checks;
        let r = self.run_builtin_call(builtin, sig, args, extra, frameless, icall, strict);
        if self.releases.checks != checks {
            self.dtor_check = true;
        }
        r
    }

    /// The arguments of a builtin go now. A check made since `checks`, in a
    /// callback, forgot what [`Vm::note_builtin_args`] knew.
    #[inline(always)]
    pub(crate) fn note_kept_args(&mut self, checks: u32, args: &[Value]) {
        if self.releases.checks != checks && self.release_pending() {
            self.note_drops(args.iter());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run_builtin_call(
        &mut self,
        builtin: &'static builtins::Builtin,
        sig: Option<&'static rhp_bytecode::signatures::Func>,
        mut args: Vec<Value>,
        extra: &[(PhpStr, Value)],
        frameless: bool,
        icall: bool,
        strict: bool,
    ) -> Result<Value, Thrown> {
        let dynamic = !std::mem::take(&mut self.call_direct);
        let checks = self.releases.checks;
        // Free streams whose last reference went away (php closes a resource
        // when its refcount drops to zero; what that throws is thrown there).
        self.reap_dropped_streams()?;
        let caller = self.stack.len().saturating_sub(1);
        // A callback is a user's call also below a prelude method; only what
        // the prelude's own code calls is the engine's.
        let user = !self.stack.is_empty() && (dynamic || !self.is_internal_frame(caller));
        // ZEND_DO_FCALL's zend_deprecated_function, before the arguments
        // are parsed (also for a callback or a Reflection invoke).
        if let Some(f) = sig.filter(|f| f.flags & rhp_bytecode::signatures::DEPRECATED != 0) {
            builtins::deprecated_function(self, f.name)?;
        }
        // php's zpp runs in the builtin's frame: a count or parse error is
        // raised as the call's, with the arguments as converted so far.
        let checked = self.zpp_fcc.len();
        if std::mem::take(&mut self.dyn_raw_args) {
            use rhp_bytecode::signatures::Signature;
            for (i, a) in args.iter_mut().enumerate() {
                if matches!(a, Value::Ref(_)) && !sig.is_some_and(|s| s.by_ref(i)) {
                    *a = deref(a);
                }
            }
        }
        let (zpp_error, shown_str) = match builtin_arg_count_error(builtin, args.len()) {
            Some(e) => (Some(e), 0),
            None => {
                match self.coerce_builtin_args_framed(
                    builtin, sig, &mut args, user, strict, frameless, icall,
                ) {
                    // ZPP_ERROR_UNEXPECTED_EXTRA_NAMED, at the variadic.
                    Ok(shown) if !extra.is_empty() => (
                        Some(Thrown::error(
                            "ArgumentCountError",
                            format!(
                                "Internal function {}() does not accept named variadic arguments",
                                builtin.name
                            ),
                        )),
                        shown,
                    ),
                    Ok(shown) => (None, shown),
                    Err((e, shown)) => (Some(e), shown),
                }
            }
        };
        if zpp_error.is_some() {
            if let Some(f) = sig {
                builtins::before_failed_zpp(f.ext, f.name);
            }
        }
        // A builtin called from engine-internal (prelude) code is not a php
        // frame, and php compiles a few calls to opcodes (no frame either).
        // One the engine calls with no frame running (a shutdown function)
        // is.
        let engine_called = || {
            !self.stack.is_empty()
                && self.stack[caller]
                    .proto
                    .flags
                    .contains(rhp_bytecode::ProtoFlags::SHUTDOWN_SCOPE)
        };
        if frameless || !(user || engine_called()) {
            let r = match zpp_error {
                Some(e) => Err(e),
                None => self.run_builtin_fn(builtin, &args, dynamic, icall),
            };
            self.zpp_fcc.truncate(checked);
            // ZEND_ARRAY_KEY_EXISTS: zend_illegal_array_offset_access.
            let r = match r {
                Err(Thrown::Error {
                    class: "TypeError",
                    message,
                }) if frameless
                    && message
                        == "array_key_exists(): Argument #1 ($key) must be a valid array offset type" =>
                {
                    Err(Thrown::type_error(format!(
                        "Cannot access offset of type {} on array",
                        builtins::zval_type_name(self, &args[0])
                    )))
                }
                r => r,
            };
            self.flush_stream_diags(builtin.name, &args);
            self.forget_passed(&args);
            self.unframed_call_ends();
            self.note_kept_args(checks, &args);
            // (php's opcodes for these have no interrupt check: an
            // out-of-memory error waits for the next one.)
            let r = match self.pending_throw.take() {
                Some(t) => Err(t),
                None => r,
            };
            // The function that php has here (a query that took too long)
            // returns to such a check.
            if !frameless {
                if let Some(e) = self.fcall_timeout() {
                    return Err(e);
                }
            }
            return r;
        }
        self.native_calls.push(NativeCall {
            name: builtin.name,
            args: args.as_slice() as *const [Value],
            shown_str,
            caller,
            frameless_icall: icall,
            named: extra as *const [(PhpStr, Value)],
            method_of: None,
            hook: None,
        });
        let r = match zpp_error {
            Some(e) => Err(e),
            None => self.run_builtin_fn(builtin, &args, dynamic, icall),
        };
        self.zpp_fcc.truncate(checked);
        // What a stream operation queued without reaching a host.
        self.flush_stream_diags(builtin.name, &args);
        let r = self.builtin_returns(r);
        self.native_calls.pop();
        self.forget_passed(&args);
        // `args` outlives the entry just popped (see `NativeCall::args`).
        self.note_kept_args(checks, &args);
        drop(args);
        r
    }

    /// A builtin returned `r`, with its call still in `native_calls`: what
    /// php does before the call leaves the trace.
    pub(crate) fn builtin_returns(&mut self, r: Result<Value, Thrown>) -> Result<Value, Thrown> {
        let r = match r {
            Err(e @ Thrown::Error { .. }) => Err(self.materialize(e, None)),
            other => other,
        };
        // An exception a user error handler threw during the call wins.
        let r = match self.pending_throw.take() {
            Some(t) => Err(t),
            None => r,
        };
        // php's ZEND_VM_FCALL_INTERRUPT_CHECK: an out-of-memory error the
        // call ran into is raised now, with the call still on the trace.
        let r = self.oom_interrupt().and(r);
        // Its timeout check too (zend_fcall_interrupt): a timer that fired
        // during the call raises here, with the call on the trace.
        let r = match self.fcall_timeout() {
            Some(e) => Err(e),
            None => r,
        };
        // And its interrupt function: queued async signals are dispatched
        // with the call still on the trace.
        if !self.interrupt.load(std::sync::atomic::Ordering::Relaxed)
            || builtins::zend::timeout::timed_out()
        {
            return r;
        }
        // (zend_call_function looks when a builtin that is a callback has
        // left the trace.)
        let callback = match &self.native_calls[..] {
            [before @ .., last] => before.iter().any(|n| n.caller == last.caller),
            [] => false,
        };
        let last = callback.then(|| self.native_calls.pop()).flatten();
        let r = match r {
            Ok(v) => self.dispatch_interrupt().map(|()| v),
            Err(e) => Err(self.signals_after_throw(e)),
        };
        self.native_calls.extend(last);
        r
    }

    /// The queued async signals of a call that threw `e`: the exception is
    /// set aside while they are dispatched, and is the previous one of what
    /// a handler throws.
    #[inline]
    pub(crate) fn signals_after_throw(&mut self, e: Thrown) -> Thrown {
        if !self.interrupt.load(std::sync::atomic::Ordering::Relaxed)
            || builtins::zend::timeout::timed_out()
            || !e.is_catchable()
        {
            return e;
        }
        match self.dispatch_interrupt() {
            Ok(()) => e,
            Err(t) if t.is_catchable() => rhp_builtins::Host::chain_thrown(self, t, e),
            Err(t) => t,
        }
    }

    /// [`Vm::coerce_builtin_args`] for a call from user code. zpp runs in
    /// the builtin's frame: a `__toString()` it calls shows the builtin
    /// (with the arguments as passed) on its trace. sodium then strips the
    /// argument values off what that threw
    /// (sodium_remove_param_values_from_backtrace).
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn coerce_builtin_args_framed(
        &mut self,
        builtin: &'static builtins::Builtin,
        sig: Option<&'static rhp_bytecode::signatures::Func>,
        args: &mut [Value],
        user: bool,
        strict: bool,
        frameless: bool,
        icall: bool,
    ) -> Result<u64, (Thrown, u64)> {
        // (A user error handler a conversion's deprecation runs sees that
        // frame too.)
        let handler = !self.error_handlers.is_empty();
        let shows = |i: usize, a: &Value| match a {
            Value::Object(h) => self.may_call_to_string(h),
            Value::Null | Value::Float(_) => handler,
            Value::Str(_) | Value::Array(_) if handler => {
                sig.and_then(|f| f.params.get(i)).is_some_and(|p| {
                    matches!(
                        p.ty,
                        "int" | "?int" | "callable" | "?callable" | "array|int"
                    )
                })
            }
            _ => false,
        };
        let framed = user
            && !frameless
            && args.iter().enumerate().any(|(i, a)| match a {
                Value::Ref(r) => shows(i, &r.borrow()),
                a => shows(i, a),
            });
        if !framed {
            return self.coerce_builtin_args(builtin.name, sig, args, user, strict, icall, None);
        }
        self.coerce_framed_cold(builtin, sig, args, strict, icall)
    }

    /// Whether zpp may run user code to stringify `h`
    /// ([`crate::classes::ClassEntry::stringable`]).
    #[inline]
    fn may_call_to_string(&self, h: &ObjectHandle) -> bool {
        self.classes[h.borrow().class as usize].stringable
    }

    #[cold]
    #[inline(never)]
    fn coerce_framed_cold(
        &mut self,
        builtin: &'static builtins::Builtin,
        sig: Option<&'static rhp_bytecode::signatures::Func>,
        args: &mut [Value],
        strict: bool,
        icall: bool,
    ) -> Result<u64, (Thrown, u64)> {
        let mut snapshot = args.to_vec();
        let shown = std::ptr::NonNull::new(snapshot.as_mut_ptr());
        let shown_args = std::ptr::slice_from_raw_parts(snapshot.as_mut_ptr(), snapshot.len());
        let depth = self.native_calls.len();
        self.native_calls.push(NativeCall {
            name: builtin.name,
            args: shown_args,
            shown_str: 0,
            caller: self.stack.len().saturating_sub(1),
            frameless_icall: icall,
            named: &[] as *const [(PhpStr, Value)],
            method_of: None,
            hook: None,
        });
        // (a stream function's operation begins after its zpp)
        let was = stream_errors::set_outside(true);
        let r = self.coerce_builtin_args(builtin.name, sig, args, true, strict, icall, shown);
        stream_errors::set_outside(was);
        self.native_calls.truncate(depth);
        // `snapshot` outlives the entry just removed. (An object that was made
        // a string is freed.)
        if self.release_pending() {
            self.note_drops(snapshot.iter());
        }
        drop(snapshot);
        if let Err((Thrown::Object(h), _)) = &r {
            if builtin.name.starts_with("sodium_") {
                self.hide_thrown_trace_args(h);
            }
        }
        r
    }

    /// Run a builtin's body, with [`Vm::builtin_dynamic`] telling it how it
    /// was called.
    #[inline]
    pub(crate) fn run_builtin_fn(
        &mut self,
        builtin: &'static builtins::Builtin,
        args: &[Value],
        dynamic: bool,
        icall: bool,
    ) -> Result<Value, Thrown> {
        let dynamic = std::mem::replace(&mut self.builtin_dynamic, dynamic);
        let frameless = std::mem::replace(&mut self.builtin_frameless, icall);
        let r = (builtin.func)(self, args);
        self.builtin_dynamic = dynamic;
        self.builtin_frameless = frameless;
        r
    }

    /// The interrupt flag is set and no timeout is pending: run the queued
    /// pcntl signal handlers (the process-wide flag), or just clear this
    /// thread's flag (a threaded SAPI's timer that was disarmed or already
    /// raised).
    #[cold]
    pub(crate) fn dispatch_interrupt(&mut self) -> Result<(), Thrown> {
        if self.interrupt_is_process {
            return builtins::pcntl_dispatch(self);
        }
        self.interrupt
            .store(false, std::sync::atomic::Ordering::SeqCst);
        // The watchdog may have fired since the caller looked.
        if builtins::zend::timeout::timed_out() {
            self.interrupt
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(())
    }

    /// zend_fcall_interrupt's zend_timeout: the fatal error, when
    /// max_execution_time ran out.
    #[inline]
    pub(crate) fn fcall_timeout(&mut self) -> Option<Thrown> {
        if !self.interrupt.load(std::sync::atomic::Ordering::Relaxed)
            || !builtins::zend::timeout::timed_out()
        {
            return None;
        }
        let msg = builtins::zend::timeout::take_timed_out()?;
        self.timeout_prev = None;
        self.timeout_wait = None;
        Some(self.fatal_error_here(1, &rhp_values::text::bytes(&msg)))
    }

    /// ZEND_NEW's half before the constructor: resolve `class`, check it
    /// can be instantiated, create the object.
    pub(crate) fn new_alloc(
        &mut self,
        top: usize,
        class: ClassRef,
        site: Option<&Cell<Site>>,
    ) -> Result<ObjectHandle, Thrown> {
        if let Some(t) = site.and_then(|s| Self::new_at_site(s, &self.stack[top], class)) {
            return Ok(self.new_object_of(t));
        }
        self.new_alloc_slow(top, class, site)
    }

    /// The object that a `new` made for `dst`. When it failed nothing is left
    /// there: unwinding takes what it finds for the object.
    #[inline]
    fn new_or_none(
        &mut self,
        top: usize,
        dst: Reg,
        obj: Result<ObjectHandle, Thrown>,
    ) -> Result<ObjectHandle, Thrown> {
        if obj.is_err() {
            self.reg_set(top, dst, Value::Null);
        }
        obj
    }

    /// Make an object of the class `t`.
    #[inline(always)]
    fn new_object_of(&mut self, t: &NewTarget) -> ObjectHandle {
        let obj = self.make_object(t.class, t.throwable);
        if t.tracked {
            self.track(&obj);
        }
        obj
    }

    #[inline(never)]
    fn new_alloc_slow(
        &mut self,
        top: usize,
        class: ClassRef,
        site: Option<&Cell<Site>>,
    ) -> Result<ObjectHandle, Thrown> {
        let cls = self.resolve_class_autoload(top, class)?;
        let entry = self.class(cls);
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
                    "Cannot instantiate {} {}",
                    what,
                    lossless(entry.name.as_bytes())
                ),
            ));
        }
        // The get_constructor handlers run once the object exists.
        let refused = if entry.name.as_bytes() == b"Closure" {
            Err(Thrown::error(
                "Error",
                "Instantiation of class Closure is not allowed",
            ))
        } else if entry.name.as_bytes() == b"Generator" {
            // zend_generator_get_constructor.
            Err(Thrown::error(
                "Error",
                "The \"Generator\" class is reserved for internal use and cannot be manually instantiated",
            ))
        } else if self.is_directory_class(cls) {
            Err(Thrown::error(
                "Error",
                "Cannot directly construct Directory, use dir() instead",
            ))
        } else {
            self.check_ctor_access(top, cls)
        };
        self.update_class_constants(cls)?;
        let obj = self.new_object(cls);
        if let Err(e) = refused {
            let e = self.materialize(e, None);
            // zend_object_store_ctor_failed: no destructor.
            self.destructibles.retain(|d| !Rc::ptr_eq(d, &obj));
            return Err(e);
        }
        if let Some(site) = site {
            let t = self.new_target(cls);
            self.remember_new(top, site, class, t);
        }
        Ok(obj)
    }

    /// `New`: instantiate `class` into `dst` and push its constructor frame.
    #[inline(never)]
    pub(crate) fn exec_new(
        &mut self,
        top: usize,
        class: ClassRef,
        call: CallRegs,
        site: &Cell<Site>,
    ) -> Result<(), Thrown> {
        let known = Self::new_at_site(site, &self.stack[top], class);
        let (obj, t) = match known {
            Some(t) => (self.new_object_of(t), t),
            None => {
                let obj = self.new_alloc_slow(top, class, Some(site));
                let obj = self.new_or_none(top, call.dst, obj)?;
                let cls = obj.borrow().class;
                (obj, self.new_target(cls))
            }
        };
        self.reg_set(top, call.dst, Value::Object(obj));
        self.new_construct(top, t, call)
    }

    /// `NewCall`: push the constructor frame of the object `NewObj` put in
    /// `dst`, its arguments in the window.
    #[inline(never)]
    pub(crate) fn exec_new_call(&mut self, top: usize, call: CallRegs) -> Result<(), Thrown> {
        let Value::Object(h) = &self.stack[top].regs[call.dst as usize] else {
            return Ok(());
        };
        let cls = h.borrow().class;
        let t = self.new_target(cls);
        self.new_construct(top, t, call)
    }

    /// Run the constructor of the new object in `dst`, of the class `t`.
    /// Nobody wants what it returns.
    #[inline(always)]
    fn new_construct(
        &mut self,
        top: usize,
        t: &'static NewTarget,
        CallRegs { dst, base, argc }: CallRegs,
    ) -> Result<(), Thrown> {
        // (Copied: what the arguments' conversions run may free `t`.)
        let NewTarget {
            class,
            ctor,
            tracked,
            ..
        } = *t;
        let Some(ctor) = ctor else {
            if argc > 0 {
                self.drop_window(top, base, argc);
            }
            return Ok(());
        };
        let call = CallRegs {
            dst: Reg::MAX,
            base,
            argc,
        };
        let fp: *mut Frame = &mut self.stack[top];
        // SAFETY: `fp` is the running frame, and holds the object.
        let entered = unsafe {
            let this = This::Copy((*fp).regs.base().add(dst as usize));
            self.enter_direct(fp, ctor, this, Some(class), call, false)
        };
        if !entered {
            self.new_construct_general(top, dst, ctor, class, call)?;
        }
        // (A generator's body has no frame yet.)
        if tracked && self.stack.len() > top + 1 {
            if let Value::Object(h) = &self.stack[top].regs[dst as usize] {
                let ptr = Rc::as_ptr(h) as usize;
                self.ctor_frames.push((self.stack.len() - 1, ptr));
            }
        }
        Ok(())
    }

    /// zend_pass_function, which php calls for a class without a
    /// constructor: the arguments go, in their order.
    #[inline(never)]
    fn drop_window(&mut self, top: usize, base: Reg, argc: u16) {
        for r in base..base + argc {
            let slot = &mut self.stack[top].regs[r as usize];
            let v = std::mem::replace(slot, Value::Null);
            self.note_drop(&v);
        }
    }

    #[inline(never)]
    fn new_construct_general(
        &mut self,
        top: usize,
        dst: Reg,
        ctor: &'static Target,
        cls: ClassId,
        call: CallRegs,
    ) -> Result<(), Thrown> {
        let Value::Object(obj) = self.reg_get(top, dst) else {
            unreachable!("the new object");
        };
        let ptr = Rc::as_ptr(&obj) as usize;
        let r = self.enter_target(top, ctor, Some(obj), cls, call);
        if r.is_err() {
            // The object's constructor never ran: no destructor either.
            self.destructibles.retain(|d| Rc::as_ptr(d) as usize != ptr);
        }
        r
    }

    /// `CallV`: call `target` (the function `name` resolved to) with the
    /// packed arguments array in `args`. A builtin runs as an ordinary
    /// internal call: a callback it makes is coercive, whatever the caller's
    /// `strict_types`.
    pub(crate) fn call_v(
        &mut self,
        top: usize,
        dst: Reg,
        args: Reg,
        target: CallTarget,
    ) -> Result<(), Thrown> {
        let arr = self.take_args(top, args);
        let (argv, named) = self.split_call_args(arr)?;
        match target {
            CallTarget::User(t, _) => {
                let callee = t.f.clone();
                let argv = self.place_named_args(&callee.proto, (None, None), argv, named)?;
                self.push_user_frame(callee, Args::Slice(&argv), dst, t.sites)?;
            }
            CallTarget::Builtin(t) if !named.is_empty() && t.b.name == "call_user_func" => {
                // Z_PARAM_VARIADIC_WITH_NAMED: forwarded to the callback,
                // which may be named itself.
                let sig = rhp_bytecode::signatures::function(b"call_user_func")
                    .expect("call_user_func's stub");
                let (argv, named) = self.place_builtin_named_args(sig, argv, named)?;
                if argv.is_empty() {
                    let strict = self.caller_strict();
                    self.run_builtin_sig(t.b, Some(sig), argv, &[], false, false, strict)?;
                    return Ok(());
                }
                let out = self.in_native_call(t.b.name, None, &argv, &named, |vm| {
                    vm.call_named(&argv[0], argv[1..].to_vec(), named.clone(), None)
                });
                if self.release_pending() {
                    self.note_drops(argv.iter().chain(named.iter().map(|(_, v)| v)));
                }
                let out = out?;
                self.reg_set(top, dst, out);
            }
            CallTarget::Builtin(&BuiltinTarget {
                b: builtin, sig, ..
            }) => {
                let (argv, extra) = if named.is_empty() {
                    (argv, Vec::new())
                } else {
                    let Some(s) =
                        sig.or_else(|| rhp_bytecode::signatures::function(builtin.name.as_bytes()))
                    else {
                        return Err(Thrown::unsupported(
                            "named arguments to a builtin function without arginfo",
                            "deferred",
                        ));
                    };
                    self.place_builtin_named_args(s, argv, named)?
                };
                let strict = self.caller_strict();
                self.call_direct = true;
                let out = self.run_builtin_sig(builtin, sig, argv, &extra, false, false, strict)?;
                self.reg_set(top, dst, out);
            }
        }
        Ok(())
    }
}

/// `v` in a reference of its own, unless it is one.
fn refer_value(v: &mut Value) {
    if !matches!(v, Value::Ref(_)) {
        let old = std::mem::replace(v, Value::Null);
        *v = Value::Ref(Rc::new(std::cell::RefCell::new(old)));
    }
}

/// A named-argument call's skipped parameters (`holes`), and its unknown
/// names, which a variadic parameter collects under their names.
#[cold]
fn bind_named_extra(proto: &FunctionProto, frame: &mut Frame, holes: u64, extra: NamedArgs) {
    frame.rare.make().holes = holes;
    let Some(p) = proto.params.iter().find(|p| p.variadic) else {
        return;
    };
    if let Value::Array(a) = &mut frame.regs[p.cv as usize] {
        for (k, v) in extra {
            let v = if p.by_ref { v } else { deref(&v) };
            a.insert(ArrayKey::Str(k), v);
        }
    }
}

/// The engine's helpers behind the prelude classes are the builtins named
/// `__…`. php has no function by such a name, so they exist only for
/// built-in code: a direct call from the prelude reaches them, and nothing
/// else does or shows them (callables, function_exists, is_callable,
/// get_defined_functions, Reflection, first-class callables). A user
/// function may take such a name.
pub(crate) fn is_helper_function(name: &[u8]) -> bool {
    name.starts_with(b"__")
}

/// Whether `name` is a builtin visible to user code (not an engine helper).
pub(crate) fn user_visible_builtin(name: &[u8]) -> bool {
    !is_helper_function(name)
        && crate::classes::with_lc(name, |n| {
            std::str::from_utf8(n).is_ok_and(|n| builtins::lookup_lc(n).is_some())
        })
}

/// "Call to undefined function NAME()" with the name as written at the call
/// site (namespaced for an unqualified call inside a namespace).
pub(crate) fn undefined_function(name: &rhp_values::PhpStr) -> Thrown {
    Thrown::error(
        "Error",
        format!("Call to undefined function {}()", lossless(name.as_bytes())),
    )
}

/// Functions whose php body accepts one of two exact argument counts and
/// checks that itself, before any type check.
fn two_form_arity(name: &str) -> Option<[usize; 2]> {
    match name {
        // ZEND_NUM_ARGS() == 0 returns early, then zpp(2, 2).
        "rand" | "mt_rand" => Some([0, 2]),
        // A 2-argument call takes an array $from; the error says "exactly".
        "strtr" => Some([2, 3]),
        _ => None,
    }
}

/// zend_wrong_parameters_count_error: "f() expects exactly 1 argument, 0 given".
/// The bounds are the registration's: php's (the stub's), with the larger
/// minimum the array_u* callback functions check in their bodies.
pub(crate) fn builtin_arg_count_error(b: &builtins::Builtin, n: usize) -> Option<Thrown> {
    if let Some(counts) = two_form_arity(b.name) {
        if !counts.contains(&n) {
            // The smallest non-zero count when below it, else the largest.
            let low = if counts[0] == 0 { counts[1] } else { counts[0] };
            let bound = if n < low { low } else { counts[1] };
            return Some(Thrown::error(
                "ArgumentCountError",
                format!(
                    "{}() expects exactly {bound} argument{}, {n} given",
                    b.name,
                    if bound == 1 { "" } else { "s" }
                ),
            ));
        }
    }
    zpp_count_error(b.name, b.min_args, b.max_args, n)
}

/// zend_wrong_parameters_count_error for `name` with php's bounds.
fn zpp_count_error(name: &str, min: usize, max: Option<usize>, passed: usize) -> Option<Thrown> {
    let exact = max == Some(min);
    let (which, bound) = match max {
        _ if passed < min => (if exact { "exactly" } else { "at least" }, min),
        Some(max) if passed > max => (if exact { "exactly" } else { "at most" }, max),
        _ => return None,
    };
    Some(Thrown::error(
        "ArgumentCountError",
        format!(
            "{name}() expects {which} {bound} argument{}, {passed} given",
            if bound == 1 { "" } else { "s" }
        ),
    ))
}

/// The stub's arity check for a method the VM implements natively
/// (Generator, Closure).
pub(crate) fn native_method_count_error(
    class: &str,
    method: &[u8],
    passed: usize,
) -> Option<Thrown> {
    use rhp_bytecode::signatures::Signature;
    let st = rhp_bytecode::signatures::method(class.as_bytes(), method)?;
    zpp_count_error(
        &format!("{class}::{}", st.name),
        st.min_args(),
        st.max_args(),
        passed,
    )
}

/// The method name of `$o->$m()` / `C::$m()`: php requires a string.
pub(crate) fn dyn_method_name(v: &Value) -> Result<Vec<u8>, Thrown> {
    match deref(v) {
        Value::Str(s) => Ok(s.as_bytes().to_vec()),
        _ => Err(Thrown::error("Error", "Method name must be a string")),
    }
}

/// Whether a prelude class's property `name` is the engine's own: a
/// `__`-prefixed one, but for ext/soap's.
pub(crate) fn is_engine_slot_name(name: &[u8]) -> bool {
    const PHP: &[&[u8]] = &[
        b"__default_headers",
        b"__soap_fault",
        b"__last_request",
        b"__last_response",
        b"__last_request_headers",
        b"__last_response_headers",
    ];
    name.starts_with(b"__") && !PHP.contains(&name)
}

/// A `__`-prefixed method name that is not one of php's magic methods, nor
/// one of ext/soap's.
pub(crate) fn is_engine_helper_name(name: &[u8]) -> bool {
    const MAGIC: &[&[u8]] = &[
        b"__construct",
        b"__destruct",
        b"__call",
        b"__callstatic",
        b"__get",
        b"__set",
        b"__isset",
        b"__unset",
        b"__sleep",
        b"__wakeup",
        b"__serialize",
        b"__unserialize",
        b"__tostring",
        b"__invoke",
        b"__set_state",
        b"__clone",
        b"__debuginfo",
        // SoapClient, SoapServer
        b"__soapcall",
        b"__dorequest",
        b"__getfunctions",
        b"__gettypes",
        b"__getlastrequest",
        b"__getlastresponse",
        b"__getlastrequestheaders",
        b"__getlastresponseheaders",
        b"__setcookie",
        b"__getcookies",
        b"__setsoapheaders",
        b"__setlocation",
    ];
    let lc = name.to_ascii_lowercase();
    lc.starts_with(b"__") && !MAGIC.contains(&lc.as_slice())
}

/// A magic or ArrayAccess method of a built-in class whose php stub has no
/// such method: the prelude's stand-in for php's property, dimension,
/// `get_method` and `get_constructor` handlers (SimpleXML, DOM, XMLReader,
/// SPL's forwarding, PDORow and the opaque handle classes).
pub(crate) fn is_handler_accessor(class: &[u8], method: &[u8]) -> bool {
    const ACCESSORS: &[&[u8]] = &[
        // php's get_constructor refusing `new` (CurlHandle, XMLParser…).
        b"__construct",
        b"__get",
        b"__set",
        b"__isset",
        b"__unset",
        b"__call",
        b"__callstatic",
        b"offsetget",
        b"offsetset",
        b"offsetexists",
        b"offsetunset",
    ];
    ACCESSORS.contains(&method.to_ascii_lowercase().as_slice())
        && rhp_bytecode::signatures::class(class).is_some()
        && rhp_bytecode::signatures::method(class, method).is_none()
}

/// Bind positional `args` to a callee's parameter CV registers (by value), with
/// constant defaults and variadic collection; surplus args (non-variadic callee)
/// are kept in `extra_args`. `Err(i)`: required parameter `i` was not passed.
fn bind_params(
    proto: &FunctionProto,
    n: usize,
    mut arg: impl FnMut(usize, bool) -> Value,
    frame: &mut Frame,
) -> Result<(), usize> {
    // `arg(i, by_ref)`: argument `i`, a by-reference one as passed (the
    // incoming Ref aliasing the caller's variable), else its value.
    let regs = &mut frame.regs;
    for (i, p) in proto.params.iter().enumerate() {
        if p.variadic {
            // Collect the remaining args into an array (by value).
            let mut arr = PhpArray::new();
            for j in i..n {
                arr.push(arg(j, p.by_ref));
            }
            regs[p.cv as usize] = Value::Array(arr);
            return Ok(()); // variadic is always the last parameter
        } else if i < n {
            regs[p.cv as usize] = arg(i, p.by_ref);
        } else if let Some(def) = &p.default {
            match def {
                ParamDefault::Const(k) => regs[p.cv as usize] = proto.consts[*k as usize].clone(),
                ParamDefault::Init => {} // non-constant defaults: deferred
            }
        } else {
            return Err(i);
        }
    }
    if n > proto.params.len() {
        frame.rare.make().extra_args = (proto.params.len()..n).map(|j| arg(j, false)).collect();
    }
    Ok(())
}

fn required_params(proto: &FunctionProto) -> usize {
    proto
        .params
        .iter()
        .filter(|p| p.default.is_none() && !p.variadic)
        .count()
}

/// zend_handle_named_arg: a callee without such a parameter.
#[cold]
/// The function `name` as zend_param_must_be_ref prints it: `%s` ends the name
/// of an anonymous class at its NUL.
pub(crate) fn must_be_ref_name(name: &str) -> std::borrow::Cow<'_, str> {
    match (name.find('\0'), name.rfind("::")) {
        (Some(nul), Some(method)) if nul < method => {
            format!("{}{}", &name[..nul], &name[method..]).into()
        }
        _ => name.into(),
    }
}

pub(crate) fn unknown_named_param(name: &PhpStr) -> Thrown {
    let name = lossless(name.as_bytes());
    Thrown::error("Error", format!("Unknown named parameter ${name}"))
}

pub(crate) fn overwrites_param(name: &PhpStr) -> Thrown {
    let name = lossless(name.as_bytes());
    let msg = format!("Named parameter ${name} overwrites previous argument");
    Thrown::error("Error", msg)
}

/// Whether argument `idx` binds to a by-reference parameter of `p` (a
/// by-reference variadic covers every argument from its position on).
pub(crate) fn param_is_ref(p: &FunctionProto, idx: u16) -> bool {
    let i = idx as usize;
    match p.params.get(i) {
        Some(param) => param.by_ref,
        None => p.params.last().is_some_and(|l| l.variadic && l.by_ref),
    }
}

/// The arguments of a call as `__call` takes them, by value
/// (zend_copy_parameters_array).
fn trampoline_arg_array(args: &Value) -> Value {
    let mut out = PhpArray::new();
    match deref(args) {
        Value::Array(a) if a.values().any(|v| matches!(v, Value::Ref(_))) => {
            for (k, v) in a.iter() {
                out.insert(k, deref(v));
            }
        }
        Value::Array(a) => return Value::Array(a),
        _ => {}
    }
    Value::Array(out)
}
