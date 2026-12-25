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
use rhp_bytecode::{signatures, FunctionProto, NIdx, SiteIdx, NO_NAME};
use rhp_values::Thrown;

use crate::calls::undefined_function;
use crate::{Frame, UnitFn, Vm};

/// What one call site last resolved to.
#[derive(Clone, Copy)]
pub(crate) struct Site {
    /// [`EMPTY`], or for a call by name what `ptr` is.
    pub(crate) key: u32,
    ptr: usize,
}

/// `Site::key` of a site not resolved yet.
const EMPTY: u32 = 0;
/// `Site::key` of a call by name: a user function.
const FUNCTION: u32 = 1;
/// `Site::key` of a call by name: a builtin.
const BUILTIN: u32 = 2;

const EMPTY_SITE: Site = Site { key: EMPTY, ptr: 0 };

/// A user function that sites call.
pub(crate) struct Target {
    pub(crate) f: UnitFn,
}

/// A builtin that sites call, with its stub signature.
pub(crate) struct BuiltinTarget {
    pub(crate) b: &'static builtins::Builtin,
    pub(crate) sig: Option<&'static signatures::Func>,
}

/// What a call by name (`Call`, `CallV`) runs.
#[derive(Clone, Copy)]
pub(crate) enum CallTarget {
    User(&'static Target),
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
    /// By the address of the proto, which the target keeps alive.
    targets: rustc_hash::FxHashMap<usize, &'static Target>,
    builtins: rustc_hash::FxHashMap<usize, &'static BuiltinTarget>,
}

fn new_body(n: SiteIdx) -> Body {
    Box::leak(vec![Cell::new(EMPTY_SITE); n as usize].into_boxed_slice())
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
            // with it the frames and sites that refer to them.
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
        let n = f.proto.num_sites;
        let p = if n == 0 {
            std::ptr::NonNull::dangling().as_ptr()
        } else if f.include_kind().is_some() {
            let body = self.mem.uncounted(|| {
                let b = new_body(n);
                self.sites.includes.push(b);
                b
            });
            body.as_ptr()
        } else {
            let id = f.proto.cache_id.get();
            let sites = &mut self.sites;
            match sites.bodies.get(&id) {
                Some(b) => b.as_ptr(),
                None => self
                    .mem
                    .uncounted(|| *sites.bodies.entry(id).or_insert(new_body(n)))
                    .as_ptr(),
            }
        };
        self.stack[top].sites = p;
        p
    }

    /// `frame` is gone from the stack: an include's or eval's sites go too,
    /// as nothing runs that `{main}` again.
    #[inline]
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

    /// A class id is about to name another class: no site may remember it.
    pub(crate) fn flush_sites(&mut self) {
        let s = &self.sites;
        for b in s.bodies.values().chain(&s.includes) {
            b.iter().for_each(|c| c.set(EMPTY_SITE));
        }
    }

    fn target(&mut self, f: &UnitFn) -> &'static Target {
        let at = std::rc::Rc::as_ptr(&f.proto) as usize;
        let sites = &mut self.sites;
        self.mem.uncounted(|| {
            *sites
                .targets
                .entry(at)
                .or_insert_with(|| Box::leak(Box::new(Target { f: f.clone() })))
        })
    }

    /// What the call by name at `pc` of `proto` runs. A site keeps what it
    /// resolved to for the request, also when a function that a call in a
    /// namespace would have found first is declared later.
    #[inline(always)]
    pub(crate) fn call_target(
        &mut self,
        site: &Cell<Site>,
        proto: &FunctionProto,
        name: NIdx,
        fallback: NIdx,
    ) -> Result<CallTarget, Thrown> {
        let s = site.get();
        // SAFETY: `ptr` is what `key` says, and lives as long as the VM.
        match s.key {
            FUNCTION => Ok(CallTarget::User(unsafe { &*(s.ptr as *const Target) })),
            BUILTIN => Ok(CallTarget::Builtin(unsafe {
                &*(s.ptr as *const BuiltinTarget)
            })),
            _ => self.resolve_call(site, proto, name, fallback),
        }
    }

    /// Tries the (possibly namespaced) `name`, then `fallback` (the global
    /// name) if set, against user functions; a builtin is looked up under
    /// the last name tried.
    #[cold]
    #[inline(never)]
    fn resolve_call(
        &mut self,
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
            let t = self.target(&f);
            site.set(Site {
                key: FUNCTION,
                ptr: std::ptr::from_ref(t) as usize,
            });
            return Ok(CallTarget::User(t));
        }
        let Some(b) = builtins::lookup_lc(std::str::from_utf8(&fname).unwrap_or("")) else {
            return Err(undefined_function(&names[name as usize]));
        };
        let known = &mut self.sites.builtins;
        let t = self.mem.uncounted(|| {
            *known
                .entry(std::ptr::from_ref(b) as usize)
                .or_insert_with(|| {
                    let sig = signatures::function(&fname);
                    Box::leak(Box::new(BuiltinTarget { b, sig }))
                })
        });
        site.set(Site {
            key: BUILTIN,
            ptr: std::ptr::from_ref(t) as usize,
        });
        Ok(CallTarget::Builtin(t))
    }
}
