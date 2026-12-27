//! rhp runtime value model — the zval analogue.
//!
//! Storage, PHP key/number normalization rules and the operators on values
//! ([`ops`]). No AST. Everything here is owned and
//! `'static`: the arena holds the AST, the runtime holds owned copies.
//!
//! See `docs/design/value-model.md` for the full rationale.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub mod array;
pub mod conv;
pub mod fmt;
pub mod gc;
pub mod handles;
pub mod mem;
pub mod ops;
mod phpstr;
pub mod props;
pub mod stack;
pub mod text;
pub mod thrown;

pub use array::{ArrayData, PhpArray};
pub use handles::{alloc_object_id, release_object_id};
pub use phpstr::{PhpStr, StrBuilder, StrBytes, StrMut};
pub use props::{PropLayout, PropTable};
pub use thrown::Thrown;

// php's error levels (Zend/zend_errors.h).
pub const E_ERROR: i64 = 1;
pub const E_WARNING: i64 = 2;
pub const E_PARSE: i64 = 4;
pub const E_NOTICE: i64 = 8;
pub const E_CORE_ERROR: i64 = 16;
pub const E_CORE_WARNING: i64 = 32;
pub const E_COMPILE_ERROR: i64 = 64;
pub const E_COMPILE_WARNING: i64 = 128;
pub const E_USER_ERROR: i64 = 256;
pub const E_USER_WARNING: i64 = 512;
pub const E_USER_NOTICE: i64 = 1024;
pub const E_STRICT: i64 = 2048;
pub const E_RECOVERABLE_ERROR: i64 = 4096;
pub const E_DEPRECATED: i64 = 8192;
pub const E_USER_DEPRECATED: i64 = 16384;
/// Every level but E_STRICT (php 8.4+).
pub const E_ALL: i64 = 30719;

/// The runtime value. Owned, cheaply cloneable, `'static`.
///
/// Two sharing disciplines, kept strictly separate:
/// - value types with copy-on-write (`Str`, `Array`): `Rc<T>` + `make_mut`.
/// - handle/reference types (`Object`, `Ref`): `Rc<RefCell<T>>` (aliasing).
///
/// The tag has a word of its own, so that a value is two of them to the
/// compiler (with a byte it moves the 15 others in overlapping pieces).
#[repr(u64)]
pub enum Value {
    /// An undefined variable slot (php's IS_UNDEF): a CV never assigned or
    /// unset, or a symbol-table cell in that state. Only variable slots hold
    /// it; it is never a value. Cloning gives `Null`, so a copy read out of
    /// an undefined slot is null and the marker cannot escape into values;
    /// the reads that warn check the slot itself (see `rhp_vm` `reg_r`).
    /// First, so that it and the scalars are one range of tags.
    Undef,
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(PhpStr),
    Array(PhpArray),
    Object(ObjectHandle),
    /// A PHP reference (`&`): an aliased slot. Not a PHP *type* — an internal
    /// marker that a slot is shared. See value-model.md §4.
    Ref(PhpRef),
    /// A closure / arrow function. Holds captured values + the proto index
    /// (the compiled proto lives in the VM, so this crate stays below bytecode).
    Closure(ClosureHandle),
    /// A resource (stream, …): an opaque id + type name. The actual stream state
    /// (buffers, file handles, the stdout/stderr target) lives in the VM, keyed
    /// by this id, so this crate stays I/O-free.
    Resource(ResourceHandle),
}

impl Value {
    /// Which variant it is, counted from `Undef`.
    #[inline(always)]
    pub fn tag(&self) -> u64 {
        // SAFETY: `repr(u64)` puts the discriminant first.
        unsafe { *std::ptr::from_ref(self).cast::<u64>() }
    }
}

impl Clone for Value {
    #[inline(always)]
    fn clone(&self) -> Value {
        if let Value::Undef = self {
            return Value::Null;
        }
        self.copy_slot()
    }
}

/// A resource value's identity: an id (shared with the VM's resource table) and
/// its php type name (e.g. "stream").
pub struct ResourceData {
    pub id: u32,
    pub type_name: &'static str,
}

pub type ResourceHandle = Rc<ResourceData>;

thread_local! {
    /// Ids of stream resources whose last `Value` reference was dropped. The
    /// VM drains this and frees the backing stream (php's refcount-0 resource
    /// destructor: closes the descriptor, releases flock locks, flushes).
    static DROPPED_STREAMS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// Whether that list has any: the VM looks before every builtin call.
    static ANY_DROPPED: Cell<bool> = const { Cell::new(false) };
}

/// Whether [`take_dropped_streams`] would give any.
pub fn dropped_streams_flag() -> &'static Cell<bool> {
    ANY_DROPPED.with(|f| {
        // SAFETY: a `const`-initialised thread-local without a destructor
        // stays valid, at a fixed address, until the thread exits; the
        // engine using it is tied to this thread.
        unsafe { &*(f as *const Cell<bool>) }
    })
}

/// Forget queued stream drops (a new engine on this thread: resource ids
/// restart, so a stale id would free the new request's stream).
pub fn reset_dropped_streams() {
    let _ = DROPPED_STREAMS.try_with(|q| {
        if let Ok(mut q) = q.try_borrow_mut() {
            q.clear();
            ANY_DROPPED.set(false);
        }
    });
}

impl Drop for ResourceData {
    fn drop(&mut self) {
        // Streams, their contexts, processes and filter buckets are freed on
        // their last reference (php's refcount-0 resource destructors); other
        // native resources live on.
        if matches!(
            self.type_name,
            "stream" | "stream-context" | "process" | "userfilter.bucket"
        ) {
            let id = self.id;
            let _ = DROPPED_STREAMS.try_with(|q| {
                if let Ok(mut q) = q.try_borrow_mut() {
                    q.push(id);
                    ANY_DROPPED.set(true);
                }
            });
        }
    }
}

/// Put back what [`take_dropped_streams`] gave, before any dropped since.
pub fn requeue_dropped_streams(mut ids: Vec<u32>) {
    let _ = DROPPED_STREAMS.try_with(|q| {
        if let Ok(mut q) = q.try_borrow_mut() {
            ids.append(&mut q);
            *q = ids;
            ANY_DROPPED.set(!q.is_empty());
        }
    });
}

/// Whether [`take_dropped_streams`] would give any.
pub fn any_dropped_streams() -> bool {
    ANY_DROPPED.get()
}

/// Take the ids of stream resources released since the last call.
pub fn take_dropped_streams() -> Vec<u32> {
    DROPPED_STREAMS
        .try_with(|q| {
            let mut q = q.borrow_mut();
            ANY_DROPPED.set(false);
            std::mem::take(&mut *q)
        })
        .unwrap_or_default()
}

/// A closure's runtime state.
pub struct ClosureData {
    /// Index into the program's closure protos (resolved by the VM).
    pub fnidx: u32,
    /// Captured outer variables, in capture order (bound to CVs 0..n at call).
    /// `$this`, when bound, is captured here like any other variable.
    pub captures: Vec<Value>,
    /// Bound `$this` (for closures created in an instance method).
    pub bound_this: Option<ObjectHandle>,
    /// The class scope the closure was defined in (`self::`, private access).
    pub bound_class: Option<ClassId>,
    /// The late-static-binding scope (`static::`) at closure creation.
    pub bound_static: Option<ClassId>,
    /// A first-class callable (`strlen(...)`, `$o->m(...)`): calling this closure
    /// forwards its arguments to the wrapped callable value. `fnidx`/`captures`
    /// are unused when this is `Some`.
    pub wrapped: Option<Box<Value>>,
    /// The Closure object's handle ([`alloc_object_id`]).
    pub id: u32,
    /// The closure's own static variables, by name, once its body bound
    /// them (php copies a closure's static variables into each Closure
    /// object). Unbound ones still have their declared initial value.
    pub statics: ClosureStatics,
    /// php's IS_OBJ_WEAKLY_REFERENCED: a WeakReference or WeakMap holds
    /// this closure, so freeing it notifies them ([`set_weak_notify_hook`]).
    pub weakly_referenced: std::cell::Cell<bool>,
    /// In the cycle collector's root buffer (php's GC_INFO): a release of
    /// a buffered closure skips the buffer lookup. (Objects have no room
    /// for it: the slow path's `last` cache serves a repeated `$this`.)
    pub gc_buffered: std::cell::Cell<bool>,
}

/// What the op_array copy in each php Closure object has of its own: its
/// static variables, and possibly its run-time cache.
#[derive(Default)]
pub struct ClosureStatics {
    vars: RefCell<Vec<(PhpStr, PhpRef)>>,
    /// php's ZEND_ACC_HEAP_RT_CACHE: the Closure does not use the run-time
    /// cache shared by the closures of its declaration, because its scope
    /// is another one than the cache is for (or was, before a rebind).
    pub own_cache: std::cell::Cell<bool>,
}

impl std::ops::Deref for ClosureStatics {
    type Target = RefCell<Vec<(PhpStr, PhpRef)>>;

    fn deref(&self) -> &Self::Target {
        &self.vars
    }
}

impl ClosureStatics {
    fn with_vars(&self, vars: Vec<(PhpStr, PhpRef)>) -> Self {
        ClosureStatics {
            vars: RefCell::new(vars),
            own_cache: self.own_cache.clone(),
        }
    }

    /// The same static variables (php's fake closure).
    pub fn share(&self) -> Self {
        self.with_vars(self.vars.borrow().clone())
    }
}

impl ClosureData {
    /// A copy of the static variables' current values, for a new Closure
    /// made from this one (`bind`, `clone`: zend_array_dup).
    pub fn statics_copy(&self) -> ClosureStatics {
        let vars = self.statics.borrow();
        self.statics.with_vars(
            vars.iter()
                .map(|(k, v)| (k.clone(), Rc::new(RefCell::new(v.borrow().clone()))))
                .collect(),
        )
    }
}

impl Drop for ClosureData {
    fn drop(&mut self) {
        // zend_object_std_dtor: the weak references go first.
        if self.weakly_referenced.get() {
            weak_notify(self.id);
        }
        // What the closure holds is freed before its handle goes back.
        for v in &self.captures {
            gc::possible_root(v);
        }
        self.captures.clear();
        let vars = self.statics.vars.get_mut();
        if !vars.is_empty() {
            for (_, r) in std::mem::take(vars) {
                gc::possible_root(&Value::Ref(r));
            }
        }
        if let Some(this) = self.bound_this.take() {
            gc::possible_root(&Value::Object(this));
        }
        self.wrapped = None;
        gc::object_freed(self.id);
        release_object_id(self.id);
    }
}

pub type ClosureHandle = Rc<ClosureData>;

/// The object handle of an object or closure value (`spl_object_id`).
pub fn object_id(v: &Value) -> Option<u32> {
    match v {
        Value::Object(h) => Some(h.borrow().id),
        Value::Closure(c) => Some(c.id),
        _ => None,
    }
}

/// Interned class id; the class table lives in the engine, not the value.
pub type ClassId = u32;

/// Shared object handle (reference-handle semantics). Phase 7.
pub type ObjectHandle = Rc<RefCell<ObjectData>>;

/// A PHP reference: a shared, mutable value slot.
pub type PhpRef = Rc<RefCell<Value>>;

/// Object storage.
pub struct ObjectData {
    pub class: ClassId,
    pub id: u32,
    /// The properties (see [`ObjectData::props`]).
    properties: PropTable,
    /// Rarely used state: the native payload and the lazy object info.
    /// Boxed so that objects with neither pay a pointer.
    extra: Option<Box<ObjectExtra>>,
}

/// See [`ObjectData::payload`] and [`ObjectData::lazy`].
#[derive(Default)]
struct ObjectExtra {
    /// Native state (see [`Payload`]).
    native: Option<Payload>,
    /// Lazy object state (php's IS_OBJ_LAZY_* flags plus its
    /// `zend_lazy_object_info`).
    lazy: Option<LazyInfo>,
    /// php's IS_OBJ_WEAKLY_REFERENCED (see [`set_weak_notify_hook`]).
    weak: bool,
    /// HashTable iterators on the property table (foreach over the
    /// object): (id, position), kept on the same property by
    /// [`ObjectData::remove_prop`].
    iters: Vec<(u32, usize)>,
}

impl ObjectExtra {
    fn is_empty(&self) -> bool {
        self.native.is_none() && self.lazy.is_none() && !self.weak && self.iters.is_empty()
    }
}

/// A lazy object's state (Zend/zend_lazy_objects.c). php keeps the info in
/// a table keyed by handle; here it lives with the object, so it goes away
/// with it.
pub struct LazyInfo {
    /// php's object flags: [`LazyInfo::UNINIT`] and [`LazyInfo::PROXY`].
    /// Both are clear while the initializer runs (re-entrancy guard), which
    /// is when the info exists but the object is not lazy.
    pub obj_flags: u8,
    /// php's `zend_lazy_object_flags_t` (`STRATEGY_*`, `INITIALIZED`,
    /// `SKIP_*`).
    pub flags: u8,
    /// The initializer or factory (until a proxy is initialized).
    pub initializer: Value,
    /// The initializer as php's fcc resolved it, bound to the scope it was
    /// checked in (a `self::` or private name), when that differs.
    pub call: Option<Value>,
    /// An initialized proxy's real instance.
    pub instance: Option<ObjectHandle>,
    /// Storage keys of the declared slots still lazy (IS_PROP_LAZY).
    pub lazy_props: Vec<PhpStr>,
}

impl LazyInfo {
    pub const UNINIT: u8 = 1;
    pub const PROXY: u8 = 2;
    pub const STRATEGY_PROXY: u8 = 1 << 0;
    pub const STRATEGY_GHOST: u8 = 1 << 1;
    pub const INITIALIZED: u8 = 1 << 2;
    pub const SKIP_INITIALIZATION_ON_SERIALIZE: u8 = 1 << 3;
    pub const SKIP_DESTRUCTOR: u8 = 1 << 4;

    /// php keeps the initializer twice (the callable and its call info):
    /// releasing the first leaves a count, so the callable becomes a
    /// possible root just before it is freed (zend_lazy_object_info_dtor).
    pub fn release_initializer(init: &Value) {
        match init {
            Value::Closure(_) | Value::Object(_) => gc::check_possible_root(init),
            Value::Array(a) => {
                if let Some(o @ Value::Object(_)) = a.get(&ArrayKey::Int(0)) {
                    gc::possible_root(o);
                }
            }
            _ => {}
        }
    }
}

impl Drop for LazyInfo {
    fn drop(&mut self) {
        LazyInfo::release_initializer(&self.initializer);
    }
}

/// The native state an internal class keeps with each of its objects: what
/// php's extensions keep in the struct around `zend_object` (a libxml node,
/// a socket, a curl handle). Set by the builtin that creates the object,
/// read by builtins and object handlers with [`ObjectData::payload`], and
/// dropped with the object's storage, which makes the payload's `Drop`
/// php's `free_obj`: it runs once, when the last reference goes, with no
/// host, so it must not call into PHP (work that may, such as flushing to a
/// user stream, belongs in the class's `dtor_obj` handler).
///
/// Contract:
/// - The payload is the only owner of per-object native state: no table
///   keyed by object id or address. State that lives in the object moves
///   with it. (ext/xml also keeps weak references to its parsers, only to
///   break their cycles at the next request; see `ext/xml`.)
/// - Read it as an `Rc<T>` clone and release the object borrow before
///   calling into PHP or the host; mutate through a `Cell`/`RefCell` inside
///   `T`. A payload never holds a strong reference to its own object.
/// - `Rc<dyn Any>` because objects are `Rc` and stay on their VM's thread
///   (docs/design/libraries.md, Threading). Today's payloads are `!Send`
///   (`Cell`, `RefCell`, raw library pointers). If objects ever move
///   between threads, the alias becomes `Arc<dyn Any + Send + Sync>` and
///   every payload type changes with it: `Mutex` or atomics instead of
///   `Cell`/`RefCell`, and a `Send` wrapper for each library handle whose
///   library allows that.
pub type Payload = Rc<dyn std::any::Any>;

impl ObjectData {
    pub fn new(class: ClassId, id: u32, properties: PropTable) -> Self {
        ObjectData {
            class,
            id,
            properties,
            extra: None,
        }
    }

    /// The property table. Removing goes through
    /// [`ObjectData::remove_prop`], which keeps iterators in place.
    #[inline]
    pub fn props(&self) -> &PropTable {
        &self.properties
    }

    #[inline]
    pub fn props_mut(&mut self) -> &mut PropTable {
        &mut self.properties
    }

    /// Swap in a whole new table (lazy object reset and initialization),
    /// returning the old one. Iterators start over.
    pub fn replace_props(&mut self, props: PropTable) -> PropTable {
        std::mem::replace(&mut self.properties, props)
    }

    /// The lazy object state; `None` for ordinary objects.
    #[inline]
    pub fn lazy(&self) -> Option<&LazyInfo> {
        self.extra.as_deref()?.lazy.as_ref()
    }

    /// The lazy object state, mutably.
    #[inline]
    pub fn lazy_mut(&mut self) -> Option<&mut LazyInfo> {
        self.extra.as_deref_mut()?.lazy.as_mut()
    }

    /// Make the object lazy with `info`, returning the previous state.
    pub fn set_lazy(&mut self, info: LazyInfo) -> Option<LazyInfo> {
        self.extra
            .get_or_insert_with(Default::default)
            .lazy
            .replace(info)
    }

    /// Drop the lazy state (returned, to drop after the borrow ends).
    pub fn take_lazy(&mut self) -> Option<LazyInfo> {
        let extra = self.extra.as_deref_mut()?;
        let l = extra.lazy.take();
        if extra.is_empty() {
            self.extra = None;
        }
        l
    }

    /// php's zend_object_is_lazy (uninitialized, or a proxy).
    #[inline]
    pub fn is_lazy(&self) -> bool {
        self.lazy().is_some_and(|l| l.obj_flags != 0)
    }

    /// An uninitialized lazy object (`!zend_lazy_object_initialized`).
    #[inline]
    pub fn is_lazy_uninit(&self) -> bool {
        self.lazy()
            .is_some_and(|l| l.obj_flags & LazyInfo::UNINIT != 0)
    }

    /// An initialized lazy proxy's real instance.
    pub fn lazy_instance(&self) -> Option<ObjectHandle> {
        let l = self.lazy()?;
        if l.obj_flags == LazyInfo::PROXY {
            l.instance.clone()
        } else {
            None
        }
    }

    /// The object's native state, when it is a `T`.
    pub fn payload<T: std::any::Any>(&self) -> Option<Rc<T>> {
        self.extra.as_deref()?.native.clone()?.downcast::<T>().ok()
    }

    /// Whether the object carries native state.
    pub fn has_payload(&self) -> bool {
        self.extra.as_deref().is_some_and(|e| e.native.is_some())
    }

    /// Attach native state, returning the previous one. Drop that after the
    /// object borrow is released: its `Drop` may touch other objects.
    pub fn set_payload(&mut self, state: Payload) -> Option<Payload> {
        self.extra
            .get_or_insert_with(Default::default)
            .native
            .replace(state)
    }

    /// Mark the object weakly referenced (php's IS_OBJ_WEAKLY_REFERENCED):
    /// freeing it calls the weak notify hook. The flag stays set; a hook
    /// call for an object nothing refers to any more finds nothing.
    pub fn set_weakly_referenced(&mut self) {
        self.extra.get_or_insert_with(Default::default).weak = true;
    }

    /// Whether the object has native state, lazy info, iterators or the
    /// weakly referenced flag (a cheap test before looking for one).
    pub fn has_extra(&self) -> bool {
        self.extra.is_some()
    }

    /// Whether [`ObjectData::set_weakly_referenced`] was called.
    pub fn is_weakly_referenced(&self) -> bool {
        self.extra.as_ref().is_some_and(|e| e.weak)
    }

    /// Detach the native state (php's `free_obj` run early, e.g. `close()`).
    pub fn take_payload(&mut self) -> Option<Payload> {
        let extra = self.extra.as_deref_mut()?;
        let p = extra.native.take();
        if extra.is_empty() {
            self.extra = None;
        }
        p
    }

    /// Remove property `key`, keeping the property table's iterators on
    /// the same properties (php leaves a hole the iterators skip; a
    /// declared slot stays, empty).
    pub fn remove_prop(&mut self, key: &PhpStr) -> Option<Value> {
        let (pos, v) = self.properties.remove(key)?;
        if let (Some(i), Some(e)) = (pos, self.extra.as_deref_mut()) {
            for (_, p) in e.iters.iter_mut() {
                if *p > i {
                    *p -= 1;
                }
            }
        }
        Some(v)
    }

    /// Register (or move) property-table iterator `id` at `pos`.
    pub fn prop_iter_set(&mut self, id: u32, pos: usize) {
        let it = &mut self.extra.get_or_insert_with(Default::default).iters;
        match it.iter_mut().find(|(i, _)| *i == id) {
            Some(e) => e.1 = pos,
            None => it.push((id, pos)),
        }
    }

    /// The position of property-table iterator `id`.
    pub fn prop_iter_pos(&self, id: u32) -> Option<usize> {
        let e = self.extra.as_deref()?;
        e.iters.iter().find(|(i, _)| *i == id).map(|e| e.1)
    }

    /// Drop property-table iterator `id`.
    pub fn prop_iter_del(&mut self, id: u32) {
        if let Some(e) = self.extra.as_deref_mut() {
            e.iters.retain(|(i, _)| *i != id);
            if e.is_empty() {
                self.extra = None;
            }
        }
    }
}

thread_local! {
    static HT_ITER_ID: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A fresh HashTable iterator id (php's zend_hash_iterator_add slot), for
/// foreach and array_walk; never 0.
pub fn next_ht_iter_id() -> u32 {
    HT_ITER_ID.with(|c| {
        let n = c.get().wrapping_add(1).max(1);
        c.set(n);
        n
    })
}

thread_local! {
    /// Called with an object's id when its storage is freed, for engine
    /// state still kept by object id (the internal array pointer of
    /// objects, archives not on the payload yet).
    static OBJECT_FREE_HOOK: std::cell::Cell<Option<fn(u32)>> = const { std::cell::Cell::new(None) };
    /// Called with the id of a weakly referenced object or closure when it
    /// is freed (php's zend_weakrefs_notify).
    static WEAK_NOTIFY_HOOK: std::cell::Cell<Option<fn(u32)>> = const { std::cell::Cell::new(None) };
}

/// Install the weak notify hook: called with the handle of a weakly
/// referenced object or closure ([`ObjectData::set_weakly_referenced`],
/// [`ClosureData::weakly_referenced`]) when it is freed, before its
/// properties and its handle go.
pub fn set_weak_notify_hook(f: fn(u32)) {
    WEAK_NOTIFY_HOOK.with(|h| h.set(Some(f)));
}

#[cold]
fn weak_notify(id: u32) {
    if let Ok(Some(f)) = WEAK_NOTIFY_HOOK.try_with(|h| h.get()) {
        f(id);
    }
}

/// The object an initialized lazy proxy forwards to (php's
/// zend_get_properties_no_lazy_init target); `h` itself otherwise.
pub fn lazy_target(h: &ObjectHandle) -> ObjectHandle {
    let mut cur = h.clone();
    loop {
        let next = cur.borrow().lazy_instance();
        match next {
            Some(i) => cur = i,
            None => return cur,
        }
    }
}

/// Install the object free hook (see [`ObjectData`]'s `Drop`).
pub fn set_object_free_hook(f: fn(u32)) {
    OBJECT_FREE_HOOK.with(|h| h.set(Some(f)));
}

impl Drop for ObjectData {
    fn drop(&mut self) {
        if self.id == 0 && self.properties.is_empty() && self.extra.is_none() {
            // Freed by the cycle collector already (or an enum case never
            // accessed).
            return;
        }
        gc::object_freed(self.id);
        self.free_storage();
    }
}

impl ObjectData {
    /// php's free_obj plus the handle going back to the free list. The
    /// cycle collector calls it on garbage that other garbage may still
    /// reference: afterwards the object is an empty shell with handle 0.
    fn free_storage(&mut self) {
        // php's free_obj: the native state goes first, then the lazy
        // info (zend_object_std_dtor), then the properties.
        if let Some(mut extra) = self.extra.take() {
            let id = self.id;
            stack::deep(|| {
                drop(extra.native.take());
                if extra.weak {
                    weak_notify(id);
                }
                drop(extra.lazy.take());
            });
        }
        let id = std::mem::take(&mut self.id);
        // `try_with`: thread-local teardown may already have run.
        if id != 0 {
            if let Ok(Some(f)) = OBJECT_FREE_HOOK.try_with(|h| h.get()) {
                f(id);
            }
        }
        // The handle goes back after what the properties held (php frees the
        // object, then puts its handle on the free list).
        if !self.properties.is_empty() {
            for v in self.properties.values() {
                gc::possible_root(v);
            }
            stack::deep(|| self.properties = PropTable::default());
        }
        release_object_id(id);
    }
}

/// Free a garbage object found by the cycle collector (the collector's
/// "destroy zvals" step): its storage goes now, even though other garbage
/// still holds the handle. Nothing runs PHP code here.
pub fn gc_free_object(h: &ObjectHandle) {
    let (extra, props, id) = {
        let Ok(mut o) = h.try_borrow_mut() else {
            return;
        };
        let id = std::mem::take(&mut o.id);
        (o.extra.take(), std::mem::take(&mut o.properties), id)
    };
    gc::object_freed(id);
    if let Some(mut extra) = extra {
        stack::deep(|| {
            drop(extra.native.take());
            if extra.weak && id != 0 {
                weak_notify(id);
            }
            drop(extra.lazy.take());
        });
    }
    if id != 0 {
        if let Ok(Some(f)) = OBJECT_FREE_HOOK.try_with(|h| h.get()) {
            f(id);
        }
    }
    for v in props.values() {
        gc::possible_root(v);
    }
    drop(props);
    release_object_id(id);
}

/// [`gc_free_object`] for a garbage closure: its weak references and its
/// static variables go now. Other garbage (a WeakMap entry's value, say)
/// may still hold it, so its handle goes when the last holder drops it.
pub fn gc_free_closure(c: &ClosureData) {
    if c.weakly_referenced.replace(false) {
        weak_notify(c.id);
    }
    let statics = std::mem::take(&mut *c.statics.borrow_mut());
    drop(statics);
}

/// What kind of class-like declaration a class table entry is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClassKind {
    Class,
    Interface,
    Trait,
    Enum,
}

/// Member visibility.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Visibility {
    Public,
    Protected,
    Private,
}

/// Class-level flags (php's `ce_flags`).
#[derive(Clone, Copy, Default, Debug)]
pub struct ClassFlags {
    pub is_abstract: bool,
    pub is_final: bool,
    pub is_readonly: bool,
    /// `#[\AllowDynamicProperties]` (php's ZEND_ACC_ALLOW_DYNAMIC_PROPERTIES).
    /// Inherited.
    pub allow_dynamic: bool,
    /// ZEND_ACC_NO_DYNAMIC_PROPERTIES: an internal class's `@strict-properties`
    /// (enums and readonly classes are checked by kind). Not inherited.
    pub no_dynamic: bool,
    /// ZEND_ACC_NOT_SERIALIZABLE (`@not-serializable`): serialize() and
    /// unserialize() throw. Inherited.
    pub not_serializable: bool,
    /// The objects have no `clone_obj` handler: `clone` throws "Trying to
    /// clone an uncloneable object of class X". php keeps this in the
    /// handler table, which subclasses inherit with `create_object`; set at
    /// link time from the class's handlers. Inherited.
    pub not_cloneable: bool,
}

// ---------------------------------------------------------------------------
// PhpStr — binary-safe, copy-on-write byte string
// ---------------------------------------------------------------------------

// The type and its unsafe layout code live in `phpstr`.

// ---------------------------------------------------------------------------
// PhpArray — ordered int|string map with COW value semantics
// ---------------------------------------------------------------------------

/// PHP array key: canonicalized to int-or-string.
#[derive(Clone, PartialEq, Eq)]
pub enum ArrayKey {
    Int(i64),
    Str(PhpStr),
}

/// One word per key, as php hashes by `h`: the int itself, or the string's
/// cached hash (no discriminant; equality tells the kinds apart).
impl std::hash::Hash for ArrayKey {
    #[inline]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        match self {
            ArrayKey::Int(n) => state.write_u64(*n as u64),
            ArrayKey::Str(s) => state.write_u64(s.hash_value()),
        }
    }
}

impl ArrayKey {
    /// Normalize an arbitrary scalar into an array key, per PHP 8.5 rules
    /// (value-model.md §3b). Float/null/bool coercion and the canonical-
    /// integer-string rule are applied here.
    ///
    /// Returns `None` for value types that are not legal keys (array/object);
    /// the caller raises the appropriate `TypeError`.
    pub fn from_value(v: &Value) -> Option<ArrayKey> {
        Some(match v {
            Value::Int(n) => ArrayKey::Int(*n),
            Value::Bool(b) => ArrayKey::Int(if *b { 1 } else { 0 }),
            Value::Null | Value::Undef => ArrayKey::Str(PhpStr::default()),
            Value::Float(f) => ArrayKey::Int(float_to_int(*f)),
            Value::Str(s) => ArrayKey::from_php_str(s),
            Value::Resource(r) => ArrayKey::Int(r.id as i64),
            Value::Ref(r) => return ArrayKey::from_value(&r.borrow()),
            Value::Array(_) | Value::Object(_) | Value::Closure(_) => return None,
        })
    }

    /// The key as a value (`array_keys`, `foreach`'s key, …).
    #[inline]
    pub fn to_value(&self) -> Value {
        match self {
            ArrayKey::Int(n) => Value::Int(*n),
            ArrayKey::Str(s) => Value::Str(s.clone()),
        }
    }

    /// The key for string `s`: an integer for a canonical integer string,
    /// else the string itself, shared (php adds a reference to the key).
    #[inline]
    pub fn from_php_str(s: &PhpStr) -> ArrayKey {
        match canonical_int_string(s.as_bytes()) {
            Some(n) => ArrayKey::Int(n),
            None => ArrayKey::Str(s.clone()),
        }
    }

    /// Apply the canonical-integer-string rule to raw bytes.
    pub fn from_bytes(s: &[u8]) -> ArrayKey {
        if let Some(n) = canonical_int_string(s) {
            ArrayKey::Int(n)
        } else {
            ArrayKey::Str(PhpStr::from_slice(s))
        }
    }
}

impl std::fmt::Debug for ArrayKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArrayKey::Int(n) => write!(f, "{n}"),
            ArrayKey::Str(s) => write!(f, "{s:?}"),
        }
    }
}

/// A string is an integer key iff it is the canonical decimal form of an i64:
/// `^-?(0|[1-9][0-9]*)$`, in range, and not `"-0"`. Equivalent to
/// `(string)(int)s === s`.
#[inline(always)]
fn canonical_int_string(s: &[u8]) -> Option<i64> {
    match s.first() {
        Some(b'-' | b'0'..=b'9') => canonical_int(s),
        _ => None,
    }
}

/// [`canonical_int_string`] of a string that begins like a number.
#[inline(never)]
fn canonical_int(s: &[u8]) -> Option<i64> {
    let (neg, digits) = match s[0] {
        b'-' => (true, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty() {
        return None;
    }
    // No leading zeros (except the single "0"), digits only.
    if digits.len() > 1 && digits[0] == b'0' {
        return None;
    }
    if !digits.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // "-0" is not canonical (its canonical form is "0").
    if neg && digits == b"0" {
        return None;
    }
    // Parse with range check.
    let text = std::str::from_utf8(s).ok()?;
    text.parse::<i64>().ok()
}

/// PHP's `zend_dval_to_lval`: toward-zero truncation; NaN/±INF/out-of-range → 0.
/// Reused by float array keys and `(int)` casts.
pub fn float_to_int(f: f64) -> i64 {
    if f.is_nan() || f.is_infinite() {
        return 0;
    }
    let t = f.trunc();
    // PHP wraps out-of-range doubles modulo 2^64 rather than saturating, but for
    // in-range values this is just a cast. In-range covers all realistic cases;
    // the modular-wrap edge is handled explicitly to match PHP.
    if t >= i64::MIN as f64 && t < 9_223_372_036_854_775_808.0 {
        t as i64
    } else {
        // Match PHP's modulo-2^64 wrap for out-of-range finite doubles.
        float_to_int_wrapping(t)
    }
}

fn float_to_int_wrapping(t: f64) -> i64 {
    // Emulate zend_dval_to_lval's modular reduction for |t| >= 2^63.
    let two64 = 18_446_744_073_709_551_616.0_f64;
    let mut m = t % two64;
    if m < 0.0 {
        m += two64;
    }
    // m in [0, 2^64); fold into i64 via wrapping.
    if m >= 9_223_372_036_854_775_808.0 {
        (m - two64) as i64
    } else {
        m as i64
    }
}

// ---------------------------------------------------------------------------
// Value convenience constructors
// ---------------------------------------------------------------------------

impl Value {
    pub fn str(b: impl StrBytes) -> Value {
        Value::Str(PhpStr::from_bytes(b))
    }

    /// A copy of a variable slot that keeps it undefined (`clone` reads an
    /// undefined slot as null).
    #[inline(always)]
    pub fn copy_slot(&self) -> Value {
        // One more handle, then the bits: every kind but a string counts
        // the same way, and so the match is two tests.
        match self {
            Value::Undef | Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) => {}
            Value::Str(s) => std::mem::forget(s.clone()),
            Value::Array(a) => std::mem::forget(a.clone()),
            Value::Object(o) => std::mem::forget(o.clone()),
            Value::Ref(r) => std::mem::forget(r.clone()),
            Value::Closure(c) => std::mem::forget(c.clone()),
            Value::Resource(r) => std::mem::forget(r.clone()),
        }
        // SAFETY: a scalar is its bits, and the handle that was counted
        // above and forgotten is the copy's.
        unsafe { std::ptr::read(self) }
    }

    /// An undefined variable slot (see [`Value::Undef`]), also behind a
    /// symbol-table cell.
    #[inline]
    pub fn is_undef(&self) -> bool {
        match self {
            Value::Undef => true,
            Value::Ref(r) => matches!(r.try_borrow().as_deref(), Ok(Value::Undef)),
            _ => false,
        }
    }

    /// The PHP type name as reported by `gettype()`.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null | Value::Undef => "NULL",
            Value::Bool(_) => "boolean",
            Value::Int(_) => "integer",
            Value::Float(_) => "double",
            Value::Str(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) | Value::Closure(_) => "object",
            Value::Resource(_) => "resource",
            Value::Ref(r) => r.borrow().type_name(),
        }
    }
}

#[cfg(test)]
mod tests;
