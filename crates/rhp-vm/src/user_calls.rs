//! Callbacks, found once: what `call_user_func()` and
//! `call_user_func_array()` run, which php compiles to a call of the callback
//! itself (ZEND_INIT_USER_CALL), and what a builtin calls for each element
//! (its zend_fcall_info_cache).
//!
//! [`Vm::plain_callback`] knows the callbacks that resolve with nothing to
//! report: a function's name, a public or own method of an object or a
//! class, a closure, an invokable object. Everything else (`self::m`, an
//! undeclared class, `__call`, a method of the prelude, every error) is
//! `None` and goes the general way ([`Vm::check_callable_ex`]).
//! [`Vm::enter_user_call`] then pushes the callee's frame on the caller's,
//! as for `f()`: no nested run and no list of arguments.

use std::rc::Rc;

use rhp_bytecode::CallFlags;
use rhp_values::{ArrayKey, ClassId, ClassKind, ClosureData, ObjectHandle, PhpStr, Thrown, Value};
use smallvec::SmallVec;

use crate::calls::Callee;
use crate::direct::{CallRegs, Target};
use crate::sites::{BuiltinTarget, KnownName, NameTarget};
use crate::Vm;

/// A callback that a direct call can run.
#[derive(Clone)]
pub(crate) enum Callback {
    /// A user function, or a method with its `$this` and called class.
    User(&'static Target, Option<ObjectHandle>, Option<ClassId>),
    Closure(Rc<ClosureData>),
    Builtin(&'static rhp_builtins::Builtin),
}

/// The callable argument that zpp resolved for a running builtin: php's
/// zend_fcall_info_cache.
pub(crate) struct Checked {
    /// The argument's address in the builtin's argument vector (alive and
    /// unmodified for the call).
    at: *const Value,
    /// What it refers to ([`referred`]).
    to: *const (),
    /// The frames below the builtin. What its callback calls runs in others,
    /// where the same value may name something else, or nothing it may call.
    depth: usize,
    pub(crate) callee: Callee,
    /// The same for a direct call.
    known: Option<Callback>,
}

/// The string, array or object of a callable, by its address.
#[inline]
fn referred(v: &Value) -> *const () {
    match v {
        Value::Str(s) => s.as_bytes().as_ptr().cast(),
        Value::Array(a) => std::ptr::from_ref(a.data()).cast(),
        Value::Object(o) => Rc::as_ptr(o).cast(),
        _ => std::ptr::null(),
    }
}

/// The callables of the running builtins, innermost last.
#[derive(Default)]
pub(crate) struct CheckedCallables(Vec<Checked>);

impl CheckedCallables {
    #[inline(always)]
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// The builtin that began with `len` of them returned.
    #[inline(always)]
    pub(crate) fn truncate(&mut self, len: usize) {
        if self.0.len() > len {
            self.0.truncate(len);
        }
    }

    /// What the zpp of the builtin called by the innermost of `depth` frames
    /// found for the argument `v`, or for its last one that `v` is a copy of.
    #[inline]
    fn find(&self, v: &Value, depth: usize) -> Option<&Checked> {
        let last = self.0.last().filter(|c| c.depth == depth)?;
        if std::ptr::eq(last.at, v) || (!last.to.is_null() && last.to == referred(v)) {
            return Some(last);
        }
        let mut of_builtin = self.0.iter().rev().take_while(|c| c.depth == depth);
        of_builtin.find(|c| std::ptr::eq(c.at, v))
    }
}

impl Vm {
    /// What the running builtin's zpp resolved its callable argument `v` to.
    /// (A first-class callable's own callable is resolved in its scope.)
    #[inline]
    pub(crate) fn checked(&self, v: &Value) -> Option<&Checked> {
        if self.fcc_scope.get().is_some() {
            return None;
        }
        self.zpp_fcc.find(v, self.stack.len())
    }

    /// Keep what the callable argument `v` of the running builtin resolved to.
    pub(crate) fn keep_checked(&mut self, v: &Value, callee: Callee) {
        let known = match &callee {
            Callee::Function(f) => Some(Callback::User(self.target(f, None), None, None)),
            Callee::Method(m, this, called) => {
                let t = self.target(&m.unit_fn(), Some(m.defining_class));
                Some(Callback::User(t, this.clone(), Some(*called)))
            }
            Callee::Builtin(n) => rhp_builtins::lookup(n).map(Callback::Builtin),
            _ => None,
        };
        let c = Checked {
            at: v,
            to: referred(v),
            depth: self.stack.len(),
            callee,
            known,
        };
        let list = &mut self.zpp_fcc.0;
        if list.len() == list.capacity() {
            self.mem.uncounted(|| list.reserve(8));
        }
        list.push(c);
    }

    /// Call the callable argument at `callable` of the running builtin, when
    /// its zpp found one that a direct call can run. The arguments come back
    /// when the general path has to.
    #[inline]
    pub(crate) fn call_checked(
        &mut self,
        callable: &Value,
        mut args: Vec<Value>,
    ) -> Result<Result<Value, Thrown>, Vec<Value>> {
        let known = match self.checked(callable) {
            Some(Checked { known: Some(k), .. }) => k.clone(),
            _ => return Err(args),
        };
        if self.hold_throw || self.closing_resources || self.fcc_scope.get().is_some() {
            return Err(args);
        }
        match known {
            Callback::User(t, this, called) => {
                self.run_direct(t, this.as_ref(), called, None, args)
            }
            Callback::Closure(cd) => {
                let t = self.closure_target(&cd);
                self.run_direct(t, None, cd.bound_static, Some(&cd), args)
            }
            Callback::Builtin(b) => {
                let Some(top) = self.stack.len().checked_sub(1) else {
                    return Err(args);
                };
                let direct = std::mem::take(&mut self.call_direct);
                let t = self.callback_builtin(b, args.len(), direct, false);
                let Some(d) = &t.on_window else {
                    self.call_direct = direct;
                    return Err(args);
                };
                // SAFETY: the window is the list, which has as many values
                // as `d` was made for.
                match unsafe { self.call_on_window(top, d, args.as_mut_ptr()) } {
                    Some(r) => Ok(r),
                    None => {
                        self.call_direct = direct;
                        Err(args)
                    }
                }
            }
        }
    }

    /// What the callable `v` runs when called from frame `top`.
    fn plain_callback(&mut self, top: usize, v: &Value) -> Option<Callback> {
        match v {
            Value::Closure(cd) if cd.wrapped.is_none() => Some(Callback::Closure(cd.clone())),
            Value::Str(s) => self.named_callback(top, s),
            Value::Array(a) if a.len() == 2 => {
                let (of, name) = (a.get(&ArrayKey::Int(0))?, a.get(&ArrayKey::Int(1))?);
                match (of, name) {
                    (Value::Ref(_), _) | (_, Value::Ref(_)) => {
                        let (of, name) = (rhp_values::ops::deref(of), rhp_values::ops::deref(name));
                        self.pair_callback(top, &of, &name)
                    }
                    _ => self.pair_callback(top, of, name),
                }
            }
            Value::Object(h) => {
                let cls = h.borrow().class;
                let m = self.lookup_method(cls, b"__invoke")?;
                if m.is_static || m.proto.is_internal() {
                    return None;
                }
                let t = self.target(&m.unit_fn(), Some(m.defining_class));
                t.has_this()
                    .then(|| Callback::User(t, Some(h.clone()), Some(cls)))
            }
            Value::Ref(r) => {
                let v = r.borrow().clone();
                self.plain_callback(top, &v)
            }
            _ => None,
        }
    }

    /// `FreeCallee`.
    #[inline(never)]
    pub(crate) fn free_callee(&mut self, top: usize, callee: rhp_bytecode::Reg) {
        let pair = match &self.stack[top].regs[callee as usize] {
            Value::Array(a) if a.len() == 2 && a.ref_count() == 1 => a.clone(),
            _ => return,
        };
        let (Some(Value::Object(h)), Some(Value::Str(name))) =
            (pair.get(&ArrayKey::Int(0)), pair.get(&ArrayKey::Int(1)))
        else {
            return;
        };
        let (cls, scope) = (h.borrow().class, self.stack[top].defining_class);
        if !matches!(self.callable_method(cls, name, scope), Some((_, true))) {
            return;
        }
        // The class's name does, unless it would mean the caller's `$this`.
        let class = self.class(cls).name.clone();
        let seen = scope.filter(|_| self.current_this(top).is_some());
        if self.callable_class(class.as_bytes(), seen) != Some(cls) {
            return;
        }
        let of_class = [
            (ArrayKey::Int(0), Value::Str(class)),
            (ArrayKey::Int(1), Value::Str(name.clone())),
        ];
        self.stack[top].regs[callee as usize] = Value::Array(of_class.into_iter().collect());
        self.note_drop(&Value::Array(pair));
    }

    /// `$f(...)` of frame `top`, `$f` being `[$object, 'method']` or the
    /// first-class callable of a method, read from register `callee`: the
    /// method's frame is pushed. False, with nothing done but references
    /// read: the general path has to make the call.
    pub(crate) fn enter_pair(
        &mut self,
        top: usize,
        callee: rhp_bytecode::Reg,
        f: &Value,
        CallRegs { dst, base, argc }: CallRegs,
    ) -> bool {
        if self.fcc_scope.get().is_some() {
            return false;
        }
        let entry = match f {
            // (Resolved in the scope it was made in.)
            Value::Closure(cd) => match cd.wrapped.as_deref() {
                Some(Value::Array(a)) if a.len() == 2 => {
                    match (a.get(&ArrayKey::Int(0)), a.get(&ArrayKey::Int(1))) {
                        (Some(Value::Object(h)), Some(Value::Str(name))) => {
                            let cls = h.borrow().class;
                            match self.callable_method(cls, name, cd.bound_class) {
                                Some((t, false)) => Some((t, h.clone(), Some(cls))),
                                _ => None,
                            }
                        }
                        _ => None,
                    }
                }
                _ => None,
            },
            pair => match self.plain_callback(top, pair) {
                Some(Callback::User(t, Some(this), called)) => Some((t, this, called)),
                _ => None,
            },
        };
        let Some((t, this, called)) = entry else {
            return false;
        };
        if t.by_ref {
            return false;
        }
        let frame = &self.stack[top];
        let temp = callee >= frame.proto.num_cvs;
        // SAFETY: the compiler numbers `argc` registers from `base`, and
        // registers do not move while their frame is on the stack.
        let entered = unsafe {
            let w = frame.regs.base().add(base as usize);
            for i in 0..argc as usize {
                // (No parameter wants the variable itself.)
                let v = &mut *w.add(i);
                if let Value::Ref(r) = v {
                    let plain = r.borrow().clone();
                    *v = plain;
                }
            }
            self.enter_callback(top, t, Some(&this), called, None, (w, argc), dst)
        };
        if entered && temp && matches!(f, Value::Array(_)) {
            // ZEND_INIT_DYNAMIC_CALL frees its operand.
            let slot = &mut self.stack[top].regs[callee as usize];
            let v = std::mem::replace(slot, Value::Null);
            self.note_drop(&v);
        }
        entered
    }

    /// `[$object, 'method']` or `['Class', 'method']`.
    fn pair_callback(&mut self, top: usize, of: &Value, name: &Value) -> Option<Callback> {
        let Value::Str(name) = name else {
            return None;
        };
        let scope = self.stack[top].defining_class;
        match of {
            Value::Object(h) => {
                let cls = h.borrow().class;
                let (t, is_static) = self.callable_method(cls, name, scope)?;
                let this = (!is_static).then(|| h.clone());
                Some(Callback::User(t, this, Some(cls)))
            }
            Value::Str(class) => {
                // (A frame without `$this` has none to give.)
                let seen = scope.filter(|_| self.current_this(top).is_some());
                let cls = self.callable_class(class.as_bytes(), seen)?;
                let (t, is_static) = self.callable_method(cls, name, scope)?;
                is_static.then_some(Callback::User(t, None, Some(cls)))
            }
            _ => None,
        }
    }

    /// The class a callable names, unless what the call runs depends on the
    /// calling frame: `self` and the like, or a class that its `$this` may be
    /// an instance of (zend_is_callable_check_class).
    fn callable_class(&self, name: &[u8], scope: Option<ClassId>) -> Option<ClassId> {
        let special = [&b"self"[..], b"parent", b"static"];
        if special.iter().any(|s| name.eq_ignore_ascii_case(s)) {
            return None;
        }
        let cls = self.resolve_class_by_name(name).ok()?;
        (!scope.is_some_and(|s| self.instance_of(s, cls))).then_some(cls)
    }

    /// The method `name` that a callable runs on the class `cls`, and whether
    /// it is static: one of user code that `scope` may call and that nothing
    /// has to be said about.
    fn callable_method(
        &mut self,
        cls: ClassId,
        name: &PhpStr,
        scope: Option<ClassId>,
    ) -> Option<(&'static Target, bool)> {
        if let Some(t) = self.known_method(cls, name, scope) {
            return Some((t, false));
        }
        // (`A::m` finds none.)
        let m = self.lookup_method_str(cls, name)?;
        let visible = m.visibility == rhp_values::Visibility::Public && !m.changed
            || Some(m.defining_class) == scope;
        if !visible
            || m.is_abstract
            || m.proto.is_internal()
            || self.class(m.defining_class).kind == ClassKind::Trait
        {
            return None;
        }
        let t = self.target(&m.unit_fn(), Some(m.defining_class));
        if m.is_static {
            return Some((t, true));
        }
        if !t.has_this() {
            return None;
        }
        self.know_method(cls, name, scope, t);
        Some((t, false))
    }

    /// `'f'` or `'Class::method'`.
    fn named_callback(&mut self, top: usize, name: &PhpStr) -> Option<Callback> {
        let scope = self.stack[top].defining_class;
        if let Some(k) = self.known_name(name, scope) {
            return Some(match k {
                NameTarget::User(t, called) => Callback::User(t, None, called),
                NameTarget::Builtin(b) => Callback::Builtin(b),
            });
        }
        let b = name.as_bytes();
        // (A frame without `$this` has none to give, but one with it asks
        // under the same key.)
        let mut keep = true;
        let what = match b.iter().rposition(|&c| c == b':') {
            Some(i) if i > 1 && b[i - 1] == b':' => {
                let cls = match self.callable_class(&b[..i - 1], scope) {
                    Some(cls) => cls,
                    None => {
                        keep = false;
                        let seen = scope.filter(|_| self.current_this(top).is_some());
                        self.callable_class(&b[..i - 1], seen)?
                    }
                };
                let m = PhpStr::from_bytes(&b[i + 1..]);
                match self.callable_method(cls, &m, scope)? {
                    (t, true) => NameTarget::User(t, Some(cls)),
                    _ => return None,
                }
            }
            Some(_) => return None,
            None => match self.fn_index(b) {
                Some(i) => {
                    let f = self.functions[i].clone();
                    if f.proto.is_internal() {
                        return None;
                    }
                    NameTarget::User(self.target(&f, None), None)
                }
                None => {
                    let n = b.strip_prefix(b"\\").unwrap_or(b);
                    if !crate::calls::user_visible_builtin(n) {
                        return None;
                    }
                    NameTarget::Builtin(rhp_builtins::lookup(std::str::from_utf8(n).ok()?)?)
                }
            },
        };
        if keep {
            self.know_name(KnownName::new(name.clone(), scope, what));
        }
        Some(match what {
            NameTarget::User(t, called) => Callback::User(t, None, called),
            NameTarget::Builtin(b) => Callback::Builtin(b),
        })
    }

    /// `call_user_func()` or `call_user_func_array()` (`array`), compiled to a
    /// call of its callback, by frame `top`: the callee's frame is pushed or,
    /// for a builtin, its result stored. False, with nothing done but
    /// references read: the general path has to make the call.
    ///
    /// The callback's value goes when the callee holds what it needs of it,
    /// as ZEND_INIT_USER_CALL frees it; the array of arguments before the
    /// call too (ZEND_SEND_ARRAY).
    #[inline(never)]
    pub(crate) fn enter_user_call(
        &mut self,
        top: usize,
        array: bool,
        CallRegs { dst, base, argc }: CallRegs,
        flags: CallFlags,
    ) -> Result<bool, Thrown> {
        let f = &self.stack[top];
        if argc == 0
            || base < f.proto.num_cvs
            || f.proto.is_internal()
            || self.fcc_scope.get().is_some()
        {
            return Ok(false);
        }
        // SAFETY: the compiler numbers `argc` registers from `base`, and
        // registers do not move while their frame is on the stack.
        let w = unsafe { f.regs.base().add(base as usize) };
        let Some(cb) = self.plain_callback(top, unsafe { &*w }) else {
            return Ok(false);
        };
        let mut list: SmallVec<[Value; 6]> = SmallVec::new();
        let (args, n) = if array {
            // SAFETY: as above.
            let Value::Array(a) = (unsafe { &*w.add(1) }) else {
                return Ok(false);
            };
            if argc != 2 || a.len() > 64 {
                return Ok(false);
            }
            for (k, v) in a.iter() {
                if let ArrayKey::Str(_) = k {
                    return Ok(false);
                }
                list.push(v.clone());
            }
            (list.as_mut_ptr(), list.len() as u16)
        } else {
            (unsafe { w.add(1) }, argc - 1)
        };
        // What the call leaves of its operands.
        let free = |vm: &mut Vm| {
            let last = if array { 1 } else { 0 };
            for i in (0..=last).rev() {
                // SAFETY: as above.
                let v = unsafe { std::ptr::replace(w.add(i), Value::Null) };
                if !crate::dispatch::is_scalar(&v) {
                    vm.note_drop(&v);
                }
            }
        };
        let entered = match &cb {
            // SAFETY: `n` values are at `args`.
            Callback::User(t, this, called) => unsafe {
                self.enter_callback(top, t, this.as_ref(), *called, None, (args, n), dst)
            },
            Callback::Closure(cd) => {
                let t = self.closure_target(cd);
                unsafe {
                    self.enter_callback(top, t, None, cd.bound_static, Some(cd), (args, n), dst)
                }
            }
            Callback::Builtin(b) => {
                let direct = flags.contains(CallFlags::CT_BOUND);
                let unused = flags.contains(CallFlags::RESULT_UNUSED);
                let t: &BuiltinTarget = self.callback_builtin(b, n as usize, direct, unused);
                let Some(d) = &t.on_window else {
                    return Ok(false);
                };
                // SAFETY: `d` is for `n` arguments.
                let Some(r) = (unsafe { self.call_on_window(top, d, args) }) else {
                    return Ok(false);
                };
                free(self);
                self.reg_set(top, dst, r?);
                return Ok(true);
            }
        };
        if entered {
            free(self);
        }
        Ok(entered)
    }
}
