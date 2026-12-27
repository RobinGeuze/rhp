//! Builtins called on the caller's argument window, without the general path
//! (`Vm::call_builtin`): no list of arguments, arity check or conversion.
//!
//! A call site knows its builtin, the number of arguments and the call's
//! flags, so what zpp takes as it is comes down to one set of value kinds
//! per argument ([`OnWindow::takes`]), worked out when the site is first
//! resolved. **Look first, then call**: [`Vm::call_on_window`] either finds
//! that every argument fits, or leaves the call to the general path, which
//! raises every error, notice and conversion.
//!
//! While the builtin runs, the window *is* its argument list
//! ([`NativeCall::args`]): a trace, `func_get_args`-like helpers and error
//! texts read it there. Nothing changes it meanwhile. It lies above the
//! caller's variables, which is all that PHP code called back can reach,
//! and registers never move while their frame is on the stack
//! ([`crate::regs`]). The arguments are freed in place when it returns.

use std::sync::atomic::Ordering;

use rhp_builtins as builtins;
use rhp_bytecode::signatures::{self, Func, Signature, Zpp};
use rhp_bytecode::CallFlags;
use rhp_values::{Thrown, Value};

use crate::calls::{builtin_arg_count_error, NativeCall};
use crate::direct::{
    clear, kind_of, settle, Kinds, ANY, ARRAY, BOOL, CLOSURE, FLOAT, INT, NULL, OBJECT, REF,
    RESOURCE, STR,
};
use crate::dispatch::is_scalar;
use crate::Vm;

/// The answer of a check like `strlen()` for the plain case, from its only
/// argument.
type Plain = fn(&Value) -> Option<Value>;

/// How a call site's builtin runs on the argument window.
pub(crate) struct OnWindow {
    b: &'static builtins::Builtin,
    /// Per argument: the kinds that its parameter takes as they are.
    takes: Box<[Kinds]>,
    /// What has to be behind the references among them that have a type.
    refs: Box<[(usize, Kinds)]>,
    /// The objects among them that have to be of a class.
    classes: Box<[(usize, &'static str)]>,
    /// Answers without a call, or `None` for whatever is not plain.
    plain: Option<Plain>,
    /// `array_key_exists()` with both its arguments, which has such an answer
    /// too.
    key_exists: bool,
    /// `CallFlags::INLINE`: no frame, and no interrupt check after it.
    inline: bool,
    /// The prelude calls it: no frame either, but what php has there
    /// returns to a timeout check.
    internal: bool,
    /// `CallFlags::ICALL`.
    icall: bool,
    /// `CallFlags::RESULT_UNUSED`.
    unused: bool,
    /// php's ZEND_CALL_DYNAMIC: a callback.
    dynamic: bool,
}

/// zpp of these depends on more than the kinds of the arguments: with one it
/// converts the elements.
const BY_ARGUMENTS: &[&str] = &["implode", "join"];

impl OnWindow {
    /// For a call with `argc` arguments, in prelude code when `internal`. `None`: always
    /// the general path.
    pub(crate) fn of(
        b: &'static builtins::Builtin,
        sig: Option<&'static Func>,
        (argc, flags): (u16, CallFlags),
        internal: bool,
    ) -> Option<OnWindow> {
        // (The engine's helpers, which only the prelude calls, have none.)
        if sig.is_none() && !internal {
            return None;
        }
        let general = [
            CallFlags::USER_CALL,
            CallFlags::CT_BOUND,
            CallFlags::CHECKED,
        ];
        let argc = argc as usize;
        if general.iter().any(|&f| flags.contains(f))
            || sig.is_some_and(|s| s.deprecated())
            || argc == 1 && BY_ARGUMENTS.contains(&b.name)
            || builtin_arg_count_error(b, argc).is_some()
        {
            return None;
        }
        let icall = flags.contains(CallFlags::ICALL);
        let key_exists = b.name == "array_key_exists" && argc == 2;
        Some(OnWindow {
            b,
            takes: match sig {
                // (It warns of other keys, and converts them.)
                _ if key_exists => Box::new([STR | INT, ARRAY]),
                Some(sig) => takes(sig, argc, icall)?,
                None => vec![ANY; argc].into(),
            },
            refs: sig.map_or(Box::default(), |sig| refs(sig, argc, icall)),
            classes: match sig {
                Some(sig) => classes(sig, argc, icall),
                None => Box::default(),
            },
            plain: plain(b.name).filter(|_| argc == 1),
            key_exists,
            inline: flags.contains(CallFlags::INLINE),
            internal,
            icall,
            unused: flags.contains(CallFlags::RESULT_UNUSED),
            dynamic: false,
        })
    }

    /// The same for a call of the callback `b`; `direct`: of one that php
    /// binds when it compiles the call.
    pub(crate) fn of_callback(
        b: &'static builtins::Builtin,
        sig: Option<&'static Func>,
        call: (u16, CallFlags),
        direct: bool,
    ) -> Option<OnWindow> {
        sig?;
        Some(OnWindow {
            dynamic: !direct,
            ..OnWindow::of(b, sig, call, false)?
        })
    }
}

/// What `Vm::coerce_builtin_args` keeps, in either typing mode, for each of
/// `argc` arguments. `None` when that depends on more than the kind.
fn takes(sig: &'static Func, argc: usize, icall: bool) -> Option<Box<[Kinds]>> {
    const SCALAR: Kinds = BOOL | INT | FLOAT | STR;
    let by_ref = |i| if sig.by_ref(i) { REF } else { ANY };
    let mut takes: Vec<Kinds> = (0..argc).map(by_ref).collect();
    let Some(sps) = signatures::scalar_params_for(sig, argc, icall) else {
        return Some(takes.into());
    };
    for sp in sps.params.iter().filter(|sp| !sp.by_ref) {
        let end = if sp.variadic { argc } else { sp.pos + 1 };
        for (i, t) in takes.iter_mut().enumerate().take(end).skip(sp.pos) {
            let null = if sp.nullable { NULL } else { 0 };
            let array = if sp.has_arr { ARRAY } else { 0 };
            *t = null
                | match sp.kind {
                    // (Other callables are looked up.)
                    Zpp::Callable => CLOSURE,
                    // Past the prefix (`zpp_generic_arg`) the body checks
                    // which scalar it is.
                    _ if i >= sps.prefix && matches!(sp.ty, "array" | "?array") => array,
                    _ if i >= sps.prefix => SCALAR | array,
                    Zpp::Str => STR,
                    Zpp::Long => INT,
                    Zpp::Double => FLOAT,
                    Zpp::Bool => BOOL,
                    Zpp::Number => INT | FLOAT,
                    Zpp::StrOrLong => STR | INT,
                    Zpp::NumberOrStr => STR | INT | FLOAT,
                    Zpp::Array => ARRAY,
                    Zpp::ArrayOrStr => ARRAY | STR,
                    Zpp::ArrayOrLong => ARRAY | INT,
                    Zpp::Other => SCALAR | array,
                    Zpp::Resource => RESOURCE,
                    Zpp::Object => OBJECT | CLOSURE,
                    Zpp::ObjectOrStr => OBJECT | STR,
                    Zpp::ObjectOrLong => OBJECT | INT,
                    // An open stream, an existing class.
                    Zpp::Stream | Zpp::Class | Zpp::ArrayOrObject => return None,
                };
        }
    }
    Some(takes.into())
}

/// What `Vm::coerce_builtin_args` keeps behind the references that [`takes`]
/// has: an array, mostly.
fn refs(sig: &'static Func, argc: usize, icall: bool) -> Box<[(usize, Kinds)]> {
    let Some(sps) = signatures::scalar_params_for(sig, argc, icall) else {
        return Box::default();
    };
    let of = |sp: &signatures::ScalarParam| {
        let null = if sp.nullable { NULL } else { 0 };
        let object = match sp.kind {
            Zpp::ArrayOrObject => OBJECT | CLOSURE,
            _ => 0,
        };
        let end = if sp.variadic { argc } else { sp.pos + 1 };
        (sp.pos..end.min(argc)).map(move |i| (i, ARRAY | null | object))
    };
    let by_ref = sps.params.iter().filter(|sp| sp.by_ref);
    by_ref.flat_map(of).collect()
}

/// The arguments of [`takes`]' `OBJECT`s that have a class, with it.
fn classes(sig: &'static Func, argc: usize, icall: bool) -> Box<[(usize, &'static str)]> {
    let Some(sps) = signatures::scalar_params_for(sig, argc, icall) else {
        return Box::default();
    };
    sps.params
        .iter()
        .filter(|sp| !sp.by_ref)
        .filter(|sp| matches!(sp.kind, Zpp::Object | Zpp::ObjectOrStr | Zpp::ObjectOrLong))
        .map(|sp| (sp, sp.class()))
        .filter(|(_, class)| *class != "object")
        .flat_map(|(sp, class)| {
            let end = if sp.variadic { argc } else { sp.pos + 1 };
            (sp.pos..end.min(argc)).map(move |i| (i, class))
        })
        .collect()
}

/// The builtins with a [`Plain`] answer.
fn plain(name: &str) -> Option<Plain> {
    macro_rules! is {
        ($pat:pat) => {
            |v| match v {
                Value::Undef | Value::Ref(_) => None,
                v => Some(Value::Bool(matches!(v, $pat))),
            }
        };
    }
    Some(match name {
        "strlen" => |v| match v {
            Value::Str(s) => Some(Value::Int(s.len() as i64)),
            _ => None,
        },
        "count" => |v| match v {
            Value::Array(a) => Some(Value::Int(a.len() as i64)),
            _ => None,
        },
        "ord" => |v| match v {
            Value::Str(s) => match s.as_bytes() {
                [b] => Some(Value::Int(i64::from(*b))),
                _ => None,
            },
            _ => None,
        },
        "is_array" => is!(Value::Array(_)),
        "is_string" => is!(Value::Str(_)),
        "is_int" => is!(Value::Int(_)),
        "is_bool" => is!(Value::Bool(_)),
        "is_float" => is!(Value::Float(_)),
        "is_null" => is!(Value::Null),
        "is_scalar" => is!(Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Str(_)),
        _ => return None,
    })
}

impl OnWindow {
    #[inline(always)]
    pub(crate) fn is_key_exists(&self) -> bool {
        self.key_exists
    }
}

impl Vm {
    /// Something is due that a builtin call takes care of: a throw that
    /// waits, a memory limit crossing, a timeout or signal.
    #[inline(always)]
    pub(crate) fn call_owes(&self) -> bool {
        self.mem.attention() | self.interrupt.load(Ordering::Relaxed)
            || self.pending_throw.is_some()
    }

    /// What `d` answers for the argument at `w` when that needs no call.
    /// The argument is freed then. `None`: nothing was done.
    ///
    /// # Safety
    /// `w` is the call's window: one register of the running frame.
    #[inline(always)]
    pub(crate) unsafe fn plain_answer(&mut self, d: &OnWindow, w: *mut Value) -> Option<Value> {
        let v = &mut *w;
        let r = d.plain?(v)?;
        if self.dropped_streams.get() || self.call_owes() {
            return None;
        }
        let held = !is_scalar(v);
        if self.release_pending() {
            // (So nothing the dispatch loop polls for becomes due.)
            if self.releases.owed || held && self.release_matters(v) {
                return None;
            }
            self.pay_scan();
        }
        if held {
            clear(w);
        }
        Some(r)
    }

    /// The same for `array_key_exists()`, whose window has two registers.
    ///
    /// # Safety
    /// The same.
    #[inline(never)]
    pub(crate) unsafe fn key_exists_answer(&mut self, w: *mut Value) -> Option<Value> {
        let (key, array) = (&*w, &*w.add(1));
        let found = crate::dispatch::elem_ref(array, key)?.is_some();
        if self.dropped_streams.get() || self.call_owes() {
            return None;
        }
        if self.release_pending() {
            if self.releases.owed || self.release_matters(key) || self.release_matters(array) {
                return None;
            }
            self.pay_scan();
        }
        clear(w);
        clear(w.add(1));
        Some(Value::Bool(found))
    }

    /// Call `d`'s builtin from frame `top` on the argument window at `w`.
    /// `None`, with nothing done but references read: the general path has
    /// to make the call.
    ///
    /// # Safety
    /// `w` is the call's window: `d.takes.len()` registers of the running
    /// frame `top`, above its variables.
    #[inline(always)]
    pub(crate) unsafe fn call_on_window(
        &mut self,
        top: usize,
        d: &OnWindow,
        w: *mut Value,
    ) -> Option<Result<Value, Thrown>> {
        for (i, takes) in d.takes.iter().enumerate() {
            let v = &mut *w.add(i);
            if takes & kind_of(v) == 0 && !(settle(v) && takes & kind_of(v) != 0) {
                return None;
            }
        }
        for &(i, kinds) in &d.refs {
            let Value::Ref(rc) = &*w.add(i) else {
                return None;
            };
            if kinds & kind_of(&*rc.try_borrow().ok()?) == 0 {
                return None;
            }
        }
        for &(i, class) in &d.classes {
            let v = &*w.add(i);
            if matches!(v, Value::Object(_) | Value::Closure(_)) && !self.is_a_named(v, class) {
                return None;
            }
        }
        // (A stream that closes first may run PHP code.)
        if self.dropped_streams.get() {
            return None;
        }
        Some(self.run_on_window(top, d, w))
    }

    #[inline(never)]
    unsafe fn run_on_window(
        &mut self,
        top: usize,
        d: &OnWindow,
        w: *mut Value,
    ) -> Result<Value, Thrown> {
        let n = d.takes.len();
        let args = std::slice::from_raw_parts(w, n);
        if self.release_pending() {
            self.note_builtin_args(top, args);
        }
        let checks = self.releases.checks;
        // (An autoloader of a `call_user_func` that is being prepared.)
        self.cuf_caller = None;
        self.cuf_direct = false;
        self.cuf_checked = false;
        self.call_direct = false;
        let framed = !(d.inline || d.internal);
        if framed {
            self.native_calls.push(NativeCall {
                name: d.b.name,
                args,
                shown_str: 0,
                caller: top,
                frameless_icall: d.icall,
                named: &[],
                method_of: None,
                hook: None,
            });
        }
        if d.unused {
            self.unused_call_depth = self.stack.len();
        }
        let mut r = self.run_builtin_fn(d.b, args, d.dynamic, d.icall);
        self.flush_stream_diags(d.b.name, args);
        if !framed {
            if let Some(t) = self.pending_throw.take() {
                r = Err(t);
            }
            if !d.inline {
                if let Some(e) = self.fcall_timeout() {
                    r = Err(e);
                }
            }
        } else {
            if r.is_err() || self.call_owes() {
                r = self.builtin_returns(r);
            }
            // (The entry owns nothing.)
            std::mem::forget(self.native_calls.pop());
        }
        self.unused_call_depth = usize::MAX;
        if framed {
            self.call_ends(args.as_ptr());
        } else {
            self.unframed_call_ends();
        }
        debug_assert!(self.stack.len() > top);
        self.note_kept_args(checks, args);
        for i in 0..n {
            let p = w.add(i);
            if !is_scalar(&*p) {
                clear(p);
            }
        }
        // The arguments go now: a destructor check made meanwhile, in a
        // callback, came too early for them.
        if self.releases.checks != checks {
            self.dtor_check = true;
        }
        r
    }
}
