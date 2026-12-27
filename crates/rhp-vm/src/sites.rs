//! What an instruction resolved to when it last ran, a call, a property or a
//! class: php's run-time cache (`EX(run_time_cache)`).
//!
//! The bytecode is shared and never written (docs/design/bytecode.md §3.6),
//! so a body's cache lives in the VM, found by [`rhp_bytecode::CacheId`]. The
//! compiler numbers those instructions of each body; [`Site`] number `n` belongs to
//! the instruction with that operand. A frame points to its body's sites from
//! its first instruction on.
//!
//! Everything a site points to stays allocated until the VM goes or
//! [`Vm::flush_sites`] empties the sites, so a hit needs no reference count
//! and nothing dangles when a callee changes the tables. The `{main}` of an
//! include or eval runs once: its sites go when its frame does
//! ([`Vm::free_include_sites`]).
//!
//! memory_get_usage() does not see any of it: php allocates an op_array's
//! run-time cache in one piece, so reaching a new call does not move the
//! number either.

use std::cell::{Cell, RefCell};

use rhp_builtins as builtins;
use rhp_bytecode::{
    signatures, CallFlags, ClassRef, FunctionProto, Instr, NIdx, ProtoFlags, SiteIdx, TypeHint,
    NO_NAME,
};
use rhp_values::{ClassId, ClosureData, ObjectHandle, PhpStr, Thrown, Value};

use crate::builtin_calls::OnWindow;
use crate::callables::Found;
use crate::calls::undefined_function;
use crate::classes::ResolvedMethod;
use crate::direct::{Target, This, TypeMask};
use crate::host::FoundConst;
use crate::props::Guard;
use crate::{Frame, UnitFn, Vm};

/// What one instruction last resolved to, and for whom.
#[derive(Clone, Copy)]
pub(crate) struct Site {
    /// 0: nothing yet. A call by name: what `ptr` is ([`FUNCTION`],
    /// [`BUILTIN`]). A method call: the id of the object's class plus one. A
    /// static call: that of the class named or, where `$this` is passed on or
    /// the call is `static::m()`, the called class, plus one. A property: the
    /// object's class plus one; `instanceof` the same. A static property, a
    /// class constant or `new`: what the operand's class depends on besides
    /// the scope ([`class_key`]).
    key: u32,
    /// All but calls by name: the calling scope ([`scope_key`]). It
    /// decides which methods are visible and what `self` and `parent` are;
    /// classes that use one trait share the body and so its sites.
    scope: u32,
    /// A [`Target`] or [`BuiltinTarget`]; with [`DISCARDS`] when the call's
    /// result is unused. A property read: the slot; a store: a
    /// [`PropTarget`]. A static property: its cell. A class constant: the
    /// class and the index in its table. `instanceof`: the class named and
    /// the answer. `new`: a [`NewTarget`].
    ptr: usize,
}

/// `Site::key` of a call by name: a user function. (Of a constant: one the
/// program or the SAPI defined.)
const FUNCTION: u32 = 1;
/// `Site::key` of a call by name: a builtin.
const BUILTIN: u32 = 2;

/// See `Site::ptr`.
const DISCARDS: usize = 1;
/// In the `ptr` of a static call's site: the method is static.
const STATIC: usize = 2;

const EMPTY: Site = Site {
    key: 0,
    scope: 0,
    ptr: 0,
};

#[inline(always)]
fn scope_key(scope: Option<ClassId>) -> u32 {
    scope.unwrap_or(u32::MAX)
}

/// What decides, besides the scope, which class the operand `class` names:
/// the called class for `static`, else nothing, as a name keeps its class.
/// Never 0. `None`: no site can tell.
#[inline(always)]
fn class_key(class: ClassRef, called: Option<ClassId>) -> Option<u32> {
    match class {
        ClassRef::Dynamic(_) => None,
        ClassRef::StaticClass => Some(called? + 1),
        _ => Some(1),
    }
}

impl Site {
    /// # Safety
    /// The site is a method or static call's, or its key is [`FUNCTION`].
    #[inline(always)]
    unsafe fn target(self) -> (&'static Target, bool) {
        let t = (self.ptr & !(DISCARDS | STATIC)) as *const Target;
        (&*t, self.ptr & DISCARDS != 0)
    }

    #[inline(always)]
    fn knows(self, cls: ClassId, scope: Option<ClassId>) -> bool {
        self.key == cls.wrapping_add(1) && self.scope == scope_key(scope)
    }

    /// Reads from `scope` find the property in slot `at` of the class `cls`,
    /// which has no hooks.
    #[inline(always)]
    pub(crate) fn prop_read(cls: ClassId, scope: Option<ClassId>, at: usize) -> Site {
        Site {
            key: cls + 1,
            scope: scope_key(scope),
            ptr: at,
        }
    }

    /// The slot of the property on an object of class `cls`, if the site (a
    /// property read's) knows it.
    #[inline(always)]
    pub(crate) fn read_slot(self, cls: ClassId, scope: Option<ClassId>) -> Option<usize> {
        self.knows(cls, scope).then_some(self.ptr)
    }

    /// Stores from `scope` reach the property `t` of the class `cls`.
    pub(crate) fn prop_write(cls: ClassId, scope: Option<ClassId>, t: &'static PropTarget) -> Site {
        Site {
            key: cls + 1,
            scope: scope_key(scope),
            ptr: std::ptr::from_ref(t) as usize,
        }
    }

    /// The global constant found at `at`, when `replaced`.
    pub(crate) fn constant(at: FoundConst, replaced: u32) -> Site {
        let (key, ptr) = match at {
            FoundConst::Builtin(v) => (BUILTIN, v as usize),
            FoundConst::Own(i) => (FUNCTION, i as usize),
        };
        Site {
            key,
            scope: replaced,
            ptr,
        }
    }

    /// Where the constant of the site of a [`Instr::FetchConst`] is.
    #[inline(always)]
    pub(crate) fn found_const(self, replaced: u32) -> Option<FoundConst> {
        match self.key {
            _ if self.scope != replaced => None,
            BUILTIN => Some(FoundConst::Builtin(self.ptr as *const Value)),
            FUNCTION => Some(FoundConst::Own(self.ptr as u32)),
            _ => None,
        }
    }

    /// The site of an `InitCall` that found its function.
    pub(crate) const fn checked() -> Site {
        Site { key: 1, ..EMPTY }
    }

    #[inline(always)]
    pub(crate) fn is_empty(self) -> bool {
        self.key == 0
    }

    /// [`Site::read_slot`] for the site of a store.
    #[inline(always)]
    pub(crate) fn write_target(
        self,
        cls: ClassId,
        scope: Option<ClassId>,
    ) -> Option<&'static PropTarget> {
        // SAFETY: such a site, with a key.
        self.knows(cls, scope)
            .then(|| unsafe { &*(self.ptr as *const PropTarget) })
    }
}

/// Class operands. A site is filled only once the instruction went through
/// with nothing to report: the class is declared, its constants are evaluated
/// and the member is visible from the scope.
impl Vm {
    #[inline(always)]
    fn class_site(site: &Cell<Site>, f: &Frame, class: ClassRef) -> Option<usize> {
        let s = site.get();
        let key = class_key(class, f.called_class)?;
        (s.key == key && s.scope == scope_key(f.defining_class)).then_some(s.ptr)
    }

    fn set_class_site(&self, top: usize, site: &Cell<Site>, class: ClassRef, ptr: usize) {
        let f = &self.stack[top];
        if let Some(key) = class_key(class, f.called_class) {
            site.set(Site {
                key,
                scope: scope_key(f.defining_class),
                ptr,
            });
        }
    }

    /// The static property an instruction of the frame `f` knows.
    #[inline(always)]
    pub(crate) fn static_at_site<'a>(
        site: &Cell<Site>,
        f: &'a Frame,
        class: ClassRef,
    ) -> Option<&'a RefCell<Value>> {
        let p = Self::class_site(site, f, class)?;
        // SAFETY: the class holds the cell. It goes with the VM, or while it
        // is linked, which empties the sites.
        Some(unsafe { &*(p as *const RefCell<Value>) })
    }

    pub(crate) fn remember_static_prop(
        &self,
        top: usize,
        site: &Cell<Site>,
        class: ClassRef,
        cell: &std::rc::Rc<RefCell<Value>>,
    ) {
        self.set_class_site(top, site, class, std::rc::Rc::as_ptr(cell) as usize);
    }

    /// The class constant an instruction of the frame `f` knows.
    #[inline(always)]
    pub(crate) fn const_at_site(
        &self,
        site: &Cell<Site>,
        f: &Frame,
        class: ClassRef,
    ) -> Option<&Value> {
        let p = Self::class_site(site, f, class)?;
        let (cls, at) = (p >> 32, p as u32 as usize);
        Some(&self.classes[cls].constants[at].value)
    }

    pub(crate) fn remember_const(
        &self,
        top: usize,
        site: &Cell<Site>,
        class: ClassRef,
        cls: ClassId,
        name: &[u8],
    ) {
        if let Some(at) = self.classes[cls as usize].constants.get_index_of(name) {
            self.set_class_site(top, site, class, (cls as usize) << 32 | at);
        }
    }

    /// What a `new` of the frame `f` makes, when it did before.
    #[inline(always)]
    pub(crate) fn new_at_site(
        site: &Cell<Site>,
        f: &Frame,
        class: ClassRef,
    ) -> Option<&'static NewTarget> {
        // SAFETY: a `new`'s site, with a key.
        Self::class_site(site, f, class).map(|p| unsafe { &*(p as *const NewTarget) })
    }

    pub(crate) fn remember_new(
        &self,
        top: usize,
        site: &Cell<Site>,
        class: ClassRef,
        t: &'static NewTarget,
    ) {
        self.set_class_site(top, site, class, std::ptr::from_ref(t) as usize);
    }

    /// Whether the object, or what else is no reference and no closure, `v`
    /// is an instance of the class that the site knows its operand names.
    #[inline(always)]
    pub(crate) fn instance_at_site(
        &self,
        site: &Cell<Site>,
        scope: Option<ClassId>,
        v: &Value,
    ) -> Option<bool> {
        let s = site.get();
        if s.key == 0 || s.scope != scope_key(scope) {
            return None;
        }
        let cls = match v {
            Value::Object(h) => h.borrow().class,
            Value::Undef | Value::Ref(_) | Value::Closure(_) => return None,
            _ => return Some(false),
        };
        if s.key == cls.wrapping_add(1) {
            return Some(s.ptr & 1 != 0);
        }
        let named = (s.ptr >> 1) as ClassId;
        Some(self.remember_instance(site, scope, cls, named))
    }

    /// Whether a `cls` is a `named`, which the operand names from `scope`
    /// (any but `static`, which another call may change).
    #[inline(never)]
    pub(crate) fn remember_instance(
        &self,
        site: &Cell<Site>,
        scope: Option<ClassId>,
        cls: ClassId,
        named: ClassId,
    ) -> bool {
        let is = self.classes[cls as usize].ancestors.contains(&named);
        site.set(Site {
            key: cls + 1,
            scope: scope_key(scope),
            ptr: (named as usize) << 1 | usize::from(is),
        });
        is
    }
}

/// A declared property that stores may reach without the full path: neither
/// it nor its class has hooks or handlers for them.
pub(crate) struct PropTarget {
    pub(crate) at: usize,
    pub(crate) guard: Guard,
    pub(crate) ty: Option<std::rc::Rc<TypeHint>>,
    pub(crate) mask: TypeMask,
}

/// A class that `new` makes objects of.
pub(crate) struct NewTarget {
    pub(crate) class: ClassId,
    /// Its constructor. (Who may call it is the site's scope's question.)
    pub(crate) ctor: Option<&'static Target>,
    /// Its objects go on the destructor list ([`Vm::track_destructible`]).
    pub(crate) tracked: bool,
    /// Its objects record where they are made.
    pub(crate) throwable: bool,
}

/// A builtin that sites call, with its stub signature.
pub(crate) struct BuiltinTarget {
    pub(crate) b: &'static builtins::Builtin,
    pub(crate) sig: Option<&'static signatures::Func>,
    /// How it runs on the argument window of such a call.
    pub(crate) on_window: Option<OnWindow>,
}

/// What a call by name (`Call`, `CallV`) runs.
#[derive(Clone, Copy)]
pub(crate) enum CallTarget {
    /// The bool: the call's result is unused.
    User(&'static Target, bool),
    Builtin(&'static BuiltinTarget),
}

thread_local! {
    /// The builtins that calls ran on this thread, by the address of the
    /// builtin and what else [`OnWindow`] depends on ([`Vm::builtin_target`]).
    /// All of it comes from the process's tables, so it serves every request.
    static BUILTINS: RefCell<rustc_hash::FxHashMap<(usize, u32), &'static BuiltinTarget>> =
        RefCell::default();
}

/// The target [`BUILTINS`] has for `key`, or else what `make` gives.
fn known_builtin(
    key: (usize, u32),
    make: impl FnOnce() -> BuiltinTarget,
) -> &'static BuiltinTarget {
    if let Some(t) = BUILTINS.with_borrow(|l| l.get(&key).copied()) {
        return t;
    }
    rhp_values::mem::uncounted(|| {
        let t: &'static BuiltinTarget = Box::leak(Box::new(make()));
        BUILTINS.with_borrow_mut(|l| l.insert(key, t));
        t
    })
}

/// The sites of one body.
type Body = &'static [Cell<Site>];

/// The VM's run-time caches. The references in it are to its own
/// allocations, freed when it is dropped: "static" means as long as the VM.
#[derive(Default)]
pub(crate) struct Sites {
    bodies: rustc_hash::FxHashMap<u64, Body>,
    /// Those of the include and eval `{main}`s that run, innermost last.
    includes: Vec<Body>,
    /// By the class a method runs as and the address of the proto, which
    /// the target keeps alive.
    targets: rustc_hash::FxHashMap<(u32, usize), &'static Target>,
    /// By class and slot.
    props: rustc_hash::FxHashMap<(ClassId, usize), &'static PropTarget>,
    /// By a closure's number: its body in the class it was last bound to.
    closures: Vec<Option<&'static Target>>,
    /// The method calls found last ([`Vm::find_method`]), for the sites that
    /// meet one class after another: [`KNOWN`] entries, or none yet.
    known: Vec<Option<KnownMethod>>,
    /// The callable strings met last ([`Vm::known_name`]): [`KNOWN_NAMES`]
    /// entries, or none yet.
    names: Vec<Option<KnownName>>,
    /// Stores that met another class than their site remembers.
    misses: u8,
    /// By class.
    news: Vec<Option<&'static NewTarget>>,
}

/// How many method calls [`Sites::known`] holds.
const KNOWN: usize = 256;

/// What a call of `name` from `scope` runs on an object of `class`. (The
/// name is held, so its address stays its own.)
struct KnownMethod {
    name: PhpStr,
    class: ClassId,
    scope: u32,
    target: &'static Target,
}

impl KnownMethod {
    #[inline(always)]
    fn at(name: &PhpStr, class: ClassId) -> usize {
        (name.hash_value() as usize ^ (class as usize).wrapping_mul(0x9e5)) % KNOWN
    }
}

/// How many callables [`Sites::names`] holds.
const KNOWN_NAMES: usize = 256;

/// What a callable string runs.
#[derive(Clone, Copy)]
pub(crate) enum NameTarget {
    /// A user function, or a static method with its called class.
    User(&'static Target, Option<ClassId>),
    Builtin(&'static builtins::Builtin),
}

/// A callable string, and what it runs in the class `scope`. (The string is
/// held, so its address stays its own.)
pub(crate) struct KnownName {
    name: PhpStr,
    scope: u32,
    what: NameTarget,
}

impl KnownName {
    pub(crate) fn new(name: PhpStr, scope: Option<ClassId>, what: NameTarget) -> KnownName {
        KnownName {
            name,
            scope: scope_key(scope),
            what,
        }
    }

    #[inline(always)]
    fn at(name: &PhpStr) -> usize {
        name.hash_value() as usize % KNOWN_NAMES
    }
}

fn new_body(n: SiteIdx) -> Body {
    Box::leak(vec![Cell::new(EMPTY); n as usize].into_boxed_slice())
}

/// # Safety
/// `p` came from `Box::leak` and is not used again.
unsafe fn free<T: ?Sized>(p: &'static T) {
    drop(Box::from_raw(std::ptr::from_ref(p).cast_mut()));
}

impl Drop for Sites {
    fn drop(&mut self) {
        rhp_values::mem::uncounted(|| {
            // SAFETY: all were leaked by this module; the VM is going, and
            // its frames, which refer to them, went before.
            unsafe {
                self.bodies.drain().for_each(|(_, b)| free(b));
                self.includes.drain(..).for_each(|b| free(b));
                self.targets.drain().for_each(|(_, t)| free(t));
                self.props.drain().for_each(|(_, t)| free(t));
                self.news.drain(..).flatten().for_each(|t| free(t));
            }
            self.bodies = Default::default();
            self.includes = Vec::new();
            self.targets = Default::default();
            self.props = Default::default();
            self.closures = Vec::new();
            self.news = Vec::new();
        });
    }
}

impl Vm {
    /// The sites of the body frame `top` runs, from its first instruction.
    #[inline(never)]
    pub(crate) fn frame_sites(&mut self, top: usize) -> *const Cell<Site> {
        let f = &self.stack[top];
        let p = if f.include_kind().is_some() && f.proto.num_sites > 0 {
            let n = f.proto.num_sites;
            let body = self.mem.uncounted(|| {
                let b = new_body(n);
                self.sites.includes.push(b);
                b
            });
            body.as_ptr()
        } else {
            let proto = f.proto.clone();
            self.body_sites(&proto)
        };
        self.stack[top].sites = p;
        p
    }

    /// The sites of `proto`, made when it is first met.
    fn body_sites(&mut self, proto: &FunctionProto) -> *const Cell<Site> {
        if proto.num_sites == 0 {
            return std::ptr::NonNull::dangling().as_ptr();
        }
        let id = proto.cache_id.get();
        let bodies = &mut self.sites.bodies;
        if let Some(b) = bodies.get(&id) {
            return b.as_ptr();
        }
        let b = self.mem.uncounted(|| {
            let b = new_body(proto.num_sites);
            bodies.insert(id, b);
            b
        });
        b.as_ptr()
    }

    /// `frame` is gone from the stack: an include's or eval's sites go too,
    /// as nothing runs that `{main}` again.
    pub(crate) fn free_include_sites(&mut self, frame: &Frame) {
        if frame.include_kind().is_some() && frame.proto.num_sites > 0 && !frame.sites.is_null() {
            let l = &mut self.sites.includes;
            if let Some(i) = l.iter().rposition(|b| b.as_ptr() == frame.sites) {
                let b = l.remove(i);
                // SAFETY: only the frame pointed to them.
                self.mem.uncounted(|| unsafe { free(b) });
            }
        }
    }

    /// A class id is about to name another class: nothing may remember it.
    /// (Running frames keep their pointers: the sites stay, emptied.)
    pub(crate) fn flush_sites(&mut self) {
        let s = &self.sites;
        for b in s.bodies.values().chain(&s.includes) {
            b.iter().for_each(|c| c.set(EMPTY));
        }
        s.targets.values().for_each(|t| t.forget_classes());
        self.sites.known.iter_mut().for_each(|k| *k = None);
        self.sites.names.iter_mut().for_each(|k| *k = None);
        let props = std::mem::take(&mut self.sites.props);
        let news = std::mem::take(&mut self.sites.news);
        // SAFETY: only the sites pointed to them: whoever has one copies what
        // it needs before PHP code may run (`Vm::new_construct`).
        self.mem.uncounted(|| unsafe {
            props.into_values().for_each(|t| free(t));
            news.into_iter().flatten().for_each(|t| free(t));
        });
    }

    /// What `new` needs to know of the class `cls`, which can have objects.
    #[inline(always)]
    pub(crate) fn new_target(&mut self, cls: ClassId) -> &'static NewTarget {
        match self.sites.news.get(cls as usize) {
            Some(Some(t)) => t,
            _ => self.make_new_target(cls),
        }
    }

    #[cold]
    #[inline(never)]
    fn make_new_target(&mut self, cls: ClassId) -> &'static NewTarget {
        let ctor = self
            .lookup_method(cls, b"__construct")
            .map(|m| self.target(&m.unit_fn(), Some(m.defining_class)));
        let (tracked, throwable) = (self.is_destructible(cls), self.is_throwable(cls));
        let news = &mut self.sites.news;
        self.mem.uncounted(|| {
            let t: &'static NewTarget = Box::leak(Box::new(NewTarget {
                class: cls,
                ctor,
                tracked,
                throwable,
            }));
            if news.len() <= cls as usize {
                news.resize(cls as usize + 1, None);
            }
            news[cls as usize] = Some(t);
            t
        })
    }

    /// Whether the site of a store is to remember the class just met. One
    /// that knows another does so only now and then: finding the
    /// [`PropTarget`] pays when the class comes again, not where many take
    /// turns.
    #[inline(always)]
    pub(crate) fn store_site_learns(&mut self, site: &Cell<Site>) -> bool {
        self.sites.misses = self.sites.misses.wrapping_add(1);
        site.get().is_empty() || self.sites.misses.is_multiple_of(8)
    }

    /// What sites that store to slot `at` of the class `cls` point to.
    pub(crate) fn prop_target(&mut self, cls: ClassId, at: usize) -> &'static PropTarget {
        if let Some(t) = self.sites.props.get(&(cls, at)) {
            return t;
        }
        let pe = &self.classes[cls as usize].props[at];
        let props = &mut self.sites.props;
        self.mem.uncounted(|| {
            let t: &'static PropTarget = Box::leak(Box::new(PropTarget {
                at,
                guard: Guard::of(pe),
                ty: pe.ty.clone(),
                mask: TypeMask::new(pe.ty.as_deref()),
            }));
            props.insert((cls, at), t);
            t
        })
    }

    /// What sites that call `f`, as a method of `class`, point to.
    pub(crate) fn target(&mut self, f: &UnitFn, class: Option<ClassId>) -> &'static Target {
        let key = (scope_key(class), std::rc::Rc::as_ptr(&f.proto) as usize);
        if let Some(t) = self.sites.targets.get(&key) {
            return t;
        }
        let sites = self.body_sites(&f.proto);
        let range = match f.proto.is_internal() {
            true => self.internal_arg_counts(&f.proto, class).map(|c| c.2),
            false => None,
        };
        let plain = class.filter(|_| f.proto.is_internal()).and_then(|c| {
            builtins::plain_method(self.class(c).name.as_bytes(), f.proto.name.as_bytes())
        });
        let targets = &mut self.sites.targets;
        self.mem.uncounted(|| {
            let t = Target::new(f.clone(), class, sites, range, plain);
            let t: &'static Target = Box::leak(Box::new(t));
            targets.insert(key, t);
            t
        })
    }

    /// The body of the closure `cd` in the class it is bound to.
    #[inline(always)]
    pub(crate) fn closure_target(&mut self, cd: &ClosureData) -> &'static Target {
        match self.sites.closures.get(cd.fnidx as usize) {
            Some(Some(t)) if t.class == cd.bound_class => t,
            _ => self.find_closure_target(cd),
        }
    }

    #[inline(never)]
    fn find_closure_target(&mut self, cd: &ClosureData) -> &'static Target {
        let at = cd.fnidx as usize;
        let f = self.closures[at].clone();
        let t = self.target(&f, cd.bound_class);
        let list = &mut self.sites.closures;
        if list.len() <= at {
            self.mem.uncounted(|| list.resize(at + 1, None));
        }
        list[at] = Some(t);
        t
    }

    /// Remember `t`, with `bits`, at `site`, the call frame `top` is at.
    fn remember(&self, top: usize, site: &Cell<Site>, key: u32, t: &'static Target, bits: usize) {
        let old = site.get();
        let discards = if old.key != 0 {
            // (It is the same call.)
            old.ptr & DISCARDS
        } else if self.frame_at_discarded_call(top) {
            DISCARDS
        } else {
            0
        };
        site.set(Site {
            key,
            scope: scope_key(self.stack[top].defining_class),
            ptr: std::ptr::from_ref(t) as usize | discards | bits,
        });
    }

    /// What the call by name that frame `top` is at runs. A site keeps what
    /// it resolved to for the request, also when a function that a call in a
    /// namespace would have found first is declared later.
    #[inline(always)]
    pub(crate) fn call_target(
        &mut self,
        top: usize,
        site: &Cell<Site>,
        proto: &FunctionProto,
        name: NIdx,
        fallback: NIdx,
    ) -> Result<CallTarget, Thrown> {
        let s = site.get();
        // SAFETY: `ptr` is what `key` says, and lives as long as the VM.
        match s.key {
            FUNCTION => {
                let (t, discards) = unsafe { s.target() };
                Ok(CallTarget::User(t, discards))
            }
            BUILTIN => Ok(CallTarget::Builtin(unsafe {
                &*(s.ptr as *const BuiltinTarget)
            })),
            _ => self.resolve_call(top, site, proto, name, fallback),
        }
    }

    /// Tries the (possibly namespaced) `name`, then `fallback` (the global
    /// name) if set, against user functions; a builtin is looked up under
    /// the last name tried.
    #[cold]
    #[inline(never)]
    fn resolve_call(
        &mut self,
        top: usize,
        site: &Cell<Site>,
        proto: &FunctionProto,
        name: NIdx,
        fallback: NIdx,
    ) -> Result<CallTarget, Thrown> {
        let names = &proto.names;
        let primary = names[name as usize].as_bytes().to_ascii_lowercase();
        let (user, fname) = match self.fn_names.get(&primary) {
            Some(&i) => (Some(i), primary),
            None if fallback != NO_NAME => {
                let global = names[fallback as usize].as_bytes().to_ascii_lowercase();
                (self.fn_names.get(&global).copied(), global)
            }
            None => (None, primary),
        };
        let Ok(user) = Self::engine_helper_call(proto, user, &fname) else {
            return Err(undefined_function(&names[name as usize]));
        };
        if let Some(reason) = builtins::is_refused(std::str::from_utf8(&fname).unwrap_or("")) {
            let shown = String::from_utf8_lossy(&fname).into_owned();
            return Err(Thrown::unsupported(format!("{shown}()"), reason));
        }
        if let Some(i) = user {
            let f = self.functions[i].clone();
            let t = self.target(&f, None);
            self.remember(top, site, FUNCTION, t, 0);
            let discards = self.frame_at_discarded_call(top);
            return Ok(CallTarget::User(t, discards));
        }
        let Some(b) = builtins::lookup_lc(std::str::from_utf8(&fname).unwrap_or("")) else {
            return Err(undefined_function(&names[name as usize]));
        };
        let t = self.builtin_target(top, proto, b, &fname);
        site.set(Site {
            key: BUILTIN,
            scope: 0,
            ptr: std::ptr::from_ref(t) as usize,
        });
        Ok(CallTarget::Builtin(t))
    }

    /// The function a call by name will run has to exist before its
    /// arguments run; `shown` is the name the error gives.
    #[cold]
    #[inline(never)]
    pub(crate) fn callee_exists(
        &self,
        proto: &FunctionProto,
        name: NIdx,
        fallback: NIdx,
        shown: NIdx,
    ) -> Result<(), Thrown> {
        let names = &proto.names;
        let found = [name, fallback]
            .into_iter()
            .filter(|&n| n != NO_NAME)
            .any(|n| {
                let lc = names[n as usize].as_bytes().to_ascii_lowercase();
                let user = self.fn_names.get(&lc).copied();
                match Self::engine_helper_call(proto, user, &lc) {
                    Ok(Some(_)) => true,
                    Ok(None) => {
                        std::str::from_utf8(&lc).is_ok_and(|n| builtins::lookup_lc(n).is_some())
                    }
                    Err(()) => false,
                }
            });
        if !found {
            return Err(undefined_function(&names[shown as usize]));
        }
        Ok(())
    }

    /// What the site of the call of `b` that frame `top` is at points to.
    fn builtin_target(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        b: &'static builtins::Builtin,
        name: &[u8],
    ) -> &'static BuiltinTarget {
        let internal = self.is_internal_frame(top);
        // (The engine's calls with no function of the prelude running have
        // rules of their own.)
        let engine = internal && proto.flags.contains(ProtoFlags::SHUTDOWN_SCOPE);
        let call = match proto.code.get(self.stack[top].pc().wrapping_sub(1)) {
            Some(&Instr::Call { argc, flags, .. }) if !engine => {
                let key = (u32::from(argc) + 1) << 8 | u32::from(flags.bits());
                Some(((argc, flags), key | u32::from(internal) << 31))
            }
            _ => None,
        };
        let key = (std::ptr::from_ref(b) as usize, call.map_or(0, |c| c.1));
        known_builtin(key, || {
            let sig = signatures::function(name);
            let on_window = call.and_then(|(c, _)| OnWindow::of(b, sig, c, internal));
            BuiltinTarget { b, sig, on_window }
        })
    }

    /// How the callback `b` runs with `argc` arguments (see
    /// [`OnWindow::of_callback`]).
    pub(crate) fn callback_builtin(
        &mut self,
        b: &'static builtins::Builtin,
        argc: usize,
        direct: bool,
        unused: bool,
    ) -> &'static BuiltinTarget {
        let argc = argc.min(u16::MAX as usize) as u16;
        let flags = if unused {
            CallFlags::RESULT_UNUSED
        } else {
            CallFlags::default()
        };
        let bits = 1 << 30 | u32::from(direct) << 29 | u32::from(unused);
        let key = (
            std::ptr::from_ref(b) as usize,
            (u32::from(argc) + 1) << 8 | bits,
        );
        known_builtin(key, || {
            let sig = signatures::function(b.name.as_bytes());
            let on_window = OnWindow::of_callback(b, sig, (argc, flags), direct);
            BuiltinTarget { b, sig, on_window }
        })
    }

    /// What `name` as a callable runs in the class `scope`, if it was asked
    /// before.
    #[inline]
    pub(crate) fn known_name(&self, name: &PhpStr, scope: Option<ClassId>) -> Option<NameTarget> {
        let k = self.sites.names.get(KnownName::at(name))?.as_ref()?;
        (k.name.ptr_eq(name) && k.scope == scope_key(scope)).then_some(k.what)
    }

    pub(crate) fn know_name(&mut self, k: KnownName) {
        let list = &mut self.sites.names;
        if list.is_empty() {
            self.mem
                .uncounted(|| list.resize_with(KNOWN_NAMES, || None));
        }
        let at = KnownName::at(&k.name);
        list[at] = Some(k);
    }

    /// What a call of `name` from `scope` runs on an object of `cls`, if a
    /// call met it before.
    #[inline]
    pub(crate) fn known_method(
        &self,
        cls: ClassId,
        name: &PhpStr,
        scope: Option<ClassId>,
    ) -> Option<&'static Target> {
        let k = self.sites.known.get(KnownMethod::at(name, cls))?.as_ref()?;
        (k.name.ptr_eq(name) && k.class == cls && k.scope == scope_key(scope)).then_some(k.target)
    }

    /// Remember for [`Vm::known_method`] that it runs `target`, which has a
    /// `$this`.
    pub(crate) fn know_method(
        &mut self,
        class: ClassId,
        name: &PhpStr,
        scope: Option<ClassId>,
        target: &'static Target,
    ) {
        let list = &mut self.sites.known;
        if list.is_empty() {
            self.mem.uncounted(|| list.resize_with(KNOWN, || None));
        }
        list[KnownMethod::at(name, class)] = Some(KnownMethod {
            name: name.clone(),
            class,
            scope: scope_key(scope),
            target,
        });
    }

    /// The method that `$o->m()` run by the frame `f` calls on an object of
    /// class `cls`, if the site knows it.
    #[inline(always)]
    pub(crate) fn method_target(
        site: &Cell<Site>,
        f: &Frame,
        cls: ClassId,
    ) -> Option<(&'static Target, bool)> {
        let s = site.get();
        if s.key != cls.wrapping_add(1) || s.scope != scope_key(f.defining_class) {
            return None;
        }
        // SAFETY: a method call's site, with a key.
        Some(unsafe { s.target() })
    }

    /// [`Vm::method_target`] for a site that knows none for `cls`: look the
    /// method up and let the site remember it. `None` for what a site can't
    /// remember, and for a call that fails.
    #[inline(never)]
    pub(crate) fn find_method(
        &mut self,
        top: usize,
        site: &Cell<Site>,
        (h, cls): (&ObjectHandle, ClassId),
        name: NIdx,
    ) -> Option<(&'static Target, bool)> {
        let f = &self.stack[top];
        let key = &f.proto.names[name as usize];
        if let Some(t) = self.known_method(cls, key, f.defining_class) {
            self.remember(top, site, cls + 1, t, 0);
            // SAFETY: just set.
            return Some(unsafe { site.get().target() });
        }
        let mut checked = false;
        // The check asks the object each time, unless the class has php's
        // own constructor: then only newInstanceWithoutConstructor() makes
        // an object it refuses, which a site that knows the class misses.
        if let Some(check) = self.method_check(cls, f.defining_class) {
            let user_ctor = self
                .lookup_method(cls, b"__construct")
                .is_some_and(|m| !self.is_internal_class(m.defining_class));
            if user_ctor || check(self, h).is_err() {
                return None;
            }
            checked = true;
        }
        let m = match self.get_method_by(cls, key.as_bytes(), Some(key), f.defining_class) {
            Ok(Some(Found::Method(m))) => m,
            _ => return None,
        };
        // (A static method gets no `$this`. A generator's methods are the
        // engine's while it lives.)
        if m.is_static || self.class(cls).name.as_bytes() == b"Generator" {
            return None;
        }
        let known = (!checked && !m.proto.is_internal()).then(|| (key.clone(), f.defining_class));
        let t = self.target(&m.unit_fn(), Some(m.defining_class));
        if !t.has_this() {
            return None;
        }
        if let Some((name, scope)) = known {
            self.know_method(cls, &name, scope, t);
        }
        self.remember(top, site, cls + 1, t, 0);
        // SAFETY: just set.
        Some(unsafe { site.get().target() })
    }

    /// The method that `C::m()` run by the frame `f` calls, with its `$this`
    /// and called class, if the site knows it.
    #[inline(always)]
    pub(crate) fn static_target(
        site: &Cell<Site>,
        f: &Frame,
        class: ClassRef,
    ) -> Option<(&'static Target, bool, This, ClassId)> {
        let s = site.get();
        if s.key == 0 || s.scope != scope_key(f.defining_class) {
            return None;
        }
        let cls = s.key - 1;
        // SAFETY: a static call's site, with a key.
        let (t, discards) = unsafe { s.target() };
        if let ClassRef::StaticClass = class {
            if f.called_class != Some(cls) {
                return None;
            }
        }
        if s.ptr & STATIC == 0 {
            // `parent::m()`: the caller's `$this`.
            let this = &f.regs[f.proto.this_cv? as usize];
            return match this {
                Value::Object(h) if h.borrow().class == cls => {
                    Some((t, discards, This::Copy(this), cls))
                }
                _ => None,
            };
        }
        let called = match class {
            ClassRef::SelfClass | ClassRef::ParentClass => f.called_class.unwrap_or(cls),
            _ => cls,
        };
        Some((t, discards, This::None, called))
    }

    /// Let the site of the static call that frame `top` is at remember `m`,
    /// found in the class `cls` that `class` named, with its `$this` and
    /// called class.
    #[inline(never)]
    pub(crate) fn remember_static(
        &mut self,
        top: usize,
        site: &Cell<Site>,
        (class, cls): (ClassRef, ClassId),
        m: &ResolvedMethod,
        (this, called): (Option<&ObjectHandle>, ClassId),
    ) {
        let key = match (class, this) {
            // (Its class may be another next time.)
            (ClassRef::Dynamic(_), _) => return,
            (_, Some(_)) | (ClassRef::StaticClass, None) => called + 1,
            _ => cls + 1,
        };
        // (A trait's method is deprecated each time.)
        if m.is_static != this.is_none()
            || self.class(m.defining_class).kind == rhp_values::ClassKind::Trait
        {
            return;
        }
        let t = self.target(&m.unit_fn(), Some(m.defining_class));
        if !m.is_static && !t.has_this() {
            return;
        }
        let bits = if m.is_static { STATIC } else { 0 };
        self.remember(top, site, key, t, bits);
    }
}
