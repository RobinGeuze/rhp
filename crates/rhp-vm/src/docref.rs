//! `php_verror`'s finishing of a docref message (`name(): text`): the
//! html_errors step (`Vm::docref_html`) and php 8.6's `error_include_args`,
//! which puts the running function's arguments between the parentheses, as
//! a trace prints them.
//!
//! Every message a builtin raises through `Host::emit_diagnostic` or
//! `Host::docref_diagnostic` passes here, so a raise site writes `name(): `
//! and nothing else. Only the setting is read while it is off.

use std::borrow::Cow;

use rhp_builtins::zend::exceptions::trace_args;
use rhp_builtins::{self as builtins, Host};
use rhp_bytecode::signatures::Signature;
use rhp_bytecode::Instr;
use rhp_values::{ArrayKey, PhpArray, Value};

use crate::{deref, Vm};

/// What `zend_error` messages that look like docref ones say after the
/// `name(): `: they keep the empty parentheses.
const ENGINE_TEXTS: [&[u8]; 3] = [
    b"Passing null to parameter #",
    b"Argument #3 ($case_insensitive) is ignored",
    b"The $exclude_disabled parameter has no effect",
];

impl Vm {
    /// `msg` (`name(): text`) as php_verror hands it to php_error.
    pub(crate) fn docref_message<'a>(&mut self, msg: &'a [u8]) -> Cow<'a, [u8]> {
        let text = msg.windows(4).position(|w| w == b"(): ").map(|p| p + 4);
        if text.is_some_and(|t| is_engine_text(&msg[t..])) {
            return Cow::Borrowed(msg);
        }
        let html = self.docref_html(msg);
        self.with_args(html)
    }

    /// php_message_handler_for_zend's "Failed opening" warning of construct
    /// or function `name`: its manual link is include's.
    pub(crate) fn failed_opening(
        &mut self,
        name: &str,
        path: &[u8],
        include_path: &[u8],
    ) -> Result<(), rhp_values::Thrown> {
        let msg = [
            &b"include(): Failed opening '"[..],
            path,
            b"' for inclusion (include_path='",
            include_path,
            b"')",
        ]
        .concat();
        let html = self.docref_html(&msg);
        let msg = [name.as_bytes(), &html[b"include".len()..]].concat();
        let msg = self.with_args(Cow::Owned(msg)).into_owned();
        self.diag(builtins::E_WARNING, &msg)
    }

    /// `error_include_args`: `html` (a finished `name(): text`) with the
    /// arguments in.
    fn with_args<'a>(&mut self, html: Cow<'a, [u8]>) -> Cow<'a, [u8]> {
        let on = self
            .ini_get(b"error_include_args")
            .is_some_and(|v| crate::ini_bool(&v));
        if !on {
            return html;
        }
        let Some(open) = html.windows(2).position(|w| w == b"()") else {
            return html;
        };
        let Some(args) = self.running_args(&html[..open]) else {
            return html;
        };
        let mut shown = Vec::new();
        trace_args(self, &args, &mut shown);
        if self
            .ini_get(b"html_errors")
            .is_some_and(|v| crate::ini_bool(&v))
        {
            shown = builtins::main::sapi::escape_html(self, &shown);
        }
        Cow::Owned([&html[..=open], &shown, &html[open + 1..]].concat())
    }

    /// `zend_trace_current_function_args_string`: the arguments of the
    /// running function, if it is `name` (a sensitive one as the trace has
    /// it, an include's operand).
    fn running_args(&mut self, name: &[u8]) -> Option<PhpArray> {
        if let Some(operand) = self.include_operand(name) {
            let mut a = PhpArray::new();
            a.push(operand);
            return Some(a);
        }
        if let Some(n) = self.native_calls.last() {
            if n.method_of.is_none() && n.name.as_bytes() == name {
                return Some(self.native_args(n));
            }
        }
        let trace = self.build_trace_ex(false, false);
        let Some((_, Value::Array(frame))) = trace.nth(0) else {
            return None;
        };
        let part = |k: &[u8]| frame.get(&ArrayKey::from_bytes(k)).map(deref);
        let Some(Value::Str(function)) = part(b"function") else {
            return None;
        };
        let function = function.as_bytes();
        let running = match part(b"class") {
            Some(Value::Str(class)) => name
                .strip_suffix(function)
                .and_then(|n| n.strip_suffix(b"::"))
                .is_some_and(|c| c == class.as_bytes()),
            _ => name == function,
        };
        match part(b"args") {
            Some(Value::Array(a)) if running => Some(a),
            _ => None,
        }
    }

    /// The arguments of running builtin `n` as a trace shows them.
    fn native_args(&self, n: &crate::NativeCall) -> PhpArray {
        let mut out = PhpArray::new();
        let sig = rhp_bytecode::signatures::function(n.name.as_bytes());
        // SAFETY: see `NativeCall::args`: every entry still in
        // `native_calls` points at live slices.
        let (args, named) = unsafe { (&*n.args, &*n.named) };
        for (i, v) in args.iter().enumerate() {
            let v = deref(v);
            let sensitive = sig.and_then(|s| s.param(i)).is_some_and(|p| p.sensitive());
            out.push(if sensitive {
                self.sensitive_value(v)
            } else if i < 64 && n.shown_str >> i & 1 != 0 {
                Value::str(rhp_values::conv::to_string_bytes(&v))
            } else {
                v
            });
        }
        for (name, v) in named {
            out.insert(ArrayKey::Str(name.clone()), deref(v));
        }
        out
    }

    /// The operand of the include the innermost frame is at, if `name` is
    /// that construct and no builtin runs.
    fn include_operand(&mut self, name: &[u8]) -> Option<Value> {
        let top = self.stack.len().checked_sub(1)?;
        if self.native_calls.last().is_some_and(|n| n.caller >= top) {
            return None;
        }
        let f = &self.stack[top];
        let at = f.pc().checked_sub(1).and_then(|pc| f.proto.code.get(pc));
        match at {
            Some(&Instr::Include { path, kind, .. }) if kind.name().as_bytes() == name => {
                self.reg_r(top, path).ok()
            }
            _ => None,
        }
    }
}

fn is_engine_text(text: &[u8]) -> bool {
    ENGINE_TEXTS.iter().any(|t| text.starts_with(t))
}
