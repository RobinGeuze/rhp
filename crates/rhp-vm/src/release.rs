//! Which destructors a release makes due.
//!
//! php runs an object's destructor when its last reference goes. rhp's
//! objects are `Rc`s, and `Vm::destructibles` holds one more reference to
//! each object with a destructor: such an object is released when only the
//! list's reference is left. Nothing tells the VM when that happens, so
//! whoever drops a value the program held looks at it first
//! ([`Vm::note_drop`]): the walk below follows what the drop frees, in php's
//! order, and puts off the objects it leaves to the list
//! (`rhp_values::handles::put_off`). The dispatch loop destructs those before
//! the next instruction ([`Vm::collect_due`]), each with what it held before
//! the next one ([`Vm::run_steps`]). The handles of the objects freed around
//! them go back between them, as php frees an object after what it held.
//!
//! Where the dropped values are not at hand (a builtin that changes an
//! array in place) or the walk can't see into one (native
//! state, a generator), `Vm::dtor_check` asks for a scan of the whole list
//! instead. A debug build checks the walk: see [`Vm::debug_check_released`].

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use rhp_builtins::zend::object_handlers::FreeOrder;
use rhp_bytecode::Reg;
use rhp_values::handles::{self, Due};
use rhp_values::{
    gc, ArrayKey, ClassId, ClosureHandle, ObjectData, ObjectHandle, PhpStr, Thrown, Value,
};
use smallvec::SmallVec;

use crate::{Frame, Vm};

/// What releases have made due since the last check.
#[derive(Default)]
pub(crate) struct Pending {
    /// Set when something was put off, and with `scan`: the dispatch loop
    /// tests this alone.
    pub(crate) any: bool,
    /// What [`Vm::run_steps`] has still to do, the next last. (Never given
    /// back before the engine goes, and no request memory.)
    steps: Vec<Step>,
    /// The objects of [`Due::Later`] (no request memory).
    held: Vec<Weak<RefCell<ObjectData>>>,
    /// How many [`Step::Later`] there are of an object, by its address (no
    /// request memory).
    later: rustc_hash::FxHashMap<*const (), u32>,
    /// The first object put off was released before any stream whose
    /// filters still have to run.
    before_streams: bool,
    /// List entries looked at by scans, less a share for each object one
    /// released: past [`SCAN_FREE`], scans of a long list are rationed.
    pub(crate) scanned: usize,
    /// A rationed scan was put off ([`Vm::scan_waits`]).
    pub(crate) owed: bool,
    /// The `Vm::dtor_pending_checks` at which it does.
    owed_at: usize,
    /// Counts the checks made. One made while a builtin or a generator ran
    /// (in a callback) came too early for what its caller still holds.
    pub(crate) checks: u32,
    /// Debug builds: destructors of objects released together are running.
    #[cfg(debug_assertions)]
    pub(crate) collecting: bool,
}

/// One thing php does as references go away.
enum Step {
    /// The object at this address, not yet taken off the list
    /// ([`Vm::take_put_off`]). Only compared with the list's entries, never
    /// followed.
    Due(*const ()),
    /// One of several holders lets go of this object here. If it was the
    /// last (an earlier step freed the others), destruct it.
    Later(Weak<RefCell<ObjectData>>),
    /// Destruct this object, off the list, unless something holds it again.
    Object(ObjectHandle),
    /// Free an object that was destructed, unless it was kept.
    Free(ObjectHandle),
    /// Give a handle back.
    Handle(u32),
    /// Nothing.
    Done,
}

/// Objects put off together from which on the list is searched once for all.
const MANY: usize = 256;

/// Shared values a walk keeps count of. (A big array of objects that others
/// hold too should not take much longer to drop.) The list is searched for
/// what is released of the others.
const MANY_SHARED: usize = 2048;

/// List entries scans may look at before they are rationed.
const SCAN_FREE: usize = 1 << 20;

/// List entries a rationed scan may look at for each event since the last
/// one.
const SCAN_SHARE: usize = 64;

/// Whether nothing but the list refers to one of `list`: the scan, four
/// entries at a time, as nearly always none is.
#[inline(never)]
pub(crate) fn any_released(list: &VecDeque<ObjectHandle>) -> bool {
    let released = |h: &ObjectHandle| Rc::strong_count(h) == 1;
    let any = |list: &[ObjectHandle]| {
        let (fours, rest) = list.as_chunks::<4>();
        fours
            .iter()
            .any(|[a, b, c, d]| released(a) | released(b) | released(c) | released(d))
            || rest.iter().any(released)
    };
    let (a, b) = list.as_slices();
    any(a) || any(b)
}

/// The handles of one shared value the walk has met.
struct Seen {
    ptr: *const (),
    n: usize,
}

/// Follows what dropping a set of values frees.
pub(crate) struct Walk<'a> {
    vm: &'a Vm,
    /// The first shared values met. A shared value is freed too when every
    /// handle to it is among what is dropped.
    seen: SmallVec<[Seen; 16]>,
    /// The other shared values met, with their count (no request memory).
    more: rustc_hash::FxHashMap<*const (), usize>,
    /// What to put off: the objects left to the list, and the handles of
    /// those freed.
    due: SmallVec<[Due; 8]>,
    /// An object is among them.
    any: bool,
    /// The objects of [`Due::Later`] among them, numbered from `held_from`.
    held: SmallVec<[Weak<RefCell<ObjectData>>; 4]>,
    held_from: usize,
    /// Something freed holds values the walk can't see.
    opaque: bool,
}

impl Walk<'_> {
    fn put(&mut self, d: Due) {
        self.any |= matches!(d, Due::Object(_));
        if self.due.len() < self.due.capacity() {
            self.due.push(d);
        } else {
            // (No request memory.)
            rhp_values::mem::uncounted(|| self.due.push(d));
        }
    }

    /// Count a handle to the value at `ptr`, which `count` handles share.
    fn met(&mut self, ptr: *const (), count: usize) -> usize {
        if count == 1 {
            return 1;
        }
        if let Some(s) = self.seen.iter_mut().find(|s| s.ptr == ptr) {
            s.n += 1;
            return s.n;
        }
        if self.seen.len() < self.seen.inline_size() {
            self.seen.push(Seen { ptr, n: 1 });
            return 1;
        }
        if self.more.len() >= MANY_SHARED && !self.more.contains_key(&ptr) {
            self.opaque = true;
            return 1;
        }
        let more = &mut self.more;
        let n = rhp_values::mem::uncounted(|| more.entry(ptr).or_insert(0));
        *n += 1;
        *n
    }

    pub(crate) fn values<'v>(&mut self, vs: impl Iterator<Item = &'v Value>) {
        for v in vs {
            self.value(v);
        }
    }

    fn value(&mut self, v: &Value) {
        match v {
            Value::Object(h) => self.object(h),
            Value::Array(a) => self.array(a),
            Value::Ref(r) => self.reference_of(r, Rc::strong_count(r)),
            Value::Closure(c) => self.closure(c),
            _ => {}
        }
    }

    fn reference_of(&mut self, r: &rhp_values::PhpRef, n: usize) {
        if self.met(Rc::as_ptr(r).cast(), n) == n {
            match r.try_borrow() {
                Ok(v) => self.value(&v),
                Err(_) => self.opaque = true,
            }
        }
    }

    pub(crate) fn array(&mut self, a: &rhp_values::PhpArray) {
        self.array_of(a, a.ref_count());
    }

    fn array_of(&mut self, a: &rhp_values::PhpArray, n: usize) {
        if self.met(std::ptr::from_ref(a.data()).cast(), n) == n {
            rhp_values::stack::deep(|| self.values(a.values()));
        }
    }

    /// The arguments a variadic parameter collected: php frees the named
    /// ones (zend_free_extra_named_params) before the others.
    pub(crate) fn variadic(&mut self, a: &rhp_values::PhpArray) {
        let n = a.ref_count();
        if self.met(std::ptr::from_ref(a.data()).cast(), n) == n {
            let named = |k: &rhp_values::ArrayKey| matches!(k, rhp_values::ArrayKey::Str(_));
            self.values(a.iter().filter(|(k, _)| named(k)).map(|(_, v)| v));
            self.values(a.iter().filter(|(k, _)| !named(k)).map(|(_, v)| v));
        }
    }

    pub(crate) fn closure(&mut self, c: &ClosureHandle) {
        self.closure_of(c, Rc::strong_count(c));
    }

    fn closure_of(&mut self, c: &ClosureHandle, n: usize) {
        if self.met(Rc::as_ptr(c).cast(), n) == n {
            if c.weakly_referenced.get() {
                self.weak_entries(c.id);
            }
            self.values(c.captures.iter());
            match c.statics.try_borrow() {
                Ok(s) => {
                    for (_, r) in s.iter() {
                        self.reference_of(r, Rc::strong_count(r));
                    }
                }
                Err(_) => self.opaque = true,
            }
            if let Some(this) = &c.bound_this {
                self.object(this);
            }
            if let Some(w) = &c.wrapped {
                self.values(std::iter::once(&**w));
            }
            self.put(Due::Handle {
                id: c.id,
                freed: false,
            });
        }
    }

    /// The WeakMap entries that go with their key, the object `id`, before
    /// what it holds (zend_object_std_dtor).
    fn weak_entries(&mut self, id: u32) {
        let mut entries = Vec::new();
        rhp_builtins::zend::weakrefs::key_gc_entries(id, &mut entries);
        let held: Vec<Value> = entries.into_iter().map(|(_, v)| v).collect();
        self.copies(&held);
    }

    /// The values native state holds, given as second handles.
    fn copies(&mut self, held: &[Value]) {
        let at = |v: &Value| match v {
            Value::Object(h) => Rc::as_ptr(h).cast::<()>(),
            Value::Array(a) => std::ptr::from_ref(a.data()).cast(),
            Value::Ref(r) => Rc::as_ptr(r).cast(),
            Value::Closure(c) => Rc::as_ptr(c).cast(),
            _ => std::ptr::null(),
        };
        let mut second = rustc_hash::FxHashMap::default();
        for v in held.iter().filter(|v| handles_of(v) > 2) {
            *second.entry(at(v)).or_insert(0) += 1;
        }
        for v in held {
            let n = handles_of(v) - second.get(&at(v)).copied().unwrap_or(1).min(handles_of(v));
            match v {
                Value::Object(h) => self.object_of(h, n),
                Value::Array(a) => self.array_of(a, n),
                Value::Ref(r) => self.reference_of(r, n),
                Value::Closure(c) => self.closure_of(c, n),
                _ => {}
            }
        }
    }

    /// What the object `h` holds, as it is freed, then its handle.
    fn freed(&mut self, h: &ObjectHandle) {
        let Ok(o) = h.try_borrow() else {
            self.opaque = true;
            return;
        };
        // Most objects: nothing but scalars and strings.
        if !o.has_extra()
            && self.vm.class(o.class).handlers.is_none()
            && o.props().values().all(|v| handles_of(v) == 0)
        {
            self.put(Due::Handle {
                id: o.id,
                freed: false,
            });
            return;
        }
        rhp_values::stack::deep(|| {
            if o.is_weakly_referenced() {
                self.weak_entries(o.id);
            }
            let handlers = self.vm.class(o.class).handlers;
            let order = handlers.map_or(FreeOrder::Stored, |t| t.free_order);
            let last_first = matches!(order, FreeOrder::LastFirst);
            let mut map = Vec::new();
            if let Some(get_gc) = handlers.and_then(|t| t.get_gc) {
                let mut held = Vec::new();
                get_gc(h, &mut held);
                if last_first {
                    held.reverse();
                }
                self.copies(&held);
            } else if rhp_builtins::zend::weakrefs::map_gc_entries(h, &mut map).is_some() {
                let held: Vec<Value> = map.into_iter().map(|(_, v)| v).collect();
                self.copies(&held);
            } else if o.has_payload() {
                let generator = self.vm.is_generator_class(o.class);
                if let Some(f) = crate::fibers::dead_fiber_result(&o) {
                    crate::fibers::walk_dead_fiber(&f, self);
                } else if let Some(of) = rhp_builtins::zend::internal_iterator::iterated(h) {
                    self.copies(&[Value::Object(of)]);
                } else if !generator || !crate::generators::walk_generator(&o, self) {
                    self.opaque = true;
                }
            } else if let Some(l) = o.lazy() {
                // zend_lazy_object_info_dtor: an initialized proxy's object,
                // else the initializer.
                self.values(std::iter::once(&l.initializer).chain(&l.call));
                if let Some(i) = &l.instance {
                    self.object(i);
                }
            }
            if let FreeOrder::ObjectThenInfo = order {
                if let (Some(Value::Array(objects)), Some(Value::Array(infos))) =
                    (o.props().slot(0), o.props().slot(1))
                {
                    if objects.ref_count() == 1 && infos.ref_count() == 1 {
                        self.values(o.props().values().skip(2));
                        for (k, v) in objects.iter() {
                            self.value(v);
                            self.values(infos.get(&k).into_iter());
                        }
                        return;
                    }
                }
            }
            if let (FreeOrder::Linked(ids), Some(Value::Array(a))) = (order, o.props().slot(0)) {
                if a.ref_count() == 1 {
                    // (zend_object_std_dtor first.)
                    self.values(o.props().values().skip(1));
                    let ids = ids(h).unwrap_or_else(|| {
                        let ids = a.keys().filter_map(|k| match k {
                            ArrayKey::Int(id) => Some(id),
                            ArrayKey::Str(_) => None,
                        });
                        let mut ids: Vec<i64> = ids.collect();
                        ids.reverse();
                        ids
                    });
                    self.values(ids.iter().filter_map(|&id| a.get(&ArrayKey::Int(id))));
                    return;
                }
            }
            for v in o.props().values() {
                match v {
                    Value::Array(a) if last_first && a.ref_count() == 1 => {
                        let mut vs: Vec<&Value> = a.values().collect();
                        vs.reverse();
                        self.values(vs.into_iter());
                    }
                    v => self.values(std::iter::once(v)),
                }
            }
        });
        self.put(Due::Handle {
            id: o.id,
            freed: false,
        });
    }

    pub(crate) fn object(&mut self, h: &ObjectHandle) {
        self.object_of(h, Rc::strong_count(h));
    }

    /// [`Walk::object`], where `n` handles are to be counted.
    fn object_of(&mut self, h: &ObjectHandle, n: usize) {
        if n > 1 && self.vm.listed(h) {
            // (Less the list's.)
            if self.met(Rc::as_ptr(h).cast(), n - 1) == n - 1 {
                self.put(Due::Object(Rc::as_ptr(h).cast()));
            } else if self.held.len() < MANY_SHARED {
                let at = self.held_from + self.held.len();
                if self.held.len() < self.held.capacity() {
                    self.held.push(Rc::downgrade(h));
                } else {
                    let held = &mut self.held;
                    rhp_values::mem::uncounted(|| held.push(Rc::downgrade(h)));
                }
                self.put(Due::Later(at as u32));
            }
        } else if self.met(Rc::as_ptr(h).cast(), n) == n {
            self.freed(h);
        }
    }
}

/// How many handles share what `v` refers to; 0 for a value that can't
/// hold an object.
#[inline(always)]
pub(crate) fn handles_of(v: &Value) -> usize {
    match v {
        Value::Object(h) => Rc::strong_count(h),
        Value::Array(a) => a.ref_count(),
        Value::Ref(r) => Rc::strong_count(r),
        Value::Closure(c) => Rc::strong_count(c),
        _ => 0,
    }
}

impl Vm {
    /// Whether dropping `v` frees it or leaves an object to the destructor
    /// list.
    #[inline(always)]
    fn drop_matters(&self, v: &Value) -> bool {
        match handles_of(v) {
            1 => true,
            2 => matches!(v, Value::Object(h) if self.listed(h)),
            _ => false,
        }
    }

    /// Whether dropping `v`, with [`Vm::release_pending`], may make a
    /// destructor or a filtered stream's close due.
    #[inline(always)]
    pub(crate) fn release_matters(&self, v: &Value) -> bool {
        self.filtered_streams > 0 || self.drop_matters(v)
    }

    /// Whether `h` is on the destructor list (or was, for a long one).
    #[inline(always)]
    pub(crate) fn listed(&self, h: &ObjectHandle) -> bool {
        if self.destructibles.len() <= 4 {
            return self.destructibles.iter().any(|d| Rc::ptr_eq(d, h));
        }
        h.try_borrow()
            .map_or(true, |o| gc::flags(o.id) & gc::TRACKED != 0)
    }

    /// The program is about to drop `v`: note the destructors that makes
    /// due.
    #[inline]
    pub(crate) fn note_drop(&mut self, v: &Value) {
        if self.release_pending() && self.release_matters(v) {
            self.note_drops(std::iter::once(v));
        }
    }

    /// [`Vm::note_drop`] for values dropped together.
    #[inline(never)]
    pub(crate) fn note_drops<'v>(&mut self, vs: impl Iterator<Item = &'v Value> + Clone) {
        self.pay_scan();
        if self.filtered_streams > 0
            && vs.clone().any(|v| {
                matches!(
                    v,
                    Value::Object(_)
                        | Value::Array(_)
                        | Value::Ref(_)
                        | Value::Closure(_)
                        | Value::Resource(_)
                )
            })
        {
            self.dtor_check = true;
        }
        self.walk_drops(|w| w.values(vs));
    }

    /// `$o->name = v` for the object in register `r`: note what the store
    /// drops, the property's old value. Asks for a scan when the write may
    /// go anywhere but to a declared slot.
    #[inline(never)]
    pub(crate) fn note_prop_store(&mut self, top: usize, r: Reg, name: &PhpStr) {
        let frame = &self.stack[top];
        let old = match crate::deref(&frame.regs[r as usize]) {
            Value::Object(h) => self.stored_slot(&h, frame.defining_class, name),
            _ => None,
        };
        match old {
            Some(old) if self.filtered_streams == 0 => {
                // (`old` is a second handle.)
                if handles_of(&old) > 0 {
                    self.walk_drops(|w| {
                        w.values([&old, &old].into_iter());
                    });
                }
            }
            _ => self.dtor_check = true,
        }
    }

    /// The value of the declared property slot that writing `name` to `h`
    /// from `scope` replaces (behind a reference too), when the write runs
    /// nothing but the property's type check.
    fn stored_slot(
        &self,
        h: &ObjectHandle,
        scope: Option<ClassId>,
        name: &PhpStr,
    ) -> Option<Value> {
        let o = h.try_borrow().ok()?;
        let ce = &self.classes[o.class as usize];
        if ce.hooked || ce.handlers.is_some() || o.is_lazy() {
            return None;
        }
        let hit = ce.cache.prop(name, scope)?;
        let (_, pe) = ce.props.get_index(hit.at)?;
        if !hit.same_key && pe.name != *name {
            return None;
        }
        match o.props().slot(hit.at)? {
            // (An unset property goes to __set.)
            Value::Undef if ce.methods.contains_key(&b"__set"[..]) => None,
            Value::Undef => Some(Value::Null),
            Value::Ref(rc) => Some(rc.try_borrow().ok()?.clone()),
            v => Some(v.clone()),
        }
    }

    /// Release `frame`'s values as [`Frame::release`] does, when that frees
    /// none of them and leaves none to the destructor list: every value has
    /// more handles than the frame can hold. False: nothing was done.
    #[inline(always)]
    pub(crate) fn release_frame_held(&mut self, frame: &mut Frame) -> bool {
        if self.filtered_streams > 0
            || frame.variadic_args.is_some()
            || frame.rare.get().is_some_and(|r| !r.holds_nothing())
        {
            return false;
        }
        let (mut held, mut fewest) = (0, usize::MAX);
        if let Some(c) = &frame.closure {
            (held, fewest) = (1, Rc::strong_count(c));
        }
        for v in frame.regs.iter() {
            let n = handles_of(v);
            if n > 0 {
                held += 1;
                fewest = fewest.min(n);
            }
        }
        // (The list's handle of an object is one more.)
        if fewest <= held
            || (fewest == held + 1
                && frame.regs.iter().any(|v| {
                    matches!(v, Value::Object(h) if Rc::strong_count(h) == fewest && self.listed(h))
                }))
        {
            return false;
        }
        frame.release(self.gc);
        self.pay_scan();
        true
    }

    /// Release `frame`'s values ([`Frame::release`], then its temporaries),
    /// noting each as it goes: one after the other, so a value the frame
    /// holds twice is freed with its second handle. `generator`:
    /// zend_generator_close frees `$this` before the extra arguments.
    #[inline(never)]
    pub(crate) fn release_frame_noted(&mut self, frame: &mut Frame, generator: bool) {
        let unseen = |r: &crate::Rare| !r.pending.is_empty() || r.dyn_vars.0.is_some();
        if self.filtered_streams > 0 || frame.rare.get().is_some_and(unseen) {
            self.dtor_check = true;
        }
        let gc = self.gc;
        let mut note = |v: &Value| self.note_held(v);
        frame.release_variables(gc, &mut note);
        if generator {
            frame.release_this(gc, &mut note);
        }
        if let Some(r) = frame.rare.get_mut() {
            for v in std::mem::take(&mut r.extra_args) {
                self.note_held(&v);
            }
        }
        if let Some(a) = frame.variadic_args.take() {
            self.walk_drops(|w| w.variadic(&a));
        }
        frame.release_this(gc, |v| self.note_held(v));
        for slot in frame.regs.iter_mut() {
            if handles_of(slot) > 0 {
                let v = std::mem::replace(slot, Value::Null);
                self.note_held(&v);
            }
        }
        self.pay_scan();
    }

    /// A frame lets go of `v`, among other values.
    #[inline(always)]
    pub(crate) fn note_held(&mut self, v: &Value) {
        if self.drop_matters(v) || (self.releases.any && matches!(v, Value::Object(_))) {
            self.note_drops(std::iter::once(v));
        }
    }

    /// An exception or `exit` left `frame`: let go of what it holds.
    pub(crate) fn release_left_frame(&mut self, mut frame: Frame) {
        if self.release_pending() {
            self.release_frame_noted(&mut frame, false);
        }
    }

    /// Whether a scan of the list has to wait: a full scan is O(n), so a
    /// program with many live destructible objects that keeps asking for
    /// scans releasing nothing soon has them only every n/64 events
    /// (amortized O(1)): requests, calls and releases. A scan that waits is
    /// owed, and runs when those have added up ([`Vm::pay_scan`]).
    pub(crate) fn scan_waits(&mut self) -> bool {
        self.dtor_pending_checks = self.dtor_pending_checks.saturating_add(1);
        let n = self.destructibles.len();
        let waits = n > 256
            && self.releases.scanned > SCAN_FREE
            && self.dtor_pending_checks < n / SCAN_SHARE;
        if waits {
            self.releases.owed = true;
            self.releases.owed_at = n / SCAN_SHARE;
        }
        waits
    }

    /// A call or a release pays for a part of a rationed scan, and one that
    /// is owed and paid for is due.
    #[inline(always)]
    pub(crate) fn pay_scan(&mut self) {
        self.dtor_pending_checks = self.dtor_pending_checks.saturating_add(1);
        if self.releases.owed && self.dtor_pending_checks >= self.releases.owed_at {
            self.dtor_check = true;
        }
    }

    /// A generator yielded and let go of its previous value: php destructs
    /// that at the `yield`, so what the destructor throws keeps a loop over
    /// the generator from taking the new value.
    #[inline]
    pub(crate) fn collect_yielded(&mut self) -> Result<(), Thrown> {
        if !self.releases.any || self.filtered_streams > 0 {
            return Ok(());
        }
        self.collect_due()
    }

    /// An internal iterator moved on, and may have let go of an element (a
    /// list in IT_MODE_DELETE): its destructor runs before the next one is
    /// fetched.
    #[inline]
    pub(crate) fn collect_stepped(&mut self) -> Result<(), Thrown> {
        if self.destructibles.is_empty() || self.filtered_streams > 0 {
            return Ok(());
        }
        self.dtor_check = true;
        self.collect_due()
    }

    /// A frame lets go of the arguments its variadic parameter collected.
    pub(crate) fn note_variadic(&mut self, a: &rhp_values::PhpArray) {
        self.walk_drops(|w| w.variadic(a));
    }

    fn walk_drops(&mut self, f: impl FnOnce(&mut Walk<'_>)) {
        if self.destructibles.is_empty() {
            return;
        }
        // (What is followed is freed next, which takes as long.)
        let mut w = Walk {
            vm: self,
            seen: SmallVec::new(),
            more: rustc_hash::FxHashMap::default(),
            due: SmallVec::new(),
            any: false,
            held: SmallVec::new(),
            held_from: self.releases.held.len(),
            opaque: false,
        };
        f(&mut w);
        let Walk {
            due,
            any,
            more,
            opaque,
            mut held,
            ..
        } = w;
        if more.capacity() > 0 {
            rhp_values::mem::uncounted(|| drop(more));
        }
        self.dtor_check |= opaque;
        // (An object let go of for good later on matters behind others only.)
        if any || (self.releases.any && !held.is_empty()) {
            let r = &mut self.releases;
            if self.filtered_streams > 0 && !r.any {
                r.before_streams = !rhp_values::any_dropped_streams();
            }
            r.any = true;
            if !held.is_empty() {
                let all = &mut r.held;
                rhp_values::mem::uncounted(|| all.extend(held.drain(..)));
            }
            handles::put_off(&due);
        }
        if due.spilled() {
            rhp_values::mem::uncounted(|| drop(due));
        }
        if held.spilled() {
            rhp_values::mem::uncounted(|| drop(held));
        }
    }

    /// The filters of the streams dropped by the last releases run now, or
    /// the destructors these made due, whichever php releases first: when a
    /// frame goes, in the order of its variables. False: the filters ran.
    pub(crate) fn close_streams_or_destruct(&mut self) -> Result<bool, Thrown> {
        if self.releases.any && self.releases.before_streams {
            // (What the walk could not see too. The destructors' own frames
            // must not close the streams.)
            self.dtor_check = true;
            let streams = rhp_values::take_dropped_streams();
            let r = self.collect_due();
            rhp_values::requeue_dropped_streams(streams);
            return r.map(|()| true);
        }
        // The filters' own frames must not run what waits for them.
        let any = std::mem::take(&mut self.releases.any);
        let mut due = Vec::new();
        handles::take_put_off(|d| due.push(d));
        due.reverse();
        #[cfg(debug_assertions)]
        let outer = std::mem::replace(&mut self.releases.collecting, true);
        self.releases.checks = self.releases.checks.wrapping_add(1);
        let r = self.reap_dropped_streams();
        #[cfg(debug_assertions)]
        {
            self.releases.collecting = outer;
        }
        let p = &mut self.releases;
        p.any |= any;
        if !due.is_empty() {
            handles::put_off(&due);
        }
        r.map(|()| false)
    }

    /// Run the destructors the last releases made due: of the objects put
    /// off, then of every released one when a scan was asked for.
    pub(crate) fn collect_due(&mut self) -> Result<(), Thrown> {
        let check = std::mem::take(&mut self.dtor_check) || self.releases.owed;
        self.releases.checks = self.releases.checks.wrapping_add(1);
        // (The scan comes after what is known.)
        #[cfg(debug_assertions)]
        let outer = std::mem::replace(&mut self.releases.collecting, check);
        let mut r = self.collect_put_off();
        #[cfg(debug_assertions)]
        {
            self.releases.collecting = outer;
        }
        if r.as_ref().is_err_and(|e| !e.is_catchable()) {
            return r;
        }
        let scan = if check && !self.scan_waits() {
            self.collect_released()
        } else {
            return r;
        };
        if let Err(e) = scan {
            r = Err(match r {
                Err(first) => rhp_builtins::Host::chain_thrown(self, e, first),
                Ok(()) => e,
            });
        }
        r
    }

    /// Do what the releases put off.
    pub(crate) fn collect_put_off(&mut self) -> Result<(), Thrown> {
        self.releases.any = false;
        if !handles::any_put_off() {
            return Ok(());
        }
        let base = self.releases.steps.len();
        self.take_put_off();
        self.run_steps(base, false)
    }

    /// What was put off are the next steps. The objects leave the list, so no
    /// check made in a destructor finds them before their turn.
    fn take_put_off(&mut self) {
        let steps = &mut self.releases.steps;
        let from = steps.len();
        let mut objects = 0;
        let (held, later) = (&mut self.releases.held, &mut self.releases.later);
        rhp_values::mem::uncounted(|| {
            handles::take_put_off(|d| match d {
                Due::Object(p) => {
                    objects += 1;
                    steps.push(Step::Due(p));
                }
                Due::Later(i) => {
                    if let Some(h) = held.get_mut(i as usize).map(std::mem::take) {
                        *later.entry(h.as_ptr().cast()).or_insert(0) += 1;
                        steps.push(Step::Later(h));
                    }
                }
                Due::Handle { id, freed: true } => steps.push(Step::Handle(id)),
                // (Something else holds it after all.)
                Due::Handle { .. } => {}
            });
        });
        self.releases.held.clear();
        if !self.releases.later.is_empty() {
            self.leave_to_later(from);
        }
        if objects > MANY {
            rhp_values::mem::uncounted(|| self.take_many(from));
            return;
        }
        for i in (from..self.releases.steps.len()).rev() {
            if let Step::Due(p) = self.releases.steps[i] {
                let at = self.destructible_at(p);
                let at = at.filter(|&i| Rc::strong_count(&self.destructibles[i]) == 1);
                if let Some(h) = at.and_then(|at| self.destructibles.remove(at)) {
                    self.releases.steps[i] = Step::Object(h);
                }
            }
        }
    }

    /// An object of the steps from `from` up that a step further on lets go
    /// of too is destructed there.
    fn leave_to_later(&mut self, from: usize) {
        let Pending { steps, later, .. } = &mut self.releases;
        rhp_values::mem::uncounted(|| {
            let mut passed = rustc_hash::FxHashMap::default();
            for s in steps[from..].iter_mut().rev() {
                match s {
                    Step::Later(h) => *passed.entry(h.as_ptr().cast()).or_insert(0) += 1,
                    Step::Due(p) => {
                        let all = later.get(p).copied().unwrap_or(0);
                        if all > passed.get(p).copied().unwrap_or(0) {
                            *s = Step::Done;
                        }
                    }
                    _ => {}
                }
            }
        });
    }

    /// The object of a [`Step::Later`], when that is what frees it.
    fn let_go_later(&mut self, h: &Weak<RefCell<ObjectData>>) -> Option<ObjectHandle> {
        let p = h.as_ptr().cast();
        let left = self.releases.later.get_mut(&p)?;
        *left -= 1;
        if *left > 0 {
            return None;
        }
        self.releases.later.remove(&p);
        if h.strong_count() != 1 {
            return None;
        }
        let at = self.destructible_at(p)?;
        self.destructibles.remove(at)
    }

    /// Take the objects of the steps from `from` up off the list at once:
    /// one by one is too slow when they are not at its ends.
    #[inline(never)]
    fn take_many(&mut self, from: usize) {
        let mut at = rustc_hash::FxHashMap::default();
        for (i, s) in self.releases.steps[from..].iter().enumerate() {
            if let Step::Due(p) = s {
                at.insert(*p, from + i);
            }
        }
        let steps = &mut self.releases.steps;
        self.destructibles.retain_mut(|h| {
            let due = (Rc::strong_count(h) == 1)
                .then(|| at.get(&Rc::as_ptr(h).cast()))
                .flatten();
            if let Some(&i) = due {
                steps[i] = Step::Object(h.clone());
            }
            due.is_none()
        });
    }

    /// Destruct the objects of `released`, taken off the list, in turn.
    pub(crate) fn run_released(
        &mut self,
        released: Vec<ObjectHandle>,
        each: bool,
    ) -> Result<(), Thrown> {
        let base = self.releases.steps.len();
        // (`released` itself is request memory, the steps are not.)
        for h in released.into_iter().rev() {
            self.push_step(Step::Object(h));
        }
        self.run_steps(base, each)
    }

    /// Do the steps above `base`. php destroys each released object in turn:
    /// its destructor, then what it holds, then its handle goes back. One
    /// whose destructor throws leaves the exception pending, the next
    /// destructors still run (zend_objects_destroy_object), and a later
    /// exception gets the pending one as its previous. With `each`, an
    /// exception is returned at once: the caller goes on with the steps left.
    pub(crate) fn run_steps(&mut self, base: usize, each: bool) -> Result<(), Thrown> {
        // A scan asked for meanwhile comes after what is known, not in the
        // next destructor.
        let mut check = false;
        let r = self.do_steps(base, each, &mut check);
        self.dtor_check |= check;
        r
    }

    fn do_steps(&mut self, base: usize, each: bool, check: &mut bool) -> Result<(), Thrown> {
        let mut pending: Option<Thrown> = None;
        while self.releases.steps.len() > base {
            *check |= std::mem::take(&mut self.dtor_check);
            let h = match self.releases.steps.pop() {
                Some(Step::Handle(id)) => {
                    rhp_values::release_object_id(id);
                    continue;
                }
                Some(Step::Free(h)) => {
                    if Rc::strong_count(&h) == 1 {
                        self.walk_drops(|w| w.freed(&h));
                    }
                    drop(h);
                    self.take_put_off_now();
                    continue;
                }
                Some(Step::Object(h)) if Rc::strong_count(&h) > 1 => {
                    self.destructibles.push_back(h);
                    continue;
                }
                Some(Step::Object(h)) => h,
                Some(Step::Later(h)) => match self.let_go_later(&h) {
                    Some(h) => h,
                    None => continue,
                },
                // (It was not released, or listed twice.)
                Some(Step::Due(_) | Step::Done) => continue,
                None => break,
            };
            // The cycle collector destructed it already (it leaves the
            // list when the collection ends).
            let id = h.borrow().id;
            if gc::flags(id) & gc::CALLED != 0 {
                self.push_step(Step::Free(h));
                continue;
            }
            #[cfg(debug_assertions)]
            let outer = {
                let several = *check
                    || self.releases.collecting
                    || self.releases.steps.len() > base
                    || self.generator_freed();
                std::mem::replace(&mut self.releases.collecting, several)
            };
            let r = self.destroy_object(&h, false);
            #[cfg(debug_assertions)]
            {
                self.releases.collecting = outer;
            }
            self.push_step(Step::Free(h));
            // What the destructor's own frame let go of went before.
            self.take_put_off_now();
            match r {
                Ok(()) => {}
                Err(e) if !e.is_catchable() => {
                    self.drop_steps(base);
                    return Err(e);
                }
                Err(e) if each => return Err(e),
                Err(e) => {
                    let e = self.materialize(e, None);
                    if let Some(prev) = pending.take() {
                        self.chain_previous(&e, prev);
                    }
                    pending = Some(e);
                }
            }
        }
        pending.map_or(Ok(()), Err)
    }

    /// Whether steps above `base` are left.
    pub(crate) fn steps_left(&self, base: usize) -> bool {
        self.releases.steps.len() > base
    }

    /// Where the steps of a caller of [`Vm::run_steps`] begin.
    pub(crate) fn steps_base(&self) -> usize {
        self.releases.steps.len()
    }

    /// The request ends: the steps above `base` are not done.
    fn drop_steps(&mut self, base: usize) {
        while self.releases.steps.len() > base {
            match self.releases.steps.pop() {
                Some(Step::Handle(id)) => rhp_values::release_object_id(id),
                Some(Step::Later(h)) => {
                    let p = h.as_ptr().cast();
                    if let Some(left) = self.releases.later.get_mut(&p) {
                        *left -= 1;
                        if *left == 0 {
                            self.releases.later.remove(&p);
                        }
                    }
                }
                // (A fatal error leaves nothing to destruct.)
                Some(Step::Object(h)) if self.unclean_shutdown => {
                    self.marked_destructed.push(h);
                }
                Some(Step::Object(h)) => self.destructibles.push_front(h),
                _ => {}
            }
        }
    }

    fn push_step(&mut self, s: Step) {
        let steps = &mut self.releases.steps;
        if steps.len() == steps.capacity() {
            rhp_values::mem::uncounted(|| steps.reserve(steps.len().max(16)));
        }
        steps.push(s);
    }

    fn take_put_off_now(&mut self) {
        if self.releases.any {
            self.releases.any = false;
            self.take_put_off();
        }
    }

    /// Where `p` is in the destructor list: looked up from both ends, as
    /// objects mostly go in creation order or in its reverse.
    fn destructible_at(&self, p: *const ()) -> Option<usize> {
        let l = &self.destructibles;
        let n = l.len();
        for i in 0..n.div_ceil(2) {
            if Rc::as_ptr(&l[n - 1 - i]).cast() == p {
                return Some(n - 1 - i);
            }
            if Rc::as_ptr(&l[i]).cast() == p {
                return Some(i);
            }
        }
        None
    }

    /// Before every instruction: no object may be waiting for its
    /// destructor without a check being due. (Not with a list so long that
    /// looking at it each time takes too long.)
    #[cfg(debug_assertions)]
    pub(crate) fn debug_check_released(&self) {
        // (After {main}, what is left goes with the shutdown sequence; what
        // one of several destructed objects held waits for the others.)
        if self.releases.owed
            || self.finished_main.is_some()
            || self.in_shutdown_scope
            || self.releases.collecting
            || self.dtor_check
            || self.releases.any
            || self.destructibles.len() > 512
        {
            return;
        }
        assert!(
            self.destructibles.is_empty() || !self.generator_freed(),
            "missed the release of a generator before {}:{}",
            String::from_utf8_lossy(self.stack[self.stack.len() - 1].proto.name.as_bytes()),
            self.stack[self.stack.len() - 1].pc(),
        );
        for h in &self.destructibles {
            let o = h.borrow();
            assert!(
                Rc::strong_count(h) > 1 || gc::flags(o.id) & gc::CALLED != 0,
                "missed the release of a {} (#{}) before {}:{}",
                self.class_name_lossy(o.class),
                o.id,
                String::from_utf8_lossy(self.stack[self.stack.len() - 1].proto.name.as_bytes()),
                self.stack[self.stack.len() - 1].pc(),
            );
        }
    }
}
