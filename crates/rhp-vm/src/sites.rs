//! What call sites resolved to: php's run-time cache (`EX(run_time_cache)`).
//!
//! The bytecode is shared and never written (docs/design/bytecode.md §3.6),
//! so a body's cache lives in the VM, found by [`rhp_bytecode::CacheId`]. The
//! compiler numbers the calls of each body; [`Site`] number `n` belongs to
//! the instruction with that operand. A frame points to its body's sites from
//! its first instruction on.
//!
//! Everything a site points to stays allocated until the VM goes, so a hit
//! needs no reference count and nothing dangles when a callee changes the
//! tables. The one exception is the `{main}` of an include or eval, which
//! runs once: its sites go when its frame does ([`Vm::free_include_sites`]).
//!
//! memory_get_usage() does not see any of it: php allocates an op_array's
//! run-time cache in one piece, so reaching a new call does not move the
//! number either.

use std::cell::Cell;

use rhp_builtins as builtins;
use rhp_bytecode::{signatures, ClassRef, FunctionProto, Instr, NIdx, SiteIdx, NO_NAME};
use rhp_values::{ClassId, ObjectHandle, Thrown, Value};

use crate::builtin_calls::OnWindow;
use crate::callables::Found;
use crate::calls::undefined_function;
use crate::classes::ResolvedMethod;
use crate::direct::{Target, This};
use crate::{Frame, UnitFn, Vm};

/// What one call site last resolved to, and for whom.
#[derive(Clone, Copy)]
pub(crate) struct Site {
    /// 0: nothing yet. A call by name: what `ptr` is ([`FUNCTION`],
    /// [`BUILTIN`]). A method call: the id of the object's class plus one. A
    /// static call: that of the class named or, where `$this` is passed on or
    /// the call is `static::m()`, the called class, plus one.
    key: u32,
    /// Method and static calls: the calling scope ([`scope_key`]). It
    /// decides which methods are visible and what `self` and `parent` are;
    /// classes that use one trait share the body and so its sites.
    scope: u32,
    /// A [`Target`] or [`BuiltinTarget`]; with [`DISCARDS`] when the call's
    /// result is unused.
    ptr: usize,
}

/// `Site::key` of a call by name: a user function.
const FUNCTION: u32 = 1;
/// `Site::key` of a call by name: a builtin.
const BUILTIN: u32 = 2;

/// See `Site::ptr`.
const DISCARDS: usize = 1;

const EMPTY: Site = Site {
    key: 0,
    scope: 0,
    ptr: 0,
};

#[inline(always)]
fn scope_key(scope: Option<ClassId>) -> u32 {
    scope.unwrap_or(u32::MAX)
}

impl Site {
    /// # Safety
    /// The site is a method or static call's, or its key is [`FUNCTION`].
    #[inline(always)]
    unsafe fn target(self) -> (&'static Target, bool) {
        let t = (self.ptr & !DISCARDS) as *const Target;
        (&*t, self.ptr & DISCARDS != 0)
    }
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
    /// By the address of the builtin and what else [`OnWindow`] depends on
    /// ([`Vm::builtin_target`]).
    builtins: rustc_hash::FxHashMap<(usize, u32), &'static BuiltinTarget>,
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
                self.builtins.drain().for_each(|(_, t)| free(t));
            }
            self.bodies = Default::default();
            self.includes = Vec::new();
            self.targets = Default::default();
            self.builtins = Default::default();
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
    }

    /// What sites that call `f`, as a method of `class`, point to.
    fn target(&mut self, f: &UnitFn, class: Option<ClassId>, is_static: bool) -> &'static Target {
        let key = (scope_key(class), std::rc::Rc::as_ptr(&f.proto) as usize);
        if let Some(t) = self.sites.targets.get(&key) {
            return t;
        }
        let sites = self.body_sites(&f.proto);
        let targets = &mut self.sites.targets;
        self.mem.uncounted(|| {
            let t = Target::new(f.clone(), class, is_static, sites);
            let t: &'static Target = Box::leak(Box::new(t));
            targets.insert(key, t);
            t
        })
    }

    /// Remember `t` at `site`, the call frame `top` is at.
    fn remember(&self, top: usize, site: &Cell<Site>, key: u32, t: &'static Target) {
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
            ptr: std::ptr::from_ref(t) as usize | discards,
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
            let t = self.target(&f, None, false);
            self.remember(top, site, FUNCTION, t);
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

    /// What the site of the call of `b` that frame `top` is at points to.
    fn builtin_target(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        b: &'static builtins::Builtin,
        name: &[u8],
    ) -> &'static BuiltinTarget {
        // A call by user code. (The engine's own shows on no trace and has
        // rules of its own.)
        let call = match proto.code.get(self.stack[top].pc.wrapping_sub(1)) {
            Some(i @ &Instr::Call { argc, flags, .. }) if !self.is_internal_frame(top) => {
                Some((i, (u32::from(argc) + 1) << 8 | u32::from(flags.bits())))
            }
            _ => None,
        };
        let key = (std::ptr::from_ref(b) as usize, call.map_or(0, |c| c.1));
        let known = &mut self.sites.builtins;
        self.mem.uncounted(|| {
            *known.entry(key).or_insert_with(|| {
                let sig = signatures::function(name);
                let on_window = call.and_then(|(i, _)| OnWindow::of(b, sig, i));
                Box::leak(Box::new(BuiltinTarget { b, sig, on_window }))
            })
        })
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
        cls: ClassId,
        name: NIdx,
    ) -> Option<(&'static Target, bool)> {
        let f = &self.stack[top];
        let key = &f.proto.names[name as usize];
        let m = match self.get_method_by(cls, key.as_bytes(), Some(key), f.defining_class) {
            Ok(Some(Found::Method(m))) => m,
            _ => return None,
        };
        // (A static method gets no `$this`. A generator's methods are the
        // engine's while it lives.)
        if m.is_static || self.class(cls).name.as_bytes() == b"Generator" {
            return None;
        }
        let t = self.target(&m.unit_fn(), Some(m.defining_class), false);
        self.remember(top, site, cls + 1, t);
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
        if !t.is_static {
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
        let t = self.target(&m.unit_fn(), Some(m.defining_class), m.is_static);
        self.remember(top, site, key, t);
    }
}
