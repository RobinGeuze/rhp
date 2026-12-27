//! Calls: function, method and static calls, argument passing and by-reference parameters.

use crate::parse::cst::{Access, Argument, Expression, Identifier, PartialArgument, Variable};
use mago_span::HasSpan;
use rhp_bytecode::{CallFlags, ClassRef, Instr, NIdx, Reg};
use rhp_values::{Thrown, Value};

use crate::assign::is_globals_var;
use crate::builder::{PendingSends, ProtoBuilder};
use crate::file::FileCtx;
use crate::names::NameKind;
use crate::oop::Sel;
use crate::prelude::prelude_classes;
use crate::util::{compile_error, strip_dollar};

impl ProtoBuilder<'_> {
    pub(crate) fn compile_call(&mut self, call: &crate::parse::cst::Call) -> Result<Reg, Thrown> {
        use crate::parse::cst::Call;
        match call {
            Call::Function(fc) => self.compile_function_call(fc),
            Call::Method(mc) => {
                self.compile_method_call(mc.object, &mc.method, &mc.argument_list, false)
            }
            Call::StaticMethod(smc) => self.compile_static_call(smc),
            Call::NullSafeMethod(mc) => {
                self.compile_method_call(mc.object, &mc.method, &mc.argument_list, true)
            }
        }
    }

    /// `throw new \Error($msg)` at the current line; the returned register
    /// is never written.
    fn emit_throw_error(&mut self, msg: &str) -> Reg {
        let base = self.alloc_temps(1);
        let k = self.intern_const(Value::str(msg));
        self.emit(Instr::LoadConst { dst: base, k });
        // (Not on the line of a call this is an argument of.)
        self.call_lines.push(self.cur_line);
        let dst = self.emit_throw_new(b"Error", base);
        self.call_lines.pop();
        dst
    }

    /// `throw new $class($message)`, the message in `base`.
    fn emit_throw_new(&mut self, class: &[u8], base: Reg) -> Reg {
        let class = ClassRef::Name(self.intern_name(class));
        let dst = self.alloc_temp();
        self.emit(Instr::New {
            dst,
            class,
            base,
            argc: 1,
            site: 0,
        });
        self.emit(Instr::Throw { src: dst });
        dst
    }

    fn compile_function_call(
        &mut self,
        fc: &crate::parse::cst::FunctionCall,
    ) -> Result<Reg, Thrown> {
        let callee_id: &Identifier = match fc.function {
            Expression::Identifier(id) => id,
            Expression::ConstantAccess(ca) => &ca.name,
            // `$f(...)`, `($expr)(...)`, `$arr[0](...)`: the callee is a runtime
            // value (closure / string name / `[obj, method]` / __invoke object).
            _ => {
                self.call_result_unused = false;
                return self.compile_dynamic_call(fc);
            }
        };
        // Resolve the (possibly namespaced) callee to a primary name + optional
        // global fallback (PHP's fall-back-to-global for unqualified calls).
        // `clone(...)` always names the global clone() (ZEND_NAME_FQ).
        if is_clone_name(callee_id) {
            if let [Argument::Positional(p)] = fc.argument_list.arguments.nodes {
                if p.ellipsis.is_none() {
                    // zend_compile_func_clone: ZEND_CLONE.
                    self.call_result_unused = false;
                    let src = self.compile_expr(p.value)?;
                    let dst = self.alloc_temp();
                    self.emit(Instr::CloneObj { dst, src });
                    return Ok(dst);
                }
            }
            return self.compile_named_call(fc, b"clone".to_vec(), None, None);
        }
        let (name_bytes, fallback) = self.cx.resolve_name(callee_id, NameKind::Func);
        // zend_compile_call: `assert` as written in a namespace, or a name
        // resolving to the global `assert`.
        let is_assert = match &fallback {
            Some(_) => crate::names::identifier_raw(callee_id).eq_ignore_ascii_case(b"assert"),
            None => name_bytes.eq_ignore_ascii_case(b"assert"),
        };
        if is_assert {
            return self.compile_assert(fc, name_bytes, fallback);
        }
        self.compile_named_call(fc, name_bytes, fallback, None)
    }

    /// zend_compile_assert: nothing at all under zend.assertions=-1;
    /// otherwise ZEND_ASSERT_CHECK skips the call at run time when
    /// assertions are off, and a lone argument gets the exported
    /// expression as its description.
    fn compile_assert(
        &mut self,
        fc: &crate::parse::cst::FunctionCall,
        name_bytes: Vec<u8>,
        fallback: Option<Vec<u8>>,
    ) -> Result<Reg, Thrown> {
        if (self.cx.builtins.assertions)() < 0 {
            self.call_result_unused = false;
            self.scanner_diags(crate::parse::cst::Node::ArgumentList(&fc.argument_list));
            let dst = self.alloc_temp();
            self.emit(Instr::LoadBool { dst, b: true });
            return Ok(dst);
        }
        let extra = match fc
            .argument_list
            .arguments
            .iter()
            .collect::<Vec<_>>()
            .as_slice()
        {
            // The description goes after the spread: php's argument order check.
            [Argument::Positional(p)] if p.ellipsis.is_some() => {
                self.cx.fatal(
                    p.span().start.offset,
                    "Cannot use positional argument after argument unpacking".to_string(),
                );
                None
            }
            [arg] => Some((
                matches!(arg, Argument::Named(_)),
                crate::ast_export::assert_message(self.cx.src, arg),
            )),
            _ => None,
        };
        let res = self.alloc_temp();
        let check = self.code.len();
        self.emit(Instr::Nop);
        let r = self.compile_named_call(fc, name_bytes, fallback, extra)?;
        self.emit(Instr::Mov { dst: res, src: r });
        let target = self.here();
        self.code[check] = Instr::AssertCheck { dst: res, target };
        Ok(res)
    }

    /// A call to a function by name; `extra` is an argument the compiler
    /// adds after the written ones (assert()'s description; named when
    /// the written one is).
    fn compile_named_call(
        &mut self,
        fc: &crate::parse::cst::FunctionCall,
        name_bytes: Vec<u8>,
        fallback: Option<Vec<u8>>,
        extra: Option<(bool, Vec<u8>)>,
    ) -> Result<Reg, Thrown> {
        let result_unused = std::mem::take(&mut self.call_result_unused);

        // Spread / named-argument call `foo(...$args)` / `foo(b: 1)`: marshal
        // args into an array, emit CallV (the VM places named arguments).
        // php special-compiles none of these (zend_try_compile_special_func
        // gives up on unpacking and named arguments), so no CallFlags.
        // A file function not compiled yet is called by name: php checks
        // its arguments when the call runs (SEND_FUNC_ARG).
        let is_late = |cx: &FileCtx, fallback: Option<&Vec<u8>>| {
            let at = fc.span().start.offset;
            [Some(&name_bytes), fallback]
                .into_iter()
                .flatten()
                .find_map(|n| cx.sig_ends.get(&n.to_ascii_lowercase()))
                .is_some_and(|end| *end > at)
        };
        if has_spread(&fc.argument_list) || has_named(&fc.argument_list) {
            let mut known = self.known_params(&name_bytes, &fallback);
            if let Some(k) = &mut known {
                k.by_name = fallback.is_some() || is_late(self.cx, None);
            }
            if known.is_none() {
                self.init_call(&fc.argument_list, &name_bytes, &fallback);
            }
            // An unknown function asked about by-reference parameters:
            // resolved (INIT_FCALL_BY_NAME) before the arguments run.
            let target = (known.is_none() && self.needs_ref_target(&fc.argument_list)).then(|| {
                let mut callee = None;
                ArgRefTarget::Func(self.resolve_callee(&mut callee, &name_bytes, &fallback))
            });
            let args =
                self.build_args_array_known(Some(&fc.argument_list), known.as_ref(), target)?;
            if let Some((named, msg)) = &extra {
                let k = self.intern_const(Value::str(msg.clone()));
                let val = self.alloc_temp();
                self.emit(Instr::LoadConst { dst: val, k });
                let taken = fc
                    .argument_list
                    .arguments
                    .iter()
                    .any(|a| matches!(a, Argument::Named(n) if n.name.value == b"description"));
                if taken {
                    self.emit_throw_error(
                        "Named parameter $description overwrites previous argument",
                    );
                } else if *named {
                    let k = self.intern_const(Value::str("description"));
                    let key = self.alloc_temp();
                    self.emit(Instr::LoadConst { dst: key, k });
                    self.emit(Instr::ArrSet {
                        arr: args,
                        key,
                        val,
                    });
                } else {
                    self.emit(Instr::ArrPush { arr: args, val });
                }
            }
            let name = self.intern_name(&name_bytes);
            let fb = self.intern_fallback(&fallback);
            let dst = self.alloc_temp();
            self.emit(Instr::CallV {
                dst,
                name,
                args,
                fallback: fb,
                site: 0,
            });
            return Ok(dst);
        }

        // A function disable_functions removed is no longer php's own.
        let own = |lc: &[u8]| {
            fallback.is_none()
                && name_bytes.eq_ignore_ascii_case(lc)
                && builtin_sig(self.cx, lc).is_some()
        };
        let (is_sprintf, is_printf, is_array_map) =
            (own(b"sprintf"), own(b"printf"), own(b"array_map"));
        if is_sprintf {
            if let Some(r) =
                self.sprintf_rope(&fc.argument_list.arguments.iter().collect::<Vec<_>>())?
            {
                return Ok(r);
            }
        }
        if is_printf {
            let args = fc.argument_list.arguments.iter().collect::<Vec<_>>();
            if let Some(r) = self.compile_printf(&args, result_unused)? {
                return Ok(r);
            }
        }
        if is_array_map {
            if let [Argument::Positional(f), Argument::Positional(a)] =
                fc.argument_list.arguments.nodes
            {
                if array_map_is_loop(self.cx, f.value, a.value)
                    && self.have_builtins(&ARRAY_MAP_CHECK)
                {
                    return self.compile_array_map(f.value, a.value);
                }
            }
        }

        // Per-parameter by-ref flags of the (statically-known) callee: a user
        // function's recorded signature (tried under the namespaced name, then the
        // global fallback), or a known by-ref builtin (always global).
        let name_lc = name_bytes.to_ascii_lowercase();
        let global_lc = fallback.as_ref().map(|f| f.to_ascii_lowercase());
        let sig = self
            .cx
            .sigs
            .get(&name_lc)
            .cloned()
            .or_else(|| {
                global_lc
                    .as_ref()
                    .and_then(|g| self.cx.sigs.get(g).cloned())
            })
            .or_else(|| {
                builtin_by_ref(
                    self.cx,
                    global_lc.as_deref().unwrap_or(&name_lc),
                    fc.argument_list.arguments.len(),
                )
            })
            .or_else(|| {
                engine_helper(self.cx, global_lc.as_deref().unwrap_or(&name_lc)).then(Vec::new)
            });
        // A user function's parameter names, and a by-reference variadic's
        // later positions.
        let user_meta = self
            .cx
            .sig_names
            .get(&name_lc)
            .or_else(|| global_lc.as_ref().and_then(|g| self.cx.sig_names.get(g)))
            .cloned();
        let sig = match (sig, &user_meta) {
            (Some(mut s), Some((_, true))) if s.last() == Some(&true) => {
                s.resize(s.len().max(fc.argument_list.arguments.len()), true);
                Some(s)
            }
            (s, _) => s,
        };
        // The builtin whose stub gave `sig` (not a user function of the file).
        let builtin = (!self.cx.sigs.contains_key(&name_lc)
            && !global_lc
                .as_ref()
                .is_some_and(|g| self.cx.sigs.contains_key(g)))
        .then(|| builtin_sig(self.cx, global_lc.as_deref().unwrap_or(&name_lc)))
        .flatten();
        if sig.is_none() && builtin.is_none() {
            self.init_call(&fc.argument_list, &name_bytes, &fallback);
        }
        // `@prefer-ref` positions of the builtin (array_multisort, extract): a
        // non-variable argument is passed by value, silently.
        let prefer_ref = |i: usize| {
            use rhp_bytecode::signatures::Signature;
            builtin.is_some_and(|f| f.prefer_ref(i))
        };

        // Compile each arg into a value reg, or (for a by-ref param) note the
        // variable's CV so it can be materialized as a reference.
        enum ArgSlot<'e> {
            Value(Reg),
            Ref(Reg),
            /// A by-ref argument that is a property / array-element lvalue.
            RefLval(&'e Expression<'e>),
            /// A call result for a by-ref parameter (a value notices).
            NoRef(Reg),
            /// SEND_VAR_EX of a variable to an unresolved function.
            VarEx {
                cv: Reg,
                func: Reg,
                idx: u16,
            },
            /// A reference or a value, passed on as it is.
            Pass(Reg),
        }
        // php compiles `in_array($x, [...], FLAG)` with a literal flag to
        // ZEND_IN_ARRAY, which never type-checks the flag.
        let in_array_flag = self.in_array_ct_strict(fc, &name_bytes, &fallback);
        // The unresolved callee, looked up (ResolveFunc) for the first
        // argument that needs to ask it about by-reference parameters.
        let mut callee: Option<Reg> = None;
        let mut slots = Vec::new();
        let mut kinds = Vec::new();
        let late = builtin.is_none() && is_late(self.cx, fallback.as_ref());
        let argc = fc.argument_list.arguments.len();
        // The line of each argument's send, set when its slot is made.
        let mut lines = Vec::new();
        let list_line = self.arg_list_line(fc.argument_list.arguments.first());
        // A frameless call reads its variables itself, after everything else
        // in the arguments, on the line it starts at
        // (zend_compile_frameless_icall_ex). A name to be resolved at run
        // time gives none inside the arguments of another such call.
        let global = global_lc.as_deref().unwrap_or(&name_lc);
        let frameless = builtin.is_some()
            && in_array_flag.is_none()
            && extra.is_none()
            && frameless_icall(global, argc)
            && !(self.in_frameless && fallback.is_some());
        // Neither does ZEND_ARRAY_KEY_EXISTS send its operands.
        let key_exists =
            name_lc == b"array_key_exists" && builtin.is_some() && fallback.is_none() && argc == 2;
        let saved_frameless = self.in_frameless;
        self.in_frameless |= frameless && fallback.is_some();
        // The line a plain variable is read at, unless that is its own: the
        // list's when php does not know the function while compiling.
        let var_line = if frameless {
            Some(self.cur_line)
        } else {
            (late || fallback.is_some()).then_some(list_line)
        };
        // INIT_USER_CALL checks the callback before the other arguments.
        let user_call = fallback.is_none()
            && builtin.is_some()
            && matches!(&name_lc[..], b"call_user_func" | b"call_user_func_array")
            && compiled_inline(&name_lc, argc)
            && !ct_bound_callee(self.cx, &fc.argument_list)
            && (args_run_code(fc.argument_list.arguments.iter().skip(1))
                || self
                    .cx
                    .line_of(fc.argument_list.right_parenthesis.start.offset)
                    != self.cur_line);
        // (An operand of a frameless call is a temporary like any other.)
        let from = self
            .args_start(fc.argument_list.arguments.iter())
            .filter(|_| !(frameless || key_exists));
        let mut starts = Vec::new();
        let mut unchecked: Vec<rhp_bytecode::SentTemp> = Vec::new();
        for (i, arg) in fc.argument_list.arguments.iter().enumerate() {
            if i > 0 {
                lines.push(self.cur_line);
            }
            if !unchecked.is_empty() && arg_may_write(arg) {
                let func = self.resolve_callee(&mut callee, &name_bytes, &fallback);
                let t = ArgRefTarget::Func(func);
                self.emit_send_check(t, rhp_bytecode::NO_ARGS, &mut unchecked);
            }
            if from.is_some() {
                starts.push((self.here(), self.next_temp));
            }
            let p = match arg {
                Argument::Positional(p) if p.ellipsis.is_none() => p,
                Argument::Positional(_) => {
                    return Err(Thrown::unsupported(
                        "argument spread",
                        "call-site spread is deferred",
                    ))
                }
                Argument::Named(_) => {
                    return Err(Thrown::unsupported("named arguments", "deferred"))
                }
            };
            let by_ref = sig
                .as_ref()
                .and_then(|s| s.get(i).copied())
                .unwrap_or(false);
            if by_ref {
                let value = unparen(p.value);
                let send = self.send_kind(value);
                let list = fc.argument_list.arguments.nodes;
                match value {
                    Expression::Variable(Variable::Direct(d)) if send.is_none() => {
                        let cv = self.cv(strip_dollar(d.name));
                        if self.later_arg_sees(list, i, strip_dollar(d.name)) {
                            let t = self.alloc_temp();
                            self.emit(Instr::MakeRef { dst: t, cv });
                            slots.push(ArgSlot::Pass(t));
                        } else {
                            slots.push(ArgSlot::Ref(cv))
                        }
                    }
                    // `sort($a['k'])`, `array_push($this->items, …)`.
                    // An element of a temporary: a compile error for a
                    // known callee, an Error for one php does not know yet.
                    Expression::ArrayAccess(_)
                    | Expression::ArrayAppend(_)
                    | Expression::Access(Access::Property(_))
                        if send.is_none() && late && self.func_arg_root(value) == Some(true) =>
                    {
                        match value {
                            Expression::ArrayAccess(a) => {
                                self.compile_expr(a.array)?;
                                self.compile_expr(a.index)?;
                            }
                            Expression::ArrayAppend(a) => {
                                self.compile_expr(a.array)?;
                            }
                            Expression::Access(Access::Property(p)) => {
                                self.compile_expr(p.object)?;
                            }
                            _ => {}
                        }
                        let r = self
                            .emit_throw_error("Cannot use temporary expression in write context");
                        slots.push(ArgSlot::Value(r));
                    }
                    Expression::ArrayAccess(_)
                    | Expression::ArrayAppend(_)
                    | Expression::Access(Access::Property(_))
                    | Expression::Access(Access::StaticProperty(_))
                    | Expression::Variable(Variable::Indirect(_) | Variable::Nested(_))
                        if send.is_none() =>
                    {
                        // Fetched for writing before a later argument runs
                        // code or reads the container.
                        if later_arg_may_write(list, i) {
                            let t = self.alloc_temp();
                            self.make_ref_lval(value, t)?;
                            self.reclaim_temps(t + 1);
                            slots.push(ArgSlot::Pass(t));
                        } else {
                            slots.push(ArgSlot::RefLval(value))
                        }
                    }
                    // A call result (or `new`, `$a =& $b`) for a by-ref
                    // parameter: php's SEND_VAR_NO_REF passes a reference
                    // as it is, a value with "Only variables should be passed
                    // by reference". prefer-ref parameters take it silently.
                    _ if send == Some(rhp_bytecode::SEND_VAR) => {
                        let r = self.compile_expr(p.value)?;
                        if prefer_ref(i) {
                            slots.push(ArgSlot::Value(r))
                        } else {
                            slots.push(ArgSlot::NoRef(r))
                        }
                    }
                    _ if prefer_ref(i) => slots.push(ArgSlot::Value(self.compile_expr(p.value)?)),
                    // zend_cannot_pass_by_reference: a catchable Error raised
                    // when the argument is sent, after its expression runs.
                    // A variadic parameter is not named.
                    _ if builtin.is_some() => {
                        let f = builtin.expect("checked");
                        self.compile_expr(p.value)?;
                        let named = f
                            .params
                            .get(i)
                            .filter(|p| !p.variadic())
                            .map(|p| format!(" (${})", p.name))
                            .unwrap_or_default();
                        let msg = format!(
                            "{}(): Argument #{}{named} could not be passed by reference",
                            f.name,
                            i + 1
                        );
                        slots.push(ArgSlot::Value(self.emit_throw_error(&msg)));
                    }
                    // zend_cannot_pass_by_reference, raised at run time.
                    _ => {
                        self.compile_expr(p.value)?;
                        let named = user_meta
                            .as_ref()
                            .filter(|(names, variadic)| !(*variadic && i + 1 >= names.len()))
                            .and_then(|(names, _)| names.get(i))
                            .map(|n| format!(" (${})", String::from_utf8_lossy(n)))
                            .unwrap_or_default();
                        let msg = format!(
                            "{}(): Argument #{}{named} could not be passed by reference",
                            String::from_utf8_lossy(&name_bytes),
                            i + 1
                        );
                        slots.push(ArgSlot::Value(self.emit_throw_error(&msg)));
                    }
                }
            } else if let Some((arr, skip, len)) = (fallback.is_none()
                && builtin.is_some()
                && (i, &name_lc[..]) == (1, b"call_user_func_array")
                && argc == 2)
                .then(|| self.sliced_args(p.value))
                .flatten()
            {
                let arr = self.compile_expr(arr)?;
                let len = self.compile_expr(len)?;
                let dst = self.alloc_temp();
                let callee = match slots.first() {
                    Some(ArgSlot::Value(r)) => *r,
                    _ => rhp_bytecode::NO_ARGS,
                };
                self.emit(Instr::SliceArgs {
                    callee,
                    dst,
                    arr,
                    len,
                    skip,
                });
                slots.push(ArgSlot::Value(dst));
            } else if let (2, Some(b)) = (i, in_array_flag) {
                let dst = self.alloc_temp();
                self.emit(Instr::LoadBool { dst, b });
                slots.push(ArgSlot::Value(dst));
            } else if let (None, None, Some(var)) = (&sig, builtin, send_var_ex_name(p.value)) {
                // A function the compiler does not know (another file's, or
                // declared later): php's SEND_VAR_EX asks it at run time
                // whether the parameter is by reference.
                let cv = self.cv(var);
                let func = self.resolve_callee(&mut callee, &name_bytes, &fallback);
                let idx = i as u16;
                self.cur_line = list_line;
                if !later_arg_may_write_list(&fc.argument_list, i) {
                    slots.push(ArgSlot::VarEx { cv, func, idx });
                } else {
                    // a later argument may change the variable: send it now
                    let t = self.alloc_temp();
                    self.emit(Instr::SendVarEx {
                        dst: t,
                        cv,
                        func,
                        idx,
                    });
                    slots.push(ArgSlot::Pass(t));
                }
            } else if sig.is_none() && builtin.is_none() && self.sends_func_arg(p.value) {
                // SEND_FUNC_ARG for an element or property of a variable
                let func = self.resolve_callee(&mut callee, &name_bytes, &fallback);
                let t =
                    self.compile_func_arg(p.value, ArgRefTarget::Func(func), ArgAt::Pos(i as u16))?;
                self.reclaim_temps(t + 1);
                slots.push(ArgSlot::Pass(t));
            } else {
                // A variable's value is taken when its argument is evaluated
                // (php's SEND_VAR), before later arguments can change it.
                // A file function not compiled yet is called by name: `[]`
                // in its argument fails at run time (SEND_FUNC_ARG).
                let mut kind = None;
                if sig.is_none() && builtin.is_none() {
                    kind = self.send_kind(p.value);
                    if let Some(k) = kind {
                        kinds.push((i as u16, k));
                    }
                }
                let saved = self.func_arg_read;
                self.func_arg_read |= late;
                let r = self.compile_expr(p.value);
                self.func_arg_read = saved;
                let r = r?;
                if send_var_ex_name(p.value).is_some() {
                    self.cur_line = var_line.unwrap_or(self.cur_line);
                }
                unchecked.extend(kind.map(|kind| rhp_bytecode::SentTemp {
                    idx: i as u16,
                    name: rhp_bytecode::NO_NAME,
                    kind,
                    reg: r,
                }));
                if kind == Some(rhp_bytecode::SEND_VAR) {
                    slots.push(ArgSlot::Pass(r));
                    continue;
                }
                if user_call && i == 0 {
                    let callee = self.alloc_temp();
                    // (The callback goes with the call.)
                    self.emit(if r as usize >= self.cv_map.len() {
                        Instr::MovTake {
                            dst: callee,
                            src: r,
                        }
                    } else {
                        Instr::Mov {
                            dst: callee,
                            src: r,
                        }
                    });
                    let name = self.intern_name(&name_lc);
                    self.emit(Instr::InitUserCall { callee, name });
                    self.free_callee(p.value, callee);
                    slots.push(ArgSlot::Value(callee));
                    continue;
                }
                if i == 0
                    && fallback.is_none()
                    && builtin.is_some()
                    && matches!(&name_lc[..], b"call_user_func" | b"call_user_func_array")
                    && compiled_inline(&name_lc, argc)
                {
                    self.free_callee(p.value, r);
                }
                let r = if frameless || key_exists {
                    r
                } else {
                    let writes = later_arg_may_write_list(&fc.argument_list, i);
                    self.snapshot_arg(writes, p.value, r)
                };
                slots.push(ArgSlot::Value(r));
            }
        }
        self.in_frameless = saved_frameless;
        if let Some((_, msg)) = &extra {
            let k = self.intern_const(Value::str(msg.clone()));
            let r = self.alloc_temp();
            self.emit(Instr::LoadConst { dst: r, k });
            slots.push(ArgSlot::Value(r));
        }
        let argc = slots.len() as u16;
        let base = self.alloc_temps(argc);
        if !kinds.is_empty() {
            self.pending_sends = Some(PendingSends {
                base,
                kinds,
                vars: Vec::new(),
            });
        }
        if let Some((_, first)) = from {
            // (The arguments stay where they were computed until all are.)
            for (i, &(start, to)) in starts.iter().enumerate() {
                if to > first {
                    let end = starts.get(i + 1).map_or(self.here(), |s| s.0);
                    self.args_end(Some((start, first)), end, to, None);
                }
            }
        }
        let last_line = self.cur_line;
        if key_exists {
            lines.clear();
        }
        for (i, slot) in slots.into_iter().enumerate() {
            self.cur_line = lines.get(i).copied().unwrap_or(last_line);
            let dst = base + i as Reg;
            match slot {
                // A temporary holding the argument is dead once it is in
                // the window.
                ArgSlot::Value(r) if r as usize >= self.cv_map.len() => {
                    self.emit(Instr::MovTake { dst, src: r })
                }
                ArgSlot::Value(r) => self.emit(Instr::Mov { dst, src: r }),
                ArgSlot::Ref(cv) => self.emit(Instr::MakeRef { dst, cv }),
                ArgSlot::NoRef(src) => self.emit(Instr::SendNoRef { dst, src }),
                ArgSlot::RefLval(expr) => self.make_ref_lval(expr, dst)?,
                ArgSlot::VarEx { cv, func, idx } => {
                    self.emit(Instr::SendVarEx { dst, cv, func, idx })
                }
                ArgSlot::Pass(src) => self.emit(Instr::PassArg { dst, src }),
            }
        }
        let mut flags = call_flags(&name_bytes, fallback.as_deref(), argc as usize);
        if flags.contains(CallFlags::USER_CALL) && ct_bound_callee(self.cx, &fc.argument_list) {
            flags.insert(CallFlags::CT_BOUND);
        }
        if user_call {
            flags.insert(CallFlags::CHECKED);
        }
        if result_unused {
            flags.insert(CallFlags::RESULT_UNUSED);
        }
        let name = self.intern_name(&name_bytes);
        let fb = self.intern_fallback(&fallback);
        let dst = self.alloc_temp();
        // What php compiles to an opcode of its own has the line reached by
        // the arguments, a call that of its name.
        let own = flags.contains(CallFlags::INLINE) || flags.contains(CallFlags::USER_CALL);
        if own {
            self.call_lines.push(self.cur_line);
        }
        self.emit(Instr::Call {
            dst,
            name,
            base,
            argc,
            fallback: fb,
            flags,
            site: 0,
        });
        if own {
            self.call_lines.pop();
        }
        Ok(dst)
    }

    /// A reference to the element, property or variable by name `e` in `dst`.
    fn make_ref_lval(&mut self, e: &Expression, dst: Reg) -> Result<(), Thrown> {
        let mut steps = Vec::new();
        let root = self.collect_lvalue_steps(e, &mut steps)?;
        self.emit_cursor(root, &steps);
        self.emit(Instr::MakeRefLval { dst });
        Ok(())
    }

    /// zend_compile_func_cufa: the operands of `array_slice($arr, INT, $len)`
    /// as the arguments of call_user_func_array().
    fn sliced_args<'e>(
        &self,
        e: &'e Expression<'e>,
    ) -> Option<(&'e Expression<'e>, u32, &'e Expression<'e>)> {
        let Expression::Call(crate::parse::cst::Call::Function(f)) = unparen(e) else {
            return None;
        };
        let Expression::Identifier(id) = f.function else {
            return None;
        };
        let (name, fallback) = self.cx.resolve_name(id, NameKind::Func);
        if fallback.is_some() || !name.eq_ignore_ascii_case(b"array_slice") {
            return None;
        }
        let plain = |a: &'e Argument<'e>| match a {
            Argument::Positional(p) if p.ellipsis.is_none() => Some(p.value),
            _ => None,
        };
        let mut args = f.argument_list.arguments.iter().map(plain);
        let (Some(Some(arr)), Some(Some(skip)), Some(Some(len)), None) =
            (args.next(), args.next(), args.next(), args.next())
        else {
            return None;
        };
        let Expression::Literal(crate::parse::cst::Literal::Integer(n)) = unparen(skip) else {
            return None;
        };
        let skip = u32::try_from(n.value?)
            .ok()
            .filter(|n| *n <= i32::MAX as u32)?;
        Some((arr, skip, len))
    }

    /// [`Instr::FreeCallee`] for the callable `e` in `callee`, when nothing
    /// else may hold its object.
    fn free_callee(&mut self, e: &Expression, callee: Reg) {
        use crate::parse::cst::ArrayElement;
        let fresh = |e: &Expression| {
            matches!(
                unparen(e),
                Expression::Call(_) | Expression::Instantiation(_) | Expression::Clone(_)
            )
        };
        let of =
            |e: Option<&ArrayElement>| matches!(e, Some(ArrayElement::Value(v)) if fresh(v.value));
        let last = match unparen(e) {
            Expression::Array(a) => of(a.elements.nodes.first()),
            Expression::LegacyArray(a) => of(a.elements.nodes.first()),
            e => fresh(e),
        };
        if last && callee as usize >= self.cv_map.len() {
            self.emit(Instr::FreeCallee { callee });
        }
    }

    /// The check of an unknown callee, where the arguments can show that it
    /// comes before them.
    fn init_call(
        &mut self,
        args: &crate::parse::cst::ArgumentList,
        name: &[u8],
        fallback: &Option<Vec<u8>>,
    ) {
        if args_run_code(args.arguments.iter()) {
            let name = self.intern_name(name);
            let fallback = self.intern_fallback(fallback);
            self.emit(Instr::InitCall {
                name,
                fallback,
                site: 0,
            });
        }
    }

    /// Whether all these builtins can be called: disable_functions may have
    /// removed one [`Self::emit_builtin`] needs where php has an opcode. The
    /// rewrite is left out then, and the function itself called.
    fn have_builtins(&self, names: &[&[u8]]) -> bool {
        names.iter().all(|n| builtin_sig(self.cx, n).is_some())
    }

    /// Call a builtin php's compiler knows, by its global name.
    fn emit_builtin(&mut self, name: &[u8], args: &[Reg]) -> Reg {
        let argc = args.len() as u16;
        let base = self.alloc_temps(argc);
        for (i, &src) in args.iter().enumerate() {
            let dst = base + i as Reg;
            self.emit(Instr::Mov { dst, src });
        }
        let dst = self.alloc_temp();
        let name_idx = self.intern_name(name);
        self.emit(Instr::Call {
            dst,
            name: name_idx,
            base,
            argc,
            fallback: rhp_bytecode::NO_NAME,
            flags: call_flags(name, None, args.len()),
            site: 0,
        });
        dst
    }

    pub(crate) fn load_const(&mut self, v: Value) -> Reg {
        let k = self.intern_const(v);
        let dst = self.alloc_temp();
        self.emit(Instr::LoadConst { dst, k });
        dst
    }

    /// zend_compile_func_printf: a constant format without `%`, or one
    /// [`Self::sprintf_rope`] takes, is an `echo`; the value is the number
    /// of bytes. `None` for any other call.
    fn compile_printf(
        &mut self,
        args: &[&Argument],
        result_unused: bool,
    ) -> Result<Option<Reg>, Thrown> {
        if let [Argument::Positional(p)] = args {
            if let Ok(Value::Str(s)) = crate::fold::fold_const(self.cx, p.value) {
                if !s.as_bytes().contains(&b'%') {
                    let n = s.as_bytes().len() as i64;
                    let k = self.intern_const(Value::Str(s));
                    self.emit(Instr::EchoConst { k });
                    return Ok(Some(self.load_const(Value::Int(n))));
                }
            }
        }
        if !result_unused && !self.have_builtins(&[b"strlen"]) {
            return Ok(None);
        }
        let Some(src) = self.sprintf_rope(args)? else {
            return Ok(None);
        };
        self.emit(Instr::Echo { src });
        if result_unused {
            return Ok(Some(src));
        }
        Ok(Some(self.emit_builtin(b"strlen", &[src])))
    }

    /// zend_compile_func_array_map: `array_map(f(...), $a)` and
    /// `array_map(C::m(...), $a)` as a loop calling the function itself
    /// (see [`array_map_is_loop`]). The class and a function name that is
    /// an expression are evaluated once, before the array.
    fn compile_array_map(
        &mut self,
        callback: &Expression,
        array: &Expression,
    ) -> Result<Reg, Thrown> {
        use crate::parse::cst::{
            ArgumentList, Call, ClassLikeMemberExpressionSelector, ClassLikeMemberSelector,
            FunctionCall, Keyword, Parenthesized, PartialApplication as Pa, StaticMethodCall,
            TokenSeparatedSequence,
        };
        let Expression::PartialApplication(pa) = unparen(callback) else {
            unreachable!("array_map_is_loop")
        };
        // Stand-ins for already computed values, as in `compile_pipe`.
        let span = callback.span();
        let kw = Keyword {
            span,
            value: b"static",
        };
        let (val_expr, class_expr, name_expr) = (
            Expression::Static(&kw),
            Expression::Static(&kw),
            Expression::Static(&kw),
        );
        let class_paren = Parenthesized {
            left_parenthesis: span,
            expression: &class_expr,
            right_parenthesis: span,
        };
        let class_paren = Expression::Parenthesized(&class_paren);
        let mark = self.expr_regs.len();
        let call_line = self.call_lines.last().copied().unwrap_or(self.cur_line);
        let list = pa.get_argument_list();
        let args = partial_apply(callback, &val_expr).expect("array_map_is_loop");
        let argument_list = ArgumentList {
            left_parenthesis: list.left_parenthesis,
            arguments: TokenSeparatedSequence {
                nodes: &args,
                tokens: &[],
            },
            right_parenthesis: list.right_parenthesis,
        };
        let mut bound = Vec::new();
        // The line of the calls: a function name's own, else the last one
        // compiled before the loop. An array php folds has the line it was
        // folded at, that of the array_map() call.
        let mut line = if crate::fold::fold_const(self.cx, array).is_ok() {
            call_line
        } else {
            self.cx.line_of(crate::stmt::last_compiled(self.cx, array))
        };
        let call = match pa {
            Pa::Function(f) => {
                let function = if is_literal_name(f.function) {
                    line = self.cx.line_of(f.function.span().start.offset);
                    f.function
                } else {
                    let r = self.compile_to_temp(f.function)?;
                    bound.push((&name_expr as *const Expression as usize, r));
                    &name_expr
                };
                Call::Function(FunctionCall {
                    function,
                    argument_list,
                })
            }
            Pa::StaticMethod(s) => {
                let class = match s.class {
                    Expression::Identifier(_)
                    | Expression::Self_(_)
                    | Expression::Static(_)
                    | Expression::Parent(_) => s.class,
                    e => {
                        let r = self.compile_to_temp(e)?;
                        bound.push((&class_expr as *const Expression as usize, r));
                        &class_paren
                    }
                };
                let method = match &s.method {
                    ClassLikeMemberSelector::Identifier(_) => s.method.clone(),
                    sel => {
                        self.check_method_name(sel)?;
                        let r = match self.compile_selector(sel)? {
                            Sel::Dyn(r) => self.own_temp(r),
                            Sel::Static(_) => unreachable!("identifier handled above"),
                        };
                        bound.push((&name_expr as *const Expression as usize, r));
                        ClassLikeMemberSelector::Expression(ClassLikeMemberExpressionSelector {
                            left_brace: span,
                            expression: &name_expr,
                            right_brace: span,
                        })
                    }
                };
                Call::StaticMethod(StaticMethodCall {
                    class,
                    double_colon: s.double_colon,
                    method,
                    argument_list,
                })
            }
            Pa::Method(_) => unreachable!("array_map_is_loop"),
        };

        // An undefined variable only fails the check (GET_OP2_ZVAL_PTR_UNDEF).
        let arr = match self.compile_expr(array)? {
            src if src < self.num_cvs => {
                let dst = self.alloc_temp();
                self.emit(Instr::MovIs { dst, src });
                dst
            }
            r => r,
        };
        let saved_line = std::mem::replace(&mut self.cur_line, call_line);
        self.emit_array_map_check(arr);
        self.cur_line = saved_line;

        let result = self.alloc_temp();
        self.emit(Instr::NewArray {
            dst: result,
            cap: 0,
        });
        let pos_reg = self.alloc_temp();
        self.alloc_temp(); // pos_reg + 1: the iterator handle (see FeReset)
        let val = self.alloc_temp();
        let key = self.alloc_temp();
        let reset_pos = self.code.len();
        self.emit(Instr::Nop); // FeReset (needs end)
        let fetch_label = self.here();
        self.emit(Instr::Nop); // FeFetch (needs end)

        let prologue = self.next_temp;
        self.expr_regs.append(&mut bound);
        self.expr_regs
            .push((&val_expr as *const Expression as usize, val));
        self.call_lines.push(line);
        let r = self.compile_call(&call);
        self.call_lines.pop();
        self.expr_regs.truncate(mark);
        self.emit(Instr::ArrSet {
            arr: result,
            key,
            val: r?,
        });
        // What the call used does not outlive the iteration.
        self.emit(Instr::ClearTemps {
            from: val,
            to: val + 1,
        });
        self.emit(Instr::ClearTemps {
            from: prologue,
            to: self.next_temp,
        });
        self.emit(Instr::Jmp {
            target: fetch_label,
        });
        let end = self.here();
        self.code[reset_pos] = Instr::FeReset {
            arr_reg: arr,
            pos_reg,
            src: arr,
            end,
            delegate: false,
        };
        self.code[fetch_label as usize] = Instr::FeFetch {
            arr_reg: arr,
            pos_reg,
            key_cv: key,
            val_cv: val,
            end,
        };
        self.emit(Instr::FeFree {
            arr,
            pos_reg,
            by_ref: false,
            clear_arr: true,
            end: rhp_bytecode::NO_PC,
        });
        Ok(result)
    }

    /// ZEND_TYPE_ASSERT for array_map()'s second argument: the TypeError the
    /// function itself throws, without a frame for it. The type is named as
    /// zend_zval_value_name does.
    fn emit_array_map_check(&mut self, v: Reg) {
        let ok = self.emit_builtin(b"is_array", &[v]);
        let skip = self.code.len();
        self.emit(Instr::Nop);
        let name = self.alloc_temp();
        let is_bool = self.emit_builtin(b"is_bool", &[v]);
        let not_bool = self.code.len();
        self.emit(Instr::Nop);
        let mut done = Vec::new();
        let load = |b: &mut Self, s: &str| {
            let k = b.intern_const(Value::str(s));
            b.emit(Instr::LoadConst { dst: name, k });
        };
        load(self, "true");
        done.push(self.code.len());
        self.emit(Instr::Nop);
        load(self, "false");
        let is_false = self.code.len();
        self.emit(Instr::Nop);
        let target = self.here();
        self.code[not_bool] = Instr::JmpFalse {
            cond: is_bool,
            target,
        };
        // `resource (stream)`, `resource (closed)`
        let src = self.emit_builtin(b"get_debug_type", &[v]);
        self.emit(Instr::Mov { dst: name, src });
        let prefix = self.load_const(Value::str("resource ("));
        let resource = self.emit_builtin(b"str_starts_with", &[name, prefix]);
        let not_resource = self.code.len();
        self.emit(Instr::Nop);
        load(self, "resource");
        let message = self.here();
        self.code[not_resource] = Instr::JmpFalse {
            cond: resource,
            target: message,
        };
        self.code[done[0]] = Instr::JmpTrue {
            cond: v,
            target: message,
        };
        self.code[is_false] = Instr::Jmp { target: message };
        let head = self.load_const(Value::str(
            "array_map(): Argument #2 ($array) must be of type array, ",
        ));
        let tail = self.load_const(Value::str(" given"));
        let half = self.alloc_temp();
        self.emit(Instr::Concat {
            dst: half,
            a: head,
            b: name,
        });
        let base = self.alloc_temps(1);
        self.emit(Instr::Concat {
            dst: base,
            a: half,
            b: tail,
        });
        self.emit_throw_new(b"TypeError", base);
        let target = self.here();
        self.code[skip] = Instr::JmpTrue { cond: ok, target };
    }

    /// The value of `e` in a temporary of its own (ZEND_QM_ASSIGN for a
    /// variable).
    fn compile_to_temp(&mut self, e: &Expression) -> Result<Reg, Thrown> {
        let r = self.compile_expr(e)?;
        Ok(self.own_temp(r))
    }

    fn own_temp(&mut self, src: Reg) -> Reg {
        if src >= self.num_cvs {
            return src;
        }
        let dst = self.alloc_temp();
        self.emit(Instr::Mov { dst, src });
        dst
    }

    /// zend_compile_func_sprintf: `sprintf` with a constant format of only
    /// `%s`, `%d` and `%%` (shorter than 256 bytes) and one argument per
    /// placeholder compiles to string concatenation (php's rope): the
    /// values are evaluated first, `%d` casts to int. `None` when the call
    /// doesn't have that shape.
    fn sprintf_rope(&mut self, args: &[&Argument]) -> Result<Option<Reg>, Thrown> {
        let Some(Argument::Positional(first)) = args.first().copied() else {
            return Ok(None);
        };
        let Ok(Value::Str(fmt)) = crate::fold::fold_const(self.cx, first.value) else {
            return Ok(None);
        };
        let fmt = fmt.as_bytes().to_vec();
        if fmt.len() >= 256 {
            return Ok(None);
        }
        // Literal runs and placeholders ('s' / 'd').
        enum Part {
            Lit(Vec<u8>),
            Val(u8),
        }
        let mut parts = Vec::new();
        let mut lit = Vec::new();
        let mut i = 0;
        while i < fmt.len() {
            if fmt[i] != b'%' {
                lit.push(fmt[i]);
                i += 1;
                continue;
            }
            match fmt.get(i + 1) {
                Some(b'%') => lit.push(b'%'),
                Some(&c @ (b's' | b'd')) => {
                    if !lit.is_empty() {
                        parts.push(Part::Lit(std::mem::take(&mut lit)));
                    }
                    parts.push(Part::Val(c));
                }
                _ => return Ok(None),
            }
            i += 2;
        }
        if !lit.is_empty() {
            parts.push(Part::Lit(lit));
        }
        let placeholders = parts.iter().filter(|p| matches!(p, Part::Val(_))).count();
        if placeholders != args.len() - 1 {
            return Ok(None);
        }
        let mut values = Vec::new();
        for a in &args[1..] {
            let Argument::Positional(p) = *a else {
                return Ok(None);
            };
            values.push(p.value);
        }
        let mut regs = Vec::new();
        for &v in &values {
            regs.push(self.compile_expr(v)?);
        }
        // The conversions report at the line php compiled last.
        if let Some(&v) = values.last() {
            self.cur_line = self.cx.line_of(crate::stmt::last_compiled(self.cx, v));
        }
        let mut regs = regs.into_iter();
        let mut acc: Option<Reg> = None;
        let single = parts.len() == 1;
        for part in parts {
            let r = match part {
                Part::Lit(b) => {
                    let dst = self.alloc_temp();
                    let k = self.intern_const(Value::str(b));
                    self.emit(Instr::LoadConst { dst, k });
                    dst
                }
                Part::Val(c) => {
                    let mut r = regs.next().expect("one value per placeholder");
                    if c == b'd' {
                        let dst = self.alloc_temp();
                        self.emit(Instr::CastInt { dst, a: r });
                        r = dst;
                    }
                    // A one-element rope is a string cast.
                    if single {
                        let dst = self.alloc_temp();
                        self.emit(Instr::CastString { dst, a: r });
                        r = dst;
                    }
                    r
                }
            };
            acc = Some(match acc {
                None => r,
                Some(a) => {
                    let dst = self.alloc_temp();
                    self.emit(Instr::Concat { dst, a, b: r });
                    dst
                }
            });
        }
        let dst = match acc {
            Some(r) => r,
            None => {
                let dst = self.alloc_temp();
                let k = self.intern_const(Value::str(""));
                self.emit(Instr::LoadConst { dst, k });
                dst
            }
        };
        Ok(Some(dst))
    }

    /// zend_compile_func_in_array: a compile-time-resolved `in_array` call
    /// whose haystack is a constant array of only strings and ints (strict)
    /// or only non-numeric strings (not strict), and whose third argument
    /// is a literal or a compile-time constant, becomes ZEND_IN_ARRAY with
    /// the flag's truth value. That value, when the call has this shape.
    fn in_array_ct_strict(
        &self,
        fc: &crate::parse::cst::FunctionCall,
        name: &[u8],
        fallback: &Option<Vec<u8>>,
    ) -> Option<bool> {
        let args = &fc.argument_list.arguments;
        if fallback.is_some() || !name.eq_ignore_ascii_case(b"in_array") || args.len() != 3 {
            return None;
        }
        let arg = |i: usize| match &args[i] {
            Argument::Positional(p) => Some(unparen(p.value)),
            Argument::Named(_) => None,
        };
        let flag = match arg(2)? {
            Expression::Literal(l) => crate::fold::literal_value(l),
            Expression::ConstantAccess(ca) => self.ct_constant(&ca.name)?,
            _ => return None,
        };
        // zend_is_true's warning, raised while compiling, whether or not
        // the call then folds.
        if matches!(flag, Value::Float(f) if f.is_nan()) {
            self.cx.diag_line(
                rhp_values::E_WARNING,
                arg(2)?.span().start.offset,
                self.cur_line,
                "unexpected NAN value was coerced to bool".into(),
            );
        }
        let strict = rhp_values::conv::to_bool(&flag);
        self.in_array_haystack_ok(arg(1)?, strict).then_some(strict)
    }

    /// zend_compile_func_in_array's haystack: a constant array of only
    /// strings and ints (strict) or only non-numeric strings.
    pub(crate) fn in_array_haystack_ok(&self, haystack: &Expression, strict: bool) -> bool {
        if !matches!(haystack, Expression::Array(_) | Expression::LegacyArray(_)) {
            return false;
        }
        let Ok(Value::Array(a)) = crate::fold::fold_const(self.cx, haystack) else {
            return false;
        };
        a.iter().all(|(_, v)| match v {
            Value::Int(_) => strict,
            Value::Str(s) => strict || rhp_values::conv::numeric_string(s.as_bytes()).is_none(),
            _ => false,
        })
    }

    /// zend_try_ct_eval_const: `true`/`false`/`null` in any case, or a
    /// global builtin constant that is not deprecated.
    pub(crate) fn ct_constant(&self, id: &Identifier) -> Option<Value> {
        crate::fold::ct_constant(self.cx, id)
    }

    /// `$f(args)` — call a runtime callable value. The callee is evaluated to a
    /// register and checked before the arguments run; the callee decides at
    /// run time which arguments it takes by reference.
    fn compile_dynamic_call(
        &mut self,
        fc: &crate::parse::cst::FunctionCall,
    ) -> Result<Reg, Thrown> {
        // A string literal names the function as written, fully qualified
        // (zend_compile_dynamic_call: INIT_FCALL_BY_NAME, leading `\` cut).
        let mut lit = fc.function;
        while let Expression::Parenthesized(p) = lit {
            lit = p.expression;
        }
        let callee = match lit {
            Expression::Literal(crate::parse::cst::Literal::String(s))
                if s.value
                    .is_some_and(|v| v.starts_with(b"\\") && !v.windows(2).any(|w| w == b"::")) =>
            {
                let v = s.value.expect("checked");
                self.load_string_const(&v[1..])
            }
            _ => self.compile_expr(fc.function)?,
        };
        let callee = self.snapshot_callee(&fc.argument_list, fc.function, callee);
        // INIT_DYNAMIC_CALL resolves the callee before the arguments run;
        // only an argument that can be seen running needs that done apart.
        if args_run_code(fc.argument_list.arguments.iter()) {
            self.emit(Instr::InitDynCall { callee });
        }
        self.free_callee(fc.function, callee);

        if has_spread(&fc.argument_list) || has_named(&fc.argument_list) {
            let args =
                self.build_args_array(Some(&fc.argument_list), Some(ArgRefTarget::Value(callee)))?;
            let dst = self.alloc_temp();
            self.emit(Instr::CallDynV { dst, callee, args });
            self.free_receiver(fc.function, callee);
            return Ok(dst);
        }

        let (base, argc) =
            self.compile_arg_window_t(Some(&fc.argument_list), Some(ArgRefTarget::Value(callee)))?;
        let dst = self.alloc_temp();
        self.emit(Instr::CallDyn {
            dst,
            callee,
            base,
            argc,
        });
        self.free_receiver(fc.function, callee);
        Ok(dst)
    }

    /// First-class callable syntax: `f(...)`, `$o->m(...)`, `C::m(...)`. Builds
    /// the underlying callable value, then wraps it as a `Closure` via `MakeFcc`.
    pub(crate) fn compile_fcc(
        &mut self,
        pa: &crate::parse::cst::PartialApplication,
    ) -> Result<Reg, Thrown> {
        use crate::parse::cst::PartialApplication as Pa;
        // Build the callable Value into `callee`.
        let mut ns_name = None;
        let static_call = match pa {
            Pa::StaticMethod(_) => true,
            // zend_compile_dynamic_call: a string literal with `::`.
            Pa::Function(f) => {
                let mut lit = f.function;
                while let Expression::Parenthesized(p) = lit {
                    lit = p.expression;
                }
                matches!(lit, Expression::Literal(crate::parse::cst::Literal::String(s))
                    if s.value.is_some_and(|v| v.windows(2).any(|w| w == b"::")))
            }
            Pa::Method(_) => false,
        };
        let callee = match pa {
            Pa::Function(f) => match f.function {
                // Named function: the callable is its (resolved) name string.
                // `die` is the exit keyword (T_EXIT): `die(...)` is exit's.
                Expression::Identifier(Identifier::Local(l))
                    if l.value.eq_ignore_ascii_case(b"die") =>
                {
                    self.load_string_const(b"exit")
                }
                Expression::Identifier(id) if is_clone_name(id) => self.load_string_const(b"clone"),
                Expression::Identifier(id) => {
                    let (n, ns) = self.resolve_callable_name(id);
                    ns_name = ns;
                    self.load_string_const(&n)
                }
                Expression::ConstantAccess(ca) if matches!(&ca.name, Identifier::Local(l) if l.value.eq_ignore_ascii_case(b"die")) => {
                    self.load_string_const(b"exit")
                }
                Expression::ConstantAccess(ca) => {
                    let (n, ns) = self.resolve_callable_name(&ca.name);
                    ns_name = ns;
                    self.load_string_const(&n)
                }
                // Dynamic `$f(...)`: wrap the existing callable value.
                other => self.compile_expr(other)?,
            },
            Pa::Method(m) => {
                if crate::assign::is_short_circuited(m.object) {
                    return Err(compile_error(
                        "Cannot combine nullsafe operator with Closure creation",
                        self.cur_line,
                    ));
                }
                let obj = self.compile_expr(m.object)?;
                let (name, fixed) = match &m.method {
                    crate::parse::cst::ClassLikeMemberSelector::Identifier(id) => {
                        (self.load_string_const(id.value), true)
                    }
                    sel => match self.compile_selector(sel)? {
                        Sel::Dyn(r) => (r, false),
                        Sel::Static(_) => unreachable!("identifier handled above"),
                    },
                };
                if !(fixed && crate::util::is_this(m.object)) {
                    self.emit(Instr::InitMethodPair { obj, name });
                }
                let arr = self.alloc_temp();
                self.emit(Instr::NewArray { dst: arr, cap: 2 });
                self.emit(Instr::ArrPush { arr, val: obj });
                self.emit(Instr::ArrPush { arr, val: name });
                arr
            }
            Pa::StaticMethod(s) if is_parent_hook_call(s.class, &s.method) => {
                use mago_span::HasSpan;
                self.cx.fatal(
                    s.span().start.offset,
                    "Cannot create Closure for parent property hook call".into(),
                );
                self.alloc_temp()
            }
            Pa::StaticMethod(s) => {
                let special = match s.class {
                    Expression::Self_(_) => Some(ClassRef::SelfClass),
                    Expression::Static(_) => Some(ClassRef::StaticClass),
                    Expression::Parent(_) => Some(ClassRef::ParentClass),
                    _ => None,
                };
                if let Some(class) = special.filter(|_| self.class_name.is_none()) {
                    // zend_fetch_class without a scope throws, before the
                    // arguments (the answer is not used).
                    let dst = self.alloc_temp();
                    let name = self.intern_name(b"");
                    self.emit(Instr::StaticArgIsRef {
                        dst,
                        class,
                        name,
                        idx: 0,
                    });
                }
                let class = match s.class {
                    Expression::Identifier(id) => {
                        let n = self.cx.resolve_class_name(id);
                        self.load_string_const(&n)
                    }
                    Expression::ConstantAccess(ca) => {
                        let n = self.cx.resolve_class_name(&ca.name);
                        self.load_string_const(&n)
                    }
                    // Resolved against the creation scope when called.
                    Expression::Self_(_) => self.load_string_const(b"self"),
                    Expression::Static(_) => self.load_string_const(b"static"),
                    Expression::Parent(_) => self.load_string_const(b"parent"),
                    other => self.compile_expr(other)?,
                };
                self.build_pair_sel(class, &s.method)?
            }
        };
        let ns_name = self.intern_fallback(&ns_name);
        let dst = self.alloc_temp();
        let const_expr = self.in_const_expr();
        if !pa.is_first_class_callable() {
            self.emit(Instr::InitPartial {
                dst,
                callee,
                ns_name,
                const_expr,
                static_call,
            });
            // (What the optimizer knows of the callee.)
            let folds = match pa {
                Pa::Function(f) => match f.function {
                    Expression::Identifier(id) => {
                        let (name, ns) = self.resolve_callable_name(id);
                        self.known_params(&name, &ns).is_some()
                    }
                    _ => false,
                },
                Pa::StaticMethod(s) => {
                    matches!(s.class, Expression::Identifier(_) | Expression::Self_(_))
                }
                Pa::Method(_) => false,
            };
            let known = match pa {
                Pa::Function(f) => match f.function {
                    Expression::Identifier(id) => {
                        let (name, fallback) = self.cx.resolve_name(id, NameKind::Func);
                        let end = self.cx.sig_ends.get(&name.to_ascii_lowercase());
                        fallback.is_none()
                            && self.known_params(&name, &None).is_some()
                            && end.is_none_or(|end| *end <= pa.span().start.offset)
                    }
                    _ => false,
                },
                Pa::StaticMethod(s) => self.knows_static_call(s.class, &s.method),
                Pa::Method(m) => self.knows_method(m.object, &m.method),
            };
            return self.compile_partial(pa.get_argument_list(), dst, folds, known);
        }
        // zend_compile_dynamic_call: a constant string is a name too; a
        // parenthesized `(Q)` is a constant's value, not a function name.
        let by_name = !const_expr
            && matches!(pa, Pa::Function(f) if match f.function {
                Expression::Identifier(_) | Expression::ConstantAccess(_) => true,
                e => crate::fold::is_ct_const(self.cx, e),
            });
        self.emit(Instr::MakeFcc {
            dst,
            callee,
            ns_name,
            const_expr,
            static_call,
            by_name,
        });
        Ok(dst)
    }

    /// zend_compile_args_ex's compile-time checks for a partial
    /// application; the caller stops at the first.
    pub(crate) fn check_partial_args(
        list: &crate::parse::cst::PartialArgumentList,
    ) -> Result<(), &'static str> {
        let (mut named, mut variadic) = (false, false);
        for a in list.arguments.iter() {
            match a {
                PartialArgument::Positional(p) if p.ellipsis.is_some() => {
                    if named {
                        return Err("Cannot use argument unpacking after named arguments");
                    }
                    return Err("Cannot combine partial application and unpacking");
                }
                PartialArgument::Named(_) | PartialArgument::NamedPlaceholder(_) => {
                    named = true;
                    if variadic {
                        return Err("Variadic placeholder must be last");
                    }
                }
                _ => {
                    let dots = matches!(a, PartialArgument::VariadicPlaceholder(_));
                    if named && !dots {
                        return Err("Cannot use positional argument after named argument");
                    }
                    if variadic {
                        return Err(if dots {
                            "Variadic placeholder may only appear once"
                        } else {
                            "Variadic placeholder must be last"
                        });
                    }
                    variadic = dots;
                }
            }
        }
        Ok(())
    }

    /// zend_compile_call_partial: the arguments of a partial application of
    /// the function `InitPartial` left in `func`.
    fn compile_partial(
        &mut self,
        list: &crate::parse::cst::PartialArgumentList,
        func: Reg,
        folds: bool,
        known: bool,
    ) -> Result<Reg, Thrown> {
        use rhp_bytecode::{
            PARTIAL_CALL, PARTIAL_CONST, PARTIAL_INLINED, PARTIAL_PLACEHOLDER, PARTIAL_VAL,
            PARTIAL_VAR,
        };
        if let Err(msg) = Self::check_partial_args(list) {
            return Err(compile_error(msg, self.cur_line));
        }
        // Checks of the arguments before code of a later one runs.
        let mut checks = Vec::new();
        let last_code = list.arguments.iter().rposition(|a| match a {
            PartialArgument::Positional(p) => !matches!(p.value, Expression::Literal(_)),
            PartialArgument::Named(n) => !matches!(n.value, Expression::Literal(_)),
            _ => false,
        });
        let list_line = match list.arguments.first() {
            Some(PartialArgument::Positional(p)) => {
                self.cx.line_of(crate::stmt::ast_offset(p.value))
            }
            Some(a) => self.cx.line_of(a.span().start.offset),
            None => self.cur_line,
        };
        let args = self.alloc_temp();
        self.emit(Instr::NewArray { dst: args, cap: 0 });
        let mut kinds = rhp_values::PhpArray::new();
        let mut names = rhp_values::PhpArray::new();
        let mut variadic = false;
        let mark = self.next_temp;
        for (i, a) in list.arguments.iter().enumerate() {
            self.reclaim_temps(mark);
            let (name, value) = match a {
                PartialArgument::Positional(p) => (None, Some(p.value)),
                PartialArgument::Named(n) => (Some(n.name.value), Some(n.value)),
                PartialArgument::NamedPlaceholder(n) => (Some(n.name.value), None),
                PartialArgument::Placeholder(_) => (None, None),
                PartialArgument::VariadicPlaceholder(_) => {
                    variadic = true;
                    continue;
                }
            };
            let kind = match value {
                Some(e) => {
                    let line = if known {
                        self.cx.line_of(e.span().start.offset)
                    } else {
                        list_line
                    };
                    let kind = self.push_partial_arg(args, e, func, i, name, line)?;
                    match kind {
                        PARTIAL_VAL if folds && crate::fold::fold_const(self.cx, e).is_ok() => {
                            PARTIAL_CONST
                        }
                        PARTIAL_CALL if folds && self.is_inlined_call(e) => PARTIAL_INLINED,
                        _ => kind,
                    }
                }
                None => PARTIAL_PLACEHOLDER,
            };
            kinds.push(Value::Int(kind));
            names.push(name.map_or(Value::Null, Value::str));
            // SEND_* fails (or notices) before the next argument runs.
            let may_fail = name.is_some() || !matches!(kind, PARTIAL_PLACEHOLDER | PARTIAL_VAR);
            if may_fail && last_code.is_some_and(|l| l > i) {
                checks.push((self.code.len(), i as u16));
                self.emit(Instr::Nop); // SendPartial (patched)
            }
        }
        let mut desc = rhp_values::PhpArray::new();
        desc.push(Value::Str(self.partial_magic_name(self.cur_line)));
        desc.push(Value::Bool(variadic));
        desc.push(Value::Array(kinds));
        desc.push(Value::Array(names));
        let desc = self.intern_const(Value::Array(desc));
        for (pos, idx) in checks {
            self.code[pos] = Instr::SendPartial {
                func,
                args,
                desc,
                idx,
            };
        }
        let dst = self.alloc_temp();
        self.emit(Instr::MakePartial {
            dst,
            func,
            args,
            desc,
        });
        Ok(dst)
    }

    /// A call of a function of this file that only returns a literal.
    fn is_inlined_call(&self, e: &Expression) -> bool {
        let Expression::Call(crate::parse::cst::Call::Function(f)) = unparen(e) else {
            return false;
        };
        let Expression::Identifier(id) = f.function else {
            return false;
        };
        let (name, _) = self.resolve_callable_name(id);
        self.cx.const_functions.contains(&name.to_ascii_lowercase())
    }

    /// One bound argument of a partial application, pushed onto `arr`: a
    /// reference when the parameter takes one (SEND_VAR_EX,
    /// SEND_FUNC_ARG). Returns its PARTIAL_* kind.
    fn push_partial_arg(
        &mut self,
        arr: Reg,
        e: &Expression,
        func: Reg,
        idx: usize,
        name: Option<&[u8]>,
        line: u32,
    ) -> Result<i64, Thrown> {
        use rhp_bytecode::{PARTIAL_CALL, PARTIAL_VAL, PARTIAL_VAR, SEND_VAR};
        let kind = self.send_kind(e);
        let at = match name {
            Some(n) => ArgAt::Name(self.intern_name(n), rhp_bytecode::NO_ARGS),
            None => ArgAt::Pos(u16::try_from(idx).map_or(MAX_ARG_POS, |i| i.min(MAX_ARG_POS))),
        };
        let is_ref = |b: &mut Self| b.emit_arg_is_ref(ArgRefTarget::Value(func), at);
        if let Some(var) = send_var_ex_name(e) {
            let cv = self.cv(var);
            self.cur_line = line;
            let flag = is_ref(self);
            let val = self.send_var_ex_flag(cv, flag);
            self.emit(Instr::ArrPushRef { arr, val });
            return Ok(PARTIAL_VAR);
        }
        if kind.is_none() && self.sends_func_arg(e) {
            let flag = is_ref(self);
            let val = self.compile_func_arg_flag(e, flag)?;
            self.emit(Instr::ArrPushRef { arr, val });
            return Ok(PARTIAL_VAR);
        }
        let val = self.compile_expr(e)?;
        if kind == Some(SEND_VAR) && val >= self.num_cvs {
            // A reference the call returned goes on as one.
            self.emit(Instr::ArrPushRef { arr, val });
            return Ok(PARTIAL_CALL);
        }
        self.emit(Instr::ArrPush { arr, val });
        Ok(match kind {
            None => PARTIAL_VAR,
            Some(SEND_VAR) => PARTIAL_CALL,
            Some(_) => PARTIAL_VAL,
        })
    }

    /// Build a `PhpArray` of the call arguments (used when the call has a
    /// spread `...$x`): positional args are pushed, spreads are merged.
    /// `target` is the callee when only the run time knows it: a variable
    /// or element sent before a later argument that may change it asks it
    /// whether the parameter is by reference (SEND_VAR_EX / SEND_FUNC_ARG).
    pub(crate) fn build_args_array(
        &mut self,
        args: Option<&crate::parse::cst::ArgumentList>,
        target: Option<ArgRefTarget>,
    ) -> Result<Reg, Thrown> {
        self.build_args_array_known(args, None, target)
    }

    /// The parameters of a function the compiler knows by name (a function
    /// of this file, or a builtin), for by-reference named arguments.
    fn known_params(&self, name: &[u8], fallback: &Option<Vec<u8>>) -> Option<KnownParams> {
        let name_lc = name.to_ascii_lowercase();
        let global_lc = fallback.as_ref().map(|f| f.to_ascii_lowercase());
        for key in std::iter::once(&name_lc).chain(global_lc.as_ref()) {
            if let (Some(by_ref), Some((names, variadic))) =
                (self.cx.sigs.get(key), self.cx.sig_names.get(key))
            {
                return Some(KnownParams {
                    fname: String::from_utf8_lossy(name).into_owned(),
                    names: names.clone(),
                    by_ref: by_ref.clone(),
                    prefer_ref: vec![false; by_ref.len()],
                    variadic: *variadic,
                    by_name: false,
                });
            }
        }
        let f = builtin_sig(self.cx, global_lc.as_deref().unwrap_or(&name_lc))?;
        Some(KnownParams {
            fname: f.name.to_string(),
            names: f
                .params
                .iter()
                .map(|p| p.name.as_bytes().to_vec())
                .collect(),
            by_ref: f.params.iter().map(|p| p.by_ref()).collect(),
            prefer_ref: f.params.iter().map(|p| p.prefer_ref()).collect(),
            variadic: f.params.last().is_some_and(|p| p.variadic()),
            by_name: false,
        })
    }

    /// [`ProtoBuilder::build_args_array`] for a call to a known function:
    /// an argument for a by-reference parameter (found by position, or by
    /// name for a named one) travels as a reference.
    fn build_args_array_known(
        &mut self,
        args: Option<&crate::parse::cst::ArgumentList>,
        known: Option<&KnownParams>,
        target: Option<ArgRefTarget>,
    ) -> Result<Reg, Thrown> {
        match args {
            Some(list) => {
                let v: Vec<Argument> = list.arguments.iter().cloned().collect();
                self.build_args_array_of(list.left_parenthesis.start.offset, &v, known, target)
            }
            None => self.build_args_array_of(0, &[], known, target),
        }
    }

    /// [`ProtoBuilder::build_args_array_known`] over the arguments `list`
    /// (an anonymous class's are a partial list); `lparen` is where they start.
    pub(crate) fn build_args_array_of(
        &mut self,
        lparen: u32,
        list: &[Argument],
        known: Option<&KnownParams>,
        target: Option<ArgRefTarget>,
    ) -> Result<Reg, Thrown> {
        self.check_arg_order_of(lparen, list);
        // A variable for a parameter php does not know has the list's line.
        let line = self.arg_list_line(list.first());
        let known_method = std::mem::take(&mut self.known_callee);
        let unknown = !known_method && known.is_none_or(|k| k.by_name);
        let from = self.args_start(list.iter());
        let dst = self.alloc_temp();
        self.emit(Instr::NewArray { dst, cap: 0 });
        {
            let mut names: Vec<&[u8]> = Vec::new();
            let (mut pos, mut unpacked) = (0usize, false);
            let mark = self.next_temp;
            // (Arguments sent by value that the callee may take by
            // reference; after an unpack php no longer knows it.)
            let asked = target.filter(|_| known.is_none());
            let mut unchecked = Vec::new();
            for (ai, arg) in list.iter().enumerate() {
                self.reclaim_temps(mark);
                if let Some(t) = asked.filter(|_| arg_may_write(arg)) {
                    self.emit_send_check(t, dst, &mut unchecked);
                }
                if asked.is_some() {
                    let (idx, name, e) = match arg {
                        Argument::Named(n) if !names.contains(&n.name.value) => (
                            rhp_bytecode::NAMED_ARG,
                            self.intern_name(n.name.value),
                            n.value,
                        ),
                        Argument::Positional(p)
                            if p.ellipsis.is_none() && !unpacked && pos <= MAX_ARG_POS as usize =>
                        {
                            (pos as u16, rhp_bytecode::NO_NAME, p.value)
                        }
                        _ => (0, rhp_bytecode::NO_NAME, arg_value(arg)),
                    };
                    let sent = name != rhp_bytecode::NO_NAME
                        || matches!(arg, Argument::Positional(p) if p.ellipsis.is_none());
                    if let Some(kind) = self.send_kind(e).filter(|_| sent) {
                        unchecked.push(rhp_bytecode::SentTemp {
                            idx,
                            name,
                            kind,
                            reg: rhp_bytecode::NO_ARGS,
                        });
                    }
                }
                // A later argument may change a variable sent now: an
                // unknown callee is asked at once whether it takes it by
                // reference (SEND_VAR_EX sends before that argument runs).
                // (And a global becomes a PHP reference only for one.)
                let late = known.is_none()
                    && (later_arg_may_write(list, ai)
                        || (target.is_some()
                            && self.scope_kind == crate::builder::ScopeKind::Main));
                match arg {
                    // A repeated name: zend_handle_named_arg finds the slot
                    // taken when the second one is sent.
                    Argument::Named(n) if names.contains(&n.name.value) => {
                        self.compile_expr(n.value)?;
                        let msg = format!(
                            "Named parameter ${} overwrites previous argument",
                            String::from_utf8_lossy(n.name.value)
                        );
                        self.emit_throw_error(&msg);
                    }
                    Argument::Positional(p) if p.ellipsis.is_none() && !unpacked => {
                        let idx = known.and_then(|k| k.param(Some(pos), None));
                        pos += 1;
                        if let (None, Some(t)) = (known, target) {
                            if self.push_func_arg(dst, p.value, t, pos - 1, late)? {
                                continue;
                            }
                        }
                        if asked.is_some()
                            && self.send_kind(p.value) == Some(rhp_bytecode::SEND_VAR)
                        {
                            // a reference the call returned goes on as one
                            let val = self.compile_expr(p.value)?;
                            self.emit(Instr::ArrPushRef { arr: dst, val });
                            if val >= self.num_cvs {
                                // (The array has it now.)
                                self.emit(Instr::ClearTemps {
                                    from: val,
                                    to: val + 1,
                                });
                            }
                            continue;
                        }
                        match self.compile_known_ref_arg(p.value, known, idx, late)? {
                            Some(r) => self.emit(Instr::ArrPushRef { arr: dst, val: r }),
                            None => {
                                let r = self.compile_expr(p.value)?;
                                if unknown && send_var_ex_name(p.value).is_some() {
                                    self.cur_line = line;
                                }
                                self.emit(Instr::ArrPush { arr: dst, val: r });
                            }
                        }
                    }
                    // `...$arr` for a callee with by-reference parameters:
                    // their elements are sent as references into the array
                    // (php's SEND_UNPACK).
                    Argument::Positional(p)
                        if p.ellipsis.is_some()
                            && known.is_some_and(|k| k.by_ref.iter().any(|b| *b)) =>
                    {
                        unpacked = true;
                        let k = known.expect("checked");
                        // Only a plain variable is changed in place (php
                        // separates a fetched element or property's copy).
                        let v = unparen(p.value);
                        let src = if matches!(v, Expression::Variable(Variable::Direct(d))
                            if !matches!(strip_dollar(d.name), b"GLOBALS" | b"this"))
                        {
                            self.compile_ref_source(v)?
                        } else {
                            self.compile_expr(p.value)?
                        };
                        let mut sig = rhp_values::PhpArray::new();
                        sig.push(Value::str(k.fname.clone()));
                        sig.push(Value::Bool(k.variadic));
                        let mut flags = rhp_values::PhpArray::new();
                        for b in &k.by_ref {
                            flags.push(Value::Bool(*b));
                        }
                        sig.push(Value::Array(flags));
                        let mut names = rhp_values::PhpArray::new();
                        for n in &k.names {
                            names.push(Value::str(n.clone()));
                        }
                        sig.push(Value::Array(names));
                        let sig = self.intern_const(Value::Array(sig));
                        self.emit(Instr::ArgSpreadRef { arr: dst, src, sig });
                    }
                    // `...$arr` for a callee known only at run time: it is
                    // asked for its by-reference parameters then.
                    Argument::Positional(p)
                        if p.ellipsis.is_some()
                            && known.is_none()
                            && !matches!(
                                unparen(p.value),
                                Expression::Array(_) | Expression::LegacyArray(_)
                            )
                            && target.is_some_and(|t| !matches!(t, ArgRefTarget::Func(_))) =>
                    {
                        unpacked = true;
                        // As above, only a plain variable is changed in place.
                        let v = unparen(p.value);
                        let src = if matches!(v, Expression::Variable(Variable::Direct(d))
                            if !matches!(strip_dollar(d.name), b"GLOBALS" | b"this"))
                        {
                            self.compile_ref_source(v)?
                        } else {
                            self.compile_expr(p.value)?
                        };
                        let callee = self.emit_callee_value(target.expect("checked"));
                        self.emit(Instr::ArgSpreadRefDyn {
                            arr: dst,
                            src,
                            callee,
                        });
                    }
                    Argument::Positional(p) => {
                        unpacked |= p.ellipsis.is_some();
                        let r = self.compile_expr(p.value)?;
                        if p.ellipsis.is_some() {
                            self.emit(Instr::ArgSpread { arr: dst, src: r });
                        } else {
                            self.emit(Instr::ArrPush { arr: dst, val: r });
                        }
                    }
                    // A named argument travels under its name (the callee's
                    // parameter list places it at run time).
                    Argument::Named(n) => {
                        names.push(n.name.value);
                        // After an unpack php no longer knows the callee.
                        let known = known.filter(|_| !unpacked);
                        let idx = known.and_then(|k| k.param(None, Some(n.name.value)));
                        let var = send_var_ex_name(n.value).filter(|_| known.is_none());
                        let by_ref = match (var, target) {
                            (Some(var), Some(t)) => {
                                if unknown {
                                    self.cur_line = line;
                                }
                                Some(self.send_named_var_ex(var, t, n.name.value, dst, late))
                            }
                            (None, Some(t)) if known.is_none() && self.sends_func_arg(n.value) => {
                                let at = ArgAt::Name(
                                    self.intern_name(n.name.value),
                                    rhp_bytecode::NO_ARGS,
                                );
                                Some(self.compile_func_arg(n.value, t, at)?)
                            }
                            (None, Some(_))
                                if asked.is_some()
                                    && self.send_kind(n.value) == Some(rhp_bytecode::SEND_VAR) =>
                            {
                                Some(self.compile_expr(n.value)?)
                            }
                            _ => self.compile_known_ref_arg(n.value, known, idx, late)?,
                        };
                        let r = match by_ref {
                            Some(r) => r,
                            None => self.compile_expr(n.value)?,
                        };
                        if (unknown || known.is_some_and(|k| !k.has(n.name.value)))
                            && send_var_ex_name(n.value).is_some()
                        {
                            self.cur_line = line;
                        }
                        let k = self.intern_const(Value::str(n.name.value));
                        let key = self.alloc_temp();
                        self.emit(Instr::LoadConst { dst: key, k });
                        if unpacked {
                            // The unpack may have passed this name: add it
                            // as an unpack of its own, which checks that.
                            let one = self.alloc_temp();
                            self.emit(Instr::NewArray { dst: one, cap: 1 });
                            self.emit(Instr::ArrSet {
                                arr: one,
                                key,
                                val: r,
                            });
                            self.emit(Instr::ArgSpread { arr: dst, src: one });
                            if by_ref.is_some() {
                                self.emit(Instr::ArrSetRef {
                                    arr: dst,
                                    key,
                                    val: r,
                                });
                            }
                        } else if by_ref.is_some() {
                            self.emit(Instr::ArrSetRef {
                                arr: dst,
                                key,
                                val: r,
                            });
                        } else {
                            self.emit(Instr::ArrSet {
                                arr: dst,
                                key,
                                val: r,
                            });
                        }
                        if let Some(t) = by_ref {
                            // (The reference is the array's now.)
                            self.emit(Instr::ClearTemps { from: t, to: t + 1 });
                        }
                    }
                }
            }
            if let Some(t) = asked {
                self.emit_send_check(t, dst, &mut unchecked);
            }
        }
        self.args_end(from, self.here(), dst + 1, target);
        Ok(dst)
    }

    /// An argument for by-reference parameter `idx` of a known callee, or
    /// for an unknown callee (`known` None), as a register holding a
    /// reference; `None` when it goes by value.
    /// php's SEND_REF for a variable; SEND_VAR_NO_REF for a call result
    /// (by value, with a notice); SEND_VAL for a temporary, which throws.
    fn compile_known_ref_arg(
        &mut self,
        e: &Expression,
        known: Option<&KnownParams>,
        idx: Option<usize>,
        later_write: bool,
    ) -> Result<Option<Reg>, Thrown> {
        let Some(k) = known else {
            // A callee only known at run time: as in a method's argument
            // window, a plain variable travels as a reference and a
            // by-value parameter dereferences it.
            let Some(var) = send_var_ex_name(e).filter(|_| !later_write) else {
                return Ok(None);
            };
            let cv = self.cv(var);
            let dst = self.alloc_temp();
            self.emit(Instr::MakeRef { dst, cv });
            return Ok(Some(dst));
        };
        let Some(i) = idx.filter(|&i| k.by_ref[i]) else {
            return Ok(None);
        };
        let dst = self.alloc_temp();
        let e = unparen(e);
        let send = self.send_kind(e);
        match e {
            Expression::Variable(Variable::Direct(d))
                if send.is_none() && !matches!(strip_dollar(d.name), b"GLOBALS" | b"this") =>
            {
                let cv = self.cv(strip_dollar(d.name));
                self.emit(Instr::MakeRef { dst, cv });
            }
            Expression::ArrayAccess(_)
            | Expression::ArrayAppend(_)
            | Expression::Access(Access::Property(_))
            | Expression::Access(Access::StaticProperty(_))
            | Expression::Variable(Variable::Indirect(_) | Variable::Nested(_))
                if send.is_none() =>
            {
                self.make_ref_lval(e, dst)?;
            }
            _ if k.prefer_ref[i] => return Ok(None),
            _ if send == Some(rhp_bytecode::SEND_VAR) => {
                let src = self.compile_expr(e)?;
                self.emit(Instr::SendNoRef { dst, src });
            }
            _ => {
                self.compile_expr(e)?;
                let named = if k.variadic && i + 1 == k.names.len() {
                    String::new()
                } else {
                    format!(" (${})", String::from_utf8_lossy(&k.names[i]))
                };
                let msg = format!(
                    "{}(): Argument #{}{named} could not be passed by reference",
                    k.fname,
                    i + 1
                );
                self.emit_throw_error(&msg);
            }
        }
        Ok(Some(dst))
    }

    /// Whether `e` goes to a callee known only at run time by SEND_FUNC_ARG:
    /// an element, a property or a variable by name (`$$x`).
    /// [`ProtoBuilder::compile_func_arg`] compiles it.
    fn sends_func_arg(&self, e: &Expression) -> bool {
        matches!(
            unparen(e),
            Expression::ArrayAccess(_)
                | Expression::ArrayAppend(_)
                | Expression::Access(Access::Property(_) | Access::StaticProperty(_))
                | Expression::Variable(Variable::Indirect(_) | Variable::Nested(_))
        ) && self.func_arg_root(e).is_some()
    }

    /// The root of an element / property chain sent to a callee known only
    /// at run time (php's FETCH_*_FUNC_ARG): `Some(false)` for a variable or
    /// a call's result (a container to reference), `Some(true)` for a
    /// temporary (writing to it fails), `None` when php sends it by value.
    fn func_arg_root(&self, e: &Expression) -> Option<bool> {
        self.func_arg_root_via(e, false)
    }

    /// `via_prop`: a property is fetched through `e`, which may then be a
    /// constant holding the object.
    fn func_arg_root_via(&self, e: &Expression, via_prop: bool) -> Option<bool> {
        match e {
            Expression::Parenthesized(p) => self.func_arg_root_via(p.expression, via_prop),
            // (A global variable by name.)
            Expression::ArrayAccess(a) if is_globals_var(a.array) => Some(false),
            Expression::ArrayAccess(a) => self.func_arg_root_via(a.array, via_prop),
            Expression::ArrayAppend(a) => self.func_arg_root_via(a.array, via_prop),
            Expression::Access(Access::Property(p)) => self.func_arg_root_via(p.object, true),
            e if via_prop && crate::assign::is_constant(e) => Some(false),
            Expression::Variable(Variable::Direct(_)) => (!is_globals_var(e)).then_some(false),
            Expression::Variable(_) => Some(false),
            Expression::Access(Access::StaticProperty(_)) => Some(false),
            Expression::Access(Access::NullSafeProperty(_)) => None,
            Expression::Call(crate::parse::cst::Call::NullSafeMethod(_)) => None,
            e if crate::assign::is_short_circuited(e) => None,
            Expression::Call(_) | Expression::Pipe(_) => Some(self.is_builtin_call(e)),
            _ => Some(true),
        }
    }

    /// How zend_compile_args sends argument `e` to a callee it does not
    /// know: `None` for a variable (by reference if the parameter is),
    /// else SEND_VAR (a call result, a reference assignment) or
    /// SEND_VAL (any other temporary).
    pub(crate) fn send_kind(&self, e: &Expression) -> Option<u8> {
        use crate::assign::{is_call, is_short_circuited, is_variable};
        use rhp_bytecode::{SEND_VAL, SEND_VAR};
        let b = unparen(e);
        if crate::assign::is_globals_var(b) {
            return Some(SEND_VAL);
        }
        if is_call(b) {
            return Some(if self.is_builtin_call(b) {
                SEND_VAL
            } else {
                SEND_VAR
            });
        }
        if is_variable(b) {
            return is_short_circuited(b).then_some(SEND_VAL);
        }
        Some(if produces_var(b) { SEND_VAR } else { SEND_VAL })
    }

    /// zend_compile_args' compile-time order checks: no positional argument
    /// after a named one or an unpack, no unpack after a named argument.
    pub(crate) fn check_arg_order(&self, list: &crate::parse::cst::ArgumentList) {
        let v: Vec<Argument> = list.arguments.iter().cloned().collect();
        self.check_arg_order_of(list.left_parenthesis.start.offset, &v);
    }

    /// [`ProtoBuilder::check_arg_order`] over a slice of arguments.
    pub(crate) fn check_arg_order_of(&self, lparen: u32, list: &[Argument]) {
        let (mut named, mut unpack) = (false, false);
        // php reports the line it last compiled: the previous argument's.
        let mut prev = lparen;
        for arg in list.iter() {
            let at = std::mem::replace(&mut prev, arg.span().start.offset);
            let msg = match arg {
                Argument::Named(_) => {
                    named = true;
                    continue;
                }
                Argument::Positional(p) if p.ellipsis.is_some() => {
                    if !named {
                        unpack = true;
                        continue;
                    }
                    "Cannot use argument unpacking after named arguments"
                }
                Argument::Positional(_) if unpack => {
                    "Cannot use positional argument after argument unpacking"
                }
                Argument::Positional(_) if named => {
                    "Cannot use positional argument after named argument"
                }
                Argument::Positional(_) => continue,
            };
            self.cx.fatal(at, msg.to_string());
            return;
        }
    }

    /// Marshal positional args into a contiguous register window.
    /// Compile a method/constructor argument list into a contiguous window.
    /// The callee is resolved at run time. A plain variable goes by
    /// `SendVar`: a copy, which the call replaces by a reference if the
    /// parameter is one. That is php's SEND_VAR_EX, which decides when it
    /// sends, unless a later argument rebinds the variable
    /// ([`ProtoBuilder::later_arg_may_rebind`]): then the callee is asked at
    /// the send. A property / array-element argument asks the callee
    /// (`target`) whether that parameter is by-reference (php's
    /// SEND_FUNC_ARG) and is then passed as a reference to the lvalue, else
    /// by value. `target` `None`: a parent hook, whose parameter is by value.
    pub(crate) fn compile_arg_window_t(
        &mut self,
        args: Option<&crate::parse::cst::ArgumentList>,
        target: Option<ArgRefTarget>,
    ) -> Result<(Reg, u16), Thrown> {
        let v: Vec<Argument> = args
            .map(|l| l.arguments.iter().cloned().collect())
            .unwrap_or_default();
        self.compile_arg_window_of(&v, target)
    }

    /// [`compile_arg_window_t`] over a slice of arguments (an anonymous
    /// class's list is a partial one).
    pub(crate) fn compile_arg_window_of(
        &mut self,
        list: &[Argument],
        target: Option<ArgRefTarget>,
    ) -> Result<(Reg, u16), Thrown> {
        // Each argument moves into the window before the next one runs: the
        // window lies below their temporaries.
        let argc = list.len() as u16;
        let from = self.args_start(list.iter());
        let base = self.alloc_temps(argc);
        // Where php reads each argument: a variable it sends to a callee it
        // does not know has the line of the list.
        let list_line = self.arg_list_line(list.first());
        let known = std::mem::take(&mut self.known_callee);
        let (mut kinds, mut vars) = (Vec::new(), Vec::new());
        let mut unchecked = Vec::new();
        let asked = match (self.new_object.take(), target) {
            (Some(r), Some(ArgRefTarget::Static(_, ctor))) => Some(ArgRefTarget::Method(r, ctor)),
            _ => target,
        };
        for (i, arg) in list.iter().enumerate() {
            if let Some(t) = asked.filter(|_| arg_may_write(arg)) {
                self.emit_send_check(t, rhp_bytecode::NO_ARGS, &mut unchecked);
            }
            let e = match arg {
                Argument::Positional(p) if p.ellipsis.is_none() => p.value,
                Argument::Positional(_) => {
                    return Err(Thrown::unsupported("argument spread", "deferred"))
                }
                Argument::Named(_) => {
                    return Err(Thrown::unsupported("named arguments", "deferred"))
                }
            };
            let idx = i as u16;
            let dst = base.wrapping_add(idx);
            if let Some(var) = send_var_ex_name(e) {
                let cv = self.cv(var);
                self.cur_line = match target {
                    Some(_) if !known => list_line,
                    _ => self.cx.line_of(e.span().start.offset),
                };
                if let (Some(t), true) = (target, self.later_arg_may_rebind(list, i, var)) {
                    let src = self.send_var_ex_now(cv, t, ArgAt::Pos(idx));
                    self.emit(Instr::PassArg { dst, src });
                    continue;
                }
                vars.push(rhp_bytecode::SentVar {
                    call: 0,
                    send: self.code.len() as rhp_bytecode::Pc,
                    idx,
                    cv,
                });
                self.emit(Instr::SendVar { dst, cv });
                continue;
            }
            if let Some(t) = target.filter(|_| self.sends_func_arg(e)) {
                // The temp moves into the window (as the function path's
                // PassArg), so it holds nothing after the call.
                let src = self.compile_func_arg(e, t, ArgAt::Pos(idx))?;
                self.reclaim_temps(src + 1);
                self.emit(Instr::PassArg { dst, src });
                continue;
            }
            let kind = self.send_kind(e);
            kinds.extend(kind.map(|k| (idx, k)));
            unchecked.extend(kind.map(|kind| rhp_bytecode::SentTemp {
                idx,
                name: rhp_bytecode::NO_NAME,
                kind,
                reg: dst,
            }));
            let src = self.compile_expr(e)?;
            self.emit(if kind == Some(rhp_bytecode::SEND_VAR) {
                // a reference the call returned goes on as one
                Instr::PassArg { dst, src }
            } else if src as usize >= self.cv_map.len() {
                // A temporary holding the argument is dead once it is in
                // the window.
                Instr::MovTake { dst, src }
            } else {
                Instr::Mov { dst, src }
            });
        }
        if !kinds.is_empty() || !vars.is_empty() {
            self.pending_sends = Some(PendingSends { base, kinds, vars });
        }
        self.args_end(from, self.here(), base.wrapping_add(argc), target);
        Ok((base, argc))
    }

    /// The check of the arguments `sent` that no check has seen yet, those
    /// of a callee known only at run time (`target`).
    fn emit_send_check(
        &mut self,
        target: ArgRefTarget,
        args: Reg,
        sent: &mut Vec<rhp_bytecode::SentTemp>,
    ) {
        use rhp_bytecode::SendTarget;
        let Ok(at) = u16::try_from(self.send_checks.len()) else {
            return;
        };
        if sent.is_empty() || self.cx.is_prelude {
            return;
        }
        self.send_checks.push(rhp_bytecode::SendCheck {
            target: match target {
                ArgRefTarget::Method(o, n) => SendTarget::Method(o, n),
                ArgRefTarget::MethodDyn(o, n) => SendTarget::MethodDyn(o, n),
                ArgRefTarget::Static(c, n) => SendTarget::Static(c, n),
                ArgRefTarget::StaticDyn(c, n) => SendTarget::StaticDyn(c, n),
                ArgRefTarget::Func(f) => SendTarget::Func(f),
                ArgRefTarget::Value(c) => SendTarget::Value(c),
            },
            args,
            sent: std::mem::take(sent),
        });
        self.emit(Instr::CheckSends {
            at,
            site: rhp_bytecode::NO_SITE,
        });
    }

    /// The arguments of a call begin here; `None` when none runs code.
    fn args_start<'a>(
        &self,
        args: impl Iterator<Item = &'a Argument<'a>>,
    ) -> Option<(rhp_bytecode::Pc, Reg)> {
        args_run_code(args).then(|| (self.here(), self.next_temp))
    }

    /// The arguments that began at `from` ([`Self::args_start`]) are done at
    /// `end`, those sent being below `to`: see [`FunctionProto::arg_ranges`].
    fn args_end(
        &mut self,
        from: Option<(rhp_bytecode::Pc, Reg)>,
        end: rhp_bytecode::Pc,
        to: Reg,
        target: Option<ArgRefTarget>,
    ) {
        let Some((start, from)) = from else {
            return;
        };
        let callee = match target {
            Some(
                ArgRefTarget::Method(r, _) | ArgRefTarget::MethodDyn(r, _) | ArgRefTarget::Value(r),
            ) if r >= self.num_cvs => r,
            _ => Reg::MAX,
        };
        self.arg_ranges.push(rhp_bytecode::ArgRange {
            start,
            end,
            from,
            to,
            callee,
        });
    }

    /// The line of an argument list, given its first argument
    /// (zend_ast_create_list): that argument's, a named one's name.
    fn arg_list_line(&self, first: Option<&Argument>) -> u32 {
        match first {
            Some(Argument::Named(n)) => self.cx.line_of(n.name.span.start.offset),
            Some(a) => self.cx.line_of(crate::stmt::ast_offset(a.value())),
            None => self.cur_line,
        }
    }

    /// Whether an argument after the `i`th can tell that `$name` (without
    /// its `$`) has been sent by reference: it reads the variable, which that
    /// defined, or may rebind it.
    fn later_arg_sees(&self, list: &[Argument], i: usize, name: &[u8]) -> bool {
        self.later_arg_may_rebind(list, i, name)
            || later_arg_mentions(list, i, &[b"$", name].concat())
    }

    /// Whether an argument after the `i`th may make `$name` (given without
    /// its `$`) another variable, or drop its value, so that the reference a
    /// by-reference parameter takes must be made before it: it writes the
    /// variable (`$x =& $y` among others), or runs code while the variable
    /// has another name (in the main script any function can unset or rebind
    /// a global; `extract`, `eval` and `$$n` reach every variable of the
    /// scope), or runs a file in this scope.
    fn later_arg_may_rebind(&self, list: &[Argument], i: usize, name: &[u8]) -> bool {
        if !list[i + 1..].iter().any(arg_may_write) {
            return false;
        }
        let name = &[b"$", name].concat()[..];
        later_arg_may_change(list, i, name)
            || (self.var_may_alias(name) && later_arg_runs_code(list, i))
            || later_arg_includes(list, i)
    }

    /// Whether a later argument could write `$name` (with `$`) through
    /// another name: every variable of the main script is a global, and
    /// [`FileCtx::may_alias`] for the rest.
    fn var_may_alias(&self, name: &[u8]) -> bool {
        matches!(self.scope_kind, crate::builder::ScopeKind::Main) || self.cx.may_alias(name)
    }

    /// A variable sent by SEND_VAR_EX at this point: a reference when the
    /// callee's parameter `idx` is by reference, else a copy of its value.
    fn send_var_ex_now(&mut self, cv: Reg, target: ArgRefTarget, at: ArgAt) -> Reg {
        let flag = self.emit_arg_is_ref(target, at);
        self.send_var_ex_flag(cv, flag)
    }

    /// [`ProtoBuilder::send_var_ex_now`], the callee asked (`flag`).
    fn send_var_ex_flag(&mut self, cv: Reg, flag: Reg) -> Reg {
        let t = self.alloc_temp();
        let jf = self.code.len();
        self.emit(Instr::Nop); // JmpFalse flag -> by_value
        self.emit(Instr::MakeRef { dst: t, cv });
        let jend = self.code.len();
        self.emit(Instr::Nop); // Jmp -> end
        let by_value = self.here();
        self.code[jf] = Instr::JmpFalse {
            cond: flag,
            target: by_value,
        };
        self.emit(Instr::Mov { dst: t, src: cv });
        let end = self.here();
        self.code[jend] = Instr::Jmp { target: end };
        t
    }

    /// SEND_VAR_EX of variable `var` for the parameter `name` of `target`. A
    /// variable that has a value travels as a reference, which a by-value
    /// parameter dereferences; the callee is asked only about another one,
    /// or when a later argument may change it (`late`). `args`: the ones sent
    /// so far.
    fn send_named_var_ex(
        &mut self,
        var: &[u8],
        target: ArgRefTarget,
        name: &[u8],
        args: Reg,
        late: bool,
    ) -> Reg {
        let cv = self.cv(var);
        let t = self.alloc_temp();
        let mut set = None;
        if !late {
            self.emit(Instr::MovIs { dst: t, src: cv });
            set = Some(self.code.len());
            self.emit(Instr::Nop); // JmpNotNull t -> by reference
        }
        let at = ArgAt::Name(self.intern_name(name), args);
        let flag = self.emit_arg_is_ref(target, at);
        let jf = self.code.len();
        self.emit(Instr::Nop); // JmpFalse flag -> by value
        if let Some(at) = set {
            let target = self.here();
            self.code[at] = Instr::JmpNotNull { src: t, target };
        }
        self.emit(Instr::MakeRef { dst: t, cv });
        let jend = self.code.len();
        self.emit(Instr::Nop); // Jmp -> end
        let target = self.here();
        self.code[jf] = Instr::JmpFalse { cond: flag, target };
        self.emit(Instr::Mov { dst: t, src: cv });
        let target = self.here();
        self.code[jend] = Instr::Jmp { target };
        t
    }

    /// One SEND_FUNC_ARG argument: `$t = callee-param-is-ref ? &lvalue :
    /// lvalue` into a temp (the caller passes it on with `MakeRef`, which
    /// a by-value parameter dereferences).
    fn compile_func_arg(
        &mut self,
        e: &Expression,
        target: ArgRefTarget,
        at: ArgAt,
    ) -> Result<Reg, Thrown> {
        let flag = self.emit_arg_is_ref(target, at);
        self.compile_func_arg_flag(e, flag)
    }

    /// [`ProtoBuilder::compile_func_arg`], the callee asked (`flag`).
    fn compile_func_arg_flag(&mut self, e: &Expression, flag: Reg) -> Result<Reg, Thrown> {
        let t = self.alloc_temp();
        let jf = self.code.len();
        self.emit(Instr::Nop); // JmpFalse flag -> by_value
        if self.func_arg_root(e) == Some(true) {
            let k = self.intern_const(Value::str(
                "Cannot use temporary expression in write context",
            ));
            self.emit(Instr::ThrowError { k });
        } else {
            let mut steps = Vec::new();
            let root = self.collect_lvalue_steps(e, &mut steps)?;
            self.emit_cursor(root, &steps);
            self.emit(Instr::MakeRefLval { dst: t });
            self.free_fetched(e, t + 1);
        }
        let jend = self.code.len();
        self.emit(Instr::Nop); // Jmp -> end
        let by_value = self.here();
        self.code[jf] = Instr::JmpFalse {
            cond: flag,
            target: by_value,
        };
        // FETCH_DIM_FUNC_ARG reading: `[]` fails when the call runs.
        let by_value_mark = self.next_temp;
        let saved = std::mem::replace(&mut self.func_arg_read, true);
        let v = self.compile_expr(e)?;
        self.func_arg_read = saved;
        // The fetched temporary is dead once sent: a fresh object it held
        // goes back to the free list when the call returns, as in php.
        if v as usize >= self.cv_map.len() {
            self.emit(Instr::MovTake { dst: t, src: v });
        } else {
            self.emit(Instr::Mov { dst: t, src: v });
        }
        self.free_fetched(e, by_value_mark);
        let end = self.here();
        self.code[jend] = Instr::Jmp { target: end };
        Ok(t)
    }

    /// FETCH_*_FUNC_ARG frees the call's result it fetches from: the
    /// temporaries from `from` up, which `e`, now sent, needed.
    fn free_fetched(&mut self, e: &Expression, from: Reg) {
        let mut root = unparen(e);
        loop {
            root = unparen(match root {
                Expression::ArrayAccess(a) => a.array,
                Expression::ArrayAppend(a) => a.array,
                Expression::Access(Access::Property(p)) => p.object,
                _ => break,
            });
        }
        if from < self.next_temp && crate::control::may_own(root) {
            let to = self.next_temp;
            self.emit(Instr::ClearTemps { from, to });
        }
    }

    /// A positional argument at `idx` of a spread / named call to a callee
    /// known only at run time, pushed onto `arr` as php sends it: an
    /// element / property by SEND_FUNC_ARG, a variable a later argument
    /// may change by SEND_VAR_EX (asked now). False when it is neither.
    fn push_func_arg(
        &mut self,
        arr: Reg,
        e: &Expression,
        target: ArgRefTarget,
        idx: usize,
        late: bool,
    ) -> Result<bool, Thrown> {
        let Some(at) = u16::try_from(idx).ok().filter(|i| *i <= MAX_ARG_POS) else {
            return Ok(false);
        };
        let at = ArgAt::Pos(at);
        if let (true, Some(var)) = (late, send_var_ex_name(e)) {
            let cv = self.cv(var);
            let flag = self.emit_arg_is_ref(target, at);
            let jf = self.code.len();
            self.emit(Instr::Nop); // JmpFalse flag -> by_value
            let t = self.alloc_temp();
            self.emit(Instr::MakeRef { dst: t, cv });
            self.emit(Instr::ArrPushRef { arr, val: t });
            let jend = self.code.len();
            self.emit(Instr::Nop); // Jmp -> end
            let by_value = self.here();
            self.code[jf] = Instr::JmpFalse {
                cond: flag,
                target: by_value,
            };
            let r = self.compile_expr(e)?;
            self.emit(Instr::ArrPush { arr, val: r });
            let end = self.here();
            self.code[jend] = Instr::Jmp { target: end };
            return Ok(true);
        }
        if self.sends_func_arg(e) {
            let t = self.compile_func_arg(e, target, at)?;
            self.emit(Instr::ArrPushRef { arr, val: t });
            // (The reference is the array's now.)
            self.emit(Instr::ClearTemps { from: t, to: t + 1 });
            return Ok(true);
        }
        Ok(false)
    }

    /// Whether a spread / named call to an unknown function has an argument
    /// [`ProtoBuilder::push_func_arg`] sends by asking the callee.
    fn needs_ref_target(&self, list: &crate::parse::cst::ArgumentList) -> bool {
        let v: Vec<Argument> = list.arguments.iter().cloned().collect();
        let named_var =
            |a: &Argument| matches!(a, Argument::Named(n) if send_var_ex_name(n.value).is_some());
        if v.iter().any(named_var) {
            return true;
        }
        let temp = |a: &Argument| {
            !matches!(a, Argument::Positional(p) if p.ellipsis.is_some())
                && self.send_kind(arg_value(a)).is_some()
        };
        if v.iter().any(temp) {
            return true;
        }
        v.iter()
            .enumerate()
            .take_while(|(_, a)| !matches!(a, Argument::Positional(p) if p.ellipsis.is_some()))
            .any(|(i, a)| {
                let e = arg_value(a);
                (send_var_ex_name(e).is_some() && later_arg_may_write(&v, i))
                    || self.sends_func_arg(e)
            })
    }

    /// Whether the parameter `at` of `target` is by reference, into a new
    /// register.
    fn emit_arg_is_ref(&mut self, target: ArgRefTarget, at: ArgAt) -> Reg {
        let idx = match at {
            ArgAt::Pos(i) => i,
            ArgAt::Name(..) => rhp_bytecode::NAMED_ARG,
        };
        let flag = self.alloc_temp();
        match target {
            ArgRefTarget::Method(obj, name) => self.emit(Instr::MethodArgIsRef {
                dst: flag,
                obj,
                name,
                idx,
            }),
            ArgRefTarget::Static(class, name) => self.emit(Instr::StaticArgIsRef {
                dst: flag,
                class,
                name,
                idx,
            }),
            ArgRefTarget::StaticDyn(class, name) => self.emit(Instr::StaticDynArgIsRef {
                dst: flag,
                class,
                name,
                idx,
            }),
            ArgRefTarget::Func(func) => self.emit(Instr::FuncArgIsRef {
                dst: flag,
                func,
                idx,
            }),
            ArgRefTarget::Value(callee) => self.emit(Instr::ValueArgIsRef {
                dst: flag,
                callee,
                idx,
            }),
            // `$o->$m(...)`: asked as the callable `[$o, $m]`.
            // The receiver is copied: a push moves an object out of a
            // temporary, and the call still needs it.
            ArgRefTarget::MethodDyn(obj, name) => {
                let callee = self.alloc_temp();
                self.emit(Instr::NewArray {
                    dst: callee,
                    cap: 2,
                });
                let recv = self.alloc_temp();
                self.emit(Instr::Mov {
                    dst: recv,
                    src: obj,
                });
                self.emit(Instr::ArrPush {
                    arr: callee,
                    val: recv,
                });
                self.emit(Instr::ArrPush {
                    arr: callee,
                    val: name,
                });
                self.emit(Instr::ValueArgIsRef {
                    dst: flag,
                    callee,
                    idx,
                });
            }
        }
        if let ArgAt::Name(name, args) = at {
            self.emit(Instr::ArgName { name, args });
        }
        flag
    }

    /// The callee of an [`ArgRefTarget`] as a callable value (`[$o, 'm']`,
    /// `['C', 'm']`, the callable itself). Not for `Func`.
    fn emit_callee_value(&mut self, target: ArgRefTarget) -> Reg {
        let pair = |b: &mut Self, first: Reg, name: Reg| {
            let callee = b.alloc_temp();
            b.emit(Instr::NewArray {
                dst: callee,
                cap: 2,
            });
            b.emit(Instr::ArrPush {
                arr: callee,
                val: first,
            });
            b.emit(Instr::ArrPush {
                arr: callee,
                val: name,
            });
            callee
        };
        let name_reg = |b: &mut Self, name: NIdx| {
            let k = b.intern_const(Value::Str(b.names[name as usize].clone()));
            let r = b.alloc_temp();
            b.emit(Instr::LoadConst { dst: r, k });
            r
        };
        match target {
            ArgRefTarget::Value(c) => c,
            // The receiver is copied: a push moves an object out of a
            // temporary, and the call still needs it.
            ArgRefTarget::Method(obj, name) => {
                let recv = self.alloc_temp();
                self.emit(Instr::Mov {
                    dst: recv,
                    src: obj,
                });
                let n = name_reg(self, name);
                pair(self, recv, n)
            }
            ArgRefTarget::MethodDyn(obj, n) => {
                let recv = self.alloc_temp();
                self.emit(Instr::Mov {
                    dst: recv,
                    src: obj,
                });
                pair(self, recv, n)
            }
            // `$c::m(...)`: the class name or object itself (`$c::class`
            // throws on a string).
            ArgRefTarget::Static(ClassRef::Dynamic(c), name) => {
                let cls = self.alloc_temp();
                self.emit(Instr::Mov { dst: cls, src: c });
                let n = name_reg(self, name);
                pair(self, cls, n)
            }
            ArgRefTarget::StaticDyn(ClassRef::Dynamic(c), name) => {
                let cls = self.alloc_temp();
                self.emit(Instr::Mov { dst: cls, src: c });
                pair(self, cls, name)
            }
            ArgRefTarget::Static(class, _) | ArgRefTarget::StaticDyn(class, _) => {
                let cls = self.alloc_temp();
                self.emit(Instr::FetchClassName {
                    dst: cls,
                    class,
                    const_expr: false,
                });
                let n = match target {
                    ArgRefTarget::Static(_, name) => name_reg(self, name),
                    ArgRefTarget::StaticDyn(_, name) => name,
                    _ => unreachable!("a static target"),
                };
                pair(self, cls, n)
            }
            ArgRefTarget::Func(f) => f,
        }
    }

    /// A by-value argument that is a plain variable compiles to the variable's
    /// own register, which is only read when the argument window is filled
    /// after every argument ran. Snapshot it into a temp now when a later
    /// argument could change it (`f($m, g($m))` with a by-ref `g`): php
    /// evaluates arguments strictly left to right.
    fn snapshot_arg(&mut self, later_writes: bool, expr: &Expression, r: Reg) -> Reg {
        if !later_writes || !matches!(expr, Expression::Variable(Variable::Direct(_))) {
            return r;
        }
        let t = self.alloc_temp();
        self.emit(Instr::Mov { dst: t, src: r });
        t
    }

    /// A callee part held in a plain variable (`$f(...)`, `$o->$m(...)`) is
    /// read before the arguments run (INIT_DYNAMIC_CALL / INIT_METHOD_CALL):
    /// copy it to a temp when an argument assigns it (`$f($f = 'b')`).
    fn snapshot_callee(
        &mut self,
        list: &crate::parse::cst::ArgumentList,
        expr: &Expression,
        r: Reg,
    ) -> Reg {
        if !args_assign_var(list, expr) {
            return r;
        }
        let t = self.alloc_temp();
        self.emit(Instr::Mov { dst: t, src: r });
        t
    }

    fn compile_method_call(
        &mut self,
        object: &Expression,
        selector: &crate::parse::cst::ClassLikeMemberSelector,
        args: &crate::parse::cst::ArgumentList,
        null_safe: bool,
    ) -> Result<Reg, Thrown> {
        self.check_method_name(selector)?;
        let quiet = std::mem::take(&mut self.sc_quiet) == object as *const Expression as usize;
        let obj = self.compile_expr(object)?;
        let obj = self.snapshot_callee(args, object, obj);
        // `$o?->m(...)`: a null object makes the whole chain null, without
        // evaluating the arguments.
        if null_safe {
            self.nullsafe_guard(obj, quiet);
        }
        {
            match self.compile_selector(selector)? {
                Sel::Static(name) => {
                    let runs = self.checks_method(args);
                    let known =
                        (runs || self.spans_lines(args)) && self.knows_method(object, selector);
                    self.known_callee = known && self.spans_lines(args);
                    if runs && !known {
                        self.emit(Instr::InitMethod { obj, name, site: 0 });
                    }
                    if has_spread(args) || has_named(args) {
                        let args = self
                            .build_args_array(Some(args), Some(ArgRefTarget::Method(obj, name)))?;
                        let dst = self.alloc_temp();
                        self.emit(Instr::CallMethodV {
                            dst,
                            obj,
                            name,
                            args,
                        });
                        self.free_receiver(object, obj);
                        return Ok(dst);
                    }
                    let (base, argc) = self
                        .compile_arg_window_t(Some(args), Some(ArgRefTarget::Method(obj, name)))?;
                    let dst = self.alloc_temp();
                    self.emit(Instr::CallMethod {
                        dst,
                        obj,
                        name,
                        base,
                        argc,
                        site: 0,
                    });
                    self.free_receiver(object, obj);
                    Ok(dst)
                }
                Sel::Dyn(name) => {
                    // `$o->$m($m = …)`: the name is read first.
                    let name = if matches!(
                        selector,
                        crate::parse::cst::ClassLikeMemberSelector::Variable(Variable::Direct(d))
                            if args_assign_name(args, d.name)
                    ) {
                        let t = self.alloc_temp();
                        self.emit(Instr::Mov { dst: t, src: name });
                        t
                    } else {
                        name
                    };
                    if self.checks_method(args) {
                        self.emit(Instr::InitMethodDyn { obj, name });
                    }
                    if has_spread(args) || has_named(args) {
                        let args = self.build_args_array(
                            Some(args),
                            Some(ArgRefTarget::MethodDyn(obj, name)),
                        )?;
                        let dst = self.alloc_temp();
                        self.emit(Instr::CallMethodDynV {
                            dst,
                            obj,
                            name,
                            args,
                        });
                        self.free_receiver(object, obj);
                        return Ok(dst);
                    }
                    let (base, argc) = self.compile_arg_window_t(
                        Some(args),
                        Some(ArgRefTarget::MethodDyn(obj, name)),
                    )?;
                    let dst = self.alloc_temp();
                    self.emit(Instr::CallMethodDyn {
                        dst,
                        obj,
                        name,
                        base,
                        argc,
                    });
                    self.free_receiver(object, obj);
                    Ok(dst)
                }
            }
        }
    }

    /// Whether a method call with these arguments checks its method first:
    /// where they can show it, but not in the engine's own code. The check
    /// is an instruction of every such call, so it is left out where they
    /// only read constants, variables and a variable's properties. (Those
    /// can run code too, an autoloader or `__get`, before the Error of a call
    /// that fails.)
    fn checks_method(&self, args: &crate::parse::cst::ArgumentList) -> bool {
        !self.cx.is_prelude && !args.arguments.iter().all(|a| only_reads(arg_value(a)))
    }

    /// The object a method was called on, or the closure called, goes with
    /// the call: when a temporary held the last handle, php destructs it
    /// before the next opcode (OBJ_RELEASE in zend_leave_helper), not at the
    /// end of the statement.
    pub(crate) fn free_receiver(&mut self, object: &Expression, obj: Reg) {
        if obj < self.num_cvs
            || matches!(unparen(object), Expression::Literal(_))
            || crate::util::is_this(object)
            // (Used again: the function of an array_map() loop.)
            || self.expr_regs.iter().any(|&(_, r)| r == obj)
        {
            return;
        }
        let line = self.lines.last().map_or(self.cur_line, |&(_, l)| l);
        let saved = std::mem::replace(&mut self.cur_line, line);
        self.emit(Instr::ClearTemps {
            from: obj,
            to: obj + 1,
        });
        self.cur_line = saved;
    }

    /// zend_compile_method_call: a constant method name must be a string.
    fn check_method_name(
        &self,
        sel: &crate::parse::cst::ClassLikeMemberSelector,
    ) -> Result<(), Thrown> {
        if let crate::parse::cst::ClassLikeMemberSelector::Expression(e) = sel {
            if crate::fold::fold_const(self.cx, e.expression)
                .is_ok_and(|v| !matches!(v, Value::Str(_)))
            {
                return Err(compile_error("Method name must be a string", self.cur_line));
            }
        }
        Ok(())
    }

    fn compile_static_call(
        &mut self,
        smc: &crate::parse::cst::StaticMethodCall,
    ) -> Result<Reg, Thrown> {
        if let Some(r) = self.compile_parent_hook_call(smc)? {
            return Ok(r);
        }
        let class = self.class_ref(smc.class)?;
        self.check_method_name(&smc.method)?;
        let sel = self.compile_selector(&smc.method)?;
        // ZEND_INIT_STATIC_METHOD_CALL frees its class operand before the
        // arguments run.
        self.class_of_temp(smc.class, class);
        if self.checks_method(&smc.argument_list) {
            self.emit(match sel {
                Sel::Static(name) => Instr::InitStatic {
                    class,
                    name,
                    site: 0,
                },
                Sel::Dyn(name) => Instr::InitStaticDyn { class, name },
            });
        }
        match sel {
            Sel::Static(name) => {
                self.known_callee = self.spans_lines(&smc.argument_list)
                    && self.knows_static_call(smc.class, &smc.method);
                if has_spread(&smc.argument_list) || has_named(&smc.argument_list) {
                    let args = self.build_args_array(
                        Some(&smc.argument_list),
                        Some(ArgRefTarget::Static(class, name)),
                    )?;
                    let dst = self.alloc_temp();
                    self.emit(Instr::CallStaticV {
                        dst,
                        class,
                        name,
                        args,
                    });
                    return Ok(dst);
                }
                let (base, argc) = self.compile_arg_window_t(
                    Some(&smc.argument_list),
                    Some(ArgRefTarget::Static(class, name)),
                )?;
                let dst = self.alloc_temp();
                self.emit(Instr::CallStatic {
                    dst,
                    class,
                    name,
                    base,
                    argc,
                    site: 0,
                });
                Ok(dst)
            }
            Sel::Dyn(name) => {
                if has_spread(&smc.argument_list) || has_named(&smc.argument_list) {
                    let args = self.build_args_array(
                        Some(&smc.argument_list),
                        Some(ArgRefTarget::StaticDyn(class, name)),
                    )?;
                    let dst = self.alloc_temp();
                    self.emit(Instr::CallStaticDynV {
                        dst,
                        class,
                        name,
                        args,
                    });
                    return Ok(dst);
                }
                let (base, argc) = self.compile_arg_window_t(
                    Some(&smc.argument_list),
                    Some(ArgRefTarget::StaticDyn(class, name)),
                )?;
                let dst = self.alloc_temp();
                self.emit(Instr::CallStaticDyn {
                    dst,
                    class,
                    name,
                    base,
                    argc,
                });
                Ok(dst)
            }
        }
    }
}

impl ProtoBuilder<'_> {
    /// zend_compile_parent_property_hook_call: `parent::$prop::get()` /
    /// `parent::$prop::set($v)`, only in that same hook of `$prop`.
    fn compile_parent_hook_call(
        &mut self,
        smc: &crate::parse::cst::StaticMethodCall,
    ) -> Result<Option<Reg>, Thrown> {
        use crate::parse::cst::{Access, ClassLikeMemberSelector, Variable};
        let Expression::Access(Access::StaticProperty(spa)) = smc.class else {
            return Ok(None);
        };
        let pname: Vec<u8> = match (spa.class, &spa.property) {
            (Expression::Parent(_), Variable::Direct(prop)) => {
                crate::util::strip_dollar(prop.name).to_vec()
            }
            // `parent::${0}`: a constant name.
            (Expression::Parent(_), Variable::Indirect(iv)) => match iv.expression {
                Expression::Literal(crate::parse::cst::Literal::String(s)) => match s.value {
                    Some(v) => v.to_vec(),
                    None => return Ok(None),
                },
                Expression::Literal(crate::parse::cst::Literal::Integer(i)) => match i.value {
                    Some(v) => v.to_string().into_bytes(),
                    None => return Ok(None),
                },
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        let ClassLikeMemberSelector::Identifier(m) = &smc.method else {
            return Ok(None);
        };
        let kind = if m.value.eq_ignore_ascii_case(b"get") {
            rhp_bytecode::HookKind::Get
        } else if m.value.eq_ignore_ascii_case(b"set") {
            rhp_bytecode::HookKind::Set
        } else {
            return Ok(None);
        };
        let at = {
            use mago_span::HasSpan;
            smc.span().start.offset
        };
        let shown = String::from_utf8_lossy(&pname).into_owned();
        let hname = String::from_utf8_lossy(m.value).into_owned();
        if self.class_name.is_none() {
            self.cx.fatal(
                at,
                "Cannot use \"parent\" when no class scope is active".into(),
            );
            return Ok(Some(self.alloc_temp()));
        }
        match self.hook.clone() {
            None => self.cx.fatal(
                at,
                format!("Must not use parent::${shown}::{hname}() outside a property hook"),
            ),
            Some((hp, _)) if hp != pname => self.cx.fatal(
                at,
                format!(
                    "Must not use parent::${shown}::{hname}() in a different property (${})",
                    String::from_utf8_lossy(&hp)
                ),
            ),
            Some((_, hk)) if hk != kind => self.cx.fatal(
                at,
                format!(
                    "Must not use parent::${shown}::{hname}() in a different property hook ({})",
                    hk.name()
                ),
            ),
            Some(_) => {}
        }
        let name = self.intern_name(&pname);
        if has_spread(&smc.argument_list) || has_named(&smc.argument_list) {
            let args = self.build_args_array(Some(&smc.argument_list), None)?;
            let dst = self.alloc_temp();
            self.emit(Instr::CallParentHook {
                dst,
                name,
                kind,
                base: args,
                argc: rhp_bytecode::PACKED_ARGS,
            });
            return Ok(Some(dst));
        }
        let (base, argc) = self.compile_arg_window_t(Some(&smc.argument_list), None)?;
        let dst = self.alloc_temp();
        self.emit(Instr::CallParentHook {
            dst,
            name,
            kind,
            base,
            argc,
        });
        Ok(Some(dst))
    }
}

/// `parent::$prop::get` / `::set` (unparenthesized).
pub(crate) fn is_parent_hook_call(
    class: &Expression,
    method: &crate::parse::cst::ClassLikeMemberSelector,
) -> bool {
    use crate::parse::cst::{Access, ClassLikeMemberSelector, Variable};
    matches!(class, Expression::Access(Access::StaticProperty(spa))
        if matches!((spa.class, &spa.property), (Expression::Parent(_), Variable::Direct(_))))
        && matches!(method, ClassLikeMemberSelector::Identifier(m)
            if m.value.eq_ignore_ascii_case(b"get") || m.value.eq_ignore_ascii_case(b"set"))
}

use crate::util::unparen;

/// An expression php compiles to a VAR result that may be a reference:
/// `$a =& $b`, a destructuring that binds references.
pub(crate) fn produces_var(e: &Expression) -> bool {
    use crate::parse::cst::AssignmentOperator;
    match unparen(e) {
        Expression::Assignment(a) if matches!(a.operator, AssignmentOperator::Assign(_)) => {
            crate::assign::as_reference(a.rhs).is_some()
                || match a.lhs {
                    Expression::Array(arr) => crate::assign::list_has_refs(arr.elements.iter()),
                    Expression::List(l) => crate::assign::list_has_refs(l.elements.iter()),
                    _ => false,
                }
        }
        _ => false,
    }
}

/// The stub signature of a builtin rhp implements: a native one, or a
/// function of the prelude.
pub(crate) fn builtin_sig(
    cx: &FileCtx,
    name_lc: &[u8],
) -> Option<&'static rhp_bytecode::signatures::Func> {
    let f = rhp_bytecode::signatures::function(name_lc)?;
    let name = std::str::from_utf8(name_lc).ok()?;
    if (cx.builtins.native_function)(name) {
        return Some(f);
    }
    // While the prelude itself compiles, every function it calls exists.
    if cx.is_prelude {
        return Some(f);
    }
    let in_prelude = prelude_classes(cx.builtins)
        .ok()?
        .functions
        .iter()
        .any(|pf| pf.name.as_bytes().eq_ignore_ascii_case(name_lc));
    in_prelude.then_some(f)
}

/// Whether the prelude's call of `name_lc` is one of a native helper of the
/// engine, which has no stub: it exists, and takes values.
fn engine_helper(cx: &FileCtx, name_lc: &[u8]) -> bool {
    cx.is_prelude
        && name_lc.starts_with(b"__")
        && std::str::from_utf8(name_lc).is_ok_and(cx.builtins.native_function)
}

/// By-reference flags for the first `argc` arguments of a builtin call, from
/// its stub signature. The call site emits `MakeRef` for each flagged
/// position.
fn builtin_by_ref(cx: &FileCtx, name_lc: &[u8], argc: usize) -> Option<Vec<bool>> {
    use rhp_bytecode::signatures::Signature;
    if !rhp_bytecode::signatures::function(name_lc)?.has_by_ref() {
        return None;
    }
    let f = builtin_sig(cx, name_lc)?;
    Some((0..argc.max(f.params.len())).map(|i| f.by_ref(i)).collect())
}

/// What php's compiler decides about a call to `name` (as resolved) with
/// `argc` positional arguments. `fallback` is the global name an unqualified
/// call in a namespace falls back to; a builtin is only ever reached by its
/// global name.
fn call_flags(name: &[u8], fallback: Option<&[u8]>, argc: usize) -> CallFlags {
    let global = fallback.unwrap_or(name).to_ascii_lowercase();
    let mut flags = CallFlags::default();
    // Only for a name php resolves at compile time.
    if fallback.is_none() {
        if compiled_inline(&global, argc) {
            flags.insert(CallFlags::INLINE);
        }
        if global == b"call_user_func" || global == b"call_user_func_array" {
            flags.insert(CallFlags::USER_CALL);
        }
    }
    if frameless_icall(&global, argc) {
        flags.insert(CallFlags::ICALL);
    }
    flags
}

/// zend_try_compile_ct_bound_init_user_func: the first argument of
/// `call_user_func[_array]` is a string literal naming an internal function.
fn ct_bound_callee(cx: &FileCtx, list: &crate::parse::cst::ArgumentList) -> bool {
    match list.arguments.first() {
        Some(Argument::Positional(p)) => match p.value {
            Expression::Literal(crate::parse::cst::Literal::String(s)) => s
                .value
                .is_some_and(|v| builtin_sig(cx, &v.to_ascii_lowercase()).is_some()),
            _ => false,
        },
        _ => false,
    }
}

pub(crate) fn has_named(list: &crate::parse::cst::ArgumentList) -> bool {
    list.arguments
        .iter()
        .any(|a| matches!(a, Argument::Named(_)))
}

/// Whether the arguments travel in an array: with an unpack, or when a
/// register window for all of them is too large.
pub(crate) fn has_spread(list: &crate::parse::cst::ArgumentList) -> bool {
    list.arguments.len() > MANY_ARGS
        || list
            .arguments
            .iter()
            .any(|a| matches!(a, Argument::Positional(p) if p.ellipsis.is_some()))
}

/// See [`has_spread`].
const MANY_ARGS: usize = 4096;

/// A known callee's parameters (see `ProtoBuilder::known_params`).
pub(crate) struct KnownParams {
    fname: String,
    names: Vec<Vec<u8>>,
    by_ref: Vec<bool>,
    prefer_ref: Vec<bool>,
    variadic: bool,
    /// php resolves the function when the call runs.
    by_name: bool,
}

impl KnownParams {
    /// The parameter a positional argument `pos` or a named one binds to
    /// (a variadic parameter takes the rest and unknown names).
    /// Whether a parameter that is not variadic has this name.
    fn has(&self, name: &[u8]) -> bool {
        let fixed = self.names.len() - usize::from(self.variadic);
        self.names[..fixed].iter().any(|n| n == name)
    }

    fn param(&self, pos: Option<usize>, name: Option<&[u8]>) -> Option<usize> {
        let n = self.names.len();
        let fixed = n - usize::from(self.variadic);
        let i = match (pos, name) {
            (Some(i), _) if i < fixed => return Some(i),
            (_, Some(name)) => self.names[..fixed].iter().position(|p| p == name),
            _ => None,
        };
        i.or((self.variadic).then(|| n - 1))
    }
}

/// The callee a SEND_FUNC_ARG check asks: a method on the object in a
/// register, or a static method / constructor of a class.
#[derive(Clone, Copy)]
pub(crate) enum ArgRefTarget {
    Method(Reg, NIdx),
    Static(ClassRef, NIdx),
    /// The function [`Instr::ResolveFunc`] put in the register.
    Func(Reg),
    /// A callable value (`$f(...)`).
    Value(Reg),
    /// A method named at run time (`$o->$m(...)`).
    MethodDyn(Reg, Reg),
    /// A static method named at run time (`C::$m(...)`).
    StaticDyn(ClassRef, Reg),
}

/// The highest position an [`ArgAt::Pos`] has
/// ([`rhp_bytecode::NAMED_ARG`] is no position).
const MAX_ARG_POS: u16 = rhp_bytecode::NAMED_ARG - 1;

/// The parameter an argument goes to: by position, or by name.
#[derive(Clone, Copy)]
pub(crate) enum ArgAt {
    Pos(u16),
    Name(NIdx, Reg),
}

/// The variable name (without `$`) of a plain-variable argument php sends
/// with SEND_VAR_EX to a function it cannot resolve (`$this` and `$GLOBALS`
/// are passed by value). Parentheses change nothing.
fn send_var_ex_name<'a>(e: &Expression<'a>) -> Option<&'a [u8]> {
    match e {
        Expression::Parenthesized(p) => send_var_ex_name(p.expression),
        Expression::Variable(Variable::Direct(d))
            if !matches!(strip_dollar(d.name), b"GLOBALS" | b"this") =>
        {
            Some(strip_dollar(d.name))
        }
        _ => None,
    }
}

/// Whether an argument after the `i`th may write a variable (anything but
/// a literal, a constant or a plain variable).
fn later_arg_may_write(list: &[Argument], i: usize) -> bool {
    list.iter().skip(i + 1).any(arg_may_write)
}

/// [`later_arg_may_write`] for an argument list.
fn later_arg_may_write_list(list: &crate::parse::cst::ArgumentList, i: usize) -> bool {
    list.arguments.iter().skip(i + 1).any(arg_may_write)
}

/// Whether an argument assigns (at its top level) the plain variable
/// `expr` holds; never `$this`.
fn args_assign_var(list: &crate::parse::cst::ArgumentList, expr: &Expression) -> bool {
    match expr {
        Expression::Variable(Variable::Direct(d)) => args_assign_name(list, d.name),
        _ => false,
    }
}

/// Whether an argument assigns (at its top level) the variable `$name`,
/// or unpacks more than a plain value.
fn args_assign_name(list: &crate::parse::cst::ArgumentList, name: &[u8]) -> bool {
    if name == b"$this" {
        return false;
    }
    list.arguments.iter().any(|a| {
        // An unpacked expression may assign anywhere in it.
        if matches!(a, Argument::Positional(p) if p.ellipsis.is_some()) && arg_may_write(a) {
            return true;
        }
        let mut e = arg_value(a);
        while let Expression::Parenthesized(p) = e {
            e = p.expression;
        }
        matches!(e, Expression::Assignment(x)
            if matches!(x.lhs, Expression::Variable(Variable::Direct(d)) if d.name == name))
    })
}

/// Whether an argument after the `i`th assigns or increments the plain
/// variable `name` (with its `$`) at its top level.
fn later_arg_assigns(list: &[Argument], i: usize, name: &[u8]) -> bool {
    use crate::parse::cst::{UnaryPostfixOperator as Post, UnaryPrefixOperator as Pre};
    let is_var =
        |e: &Expression| matches!(e, Expression::Variable(Variable::Direct(d)) if d.name == name);
    list.iter()
        .skip(i + 1)
        .any(|a| match crate::util::unparen(arg_value(a)) {
            Expression::Assignment(x) => is_var(x.lhs),
            Expression::UnaryPostfix(u) => {
                matches!(u.operator, Post::PostIncrement(_) | Post::PostDecrement(_))
                    && is_var(u.operand)
            }
            Expression::UnaryPrefix(u) => {
                matches!(u.operator, Pre::PreIncrement(_) | Pre::PreDecrement(_))
                    && is_var(u.operand)
            }
            _ => false,
        })
}

/// [`later_arg_assigns`], or a later argument that mentions `name` inside
/// an expression that can write it (`[$p] = ..`, `$q = $p = 1`, `g($p)`
/// with a by-ref `g`).
fn later_arg_may_change(list: &[Argument], i: usize, name: &[u8]) -> bool {
    use crate::parse::cst::{Node, UnaryPostfixOperator as Post, UnaryPrefixOperator as Pre};
    fn scan(node: Node, name: &[u8], mentions: &mut bool, writes: &mut bool) {
        match node {
            Node::DirectVariable(d) if d.name == name => *mentions = true,
            Node::Assignment(_) | Node::Call(_) | Node::Instantiation(_) => *writes = true,
            Node::UnaryPrefix(u)
                if matches!(u.operator, Pre::PreIncrement(_) | Pre::PreDecrement(_)) =>
            {
                *writes = true
            }
            Node::UnaryPostfix(u)
                if matches!(u.operator, Post::PostIncrement(_) | Post::PostDecrement(_)) =>
            {
                *writes = true
            }
            _ => {}
        }
        node.visit_children(|ch| crate::deep_node(ch, || scan(ch, name, mentions, writes)));
    }
    later_arg_assigns(list, i, name)
        || list.iter().skip(i + 1).any(|a| {
            let e = arg_value(a);
            if !arg_may_write(a) {
                return false;
            }
            let (mut m, mut w) = (false, false);
            scan(Node::Expression(e), name, &mut m, &mut w);
            m && w
        })
}

/// Whether an argument after the `i`th mentions the variable `name` (with its
/// `$`), when one of them is more than a variable (a list of variables is
/// sent in turn).
fn later_arg_mentions(list: &[Argument], i: usize, name: &[u8]) -> bool {
    use crate::parse::cst::Node;
    fn scan(node: Node, name: &[u8], found: &mut bool) {
        match node {
            _ if *found => {}
            Node::DirectVariable(d) if d.name == name => *found = true,
            _ => node.visit_children(|ch| crate::deep_node(ch, || scan(ch, name, found))),
        }
    }
    later_arg_may_write(list, i)
        && list[i + 1..].iter().any(|a| {
            let mut found = false;
            scan(Node::Expression(arg_value(a)), name, &mut found);
            found
        })
}

/// Whether an argument after the `i`th runs code that could write a
/// variable through another name (a call, an assignment, an increment, an
/// include or eval).
fn later_arg_runs_code(list: &[Argument], i: usize) -> bool {
    use crate::parse::cst::{Node, UnaryPostfixOperator as Post, UnaryPrefixOperator as Pre};
    fn scan(node: Node, writes: &mut bool) {
        if *writes {
            return;
        }
        match node {
            Node::Assignment(_)
            | Node::Call(_)
            | Node::Instantiation(_)
            | Node::EvalConstruct(_)
            | Node::IncludeConstruct(_)
            | Node::IncludeOnceConstruct(_)
            | Node::RequireConstruct(_)
            | Node::RequireOnceConstruct(_) => *writes = true,
            Node::UnaryPrefix(u)
                if matches!(u.operator, Pre::PreIncrement(_) | Pre::PreDecrement(_)) =>
            {
                *writes = true
            }
            Node::UnaryPostfix(u)
                if matches!(u.operator, Post::PostIncrement(_) | Post::PostDecrement(_)) =>
            {
                *writes = true
            }
            _ => node.visit_children(|ch| crate::deep_node(ch, || scan(ch, writes))),
        }
    }
    list.iter()
        .skip(i + 1)
        .filter(|a| arg_may_write(a))
        .any(|a| {
            let mut w = false;
            scan(Node::Expression(arg_value(a)), &mut w);
            w
        })
}

/// Whether an argument after the `i`th runs a file or code in the scope of
/// the call.
fn later_arg_includes(list: &[Argument], i: usize) -> bool {
    use crate::parse::cst::Node;
    fn scan(node: Node, found: &mut bool) {
        match node {
            Node::EvalConstruct(_)
            | Node::IncludeConstruct(_)
            | Node::IncludeOnceConstruct(_)
            | Node::RequireConstruct(_)
            | Node::RequireOnceConstruct(_) => *found = true,
            _ if *found => {}
            _ => node.visit_children(|ch| crate::deep_node(ch, || scan(ch, found))),
        }
    }
    list[i + 1..].iter().any(|a| {
        let mut found = false;
        scan(Node::Expression(arg_value(a)), &mut found);
        found
    })
}

/// The expression an argument passes.
fn arg_value<'a>(a: &Argument<'a>) -> &'a Expression<'a> {
    match a {
        Argument::Positional(q) => q.value,
        Argument::Named(n) => n.value,
    }
}

/// See [`ProtoBuilder::checks_method`].
fn only_reads(e: &Expression) -> bool {
    use crate::parse::cst::{Access, ArrayElement, ClassLikeMemberSelector};
    let elements = |mut l: std::slice::Iter<ArrayElement>| {
        l.all(|e| match e {
            ArrayElement::KeyValue(kv) => only_reads(kv.key) && only_reads(kv.value),
            ArrayElement::Value(v) => only_reads(v.value),
            ArrayElement::Variadic(_) | ArrayElement::Missing(_) => false,
        })
    };
    match e {
        Expression::Literal(_)
        | Expression::ConstantAccess(_)
        | Expression::Variable(Variable::Direct(_))
        | Expression::Access(Access::ClassConstant(_)) => true,
        Expression::Access(Access::Property(p)) => {
            matches!(p.object, Expression::Variable(Variable::Direct(_)))
                && matches!(p.property, ClassLikeMemberSelector::Identifier(_))
        }
        Expression::Parenthesized(p) => only_reads(p.expression),
        Expression::Array(a) => elements(a.elements.nodes.iter()),
        Expression::LegacyArray(a) => elements(a.elements.nodes.iter()),
        _ => false,
    }
}

/// Whether running the arguments can be seen (anything but literals and
/// plain variables): the callee must be looked up before them.
fn args_run_code<'a>(mut args: impl Iterator<Item = &'a Argument<'a>>) -> bool {
    args.any(|a| {
        !matches!(
            arg_value(a),
            Expression::Literal(_) | Expression::Variable(Variable::Direct(_))
        )
    })
}

/// An argument other than a literal, a constant or a plain variable.
fn arg_may_write(a: &Argument) -> bool {
    !matches!(
        arg_value(a),
        Expression::Literal(_)
            | Expression::ConstantAccess(_)
            | Expression::Variable(Variable::Direct(_))
    )
}

/// Whether `e` is a `$var[...]` / `$var->p` / `C::$p[...]` chain rooted at a
/// variable other than `$GLOBALS` or at a static property: the arguments
/// SEND_FUNC_ARG can bind by reference (a chain on a call result or other
/// temporary is passed by value).
/// Calls php compiles to dedicated opcodes instead of a function call
/// (zend_try_compile_special_func): they never appear as a trace frame, and a
/// callback they invoke is called from the caller's own line.
pub(crate) fn compiled_inline(lcname: &[u8], argc: usize) -> bool {
    match lcname {
        b"strlen" | b"is_null" | b"is_bool" | b"is_int" | b"is_float" | b"is_string"
        | b"is_array" | b"is_object" | b"is_resource" | b"is_scalar" | b"boolval" | b"intval"
        | b"floatval" | b"strval" | b"gettype" | b"count" | b"sizeof" => argc == 1,
        b"get_class" => argc <= 1,
        b"get_called_class" | b"func_num_args" | b"func_get_args" => argc == 0,
        b"array_key_exists" | b"call_user_func_array" => argc == 2,
        b"call_user_func" => argc >= 1,
        _ => false,
    }
}

/// php's frameless internal calls (ZEND_FRAMELESS_FUNCTION, by arity):
/// they get no execute_data, so what they run sees their caller's frame.
pub(crate) fn frameless_icall(lcname: &[u8], argc: usize) -> bool {
    match lcname {
        b"dechex" | b"is_numeric" | b"strtolower" | b"strtoupper" => argc == 1,
        b"class_exists" | b"dirname" | b"implode" | b"ltrim" | b"rtrim" | b"trim" => {
            argc == 1 || argc == 2
        }
        b"in_array" | b"strpos" | b"strstr" | b"strtr" | b"substr" => argc == 2 || argc == 3,
        b"max" | b"min" | b"preg_match" | b"property_exists" | b"str_contains"
        | b"str_ends_with" | b"str_starts_with" => argc == 2,
        b"clamp" | b"preg_replace" | b"str_replace" => argc == 3,
        _ => false,
    }
}

impl ProtoBuilder<'_> {
    /// zend_compile_pipe: `$x |> f(...)` is the call `f($x)`, `$x |> $expr`
    /// is `($expr)($x)`. The operand runs first, copied to a temporary so
    /// a by-reference parameter refuses it.
    pub(crate) fn compile_pipe(&mut self, p: &crate::parse::cst::Pipe) -> Result<Reg, Thrown> {
        use crate::parse::cst::{
            ArgumentList, Call, FunctionCall, Keyword, MethodCall, PartialApplication as Pa,
            PositionalArgument, StaticMethodCall, TokenSeparatedSequence,
        };
        if let Expression::ArrowFunction(_) = p.callable {
            return Err(compile_error(
                "Arrow functions on the right hand side of |> must be parenthesized",
                self.cur_line,
            ));
        }
        let operand = self.compile_to_temp(p.input)?;
        // Stand-ins for already computed values: compile_expr hands back
        // the register bound to the node's address.
        let span = p.input.span();
        let arg_kw = Keyword {
            span,
            value: b"static",
        };
        let arg_expr = Expression::Static(&arg_kw);
        let callable = unparen(p.callable);
        let applied = partial_apply(callable, &arg_expr);
        let optimized = applied.is_some();
        let args = applied.unwrap_or_else(|| {
            vec![Argument::Positional(PositionalArgument {
                ellipsis: None,
                value: &arg_expr,
            })]
        });
        let list = |left_parenthesis, right_parenthesis| ArgumentList {
            left_parenthesis,
            arguments: TokenSeparatedSequence {
                nodes: &args,
                tokens: &[],
            },
            right_parenthesis,
        };
        let mark = self.expr_regs.len();
        self.expr_regs
            .push((&arg_expr as *const Expression as usize, operand));
        let callee_kw;
        let callee_expr;
        let call = match callable {
            Expression::PartialApplication(Pa::Function(f)) if optimized => {
                Call::Function(FunctionCall {
                    function: f.function,
                    argument_list: list(
                        f.argument_list.left_parenthesis,
                        f.argument_list.right_parenthesis,
                    ),
                })
            }
            Expression::PartialApplication(Pa::StaticMethod(s)) if optimized => {
                Call::StaticMethod(StaticMethodCall {
                    class: s.class,
                    double_colon: s.double_colon,
                    method: s.method.clone(),
                    argument_list: list(
                        s.argument_list.left_parenthesis,
                        s.argument_list.right_parenthesis,
                    ),
                })
            }
            Expression::PartialApplication(Pa::Method(m)) if optimized => {
                Call::Method(MethodCall {
                    object: m.object,
                    arrow: m.arrow,
                    method: m.method.clone(),
                    argument_list: list(
                        m.argument_list.left_parenthesis,
                        m.argument_list.right_parenthesis,
                    ),
                })
            }
            other => {
                let callee = match self.compile_expr(other) {
                    Ok(r) => r,
                    Err(e) => {
                        self.expr_regs.truncate(mark);
                        return Err(e);
                    }
                };
                callee_kw = Keyword {
                    span: other.span(),
                    value: b"static",
                };
                callee_expr = Expression::Static(&callee_kw);
                self.expr_regs
                    .push((&callee_expr as *const Expression as usize, callee));
                Call::Function(FunctionCall {
                    function: &callee_expr,
                    argument_list: list(other.span(), other.span()),
                })
            }
        };
        let at = match &call {
            Call::Function(fc) => fc.function.span(),
            Call::Method(mc) => mc.method.span(),
            Call::NullSafeMethod(mc) => mc.method.span(),
            Call::StaticMethod(smc) => smc.method.span(),
        };
        self.call_lines.push(self.cx.line_of(at.start.offset));
        let r = self.compile_call(&call);
        self.call_lines.pop();
        self.expr_regs.truncate(mark);
        r
    }
}

/// `clone` as mago gives it for `clone(...)` (a local name), or `\clone`.
fn is_clone_name(id: &Identifier) -> bool {
    match id {
        Identifier::Local(l) => l.value.eq_ignore_ascii_case(b"clone"),
        Identifier::FullyQualified(f) => f.value.eq_ignore_ascii_case(b"\\clone"),
        Identifier::Qualified(_) => false,
    }
}

/// zend_is_pipe_optimizable_callable_name: `assert` takes another operand.
pub(crate) fn names_assert(function: &Expression) -> bool {
    matches!(function, Expression::Identifier(id)
        if id.value().strip_prefix(b"\\").unwrap_or(id.value()).eq_ignore_ascii_case(b"assert"))
}

/// The builtins [`ProtoBuilder::emit_array_map_check`] calls.
const ARRAY_MAP_CHECK: [&[u8]; 4] = [
    b"is_array",
    b"is_bool",
    b"get_debug_type",
    b"str_starts_with",
];

/// A function named by the source itself: nothing to evaluate.
fn is_literal_name(function: &Expression) -> bool {
    use crate::parse::cst::Literal;
    matches!(
        function,
        Expression::Identifier(_)
            | Expression::ConstantAccess(_)
            | Expression::Literal(Literal::String(_))
    )
}

/// Whether zend_compile_func_array_map compiles `array_map($callback,
/// $array)` to a loop: the callback is `f(...)` or `C::m(...)`, the file has
/// no strict_types, and the array is not known to be something else. A
/// partial application qualifies when its bound arguments are literals.
pub(crate) fn array_map_is_loop(cx: &FileCtx, callback: &Expression, array: &Expression) -> bool {
    use crate::parse::cst::{Literal, PartialApplication as Pa};
    let callback = unparen(callback);
    let Expression::PartialApplication(pa @ (Pa::Function(_) | Pa::StaticMethod(_))) = callback
    else {
        return false;
    };
    let literals = pa.get_argument_list().arguments.iter().all(|a| {
        let value = match a {
            PartialArgument::Positional(p) if p.ellipsis.is_some() => return false,
            PartialArgument::Positional(p) => p.value,
            PartialArgument::Named(n) => n.value,
            _ => return true,
        };
        matches!(unparen(value), Expression::Literal(l)
            if !matches!(l, Literal::True(_) | Literal::False(_) | Literal::Null(_)))
    });
    literals
        && partial_apply(callback, array).is_some()
        && !cx.strict_types
        && builtin_sig(cx, b"array_map").is_some()
        && crate::fold::fold_const(cx, array).map_or(true, |v| matches!(v, Value::Array(_)))
}

/// zend_partial_apply: the arguments of `callable`, a partial application
/// (`f(...)` too), with `value` for its one placeholder. `None` when a call
/// with them is not the same.
pub(crate) fn partial_apply<'a>(
    callable: &'a Expression<'a>,
    value: &'a Expression<'a>,
) -> Option<Vec<Argument<'a>>> {
    use crate::parse::cst::{NamedArgument, PartialApplication as Pa, PositionalArgument};
    let Expression::PartialApplication(pa) = unparen(callable) else {
        return None;
    };
    if matches!(pa, Pa::Function(f) if names_assert(f.function)) {
        return None;
    }
    let (mut placeholders, mut named) = (0, false);
    let mut out = Vec::new();
    for a in pa.get_argument_list().arguments.iter() {
        let positional = Argument::Positional(PositionalArgument {
            ellipsis: None,
            value,
        });
        out.push(match a {
            PartialArgument::Positional(p) => Argument::Positional(p.clone()),
            PartialArgument::Named(n) => {
                named = true;
                Argument::Named(n.clone())
            }
            PartialArgument::NamedPlaceholder(n) => {
                (placeholders, named) = (placeholders + 1, true);
                Argument::Named(NamedArgument {
                    name: n.name,
                    colon: n.colon,
                    value,
                })
            }
            PartialArgument::Placeholder(_) => {
                placeholders += 1;
                positional
            }
            // It would be a positional argument after a named one.
            PartialArgument::VariadicPlaceholder(_) if named => return None,
            PartialArgument::VariadicPlaceholder(_) => {
                placeholders += 1;
                positional
            }
        });
    }
    // Several placeholders usually fail for a missing argument.
    (placeholders == 1).then_some(out)
}
