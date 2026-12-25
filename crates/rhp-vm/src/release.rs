//! Which destructors a release makes due.
//!
//! php runs an object's destructor when its last reference goes. rhp's
//! objects are `Rc`s, and `Vm::destructibles` holds one more reference to
//! each object with a destructor: such an object is released when only the
//! list's reference is left. Nothing tells the VM when that happens, so
//! whoever drops a value the program held looks at it first
//! ([`Vm::note_drop`]): the walk below follows what the drop frees and puts
//! the objects it leaves to the list on [`Pending::due`]. The dispatch loop
//! destructs those before the next instruction ([`Vm::collect_due`]).
//!
//! Where the dropped values are not at hand (a builtin that changes an
//! array in place) or the walk can't see into one (native
//! state, a generator), `Vm::dtor_check` asks for a scan of the whole list
//! instead. A debug build checks the walk: see [`Vm::debug_check_released`].

use std::cell::RefCell;
use std::rc::Rc;

use rhp_bytecode::Reg;
use rhp_values::{gc, ClassId, ClosureHandle, ObjectData, ObjectHandle, PhpStr, Thrown, Value};
use smallvec::SmallVec;

use crate::{Frame, Vm};

/// What releases have made due since the last check.
#[derive(Default)]
pub(crate) struct Pending {
    /// Set with either field below: the dispatch loop tests this alone.
    pub(crate) any: bool,
    /// Tracked objects seen to lose their last reference but the list's
    /// (never spilled to the heap: more than fit ask for a scan).
    /// Only compared with the list's entries, never followed.
    due: SmallVec<[*const RefCell<ObjectData>; 4]>,
    /// The first object on `due` was released before any stream whose
    /// filters still have to run.
    before_streams: bool,
    /// The walk gave up: scan the list now, however long it is.
    scan: bool,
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

/// List entries scans may look at before they are rationed.
const SCAN_FREE: usize = 1 << 20;

/// List entries a rationed scan may look at for each event since the last
/// one.
const SCAN_SHARE: usize = 64;

/// Whether nothing but the list refers to one of `list`: the scan, four
/// entries at a time, as nearly always none is.
#[inline(never)]
pub(crate) fn any_released(list: &[ObjectHandle]) -> bool {
    let released = |h: &ObjectHandle| Rc::strong_count(h) == 1;
    let (fours, rest) = list.as_chunks::<4>();
    fours
        .iter()
        .any(|[a, b, c, d]| released(a) | released(b) | released(c) | released(d))
        || rest.iter().any(released)
}

/// The handles of one shared value the walk has met.
struct Seen {
    ptr: *const (),
    n: usize,
}

/// Follows what dropping a set of values frees.
struct Walk<'a> {
    vm: &'a Vm,
    /// Shared values met so far. A shared value is freed too when every
    /// handle to it is among what is dropped.
    seen: SmallVec<[Seen; 16]>,
    due: SmallVec<[*const RefCell<ObjectData>; 4]>,
    /// Values the walk may still look at.
    budget: usize,
    /// Too much to follow.
    over: bool,
    /// Something freed holds values the walk can't see.
    opaque: bool,
}

impl Walk<'_> {
    /// Count a handle to the value at `ptr`, which `count` handles share.
    fn met(&mut self, ptr: *const (), count: usize) -> usize {
        if count == 1 {
            return 1;
        }
        if let Some(s) = self.seen.iter_mut().find(|s| s.ptr == ptr) {
            s.n += 1;
            return s.n;
        }
        if self.seen.len() == self.seen.inline_size() {
            // (A spilled list would count as request memory.)
            self.over = true;
        } else {
            self.seen.push(Seen { ptr, n: 1 });
        }
        1
    }

    fn values<'v>(&mut self, vs: impl Iterator<Item = &'v Value>) {
        for v in vs {
            if self.over {
                return;
            }
            if self.budget == 0 {
                self.over = true;
                return;
            }
            self.budget -= 1;
            self.value(v);
        }
    }

    fn value(&mut self, v: &Value) {
        match v {
            Value::Object(h) => self.object(h),
            Value::Array(a) => {
                let n = a.ref_count();
                if self.met(std::ptr::from_ref(a.data()).cast(), n) == n {
                    self.values(a.values());
                }
            }
            Value::Ref(r) => {
                let n = Rc::strong_count(r);
                if self.met(Rc::as_ptr(r).cast(), n) == n {
                    match r.try_borrow() {
                        Ok(v) => self.values(std::iter::once(&*v)),
                        Err(_) => self.opaque = true,
                    }
                }
            }
            Value::Closure(c) => self.closure(c),
            _ => {}
        }
    }

    fn closure(&mut self, c: &ClosureHandle) {
        let n = Rc::strong_count(c);
        if self.met(Rc::as_ptr(c).cast(), n) == n {
            if c.weakly_referenced.get() {
                self.weak_entries(c.id);
            }
            self.values(c.captures.iter());
            if let Some(this) = &c.bound_this {
                self.object(this);
            }
            if let Some(w) = &c.wrapped {
                self.values(std::iter::once(&**w));
            }
            if c.statics.try_borrow().map_or(true, |s| !s.is_empty()) {
                self.opaque = true;
            }
        }
    }

    /// The WeakMap entries that go with their key, the object `id`, before
    /// what it holds (zend_object_std_dtor).
    fn weak_entries(&mut self, id: u32) {
        let mut entries = Vec::new();
        rhp_builtins::zend::weakrefs::key_gc_entries(id, &mut entries);
        for (_, v) in &entries {
            match v {
                // (Less the handle in `entries`.)
                Value::Object(h) if Rc::strong_count(h) == 3 && self.vm.listed(h) => {
                    if self.due.len() == self.due.inline_size() {
                        self.over = true;
                    } else {
                        self.due.push(Rc::as_ptr(h));
                    }
                }
                v if handles_of(v) == 0 => {}
                _ => self.opaque = true,
            }
        }
    }

    /// What the object `h` holds, as it is freed.
    fn contents(&mut self, h: &ObjectHandle) {
        let Ok(o) = h.try_borrow() else {
            self.opaque = true;
            return;
        };
        // (An extension may keep a handle's state in tables of its own.)
        if o.has_extra()
            || self.vm.class(o.class).handlers.is_some()
            || (!self.vm.generators.is_empty() && self.vm.generators.contains_key(&o.id))
        {
            self.opaque = true;
        }
        self.values(o.props().values());
    }

    fn object(&mut self, h: &ObjectHandle) {
        let n = Rc::strong_count(h);
        let met = self.met(Rc::as_ptr(h).cast(), n);
        if met == n {
            self.contents(h);
        } else if met + 1 == n && self.vm.listed(h) {
            if self.due.len() == self.due.inline_size() {
                self.over = true;
            } else {
                self.due.push(Rc::as_ptr(h));
            }
        }
    }
}

/// How many handles share what `v` refers to; 0 for a value that can't
/// hold an object.
#[inline(always)]
fn handles_of(v: &Value) -> usize {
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
        frame.release(self.gc, |_| {});
        self.pay_scan();
        true
    }

    /// Release `frame`'s values ([`Frame::release`], then its temporaries
    /// and extra arguments), noting each as it goes: one after the other,
    /// so a value the frame holds twice is freed with its second handle.
    #[inline(never)]
    pub(crate) fn release_frame_noted(&mut self, frame: &mut Frame) {
        let unseen = |r: &crate::Rare| !r.pending.is_empty() || r.dyn_vars.0.is_some();
        if self.filtered_streams > 0 || frame.rare.get().is_some_and(unseen) {
            self.dtor_check = true;
        }
        let gc = self.gc;
        frame.release(gc, |v| {
            if self.drop_matters(v) {
                self.note_drops(std::iter::once(v));
            }
        });
        for slot in frame.regs.iter_mut() {
            if handles_of(slot) > 0 {
                let v = std::mem::replace(slot, Value::Null);
                self.note_drop(&v);
            }
        }
        if let Some(r) = frame.rare.get_mut() {
            for v in std::mem::take(&mut r.extra_args) {
                self.note_drop(&v);
            }
        }
        if let Some(a) = frame.variadic_args.take() {
            self.note_drop(&Value::Array(a));
        }
        self.pay_scan();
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
        if self.releases.due.is_empty() || self.filtered_streams > 0 {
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

    fn walk_drops(&mut self, f: impl FnOnce(&mut Walk<'_>)) {
        let live = self.destructibles.len();
        if live == 0 {
            return;
        }
        // Following as many values as the list has entries costs no more
        // than the scan it saves.
        let budget = live.max(64);
        let mut w = Walk {
            vm: self,
            seen: SmallVec::new(),
            due: SmallVec::new(),
            budget,
            over: false,
            opaque: false,
        };
        f(&mut w);
        let (due, over, opaque) = (w.due, w.over, w.opaque);
        if opaque {
            self.dtor_check = true;
        }
        if over || !due.is_empty() {
            let r = &mut self.releases;
            if self.filtered_streams > 0 && !r.any {
                r.before_streams = !rhp_values::any_dropped_streams();
            }
            r.any = true;
            if over || r.due.len() + due.len() > r.due.inline_size() {
                r.scan = true;
            } else {
                r.due.extend(due);
            }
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
        let scan = std::mem::take(&mut self.releases.scan);
        let due = std::mem::take(&mut self.releases.due);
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
        p.scan |= scan;
        if p.due.len() + due.len() > p.due.inline_size() {
            p.scan |= !due.is_empty();
        } else {
            p.due.extend(due);
        }
        r.map(|()| false)
    }

    /// Run the destructors the last releases made due: of the objects on
    /// [`Pending::due`], or of every released one when a scan was asked for.
    pub(crate) fn collect_due(&mut self) -> Result<(), Thrown> {
        let check = std::mem::take(&mut self.dtor_check) || self.releases.owed;
        self.releases.any = false;
        self.releases.checks = self.releases.checks.wrapping_add(1);
        // One scan finds them all, in creation order.
        if std::mem::take(&mut self.releases.scan) {
            self.releases.due.clear();
            return self.collect_released_now();
        }
        if check && !self.scan_waits() {
            self.releases.due.clear();
            return self.collect_released();
        }
        while !self.releases.due.is_empty() {
            let due = std::mem::take(&mut self.releases.due);
            // Still released, in the order they were freed.
            let mut at: SmallVec<[usize; 4]> = SmallVec::new();
            for p in due {
                if let Some(i) = self.destructible_at(p) {
                    if Rc::strong_count(&self.destructibles[i]) == 1 && !at.contains(&i) {
                        at.push(i);
                    }
                }
            }
            let released: Vec<_> = at.iter().map(|&i| self.destructibles[i].clone()).collect();
            at.sort_unstable();
            for i in at.into_iter().rev() {
                self.destructibles.remove(i);
            }
            // What the objects hold goes with them.
            for h in &released {
                self.walk_drops(|w| w.contents(h));
            }
            self.destruct_released(released)?;
        }
        Ok(())
    }

    /// Where `p` is in the destructor list: looked up from both ends, as
    /// objects mostly go in creation order or in its reverse.
    fn destructible_at(&self, p: *const RefCell<ObjectData>) -> Option<usize> {
        let l = &self.destructibles;
        let n = l.len();
        for i in 0..n.div_ceil(2) {
            if Rc::as_ptr(&l[n - 1 - i]) == p {
                return Some(n - 1 - i);
            }
            if Rc::as_ptr(&l[i]) == p {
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
