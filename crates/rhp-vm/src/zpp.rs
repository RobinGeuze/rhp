//! zpp for builtin calls: the checks and coercions php's
//! `zend_parse_parameters` applies to a builtin's scalar and array
//! parameters, driven by the stub signatures.

use std::ptr::NonNull;

use rhp_builtins as builtins;
use rhp_builtins::zend::object_handlers::CastTarget;
use rhp_builtins::E_DEPRECATED;
use rhp_bytecode::signatures::{ScalarParam, Zpp};
use rhp_values::text::lossless;
use rhp_values::{conv, fmt, ArrayKey, Thrown, Value};

use crate::{deref, Vm};

/// The error of the first path in `args` that holds a NUL byte. (The
/// builtin reports it; needed here only when a later argument fails.)
#[cold]
fn path_error(
    name: &str,
    sig: Option<&'static rhp_bytecode::signatures::Func>,
    args: &[Value],
) -> Option<Thrown> {
    let i = sig?.params.iter().zip(args).position(|(p, a)| {
        p.flags & rhp_bytecode::signatures::PATH != 0
            && matches!(a, Value::Str(s) if s.as_bytes().contains(&0))
    })?;
    Some(Thrown::error(
        "ValueError",
        format!(
            "{name}(): Argument #{} (${}) must not contain any null bytes",
            i + 1,
            sig?.params[i].name
        ),
    ))
}

impl Vm {
    /// zpp's checks on a builtin's scalar / array typed parameters (from
    /// php's stubs), in the caller's typing mode (`strict`): each argument
    /// is parsed the way the `Z_PARAM_*` for its type parses it, so the
    /// builtin gets the coerced value (an `int` parameter an int, an
    /// `int|float` one an int or a float, …) or the call fails with php's
    /// TypeError or deprecation. Builtins that stringify the elements of a
    /// `mixed` / array argument (`implode`, `sprintf`, …) get those
    /// converted too. `user`: called from user code (engine-internal prelude
    /// calls only get the object conversions). Past the first parameter
    /// whose checks are the body's (a callable, an object, …), only the
    /// object, array and null checks run here, so that parameter's error
    /// still comes first. `frameless`: php runs the call's
    /// ZEND_FRAMELESS_FUNCTION variant, whose zpp may differ.
    ///
    /// On an error `args` hold what php's frame would: the number and
    /// class-name conversions zpp makes in place, but not those into a C
    /// variable (an int, float or bool parameter), and none for a
    /// frameless call, which parses into temporaries. A scalar zpp would
    /// turn into a string in place is left for the builtin to convert:
    /// the returned mask (with the error too) has its bit set, so a trace
    /// shows the string. What the C variables were parsed from stays in
    /// `passed_args` until [`Vm::forget_passed`]: a trace shows the argument
    /// as it was passed.
    ///
    /// `shown`: the copy of `args` that the call's frame shows meanwhile. An
    /// object made a string in place is let go of there too, and destructed
    /// before the next argument is parsed.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn coerce_builtin_args(
        &mut self,
        name: &str,
        sig: Option<&'static rhp_bytecode::signatures::Func>,
        args: &mut [Value],
        user: bool,
        strict: bool,
        frameless: bool,
        shown: Option<NonNull<Value>>,
    ) -> Result<u64, (Thrown, u64)> {
        let mut undo = Vec::new();
        let mut shown_str = 0;
        let r = self.coerce_args(
            name,
            sig,
            args,
            user,
            strict,
            frameless,
            shown,
            &mut undo,
            &mut shown_str,
        );
        match r {
            Ok(()) => {
                if !undo.is_empty() {
                    self.passed_args.push((args.as_ptr(), undo));
                }
                Ok(shown_str)
            }
            Err(e) => {
                for (i, v) in undo.into_iter().rev() {
                    args[i] = v;
                }
                Err((e, shown_str))
            }
        }
    }

    /// Z_PARAM_FUNC / Z_PARAM_FUNC_OR_NULL: zend_fcall_info_init's check,
    /// deprecations included.
    #[cold]
    fn zpp_callable(
        &mut self,
        name: &str,
        sp: &rhp_bytecode::signatures::ScalarParam,
        i: usize,
        v: &Value,
    ) -> Result<(), Thrown> {
        let suppress = std::mem::take(&mut self.cuf_checked);
        match deref(v) {
            Value::Null if sp.nullable => return Ok(()),
            // A Closure is callable as is (no lookup, no deprecation).
            Value::Closure(_) => return Ok(()),
            _ => {}
        }
        self.callable_refused = None;
        // An error handler run by a deprecation would consume it.
        let cuf = (self.cuf_caller, self.cuf_direct);
        let checked = self.check_callable_ex(v, suppress);
        (self.cuf_caller, self.cuf_direct) = cuf;
        let head = || {
            format!(
                "{name}(): Argument #{}{} must be a valid callback{}, ",
                i + 1,
                arg_label(sp),
                if sp.nullable { " or null" } else { "" }
            )
        };
        let why = match checked {
            Ok(Ok(callee)) => {
                // Kept for the builtin's call of this argument (php's fcc).
                self.zpp_fcc = Some((v as *const Value, callee));
                return Ok(());
            }
            Ok(Err(why)) => why,
            // A user error handler threw from a deprecation. zpp keeps
            // just that exception; `call_user_func[_array]` compiled as
            // ZEND_INIT_USER_CALL still raises its TypeError when the check
            // failed, chained to it.
            Err(t) => {
                let Some(why) = self.callable_refused.take().filter(|_| cuf.0.is_some()) else {
                    return Err(t);
                };
                let why = why.unwrap_or_else(|| rhp_builtins::NotCallable(b"(null)".to_vec()));
                let e = why.type_error(self, &head());
                return Err(rhp_builtins::Host::chain_thrown(self, e, t));
            }
        };
        Err(why.type_error(self, &head()))
    }

    #[allow(clippy::too_many_arguments)]
    fn coerce_args(
        &mut self,
        name: &str,
        sig: Option<&'static rhp_bytecode::signatures::Func>,
        args: &mut [Value],
        user: bool,
        strict: bool,
        frameless: bool,
        shown: Option<NonNull<Value>>,
        undo: &mut Vec<(usize, Value)>,
        shown_str: &mut u64,
    ) -> Result<(), Thrown> {
        let sps =
            sig.and_then(|f| rhp_bytecode::signatures::scalar_params_for(f, args.len(), frameless));
        let (params, prefix) = match sps {
            Some(sps) => (&sps.params[..], sps.prefix),
            None => (&[][..], 0),
        };
        for sp in params {
            let range = if sp.variadic {
                sp.pos..args.len()
            } else {
                sp.pos..(sp.pos + 1).min(args.len())
            };
            for i in range {
                // A reference in a by-value position (call_user_func_array
                // with `&$x` elements) is read when zpp reaches it: an
                // earlier argument's __toString may have changed it.
                if user && !sp.by_ref && matches!(args[i], Value::Ref(_)) {
                    args[i] = deref(&args[i]);
                }
                // (php parses in order: a path before it with a NUL byte
                // fails first)
                let first =
                    |e: Thrown, args: &[Value]| path_error(name, sig, &args[..i]).unwrap_or(e);
                if sp.kind == Zpp::Callable {
                    if let Err(e) = self.zpp_callable(name, sp, i, &args[i]) {
                        return Err(first(e, args));
                    }
                    continue;
                }
                let got = if sp.by_ref {
                    // `array &$array` (sort, usort, array_push, …): the
                    // referenced value must already be an array.
                    match deref(&args[i]) {
                        Value::Array(_) => Got::Keep,
                        Value::Null if sp.nullable => Got::Keep,
                        Value::Object(_) | Value::Closure(_) if sp.kind == Zpp::ArrayOrObject => {
                            Got::Keep
                        }
                        _ if user => Got::Fail,
                        _ => Got::Keep,
                    }
                } else if user && i < prefix {
                    self.zpp_arg(name, sp, i, &args[i], strict)
                        .map_err(|e| first(e, args))?
                } else if user {
                    self.zpp_generic_arg(name, sp, i, &args[i], strict)
                        .map_err(|e| first(e, args))?
                } else {
                    self.zpp_object_arg(sp, &args[i], false)?
                };
                match got {
                    Got::Keep => {}
                    Got::KeepStr => {
                        if !frameless && i < 64 {
                            *shown_str |= 1 << i;
                        }
                    }
                    Got::Set(v) => {
                        use Zpp::*;
                        let in_place = !frameless
                            && match sp.kind {
                                Str | ArrayOrStr | ObjectOrStr | Number | NumberOrStr | Class => {
                                    true
                                }
                                StrOrLong => matches!(v, Value::Str(_)),
                                _ => false,
                            };
                        let old = std::mem::replace(&mut args[i], v);
                        if !in_place {
                            undo.push((i, old));
                            continue;
                        }
                        if let Some(shown) = shown {
                            // SAFETY: `shown` points at a copy of the
                            // arguments, which lives through this call, and
                            // no reference into it is held here.
                            unsafe { *shown.as_ptr().add(i) = args[i].clone() };
                        }
                        if matches!(old, Value::Object(_)) {
                            self.zpp_freed(old);
                        }
                    }
                    Got::Fail => {
                        if let Some(e) = path_error(name, sig, &args[..i]) {
                            return Err(e);
                        }
                        let given = rhp_builtins::zval_value_name(self, &deref(&args[i]));
                        let ty = rhp_bytecode::signatures::zpp_type_of(name, sp.name)
                            .or_else(|| sp.kind.expected(sp.nullable))
                            .unwrap_or(sp.ty);
                        return Err(Thrown::type_error(format!(
                            "{name}(): Argument #{}{} must be of type {ty}, {given} given",
                            i + 1,
                            arg_label(sp),
                        )));
                    }
                }
            }
        }
        // Elements stringified inside the builtin (zval_get_string).
        if let ("implode" | "join", Some(Value::Array(a))) = (name, args.first()) {
            let hits: Vec<ArrayKey> = a
                .iter()
                .filter(|(_, v)| self.is_stringable(&deref(v)))
                .map(|(k, _)| k.clone())
                .collect();
            if !hits.is_empty() {
                let mut a = a.clone();
                for k in hits {
                    let v = deref(a.get(&k).unwrap_or(&Value::Null));
                    let s = self.to_string_vm(&v)?;
                    a.insert(k, Value::str(s));
                }
                args[0] = Value::Array(a);
            }
        }
        Ok(())
    }

    /// zend_parse_arg_str_weak's zval_ptr_dtor of an argument whose string
    /// took its place. What the destructor throws is there when the builtin
    /// returns, unless another object is to be made a string.
    #[cold]
    #[inline(never)]
    fn zpp_freed(&mut self, old: Value) {
        drop(old);
        if self.release_pending() {
            if let Err(t) = self.collect_released_now() {
                self.pending_throw.get_or_insert(t);
            }
        }
    }

    /// An object with `__toString()` or an internal class's `cast_object`.
    fn is_stringable(&self, v: &Value) -> bool {
        match v {
            Value::Object(h) => {
                self.handlers_of(h).is_some_and(|t| t.cast_object.is_some())
                    || self
                        .lookup_method(h.borrow().class, b"__tostring")
                        .is_some()
            }
            _ => false,
        }
    }

    /// One argument from user code, parsed for its parameter's [`Zpp`] in
    /// the caller's mode (zend_parse_arg_*_weak, or the strict fast paths).
    fn zpp_arg(
        &mut self,
        name: &str,
        sp: &ScalarParam,
        i: usize,
        v: &Value,
        strict: bool,
    ) -> Result<Got, Thrown> {
        use Zpp::*;
        match sp.kind {
            Class => return self.zpp_class(name, sp, i, v, strict),
            Resource | Stream => return self.zpp_resource(name, sp, i, v),
            Object => {
                let ok = matches!(v, Value::Null) && sp.nullable || self.is_a_named(v, sp.class());
                return Ok(if ok { Got::Keep } else { Got::Fail });
            }
            _ => {}
        }
        if matches!(sp.kind, ObjectOrStr | ObjectOrLong) && self.is_a_named(v, sp.class()) {
            return Ok(Got::Keep);
        }
        if let Value::Null = v {
            if sp.nullable {
                return Ok(Got::Keep);
            }
            if strict || sp.kind == Array {
                return Ok(Got::Fail);
            }
            let msg = format!(
                "{name}(): Passing null to parameter #{}{} of type {} is deprecated",
                i + 1,
                arg_label(sp),
                sp.ty
            );
            self.diag(E_DEPRECATED, &msg)?;
            return Ok(match sp.kind {
                Long | Number | StrOrLong | NumberOrStr | ArrayOrLong | ObjectOrLong => {
                    Got::Set(Value::Int(0))
                }
                Double => Got::Set(Value::Float(0.0)),
                Bool => Got::Set(Value::Bool(false)),
                Str | ArrayOrStr | ObjectOrStr => Got::KeepStr,
                Array | ArrayOrObject | Class | Resource | Stream | Callable | Object | Other => {
                    Got::Keep
                }
            });
        }
        let ok = match (sp.kind, v) {
            (Str | StrOrLong | NumberOrStr | ArrayOrStr | ObjectOrStr, Value::Str(_)) => true,
            (
                Long | Number | StrOrLong | NumberOrStr | ArrayOrLong | ObjectOrLong,
                Value::Int(_),
            ) => true,
            (Double | Number | NumberOrStr, Value::Float(_)) => true,
            (Bool, Value::Bool(_)) => true,
            (Array | ArrayOrStr | ArrayOrLong, Value::Array(_)) => true,
            // SSTH exception: an int is a float in either mode.
            (Double, Value::Int(n)) => return Ok(Got::Set(Value::Float(*n as f64))),
            (Other, _) => return self.zpp_object_arg(sp, v, true),
            _ => false,
        };
        if ok {
            return Ok(Got::Keep);
        }
        if strict {
            return Ok(Got::Fail);
        }
        Ok(match sp.kind {
            Str | ArrayOrStr | ObjectOrStr => match v {
                Value::Float(f) => {
                    self.nan_coerced(*f, "string")?;
                    Got::KeepStr
                }
                Value::Int(_) | Value::Bool(_) => Got::KeepStr,
                _ => self.zpp_str_object(v)?,
            },
            Long | ArrayOrLong | ObjectOrLong => self.zpp_long(v)?,
            StrOrLong => match self.zpp_long(v)? {
                Got::Fail => match v {
                    // Not an int (NAN, INF, out of range): a string.
                    Value::Float(f) => {
                        self.nan_coerced(*f, "string")?;
                        Got::Set(Value::str(conv::to_string_bytes(v)))
                    }
                    _ => self.zpp_str_object(v)?,
                },
                got => got,
            },
            Double => match v {
                Value::Bool(b) => Got::Set(Value::Float(*b as i64 as f64)),
                Value::Str(s) => match conv::numeric_string(s.as_bytes()) {
                    Some(conv::Num::Int(n)) => Got::Set(Value::Float(n as f64)),
                    Some(conv::Num::Float(f)) => Got::Set(Value::Float(f)),
                    None => Got::Fail,
                },
                _ => Got::Fail,
            },
            Bool => match v {
                Value::Int(_) | Value::Float(_) | Value::Str(_) => {
                    if let Value::Float(f) = v {
                        self.nan_coerced(*f, "bool")?;
                    }
                    Got::Set(Value::Bool(conv::to_bool(v)))
                }
                _ => Got::Fail,
            },
            Number => match v {
                Value::Bool(b) => Got::Set(Value::Int(*b as i64)),
                Value::Str(s) => match conv::numeric_string(s.as_bytes()) {
                    Some(conv::Num::Int(n)) => Got::Set(Value::Int(n)),
                    Some(conv::Num::Float(f)) => Got::Set(Value::Float(f)),
                    None => Got::Fail,
                },
                _ => Got::Fail,
            },
            NumberOrStr => match v {
                Value::Bool(b) => Got::Set(Value::Int(*b as i64)),
                _ => self.zpp_str_object(v)?,
            },
            Array | ArrayOrObject | Class | Resource | Stream | Callable | Object | Other => {
                Got::Fail
            }
        })
    }

    /// The builtin with the arguments at `args` is done.
    #[inline(always)]
    pub(crate) fn forget_passed(&mut self, args: &[Value]) {
        if !self.passed_args.is_empty() {
            self.forget_passed_args(args);
        }
    }

    #[cold]
    #[inline(never)]
    fn forget_passed_args(&mut self, args: &[Value]) {
        // (By address: a fiber's calls come and go on their own.)
        let of = args.as_ptr();
        let Some(i) = self.passed_args.iter().rposition(|p| p.0 == of) else {
            return;
        };
        let (_, old) = self.passed_args.remove(i);
        if self.release_pending() {
            // (In the arguments' order.)
            let passed = |(i, v)| match old.iter().find(|(p, _)| *p == i) {
                Some((_, old)) => old,
                None => v,
            };
            self.note_drops(args.iter().enumerate().map(passed));
        }
    }

    /// Argument `i` of the running builtin `n` as a trace shows it.
    pub(crate) fn traced_arg(&self, n: &crate::NativeCall, i: usize, v: &Value) -> Value {
        if i < 64 && n.shown_str >> i & 1 != 0 {
            return Value::str(conv::to_string_bytes(&deref(v)));
        }
        let at = n.args.cast::<Value>();
        let passed = self.passed_args.iter().rev().find(|(of, _)| *of == at);
        match passed.and_then(|(_, old)| old.iter().find(|(p, _)| *p == i)) {
            Some((_, old)) => old.clone(),
            None => deref(v),
        }
    }

    /// Whether `v` is an object of the class `class` (or any, for
    /// `object`).
    #[inline]
    pub(crate) fn is_a_named(&self, v: &Value, class: &str) -> bool {
        match v {
            Value::Object(h) => {
                let c = h.borrow().class;
                class == "object"
                    || self.class(c).name.as_bytes() == class.as_bytes()
                    || self
                        .resolve_class_by_name(class.as_bytes())
                        .is_ok_and(|id| self.instance_of(c, id))
            }
            Value::Closure(_) => matches!(class, "object" | "Closure"),
            _ => false,
        }
    }

    /// Z_PARAM_RESOURCE, or PHP_Z_PARAM_STREAM, which also wants the
    /// resource to be an open stream (in either mode; null only where the
    /// parse allows it).
    fn zpp_resource(
        &mut self,
        name: &str,
        sp: &ScalarParam,
        i: usize,
        v: &Value,
    ) -> Result<Got, Thrown> {
        Ok(match v {
            Value::Resource(_) => {
                if sp.kind == Zpp::Stream && builtins::Host::stream_kind(self, v).is_none() {
                    return Err(Thrown::type_error(format!(
                        "{name}(): Argument #{}{} must be an open stream resource",
                        i + 1,
                        arg_label(sp)
                    )));
                }
                Got::Keep
            }
            Value::Null if sp.nullable => Got::Keep,
            _ => Got::Fail,
        })
    }

    /// zend_parse_arg_class: null where the type allows it, else a string
    /// (a Stringable object in coercive mode), which must name
    /// a class (autoloaded) derived from the parameter's base class when
    /// it has one.
    #[cold]
    fn zpp_class(
        &mut self,
        name: &str,
        sp: &ScalarParam,
        i: usize,
        v: &Value,
        strict: bool,
    ) -> Result<Got, Thrown> {
        let base = rhp_bytecode::signatures::class_param_base(name, sp.name);
        if sp.nullable && matches!(v, Value::Null) {
            return Ok(Got::Keep);
        }
        let or_null = if sp.nullable { " or null" } else { "" };
        let fail = |want: &str, given: &str| {
            Err(Thrown::type_error(format!(
                "{name}(): Argument #{}{} must be {want}{or_null}, {given} given",
                i + 1,
                arg_label(sp)
            )))
        };
        // Only a string or, in coercive mode, a Stringable object names a
        // class.
        let s = match v {
            Value::Str(s) => s.as_bytes().to_vec(),
            Value::Object(_) if !strict => match self.zpp_str_object(v)? {
                Got::Set(s) => conv::to_string_bytes(&s),
                _ => {
                    return fail(
                        "a valid class name",
                        &rhp_builtins::zval_value_name(self, v),
                    )
                }
            },
            _ => {
                return fail(
                    "a valid class name",
                    &rhp_builtins::zval_value_name(self, v),
                )
            }
        };
        let found = builtins::Host::resolve_class_autoload(self, &s)?;
        if let Some(base) = base {
            let derived = found.is_some_and(|id| {
                let class = self.class(id).name.as_bytes().to_vec();
                builtins::Host::reflect_is_a(self, &class, base.as_bytes())
            });
            if !derived {
                let given = format!("\"{}\"", lossless(crate::errors::c_name(&s)));
                return fail(&format!("a class name derived from {base}"), &given);
            }
        } else if found.is_none() {
            let shown = s.split(|&b| b == 0).next().unwrap_or_default();
            let given = format!("\"{}\"", lossless(shown));
            return fail("a valid class name", &given);
        }
        Ok(Got::Set(Value::str(s)))
    }

    /// The checks of a scalar parameter after one the body checks: an
    /// object converts with its string cast where the type takes a string,
    /// arrays only where the type takes one, and null to a non-nullable
    /// scalar is deprecated (to `array`, a TypeError).
    fn zpp_generic_arg(
        &mut self,
        name: &str,
        sp: &ScalarParam,
        i: usize,
        v: &Value,
        strict: bool,
    ) -> Result<Got, Thrown> {
        Ok(match v {
            Value::Null if !sp.nullable && strict => Got::Fail,
            Value::Object(_) if strict && sp.has_str => Got::Fail,
            Value::Null if !sp.nullable => {
                if sp.has_str || sp.ty != "array" {
                    let msg = format!(
                        "{name}(): Passing null to parameter #{}{} of type {} is deprecated",
                        i + 1,
                        arg_label(sp),
                        sp.ty
                    );
                    self.diag(E_DEPRECATED, &msg)?;
                    Got::Keep
                } else {
                    Got::Fail
                }
            }
            Value::Int(_) | Value::Float(_) | Value::Str(_) | Value::Bool(_)
                if sp.ty == "array" || sp.ty == "?array" =>
            {
                Got::Fail
            }
            _ => self.zpp_object_arg(sp, v, true)?,
        })
    }

    /// zend_parse_arg_long_weak for a non-int, non-null value.
    fn zpp_long(&mut self, v: &Value) -> Result<Got, Thrown> {
        Ok(match v {
            Value::Bool(b) => Got::Set(Value::Int(*b as i64)),
            Value::Float(f) => match long_of(*f) {
                None => Got::Fail,
                Some(n) => {
                    if n as f64 != *f {
                        let shown = lossless(&fmt::float_serialize(*f)).into_owned();
                        self.diag(
                            E_DEPRECATED,
                            &format!(
                                "Implicit conversion from float {shown} to int loses precision"
                            ),
                        )?;
                    }
                    Got::Set(Value::Int(n))
                }
            },
            Value::Str(s) => match conv::numeric_string(s.as_bytes()) {
                Some(conv::Num::Int(n)) => Got::Set(Value::Int(n)),
                Some(conv::Num::Float(f)) => match long_of(f) {
                    None => Got::Fail,
                    Some(n) => {
                        if n as f64 != f {
                            let msg = format!(
                                "Implicit conversion from float-string \"{}\" to int loses precision",
                                lossless(s.as_bytes())
                            );
                            self.diag(E_DEPRECATED, &msg)?;
                        }
                        Got::Set(Value::Int(n))
                    }
                },
                None => Got::Fail,
            },
            _ => Got::Fail,
        })
    }

    /// zend_parse_arg_long_weak: `None` when `v` is no number.
    pub(crate) fn long_weak(&mut self, v: &Value) -> Result<Option<i64>, Thrown> {
        Ok(match self.zpp_long(v)? {
            Got::Set(Value::Int(n)) => Some(n),
            _ => None,
        })
    }

    /// php 8.5's warning when NAN converts to a string or a bool.
    fn nan_coerced(&mut self, f: f64, to: &str) -> Result<(), Thrown> {
        if f.is_nan() {
            self.diag(
                builtins::E_WARNING,
                &format!("unexpected NAN value was coerced to {to}"),
            )?;
        }
        Ok(())
    }

    /// zend_parse_arg_str_weak for an object: its `cast_object` to string.
    fn zpp_str_object(&mut self, v: &Value) -> Result<Got, Thrown> {
        if let Value::Object(h) = v {
            // (zend_call_function calls nothing with an exception around.)
            if let Some(t) = self.pending_throw.take() {
                return Err(t);
            }
            if let Some(s) = self.cast_object_vm(h, CastTarget::Str)? {
                return Ok(Got::Set(Value::str(conv::to_string_bytes(&s))));
            }
        }
        Ok(Got::Fail)
    }

    /// The checks a prelude call still gets, and (with `arrays`) those of a
    /// parameter whose type is no [`Zpp`] shape: an object converts with its
    /// string cast where the type takes a string and is a TypeError
    /// otherwise; an array where none is accepted is a TypeError.
    fn zpp_object_arg(&mut self, sp: &ScalarParam, v: &Value, arrays: bool) -> Result<Got, Thrown> {
        Ok(match v {
            _ if matches!(sp.kind, Zpp::Resource | Zpp::Stream) => Got::Keep,
            Value::Object(_) if sp.has_str => self.zpp_str_object(v)?,
            Value::Object(_) | Value::Closure(_) => Got::Fail,
            Value::Array(_) if arrays && !sp.has_arr => Got::Fail,
            _ => Got::Keep,
        })
    }
}

/// What zpp made of one argument.
enum Got {
    Keep,
    /// A scalar zpp converts to a string in place: the builtin converts
    /// it (cheaper than a string per call), a trace shows the string.
    KeepStr,
    Set(Value),
    Fail,
}

impl Vm {
    /// The `$value` argument of a backed enum's from()/tryFrom()
    /// (zend_enum_from_base): `Z_PARAM_LONG` for an int-backed enum, else
    /// `Z_PARAM_STR` (strict) or `Z_PARAM_STR_OR_LONG` with the int turned
    /// into a string.
    pub(crate) fn zpp_enum_value(
        &mut self,
        fname: &str,
        int: bool,
        v: &Value,
        strict: bool,
    ) -> Result<Value, Thrown> {
        let sp = ScalarParam {
            pos: 0,
            name: "value",
            // The stub's declared type (deprecation messages).
            ty: "string|int",
            kind: match (int, strict) {
                (true, _) => Zpp::Long,
                (false, true) => Zpp::Str,
                (false, false) => Zpp::StrOrLong,
            },
            variadic: false,
            nullable: false,
            has_str: !int,
            has_arr: false,
            by_ref: false,
        };
        let got = self.zpp_arg(fname, &sp, 0, v, strict)?;
        let out = match got {
            Got::Keep => v.clone(),
            Got::KeepStr => Value::str(conv::to_string_bytes(v)),
            Got::Set(n) => n,
            Got::Fail => {
                let given = rhp_builtins::zval_value_name(self, v);
                let ty = match sp.kind {
                    Zpp::Long => "int",
                    Zpp::Str => "string",
                    _ => "string|int",
                };
                return Err(Thrown::type_error(format!(
                    "{fname}(): Argument #1 ($value) must be of type {ty}, {given} given"
                )));
            }
        };
        Ok(match out {
            Value::Int(n) if !int => Value::str(n.to_string().into_bytes()),
            other => other,
        })
    }
}

impl Vm {
    /// exit()'s `Z_PARAM_STR_OR_LONG` status: an Int (the exit status) or a
    /// Str (printed), in the caller's typing mode.
    pub(crate) fn zpp_exit_status(&mut self, v: &Value, strict: bool) -> Result<Value, Thrown> {
        let sp = ScalarParam {
            pos: 0,
            name: "status",
            ty: "string|int",
            kind: Zpp::StrOrLong,
            variadic: false,
            nullable: false,
            has_str: true,
            has_arr: false,
            by_ref: false,
        };
        Ok(match self.zpp_arg("exit", &sp, 0, v, strict)? {
            Got::Keep => match v {
                Value::Null => Value::Int(0),
                other => other.clone(),
            },
            Got::KeepStr => Value::str(conv::to_string_bytes(v)),
            Got::Set(n) => n,
            Got::Fail => {
                let given = rhp_builtins::zval_value_name(self, v);
                return Err(Thrown::type_error(format!(
                    "exit(): Argument #1 ($status) must be of type string|int, {given} given"
                )));
            }
        })
    }
}

/// ` ($name)` after "Argument #n", or nothing for a variadic argument
/// (get_function_arg_name has no name past the declared parameters).
fn arg_label(sp: &ScalarParam) -> String {
    if sp.variadic {
        String::new()
    } else {
        format!(" (${})", sp.name)
    }
}

/// zend_dval_to_lval for a float zpp accepts as an int: `None` for NAN and
/// values outside the int range (ZEND_DOUBLE_FITS_LONG).
fn long_of(f: f64) -> Option<i64> {
    const TWO_63: f64 = 9_223_372_036_854_775_808.0;
    (!f.is_nan() && (-TWO_63..TWO_63).contains(&f)).then_some(f as i64)
}
