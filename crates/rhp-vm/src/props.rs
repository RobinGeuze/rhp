//! Object properties: fetch, store, isset/unset, magic accessors, typed and
//! readonly slots, and `clone`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_builtins as builtins;
use rhp_bytecode::{Reg, TypeHint, TypeKind};
use rhp_values::text::lossless;
use rhp_values::{
    ArrayKey, ClassId, ClassKind, ObjectData, ObjectHandle, PhpArray, PhpStr, Thrown, Value,
};

use crate::calls::is_handler_accessor;
use crate::classes::{Deny, PropRes};
use crate::sites::Site;
use crate::{classes, deref, Vm};

/// Whether a typed property holding `old` accepts `new` as it is, with no
/// check: both null, ints, floats or strings. A type that accepted one
/// such value accepts any other (php has no literal int, float or string
/// types, and coercion never changes an exact match); `true`/`false` do
/// differ, so bools are left to the full check.
#[inline(always)]
pub(crate) fn same_scalar_kind(old: &Value, new: &Value) -> bool {
    matches!(
        (old, new),
        (Value::Null, Value::Null)
            | (Value::Int(_), Value::Int(_))
            | (Value::Float(_), Value::Float(_))
            | (Value::Str(_), Value::Str(_))
    )
}

/// Whether the single type `ty` names is the scalar, array or null type of
/// `v`: php tests its type mask first too (i_zend_check_property_type).
/// False: the full check decides.
#[inline(always)]
fn in_type_mask(ty: &TypeHint, v: &Value) -> bool {
    if let [k] = &ty.kinds[..] {
        if matches!(
            (k, v),
            (TypeKind::Int, Value::Int(_))
                | (TypeKind::String, Value::Str(_))
                | (TypeKind::Array, Value::Array(_))
                | (TypeKind::Bool, Value::Bool(_))
                | (TypeKind::Float, Value::Float(_))
                | (TypeKind::Mixed, _)
        ) {
            return true;
        }
    }
    ty.nullable && matches!(v, Value::Null)
}

thread_local! {
    /// The object a clone() with properties is writing (its id), and the
    /// readonly properties it reinitialized (kept out of `Vm`: rarely set).
    static CLONE_WITH: RefCell<Option<(u32, Vec<PhpStr>)>> = const { RefCell::new(None) };
}

/// The property `name` (resolved to `res`) when the `__isset()` that just
/// ran created it: its value is used, not `__get()`'s (GH-12695).
fn made_by_isset(h: &ObjectHandle, res: &PropRes, name: &PhpStr) -> Option<Value> {
    let h = h.borrow();
    match res {
        PropRes::Slot(k) => h.props().get(k).cloned(),
        PropRes::Dynamic => h.props().get(name).cloned(),
        PropRes::Denied(_) => None,
    }
}

/// What stands between a store and a declared property.
#[derive(Clone, Copy)]
pub(crate) struct Guard {
    readonly: bool,
    set_visibility: bool,
    declaring_class: ClassId,
}

impl Guard {
    pub(crate) fn of(pe: &classes::PropEntry) -> Guard {
        Guard {
            readonly: pe.readonly,
            set_visibility: pe.set_visibility.is_some(),
            declaring_class: pe.declaring_class,
        }
    }

    /// Only the full path writes the property once it is set.
    #[inline(always)]
    fn once(self) -> bool {
        self.readonly | self.set_visibility
    }
}

/// The object `v` is or refers to.
#[inline(always)]
fn object_in(v: &Value) -> Option<&ObjectHandle> {
    match v {
        Value::Object(h) => Some(h),
        // SAFETY: nothing writes to the cell while the instruction that
        // holds `v` reads a property.
        Value::Ref(rc) => match unsafe { &*rc.as_ptr() } {
            Value::Object(h) => Some(h),
            _ => None,
        },
        _ => None,
    }
}

/// What `h` holds, for an instruction that reads one property of it: a
/// borrow without its count.
#[inline(always)]
fn object_data(h: &ObjectHandle) -> &ObjectData {
    debug_assert!(h.try_borrow().is_ok());
    // SAFETY: no borrow outlives an instruction, and this one makes none.
    unsafe { &*h.as_ptr() }
}

impl Vm {
    /// The property `$o->p` of an instruction that knows it: what
    /// [`Vm::prop_fetch_cached`] gives, in place. Good until the next write.
    #[inline(always)]
    pub(crate) fn fetch_at_site<'a>(
        o: &'a Value,
        site: &Cell<Site>,
        scope: Option<ClassId>,
    ) -> Option<&'a Value> {
        let od = object_data(object_in(o)?);
        let at = site.get().read_slot(od.class, scope)?;
        // SAFETY: the site knows the class, and its objects have its layout.
        match unsafe { od.props().slot_at(at) } {
            Value::Undef => None,
            // SAFETY: the instruction reads the value and writes nothing yet.
            Value::Ref(rc) => Some(unsafe { &*rc.as_ptr() }),
            v => Some(v),
        }
    }

    /// The object in register `r` of frame `top` and the slot of its
    /// declared property `name` that the frame's scope reaches, when the
    /// class's lookup cache knows it and nothing (hooks, a handler) stands
    /// in between: `f` gets the slot. `None`: take the full path.
    #[inline(always)]
    fn with_cached_slot<R>(
        &self,
        top: usize,
        r: Reg,
        name: &PhpStr,
        f: impl FnOnce(&ObjectHandle, usize, &classes::PropEntry) -> Option<R>,
    ) -> Option<R> {
        let frame = &self.stack[top];
        let cell;
        let h = match &frame.regs[r as usize] {
            Value::Object(h) => h,
            Value::Ref(rc) => {
                cell = rc.borrow();
                match &*cell {
                    Value::Object(h) => h,
                    _ => return None,
                }
            }
            _ => return None,
        };
        let ce = &self.classes[h.borrow().class as usize];
        if ce.hooked {
            return None;
        }
        let hit = ce.cache.prop(name, frame.defining_class)?;
        let (_, pe) = ce.props.get_index(hit.at)?;
        if !hit.same_key {
            if pe.name != *name {
                return None;
            }
            ce.cache.refresh_prop(name, frame.defining_class);
        }
        f(h, hit.at, pe)
    }

    /// `FETCH_OBJ_R` of a set declared property through the lookup cache
    /// (see [`Vm::with_cached_slot`]).
    #[inline(always)]
    pub(crate) fn prop_fetch_cached(
        &self,
        top: usize,
        r: Reg,
        name: &PhpStr,
        site: &Cell<Site>,
    ) -> Option<Value> {
        self.with_cached_slot(top, r, name, |h, at, _| {
            let od = h.borrow();
            site.set(Site::prop_read(
                od.class,
                self.stack[top].defining_class,
                at,
            ));
            match od.props().slot(at)? {
                Value::Undef => None,
                v => Some(deref(v)),
            }
        })
    }

    /// `ISSET_ISEMPTY_PROP_OBJ` (isset) of a set declared property through
    /// the lookup cache.
    #[inline(always)]
    pub(crate) fn prop_isset_cached(&self, top: usize, r: Reg, name: &PhpStr) -> Option<bool> {
        self.with_cached_slot(top, r, name, |h, at, _| {
            match h.borrow().props().slot(at)? {
                Value::Undef => None,
                Value::Ref(rc) => Some(!matches!(*rc.borrow(), Value::Null)),
                v => Some(!matches!(v, Value::Null)),
            }
        })
    }

    /// Whether `v` is of type `ty` (declared by `decl`) as it is, with
    /// nothing to convert. False: the full check decides.
    #[inline(always)]
    pub(crate) fn exact_type(&self, ty: &TypeHint, v: &Value, decl: ClassId) -> bool {
        in_type_mask(ty, v) || self.exact_type_slow(ty, v, decl)
    }

    #[inline(never)]
    fn exact_type_slow(&self, ty: &TypeHint, v: &Value, decl: ClassId) -> bool {
        // (Strict: no scalar conversion is worth trying.)
        matches!(self.check_one(v, ty, true, Some(decl)), Ok(None))
    }

    /// Whether the empty slot of the typed property `guard` is of on `od` is
    /// uninitialized, and a write from `scope` just sets it. False when it
    /// was unset() (`__set` may serve it), on a lazy object, with a set
    /// visibility, and for a readonly property outside its class or while a
    /// clone reinitializes some.
    #[inline(always)]
    fn first_write_ok(&self, od: &ObjectData, guard: Guard, scope: Option<ClassId>) -> bool {
        if od.lazy().is_some()
            || !(self.unset_typed_props.is_empty() || !self.unset_typed_props.contains_key(&od.id))
        {
            return false;
        }
        if guard.readonly {
            scope == Some(guard.declaring_class)
                && self.readonly_reinit.is_empty()
                && CLONE_WITH.with(|c| c.borrow().is_none())
        } else {
            !guard.set_visibility
        }
    }

    /// `ASSIGN_OBJ` to a writable declared property through the lookup
    /// cache: what [`Vm::prop_store_as`] does for one that is set, or typed
    /// and not initialized yet, when the value needs no conversion. `val`
    /// becomes the old value. Gives where that was; `None`, with nothing done:
    /// the full path must run.
    #[inline(always)]
    pub(crate) fn prop_swap_cached(
        &self,
        top: usize,
        r: Reg,
        name: &PhpStr,
        val: &mut Value,
    ) -> Option<(ClassId, usize)> {
        self.with_cached_slot(top, r, name, |h, at, pe| {
            if pe.hooks.is_some() {
                return None;
            }
            let mut od = h.borrow_mut();
            if self.classes[od.class as usize].handlers.is_some_and(|t| {
                t.property.is_some() || (t.write_property.is_some() && !self.is_internal_frame(top))
            }) {
                return None;
            }
            match od.props().slot(at)? {
                Value::Ref(_) => return None,
                // (An empty untyped slot was unset().)
                Value::Undef => {
                    if pe.ty.is_none()
                        || !self.first_write_ok(&od, Guard::of(pe), self.stack[top].defining_class)
                    {
                        return None;
                    }
                }
                _ if pe.readonly || pe.set_visibility.is_some() => return None,
                _ => {}
            }
            let slot = od.props_mut().slot_mut(at)?;
            if let Some(ty) = &pe.ty {
                if !same_scalar_kind(slot, val) && !in_type_mask(ty, val) {
                    // (The check may look at this very object.)
                    drop(od);
                    if !self.exact_type_slow(ty, val, pe.declaring_class) {
                        return None;
                    }
                    let mut od = h.borrow_mut();
                    std::mem::swap(od.props_mut().slot_mut(at)?, val);
                    return Some((od.class, at));
                }
            }
            std::mem::swap(slot, val);
            Some((od.class, at))
        })
    }

    /// [`Vm::prop_swap_cached`] for `StoreProp`. Gives `val` back when the
    /// full path must run.
    #[inline(always)]
    pub(crate) fn prop_store_cached(
        &mut self,
        top: usize,
        r: Reg,
        name: &PhpStr,
        site: &Cell<Site>,
        mut val: Value,
    ) -> Result<(), Value> {
        let Some(at) = self.prop_swap_cached(top, r, name, &mut val) else {
            return Err(val);
        };
        if self.store_site_learns(site) {
            self.remember_write(top, at, site);
        }
        if !crate::dispatch::is_scalar(&val) {
            self.note_drop(&val);
            rhp_values::gc::possible_root_in(self.gc, &val);
        }
        Ok(())
    }

    /// Let the site of a store that [`Vm::prop_swap_cached`] made remember
    /// the property.
    #[inline(never)]
    fn remember_write(&mut self, top: usize, (cls, at): (ClassId, usize), site: &Cell<Site>) {
        let t = self.prop_target(cls, at);
        site.set(Site::prop_write(cls, self.stack[top].defining_class, t));
    }

    /// The store `$o->p = src` of an instruction that knows the property:
    /// what [`Vm::prop_swap_cached`] does. Gives the old value. `None`, with
    /// nothing done: the site knows another class's property, or the full
    /// path must run.
    #[inline(always)]
    pub(crate) fn store_at_site(
        &self,
        o: &Value,
        site: &Cell<Site>,
        scope: Option<ClassId>,
        src: &Value,
    ) -> Option<Value> {
        let h = object_in(o)?;
        let od = object_data(h);
        let t = site.get().write_target(od.class, scope)?;
        // SAFETY: the site knows the class, and its objects have its layout.
        match unsafe { od.props().slot_at(t.at) } {
            Value::Ref(_) => return None,
            // (An empty untyped slot was unset().)
            Value::Undef => {
                if t.ty.is_none() || !self.first_write_ok(od, t.guard, scope) {
                    return None;
                }
            }
            _ if t.guard.once() => return None,
            _ => {}
        }
        if !self.fits(
            &t.mask,
            t.ty.as_deref(),
            src,
            Some(t.guard.declaring_class),
            None,
        ) {
            return None;
        }
        let v = src.clone();
        // SAFETY: as above.
        let slot = unsafe { h.borrow_mut().props_mut().slot_at_mut(t.at) as *mut Value };
        Some(unsafe { std::ptr::replace(slot, v) })
    }

    /// The array a plain declared property of the object in register `r`
    /// holds (`$o->p` in `$o->p[$k] = v`), through the lookup cache: `f`
    /// gets it in place. `None`: take the full path.
    #[inline(always)]
    pub(crate) fn with_cached_array<R>(
        &self,
        top: usize,
        r: Reg,
        name: &PhpStr,
        f: impl FnOnce(&mut PhpArray) -> Option<R>,
    ) -> Option<R> {
        self.with_cached_slot(top, r, name, |h, at, pe| {
            if pe.readonly || pe.set_visibility.is_some() || pe.hooks.is_some() {
                return None;
            }
            let mut od = h.borrow_mut();
            if self.classes[od.class as usize]
                .handlers
                .is_some_and(|t| t.checks_writes())
            {
                return None;
            }
            match od.props_mut().slot_mut(at)? {
                Value::Array(a) => f(a),
                _ => None,
            }
        })
    }

    /// The slot an open lvalue cursor of one property step on a variable
    /// (`$o->p` in `$o->p++`, `$o->p .= …`) reaches, when the lookup cache
    /// resolves it to a set, writable, unhooked declared property that holds
    /// no reference: `f` gets it and whether the property is typed. `None`:
    /// take the cursor path.
    #[inline(always)]
    pub(crate) fn with_cursor_prop_slot<R>(
        &self,
        top: usize,
        f: impl FnOnce(&mut Value, bool) -> Option<R>,
    ) -> Option<R> {
        if self.cursor_static.is_some() {
            return None;
        }
        let crate::lvalue::CursorRoot::Cv(cv) = self.cursor_root else {
            return None;
        };
        let [crate::lvalue::CursorStep::Prop(name)] = &self.cursor_steps[..] else {
            return None;
        };
        self.with_cached_prop(top, cv, name, f)
    }

    /// The same for the property `name` of the object in register `r`.
    #[inline(always)]
    pub(crate) fn with_cached_prop<R>(
        &self,
        top: usize,
        r: Reg,
        name: &PhpStr,
        f: impl FnOnce(&mut Value, bool) -> Option<R>,
    ) -> Option<R> {
        if !self.readonly_reinit.is_empty() {
            return None;
        }
        self.with_cached_slot(top, r, name, |h, at, pe| {
            if pe.readonly || pe.set_visibility.is_some() || pe.hooks.is_some() {
                return None;
            }
            let mut od = h.borrow_mut();
            if self.classes[od.class as usize]
                .handlers
                .is_some_and(|t| t.checks_writes())
            {
                return None;
            }
            let slot = od.props_mut().slot_mut(at)?;
            if matches!(slot, Value::Undef | Value::Ref(_)) {
                return None;
            }
            f(slot, pe.ty.is_some())
        })
    }

    /// Whether `v` is an instance of the named class/interface (or a Closure for
    /// the `Closure` type). Unresolvable target class → lenient `true` (the class
    /// may be autoloadable; we don't reject on a name we can't see).
    /// The dimension handlers that answer for property `name` of `h`, which
    /// does not exist (spl_array_read_property and its siblings, with
    /// ARRAY_AS_PROPS).
    #[inline]
    pub(crate) fn prop_as_dim(
        &self,
        h: &ObjectHandle,
        scope: Option<ClassId>,
        name: &PhpStr,
    ) -> Option<&'static builtins::zend::object_handlers::DimensionHandlers> {
        let cls = h.borrow().class;
        let t = self.classes[cls as usize].handlers?;
        if !(t.props_as_dims?)(h) {
            return None;
        }
        // zend_std_has_property(ZEND_PROPERTY_EXISTS): a static or an
        // inaccessible property is none, a virtual one is there.
        let key = match classes::resolve_prop(&self.classes, cls, scope, name) {
            PropRes::Slot(k) if self.class(cls).props.get(&k).is_some_and(|p| p.virt) => {
                return None
            }
            PropRes::Slot(k) => k,
            PropRes::Dynamic => name.clone(),
            PropRes::Denied(_) => return t.dimension,
        };
        let there = h.borrow().props().contains_key(&key);
        (!there).then_some(t.dimension).flatten()
    }

    /// Read property `pname` off `o` (visibility-checked, `__get` fallback).
    pub(crate) fn prop_fetch(
        &mut self,
        top: usize,
        o: Value,
        pname: PhpStr,
    ) -> Result<Value, Thrown> {
        let scope = self.stack[top].defining_class;
        self.prop_fetch_as(o, pname, scope)
    }

    /// [`Vm::prop_fetch`] from an explicit scope (php's `EG(fake_scope)`,
    /// as `ReflectionProperty::getValue` reads).
    pub(crate) fn prop_fetch_as(
        &mut self,
        o: Value,
        pname: PhpStr,
        scope: Option<ClassId>,
    ) -> Result<Value, Thrown> {
        Ok(match o {
            Value::Object(h) => {
                let cls = h.borrow().class;
                if let Some(d) = self.prop_as_dim(&h, scope, &pname) {
                    let k = Value::Str(pname);
                    let ty = builtins::zend::object_handlers::DimType::R;
                    return Ok((d.read)(self, &h, Some(&k), ty)?.unwrap_or(Value::Null));
                }
                let mut absent_slot = None;
                let (res, at) = classes::resolve_prop_at(&self.classes, cls, scope, &pname);
                let denied = match res {
                    PropRes::Slot(k) => {
                        if self.classes[cls as usize].hooked {
                            if let Some(r) = self.hooked_read(&h, cls, &k) {
                                return r.map(|v| deref(&v));
                            }
                        }
                        if let Some(v) = h.borrow().props().get_at(at, &k) {
                            return Ok(deref(v));
                        }
                        // A lazy slot skips __get() and initializes.
                        if self.lazy_slot(&h, Some(&k)) {
                            let inst = self.lazy_init(&h)?;
                            return self.prop_fetch_as(Value::Object(inst), pname, scope);
                        }
                        // Skip __get() for an uninitialized typed property.
                        if self.uninit_typed(&h, &k) {
                            if let Some(e) = self.typed_slot(cls, &k) {
                                return Err(e);
                            }
                        }
                        absent_slot = Some(k);
                        None
                    }
                    PropRes::Dynamic => {
                        self.static_as_instance_notice(cls, scope, &pname, b"__get")?;
                        if Some(cls) == self.incomplete_class {
                            if self.pending_magic_fetch == builtins::MagicFetch::Write {
                                return Err(self.incomplete_error(&h, "modify a property"));
                            }
                            self.incomplete_warning(&h)?;
                            return Ok(Value::Null);
                        }
                        if let Some(v) = h.borrow().props().get(&pname) {
                            return Ok(deref(v));
                        }
                        None
                    }
                    PropRes::Denied(vis) => Some(vis),
                };
                if let Some(inst) = self.proxy_guarded(&h, b"__get", &pname) {
                    return self.prop_fetch_as(Value::Object(inst), pname, scope);
                }
                match self.magic(&h, cls, b"__get", &pname) {
                    Some(getter) => {
                        let write = self.pending_magic_fetch == builtins::MagicFetch::Write
                            && !getter.proto.is_internal();
                        let arg = Value::str(pname.as_bytes());
                        let r = self.call_magic(&getter, &h, cls, b"__get", &pname, vec![arg])?;
                        if write && !matches!(r, Value::Ref(_) | Value::Object(_)) {
                            let msg = format!(
                                "Indirect modification of overloaded property {}::${} has no effect",
                                lossless(self.class(cls).name.as_bytes()),
                                lossless(pname.as_bytes())
                            );
                            self.diag(builtins::E_NOTICE, &msg)?;
                        }
                        // (A built-in stand-in accessor is its class's own
                        // read_property handler: no check.)
                        self.check_magic_get(cls, &getter, absent_slot.as_ref(), r)?
                    }
                    None if denied.is_none() && self.lazy_slot(&h, absent_slot.as_ref()) => {
                        let inst = self.lazy_init(&h)?;
                        let guarded = self.lookup_method(cls, b"__get").is_some();
                        return self.with_guard(&inst, guarded, b"__get", &pname, |vm| {
                            vm.prop_fetch_as(Value::Object(inst.clone()), pname.clone(), scope)
                        });
                    }
                    None => match denied {
                        Some(vis) => {
                            return Err(classes::prop_access_err(
                                &self.classes,
                                cls,
                                pname.as_bytes(),
                                vis,
                            ))
                        }
                        None => {
                            if let Some(e) =
                                absent_slot.as_ref().and_then(|k| self.typed_slot(cls, k))
                            {
                                return Err(e);
                            }
                            let msg = [
                                b"Undefined property: ",
                                self.class(cls).name.as_bytes(),
                                b"::$",
                                pname.as_bytes(),
                            ]
                            .concat();
                            self.diag(builtins::E_WARNING, &msg)?;
                            Value::Null
                        }
                    },
                }
            }
            Value::Closure(_) => {
                let msg = [b"Undefined property: Closure::$", pname.as_bytes()].concat();
                self.diag(builtins::E_WARNING, &msg)?;
                Value::Null
            }
            other => {
                let name = rhp_builtins::zval_value_name(self, &other);
                let msg = [
                    b"Attempt to read property \"",
                    pname.as_bytes(),
                    b"\" on ",
                    name.as_bytes(),
                ]
                .concat();
                self.diag(builtins::E_WARNING, &msg)?;
                Value::Null
            }
        })
    }

    /// php's FETCH_OBJ_W / FETCH_OBJ_UNSET (`unset`): the property below a
    /// nested write. A non-object container is "Attempt to modify property"
    /// (null for an unset); an absent dynamic property without `__get` is
    /// created as null (zend_std_get_property_ptr_ptr).
    pub(crate) fn prop_fetch_w(
        &mut self,
        top: usize,
        o: Value,
        pname: PhpStr,
        unset: bool,
    ) -> Result<Value, Thrown> {
        let o = deref(&o);
        match &o {
            Value::Object(h) => {
                if self.cursor_hooked(top, h, &pname) {
                    return Ok(deref(&self.hook_write_fetch(top, h, &pname)?));
                }
                let cls = h.borrow().class;
                let scope = self.stack[top].defining_class;
                if let Some(d) = self.prop_as_dim(h, scope, &pname) {
                    use builtins::zend::object_handlers::DimType;
                    let ty = if unset { DimType::Unset } else { DimType::W };
                    let v = (d.read)(self, h, Some(&Value::Str(pname)), ty)?;
                    return Ok(v.map_or(Value::Null, |v| deref(&v)));
                }
                // A readonly / set-restricted property (zend_std_read_property
                // for BP_VAR_W/UNSET).
                if let PropRes::Slot(k) = classes::resolve_prop(&self.classes, cls, scope, &pname) {
                    if let Some(pe) = self.class(cls).props.get(&k) {
                        if pe.hooks.is_none()
                            && (pe.readonly
                                || (pe.set_visibility.is_some()
                                    && classes::set_access_ok(&self.classes, cls, scope, &k)
                                        .is_err()))
                        {
                            let v = h.borrow().props().get(&k).map(deref);
                            match v {
                                Some(v @ Value::Object(_)) => return Ok(v),
                                None if unset => return Ok(Value::Null),
                                _ => return Err(self.indirect_modification_err(top, cls, &k)),
                            }
                        }
                        // An uninitialized property is null here (the slot
                        // zend_std_get_property_ptr_ptr returns is undefined).
                        if pe.hooks.is_none()
                            && pe.ty.is_some()
                            && !h.borrow().is_lazy()
                            && !h.borrow().props().contains_key(&k)
                            && (self.uninit_typed(h, &k)
                                || self.lookup_method(cls, b"__get").is_none())
                        {
                            return Ok(Value::Null);
                        }
                        // One that was unset is null from now on.
                        if pe.hooks.is_none()
                            && pe.ty.is_none()
                            && !h.borrow().is_lazy()
                            && !h.borrow().props().contains_key(&k)
                            && self.lookup_method(cls, b"__get").is_none()
                        {
                            h.borrow_mut().props_mut().insert(k, Value::Null);
                            return Ok(Value::Null);
                        }
                    }
                }
                if Some(cls) != self.incomplete_class
                    && !h.borrow().is_lazy()
                    && matches!(
                        classes::resolve_prop(&self.classes, cls, scope, &pname),
                        PropRes::Dynamic
                    )
                    && !h.borrow().props().contains_key(&pname)
                    && self.lookup_method(cls, b"__get").is_none()
                {
                    self.static_as_instance_notice(cls, scope, &pname, b"__get")?;
                    let r = self.check_dynamic_prop(top, cls, &pname);
                    // (Made even when the deprecation's handler threw.)
                    if r.is_ok() || std::mem::take(&mut self.dyn_prop_threw) {
                        h.borrow_mut().props_mut().insert(pname, Value::Null);
                    }
                    return r.map(|_| Value::Null);
                }
            }
            Value::Closure(_) => {}
            _ if unset => return Ok(Value::Null),
            other => {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Attempt to modify property \"{}\" on {}",
                        lossless(pname.as_bytes()),
                        rhp_builtins::zval_value_name(self, other)
                    ),
                ))
            }
        }
        self.fetching_as(builtins::MagicFetch::Write, |vm| {
            vm.prop_fetch(top, o, pname)
        })
    }

    /// "Cannot indirectly modify readonly property" / "Cannot indirectly
    /// modify private(set) property … from …" for the declared slot `key`.
    pub(crate) fn indirect_modification_err(
        &self,
        top: usize,
        cls: ClassId,
        key: &PhpStr,
    ) -> Thrown {
        let pe = &self.class(cls).props[key];
        if pe.readonly {
            return Thrown::error(
                "Error",
                format!(
                    "Cannot indirectly modify readonly property {}::${}",
                    lossless(self.class(pe.declaring_class).name.as_bytes()),
                    lossless(pe.name.as_bytes())
                ),
            );
        }
        let scope = self.stack[top].defining_class;
        match classes::set_access_ok(&self.classes, cls, scope, key) {
            Err(e) => classes::set_access_err(
                &self.classes,
                self.stack[top].called_class,
                "indirectly modify",
                e,
            ),
            Ok(()) => Thrown::error("Error", "Cannot indirectly modify property"),
        }
    }

    /// What the class's `has_property` handler says about a hooked property,
    /// for empty() with `check_empty`.
    fn handler_has_property(
        &mut self,
        h: &ObjectHandle,
        cls: ClassId,
        k: &PhpStr,
        check_empty: bool,
    ) -> Result<Option<bool>, Thrown> {
        match self.class(cls).handlers.and_then(|t| t.has_property) {
            Some(f) => f(self, h, k.as_bytes(), check_empty),
            None => Ok(None),
        }
    }

    /// `isset($o->name)`: a set, non-null property reachable from the scope,
    /// else `__isset`, else false.
    pub(crate) fn prop_isset(
        &mut self,
        top: usize,
        o: Value,
        pname: PhpStr,
    ) -> Result<bool, Thrown> {
        let Value::Object(h) = o else {
            return Ok(false);
        };
        let cls = h.borrow().class;
        let scope = self.stack[top].defining_class;
        if let Some(d) = self.prop_as_dim(&h, scope, &pname) {
            return (d.has)(self, &h, &Value::Str(pname), false);
        }
        let (res, at) = classes::resolve_prop_at(&self.classes, cls, scope, &pname);
        let present = match &res {
            PropRes::Slot(k)
                if self.classes[cls as usize].hooked && self.hooked_entry(cls, k).is_some() =>
            {
                if let Some(set) = self.handler_has_property(&h, cls, k, false)? {
                    return Ok(set);
                }
                match self.hooked_read(&h, cls, k) {
                    Some(r) => return Ok(!matches!(deref(&r?), Value::Null)),
                    None => h.borrow().props().get(k).cloned(),
                }
            }
            PropRes::Slot(k) => h.borrow().props().get_at(at, k).cloned(),
            PropRes::Dynamic if Some(cls) == self.incomplete_class => {
                self.incomplete_warning(&h)?;
                return Ok(false);
            }
            PropRes::Dynamic => h.borrow().props().get(&pname).cloned(),
            PropRes::Denied(_) => None,
        };
        if let Some(v) = present {
            // A declared/dynamic property: set iff non-null.
            return Ok(!matches!(deref(&v), Value::Null));
        }
        if let PropRes::Slot(k) = &res {
            // Skip __isset() for an uninitialized typed or lazy property.
            if self.lazy_slot(&h, Some(k)) {
                return self.lazy_isset(top, &h, pname, |vm, t, o, n| vm.prop_isset(t, o, n));
            }
            if self.uninit_typed(&h, k) {
                return Ok(false);
            }
        }
        if let Some(inst) = self.proxy_guarded(&h, b"__isset", &pname) {
            return self.prop_isset(top, Value::Object(inst), pname);
        }
        match self.magic(&h, cls, b"__isset", &pname) {
            Some(m) => {
                let nm = Value::str(pname.as_bytes());
                let r = self.call_magic(&m, &h, cls, b"__isset", &pname, vec![nm.clone()])?;
                let r = self.truthy(&r)?;
                if !self.has_reads(&h) {
                    return Ok(r);
                }
                // has_property reads the property (BP_VAR_IS) and asks the
                // standard handler only when that finds none.
                if let Some(g) = self.magic(&h, cls, b"__get", &pname).filter(|_| r) {
                    let v = self.call_magic(&g, &h, cls, b"__get", &pname, vec![nm])?;
                    return Ok(!matches!(deref(&v), Value::Null));
                }
                let r = self.call_magic(&m, &h, cls, b"__isset", &pname, vec![nm])?;
                self.truthy(&r)
            }
            None if !matches!(res, PropRes::Slot(_)) && self.lazy_slot(&h, None) => {
                self.lazy_isset(top, &h, pname, |vm, t, o, n| vm.prop_isset(t, o, n))
            }
            None => Ok(false),
        }
    }

    /// [`builtins::zend::object_handlers::PropertyHandlers::has_reads`] of
    /// `h`'s class.
    fn has_reads(&self, h: &ObjectHandle) -> bool {
        let handlers = self.class(h.borrow().class).handlers;
        handlers
            .and_then(|t| t.property)
            .is_some_and(|p| (p.has_reads)(h))
    }

    /// has_property's lazy_init label: initialize `h`, then ask the
    /// instance, holding its `__isset` guard for the property.
    fn lazy_isset<T>(
        &mut self,
        top: usize,
        h: &ObjectHandle,
        pname: PhpStr,
        f: impl FnOnce(&mut Self, usize, Value, PhpStr) -> Result<T, Thrown>,
    ) -> Result<T, Thrown> {
        let inst = self.lazy_init(h)?;
        let icls = inst.borrow().class;
        let guarded = self.lookup_method(icls, b"__isset").is_some();
        let n = pname.clone();
        self.with_guard(&inst, guarded, b"__isset", &n, |vm| {
            f(vm, top, Value::Object(inst.clone()), pname)
        })
    }

    /// Run `f` holding the magic guard `which` for `name` on `h` (when
    /// `guard` is set and it is not held already).
    pub(crate) fn with_guard<T>(
        &mut self,
        h: &ObjectHandle,
        guard: bool,
        which: &'static [u8],
        name: &PhpStr,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let key = (h.borrow().id, which, name.clone());
        if !guard || self.prop_guards.contains(&key) {
            return f(self);
        }
        self.prop_guards.insert(key.clone());
        let r = f(self);
        self.prop_guards.remove(&key);
        r
    }

    /// For an initialized proxy whose instance holds the magic guard `which`
    /// for `name` (a recursive call from the instance's magic method,
    /// GH-21478): the instance, to forward to.
    fn proxy_guarded(
        &self,
        h: &ObjectHandle,
        which: &'static [u8],
        name: &PhpStr,
    ) -> Option<ObjectHandle> {
        let inst = h.borrow().lazy_instance()?;
        let id = inst.borrow().id;
        self.prop_guards
            .contains(&(id, which, name.clone()))
            .then_some(inst)
    }

    /// `empty($o->name)` (zend_std_has_property, ZEND_PROPERTY_NOT_EMPTY): a
    /// reachable set property's falsiness, else `__isset` and — only if it
    /// says yes — `__get`; inaccessible / missing without magic is empty.
    pub(crate) fn prop_empty(
        &mut self,
        top: usize,
        o: Value,
        pname: PhpStr,
    ) -> Result<bool, Thrown> {
        let Value::Object(h) = o else {
            return Ok(true);
        };
        let cls = h.borrow().class;
        let scope = self.stack[top].defining_class;
        if let Some(d) = self.prop_as_dim(&h, scope, &pname) {
            return Ok(!(d.has)(self, &h, &Value::Str(pname), true)?);
        }
        let res = classes::resolve_prop(&self.classes, cls, scope, &pname);
        let present = match &res {
            PropRes::Slot(k)
                if self.classes[cls as usize].hooked && self.hooked_entry(cls, k).is_some() =>
            {
                if let Some(set) = self.handler_has_property(&h, cls, k, true)? {
                    return Ok(!set);
                }
                match self.hooked_read(&h, cls, k) {
                    Some(r) => return Ok(!self.truthy(&deref(&r?))?),
                    None => h.borrow().props().get(k).cloned(),
                }
            }
            PropRes::Slot(k) => h.borrow().props().get(k).cloned(),
            PropRes::Dynamic if Some(cls) == self.incomplete_class => {
                self.incomplete_warning(&h)?;
                return Ok(true);
            }
            PropRes::Dynamic => h.borrow().props().get(&pname).cloned(),
            PropRes::Denied(_) => None,
        };
        // zend_is_true, through an object's cast_object.
        if let Some(v) = present {
            return Ok(!self.truthy(&deref(&v))?);
        }
        if let PropRes::Slot(k) = &res {
            if self.lazy_slot(&h, Some(k)) {
                return self.lazy_isset(top, &h, pname, |vm, t, o, n| vm.prop_empty(t, o, n));
            }
            if self.uninit_typed(&h, k) {
                return Ok(true);
            }
        }
        if let Some(inst) = self.proxy_guarded(&h, b"__isset", &pname) {
            return self.prop_empty(top, Value::Object(inst), pname);
        }
        let nm = || Value::str(pname.as_bytes());
        let Some(m) = self.magic(&h, cls, b"__isset", &pname) else {
            if !matches!(res, PropRes::Slot(_)) && self.lazy_slot(&h, None) {
                return self.lazy_isset(top, &h, pname, |vm, t, o, n| vm.prop_empty(t, o, n));
            }
            return Ok(true);
        };
        self.pending_magic_fetch = builtins::MagicFetch::Empty;
        let r = self.call_magic(&m, &h, cls, b"__isset", &pname, vec![nm()])?;
        let r = self.truthy(&r)?;
        if self.has_reads(&h) && (!r || self.magic(&h, cls, b"__get", &pname).is_none()) {
            // (the read found nothing: the standard handler asks again)
            let r = self.call_magic(&m, &h, cls, b"__isset", &pname, vec![nm()])?;
            self.truthy(&r)?;
            return Ok(true);
        }
        if !r {
            return Ok(true);
        }
        if let Some(v) = made_by_isset(&h, &res, &pname) {
            return Ok(!self.truthy(&deref(&v))?);
        }
        match self.magic(&h, cls, b"__get", &pname) {
            Some(g) => {
                let v = self.call_magic(&g, &h, cls, b"__get", &pname, vec![nm()])?;
                let set = self.truthy(&deref(&v))?;
                // (It goes before the object.)
                self.note_drop(&v);
                Ok(!set)
            }
            None => Ok(true),
        }
    }

    /// `$o->name` in BP_VAR_IS mode (an isset / empty / `??` container): the
    /// reachable set property, else `__isset` then (if it says yes) `__get`,
    /// else null — never an access error (zend_std_read_property, BP_VAR_IS).
    pub(crate) fn prop_fetch_is(
        &mut self,
        top: usize,
        o: Value,
        pname: PhpStr,
    ) -> Result<Value, Thrown> {
        let Value::Object(h) = o else {
            return Ok(Value::Null);
        };
        let cls = h.borrow().class;
        let scope = self.stack[top].defining_class;
        if let Some(d) = self.prop_as_dim(&h, scope, &pname) {
            let k = Value::Str(pname);
            let ty = builtins::zend::object_handlers::DimType::Is;
            return Ok((d.read)(self, &h, Some(&k), ty)?.unwrap_or(Value::Null));
        }
        let res = classes::resolve_prop(&self.classes, cls, scope, &pname);
        let present = match &res {
            PropRes::Slot(k)
                if self.classes[cls as usize].hooked && self.hooked_entry(cls, k).is_some() =>
            {
                if self.handler_has_property(&h, cls, k, false)? == Some(false) {
                    return Ok(Value::Null);
                }
                match self.hooked_read(&h, cls, k) {
                    Some(r) => return r.map(|v| deref(&v)),
                    None => h.borrow().props().get(k).cloned(),
                }
            }
            PropRes::Slot(k) => h.borrow().props().get(k).cloned(),
            PropRes::Dynamic if Some(cls) == self.incomplete_class => {
                self.incomplete_warning(&h)?;
                return Ok(Value::Null);
            }
            PropRes::Dynamic => h.borrow().props().get(&pname).cloned(),
            PropRes::Denied(_) => None,
        };
        if let Some(v) = present {
            return Ok(deref(&v));
        }
        let has_isset = self.lookup_method(cls, b"__isset").is_some();
        // The instance gets the guard only if one was looked at on `h`: a
        // lazy slot goes to uninit_error before any magic method.
        let lazy_fetch = |vm: &mut Self, pname: PhpStr, magic: bool| {
            let inst = vm.lazy_init(&h)?;
            let which: &'static [u8] = if has_isset { b"__isset" } else { b"__get" };
            let guarded = magic && vm.lookup_method(cls, which).is_some();
            let n = pname.clone();
            vm.with_guard(&inst, guarded, which, &n, |vm| {
                vm.prop_fetch_is(top, Value::Object(inst.clone()), pname)
            })
        };
        if let PropRes::Slot(k) = &res {
            if self.lazy_slot(&h, Some(k)) {
                return lazy_fetch(self, pname, false);
            }
            if self.uninit_typed(&h, k) {
                return Ok(Value::Null);
            }
        }
        let which: &'static [u8] = if has_isset { b"__isset" } else { b"__get" };
        if let Some(inst) = self.proxy_guarded(&h, which, &pname) {
            return self.prop_fetch_is(top, Value::Object(inst), pname);
        }
        let nm = || Value::str(pname.as_bytes());
        if let Some(m) = self.magic(&h, cls, b"__isset", &pname) {
            let r = self.call_magic(&m, &h, cls, b"__isset", &pname, vec![nm()])?;
            if !self.truthy(&r)? {
                return Ok(Value::Null);
            }
            if let Some(v) = made_by_isset(&h, &res, &pname) {
                return Ok(deref(&v));
            }
        }
        // (No `__isset`, or inside this property's own `__isset`: `__get`.)
        match self.magic(&h, cls, b"__get", &pname) {
            Some(g) => {
                let v = self.call_magic(&g, &h, cls, b"__get", &pname, vec![nm()])?;
                self.check_magic_get(cls, &g, res.slot(), v)
            }
            None if !matches!(res, PropRes::Slot(_)) && self.lazy_slot(&h, None) => {
                lazy_fetch(self, pname, true)
            }
            None => Ok(Value::Null),
        }
    }

    /// `unset($o->name)`: remove the property reachable from the scope, else
    /// `__unset`, else an access error for an inaccessible declaration.
    pub(crate) fn prop_unset(&mut self, top: usize, o: Value, pname: PhpStr) -> Result<(), Thrown> {
        let Value::Object(h) = o else {
            return Ok(());
        };
        let cls = h.borrow().class;
        if Some(cls) == self.incomplete_class {
            return Err(self.incomplete_error(&h, "modify a property"));
        }
        if self.is_directory_class(cls) && self.class(cls).prop_visible.contains_key(&pname) {
            return Err(Thrown::error(
                "Error",
                format!(
                    "Cannot unset readonly property Directory::${}",
                    lossless(pname.as_bytes())
                ),
            ));
        }
        if let Some(f) = self.class(cls).handlers.and_then(|t| t.unset_property) {
            f(self, &h, pname.as_bytes())?;
            if self.release_pending() {
                self.dtor_check = true;
            }
        }
        let scope = self.stack[top].defining_class;
        if let Some(d) = self.prop_as_dim(&h, scope, &pname) {
            (d.unset)(self, &h, &Value::Str(pname))?;
            if self.release_pending() {
                self.dtor_check = true;
            }
            return Ok(());
        }
        let res = classes::resolve_prop(&self.classes, cls, scope, &pname);
        if let PropRes::Slot(k) = &res {
            if let Some(pe) = self.hooked_entry(cls, k) {
                if !self.unhooked_unset(pe) {
                    return Err(self.hooked_unset_err(cls, pe));
                }
            }
        } else if matches!(res, PropRes::Dynamic) {
            self.static_as_instance_notice(cls, scope, &pname, b"__unset")?;
        }
        let key = match &res {
            PropRes::Slot(k) => Some(k.clone()),
            PropRes::Dynamic => Some(pname.clone()),
            PropRes::Denied(_) => None,
        };
        let owned = self.owned_prop(&h, &pname);
        // (a declared property has its slot in any case)
        let present = (matches!(res, PropRes::Slot(_))
            || owned.is_none_or(|p| (p.in_table)(&h, pname.as_bytes())))
            && key
                .as_ref()
                .is_some_and(|k| h.borrow().props().contains_key(k));
        // zend_std_unset_property: the readonly and set visibility checks,
        // unless an unset (not uninitialized) slot defers to `__unset`.
        if let PropRes::Slot(k) = &res {
            let uninit = !present && self.uninit_typed(&h, k);
            if present || uninit || self.magic(&h, cls, b"__unset", &pname).is_none() {
                let called = self.stack[top].called_class;
                self.check_readonly_write(&h, k, present, scope, called, "unset")?;
            }
        }
        if !present {
            if let PropRes::Slot(k) = &res {
                if self.lazy_slot(&h, Some(k)) {
                    let inst = self.lazy_init(&h)?;
                    return self.prop_unset(top, Value::Object(inst), pname);
                }
            }
            if matches!(res, PropRes::Dynamic) {
                if let Some(inst) = self.proxy_guarded(&h, b"__unset", &pname) {
                    return self.prop_unset(top, Value::Object(inst), pname);
                }
            }
        }
        let was_uninit = matches!(&res, PropRes::Slot(k) if self.uninit_typed(&h, k));
        if present {
            let key = key.unwrap();
            self.consume_reinit(&h, &key);
            let old = h.borrow_mut().remove_prop(&key);
            if let Some(old) = &old {
                self.note_drop(old);
                rhp_values::gc::possible_root(old);
            }
            drop(old);
            self.mark_typed_unset(&h, &key);
            if let Some(p) = owned {
                (p.refresh)(&h, pname.as_bytes());
            }
        } else if was_uninit {
            // Reset IS_PROP_UNINIT, bypassing __unset().
            self.mark_typed_unset(&h, key.as_ref().unwrap());
        } else if let Some(m) = self.magic(&h, cls, b"__unset", &pname) {
            let nm = Value::str(pname.as_bytes());
            self.call_magic(&m, &h, cls, b"__unset", &pname, vec![nm])?;
        } else if matches!(res, PropRes::Dynamic) && self.lazy_slot(&h, None) {
            let inst = self.lazy_init(&h)?;
            let guarded = self.lookup_method(cls, b"__unset").is_some();
            let n = pname.clone();
            return self.with_guard(&inst, guarded, b"__unset", &n, |vm| {
                vm.prop_unset(top, Value::Object(inst.clone()), pname)
            });
        } else if let PropRes::Denied(vis) = res {
            return Err(classes::prop_access_err(
                &self.classes,
                cls,
                pname.as_bytes(),
                vis,
            ));
        }
        Ok(())
    }

    /// zend_get_property_offset meeting a static property reached as
    /// `$o->name`: "Accessing static property C::$p as non static" (then a
    /// dynamic property is used), unless the class has the magic accessor
    /// `magic` (php's `silent`).
    pub(crate) fn static_as_instance_notice(
        &mut self,
        cls: ClassId,
        scope: Option<ClassId>,
        pname: &PhpStr,
        magic: &'static [u8],
    ) -> Result<(), Thrown> {
        if self.classes[cls as usize].static_props.is_empty()
            || !matches!(
                classes::static_as_instance(&self.classes, cls, scope, pname),
                Some(None)
            )
            || self.lookup_method(cls, magic).is_some()
        {
            return Ok(());
        }
        let msg = format!(
            "Accessing static property {}::${} as non static",
            lossless(self.class(cls).name.as_bytes()),
            lossless(pname.as_bytes())
        );
        self.diag(builtins::E_NOTICE, &msg)
    }

    /// Is the declared slot `key` of `h` an uninitialized typed property
    /// that was never `unset()` (php's IS_PROP_UNINIT)? Such a slot never
    /// routes through the magic accessors: writes go to the slot, reads are
    /// the "must not be accessed before initialization" Error.
    pub(crate) fn uninit_typed(&self, h: &ObjectHandle, key: &PhpStr) -> bool {
        let b = h.borrow();
        if b.props().contains_key(key) {
            return false;
        }
        let typed = self
            .classes
            .get(b.class as usize)
            .and_then(|e| e.props.get(key))
            .is_some_and(|pe| pe.ty.is_some() && !pe.unset_slot);
        typed
            && !self
                .unset_typed_props
                .get(&b.id)
                .is_some_and(|ks| ks.contains(key))
    }

    /// `unset()` of the declared typed slot `key`: from now on an absent
    /// slot defers to the magic accessors.
    pub(crate) fn mark_typed_unset(&mut self, h: &ObjectHandle, key: &PhpStr) {
        let b = h.borrow();
        let typed = self
            .classes
            .get(b.class as usize)
            .and_then(|e| e.props.get(key))
            .is_some_and(|pe| pe.ty.is_some());
        if typed {
            let ks = self.unset_typed_props.entry(b.id).or_default();
            if !ks.contains(key) {
                ks.push(key.clone());
            }
        }
    }

    /// The magic property accessor `which` (`__get`/`__set`/`__isset`/
    /// `__unset`) for `name` on `h`, unless that same accessor is already
    /// running for that property on that object (php's property guards: inside
    /// `__get('x')`, `$this->x` is a plain property access).
    pub(crate) fn magic(
        &self,
        h: &ObjectHandle,
        cls: ClassId,
        which: &'static [u8],
        name: &PhpStr,
    ) -> Option<classes::ResolvedMethod> {
        let id = h.borrow().id;
        if self.prop_guards.contains(&(id, which, name.clone())) {
            return None;
        }
        let m = self.lookup_method(cls, which)?;
        if !m.proto.is_internal()
            && self
                .class(cls)
                .handlers
                .is_some_and(|t| t.accessors_are_handlers)
        {
            return self.handler_accessor(cls, which);
        }
        Some(m)
    }

    /// The accessor of `cls`'s nearest built-in ancestor.
    #[cold]
    fn handler_accessor(&self, cls: ClassId, which: &[u8]) -> Option<classes::ResolvedMethod> {
        let mut c = cls;
        while !self.is_internal_class(c) {
            c = self.class(c).parent?;
        }
        self.lookup_method(c, which)
    }

    /// Run a magic accessor with its property guard held.
    fn call_magic(
        &mut self,
        m: &classes::ResolvedMethod,
        h: &ObjectHandle,
        cls: ClassId,
        which: &'static [u8],
        name: &PhpStr,
        args: Vec<Value>,
    ) -> Result<Value, Thrown> {
        let guard = (h.borrow().id, which, name.clone());
        self.prop_guards.insert(guard.clone());
        // The accessor may use the lvalue cursor of the write it serves.
        let r = self.with_saved_cursor(|vm| vm.call_sync(m, Some(h.clone()), cls, args));
        self.prop_guards.remove(&guard);
        r
    }

    /// `f` (a property or element fetch) with `mode` for the accessor it
    /// may call: the first synchronous call `f` makes takes it
    /// ([`Self::run_proto_sync`]).
    pub(crate) fn fetching_as<T>(
        &mut self,
        mode: builtins::MagicFetch,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.pending_magic_fetch = mode;
        let r = f(self);
        self.pending_magic_fetch = Default::default();
        r
    }

    /// php's static-property visibility check: a non-public static is reachable
    /// only from its declaring class (private) / a related class (protected);
    /// the error names the class the access was spelled against.
    pub(crate) fn check_static_prop_access(
        &self,
        top: usize,
        cls: ClassId,
        pname: &[u8],
    ) -> Result<(), Thrown> {
        if let Some(sp) = self.class(cls).static_props.get(pname) {
            if !self.static_prop_accessible(self.stack[top].defining_class, sp) {
                return Err(classes::prop_access_err(
                    &self.classes,
                    cls,
                    pname,
                    Deny::Vis(sp.visibility),
                ));
            }
        } else {
            // zend_std_get_static_property_with_info: an instance property
            // of that name the scope may not see is a visibility error
            // before it is an undeclared static one.
            let name = PhpStr::from_bytes(pname);
            let scope = self.stack[top].defining_class;
            let deny = match classes::resolve_prop(&self.classes, cls, scope, &name) {
                classes::PropRes::Denied(deny) => Some(deny),
                // A parent's private property is in the class's
                // properties_info too.
                classes::PropRes::Dynamic => self
                    .class(cls)
                    .props
                    .values()
                    .any(|pe| {
                        pe.name == name
                            && pe.visibility == rhp_values::Visibility::Private
                            && Some(pe.declaring_class) != scope
                    })
                    .then_some(Deny::Vis(rhp_values::Visibility::Private)),
                classes::PropRes::Slot(_) => None,
            };
            if let Some(deny) = deny {
                return Err(classes::prop_access_err(&self.classes, cls, pname, deny));
            }
        }
        Ok(())
    }

    /// Write `val` to property `pname` of `o` (visibility-checked, `__set` fallback).
    pub(crate) fn prop_store(
        &mut self,
        top: usize,
        o: Value,
        pname: PhpStr,
        val: Value,
    ) -> Result<(), Thrown> {
        let scope = self.stack[top].defining_class;
        let called = self.stack[top].called_class;
        let strict = self.stack[top].proto.strict_types;
        self.prop_store_as(top, o, pname, val, scope, called, strict)
    }

    /// [`Vm::prop_store`] from an explicit scope (php's `EG(fake_scope)`,
    /// as `ReflectionProperty::setValue` writes).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prop_store_as(
        &mut self,
        top: usize,
        o: Value,
        pname: PhpStr,
        val: Value,
        scope: Option<ClassId>,
        called: Option<ClassId>,
        strict: bool,
    ) -> Result<(), Thrown> {
        // Only the write `StoreProp` itself asked for reports its value.
        let want_result = std::mem::take(&mut self.want_typed_result);
        if let Value::Object(h) = o {
            let cls = h.borrow().class;
            if Some(cls) == self.incomplete_class {
                return Err(self.incomplete_error(&h, "modify a property"));
            }
            if let Some(d) = self.prop_as_dim(&h, scope, &pname) {
                return (d.write)(self, &h, Some(&Value::Str(pname)), val);
            }
            // Directory: readonly properties (which its own scope, as
            // ReflectionProperty or PDO's FETCH_CLASS uses, may still
            // initialize), no dynamic properties.
            if self.is_directory_class(cls)
                && !(scope == Some(cls) && self.class(cls).prop_visible.contains_key(&pname))
            {
                let declared = self.class(cls).prop_visible.contains_key(&pname);
                let p = lossless(pname.as_bytes());
                return Err(Thrown::error(
                    "Error",
                    if declared {
                        format!("Cannot modify readonly property Directory::${p}")
                    } else {
                        format!("Cannot create dynamic property Directory::${p}")
                    },
                ));
            }
            // (The class's own C code writes past the handler.)
            if let Some(f) = self.class(cls).handlers.and_then(|t| t.write_property) {
                if !self.is_internal_frame(top) {
                    f(self, &h, pname.as_bytes())?;
                }
            }
            let owned = self.owned_prop(&h, &pname);
            let val = match owned {
                Some(p) => match (p.write)(self, &h, pname.as_bytes(), val)? {
                    Some(v) => v,
                    None => return Ok(()),
                },
                None => val,
            };
            let (res, at) = classes::resolve_prop_at(&self.classes, cls, scope, &pname);
            let absent = matches!(res, PropRes::Dynamic)
                && owned.is_some_and(|p| !(p.in_table)(&h, pname.as_bytes()));
            let val = match &res {
                PropRes::Slot(k) if self.classes[cls as usize].hooked => {
                    match self.hooked_store(&h, cls, k, scope, called, val)? {
                        Some(v) => v,
                        None => return Ok(()),
                    }
                }
                _ => val,
            };
            let is_dyn = matches!(res, PropRes::Dynamic);
            if is_dyn {
                self.static_as_instance_notice(cls, scope, &pname, b"__set")?;
            }
            let (key, denied) = match res {
                PropRes::Slot(k) => (k, None),
                PropRes::Dynamic => (pname.clone(), None),
                PropRes::Denied(vis) => (pname.clone(), Some(vis)),
            };
            let present =
                denied.is_none() && !absent && h.borrow().props().get_at(at, &key).is_some();
            if !present && denied.is_none() {
                // A lazy slot (bypassing __set()) or an undefined property
                // with no unguarded __set() initializes the object, and the
                // write goes to the instance (forward_write_to_lazy_object).
                let slot = if is_dyn { None } else { Some(&key) };
                if self.lazy_slot(&h, slot) {
                    if is_dyn {
                        if let Some(inst) = self.proxy_guarded(&h, b"__set", &pname) {
                            return self.prop_store_as(
                                top,
                                Value::Object(inst),
                                pname,
                                val,
                                scope,
                                called,
                                strict,
                            );
                        }
                    }
                    // A readonly or private(set) slot refuses the write
                    // before the object is initialized.
                    if !is_dyn {
                        self.check_readonly_write(&h, &key, false, scope, called, "modify")?;
                    }
                    let has_set = self.lookup_method(cls, b"__set").is_some();
                    if !is_dyn || self.magic(&h, cls, b"__set", &pname).is_none() {
                        let inst = self.lazy_init(&h)?;
                        let n = pname.clone();
                        return self.with_guard(&inst, is_dyn && has_set, b"__set", &n, |vm| {
                            vm.prop_store_as(
                                top,
                                Value::Object(inst.clone()),
                                pname,
                                val,
                                scope,
                                called,
                                strict,
                            )
                        });
                    }
                }
            }
            // Writes to uninitialized typed properties bypass __set().
            let uninit = !present && denied.is_none() && !is_dyn && self.uninit_typed(&h, &key);
            // zend_std_write_property: an unset (not uninitialized) slot
            // with an unguarded `__set` defers to it.
            if denied.is_none()
                && !is_dyn
                && (present || uninit || self.magic(&h, cls, b"__set", &pname).is_none())
            {
                self.check_readonly_write(&h, &key, present, scope, called, "modify")?;
            }
            if !present && !uninit {
                // Inaccessible, or not currently set (dynamic / unset declared):
                // `__set` intercepts when defined.
                if let Some(setter) = self.magic(&h, cls, b"__set", &pname) {
                    let nm = Value::str(pname.as_bytes());
                    self.call_magic(&setter, &h, cls, b"__set", &pname, vec![nm, val])?;
                    return Ok(());
                }
                if let Some(vis) = denied {
                    return Err(classes::prop_access_err(
                        &self.classes,
                        cls,
                        pname.as_bytes(),
                        vis,
                    ));
                }
                if is_dyn {
                    if let Err(e) = self.check_dynamic_prop_held(top, &h, 1, &pname) {
                        if !std::mem::take(&mut self.dyn_prop_threw) {
                            return Err(e);
                        }
                        // The property is created all the same.
                        return Err(self.go_on(e, |vm| {
                            let o = Value::Object(h);
                            vm.prop_store_as(top, o, pname, val, scope, called, strict)
                        }));
                    }
                }
            }
            if is_dyn && present && self.class(cls).kind == ClassKind::Enum {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Cannot modify readonly property {}::${}",
                        lossless(self.class(cls).name.as_bytes()),
                        lossless(pname.as_bytes())
                    ),
                ));
            }
            let val = if is_dyn {
                val
            } else {
                let v = if self
                    .class(cls)
                    .props
                    .get_index(at)
                    .is_some_and(|(_, pe)| pe.ty.is_some())
                {
                    let held = Rc::strong_count(&h);
                    let v = self.verify_prop_type(cls, &key, val, strict)?;
                    // A `__toString` that released the object
                    // (zend_object_released_while_assigning_to_property_error).
                    if held > 1 && Rc::strong_count(&h) == 1 {
                        self.dtor_check = true;
                        let pe = &self.class(cls).props[&key];
                        return Err(Thrown::error(
                            "Error",
                            format!(
                                "Object was released while assigning to property {}::${}",
                                lossless(self.class(pe.declaring_class).name.as_bytes()),
                                lossless(pe.name.as_bytes())
                            ),
                        ));
                    }
                    // The assignment's value is the coerced one (`StoreProp`).
                    if want_result {
                        self.typed_write_result = Some(v.clone());
                    }
                    v
                } else {
                    val
                };
                if present {
                    self.consume_reinit(&h, &key);
                }
                v
            };
            let mut od = h.borrow_mut();
            let slot = od.props_mut().get_or_insert_null_at(at, key);
            let old = match slot {
                Value::Ref(rc) => {
                    let rc = rc.clone();
                    drop(od);
                    let (v, old) = self.assign_to_ref(&rc, val, strict)?;
                    if want_result && self.typed_refs.has(&rc) {
                        self.typed_write_result = Some(v);
                    }
                    old
                }
                other => {
                    let old = std::mem::replace(other, val);
                    drop(od);
                    old
                }
            };
            rhp_values::gc::possible_root(&old);
            drop(old);
            if let Some(p) = owned {
                (p.refresh)(&h, pname.as_bytes());
            }
            return Ok(());
        }
        if let Value::Closure(_) = o {
            return Err(closure_prop_error(pname.as_bytes()));
        }
        Err(Thrown::error(
            "Error",
            format!(
                "Attempt to assign property \"{}\" on {}",
                lossless(pname.as_bytes()),
                rhp_builtins::zval_value_name(self, &o)
            ),
        ))
    }

    /// Creating a dynamic property (zend_forbidden_dynamic_property /
    /// zend_deprecated_dynamic_property): an Error on enums and readonly
    /// classes, else deprecated unless the class (or a parent) allows it.
    pub(crate) fn check_dynamic_prop(
        &mut self,
        top: usize,
        cls: ClassId,
        pname: &PhpStr,
    ) -> Result<(), Thrown> {
        let e = self.class(cls);
        let cname = lossless(e.name.as_bytes()).into_owned();
        let p = lossless(pname.as_bytes()).into_owned();
        // Engine-internal (prelude) code manages its own objects, except
        // that a stand-in `__set` writes on behalf of the user's code, and
        // PDO's methods fill the user's fetch objects.
        let f = &self.stack[top];
        let pdo = f
            .defining_class
            .is_some_and(|c| matches!(self.class(c).name.as_bytes(), b"PDOStatement" | b"PDO"));
        let prelude = f.proto.is_internal()
            && !pdo
            && !(f.proto.name.as_bytes().eq_ignore_ascii_case(b"__set")
                && f.defining_class
                    .is_some_and(|c| is_handler_accessor(self.class(c).name.as_bytes(), b"__set")));
        // ZEND_ACC_NO_DYNAMIC_PROPERTIES: enums, readonly classes and the
        // internal `@strict-properties` classes.
        if e.kind == ClassKind::Enum || e.flags.is_readonly || (e.flags.no_dynamic && !prelude) {
            return Err(Thrown::error(
                "Error",
                format!("Cannot create dynamic property {cname}::${p}"),
            ));
        }
        // ZEND_ACC_ALLOW_DYNAMIC_PROPERTIES (inherited at link time).
        if e.flags.allow_dynamic || prelude {
            return Ok(());
        }
        let r = self.diag(
            builtins::E_DEPRECATED,
            &format!("Creation of dynamic property {cname}::${p} is deprecated"),
        );
        self.dyn_prop_threw = r.is_err();
        r
    }

    /// [`Vm::check_dynamic_prop`] for object `h`, which the caller holds
    /// `locals` times: a deprecation handler that released the object
    /// makes it php's "Cannot create dynamic property" Error
    /// (zend_deprecated_dynamic_property).
    pub(crate) fn check_dynamic_prop_held(
        &mut self,
        top: usize,
        h: &ObjectHandle,
        locals: usize,
        pname: &PhpStr,
    ) -> Result<(), Thrown> {
        // (The destructor list holds it too.)
        let id = h.borrow().id;
        let tracked = rhp_values::gc::flags(id) & rhp_values::gc::TRACKED != 0;
        let locals = locals + usize::from(tracked);
        let before = Rc::strong_count(h);
        let cls = h.borrow().class;
        self.check_dynamic_prop(top, cls, pname)?;
        if before > locals && Rc::strong_count(h) == locals {
            // (It is destructed before the Error is made.)
            if let Some(at) = self.destructibles.iter().rposition(|o| Rc::ptr_eq(o, h)) {
                self.destructibles.remove(at);
                self.call_destructor(h.clone())?;
            }
            let cname = lossless(self.class(cls).name.as_bytes()).into_owned();
            return Err(Thrown::error(
                "Error",
                format!(
                    "Cannot create dynamic property {cname}::${}",
                    lossless(pname.as_bytes())
                ),
            ));
        }
        Ok(())
    }

    /// incomplete_class.c's message for object `h`: what the script tried,
    /// and the class name the object remembers.
    fn incomplete_msg(&self, h: &ObjectHandle, what: &str) -> String {
        let name = match h
            .borrow()
            .props()
            .get(&PhpStr::from("__PHP_Incomplete_Class_Name"))
        {
            Some(Value::Str(s)) => lossless(s.as_bytes()).into_owned(),
            _ => "unknown".to_string(),
        };
        format!(
            "The script tried to {what} on an incomplete object. Please ensure that the class definition \"{name}\" of the object you are trying to operate on was loaded _before_ unserialize() gets called or provide an autoloader to load the class definition"
        )
    }

    /// throw_incomplete_class_error.
    pub(crate) fn incomplete_error(&self, h: &ObjectHandle, what: &str) -> Thrown {
        Thrown::error("Error", self.incomplete_msg(h, what))
    }

    /// incomplete_class_message: reads and isset() warn.
    pub(crate) fn incomplete_warning(&mut self, h: &ObjectHandle) -> Result<(), Thrown> {
        let msg = self.incomplete_msg(h, "access a property");
        builtins::Host::docref_diagnostic(self, builtins::E_WARNING, &rhp_values::text::bytes(&msg))
    }

    /// The internal `Directory` class (readonly props, not dynamic, not
    /// cloneable, only created by `dir()`). User code cannot declare a class
    /// of that name, so the name identifies it.
    pub(crate) fn is_directory_class(&self, cls: ClassId) -> bool {
        let n = self.class(cls).name.as_bytes();
        n.len() == 9 && n.eq_ignore_ascii_case(b"Directory")
    }

    /// Objects of this class have no `clone_obj` handler ("Trying to clone
    /// an uncloneable object"): enums, and the classes whose handlers say so.
    pub(crate) fn uncloneable_class(&self, cls: ClassId) -> bool {
        self.class(cls).flags.not_cloneable
    }

    /// The storage key of property `name` on `obj` as its class sees it,
    /// ignoring visibility: the most-derived declaration (a private one is
    /// stored mangled, `"\0Class\0name"`), else the plain (dynamic) name.
    /// Engine-internal accesses such as Exception's private `trace` /
    /// `previous` go through this.
    pub(crate) fn declared_prop_key(&self, obj: &ObjectHandle, name: &[u8]) -> rhp_values::PhpStr {
        let name = rhp_values::PhpStr::from_bytes(name);
        let cls = obj.borrow().class;
        self.class(cls)
            .prop_visible
            .get(&name)
            .cloned()
            .unwrap_or(name)
    }

    /// `(array) $object`: every property, keyed with php's visibility mangling —
    /// public `name`, protected `"\0*\0name"`, private `"\0Class\0name"`.
    pub(crate) fn object_to_array_mangled(&self, h: &ObjectHandle) -> Value {
        self.prop_table_copy(h, false)
    }

    /// `(array)$obj` (zend_proptable_to_symtable): the mangled properties,
    /// keeping references other slots share.
    pub(crate) fn object_cast_array(&self, h: &ObjectHandle) -> Value {
        self.prop_table_copy(h, true)
    }

    fn prop_table_copy(&self, h: &ObjectHandle, keep_refs: bool) -> Value {
        let b = h.borrow();
        let cls = b.class;
        let mut a = PhpArray::new();
        let entry = self.class(cls);
        for (key, val) in b.props() {
            if self.internal_slot(cls, key) {
                continue;
            }
            let key = classes::mangled_prop_key(entry, key);
            let v = if keep_refs {
                rhp_values::ops::copy_elem(val)
            } else {
                deref(val)
            };
            a.insert(ArrayKey::from_php_str(&key), v);
        }
        Value::Array(a)
    }

    /// Whether class `c` is a built-in class implemented in the PHP prelude.
    pub(crate) fn is_prelude_class(&self, c: ClassId) -> bool {
        // Built-in classes come first; a prelude class declares methods
        // compiled from the prelude.
        (c as usize) < self.internal_classes
            && self
                .class(c)
                .methods
                .values()
                .any(|m| m.defining_class == c && m.proto.is_internal())
    }

    /// Reading the absent (uninitialized) slot `key` of a typed property:
    /// php's "must not be accessed before initialization" Error.
    pub(crate) fn typed_slot(&self, cls: ClassId, key: &PhpStr) -> Option<Thrown> {
        let pe = self.classes.get(cls as usize)?.props.get(key)?;
        pe.ty.as_ref()?;
        Some(Thrown::error(
            "Error",
            format!(
                "Typed property {}::${} must not be accessed before initialization",
                lossless(self.class(pe.declaring_class).name.as_bytes()),
                lossless(pe.name.as_bytes())
            ),
        ))
    }

    /// zend_verify_property_type for an assignment of `val` to the declared
    /// slot `key` of class `cls`: coercive (or strict) scalar conversion, the
    /// `__toString` step, else "Cannot assign T to property C::$p of type X".
    pub(crate) fn verify_prop_type(
        &mut self,
        cls: ClassId,
        key: &PhpStr,
        val: Value,
        strict: bool,
    ) -> Result<Value, Thrown> {
        let Some(pe) = self
            .classes
            .get(cls as usize)
            .and_then(|e| e.props.get(key))
        else {
            return Ok(val);
        };
        let Some(ty) = pe.ty.clone() else {
            return Ok(val);
        };
        let decl = pe.declaring_class;
        let name = pe.name.clone();
        self.verify_type_for_prop(&ty, decl, cls, name.as_bytes(), val, strict)
    }

    /// [`Vm::verify_prop_type`] for property `name` declared by `decl` with
    /// type `ty`, seen on class `cls` (static properties too).
    pub(crate) fn verify_type_for_prop(
        &mut self,
        ty: &Rc<rhp_bytecode::TypeHint>,
        decl: ClassId,
        cls: ClassId,
        name: &[u8],
        val: Value,
        strict: bool,
    ) -> Result<Value, Thrown> {
        let val = self.coerce_stringable(val, ty, strict, Some(decl))?;
        match self.check_one(&val, ty, strict, Some(decl)) {
            Ok(None) => Ok(val),
            Ok(Some(c)) => {
                self.coercion_diag(&val, &c)?;
                Ok(c)
            }
            // zend_verify_property_type_error: not over a pending exception.
            Err(()) if self.hold_throw && self.pending_throw.is_some() => {
                Err(self.pending_throw.take().expect("checked"))
            }
            Err(()) => Err(Thrown::type_error(format!(
                "Cannot assign {} to property {}::${} of type {}",
                rhp_builtins::zval_value_name(self, &deref(&val)),
                lossless(self.class(decl).name.as_bytes()),
                lossless(name),
                self.prop_type_string(ty, decl, Some(cls))
            ))),
        }
    }

    /// The value `r` that `getter` (`__get`) returned for a property,
    /// checked against the type of the unset slot it stands for, if any.
    fn check_magic_get(
        &mut self,
        cls: ClassId,
        getter: &classes::ResolvedMethod,
        slot: Option<&PhpStr>,
        r: Value,
    ) -> Result<Value, Thrown> {
        let typed = |k: &&PhpStr| {
            let pe = self.class(cls).props.get(*k);
            pe.is_some_and(|pe| pe.ty.is_some())
        };
        match slot.filter(typed) {
            Some(k) if !getter.proto.is_internal() => {
                self.verify_magic_get(cls, k, r, getter.proto.strict_types)
            }
            _ => Ok(r),
        }
    }

    /// zend_verify_prop_assignable_by_ref_ex in the MAGIC_GET context: what
    /// `__get` returned for the unset typed slot `key`, coerced to its type.
    fn verify_magic_get(
        &mut self,
        cls: ClassId,
        key: &PhpStr,
        r: Value,
        strict: bool,
    ) -> Result<Value, Thrown> {
        let pe = &self.class(cls).props[key];
        let ty = pe.ty.clone().expect("typed");
        let decl = pe.declaring_class;
        let name = pe.name.clone();
        let (cell, val) = match &r {
            Value::Ref(rc) => (Some(rc.clone()), rc.borrow().clone()),
            v => (None, v.clone()),
        };
        let val = self.coerce_stringable(val, &ty, strict, Some(decl))?;
        let val = match self.check_one(&val, &ty, strict, Some(decl)) {
            Ok(None) => val,
            Ok(Some(c)) => {
                self.coercion_diag(&val, &c)?;
                c
            }
            Err(()) => {
                let dn = lossless(self.class(decl).name.as_bytes()).into_owned();
                return Err(Thrown::type_error(format!(
                    "Value of type {} returned from {dn}::__get() must be compatible with unset property {dn}::${} of type {}",
                    rhp_builtins::zval_type_name(self, &val),
                    lossless(name.as_bytes()),
                    self.prop_type_string(&ty, decl, Some(cls))
                )));
            }
        };
        Ok(match cell {
            Some(rc) => {
                *rc.borrow_mut() = val;
                Value::Ref(rc)
            }
            None => val,
        })
    }

    /// `++`/`--` turned the int in a plain typed property leaf into a
    /// float: unless the type takes floats, php's zend_throw_incdec_prop_error.
    pub(crate) fn incdec_typed_overflow(
        &mut self,
        top: usize,
        steps: &[crate::lvalue::CursorStep],
        delta: i8,
    ) -> Result<(), Thrown> {
        let (ty, decl, cls, name) = if steps.is_empty() {
            let Some(crate::lvalue::StaticInfo {
                cls,
                name,
                decl,
                ty: Some(ty),
                ..
            }) = self.cursor_static_prop()
            else {
                return Ok(());
            };
            (ty, decl, cls, name)
        } else {
            if !matches!(
                self.cursor_magic_split(top, steps),
                crate::lvalue::MagicSplit::Plain
            ) {
                return Ok(());
            }
            let Some((cls, key)) = self.cursor_leaf_typed(top, steps) else {
                return Ok(());
            };
            let pe = &self.class(cls).props[&key];
            (
                pe.ty.clone().expect("typed leaf"),
                pe.declaring_class,
                cls,
                pe.name.clone(),
            )
        };
        if ty.kinds.iter().any(|k| {
            matches!(
                k,
                rhp_bytecode::TypeKind::Float | rhp_bytecode::TypeKind::Mixed
            )
        }) {
            return Ok(());
        }
        let (what, end) = if delta > 0 {
            ("increment", "maximal")
        } else {
            ("decrement", "minimal")
        };
        Err(Thrown::type_error(format!(
            "Cannot {what} property {}::${} of type {} past its {end} value",
            lossless(self.class(decl).name.as_bytes()),
            lossless(name.as_bytes()),
            self.prop_type_string(&ty, decl, Some(cls))
        )))
    }

    /// php's readonly and asymmetric visibility checks on writing (`op`:
    /// "modify" / "unset") the declared slot `key` (`present`: initialized):
    /// "Cannot modify readonly property" for an initialized one (outside
    /// the `__clone` window), then the set visibility (a public readonly
    /// property is protected(set)), named after the called scope.
    pub(crate) fn check_readonly_write(
        &mut self,
        obj: &ObjectHandle,
        key: &PhpStr,
        present: bool,
        scope: Option<ClassId>,
        called: Option<ClassId>,
        op: &str,
    ) -> Result<(), Thrown> {
        let cls = obj.borrow().class;
        let Some(pe) = self
            .classes
            .get(cls as usize)
            .and_then(|e| e.props.get(key))
        else {
            return Ok(());
        };
        if !pe.readonly && pe.set_visibility.is_none() {
            return Ok(());
        }
        if pe.readonly && present && !self.reinitable(obj, key) && !clone_with_reinit(obj, key) {
            let what = if op == "unset" { "unset" } else { "modify" };
            return Err(Thrown::error(
                "Error",
                format!(
                    "Cannot {what} readonly property {}::${}",
                    lossless(self.class(pe.declaring_class).name.as_bytes()),
                    lossless(pe.name.as_bytes())
                ),
            ));
        }
        // Initializing it during clone-with uses up its reinitialization.
        if pe.readonly && !present {
            clone_with_consume(obj, key);
        }
        if let Err(e) = classes::set_access_ok(&self.classes, cls, scope, key) {
            return Err(classes::set_access_err(&self.classes, called, op, e));
        }
        Ok(())
    }

    /// The readonly slot `key` of `obj` may be modified once more: `obj`
    /// is a fresh clone whose `__clone` is running, or unserialize() runs
    /// its `__unserialize` (IS_PROP_REINITABLE).
    fn reinitable(&self, obj: &ObjectHandle, key: &PhpStr) -> bool {
        if self.readonly_reinit.is_empty() {
            return false;
        }
        let oid = obj.borrow().id;
        let Some((depth, keys)) = self.readonly_reinit.get(&oid) else {
            return false;
        };
        let alive = self.stack.get(*depth).is_some_and(|f| {
            let name = f.proto.name.as_bytes();
            (name.eq_ignore_ascii_case(b"__clone") || name.eq_ignore_ascii_case(b"__unserialize"))
                && f.proto.this_cv.is_some_and(|cv| {
                    matches!(f.regs.get(cv as usize), Some(Value::Object(o)) if Rc::ptr_eq(o, obj))
                })
        });
        alive && keys.contains(key)
    }

    /// A write or unset used up the `__clone` window of slot `key`.
    pub(crate) fn consume_reinit(&mut self, obj: &ObjectHandle, key: &PhpStr) {
        if self.readonly_reinit.is_empty() {
            return;
        }
        let oid = obj.borrow().id;
        if let Some((_, keys)) = self.readonly_reinit.get_mut(&oid) {
            keys.retain(|k| k != key);
        }
    }

    /// The frame at stack index `depth` returned: close the `__clone`
    /// windows it held, so a later direct `__clone()` call at the same
    /// depth gets none.
    pub(crate) fn close_reinit(&mut self, depth: usize) {
        self.readonly_reinit.retain(|_, (d, _)| *d < depth);
    }

    /// Open the `__clone` window of the clone `obj` (or the `__unserialize`
    /// one of an object unserialize() makes), whose `__clone` frame is about to be pushed at stack index `depth`: each initialized
    /// readonly property may be modified once.
    pub(crate) fn open_reinit(&mut self, obj: &ObjectHandle, depth: usize) {
        let b = obj.borrow();
        let e = self.class(b.class);
        let keys: Vec<PhpStr> = e
            .props
            .iter()
            .filter(|(k, pe)| pe.readonly && b.props().contains_key(k))
            .map(|(k, _)| k.clone())
            .collect();
        if !keys.is_empty() {
            let id = b.id;
            drop(b);
            // Windows whose frame returned are closed.
            self.readonly_reinit.retain(|_, (d, _)| *d < depth);
            self.readonly_reinit.insert(id, (depth, keys));
        }
    }

    /// A prelude class's `__`-prefixed state slot (see
    /// [`builtins::Host::is_internal_slot`]): declared by a prelude class,
    /// so a user subclass's own `$__x` stays visible.
    pub(crate) fn internal_slot(&self, class: ClassId, key: &PhpStr) -> bool {
        let Some(pe) = self
            .classes
            .get(class as usize)
            .and_then(|e| e.props.get(key))
        else {
            return false;
        };
        crate::calls::is_engine_slot_name(pe.name.as_bytes())
            && self.is_prelude_class(pe.declaring_class)
    }

    /// `CloneObj` (ZEND_CLONE): `clone` the value in `src` into `dst`, then
    /// push `__clone`.
    pub(crate) fn exec_clone(&mut self, top: usize, dst: Reg, src: Reg) -> Result<(), Thrown> {
        let v = self.reg_r(top, src)?;
        if let Value::Closure(cd) = &v {
            let copy = clone_closure(cd);
            self.reg_set(top, dst, copy);
            return Ok(());
        }
        let scope = self.stack[top].defining_class;
        let (h, clone_m) = self.clone_checks(&v, scope)?;
        let new_obj = if h.borrow().is_lazy() {
            let new_obj = self.lazy_clone(&h)?;
            if new_obj.borrow().is_lazy() {
                self.reg_set(top, dst, Value::Object(new_obj));
                return Ok(());
            }
            new_obj
        } else {
            self.clone_members(&h)?
        };
        self.reg_set(top, dst, Value::Object(new_obj.clone()));
        if let Some(m) = clone_m {
            let cls = new_obj.borrow().class;
            self.open_reinit(&new_obj, self.stack.len());
            self.enter_method(top, &m, Some(new_obj), cls, Reg::MAX, src, 0)?;
        }
        Ok(())
    }

    /// ZEND_CLONE's and clone()'s checks on the object: its type, an
    /// uncloneable class, `__clone`'s visibility from `scope`. Gives the
    /// object and its `__clone`.
    fn clone_checks(
        &mut self,
        v: &Value,
        scope: Option<ClassId>,
    ) -> Result<(ObjectHandle, Option<classes::ResolvedMethod>), Thrown> {
        let Value::Object(h) = v else {
            return Err(Thrown::type_error(format!(
                "clone(): Argument #1 ($object) must be of type object, {} given",
                builtins::zval_type_name(self, v)
            )));
        };
        let cls = h.borrow().class;
        if self.uncloneable_class(cls) {
            return Err(self.uncloneable_error(cls));
        }
        let m = self.lookup_method(cls, b"__clone");
        if let Some(m) = &m {
            if !self.method_accessible(m, scope) {
                return Err(self.bad_method_call(m, b"__clone", scope));
            }
        }
        Ok((h.clone(), m))
    }

    /// ZEND_FUNCTION(clone): `clone($object, $withProperties)` called as a
    /// function. `__clone` runs first, then each of `with` is written to
    /// the copy from the calling scope (zend_objects_clone_obj_with).
    pub(crate) fn clone_with(&mut self, v: &Value, with: &PhpArray) -> Result<Value, Thrown> {
        let top = self.stack.len() - 1;
        let scope = self.stack.get(top).and_then(|f| f.defining_class);
        let copy = if let Value::Closure(cd) = v {
            clone_closure(cd)
        } else {
            let (h, clone_m) = self.clone_checks(v, scope)?;
            let new_obj = if h.borrow().is_lazy() {
                self.lazy_clone(&h)?
            } else {
                self.clone_members(&h)?
            };
            if let Some(m) = clone_m {
                if !new_obj.borrow().is_lazy() {
                    let cls = new_obj.borrow().class;
                    self.open_reinit(&new_obj, self.stack.len());
                    self.call_sync(&m, Some(new_obj.clone()), cls, Vec::new())?;
                }
            }
            Value::Object(new_obj)
        };
        if with.is_empty() {
            return Ok(copy);
        }
        let called = self.stack.get(top).and_then(|f| f.called_class);
        let strict = self.stack.get(top).is_some_and(|f| f.proto.strict_types);
        let oid = match &copy {
            Value::Object(h) => Some(h.borrow().id),
            _ => None,
        };
        let saved = CLONE_WITH.replace(oid.map(|o| (o, Vec::new())));
        let mut r = Ok(());
        for (k, val) in with.iter() {
            let val = match val {
                Value::Ref(rc) if Rc::strong_count(rc) == 1 => rc.borrow().clone(),
                Value::Ref(_) => {
                    r = Err(Thrown::error(
                        "Error",
                        "Cannot assign by reference when cloning with updated properties",
                    ));
                    break;
                }
                v => v.clone(),
            };
            let name = match k {
                ArrayKey::Str(s) => s.clone(),
                ArrayKey::Int(n) => PhpStr::from_bytes(n.to_string().into_bytes()),
            };
            r = self.prop_store_as(top, copy.clone(), name, val, scope, called, strict);
            if r.is_err() {
                break;
            }
        }
        CLONE_WITH.set(saved);
        // (The exception is created while the copy still exists.)
        match r {
            Ok(()) => Ok(copy),
            Err(e) => Err(self.materialize(e, None)),
        }
    }

    /// "Trying to clone an uncloneable object of class C".
    fn uncloneable_error(&self, cls: ClassId) -> Thrown {
        Thrown::error(
            "Error",
            format!(
                "Trying to clone an uncloneable object of class {}",
                lossless(self.class(cls).name.as_bytes())
            ),
        )
    }

    /// zend_objects_clone_obj without `__clone`: a new object with copies
    /// of `h`'s properties.
    pub(crate) fn clone_members(&mut self, h: &ObjectHandle) -> Result<ObjectHandle, Thrown> {
        // php's zval_add_ref: a reference only this object holds is
        // copied as a plain value, so the clone gets its own slot.
        // Holders other than the object and our copy that are
        // compiler temporaries (a dead `&` result, a by-ref
        // argument already passed) are not PHP references.
        let (cls, props) = {
            let od = h.borrow();
            let mut props = od.props().clone();
            for (_, v) in props.iter_mut() {
                if let Value::Ref(rc) = v {
                    if Rc::strong_count(rc) == 2 + self.temp_ref_holders(rc) {
                        let inner = rc.borrow().clone();
                        *v = inner;
                    }
                }
            }
            (od.class, props)
        };
        if self.uncloneable_class(cls) {
            return Err(self.uncloneable_error(cls));
        }
        let id = self.alloc_object_id();
        // The clone keeps the property slots' unset flags.
        if let Some(ks) = self.unset_typed_props.get(&h.borrow().id).cloned() {
            self.unset_typed_props.insert(id, ks);
        }
        let new_obj: ObjectHandle = Rc::new(RefCell::new(ObjectData::new(cls, id, props)));
        self.track_destructible(&new_obj);
        // zend_objects_clone_members: a reference the clone shares gets its
        // typed property as a source too.
        if !self.typed_refs.is_empty() {
            let refs: Vec<_> = new_obj
                .borrow()
                .props()
                .iter()
                .filter_map(|(k, v)| match v {
                    Value::Ref(rc) if self.typed_refs.has(rc) => Some((k.clone(), rc.clone())),
                    _ => None,
                })
                .collect();
            for (k, rc) in refs {
                self.add_prop_ref_source(&rc, &new_obj, &k);
            }
        }
        if let Some(rhp_builtins::zend::object_handlers::CloneObj::Custom(f)) =
            self.class(cls).handlers.map(|t| t.clone_obj)
        {
            // (the copy lives until the error object exists: their ids)
            f(self, h, &new_obj).map_err(|t| self.materialize(t, None))?;
        }
        Ok(new_obj)
    }
}

/// A cloned closure is a new Closure object.
fn clone_closure(cd: &rhp_values::ClosureData) -> Value {
    Value::Closure(Rc::new(rhp_values::ClosureData {
        fnidx: cd.fnidx,
        captures: cd.captures.iter().map(Value::copy_slot).collect(),
        bound_this: cd.bound_this.clone(),
        bound_class: cd.bound_class,
        bound_static: cd.bound_static,
        wrapped: cd.wrapped.clone(),
        id: rhp_values::alloc_object_id(),
        statics: cd.statics_copy(),
        weakly_referenced: Default::default(),
        gc_buffered: Default::default(),
    }))
}

/// clone-with unlocks each readonly property of the copy once more
/// (zend_objects_clone_obj_with sets IS_PROP_REINITABLE); a write uses it.
fn clone_with_reinit(obj: &ObjectHandle, key: &PhpStr) -> bool {
    let oid = obj.borrow().id;
    CLONE_WITH.with_borrow_mut(|cw| match cw {
        Some((o, done)) if *o == oid && !done.contains(key) => {
            done.push(key.clone());
            true
        }
        _ => false,
    })
}

/// Initializing a readonly slot during clone-with uses up its unlock.
fn clone_with_consume(obj: &ObjectHandle, key: &PhpStr) {
    let oid = obj.borrow().id;
    CLONE_WITH.with_borrow_mut(|cw| {
        if let Some((_, done)) = cw.as_mut().filter(|(o, _)| *o == oid) {
            done.push(key.clone());
        }
    });
}

/// A Closure has no properties: writing one fails as a forbidden dynamic
/// property.
pub(crate) fn closure_prop_error(name: &[u8]) -> Thrown {
    Thrown::error(
        "Error",
        format!(
            "Cannot create dynamic property Closure::${}",
            lossless(name)
        ),
    )
}
