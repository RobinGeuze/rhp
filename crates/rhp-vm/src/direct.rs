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
//! A frame pushed here has `Frame::target` set. It is never the first frame
//! of a nested run, never a generator's, and has no closure.

use std::cell::Cell;

use rhp_bytecode::{FunctionProto, ParamDefault, ProtoFlags, Reg, TypeHint, TypeKind};
use rhp_values::{gc, ClassId, Value};

use crate::calls::ArgRange;
use crate::dispatch::is_scalar;
use crate::regs::Regs;
use crate::sites::Site;
use crate::{Frame, RareBox, UnitFn, Vm};

/// A set of value kinds (bits).
pub(crate) type Kinds = u16;

pub(crate) const NULL: Kinds = 1;
pub(crate) const BOOL: Kinds = 1 << 1;
pub(crate) const INT: Kinds = 1 << 2;
pub(crate) const FLOAT: Kinds = 1 << 3;
pub(crate) const STR: Kinds = 1 << 4;
pub(crate) const ARRAY: Kinds = 1 << 5;
const OBJECT: Kinds = 1 << 6;
pub(crate) const CLOSURE: Kinds = 1 << 7;
pub(crate) const RESOURCE: Kinds = 1 << 8;
/// `true` or `false` alone, looked at when `BOOL` is not in the set.
const TRUE: Kinds = 1 << 9;
const FALSE: Kinds = 1 << 10;
pub(crate) const ANY: Kinds = NULL | BOOL | INT | FLOAT | STR | ARRAY | OBJECT | CLOSURE | RESOURCE;

/// The kind of `v`; none for a reference and an undefined value.
#[inline(always)]
pub(crate) fn kind_of(v: &Value) -> Kinds {
    match v {
        Value::Undef | Value::Ref(_) => 0,
        Value::Null => NULL,
        Value::Bool(_) => BOOL,
        Value::Int(_) => INT,
        Value::Float(_) => FLOAT,
        Value::Str(_) => STR,
        Value::Array(_) => ARRAY,
        Value::Object(_) => OBJECT,
        Value::Closure(_) => CLOSURE,
        Value::Resource(_) => RESOURCE,
    }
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

/// How a function can be called and returned from directly.
struct Shape {
    nregs: u16,
    /// The parameters are the variables `[first, first + nparams)`.
    first: u16,
    nparams: u16,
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
        if p.is_generator
            || p.num_captures > 0
            || !p.superglobals.is_empty()
            || p.flags.intersects(unusual)
            || p.params
                .iter()
                .enumerate()
                .any(|(i, a)| a.by_ref || a.variadic || a.cv as usize != first as usize + i)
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
        let last = p.params.iter().rposition(|a| a.default.is_none());
        let (min, max) = range.unwrap_or((0, None));
        // (Parameters that only the prelude may pass.)
        if max.is_some_and(|m| m < params.len()) {
            return None;
        }
        Some(Shape {
            nregs: p.num_registers,
            first,
            nparams: params.len() as u16,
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

/// A user function, or a method in the class it runs as, that sites call.
pub(crate) struct Target {
    pub(crate) f: UnitFn,
    /// The class whose body it is.
    pub(crate) class: Option<ClassId>,
    pub(crate) is_static: bool,
    /// The body's call sites (`Frame::sites`).
    sites: *const Cell<Site>,
    shape: Option<Shape>,
}

impl Target {
    pub(crate) fn new(
        f: UnitFn,
        class: Option<ClassId>,
        is_static: bool,
        sites: *const Cell<Site>,
        range: Option<ArgRange>,
    ) -> Target {
        let shape = Shape::of(&f.proto, range)
            // A method without a place for its `$this`.
            .filter(|s| class.is_none() || is_static || s.this != Reg::MAX);
        Target {
            f,
            class,
            is_static,
            sites,
            shape,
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

    /// Call `t` from the running frame `fp`: move the arguments into a new
    /// frame and push that. False, with nothing done: the general path has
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
        let CallRegs { dst, base, argc } = call;
        let caller = &*fp;
        // (A window below the temporaries would hold variables.)
        if argc > s.nparams || argc < s.required || (base < caller.proto.num_cvs && argc > 0) {
            return false;
        }
        let window = caller.regs.base().add(base as usize);
        let proto = &t.f.proto;
        for i in 0..argc as usize {
            let v = &mut *window.add(i);
            if matches!(v, Value::Ref(_) | Value::Undef) && !settle(v) {
                return false;
            }
            if s.typed {
                let ty = proto.params.get_unchecked(i).type_hint.as_ref();
                if !self.fits(s.params.get_unchecked(i), ty, v, t.class, called) {
                    return false;
                }
            }
        }
        let this = match this {
            This::None => None,
            This::Copy(p) => Some(Value::clone(&*p)),
            This::Take(p) => Some(std::ptr::replace(p, Value::Null)),
        };
        let internal_caller = t.class.is_some() && caller.proto.is_internal();
        let n = s.nregs as usize;
        let (at, frame, vm_size, vm_page) = self.stack.reserve(n);
        let regs = at.as_ptr();
        for i in 0..n {
            regs.add(i).write(Value::Undef);
        }
        let params = regs.add(s.first as usize);
        for i in 0..argc as usize {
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
        if let Some(o) = this {
            regs.add(s.this as usize).write(o);
        }
        frame.write(Frame {
            proto: proto.clone(),
            unit: t.f.unit,
            regs: Regs::in_arena(at, n),
            sites: t.sites,
            target: Some(t),
            ip: proto.code.as_ptr(),
            ret_dst: dst,
            defining_class: t.class,
            called_class: called,
            capture: false,
            argc: argc as u32,
            global_scope: false,
            closure: None,
            rare: RareBox::default(),
            internal_caller,
            discard,
            vm_size,
            vm_page,
        });
        self.stack.push_reserved();
        true
    }

    /// Return the value in register `src` (`Reg::MAX`: null, from the end of
    /// the body) from the running frame `fp` to its caller. False, with
    /// nothing done: the general path has to.
    ///
    /// # Safety
    /// `fp` is the top frame. It is not valid afterwards.
    #[inline]
    pub(crate) unsafe fn return_direct(&mut self, fp: *mut Frame, src: Reg) -> bool {
        let f = &mut *fp;
        let Some(t) = f.target else {
            return false;
        };
        let Some(s) = &t.shape else {
            return false;
        };
        if f.rare.get().is_some_and(|r| !r.holds_nothing()) || !self.readonly_reinit.is_empty() {
            return false;
        }
        let regs = f.regs.base();
        let ncvs = f.proto.num_cvs;
        let mut v = Value::Null;
        if src == Reg::MAX {
            if !s.falls {
                return false;
            }
        } else {
            let slot = &mut *regs.add(src as usize);
            if let Value::Ref(rc) = &*slot {
                v = rc.borrow().clone();
            }
            let val = if let Value::Null = v { &*slot } else { &v };
            let ty = f.proto.return_type.as_ref();
            if !self.fits(&s.ret, ty, val, t.class, f.called_class) {
                return false;
            }
            if let Value::Null = v {
                v = if src >= ncvs {
                    std::mem::replace(slot, Value::Null)
                } else {
                    slot.clone()
                };
            }
        }
        let pending = self.release_pending();
        if f.discard && matches!(v, Value::Object(_) | Value::Array(_) | Value::Closure(_)) {
            // ZEND_RETURN frees an unused result before the callee's
            // variables and `$this` (the handles come back in that order).
            if pending {
                self.note_drops(std::iter::once(&v).chain(f.regs.iter()));
            }
            v = Value::Null;
            // A temporary may still hold it.
            for r in ncvs as usize..s.nregs as usize {
                if let Value::Object(_) | Value::Array(_) | Value::Closure(_) = &*regs.add(r) {
                    clear(regs.add(r));
                }
            }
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
        if pending && !self.release_frame_held(f) {
            self.release_frame_noted(f);
        }
        // zend_leave_helper: the variables in their order, each a possible
        // root of a cycle, then the temporaries, then `$this`.
        for i in 0..s.nregs {
            let p = regs.add(i as usize);
            if !is_scalar(&*p) && i != s.this {
                if i < ncvs && !s.internal {
                    gc::possible_root_in(self.gc, &*p);
                }
                clear(p);
            }
        }
        if s.this != Reg::MAX {
            let p = regs.add(s.this as usize);
            if !is_scalar(&*p) {
                if !f.internal_caller {
                    gc::possible_root_in(self.gc, &*p);
                }
                clear(p);
            }
        }
        if f.rare.get().is_some() {
            f.rare = RareBox::default();
        }
        self.stack.pop_direct();
        if !wanted {
            unwanted.assume_init_drop();
        }
        true
    }
}
