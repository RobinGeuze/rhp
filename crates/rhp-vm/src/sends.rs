//! php's SEND_VAL_EX and SEND_VAR_NO_REF_EX: an argument that is no variable
//! meets a by-reference parameter of a callee known only at run time. A value
//! throws, a call's result notices. The call itself checks the arguments in
//! its window (`Vm::check_sends`); where a later argument runs code, which
//! would show the difference, and for arguments that travel in an array,
//! [`rhp_bytecode::Instr::CheckSends`] does.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_bytecode::signatures::Signature;
use rhp_bytecode::{FunctionProto, SendTarget, SentTemp, NAMED_ARG, NO_ARGS, NO_NAME, SEND_VAR};
use rhp_values::text::lossless;
use rhp_values::{ArrayKey, ClassId, PhpArray, PhpStr, Thrown, Value};

use crate::calls::{unknown_named_param, SendTo};
use crate::sites::Site;
use crate::{Frame, Vm};

/// The parameter an argument goes to.
struct Param {
    /// Its position, from 1.
    pos: usize,
    /// Its name, unless it is the variadic one.
    name: Option<String>,
    by_ref: bool,
}

impl Vm {
    /// Whether the callee of the `CheckSends` with the checks `at`, remembered
    /// at the call's `site`, takes nothing by reference.
    #[inline(always)]
    pub(crate) fn sends_values(site: &Cell<Site>, f: &Frame, at: u16) -> bool {
        match f.proto.send_checks[at as usize].target {
            SendTarget::Method(obj, _) => match &f.regs[obj as usize] {
                Value::Object(h) => {
                    Self::method_target(site, f, h.borrow().class).is_some_and(|(t, _)| !t.by_ref)
                }
                _ => false,
            },
            SendTarget::Static(class, _) => {
                Self::static_target(site, f, class).is_some_and(|(t, ..)| !t.by_ref)
            }
            _ => false,
        }
    }

    /// `CheckSends`.
    #[inline(never)]
    pub(crate) fn check_sent(&mut self, top: usize, at: u16) -> Result<(), Thrown> {
        let proto = self.stack[top].proto.clone();
        let check = &proto.send_checks[at as usize];
        if let SendTarget::Value(c) = check.target {
            if let Value::Closure(cd) = self.reg_get(top, c) {
                if cd.wrapped.is_none() && check.args == NO_ARGS && !self.closure_target(&cd).by_ref
                {
                    return Ok(());
                }
            }
        }
        if let SendTarget::Method(obj, n) = check.target {
            if let Value::Object(h) = &self.stack[top].regs[obj as usize] {
                if proto.names[n as usize].as_bytes() == b"__construct" {
                    let cls = h.borrow().class;
                    if self.new_target(cls).ctor.is_none_or(|t| !t.by_ref) && check.args == NO_ARGS
                    {
                        return Ok(());
                    }
                }
            }
        }
        let Some(to) = self.send_to(top, check.target)? else {
            // (The call fails.)
            return Ok(());
        };
        match &to {
            SendTo::Values => Ok(()),
            SendTo::Proto(p, scope) => self.check_proto_sends(top, p, *scope, None, check),
            SendTo::Callable(c) => {
                let invoked = rhp_builtins::zend::closures::closure_invoke_of(c);
                let (c, shown) = match &invoked {
                    Some(closure) => (closure, Some("Closure::__invoke")),
                    None => (c, None),
                };
                if let Some((p, scope)) = self.callable_proto(c) {
                    return self.check_proto_sends(top, &p, scope, shown, check);
                }
                let Some((_, sig)) = self.callable_builtin(c) else {
                    return Ok(());
                };
                let param = |s: &SentTemp, name: Option<&PhpStr>| {
                    let i = match name {
                        None => Some(s.idx as usize).filter(|&i| i < sig.params.len()),
                        Some(n) => sig
                            .params
                            .iter()
                            .position(|p| !p.variadic() && p.name.as_bytes() == n.as_bytes()),
                    };
                    let (i, p) = match i {
                        Some(i) => (i, &sig.params[i]),
                        None => (
                            sig.params.len() - 1,
                            sig.params.last().filter(|p| p.variadic())?,
                        ),
                    };
                    Some(Param {
                        pos: name.map_or(s.idx as usize, |_| i) + 1,
                        name: (!p.variadic()).then(|| p.name.to_string()),
                        by_ref: sig.by_ref(i) && !p.prefer_ref(),
                    })
                };
                self.check_temps(top, check, shown.unwrap_or(sig.name), param)
            }
        }
    }

    fn check_proto_sends(
        &mut self,
        top: usize,
        p: &FunctionProto,
        scope: Option<ClassId>,
        shown: Option<&str>,
        check: &rhp_bytecode::SendCheck,
    ) -> Result<(), Thrown> {
        let by_ref = p.params.iter().any(|q| q.by_ref);
        // (Prelude code's parameters are those of its stub.)
        if !by_ref && (check.args == NO_ARGS || p.is_internal()) {
            return Ok(());
        }
        let fname = match shown {
            Some(n) => n.to_string(),
            None if by_ref => self.func_display_name(p, scope),
            None => String::new(),
        };
        let internal = p.is_internal();
        let param = |s: &SentTemp, name: Option<&PhpStr>| {
            let i = match name {
                None => Some(s.idx as usize).filter(|&i| i < p.params.len()),
                Some(n) => p.params.iter().position(|q| {
                    !q.variadic && p.names[q.name as usize].as_bytes() == n.as_bytes()
                }),
            };
            let (i, q) = match i {
                Some(i) => (i, Some(&p.params[i])),
                None => (
                    p.params.len().saturating_sub(1),
                    p.params.last().filter(|q| q.variadic),
                ),
            };
            if q.is_none() && !internal && name.is_some() {
                return None;
            }
            Some(Param {
                pos: name.map_or(s.idx as usize, |_| i) + 1,
                name: q
                    .filter(|q| !q.variadic)
                    .map(|q| lossless(p.names[q.name as usize].as_bytes()).into_owned()),
                by_ref: q.is_some_and(|q| q.by_ref),
            })
        };
        self.check_temps(top, check, &fname, param)
    }

    /// `param` gives the parameter of an argument; `None` for a name the
    /// callee does not take.
    fn check_temps(
        &mut self,
        top: usize,
        check: &rhp_bytecode::SendCheck,
        fname: &str,
        param: impl Fn(&SentTemp, Option<&PhpStr>) -> Option<Param>,
    ) -> Result<(), Thrown> {
        let proto = self.stack[top].proto.clone();
        for s in &check.sent {
            let name = (s.name != NO_NAME).then(|| &proto.names[s.name as usize]);
            let Some(p) = param(s, name) else {
                match name {
                    Some(n) => return Err(unknown_named_param(n)),
                    None => continue,
                }
            };
            if s.idx == NAMED_ARG
                && p.name.is_some()
                && self.sent_before(top, check.args, p.pos - 1)
            {
                // (The call throws "overwrites previous argument".)
                return Err(crate::calls::overwrites_param(name.expect("named")));
            }
            if !p.by_ref || self.with_sent(top, check, s, name, |v| matches!(v, Value::Ref(_))) {
                continue;
            }
            if s.kind != SEND_VAR {
                let label = p.name.map(|n| format!(" (${n})")).unwrap_or_default();
                // (Its operand goes first, FREE_OP1.)
                let mut sent = Value::Null;
                self.with_sent(top, check, s, name, |v| {
                    std::mem::swap(v, &mut sent);
                    true
                });
                self.note_drop(&sent);
                drop(sent);
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "{fname}(): Argument #{}{label} could not be passed by reference",
                        p.pos
                    ),
                ));
            }
            self.diag(
                rhp_builtins::E_NOTICE,
                "Only variables should be passed by reference",
            )?;
            // sent in a reference of its own
            self.with_sent(top, check, s, name, |v| {
                let old = std::mem::replace(v, Value::Null);
                *v = Value::Ref(Rc::new(RefCell::new(old)));
                true
            });
        }
        Ok(())
    }

    /// Whether the array of arguments has one at position `i`.
    fn sent_before(&self, top: usize, args: rhp_bytecode::Reg, i: usize) -> bool {
        matches!(&self.stack[top].regs[args as usize],
            Value::Array(a) if a.get(&ArrayKey::Int(i as i64)).is_some())
    }

    /// `f` on the place of the argument `s`; false when it is not there.
    fn with_sent(
        &mut self,
        top: usize,
        check: &rhp_bytecode::SendCheck,
        s: &SentTemp,
        name: Option<&PhpStr>,
        f: impl FnOnce(&mut Value) -> bool,
    ) -> bool {
        let regs = &mut self.stack[top].regs;
        if check.args == NO_ARGS {
            return f(&mut regs[s.reg as usize]);
        }
        let key = match name {
            Some(n) => ArrayKey::Str(n.clone()),
            None => ArrayKey::Int(s.idx.into()),
        };
        match &mut regs[check.args as usize] {
            Value::Array(a) => a.get_mut(&key).is_some_and(f),
            _ => false,
        }
    }

    /// What the call of `target` runs. `None`: it fails.
    fn send_to(&mut self, top: usize, target: SendTarget) -> Result<Option<SendTo>, Thrown> {
        let invoke = |c: Value| {
            let mut pair = PhpArray::new();
            pair.push(c);
            pair.push(Value::str("__invoke"));
            Some(SendTo::Callable(Value::Array(pair)))
        };
        let name_of = |vm: &Vm, r| match vm.reg_get(top, r) {
            Value::Str(n) => Some(n),
            _ => None,
        };
        let named = |vm: &Vm, n: rhp_bytecode::NIdx| vm.stack[top].proto.names[n as usize].clone();
        Ok(match target {
            SendTarget::Method(obj, n) => {
                let n = named(self, n);
                match self.reg_get(top, obj) {
                    // (A `new`: anybody's constructor, `check_ctor_access`
                    // has the say.)
                    Value::Object(h) if n.as_bytes() == b"__construct" => {
                        let m = self.lookup_method(h.borrow().class, b"__construct");
                        Some(m.map_or(SendTo::Values, SendTo::method))
                    }
                    c @ Value::Closure(_) if n.as_bytes().eq_ignore_ascii_case(b"__invoke") => {
                        invoke(c)
                    }
                    _ => self.method_sent_to(top, obj, n.as_bytes()),
                }
            }
            SendTarget::MethodDyn(obj, n) => match name_of(self, n) {
                Some(n)
                    if n.as_bytes().eq_ignore_ascii_case(b"__invoke")
                        && matches!(self.reg_get(top, obj), Value::Closure(_)) =>
                {
                    invoke(self.reg_get(top, obj))
                }
                Some(n) => self.method_sent_to(top, obj, n.as_bytes()),
                None => None,
            },
            SendTarget::Static(class, n) => {
                let n = named(self, n);
                let ctor = n.as_bytes().eq_ignore_ascii_case(b"__construct");
                self.static_sent_now(top, class, n.as_bytes(), ctor)?
            }
            SendTarget::StaticDyn(class, n) => match name_of(self, n) {
                Some(n) => self.static_sent_now(top, class, n.as_bytes(), false)?,
                None => None,
            },
            SendTarget::Func(f) => match self.stack[top].regs[f as usize] {
                Value::Int(f) if f >= 0 => Some(SendTo::Proto(
                    self.functions[f as usize].proto.clone(),
                    None,
                )),
                _ => None,
            },
            SendTarget::Value(c) => {
                let mut c = self.reg_get(top, c);
                if let Value::Array(a) = &c {
                    // (`['C', 'm']` as the call takes it.)
                    let mut pair = PhpArray::new();
                    for (_, v) in a.iter() {
                        pair.push(rhp_values::ops::deref(v));
                    }
                    c = Value::Array(pair);
                }
                Some(SendTo::Callable(c))
            }
        })
    }
}
