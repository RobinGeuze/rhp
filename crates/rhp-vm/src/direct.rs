//! Direct calls: a user function, method or static method that a call site
//! has met before runs on registers of the arena, without the general path
//! (`Vm::push_user_frame`, `Vm::push_method_frame`, `Vm::do_return`).
//!
//! **Check first, then move.** [`Vm::enter_direct`] looks at the whole
//! argument window before it takes anything from it. Whatever is out of the
//! ordinary (a count or a type that does not fit, a conversion, an undefined
//! value) is left to the general path, which raises every error and notice.
//! The same goes for a return: [`Vm::return_direct`] either does all of it or
//! nothing.
//!
//! A frame pushed here has `Frame::target` set and is never a generator's.
//! When it is the first of a nested run (a callback of a builtin, a magic
//! method: [`Vm::enter_captured`]) it has `Frame::capture` set too and ends
//! with [`Vm::return_captured`].

use std::cell::Cell;
use std::rc::Rc;

use rhp_builtins::PlainMethod;
use rhp_bytecode::{FunctionProto, ParamDefault, ProtoFlags, Reg, TypeHint, TypeKind};
use rhp_values::{gc, ClassId, ClosureData, ObjectHandle, PhpArray, Value};

use crate::calls::ArgRange;
use crate::dispatch::is_scalar;
use crate::regs::Regs;
use crate::sites::Site;
use crate::{Frame, RareBox, UnitFn, Vm};

/// A set of value kinds: bit n for `Value::tag` n.
pub(crate) type Kinds = u16;

pub(crate) const NULL: Kinds = 1 << 1;
pub(crate) const BOOL: Kinds = 1 << 2;
pub(crate) const INT: Kinds = 1 << 3;
pub(crate) const FLOAT: Kinds = 1 << 4;
pub(crate) const STR: Kinds = 1 << 5;
pub(crate) const ARRAY: Kinds = 1 << 6;
pub(crate) const OBJECT: Kinds = 1 << 7;
/// Of a builtin's parameter by reference alone.
pub(crate) const REF: Kinds = 1 << 8;
pub(crate) const CLOSURE: Kinds = 1 << 9;
pub(crate) const RESOURCE: Kinds = 1 << 10;
/// `true` or `false` alone, looked at when `BOOL` is not in the set.
const TRUE: Kinds = 1 << 11;
const FALSE: Kinds = 1 << 12;
pub(crate) const ANY: Kinds = NULL | BOOL | INT | FLOAT | STR | ARRAY | OBJECT | CLOSURE | RESOURCE;

/// The kind of `v`; one that no set (but [`REF`]) has for a reference and an
/// undefined value.
#[inline(always)]
pub(crate) fn kind_of(v: &Value) -> Kinds {
    1 << v.tag()
}

/// The classes a [`TypeMask`] remembers. (A program that passes the nodes of
/// a syntax tree around has many for one parameter.)
const CLASSES: usize = 4;

/// A declared type, for one function in one scope: which values it takes as
/// they are.
pub(crate) struct TypeMask {
    /// Kinds of which every value fits.
    kinds: Kinds,
    /// Values of other kinds are the general path's business (`callable`
    /// looks at the calling scope).
    only: bool,
    /// Classes found to fit, each at its id modulo the size.
    classes: [Cell<ClassId>; CLASSES],
}

impl TypeMask {
    pub(crate) fn new(ty: Option<&TypeHint>) -> TypeMask {
        let mut kinds = 0;
        let mut only = false;
        match ty {
            None => kinds = ANY,
            Some(t) => {
                if t.nullable {
                    kinds |= NULL;
                }
                if t.kinds.is_empty() && t.groups.is_empty() {
                    kinds = ANY;
                }
                for k in t.kinds.iter().filter(|_| !t.intersection) {
                    kinds |= match k {
                        TypeKind::Mixed => ANY,
                        TypeKind::Int => INT,
                        TypeKind::Float => FLOAT,
                        TypeKind::String => STR,
                        TypeKind::Bool => BOOL,
                        TypeKind::True => TRUE,
                        TypeKind::False => FALSE,
                        TypeKind::Array | TypeKind::Iterable => ARRAY,
                        TypeKind::Object => OBJECT | CLOSURE,
                        TypeKind::Null => NULL,
                        TypeKind::Callable => {
                            only = true;
                            CLOSURE
                        }
                        _ => 0,
                    };
                }
            }
        }
        TypeMask {
            kinds,
            only,
            classes: [const { Cell::new(ClassId::MAX) }; CLASSES],
        }
    }

    /// Where `class` is remembered.
    #[inline(always)]
    fn place(&self, class: ClassId) -> &Cell<ClassId> {
        &self.classes[class as usize % CLASSES]
    }

    fn takes_all(&self) -> bool {
        self.kinds & ANY == ANY
    }

    pub(crate) fn forget_classes(&self) {
        self.classes.iter().for_each(|c| c.set(ClassId::MAX));
    }
}

/// Take the `n` arguments at `at`, which a function has no parameters for.
///
/// # Safety
/// They are there.
#[cold]
#[inline(never)]
unsafe fn more_args(at: *mut Value, n: usize) -> RareBox {
    let mut rare = RareBox::default();
    let take = |i| std::ptr::replace(at.add(i), Value::Null);
    rare.make().extra_args = (0..n).map(take).collect();
    rare
}

/// Take the `n` arguments at `at`, which a variadic parameter collects.
///
/// # Safety
/// They are there.
#[inline(never)]
unsafe fn collect_args(at: *mut Value, n: usize) -> PhpArray {
    let mut a = PhpArray::new();
    for i in 0..n {
        a.push(std::ptr::replace(at.add(i), Value::Null));
    }
    a
}

/// How a function can be called and returned from directly.
struct Shape {
    nregs: u16,
    /// A closure's captures are the variables `[0, ncaptures)`.
    ncaptures: u16,
    /// The parameters are the variables `[first, first + nparams)`.
    first: u16,
    nparams: u16,
    /// One more parameter collects the arguments after those.
    variadic: bool,
    /// The body uses superglobals.
    globals: bool,
    /// One of those, or `refs`.
    mixed: bool,
    /// The parameters by reference, a bit each.
    refs: u64,
    /// Arguments up to the last parameter without a default.
    required: u16,
    /// `Reg::MAX`: the body has no `$this`.
    this: Reg,
    /// Some parameter has a type that not every value fits.
    typed: bool,
    params: Box<[TypeMask]>,
    ret: TypeMask,
    /// Falling off the end needs no check.
    falls: bool,
    /// A function of the prelude: php has no variables here that could be
    /// roots of a cycle.
    internal: bool,
}

impl Shape {
    /// `None`: only the general path calls `p`. `range`: how many arguments
    /// user code may pass a function of the prelude.
    fn of(p: &FunctionProto, range: Option<ArgRange>) -> Option<Shape> {
        let unusual = ProtoFlags::DEPRECATED
            .union(ProtoFlags::NODISCARD)
            .union(ProtoFlags::BEFORE_ZPP);
        let first = p.params.first().map_or(0, |a| a.cv);
        let variadic = p.params.last().is_some_and(|a| a.variadic);
        let nparams = p.params.len() - usize::from(variadic);
        let mut refs = 0;
        for (i, _) in p.params.iter().enumerate().filter(|(_, a)| a.by_ref) {
            // (A prelude function's arguments are zpp's business.)
            if i >= nparams.min(u64::BITS as usize) || p.is_internal() {
                return None;
            }
            refs |= 1 << i;
        }
        if p.is_generator
            || p.is_internal() && !p.superglobals.is_empty()
            || p.flags.intersects(unusual)
            || variadic && p.is_internal()
            || p.params
                .iter()
                .enumerate()
                .any(|(i, a)| a.cv as usize != first as usize + i)
        {
            return None;
        }
        let params: Box<[TypeMask]> = p
            .params
            .iter()
            .map(|a| TypeMask::new(a.type_hint.as_ref()))
            .collect();
        let kinds = p.return_type.as_ref().map_or(&[][..], |t| &t.kinds);
        let mut ret = TypeMask::new(p.return_type.as_ref());
        let void = kinds.contains(&TypeKind::Void);
        if void || kinds.contains(&TypeKind::Never) {
            // (`Vm::check_return_type` looks at no value then.)
            ret.kinds = ANY;
        }
        let last = p.params[..nparams]
            .iter()
            .rposition(|a| a.default.is_none());
        let (min, max) = range.unwrap_or((0, None));
        // (Parameters that only the prelude may pass.)
        if max.is_some_and(|m| m < params.len()) {
            return None;
        }
        Some(Shape {
            nregs: p.num_registers,
            ncaptures: p.num_captures,
            first,
            nparams: nparams as u16,
            variadic,
            globals: !p.superglobals.is_empty(),
            mixed: variadic || refs != 0 || !p.superglobals.is_empty(),
            refs,
            required: last.map_or(0, |i| i + 1).max(min) as u16,
            this: p.this_cv.unwrap_or(Reg::MAX),
            typed: params.iter().any(|t| !t.takes_all()),
            params,
            ret,
            falls: p.return_type.is_none() || void,
            internal: p.is_internal(),
        })
    }
}

impl Shape {
    /// The `$this` a call of the closure `cd` starts with, when its body
    /// has one.
    fn bound_this(&self, cd: &ClosureData) -> Option<Value> {
        let o = cd.bound_this.as_ref().filter(|_| self.this != Reg::MAX)?;
        Some(Value::Object(o.clone()))
    }
}

/// A user function, a method in the class it runs as, or a closure's body in
/// the class it is bound to.
pub(crate) struct Target {
    pub(crate) f: UnitFn,
    /// The class whose body it is.
    pub(crate) class: Option<ClassId>,
    /// The body's call sites (`Frame::sites`).
    pub(crate) sites: *const Cell<Site>,
    /// It takes an argument by reference.
    pub(crate) by_ref: bool,
    shape: Option<Shape>,
    /// What a method of the prelude mostly does, without a frame.
    plain: Option<&'static PlainMethod>,
}

impl Target {
    pub(crate) fn new(
        f: UnitFn,
        class: Option<ClassId>,
        sites: *const Cell<Site>,
        range: Option<ArgRange>,
        plain: Option<&'static PlainMethod>,
    ) -> Target {
        let shape = Shape::of(&f.proto, range);
        Target {
            by_ref: f.proto.params.iter().any(|p| p.by_ref),
            f,
            class,
            sites,
            shape,
            plain,
        }
    }

    /// Whether the body, a method's, has a place for `$this`.
    pub(crate) fn has_this(&self) -> bool {
        self.shape.as_ref().is_none_or(|s| s.this != Reg::MAX)
    }

    /// How `cd`, whose body it is, can be called directly.
    fn closure_shape(&self, cd: &ClosureData) -> Option<&Shape> {
        let s = self.shape.as_ref()?;
        (s.ncaptures as usize == cd.captures.len()).then_some(s)
    }

    /// How the closure `cd`, whose body it is, or else it with its `$this`
    /// can be called directly.
    #[inline(always)]
    fn callable_shape(
        &self,
        this: Option<&ObjectHandle>,
        cd: Option<&Rc<ClosureData>>,
    ) -> Option<&Shape> {
        match cd {
            Some(cd) => self.closure_shape(cd),
            None => self
                .shape
                .as_ref()
                .filter(|s| s.ncaptures == 0 && (this.is_none() || s.this != Reg::MAX)),
        }
    }

    /// A class id is about to name another class.
    pub(crate) fn forget_classes(&self) {
        if let Some(s) = &self.shape {
            s.params.iter().for_each(TypeMask::forget_classes);
            s.ret.forget_classes();
        }
    }
}

/// The operands of a call with an argument window.
#[derive(Clone, Copy)]
pub(crate) struct CallRegs {
    pub(crate) dst: Reg,
    pub(crate) base: Reg,
    pub(crate) argc: u16,
}

/// The `$this` of a direct call.
#[derive(Clone, Copy)]
pub(crate) enum This {
    None,
    /// The object in this register, which keeps it.
    Copy(*const Value),
    /// The object in this register, a temporary the call uses up.
    Take(*mut Value),
}

/// `Frame::direct`: the call's result is unused.
const DISCARDED: u8 = 1;
/// `Frame::direct`: the frame is the first of a nested run.
const CAPTURED: u8 = 2;
/// `Frame::direct`: the frame is a closure's.
const OF_CLOSURE: u8 = 4;

/// How [`Vm::push_direct`] sets up a frame besides its values.
struct Entry<'a> {
    dst: Reg,
    discard: bool,
    capture: bool,
    internal_caller: bool,
    closure: Option<&'a Rc<ClosureData>>,
}

/// Drop the value in a register and leave null there.
#[inline(never)]
pub(crate) unsafe fn clear(p: *mut Value) {
    drop(std::ptr::replace(p, Value::Null));
}

/// Make a reference in a by-value argument's slot its value. False for an
/// undefined one.
#[cold]
#[inline(never)]
pub(crate) fn settle(v: &mut Value) -> bool {
    let n = match v {
        Value::Ref(rc) => match &*rc.borrow() {
            Value::Undef => return false,
            v => v.clone(),
        },
        _ => return false,
    };
    *v = n;
    true
}

impl Vm {
    /// Whether `v` fits the type `ty` (`t`'s) as it is. False also when only
    /// the general path can tell.
    #[inline(always)]
    pub(crate) fn fits(
        &self,
        t: &TypeMask,
        ty: Option<&TypeHint>,
        v: &Value,
        class: Option<ClassId>,
        called: Option<ClassId>,
    ) -> bool {
        if t.kinds & kind_of(v) != 0 {
            return true;
        }
        if let Value::Object(h) = v {
            let c = h.borrow().class;
            if t.place(c).get() == c {
                return true;
            }
        }
        self.fits_slow(t, ty, v, class, called)
    }

    #[inline(never)]
    fn fits_slow(
        &self,
        t: &TypeMask,
        ty: Option<&TypeHint>,
        v: &Value,
        class: Option<ClassId>,
        called: Option<ClassId>,
    ) -> bool {
        match v {
            Value::Bool(b) if t.kinds & if *b { TRUE } else { FALSE } != 0 => return true,
            Value::Undef | Value::Ref(_) => return false,
            _ => {}
        }
        let Some(ty) = ty.filter(|_| !t.only) else {
            return false;
        };
        if ty.kinds.contains(&TypeKind::StaticType) {
            // The called class decides, which may be another each time.
            return matches!(v, Value::Object(h) if Some(h.borrow().class) == called);
        }
        // (`strict`: a value that needs a conversion does not fit.)
        if !matches!(self.check_one(v, ty, true, class), Ok(None)) {
            return false;
        }
        if let Value::Object(h) = v {
            let c = h.borrow().class;
            t.place(c).set(c);
        }
        true
    }

    /// Give the int `v`, which does not fit the type `ty` (`t`'s), the float
    /// or (`weak`) the string that it converts to with nothing to report.
    #[inline(never)]
    fn convert_int(
        &self,
        t: &TypeMask,
        ty: Option<&TypeHint>,
        v: &mut Value,
        weak: bool,
        class: Option<ClassId>,
    ) -> bool {
        let Value::Int(n) = *v else {
            return false;
        };
        if t.only {
            return false;
        }
        if t.kinds & FLOAT != 0 {
            *v = Value::Float(n as f64);
            return true;
        }
        if !weak || t.kinds & STR == 0 {
            return false;
        }
        match ty.map(|ty| self.check_one(v, ty, false, class)) {
            Some(Ok(Some(s))) => {
                *v = s;
                true
            }
            _ => false,
        }
    }

    /// Whether a call of `t` with the `argc` arguments at `window` needs
    /// nothing of the general path. A reference to a by-value argument is
    /// read, and an int converted (php converts the arguments in their order
    /// too, up to the first that is refused). `weak`: the caller is known to
    /// be in coercive typing mode. `MORE`: a function of the program may get
    /// more arguments than it has parameters.
    ///
    /// # Safety
    /// There are `argc` values at `window`.
    #[inline(always)]
    unsafe fn args_fit<const MORE: bool>(
        &self,
        t: &Target,
        s: &Shape,
        window: *mut Value,
        argc: u16,
        called: Option<ClassId>,
        weak: bool,
    ) -> bool {
        if argc < s.required {
            return false;
        }
        debug_assert!(MORE || !s.mixed);
        if MORE && s.mixed {
            return self.args_fit_mixed(t, s, window, argc, called, weak);
        }
        if argc > s.nparams && (!MORE || s.internal) {
            return false;
        }
        for i in s.nparams..argc {
            let v = &mut *window.add(i as usize);
            if matches!(v, Value::Ref(_) | Value::Undef) && !settle(v) {
                return false;
            }
        }
        for i in 0..argc.min(s.nparams) as usize {
            let v = &mut *window.add(i);
            if matches!(v, Value::Ref(_) | Value::Undef) && !settle(v) {
                return false;
            }
            if s.typed {
                let ty = t.f.proto.params.get_unchecked(i).type_hint.as_ref();
                let mask = s.params.get_unchecked(i);
                if !self.fits(mask, ty, v, t.class, called)
                    && (s.internal || !self.convert_int(mask, ty, v, weak, t.class))
                {
                    return false;
                }
            }
        }
        true
    }

    /// [`Vm::args_fit`] for a function with a variadic parameter or one by
    /// reference, and enough arguments. A reference to a parameter by
    /// reference stays.
    ///
    /// # Safety
    /// The same.
    #[inline(never)]
    unsafe fn args_fit_mixed(
        &self,
        t: &Target,
        s: &Shape,
        window: *mut Value,
        argc: u16,
        called: Option<ClassId>,
        weak: bool,
    ) -> bool {
        for i in 0..argc as usize {
            let v = &mut *window.add(i);
            // The parameter. Beyond them all, one that is not variadic takes
            // anything.
            let p = if i < s.nparams as usize || s.variadic {
                i.min(s.nparams as usize)
            } else {
                if matches!(v, Value::Ref(_) | Value::Undef) && !settle(v) {
                    return false;
                }
                continue;
            };
            let typed = s.typed;
            let ty = t.f.proto.params.get_unchecked(p).type_hint.as_ref();
            let mask = s.params.get_unchecked(p);
            if i < s.nparams as usize && s.refs >> i & 1 != 0 {
                // (Sent as a copy or a temporary: the general path makes it a
                // reference or complains.)
                let Value::Ref(rc) = v else {
                    return false;
                };
                let Ok(v) = rc.try_borrow() else {
                    return false;
                };
                if typed && !self.fits(mask, ty, &v, t.class, called) {
                    return false;
                }
                continue;
            }
            if matches!(v, Value::Ref(_) | Value::Undef) && !settle(v) {
                return false;
            }
            if typed
                && !self.fits(mask, ty, v, t.class, called)
                && !self.convert_int(mask, ty, v, weak, t.class)
            {
                return false;
            }
        }
        true
    }

    /// Push the frame of a call of `t` and move the arguments into it.
    ///
    /// # Safety
    /// [`Vm::args_fit`] said yes. `t` has a place for `this`, and as many
    /// captures as the closure.
    #[inline(always)]
    unsafe fn push_direct<const MORE: bool>(
        &mut self,
        t: &'static Target,
        s: &Shape,
        this: Option<Value>,
        called: Option<ClassId>,
        (window, argc): (*mut Value, u16),
        how: Entry<'_>,
    ) {
        let proto = &t.f.proto;
        let n = s.nregs as usize;
        let given = if MORE { argc.min(s.nparams) } else { argc };
        let more = (argc - given) as usize;
        let (at, frame, vm_size, vm_page) = self.stack.reserve(n, more);
        let regs = at.as_ptr();
        for i in 0..n {
            regs.add(i).write(Value::Undef);
        }
        if let Some(cd) = how.closure {
            for (i, c) in cd.captures.iter().enumerate() {
                regs.add(i).write(c.copy_slot());
            }
        }
        let params = regs.add(s.first as usize);
        for i in 0..given as usize {
            // The value moves (php moves arguments into the callee's
            // frame, so they go with it).
            std::ptr::copy_nonoverlapping(window.add(i), params.add(i), 1);
            window.add(i).write(Value::Null);
        }
        for i in argc..s.nparams {
            let p = proto.params.get_unchecked(i as usize);
            if let Some(ParamDefault::Const(k)) = &p.default {
                params
                    .add(i as usize)
                    .write(proto.consts[*k as usize].clone());
            }
        }
        let mut variadic_args = None;
        if MORE && s.variadic {
            let rest = collect_args(window.add(given as usize), more);
            variadic_args = (more > 0).then(|| rest.clone());
            params.add(s.nparams as usize).write(Value::Array(rest));
        }
        if let Some(o) = this {
            let p = regs.add(s.this as usize);
            if how.closure.is_some() {
                // (It may have captured another.)
                clear(p);
            }
            p.write(o);
        }
        if MORE && s.globals {
            for (cv, name) in proto.superglobals.iter() {
                // (`$GLOBALS` compiles to its own opcodes.)
                if name.as_bytes() != b"GLOBALS" {
                    let cell = self.global_cell(name.as_bytes());
                    regs.add(*cv as usize).write(Value::Ref(cell));
                }
            }
        }
        frame.write(Frame {
            proto: proto.clone(),
            unit: t.f.unit,
            regs: Regs::in_arena(at, n),
            sites: t.sites,
            target: Some(t),
            ip: proto.code.as_ptr(),
            ret_dst: how.dst,
            defining_class: t.class,
            called_class: called,
            capture: how.capture,
            argc: argc as u32,
            global_scope: false,
            closure: how.closure.cloned(),
            variadic_args,
            rare: if MORE && more > 0 && !s.variadic {
                more_args(window.add(given as usize), more)
            } else {
                RareBox::default()
            },
            internal_caller: how.internal_caller,
            direct: (u8::from(how.discard) * DISCARDED)
                | (u8::from(how.capture) * CAPTURED)
                | (u8::from(how.closure.is_some()) * OF_CLOSURE),
            vm_size,
            vm_page,
        });
        self.stack.push_reserved();
    }

    /// Do what the method `t` does for the object `h` and the arguments at
    /// `window` when that needs no frame ([`PlainMethod`]):
    /// its value. The arguments are gone then. `None`, with nothing done but
    /// references read: the method has to run.
    ///
    /// # Safety
    /// [`Vm::args_fit`] said yes for the `argc` values at `window`, and `t`
    /// has [`Target::plain`].
    #[inline(never)]
    unsafe fn call_plain(
        &mut self,
        t: &Target,
        h: &ObjectHandle,
        (window, argc): (*mut Value, u16),
    ) -> Option<Value> {
        let m = t.plain?;
        if argc != m.argc || self.dropped_streams.get() || self.call_owes() {
            return None;
        }
        let args = std::slice::from_raw_parts_mut(window, argc as usize);
        if self.release_pending() {
            // (So nothing the dispatch loop polls for becomes due.)
            let matters = |v: &Value| !is_scalar(v) && self.release_matters(v);
            if self.releases.owed || args.iter().any(matters) {
                return None;
            }
            self.pay_scan();
        }
        let v = (m.run)(self, h, args)?;
        for a in args {
            if !is_scalar(a) {
                clear(a);
            }
        }
        Some(v)
    }

    /// [`Vm::call_plain`] for a call of the running frame `fp`. `this` is
    /// released as when the method returns. False, with nothing done: the
    /// method has to run.
    ///
    /// # Safety
    /// As for [`Vm::enter_direct`], and as for [`Vm::call_plain`].
    #[inline(never)]
    unsafe fn enter_plain(
        &mut self,
        fp: *mut Frame,
        t: &Target,
        s: &Shape,
        this: This,
        CallRegs { dst, base, argc }: CallRegs,
        discard: bool,
    ) -> bool {
        if dst == Reg::MAX {
            return false;
        }
        let (at, taken) = match this {
            This::None => return false,
            This::Copy(p) => (p, None),
            This::Take(p) => (p.cast_const(), Some(p)),
        };
        let Value::Object(h) = &*at else {
            return false;
        };
        if taken.is_some() && (Rc::strong_count(h) == 1 || self.release_pending()) {
            return false;
        }
        // (The method may let go of the variable's last other holder.)
        let h = h.clone();
        let caller = &*fp;
        let window = caller.regs.base().add(base as usize);
        let Some(v) = self.call_plain(t, &h, (window, argc)) else {
            return false;
        };
        debug_assert!(
            s.falls || self.fits(&s.ret, t.f.proto.return_type.as_ref(), &v, t.class, None)
        );
        if let Some(p) = taken {
            clear(p);
        }
        if discard && matches!(v, Value::Object(_) | Value::Array(_) | Value::Closure(_)) {
            // (As in `leave_direct`.)
            self.release_unused_internal(v, Value::Object(h));
            return true;
        }
        let d = &mut *caller.regs.base().add(dst as usize);
        if is_scalar(d) {
            std::ptr::write(d, v);
        } else {
            self.reg_set(self.stack.len() - 1, dst, v);
        }
        if !(t.class.is_some() && caller.proto.is_internal()) {
            gc::possible_root_in(self.gc, &Value::Object(h));
        }
        true
    }

    /// Call `t` from the running frame `fp`: move the arguments into a new
    /// frame and push that, or have the call done already
    /// ([`Vm::enter_plain`]). False, with nothing done: the general path has
    /// to make the call.
    ///
    /// # Safety
    /// `fp` is the top frame, and `this` points to an object in its
    /// registers. `fp` is not valid afterwards.
    #[inline]
    pub(crate) unsafe fn enter_direct(
        &mut self,
        fp: *mut Frame,
        t: &'static Target,
        this: This,
        called: Option<ClassId>,
        call: CallRegs,
        discard: bool,
    ) -> bool {
        let Some(s) = &t.shape else {
            return false;
        };
        if s.mixed || call.argc > s.nparams {
            return self.enter_mixed(fp, t, s, this, called, call, discard);
        }
        self.enter_shape::<false>(fp, t, s, this, called, call, discard)
    }

    /// [`Vm::enter_direct`] of a function with a variadic parameter or one by
    /// reference, or with more arguments than it has parameters.
    ///
    /// # Safety
    /// The same.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    unsafe fn enter_mixed(
        &mut self,
        fp: *mut Frame,
        t: &'static Target,
        s: &Shape,
        this: This,
        called: Option<ClassId>,
        call: CallRegs,
        discard: bool,
    ) -> bool {
        self.enter_shape::<true>(fp, t, s, this, called, call, discard)
    }

    /// [`Vm::enter_direct`] of `t`, which has the shape `s`.
    ///
    /// # Safety
    /// The same.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    unsafe fn enter_shape<const MORE: bool>(
        &mut self,
        fp: *mut Frame,
        t: &'static Target,
        s: &Shape,
        this: This,
        called: Option<ClassId>,
        call: CallRegs,
        discard: bool,
    ) -> bool {
        debug_assert!(s.ncaptures == 0);
        let CallRegs { dst, base, argc } = call;
        let caller = &*fp;
        // (A window below the temporaries would hold variables.)
        if base < caller.proto.num_cvs && argc > 0 {
            return false;
        }
        let window = caller.regs.base().add(base as usize);
        debug_assert!(s.this != Reg::MAX || matches!(this, This::None));
        if !self.args_fit::<MORE>(t, s, window, argc, called, !caller.proto.strict_types) {
            return false;
        }
        if t.plain.is_some() && self.enter_plain(fp, t, s, this, call, discard) {
            return true;
        }
        let this = match this {
            This::None => None,
            This::Copy(p) => Some(Value::clone(&*p)),
            This::Take(p) => Some(std::ptr::replace(p, Value::Null)),
        };
        let how = Entry {
            dst,
            discard,
            capture: false,
            internal_caller: t.class.is_some() && caller.proto.is_internal(),
            closure: None,
        };
        self.push_direct::<MORE>(t, s, this, called, (window, argc), how);
        true
    }

    /// [`Vm::enter_direct`] for the closure `cd`.
    ///
    /// # Safety
    /// `fp` is the top frame. It is not valid afterwards.
    pub(crate) unsafe fn enter_closure(
        &mut self,
        fp: *mut Frame,
        cd: &Rc<ClosureData>,
        CallRegs { dst, base, argc }: CallRegs,
    ) -> bool {
        let t = self.closure_target(cd);
        let Some(s) = t.closure_shape(cd) else {
            return false;
        };
        let caller = &*fp;
        if base < caller.proto.num_cvs && argc > 0 {
            return false;
        }
        let window = caller.regs.base().add(base as usize);
        if !self.args_fit::<true>(
            t,
            s,
            window,
            argc,
            cd.bound_static,
            !caller.proto.strict_types,
        ) {
            return false;
        }
        let how = Entry {
            dst,
            // (Looked up when it returns something to free.)
            discard: false,
            capture: false,
            internal_caller: false,
            closure: Some(cd),
        };
        let this = s.bound_this(cd);
        self.push_direct::<true>(t, s, this, cd.bound_static, (window, argc), how);
        true
    }

    /// Push the frame of a call from Rust code, of the closure `cd` or else
    /// of `t` with its `$this`, for a nested run ([`Vm::return_captured`]
    /// ends it). False, with nothing done but references read: the general
    /// path has to make the call.
    #[inline(never)]
    pub(crate) fn enter_captured(
        &mut self,
        t: &'static Target,
        this: Option<&ObjectHandle>,
        called: Option<ClassId>,
        cd: Option<&Rc<ClosureData>>,
        args: &mut Vec<Value>,
    ) -> bool {
        let Some(s) = t.callable_shape(this, cd) else {
            return false;
        };
        let argc = args.len().min(u16::MAX as usize) as u16;
        let window = args.as_mut_ptr();
        // SAFETY: `argc` is at most the length. What the arguments leave
        // behind is null.
        unsafe {
            if !self.args_fit::<true>(t, s, window, argc, called, false) {
                return false;
            }
            let how = Entry {
                dst: 0,
                discard: false,
                capture: true,
                internal_caller: false,
                closure: cd,
            };
            let this = match cd {
                Some(cd) => s.bound_this(cd),
                None => this.map(|o| Value::Object(o.clone())),
            };
            self.push_direct::<true>(t, s, this, called, (window, argc), how);
        }
        true
    }

    /// Push the frame of a call that frame `top` makes of a callback: of the
    /// closure `cd`, or else of `t` with its `$this`. The `argc` arguments
    /// move from `window`. False, with nothing done but references read: the
    /// general path has to make the call.
    ///
    /// # Safety
    /// `top` is the top frame. There are `argc` values at `window`, no
    /// variables among them.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn enter_callback(
        &mut self,
        top: usize,
        t: &'static Target,
        this: Option<&ObjectHandle>,
        called: Option<ClassId>,
        cd: Option<&Rc<ClosureData>>,
        (window, argc): (*mut Value, u16),
        dst: Reg,
    ) -> bool {
        let Some(s) = t.callable_shape(this, cd) else {
            return false;
        };
        let weak = !self.stack[top].proto.strict_types;
        if !self.args_fit::<true>(t, s, window, argc, called, weak) {
            return false;
        }
        let how = Entry {
            dst,
            // (A closure's is looked up when it returns something to free.)
            discard: cd.is_none() && self.frame_at_discarded_call(top),
            capture: false,
            internal_caller: false,
            closure: cd,
        };
        let this = match cd {
            Some(cd) => s.bound_this(cd),
            None => this.map(|o| Value::Object(o.clone())),
        };
        self.push_direct::<true>(t, s, this, called, (window, argc), how);
        true
    }

    /// Push the frame of the `__call` or `__callStatic` `t` with its two
    /// arguments, for a call of the running frame. False, with nothing done:
    /// the general path has to make the call.
    pub(crate) fn enter_trampoline(
        &mut self,
        t: &'static Target,
        this: Option<&ObjectHandle>,
        called: ClassId,
        args: &mut [Value; 2],
        dst: Reg,
    ) -> bool {
        let Some(s) = &t.shape else {
            return false;
        };
        if s.ncaptures != 0 || s.mixed || (this.is_some() && s.this == Reg::MAX) {
            return false;
        }
        let caller = self.stack.len() - 1;
        let proto = &self.stack[caller].proto;
        let (weak, internal) = (!proto.strict_types, proto.is_internal());
        // SAFETY: there are two values. What the arguments leave behind is
        // null.
        unsafe {
            let window = args.as_mut_ptr();
            if !self.args_fit::<false>(t, s, window, 2, Some(called), weak) {
                return false;
            }
            let how = Entry {
                dst,
                discard: self.frame_at_discarded_call(caller),
                capture: false,
                internal_caller: internal,
                closure: None,
            };
            let this = this.map(|o| Value::Object(o.clone()));
            self.push_direct::<false>(t, s, this, Some(called), (window, 2), how);
        }
        true
    }

    /// Put the value that the frame `f` returns from register `src`
    /// (`Reg::MAX`: null, from the end of the body) in `v`, which is null;
    /// it is taken from a temporary. False, with nothing done: it has to be
    /// converted (more than an int is) or refused.
    #[inline(always)]
    unsafe fn result(&self, f: &Frame, t: &Target, s: &Shape, src: Reg, v: &mut Value) -> bool {
        if src == Reg::MAX {
            return s.falls;
        }
        let slot = &mut *f.regs.base().add(src as usize);
        if let Value::Ref(rc) = &*slot {
            *v = rc.borrow().clone();
        }
        let val = if let Value::Null = v { &*slot } else { &*v };
        let ty = f.proto.return_type.as_ref();
        if !self.fits(&s.ret, ty, val, t.class, f.called_class) {
            let mut c = val.clone();
            let weak = !f.proto.strict_types;
            if s.internal || !self.convert_int(&s.ret, ty, &mut c, weak, t.class) {
                *v = Value::Null;
                return false;
            }
            *v = c;
            return true;
        }
        if let Value::Null = v {
            *v = if src >= f.proto.num_cvs {
                std::mem::replace(slot, Value::Null)
            } else {
                slot.clone()
            };
        }
        true
    }

    /// Put what the frame `f` returns from `src` in the caller's register
    /// `d`, which holds a scalar. False, with nothing done: more than a move
    /// is needed ([`Vm::result`], or the release of an unused result).
    #[inline(always)]
    unsafe fn return_plain(&self, f: &Frame, s: &Shape, src: Reg, d: &mut Value) -> bool {
        if src == Reg::MAX {
            if s.falls {
                std::ptr::write(d, Value::Null);
            }
            return s.falls;
        }
        let slot = &mut *f.regs.base().add(src as usize);
        let kind = kind_of(slot);
        if s.ret.kinds & kind == 0
            || f.direct & DISCARDED != 0 && kind & (ARRAY | OBJECT | CLOSURE) != 0
        {
            return false;
        }
        std::ptr::write(
            d,
            if src >= f.proto.num_cvs {
                std::ptr::replace(slot, Value::Null)
            } else {
                slot.clone()
            },
        );
        true
    }

    /// Whether the frame `f` holds something that only the general return
    /// takes care of.
    #[inline(always)]
    fn leaves_more(&self, f: &Frame) -> bool {
        f.rare.get().is_some_and(|r| !r.holds_nothing()) || !self.readonly_reinit.is_empty()
    }

    /// Release what the frame `f` holds (zend_leave_helper): the variables in
    /// their order, each a possible root of a cycle, the temporaries,
    /// `$this`, then the closure. `pending`: [`Vm::release_pending`].
    #[inline(always)]
    unsafe fn release_direct<const CLOSURE: bool>(
        &mut self,
        f: &mut Frame,
        s: &Shape,
        pending: bool,
    ) {
        if pending && self.filtered_streams > 0 {
            self.dtor_check = true;
        }
        let regs = f.regs.base();
        let ncvs = f.proto.num_cvs;
        for i in 0..s.nregs {
            let p = regs.add(i as usize);
            if !is_scalar(&*p) && i != s.this {
                self.release_held(p, i < ncvs && !s.internal, pending);
            }
        }
        if let Some(a) = f.variadic_args.take() {
            if pending {
                self.note_variadic(&a);
            }
        }
        if s.this != Reg::MAX {
            let p = regs.add(s.this as usize);
            if !is_scalar(&*p) {
                self.release_held(p, !CLOSURE && !f.internal_caller, pending);
            }
        }
        if CLOSURE {
            self.release_closure(f, pending);
        }
        if f.rare.get().is_some() {
            f.rare = RareBox::default();
        }
        if pending {
            self.pay_scan();
        }
    }

    /// A frame lets go of the value at `p`, which is not a scalar. `root`:
    /// it may leave a cycle behind.
    #[inline(always)]
    unsafe fn release_held(&mut self, p: *mut Value, root: bool, pending: bool) {
        match std::ptr::replace(p, Value::Null) {
            Value::Str(s) => drop(s),
            v => self.release_handle(v, root, pending),
        }
    }

    #[inline(never)]
    fn release_handle(&mut self, v: Value, root: bool, pending: bool) {
        if root {
            gc::possible_root_in(self.gc, &v);
        }
        if pending {
            self.note_held(&v);
        }
    }

    #[inline(never)]
    fn release_closure(&mut self, f: &mut Frame, pending: bool) {
        if let Some(c) = f.closure.take() {
            self.release_handle(Value::Closure(c), true, pending);
        }
    }

    /// Return the value in register `src` (`Reg::MAX`: null, from the end of
    /// the body) from the running frame `fp` to its caller. False, with
    /// nothing done: the general path has to.
    ///
    /// # Safety
    /// `fp` is the top frame. It is not valid afterwards.
    #[inline]
    pub(crate) unsafe fn return_direct(&mut self, fp: *mut Frame, src: Reg) -> bool {
        if (*fp).direct & !DISCARDED != 0 {
            return (*fp).direct & CAPTURED == 0 && self.return_closure(fp, src);
        }
        self.leave_direct::<false>(fp, src)
    }

    #[inline(never)]
    unsafe fn return_closure(&mut self, fp: *mut Frame, src: Reg) -> bool {
        self.leave_direct::<true>(fp, src)
    }

    /// [`Vm::return_direct`], for a closure's frame or another's.
    #[inline(always)]
    unsafe fn leave_direct<const CLOSURE: bool>(&mut self, fp: *mut Frame, src: Reg) -> bool {
        let f = &mut *fp;
        let Some(t) = f.target else {
            return false;
        };
        let Some(s) = &t.shape else {
            return false;
        };
        if self.leaves_more(f) {
            return false;
        }
        if !CLOSURE && !s.internal && f.ret_dst != Reg::MAX {
            let caller = &*fp.sub(1);
            let d = &mut *caller.regs.base().add(f.ret_dst as usize);
            if is_scalar(d) && self.return_plain(f, s, src, d) {
                let pending = self.release_pending();
                self.release_direct::<false>(f, s, pending);
                self.stack.pop_direct();
                return true;
            }
        }
        let mut v = Value::Null;
        if !self.result(f, t, s, src, &mut v) {
            return false;
        }
        let pending = self.release_pending();
        if (CLOSURE || f.direct & DISCARDED != 0)
            && matches!(v, Value::Object(_) | Value::Array(_) | Value::Closure(_))
            && !s.internal
            && (!CLOSURE || self.frame_at_discarded_call(self.stack.len() - 2))
        {
            // ZEND_RETURN frees an unused result before the callee's
            // variables and `$this` (the handles come back in that order);
            // ZEND_DO_FCALL that of an internal function after its
            // arguments, but before `$this`.
            if pending {
                let temps = f.regs.iter().skip(f.proto.num_cvs as usize);
                self.note_drops(std::iter::once(&v).chain(temps));
            }
            v = Value::Null;
            // A temporary may still hold it.
            for r in f.proto.num_cvs as usize..s.nregs as usize {
                let p = f.regs.base().add(r);
                if let Value::Object(_) | Value::Array(_) | Value::Closure(_) = &*p {
                    clear(p);
                }
            }
        }
        if s.internal
            && s.this != Reg::MAX
            && f.direct & DISCARDED != 0
            && matches!(v, Value::Object(_) | Value::Array(_) | Value::Closure(_))
        {
            let this = std::mem::replace(&mut *f.regs.base().add(s.this as usize), Value::Null);
            self.release_direct::<CLOSURE>(f, s, pending);
            self.stack.pop_direct();
            self.release_unused_internal(v, this);
            return true;
        }
        let mut unwanted = std::mem::MaybeUninit::<Value>::uninit();
        let wanted = f.ret_dst != Reg::MAX;
        if wanted {
            let caller = &*fp.sub(1);
            let d = &mut *caller.regs.base().add(f.ret_dst as usize);
            if is_scalar(d) {
                std::ptr::write(d, v);
            } else {
                self.reg_set(self.stack.len() - 2, f.ret_dst, v);
            }
        } else {
            // (Nobody wants a constructor's; it goes after the frame.)
            unwanted.write(v);
            let at = self.stack.len() - 1;
            if self.ctor_frames.last().is_some_and(|c| c.0 == at) {
                self.ctor_frames.pop();
            }
        }
        self.release_direct::<CLOSURE>(f, s, pending);
        self.stack.pop_direct();
        if !wanted {
            unwanted.assume_init_drop();
        }
        true
    }

    /// The arguments of the call `call` that frame `top` made go, then as
    /// [`Vm::release_unused_internal`] its result.
    #[cold]
    #[inline(never)]
    pub(crate) fn release_unused_of(&mut self, top: usize, call: CallRegs, this: Value) {
        if self.stack.len() != top + 1 {
            return;
        }
        let mut take = |r: Reg| {
            let slot = &mut self.stack[top].regs[r as usize];
            std::mem::replace(slot, Value::Null)
        };
        let v = take(call.dst);
        let args: Vec<Value> = (0..call.argc).map(|i| take(call.base + i)).collect();
        if self.release_pending() {
            self.note_drops(args.iter());
        }
        drop(args);
        self.release_unused_internal(v, this);
    }

    /// ZEND_DO_FCALL after an internal function whose arguments are gone:
    /// its unused result `v` goes, then the `$this` the call held.
    #[cold]
    #[inline(never)]
    pub(crate) fn release_unused_internal(&mut self, v: Value, this: Value) {
        if self.release_pending() {
            self.note_drops([&v, &this].into_iter());
        }
        drop(v);
        gc::possible_root_in(self.gc, &this);
        drop(this);
    }

    /// [`Vm::return_direct`] for a frame that [`Vm::enter_captured`] pushed:
    /// the value goes to the Rust code that runs it. `None`: as false there.
    ///
    /// # Safety
    /// `fp` is the top frame. After a value it is not valid.
    #[inline(never)]
    pub(crate) unsafe fn return_captured(&mut self, fp: *mut Frame, src: Reg) -> Option<Value> {
        let f = &mut *fp;
        let t = f.target?;
        let s = t.shape.as_ref()?;
        if self.leaves_more(f) {
            return None;
        }
        let mut v = Value::Null;
        if !self.result(f, t, s, src, &mut v) {
            return None;
        }
        let pending = self.release_pending();
        if pending {
            // The caller's copies of the arguments and of the result go
            // unseen.
            self.dtor_check = true;
        }
        if f.direct & OF_CLOSURE != 0 {
            self.release_direct::<true>(f, s, pending);
        } else {
            self.release_direct::<false>(f, s, pending);
        }
        self.stack.pop_direct();
        Some(v)
    }
}
