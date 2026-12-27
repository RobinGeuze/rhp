//! Diagnostics, exceptions and unwinding: raising and displaying errors,
//! backtraces, uncaught throwables and `finally`.

use std::rc::Rc;

use rhp_builtins::{self as builtins, Host};
use rhp_bytecode::{FunctionProto, Instr};
use rhp_values::text::{lossless, Message};
use rhp_values::{conv, ArrayKey, ClassId, ObjectHandle, PhpArray, Thrown, Value};

use crate::calls::{is_engine_helper_name, is_handler_accessor};
use crate::{deref, ini_bool, Frame, Vm};

/// PG(display_errors) (main.c php_get_display_errors_mode).
pub(crate) enum DisplayErrors {
    Off,
    Stdout,
    Stderr,
}

/// Result of unwinding: a handler was installed, or the exception escaped the
/// current (sub)run and should propagate to the Rust caller.
pub(crate) enum UnwindResult {
    Caught,
    Escaped(Thrown),
}

/// What to do after a `finally` block completes.
pub(crate) enum FinallyCont {
    /// An exception was in flight (no catch matched); re-raise after finally.
    Rethrow(Thrown),
    /// A `return` crossed out of the try/catch; complete it after finally.
    Return(Value),
    /// A by-reference function's `return` (at `pc`, of `RET_REF_*` kind)
    /// crossed out of the try/catch: its type is checked again after the
    /// finally blocks, then RETURN_BY_REF's notice.
    ReturnRef(Value, u32, u8),
    /// A `break`/`continue` crossed out of the try/catch; jump after finally.
    Jump(u32),
    /// A destroyed generator runs its finally blocks: the next enclosing
    /// one runs after this, then the generator closes.
    ForcedClose,
}

pub(crate) use builtins::zend::builtin_functions::SILENCE_MASK as SILENCE_KEEPS;

/// A boolean ini directive (php's OnUpdateBool: "1", "on", "yes", "true").
fn ini_flag(name: &[u8]) -> bool {
    builtins::ini_value(name)
        .flatten()
        .is_some_and(|v| builtins::ini_parse_bool(&v))
}

/// A name as php's `%s` prints it: up to the first NUL (an anonymous class
/// `X@anonymous\0file:line$n` shows as `X@anonymous`).
pub(crate) fn c_name(name: &[u8]) -> &[u8] {
    &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())]
}

impl Vm {
    /// An `E_COMPILE_ERROR` raised while executing (e.g. a runtime class
    /// redeclaration): never seen by a user error handler, displayed with
    /// php 8.5's backtrace (when `fatal_error_backtraces` is on), then the
    /// request bails out (exit status 255).
    pub(crate) fn fatal_compile_error(&mut self, msg: &[u8]) -> Thrown {
        let (file, line) = match (0..self.stack.len())
            .rev()
            .find(|&i| !self.stack[i].proto.is_internal())
        {
            None => (Vec::new(), 0),
            Some(i) => (self.current_file(i), self.current_line(i) as i64),
        };
        self.fatal_compile_error_at(msg, file, line)
    }

    /// The backtrace a fatal error shows (`fatal_error_backtraces`).
    pub(crate) fn fatal_trace(&mut self) -> Vec<u8> {
        self.last_fatal_trace = None;
        if !ini_bool(&self.ini_get(b"fatal_error_backtraces").unwrap_or_default()) {
            return Vec::new();
        }
        let arr = self.build_trace();
        let s = builtins::zend::exceptions::trace_to_string(self, &Value::Array(arr.clone()));
        self.last_fatal_trace = Some(arr);
        s
    }

    /// [`Vm::fatal_compile_error`] reported at `file`:`line` (php's
    /// zend_error_at for errors found while linking a class).
    pub(crate) fn fatal_compile_error_at(
        &mut self,
        msg: &[u8],
        file: Vec<u8>,
        line: i64,
    ) -> Thrown {
        self.fatal_error_at(64, msg, file, line)
    }

    /// A fatal error of type `ty` (E_COMPILE_ERROR or E_ERROR) raised while
    /// executing, reported at `file`:`line`.
    pub(crate) fn fatal_error_at(
        &mut self,
        ty: i64,
        msg: &[u8],
        file: Vec<u8>,
        line: i64,
    ) -> Thrown {
        // zend_error reports a pending exception first, as a warning; the
        // fatal error itself then shows no backtrace.
        let pending = match self.pending_throw.take() {
            Some(t) if t.is_catchable() => {
                self.report_uncaught_as(t, builtins::E_WARNING, "Warning");
                true
            }
            t => {
                self.pending_throw = t;
                false
            }
        };
        if builtins::soap::throw_fatal(self, ty, msg) {
            return Thrown::Exit(255);
        }
        self.last_error = Some((ty, msg.to_vec(), file.clone(), line));
        let trace = if pending {
            self.last_fatal_trace = None;
            Vec::new()
        } else {
            self.fatal_trace()
        };
        self.display_error_trace(ty, "Fatal error", msg, &file, line, &trace);
        self.mark_objects_destructed();
        Thrown::Exit(255)
    }

    /// A fatal error of type `ty` at the innermost user frame, with the
    /// backtrace; the request bails out.
    pub(crate) fn fatal_error_here(&mut self, ty: i64, msg: &[u8]) -> Thrown {
        if self.no_code_running() {
            return self.fatal_error_at(ty, msg, b"Unknown".to_vec(), 0);
        }
        let (file, line) = match (0..self.stack.len())
            .rev()
            .find(|&i| !self.stack[i].proto.is_internal())
        {
            None => (Vec::new(), 0),
            Some(i) => (self.current_file(i), self.current_line(i) as i64),
        };
        self.fatal_error_at(ty, msg, file, line)
    }

    /// A throwable as `zval_get_string` makes it (its `__toString()`).
    pub(crate) fn throwable_string(&mut self, thrown: Thrown) -> Vec<u8> {
        let thrown = self.materialize(thrown, None);
        let Thrown::Object(h) = thrown else {
            return Vec::new();
        };
        match self.call_to_string(&h) {
            Ok(Value::Str(s)) => s.as_bytes().to_vec(),
            _ => Vec::new(),
        }
    }

    /// `$throwable->__toString()`, its result dereferenced.
    pub(crate) fn call_to_string(&mut self, h: &ObjectHandle) -> Result<Value, Thrown> {
        let cls = h.borrow().class;
        match self.lookup_method(cls, b"__tostring") {
            Some(m) => self
                .call_sync(&m, Some(h.clone()), cls, Vec::new())
                .map(|v| deref(&v)),
            None => {
                let obj = Value::Object(h.clone());
                builtins::zend::exceptions::throwable_to_string(self, &obj).map(Value::str)
            }
        }
    }

    /// Raise a php diagnostic (`E_WARNING`, `E_NOTICE`, …): record it for
    /// `error_get_last()` and display it (CLI `display_errors=1`) unless an
    /// `@` is in effect.
    /// php's `zend_error` for a non-fatal diagnostic of type `level`: the
    /// user error handler (when its mask covers `level`; called even under
    /// `@`, where `error_reporting()` reads as the fatal mask), and unless it
    /// returns false, nothing else; otherwise php_error_cb: `error_get_last`
    /// and the display / log step (masked by `error_reporting` and `@`). An
    /// exception from the handler becomes `pending_throw`.
    pub(crate) fn raise_error(&mut self, level: i64, msg: &(impl Message + ?Sized)) {
        let msg = &*msg.message();
        if let Some((file, line)) = self.const_expr_site() {
            return self.raise_error_at(level, msg, file, line as i64);
        }
        // The innermost user frame: prelude (built-in PHP-source) code has no
        // line map, and php reports internal functions at their caller.
        let (file, line) = match (0..self.stack.len())
            .rev()
            .find(|&i| !self.stack[i].proto.is_internal() && !self.is_const_expr_frame(i))
        {
            None if self.sapi.startup => (b"Unknown".to_vec(), 0),
            // After a fatal error's bailout no code is running.
            _ if self.unclean_shutdown && !self.in_shutdown_scope => (b"Unknown".to_vec(), 0),
            None => match self.fiber_resumer_site() {
                Some((_, _, true)) => (b"Unknown".to_vec(), 0),
                Some((file, line, false)) => (file, line as i64),
                None => (Vec::new(), 0),
            },
            // The user exception handler's call: php has no frame there.
            Some(i)
                if self.stack[i]
                    .proto
                    .flags
                    .contains(rhp_bytecode::ProtoFlags::SHUTDOWN_SCOPE) =>
            {
                (b"Unknown".to_vec(), 0)
            }
            Some(i) => (self.current_file(i), self.current_line(i) as i64),
        };
        self.raise_error_at(level, msg, file, line);
    }

    /// [`Vm::raise_error`] reported at `file`:`line`.
    pub(crate) fn raise_error_at(&mut self, level: i64, msg: &[u8], file: Vec<u8>, line: i64) {
        self.raise_error_at_ex(level, msg, file, line, true);
    }

    /// Whether a user error handler gets a diagnostic of `level`.
    fn user_handler_takes(&self, level: i64, user_handler: bool) -> bool {
        let unsafe_level = level
            & (builtins::E_ERROR
                | builtins::E_PARSE
                | builtins::E_CORE_ERROR
                | builtins::E_CORE_WARNING
                | builtins::E_COMPILE_ERROR
                | builtins::E_COMPILE_WARNING)
            != 0;
        user_handler
            && !unsafe_level
            && matches!(self.error_handlers.last(),
                Some((h, mask)) if !matches!(h, Value::Null | Value::Bool(false)) && mask & level != 0)
    }

    /// [`Vm::raise_error_at`]; without `user_handler` the user error
    /// handler is skipped (php_error_cb only).
    pub(crate) fn raise_error_at_ex(
        &mut self,
        level: i64,
        msg: &[u8],
        file: Vec<u8>,
        line: i64,
        user_handler: bool,
    ) {
        self.diag_seq += 1;
        match &self.pending_throw {
            // a fatal error / exit is unwinding (php bailed out)
            Some(Thrown::Exit(_)) => return,
            // the user handler's call is skipped while an exception is
            // pending (zend_call_function), and nothing is shown
            Some(_) if self.user_handler_takes(level, user_handler) => return,
            _ => {}
        }
        self.last_fatal_trace = None;
        // A diagnostic prelude code silenced with `@` is engine plumbing (php's
        // C implementation raises none): it only updates error_get_last().
        // (`silence_stack` records the stack depth at each `@`.)
        let prelude_silenced = self.silence > 0
            && self.silence_stack.last().is_some_and(|&(depth, _, _)| {
                depth
                    .checked_sub(1)
                    .and_then(|i| self.stack.get(i))
                    .is_some_and(|f| f.proto.is_internal())
            });
        // zend_error: these may not be handled in user space.
        let unsafe_level = level
            & (builtins::E_ERROR
                | builtins::E_PARSE
                | builtins::E_CORE_ERROR
                | builtins::E_CORE_WARNING
                | builtins::E_COMPILE_ERROR
                | builtins::E_COMPILE_WARNING)
            != 0;
        let handler = match self.error_handlers.last() {
            _ if prelude_silenced || unsafe_level || !user_handler => None,
            Some((h, mask)) if !matches!(h, Value::Null | Value::Bool(false)) => {
                (mask & level != 0).then(|| h.clone())
            }
            _ => None,
        };
        if let Some(h) = handler {
            let args = vec![
                Value::Int(level),
                Value::str(msg),
                Value::str(file.clone()),
                Value::Int(line),
            ];
            // php's EG(user_error_handler) swap: while the handler runs there
            // is none (`false` marks php's UNDEF); it comes back afterwards
            // unless the handler left another one installed (a null one is
            // none: UNDEF too).
            let idx = self.error_handlers.len() - 1;
            self.error_handlers[idx].0 = Value::Bool(false);
            let mask = self.error_handlers[idx].1;
            // The diagnostic may come from the middle of an lvalue write:
            // the handler's own writes must not disturb that cursor.
            let r = self.with_saved_cursor(|vm| vm.call_callable_value(&h, args));
            match self.error_handlers.last_mut() {
                Some(e) if matches!(e.0, Value::Null | Value::Bool(false)) => *e = (h, mask),
                Some(_) => {}
                None => self.error_handlers.push((h, mask)),
            }
            match r {
                Ok(Value::Bool(false)) => {} // fall through to php_error_cb
                Ok(_) => return,
                Err(t) => {
                    self.pending_throw = Some(t);
                    return;
                }
            }
        }
        if builtins::soap::error_cb(self, level) == builtins::soap::ErrorCb::Ignore {
            return;
        }
        if builtins::soap::throw_fatal(self, level, msg) {
            self.pending_throw = Some(Thrown::Exit(255));
            return;
        }
        // php_error_cb: ignore_repeated_errors drops a message equal to the
        // last one (from the same place, unless ignore_repeated_source).
        let repeated = ini_flag(b"ignore_repeated_errors")
            && self.last_error.as_ref().is_some_and(|(_, m, f, l)| {
                m == msg && (ini_flag(b"ignore_repeated_source") || (*l == line && *f == file))
            });
        if !repeated {
            self.last_error = Some((level, msg.to_vec(), file.clone(), line));
        } else if level != builtins::E_USER_ERROR {
            return;
        }
        if level == builtins::E_USER_ERROR {
            // E_USER_ERROR is fatal: displayed with the backtrace, then the
            // request bails out (shutdown functions still run; exit 255).
            let trace = self.fatal_trace();
            self.display_error_trace(level, "Fatal error", msg, &file, line, &trace);
            self.mark_objects_destructed();
            self.pending_throw = Some(Thrown::Exit(255));
            return;
        }
        if self.quiet > 0 && level & SILENCE_KEEPS == 0 {
            return;
        }
        use builtins::*;
        let label = match level {
            E_ERROR | E_CORE_ERROR | E_COMPILE_ERROR | E_USER_ERROR => "Fatal error",
            E_WARNING | E_CORE_WARNING | E_COMPILE_WARNING | E_USER_WARNING => "Warning",
            E_NOTICE | E_USER_NOTICE => "Notice",
            E_DEPRECATED | E_USER_DEPRECATED => "Deprecated",
            E_RECOVERABLE_ERROR => "Recoverable fatal error",
            _ => "Unknown error",
        };
        self.display_error(level, label, msg, &file, line);
    }

    /// Source line of the instruction currently executing in frame `top`.
    pub(crate) fn current_line(&self, top: usize) -> u32 {
        frame_line(&self.stack[top])
    }

    /// Record a constant user code defined, with the file that did.
    pub(crate) fn note_user_const(&mut self, name: &[u8]) {
        let user = (0..self.stack.len())
            .rev()
            .find(|&i| !self.is_internal_frame(i));
        self.user_const_order.push(name.to_vec());
        self.user_const_files
            .push(user.map(|i| self.current_file(i)));
    }

    /// The source file name of frame `top` (for exception getFile()).
    pub(crate) fn current_file(&self, top: usize) -> Vec<u8> {
        self.stack[top].proto.debug.file.as_bytes().to_vec()
    }

    /// Stamp an unlocated refusal with the innermost user frame's file and
    /// line (engine-internal prelude frames have no source to point at).
    pub(crate) fn locate_unsupported(&self, t: Thrown) -> Thrown {
        if !matches!(t, Thrown::Unsupported { location: None, .. }) {
            return t;
        }
        match (0..self.stack.len())
            .rev()
            .find(|&i| !self.is_internal_frame(i))
        {
            Some(i) => t.with_location(
                || lossless(&self.current_file(i)).into_owned(),
                self.current_line(i),
            ),
            None => t,
        }
    }

    /// Frame `i` runs no user code: built-in (prelude) code, or the
    /// finished script's `{main}` that holds the globals while shutdown
    /// callbacks run (php has no frame there).
    pub(crate) fn is_internal_frame(&self, i: usize) -> bool {
        use rhp_bytecode::ProtoFlags as F;
        let flags = self.stack[i].proto.flags;
        flags.intersects(F::INTERNAL.union(F::SHUTDOWN_SCOPE))
    }

    /// Frame `i` is engine plumbing with no php counterpart: a prelude
    /// class's `__`-prefixed helper or property hook, or a magic method
    /// standing in for php's property, dimension or `get_method` handlers. Traces leave it
    /// out (see [`Self::dispatched_method`]).
    fn is_plumbing_frame(&self, i: usize) -> bool {
        let f = &self.stack[i];
        f.include_kind().is_none()
            && f.proto.is_internal()
            && (is_engine_helper_name(f.proto.name.as_bytes())
                // A prelude property hook (`$p::get`), php's read/write
                // handler.
                || f.proto.name.as_bytes().starts_with(b"$")
                || f.defining_class.is_some_and(|c| {
                    is_handler_accessor(self.class(c).name.as_bytes(), f.proto.name.as_bytes())
                })
                || self.is_iterator_func_frame(i))
    }

    /// Frame `i` is a prelude method that `foreach`, or an iterator of the
    /// prelude, runs in place of an iterator func
    /// (`ObjectHandlers::frameless_foreach`).
    fn is_iterator_func_frame(&self, i: usize) -> bool {
        use rhp_bytecode::Instr;
        let has_handlers = |c: ClassId| self.class(c).handlers.is_some();
        if i == 0 || !self.stack[i].defining_class.is_some_and(has_handlers) {
            return false;
        }
        let Some(this) = self.current_this(i) else {
            return false;
        };
        if !self.handlers_of(&this).is_some_and(|t| t.frameless_foreach) {
            return false;
        }
        let name = self.stack[i].proto.name.as_bytes();
        let f = &self.stack[i - 1];
        let at = f.pc().checked_sub(1).and_then(|pc| f.proto.code.get(pc));
        (self.is_internal_frame(i - 1)
            && matches!(name, b"rewind" | b"valid" | b"key" | b"current" | b"next")
            || matches!(at, Some(Instr::FeReset { .. } | Instr::FeFetch { .. })))
            && self.native_get_iterator(&this).is_some()
    }

    /// For a stand-in `__call`/`__callStatic` frame (XMLReader's `open` and
    /// `XML`, static methods that php's `get_method` also runs on an
    /// instance): the stub method it runs and that call's arguments, as a
    /// trace shows them. None when the name is no such method: php fails
    /// before any call.
    fn dispatched_method(&self, i: usize) -> Option<(&'static str, PhpArray)> {
        let f = &self.stack[i];
        // A get_method helper (PDO's driver methods) shows as the method
        // it stands for, with its arguments.
        if let Some(t) = f.defining_class.and_then(|c| self.class(c).handlers) {
            let pn = f.proto.name.as_bytes();
            if let Some((n, _)) = t
                .get_method
                .iter()
                .find(|(_, h)| h.as_bytes().eq_ignore_ascii_case(pn))
            {
                let mut shown = PhpArray::new();
                for v in self.frame_args(i).values() {
                    shown.push(deref(v));
                }
                return Some((n, shown));
            }
        }
        let lc = f.proto.name.as_bytes().to_ascii_lowercase();
        if lc != b"__call" && lc != b"__callstatic" {
            return None;
        }
        let class = self.class(f.defining_class?).name.clone();
        let args = self.frame_args(i);
        let mut it = args.values();
        let Some(Value::Str(name)) = it.next() else {
            return None;
        };
        let m = rhp_bytecode::signatures::method(class.as_bytes(), name.as_bytes())?;
        let mut shown = PhpArray::new();
        if let Some(Value::Array(a)) = it.next() {
            for v in a.values() {
                shown.push(deref(v));
            }
        }
        Some((m.name, shown))
    }

    /// A builtin called from frame `i` is still running (so a frame above `i`
    /// was invoked by it, i.e. from `[internal function]`).
    pub(crate) fn native_active_from(&self, i: usize) -> bool {
        self.native_calls
            .iter()
            .any(|n| n.caller == i && n.hook.is_none())
    }

    /// zend_fetch_debug_backtrace lists a frameless call from its operands,
    /// and only if none of them is an undefined variable.
    fn unlisted_icall(&self, n: &crate::calls::NativeCall) -> bool {
        n.frameless_icall && (0..n.args.len()).any(|i| self.undefined_operand(n.caller, i))
    }

    /// Whether argument `idx` of the call frame `at` is making is a variable
    /// that is not set: the register it was copied from says so.
    pub(crate) fn undefined_operand(&self, at: usize, idx: usize) -> bool {
        use rhp_bytecode::Instr;
        let f = &self.stack[at];
        let code = &f.proto.code[..f.pc()];
        let Some((&Instr::Call { base, argc, .. }, before)) = code.split_last() else {
            return false;
        };
        // (Each argument has one such instruction, in order.)
        let from = before.len().saturating_sub(argc as usize);
        before[from..].iter().any(|i| match *i {
            Instr::Mov { dst, src } => {
                dst as usize == base as usize + idx
                    && src < f.proto.num_cvs
                    && match &f.regs[src as usize] {
                        // (A global variable's cell.)
                        Value::Ref(rc) => rc.borrow().is_undef(),
                        v => v.is_undef(),
                    }
            }
            _ => false,
        })
    }

    /// Whether a trace gives a call made while the builtins `calls` run (the
    /// innermost last, all of one frame) that frame's file and line:
    /// zend_fetch_debug_backtrace looks through a trampoline
    /// (`Closure::__invoke`), not through another internal function.
    fn traced_through(&self, calls: usize, caller: usize) -> bool {
        self.native_calls[..calls]
            .iter()
            .rev()
            .take_while(|n| n.caller >= caller)
            .all(|n| {
                n.caller != caller
                    || n.hook.is_some()
                    || n.is_closure_invoke()
                    || self.unlisted_icall(n)
            })
    }

    /// Frame `i` runs a constant-expression thunk (a class constant,
    /// property default or attribute argument): php evaluates those without
    /// a frame of its own.
    pub(crate) fn is_const_expr_frame(&self, i: usize) -> bool {
        self.stack[i]
            .proto
            .flags
            .contains(rhp_bytecode::ProtoFlags::CONST_EXPR)
    }

    /// EG(filename_override)/EG(lineno_override) while a constant expression
    /// is evaluated (zend_ast_evaluate_ex): the innermost thunk's file and
    /// current line (a plain constant name sets none), a parameter's default
    /// value in a function with a class scope included. The file is that of
    /// the scope (`scope->info.user.filename`), also for a trait's code.
    pub(crate) fn const_expr_site(&self) -> Option<(Vec<u8>, u32)> {
        use rhp_bytecode::ProtoFlags as F;
        let i = (0..self.stack.len()).rev().find(|&i| {
            let flags = self.stack[i].proto.flags;
            if flags.contains(F::CONST_EXPR) {
                return !flags.contains(F::CONST_EXPR_PLAIN);
            }
            self.stack[i].defining_class.is_some()
                && param_default_code(&self.stack[i]).is_some_and(|d| !d.plain)
        })?;
        if self.autoload_depths.last().is_some_and(|&d| d > i) {
            return None;
        }
        let f = &self.stack[i];
        let file = match f.defining_class {
            Some(c) => {
                let file = &self.classes[c as usize].decl_file;
                match file.as_bytes() {
                    b"" => self.current_file(i),
                    file => file.to_vec(),
                }
            }
            _ => self.current_file(i),
        };
        Some((file, node_line(f)))
    }

    /// Where php's `zend_get_executed_filename/lineno` point: the innermost
    /// user-code frame's current file and line.
    pub(crate) fn throw_site(&self) -> (Vec<u8>, u32) {
        if let Some(site) = self.const_expr_site() {
            return site;
        }
        // zend_get_executed_filename: "[no active file]" with no user frame.
        match (0..self.stack.len())
            .rev()
            .find(|&i| !self.is_internal_frame(i) && !self.is_const_expr_frame(i))
        {
            Some(i) => (self.current_file(i), self.current_line(i)),
            None => match self.fiber_resumer_site() {
                Some((file, line, false)) => (file, line),
                _ => (b"[no active file]".to_vec(), 0),
            },
        }
    }

    /// The call site of a frame about to be pushed by the current top frame,
    /// when that caller is user code (php appends ", called in %s on line %d"
    /// / "passed in %s on line %d" only then).
    pub(crate) fn user_call_site(&self) -> Option<(Vec<u8>, u32)> {
        let top = self.stack.len().checked_sub(1)?;
        // (A frameless call has no frame of its own.)
        let native = |n: &crate::calls::NativeCall| {
            n.caller == top && n.hook.is_none() && !n.frameless_icall
        };
        if self.is_internal_frame(top) || self.native_calls.iter().any(native) {
            return None;
        }
        Some((self.current_file(top), self.current_line(top)))
    }

    /// php's display name for a function in messages: `Class::fn` when scoped.
    pub(crate) fn func_display_name(
        &self,
        proto: &FunctionProto,
        scope: Option<ClassId>,
    ) -> String {
        let f = lossless(match scope {
            Some(c) => self.public_method_name(c, proto.name.as_bytes()),
            None => proto.name.as_bytes(),
        });
        match scope {
            Some(c) => format!("{}::{}", lossless(self.class(c).name.as_bytes()), f),
            None => f.into_owned(),
        }
    }

    /// The name php knows a method of `cls` by: a hidden method that stands
    /// for another through the `get_method` handler has that one's.
    pub(crate) fn public_method_name<'a>(&self, cls: ClassId, name: &'a [u8]) -> &'a [u8] {
        if !name.starts_with(b"__") || !self.is_internal_class(cls) {
            return name;
        }
        let table = self.class(cls).handlers.map_or(&[][..], |t| t.get_method);
        table
            .iter()
            .find(|(_, helper)| helper.as_bytes() == name)
            .map_or(name, |(public, _)| public.as_bytes())
    }

    /// The trace `args` of frame `i`: the passed arguments' current values.
    fn frame_args(&self, i: usize) -> PhpArray {
        self.frame_args_of(&self.stack[i])
    }

    /// The arguments frame `f` was called with, as a trace shows them.
    pub(crate) fn frame_args_of(&self, f: &Frame) -> PhpArray {
        if f.argc == 0
            && f.extra_args().is_empty()
            && !f.proto.params.last().is_some_and(|p| p.variadic)
        {
            // (ZVAL_EMPTY_ARRAY.)
            return self.trace_names.no_args.clone();
        }
        let mut args = PhpArray::new();
        let shown = |k: usize, v: Value| {
            if crate::attributes::param_is_sensitive(&f.proto, k) {
                self.sensitive_value(v)
            } else {
                v
            }
        };
        for (k, p) in f.proto.params.iter().enumerate() {
            if p.variadic {
                if let Some(a) = f.collected(p.cv) {
                    for (key, v) in a.iter() {
                        match key {
                            ArrayKey::Int(_) => args.push(shown(k, deref(v))),
                            ArrayKey::Str(_) => {
                                args.insert(key.clone(), shown(k, deref(v)));
                            }
                        }
                    }
                }
                break;
            }
            if k >= f.argc as usize {
                // Too few, but unknown names were collected.
                let last = f.proto.params.last().filter(|p| p.variadic);
                if let Some(a) = last.and_then(|p| f.collected(p.cv)) {
                    let k = f.proto.params.len() - 1;
                    for (key, v) in a.iter() {
                        if matches!(key, ArrayKey::Str(_)) {
                            args.insert(key.clone(), shown(k, deref(v)));
                        }
                    }
                }
                break;
            }
            let v = f.as_passed(k).unwrap_or(&f.regs[p.cv as usize]);
            args.push(shown(k, deref(v)));
        }
        for v in f.extra_args() {
            args.push(deref(v));
        }
        args
    }

    /// php's `zend_fetch_debug_backtrace` as stored in a Throwable's `trace`:
    /// innermost first; each user frame paired with its call site (absent for a
    /// call made by a builtin: `[internal function]`), each running builtin as
    /// its own frame, `include`/`require`/`eval` as pseudo-frames.
    fn build_trace(&mut self) -> PhpArray {
        self.build_trace_ex(false, builtins::zend::exceptions::ignore_args())
    }

    /// [`Vm::build_trace`] with debug_backtrace's options: `$trace['object']` for
    /// frames with a `$this`, and no `args`.
    pub(crate) fn build_trace_ex(&mut self, provide_object: bool, ignore_args: bool) -> PhpArray {
        self.build_trace_skip(provide_object, ignore_args, false, 0)
    }

    /// [`Vm::build_trace_ex`]; `skip_last` leaves out the innermost running
    /// builtin (debug_backtrace() itself, zend_fetch_debug_backtrace's
    /// `skip_last`). `limit`: the most frames, or 0.
    pub(crate) fn build_trace_skip(
        &mut self,
        provide_object: bool,
        ignore_args: bool,
        skip_last: bool,
        limit: usize,
    ) -> PhpArray {
        let mut free = Vec::new();
        let mut out = self.build_trace_part(
            provide_object,
            ignore_args,
            skip_last,
            true,
            limit,
            &mut free,
        );
        if limit != 0 && out.len() - free.len() == limit {
            return out;
        }
        if self.active_fiber.is_some() {
            self.fiber_trace_tail(&mut out, provide_object, ignore_args);
        }
        if limit == 0 {
            return out;
        }
        let mut cut = PhpArray::new();
        let mut counted = 0;
        for (i, v) in out.values().enumerate() {
            if counted == limit {
                break;
            }
            cut.push(v.clone());
            counted += usize::from(!free.contains(&i));
        }
        cut
    }

    /// `$limit` cut a trace off before stack frame `i`. A frameless call
    /// running there would have taken the file and line from the frame it
    /// called (php moves them when it adds the call's own frame).
    fn keep_call_site(&self, out: &mut PhpArray, i: usize) {
        let call = self.native_calls.iter().rev().find(|n| n.caller == i);
        if !call.is_some_and(|n| n.frameless_icall) {
            return;
        }
        let file = ArrayKey::Str("file".into());
        let Some((at, Value::Array(last))) = out.iter().next_back() else {
            return;
        };
        if last.get(&file).is_some() {
            return;
        }
        let mut e = PhpArray::new();
        e.insert(file, Value::Str(self.stack[i].proto.debug.file.clone()));
        let line = self.current_line(i) as i64;
        e.insert(ArrayKey::Str("line".into()), Value::Int(line));
        for (k, v) in last.iter() {
            e.insert(k, v.clone());
        }
        out.insert(at, Value::Array(e));
    }

    /// The include or eval that frame `i` is at.
    fn including(&self, i: usize) -> Option<&'static str> {
        let f = &self.stack[i];
        match f.pc().checked_sub(1).and_then(|pc| f.proto.code.get(pc))? {
            rhp_bytecode::Instr::Include { kind, .. } => Some(kind.name()),
            rhp_bytecode::Instr::Eval { .. } => Some("eval"),
            _ => None,
        }
    }

    /// The trace frames of the running stack; `innermost`: it is the
    /// running context's (not a fiber resumer's below it). `free` gets the
    /// positions of the frameless calls, which `limit` (0: none) does not
    /// count.
    pub(crate) fn build_trace_part(
        &self,
        provide_object: bool,
        ignore_args: bool,
        skip_last: bool,
        innermost: bool,
        limit: usize,
        free: &mut Vec<usize>,
    ) -> PhpArray {
        let mut skip_native = skip_last;
        // Keys, type and file names are shared rather than allocated for each
        // frame: a trace is built at every Throwable creation.
        let k = &self.trace_names;
        let frame = || PhpArray::with_capacity_mixed(8);
        let file_of = |i: usize| Value::Str(self.stack[i].proto.debug.file.clone());
        let full = |out: &PhpArray, free: &[usize]| limit != 0 && out.len() - free.len() >= limit;
        let mut out = PhpArray::new();
        // zend_fetch_debug_backtrace under a filename override: the real
        // execution point, when it differs, as a `[constant expression]`
        // frame.
        if let Some((ofile, oline)) = self.const_expr_site().filter(|_| innermost) {
            // (None when an internal function evaluates it.)
            let user = (0..self.stack.len())
                .rev()
                .find(|&i| !self.is_const_expr_frame(i))
                .filter(|&i| !self.is_internal_frame(i));
            if let Some(i) = user {
                let (file, line) = (self.current_file(i), self.current_line(i));
                if file != ofile || line != oline {
                    let mut e = frame();
                    e.insert_new(k.file.clone(), Value::str(file));
                    e.insert_new(k.line.clone(), Value::Int(line as i64));
                    e.insert_new(k.function.clone(), Value::str("[constant expression]"));
                    out.push(Value::Array(e));
                }
            }
        }
        // php's `include_filename`: the call-site file of the last frame
        // added, the argument an include frame shows.
        let mut include_file: Option<Value> = None;
        for i in (0..self.stack.len()).rev() {
            if full(&out, free) {
                self.keep_call_site(&mut out, i);
                return out;
            }
            // A builtin the engine called with no frame running (a shutdown
            // function) shows as `[internal function]`.
            let no_frame = self.stack[i]
                .proto
                .flags
                .contains(rhp_bytecode::ProtoFlags::SHUTDOWN_SCOPE);
            // The prelude's own calls are php's C code, except for a
            // callback it runs, a builtin or a closure's `__invoke()`.
            let internal = self.is_internal_frame(i) && !no_frame;
            {
                for (at, n) in self.native_calls.iter().enumerate().rev() {
                    if n.caller != i || internal && !n.is_callback() || self.unlisted_icall(n) {
                        continue;
                    }
                    if std::mem::take(&mut skip_native) {
                        continue;
                    }
                    let mut e = frame();
                    let name = match &n.hook {
                        Some(hook) => Value::Str(hook.clone()),
                        None => Value::str(n.name),
                    };
                    // (php puts a frameless call's name before its place.)
                    if n.frameless_icall {
                        e.insert_new(k.function.clone(), name.clone());
                    }
                    if no_frame || internal || !self.traced_through(at, i) {
                        include_file = None;
                    } else {
                        include_file = Some(file_of(i));
                        e.insert_new(k.file.clone(), file_of(i));
                        e.insert_new(k.line.clone(), Value::Int(self.current_line(i) as i64));
                    }
                    if !n.frameless_icall {
                        e.insert_new(k.function.clone(), name);
                    }
                    if let Some((class, this)) = &n.method_of {
                        let class = rhp_values::text::bytes(class);
                        e.insert_new(k.class.clone(), Value::str(&*class));
                        let on_object = !matches!(this, Value::Null);
                        if provide_object && on_object {
                            e.insert_new(k.object.clone(), this.clone());
                        }
                        let ty = if on_object { &k.arrow } else { &k.colons };
                        e.insert_new(k.r#type.clone(), Value::Str(ty.clone()));
                    }
                    if !ignore_args {
                        let mut a = PhpArray::new();
                        // SAFETY: see `NativeCall::args` — every entry
                        // still in `native_calls` points at a live slice.
                        let call_args = unsafe { &*n.args };
                        let sig = rhp_bytecode::signatures::function(n.name.as_bytes());
                        for (j, v) in call_args.iter().enumerate() {
                            use rhp_bytecode::signatures::Signature;
                            if sig.and_then(|s| s.param(j)).is_some_and(|p| p.sensitive()) {
                                a.push(self.sensitive_value(deref(v)));
                            } else {
                                a.push(self.traced_arg(n, j, v));
                            }
                        }
                        // SAFETY: as for `args`.
                        for (name, v) in unsafe { &*n.named } {
                            a.insert(ArrayKey::Str(name.clone()), deref(v));
                        }
                        e.insert_new(k.args.clone(), Value::Array(a));
                    }
                    if n.frameless_icall {
                        free.push(out.len());
                    }
                    out.push(Value::Array(e));
                    if full(&out, free) {
                        return out;
                    }
                }
            }
            skip_native = false;
            if i == 0 {
                break;
            }
            let f = &self.stack[i];
            if self.is_const_expr_frame(i)
                || f.proto.flags.contains(rhp_bytecode::ProtoFlags::CALL_SITE)
            {
                continue;
            }
            let shown_as = if self.is_plumbing_frame(i) {
                match self.dispatched_method(i) {
                    Some(m) => Some(m),
                    None => continue,
                }
            } else {
                None
            };
            // The call site is the nearest frame below that a trace shows.
            let mut caller = i - 1;
            while caller > 0
                && (self.is_const_expr_frame(caller)
                    || self.is_plumbing_frame(caller) && self.dispatched_method(caller).is_none())
            {
                caller -= 1;
            }
            // a file run by an internal function (Phar::webPhar(),
            // spl_autoload()) has no frame of its own
            if f.include_kind().is_some() && self.stack[i - 1].proto.is_internal() {
                include_file = None;
                continue;
            }
            // (Nearly every frame.)
            if f.include_kind().is_none()
                && shown_as.is_none()
                && !ignore_args
                && self.gen_resumes.is_empty()
                && !self.is_internal_frame(caller)
                && self.including(caller).is_none()
                && self.traced_through(self.native_calls.len(), caller)
            {
                let file = file_of(caller);
                include_file = Some(file.clone());
                let line = Value::Int(self.current_line(caller) as i64);
                let function = Value::Str(f.proto.name.clone());
                let args = Value::Array(self.frame_args(i));
                out.push(Value::Array(match f.defining_class {
                    Some(c) => {
                        let class = Value::Str(self.class(c).name.clone());
                        let this = self.current_this(i);
                        let ty = if this.is_some() { &k.arrow } else { &k.colons };
                        let ty = Value::Str(ty.clone());
                        match this.filter(|_| provide_object) {
                            Some(o) => k.on_object.with_values([
                                file,
                                line,
                                function,
                                class,
                                Value::Object(o),
                                ty,
                                args,
                            ]),
                            None => k
                                .method
                                .with_values([file, line, function, class, ty, args]),
                        }
                    }
                    None => k.call.with_values([file, line, function, args]),
                }));
                continue;
            }
            let mut e = frame();
            if !self.is_internal_frame(caller)
                && self.traced_through(self.native_calls.len(), caller)
            {
                e.insert_new(k.file.clone(), file_of(caller));
                e.insert_new(k.line.clone(), Value::Int(self.current_line(caller) as i64));
            }
            if let Some(kind) = f.include_kind() {
                if kind != "eval" {
                    if let Some(file) = &include_file {
                        let mut a = PhpArray::new();
                        a.push(file.clone());
                        e.insert_new(k.args.clone(), Value::Array(a));
                    }
                }
                e.insert_new(k.function.clone(), Value::str(kind));
            } else if let Some((name, args)) = shown_as {
                let c = f.defining_class.expect("a method frame");
                e.insert_new(k.function.clone(), Value::str(name));
                e.insert_new(k.class.clone(), Value::Str(self.class(c).name.clone()));
                let this = self.current_this(i);
                let ty = if this.is_some() { &k.arrow } else { &k.colons };
                if let (true, Some(o)) = (provide_object, this) {
                    e.insert_new(k.object.clone(), Value::Object(o));
                }
                e.insert_new(k.r#type.clone(), Value::Str(ty.clone()));
                if !ignore_args {
                    e.insert_new(k.args.clone(), Value::Array(args));
                }
            } else {
                e.insert_new(k.function.clone(), Value::Str(f.proto.name.clone()));
                if let Some(c) = f.defining_class {
                    e.insert_new(k.class.clone(), Value::Str(self.class(c).name.clone()));
                    let this = self.current_this(i);
                    let ty = if this.is_some() { &k.arrow } else { &k.colons };
                    if let (true, Some(o)) = (provide_object, this) {
                        e.insert_new(k.object.clone(), Value::Object(o));
                    }
                    e.insert_new(k.r#type.clone(), Value::Str(ty.clone()));
                }
                if !ignore_args {
                    e.insert_new(k.args.clone(), Value::Array(self.frame_args(i)));
                }
            }
            // A generator run through the `yield from` chain of a leaf
            // generator: the delegating generators follow, each called from
            // the next one's `yield from` (zend_generator_check_placeholder_frame).
            let chain = match self.gen_resumes.iter().rev().find(|r| r.0 == i) {
                Some(&(_, root, orig)) if root != orig => self.gen_chain(root, orig),
                _ => Vec::new(),
            };
            if !chain.is_empty() {
                let site = (
                    e.get(&ArrayKey::Str(k.file.clone())).cloned(),
                    e.get(&ArrayKey::Str(k.line.clone())).cloned(),
                );
                let at = |e: &mut PhpArray, f: &Frame| {
                    let file = Value::Str(f.proto.debug.file.clone());
                    e.insert(ArrayKey::Str(k.file.clone()), file);
                    let line = Value::Int(frame_line(f) as i64);
                    e.insert(ArrayKey::Str(k.line.clone()), line);
                };
                at(&mut e, &chain[0]);
                out.push(Value::Array(e));
                for (n, g) in chain.iter().enumerate() {
                    let mut e = frame();
                    match chain.get(n + 1) {
                        Some(next) => at(&mut e, next),
                        None => {
                            if let (Some(file), Some(line)) = site.clone() {
                                e.insert_new(k.file.clone(), file);
                                e.insert_new(k.line.clone(), line);
                            }
                        }
                    }
                    e.insert_new(k.function.clone(), Value::Str(g.proto.name.clone()));
                    if let Some(c) = g.defining_class {
                        e.insert_new(k.class.clone(), Value::Str(self.class(c).name.clone()));
                        let this =
                            g.proto
                                .this_cv
                                .and_then(|cv| match deref(&g.regs[cv as usize]) {
                                    Value::Object(h) => Some(h),
                                    _ => None,
                                });
                        let ty = if this.is_some() { &k.arrow } else { &k.colons };
                        if let (true, Some(o)) = (provide_object, this) {
                            e.insert_new(k.object.clone(), Value::Object(o));
                        }
                        e.insert_new(k.r#type.clone(), Value::Str(ty.clone()));
                    }
                    if !ignore_args {
                        e.insert_new(k.args.clone(), Value::Array(self.frame_args_of(g)));
                    }
                    out.push(Value::Array(e));
                }
                include_file = site.0;
                continue;
            }
            let file = e.get(&ArrayKey::Str(k.file.clone())).cloned();
            out.push(Value::Array(e));
            // A frame the engine called (an error handler, an autoloader)
            // while its caller runs an include or eval that has not started a
            // frame yet: php adds the include as a frame of its own.
            if f.include_kind().is_none() && !self.is_internal_frame(caller) {
                if let Some(kind) = self.including(caller) {
                    let mut e = frame();
                    e.insert_new(k.file.clone(), file_of(caller));
                    e.insert_new(k.line.clone(), Value::Int(self.current_line(caller) as i64));
                    if let Some(file) = include_file.as_ref().filter(|_| kind != "eval") {
                        let mut a = PhpArray::new();
                        a.push(file.clone());
                        e.insert_new(k.args.clone(), Value::Array(a));
                    }
                    e.insert_new(k.function.clone(), Value::str(kind));
                    out.push(Value::Array(e));
                }
            }
            include_file = file;
        }
        out
    }

    /// ext/sodium keeps argument values out of traces: a `SodiumException`'s
    /// (its create_object handler) and a parameter error's from a sodium
    /// function (sodium_remove_param_values_from_backtrace after zpp). The
    /// builtins raise nothing else, so any Throwable created while one is
    /// the innermost call counts.
    fn sodium_hides_args(&self, obj: &ObjectHandle) -> bool {
        if self
            .native_calls
            .last()
            .is_some_and(|n| n.name.starts_with("sodium_") && n.caller + 1 == self.stack.len())
        {
            return true;
        }
        let class = obj.borrow().class;
        self.class(class).ancestors.iter().any(|&c| {
            self.class(c)
                .name
                .as_bytes()
                .eq_ignore_ascii_case(b"SodiumException")
        })
    }

    /// sodium_remove_param_values_from_backtrace on an exception already
    /// thrown.
    pub(crate) fn hide_thrown_trace_args(&mut self, obj: &ObjectHandle) {
        let kt = self.declared_prop_key(obj, b"trace");
        let mut b = obj.borrow_mut();
        if let Some(Value::Array(trace)) = b.props_mut().get_mut(&kt) {
            hide_trace_args(trace);
        }
    }

    /// Stamp a freshly created Throwable with php's creation-site `file`,
    /// `line` and `trace` (zend_default_exception_new).
    pub(crate) fn init_throwable(&mut self, obj: &ObjectHandle) {
        let (file, line) = self.throw_site();
        let mut trace = self.build_trace();
        if self.sodium_hides_args(obj) {
            hide_trace_args(&mut trace);
        }
        let (kf, kl, kt) = (
            self.declared_prop_key(obj, b"file"),
            self.declared_prop_key(obj, b"line"),
            self.declared_prop_key(obj, b"trace"),
        );
        let mut b = obj.borrow_mut();
        b.props_mut().insert(kf, Value::str(file));
        b.props_mut().insert(kl, Value::Int(line as i64));
        b.props_mut().insert(kt, Value::Array(trace));
    }

    /// Turn an engine-raised `Thrown::Error` into a real Throwable object, created
    /// *now* (so its file/line/trace are the throw point). `at` overrides the
    /// file/line (argument errors are raised at the callee's parameter line).
    pub(crate) fn materialize(&mut self, thrown: Thrown, at: Option<(Vec<u8>, u32)>) -> Thrown {
        let Thrown::Error { class, message } = &thrown else {
            return thrown;
        };
        if crate::fibers::is_graceful_exit(&thrown) {
            return thrown;
        }
        let Ok(cls) = self.resolve_class_by_name(class.as_bytes()) else {
            return thrown;
        };
        let obj = self.new_object(cls);
        {
            let mut b = obj.borrow_mut();
            b.props_mut().insert(
                rhp_values::PhpStr::from("message"),
                Value::str(&*rhp_values::text::bytes(message)),
            );
            if let Some((file, line)) = at {
                b.props_mut()
                    .insert(rhp_values::PhpStr::from("file"), Value::str(file));
                b.props_mut()
                    .insert(rhp_values::PhpStr::from("line"), Value::Int(line as i64));
            }
        }
        Thrown::Object(obj)
    }

    /// Give an uncaught throwable to the user exception handler, if one is set
    /// (zend_user_exception_handler). `None`: handled; `Some(t)`: still
    /// uncaught (no handler, or the handler itself threw `t`).
    pub fn handle_uncaught(&mut self, thrown: Thrown) -> Option<Thrown> {
        if !thrown.is_catchable() {
            return Some(thrown);
        }
        let handler = match self.exception_handlers.last() {
            Some(h) if !matches!(h, Value::Null) => h.clone(),
            _ => return Some(thrown),
        };
        let thrown = self.materialize(thrown, None);
        let Thrown::Object(obj) = &thrown else {
            return Some(thrown);
        };
        let arg = Value::Object(obj.clone());
        // The handler runs on the shutdown scope: {main}'s frame stays alive
        // (its globals are still reachable via `global`, and its objects are
        // destructed only after the shutdown functions).
        self.enter_shutdown_scope();
        // zend_call_function's check, with no frame running: handlers that
        // each install the next one and throw end here.
        if rhp_values::stack::at_limit() {
            self.exception_handlers.push(Value::Null);
            return Some(self.stack_limit_fatal());
        }
        let before = self.exception_handlers.len();
        let r = self.call_and_release(&handler, vec![arg]);
        self.stack.truncate(1);
        match r {
            Ok(_) => None,
            // zend_throw_exception_internal with no frame running: a handler
            // the failed one installed gets the new throwable.
            Err(t) if self.exception_handlers.len() > before => self.handle_uncaught(t),
            Err(t) => {
                // The fatal error for it bails out before the handler is
                // put back: none is set from here on.
                self.exception_handlers.push(Value::Null);
                // (And before the first exception is let go of.)
                self._request_state.left.push(Value::Object(obj.clone()));
                Some(t)
            }
        }
    }

    /// Call `f` for the engine (an exception handler, an autoloader). What
    /// its frame let go of is destructed before the call is over, so an
    /// exception from such a destructor is one of the call.
    pub(crate) fn call_and_release(
        &mut self,
        f: &Value,
        args: Vec<Value>,
    ) -> Result<Value, Thrown> {
        let r = self.call_callable_value(f, args);
        if r.as_ref().is_err_and(|t| !t.is_catchable()) || !(self.releases.any || self.dtor_check) {
            return r;
        }
        match self.collect_due() {
            Ok(()) => r,
            Err(t) => Err(match r {
                Err(first) if t.is_catchable() => rhp_builtins::Host::chain_thrown(self, t, first),
                _ => t,
            }),
        }
    }

    /// zend_call_stack_size_error with no frame running: zend_throw_error
    /// has nowhere to throw the Error, so its text is the fatal error.
    fn stack_limit_fatal(&mut self) -> Thrown {
        let message = match builtins::zend::call_stack::size_error() {
            Thrown::Error { message, .. } => rhp_values::text::bytes(&message).into_owned(),
            _ => Vec::new(),
        };
        self.fatal_error_at(1, &message, b"Unknown".to_vec(), 0)
    }

    /// Write to the SAPI's error stream.
    pub(crate) fn write_stderr(&mut self, data: &[u8]) {
        self.sapi.sapi.write_stderr(data);
    }

    /// php_error_cb's log + display step for an error of type `ty` (an E_*
    /// bit): skipped when masked by error_reporting; logged to stderr as
    /// `PHP <label>:  …` under log_errors; displayed per display_errors
    /// (stdout through the output buffers, or stderr without the leading
    /// newline for "stderr").
    pub(crate) fn display_error(
        &mut self,
        ty: i64,
        label: &str,
        message: &[u8],
        file: &[u8],
        line: i64,
    ) {
        self.display_error_trace(ty, label, message, file, line, b"");
    }

    /// php_log_err_with_severity: the line `m` (with its newline) goes to
    /// `error_log` (a file or syslog), or to the SAPI's log without one.
    pub(crate) fn log_error(&mut self, ty: i64, m: &[u8]) {
        let target = match self.sapi.startup_log {
            Some(false) => Vec::new(),
            _ => self.ini_get(b"error_log").unwrap_or_default(),
        };
        if target == b"syslog" {
            let line = m.strip_suffix(b"\n").unwrap_or(m);
            builtins::php_syslog(builtins::syslog_error_priority(ty), line);
        } else if target.is_empty() {
            // error_log unset: the SAPI's log_message (the CLI's writes
            // to stderr).
            let line = m.strip_suffix(b"\n").unwrap_or(m).to_vec();
            builtins::Host::log_message(self, &line);
        } else {
            // Append "[d-M-Y H:i:s e] message" to the file, in UTC while
            // the request is not active.
            let date = if self.sapi.startup || self.sapi.inactive {
                "gmdate"
            } else {
                "date"
            };
            let stamp = self
                .invoke_builtin(date, vec![Value::str("d-M-Y H:i:s e")], false)
                .map(|v| conv::to_string_bytes(&v))
                .unwrap_or_default();
            let mut line = b"[".to_vec();
            line.extend_from_slice(&stamp);
            line.extend_from_slice(b"] ");
            line.extend_from_slice(m);
            let mode = builtins::main::ini::error_log_mode();
            if builtins::zend::virtual_cwd::append_file(&target, &line, mode).is_err() {
                self.write_stderr(m);
            }
        }
    }

    /// [`Vm::display_error`] with php 8.5's `fatal_error_backtraces` block
    /// (`Stack trace:\n#0 …`) after the location.
    pub(crate) fn display_error_trace(
        &mut self,
        ty: i64,
        label: &str,
        message: &[u8],
        file: &[u8],
        line: i64,
        trace: &[u8],
    ) {
        use builtins::soap::{self, ErrorCb};
        let soap = soap::error_cb(self, ty);
        if soap == ErrorCb::Default {
            return self.show_error(ty, label, message, (file, line), trace, true);
        }
        if soap == ErrorCb::Log {
            let fault = soap::fault_of_error(self, ty, message);
            if self.mem.oom_handled() {
                self.output_discard_all_unlocked();
            }
            self.show_error(ty, label, message, (file, line), trace, false);
            if let Some(fault) = fault {
                soap::send_fault(self, &fault);
            }
        }
    }

    /// php_error_cb's logging and display (the latter only with `display`).
    fn show_error(
        &mut self,
        ty: i64,
        label: &str,
        message: &[u8],
        (file, line): (&[u8], i64),
        trace: &[u8],
        display: bool,
    ) {
        use builtins::{E_COMPILE_ERROR, E_CORE_ERROR, E_ERROR, E_PARSE, E_RECOVERABLE_ERROR};
        let fatal = E_ERROR
            | E_PARSE
            | E_CORE_ERROR
            | E_COMPILE_ERROR
            | builtins::E_USER_ERROR
            | E_RECOVERABLE_ERROR;
        if ty & fatal != 0 && display {
            // php_error_cb's bailout: a 200 becomes a 500 when nothing shows.
            self.fatal_status();
        }
        if builtins::zend::builtin_functions::error_reporting_level() & ty == 0 {
            return;
        }
        let ini = |vm: &Self, n: &[u8]| vm.ini_get(n).unwrap_or_default();
        let log = self.sapi.diag_part != 2 && ini_bool(&ini(self, b"log_errors"));
        let mut mode = display_errors_mode(&ini(self, b"display_errors"));
        if self.sapi.diag_part == 1 || !display {
            mode = DisplayErrors::Off;
        }
        if matches!(mode, DisplayErrors::Stderr)
            && !matches!(
                builtins::main::sapi::sapi_name().as_str(),
                "cli" | "cgi" | "phpdbg"
            )
        {
            // Only the cli / cgi / phpdbg SAPIs honour display_errors=stderr.
            mode = DisplayErrors::Stdout;
        }
        let mut tail = b" in ".to_vec();
        tail.extend_from_slice(file);
        tail.extend_from_slice(format!(" on line {line}\n").as_bytes());
        if !trace.is_empty() {
            tail.extend_from_slice(b"Stack trace:\n");
            tail.extend_from_slice(trace);
            tail.push(b'\n');
        }
        if log {
            let mut m = format!("PHP {label}:  ").into_bytes();
            // php_escape_nul_for_log
            for &b in message {
                match b {
                    0 => m.extend_from_slice(b"\\0"),
                    b => m.push(b),
                }
            }
            m.extend_from_slice(&tail);
            self.log_error(ty, &m);
        }
        if !matches!(mode, DisplayErrors::Off) && ini_bool(&ini(self, b"xmlrpc_errors")) {
            let code = builtins::c_atol(&ini(self, b"xmlrpc_error_number"));
            let mut m = format!(
                "<?xml version=\"1.0\"?><methodResponse><fault><value><struct><member>\
                 <name>faultCode</name><value><int>{code}</int></value></member><member>\
                 <name>faultString</name><value><string>{label}:"
            )
            .into_bytes();
            m.extend_from_slice(message);
            // (without the newline that ends the other forms)
            m.extend_from_slice(&tail[..tail.len() - 1]);
            m.extend_from_slice(
                b"</string></value></member></struct></value></fault></methodResponse>",
            );
            self.write_out(&m);
            return;
        }
        let html = ini_bool(&ini(self, b"html_errors"));
        if html && !matches!(mode, DisplayErrors::Off) {
            // php_error_cb's html branch: E_ERROR / E_PARSE escape the
            // message and drop the trace; others show it as given (a
            // docref message was escaped when it was made, `docref_html`).
            let fatal = ty == builtins::E_ERROR || ty == builtins::E_PARSE;
            let mut m = ini(self, b"error_prepend_string");
            m.extend_from_slice(format!("<br />\n<b>{label}</b>:  ").as_bytes());
            if fatal {
                m.extend_from_slice(&builtins::main::sapi::escape_html(self, message));
            } else {
                m.extend_from_slice(message);
            }
            m.extend_from_slice(b" in <b>");
            m.extend_from_slice(file);
            m.extend_from_slice(format!("</b> on line <b>{line}</b><br />").as_bytes());
            if !fatal && !trace.is_empty() {
                m.extend_from_slice(b"\nStack trace:\n");
                m.extend_from_slice(trace);
            }
            m.push(b'\n');
            m.extend_from_slice(&ini(self, b"error_append_string"));
            self.write_out(&m);
            return;
        }
        match mode {
            DisplayErrors::Stderr => {
                let mut m = format!("{label}: ").into_bytes();
                m.extend_from_slice(message);
                m.extend_from_slice(&tail);
                self.write_stderr(&m);
            }
            DisplayErrors::Stdout => {
                let mut m = ini(self, b"error_prepend_string");
                m.extend_from_slice(format!("\n{label}: ").as_bytes());
                m.extend_from_slice(message);
                m.extend_from_slice(&tail);
                m.extend_from_slice(&ini(self, b"error_append_string"));
                self.write_out(&m);
            }
            DisplayErrors::Off => {}
        }
    }

    /// zend_exception_error(ex, E_ERROR) for an uncaught throwable: a
    /// ParseError reports as `Parse error: <message>`, anything else as
    /// `Fatal error: Uncaught <__toString()>\n  thrown`.
    /// php_error_cb for a fatal error: recorded for `error_get_last()` (even
    /// when not displayed), then logged / displayed.
    fn fatal_error(&mut self, ty: i64, label: &str, message: &[u8], file: &[u8], line: i64) {
        self.last_error = Some((ty, message.to_vec(), file.to_vec(), line));
        self.display_error(ty, label, message, file, line);
    }

    pub(crate) fn report_uncaught(&mut self, thrown: Thrown) {
        self.report_uncaught_as(thrown, 1, "Fatal error");
    }

    /// zend_exception_error(ex, severity): [`Vm::report_uncaught`] at
    /// level `ty` (assert.bail reports a callback's exception as a warning).
    /// The result is what `__toString()` threw while code is running: php
    /// leaves it pending.
    pub(crate) fn report_uncaught_as(
        &mut self,
        thrown: Thrown,
        ty: i64,
        label: &str,
    ) -> Option<Thrown> {
        self.last_fatal_trace = None;
        let thrown = self.materialize(thrown, None);
        let h = match thrown {
            Thrown::Object(h) => h,
            Thrown::Error { class, message } => {
                let (file, line) = self.throw_site();
                let msg = format!("Uncaught {class}: {message}");
                let msg = rhp_values::text::bytes(&msg);
                self.fatal_error(ty, label, &msg, &file, line as i64);
                return None;
            }
            _ => return None,
        };
        let cls = h.borrow().class;
        let prop = |n: &str| {
            h.borrow()
                .props()
                .get(&rhp_values::PhpStr::from(n))
                .map(deref)
                .unwrap_or(Value::Null)
        };
        // An emptied `file` makes php report the location as "Unknown".
        let location = || {
            let file = conv::to_string_bytes(&prop("file"));
            let file = if file.is_empty() {
                b"Unknown".to_vec()
            } else {
                file
            };
            (file, conv::to_int(&prop("line")))
        };
        let cname = self.class(cls).name.as_bytes().to_ascii_lowercase();
        if cname == b"parseerror" || cname == b"compileerror" {
            let (file, line) = location();
            let file = &file[..];
            let msg = conv::to_string_bytes(&prop("message"));
            let (ty, label) = if cname == b"parseerror" {
                (4, "Parse error")
            } else {
                (64, "Fatal error")
            };
            self.fatal_error(ty, label, &msg, file, line);
            return None;
        }
        // zend_exception_error: `__toString()` caches its result in the
        // private `string`, which is what the message shows. The call checks
        // the stack limit (zend_call_function). With no frame running its
        // Error can't be thrown (see `stack_limit_fatal`).
        let frameless = self.stack.is_empty() || self.no_code_running();
        let string = if frameless && builtins::zend::call_stack::overflowed() {
            self.stack_limit_fatal();
            return None;
        } else if !frameless && rhp_values::stack::at_limit() {
            Err(builtins::zend::call_stack::size_error())
        } else {
            self.call_to_string(&h)
        };
        let mut inner = None;
        match string {
            Ok(Value::Str(s)) => {
                let key = self.declared_prop_key(&h, b"string");
                h.borrow_mut().props_mut().insert(key, Value::Str(s));
            }
            Ok(_) => {
                let name = self.class(cls).name.clone();
                let mut m = lossless(name.as_bytes()).into_owned();
                m.push_str("::__toString() must return a string");
                self.raise_error(builtins::E_WARNING, &m);
            }
            // zend_throw_exception_internal with no frame running reports
            // the new throwable instead.
            Err(t) if t.is_catchable() && frameless => {
                return self.report_uncaught_as(t, ty, label);
            }
            Err(t) if t.is_catchable() => {
                let t = self.materialize(t, None);
                self.warn_thrown_by_to_string(&t, cls);
                inner = Some(t);
            }
            Err(_) => return None,
        }
        let key = self.declared_prop_key(&h, b"string");
        let s = h
            .borrow()
            .props()
            .get(&key)
            .map(|v| conv::to_string_bytes(&deref(v)))
            .unwrap_or_default();
        let mut msg = b"Uncaught ".to_vec();
        msg.extend_from_slice(&s);
        msg.extend_from_slice(b"\n  thrown");
        let (file, line) = location();
        self.fatal_error(ty, label, &msg, &file, line);
        inner
    }

    /// zend_exception_error's warning about `t`, thrown by the `__toString()`
    /// of the throwable of class `cls` it reports while code is running.
    fn warn_thrown_by_to_string(&mut self, t: &Thrown, cls: ClassId) {
        let Thrown::Object(inner) = t else {
            return;
        };
        let prop = |n: &str| {
            let b = inner.borrow();
            let v = b.props().get(&rhp_values::PhpStr::from(n)).map(deref);
            v.unwrap_or(Value::Null)
        };
        let mut file = conv::to_string_bytes(&prop("file"));
        if file.is_empty() {
            file = b"Unknown".to_vec();
        }
        let line = conv::to_int(&prop("line"));
        let thrown_class = inner.borrow().class;
        let msg = [
            b"Uncaught ",
            self.class(thrown_class).name.as_bytes(),
            b" in exception handling during call to ",
            self.class(cls).name.as_bytes(),
            b"::__toString()",
        ]
        .concat();
        // A user error handler does not see it, as the report itself.
        self.raise_error_at_ex(builtins::E_WARNING, &msg, file, line, false);
    }

    /// An exception that escaped to the top level: the user handler gets it
    /// first, else it is reported. `Ok(None)`: handled, carry on; `Ok(Some(c))`:
    /// execution ends with status `c` (255 after a fatal, or an `exit(c)`);
    /// `Err`: an engine refusal the SAPI reports itself.
    pub(crate) fn top_level_throw(&mut self, thrown: Thrown) -> Result<Option<i32>, Thrown> {
        match thrown {
            Thrown::Exit(c) => Ok(Some(c)),
            t if t.is_catchable() => match self.handle_uncaught(t) {
                None => self.reported_throwable_gone(None),
                Some(Thrown::Exit(c)) => Ok(Some(c)),
                Some(t) if t.is_catchable() => {
                    self.report_uncaught(t);
                    self.reported_throwable_gone(Some(255))
                }
                Some(t) => Err(t),
            },
            t => Err(t),
        }
    }

    /// The throwable that was handled or reported is let go of, with no
    /// frame running: what its destructor throws is a fatal error of its
    /// own (zend_throw_exception_internal), which bails out before the
    /// exception handler is put back. `status` is the result without one.
    fn reported_throwable_gone(&mut self, mut status: Option<i32>) -> Result<Option<i32>, Thrown> {
        loop {
            self.enter_shutdown_scope();
            let Err(t) = self.collect_released_now() else {
                return Ok(status);
            };
            self.enter_shutdown_scope();
            self.unclean_shutdown = true;
            self.exception_handlers.push(Value::Null);
            match t {
                Thrown::Exit(c) => status = Some(c),
                t if t.is_catchable() => {
                    self.report_uncaught(t);
                    status = Some(255);
                }
                t => return Err(t),
            }
        }
    }

    /// An exception was caught at frame depth `depth`: end every `@` region
    /// opened at or above it (php's live-range cleanup of ZEND_END_SILENCE).
    fn unsilence_frames(&mut self, depth: usize) {
        while let Some(&(d, _, _)) = self.silence_stack.last() {
            if d < depth {
                break;
            }
            self.end_silence();
        }
    }

    /// ZEND_BEGIN_SILENCE: error_reporting drops to the fatal types (php
    /// keeps the old value to put back).
    pub(crate) fn begin_silence(&mut self) {
        let saved = builtins::zend::builtin_functions::error_reporting_level();
        self.silence_stack
            .push((self.stack.len(), self.silence, saved));
        self.silence += 1;
        if saved & !SILENCE_KEEPS != 0 {
            self.set_error_reporting(saved & SILENCE_KEEPS);
        }
    }

    /// ZEND_END_SILENCE (also its live-range cleanup when an exception
    /// leaves the region): the old error_reporting comes back unless the
    /// code under `@` set one that shows more than fatal errors.
    pub(crate) fn end_silence(&mut self) {
        let Some((_, lvl, saved)) = self.silence_stack.pop() else {
            return;
        };
        self.silence = lvl;
        let cur = builtins::zend::builtin_functions::error_reporting_level();
        if cur & !SILENCE_KEEPS == 0 && saved & !SILENCE_KEEPS != 0 {
            self.set_error_reporting(saved);
        }
    }

    pub(crate) fn set_error_reporting(&mut self, v: i64) {
        builtins::main::ini::set_error_reporting_level(v);
    }

    /// Unwind a thrown exception through the exception table: find a matching
    /// catch (bind + jump) or finally (re-raise after) in the current frame,
    /// else pop and continue in the caller. Returns `Ok` when a handler is
    /// installed (re-enter `run_frames`), `Err` when it escapes the top frame.
    pub(crate) fn unwind(&mut self, thrown: Thrown, floor: usize) -> Result<UnwindResult, Thrown> {
        // An engine error becomes a real object here, before any frame is popped,
        // so its file/line/trace describe the throw point.
        let mut thrown = self.materialize(thrown, None);
        'unwind: loop {
            if self.stack.len() <= floor {
                return Ok(UnwindResult::Escaped(thrown)); // escaped the (sub)run
            }
            let top = self.stack.len() - 1;
            let proto = self.stack[top].proto.clone();
            // The throwing pc has already been advanced past the faulting instr.
            let throw_pc = (self.stack[top].pc() as u32).saturating_sub(1);
            self.drop_unfinished_new(top, throw_pc, &proto);
            // zend_dispatch_try_catch_finally_helper: the regions around the
            // throw point, innermost first (the table lists inner regions
            // before outer ones). A try that does not handle it passes it
            // on; a running finally block it leaves discards what that block
            // was finishing, and a pending exception becomes the innermost
            // `previous` of the new one (zend_exception_set_previous).
            let regions: Vec<rhp_bytecode::ExRegion> = proto
                .exception_table
                .iter()
                .filter(|r| {
                    (throw_pc >= r.start && throw_pc < r.end)
                        || r.finally
                            .is_some_and(|f| throw_pc >= f && throw_pc < r.finally_end)
                })
                .cloned()
                .collect();
            for region in regions {
                if !(throw_pc >= region.start && throw_pc < region.end) {
                    let fin = region.finally.unwrap_or(0);
                    if let Some(FinallyCont::Rethrow(prev)) = self.stack[top].take_pending(fin) {
                        if crate::fibers::is_graceful_exit(&thrown) {
                            drop(prev);
                        } else {
                            self.chain_previous(&thrown, prev);
                        }
                    }
                    continue;
                }
                // Destructed as they are freed, before the handler: the
                // try's temporaries, and a failed builtin's arguments.
                self.free_try_temps(top, region.temps);
                if !self.destructibles.is_empty() {
                    match self.collect_released() {
                        Ok(()) => {}
                        Err(e) if !e.is_catchable() => return Err(e),
                        Err(e) => {
                            let e = self.materialize(e, None);
                            self.chain_previous(&e, thrown);
                            thrown = e;
                        }
                    }
                }
                if let Some(cls) = self.thrown_class_id(&thrown) {
                    for arm in &region.catches {
                        if arm.classes.iter().any(|cn| self.class_matches(cls, cn)) {
                            let obj = self.thrown_to_object(&thrown)?;
                            // php assigns the catch variable like `$e = ...`:
                            // through a reference it holds (a global's cell).
                            // At the catch line: a typed reference may refuse it, and
                            // the old value's destructor runs there (ZEND_CATCH),
                            // outside the try.
                            if let Some(vr) = arm.var_reg {
                                self.stack[top].set_pc(arm.target as usize + 1);
                                if let Err(e) = self.cv_assign_as(top, vr, obj, true) {
                                    thrown = self.materialize(e, None);
                                    continue 'unwind;
                                }
                            } else {
                                self.stack[top].set_pc(arm.target as usize);
                            }
                            self.unsilence_frames(top + 1);
                            // The handler may let go of the exception and
                            // what its trace holds.
                            self.dtor_check |= self.release_pending();
                            return Ok(UnwindResult::Caught);
                        }
                    }
                }
                if let Some(fin) = region.finally {
                    self.push_pending(top, fin, FinallyCont::Rethrow(thrown));
                    self.stack[top].set_pc(fin as usize);
                    self.unsilence_frames(top + 1);
                    return Ok(UnwindResult::Caught);
                }
            }
            // cleanup_live_vars: the frame's temporaries go before it is
            // left, their destructors running at the throwing line.
            // (And what a call that failed on its arguments let go of.)
            let freed = self.free_try_temps(top, proto.num_cvs) | self.releases.any;
            if freed && !self.destructibles.is_empty() {
                match self.collect_released() {
                    Ok(()) => {}
                    Err(e) if !e.is_catchable() => return Err(e),
                    Err(e) => {
                        let e = self.materialize(e, None);
                        self.chain_previous(&e, thrown);
                        thrown = e;
                    }
                }
            }
            // (Its variables' destructors are no longer below its `@`.)
            self.unsilence_frames(top + 1);
            // A method that is C in php leaves through its call's interrupt
            // check.
            if proto.is_internal() && self.called_by_program(top) {
                thrown = self.signals_after_throw(thrown);
            }
            let popped = self.stack.pop();
            if let Some(f) = &popped {
                self.include_writeback(f);
            }
            let depth = self.stack.len();
            if !self.readonly_reinit.is_empty() {
                self.close_reinit(depth);
            }
            if let Some((_, ptr)) = self.ctor_frames.pop_if(|c| c.0 == depth) {
                // The constructor threw: its object will never be destructed.
                self.destructibles.retain(|d| Rc::as_ptr(d) as usize != ptr);
            }
            if self.stack.is_empty() && floor == 0 {
                // An uncaught exception left {main}: keep its globals.
                self.finished_main = popped;
                continue;
            }
            // zend_leave_helper: the frame's variables are freed before the
            // caller handles the exception, so its locals are destructed
            // ahead of the caller's catch / finally.
            if let Some(f) = popped {
                self.release_left_frame(f);
            }
            // A collection the frame's release made due runs there too
            // (php collects inside the release that fills the buffer), not
            // in the destructor of a variable freed before it.
            let due = self.mem.gc_is_due();
            if due {
                self.mem.gc_due(false);
            }
            let mut r = self.collect_released();
            if due {
                self.mem.gc_due(true);
            }
            if r.is_ok() && due {
                r = self.gc_auto();
            }
            if let Err(e) = r {
                if !e.is_catchable() {
                    // `exit` in such a destructor discards the exception.
                    return Err(e);
                }
                // A destructor threw: the new exception carries on, with the
                // unwinding one as its innermost previous — unless no php
                // frame is left below (a destructor or callback run from
                // shutdown): php frees a top call's variables after
                // restoring the NULL execute_data, so the new exception is
                // reported on its own and the unwinding one is dropped.
                let e = self.materialize(e, None);
                if !self.stack.is_empty() && !self.no_code_running() {
                    self.chain_previous(&e, thrown);
                }
                thrown = e;
            }
        }
    }

    /// What the instruction before `throw_pc` left of a `new` when frame
    /// `top` is unwound there.
    fn drop_unfinished_new(
        &mut self,
        top: usize,
        throw_pc: u32,
        proto: &rhp_bytecode::FunctionProto,
    ) {
        // The live range of NEW's result (ZEND_LIVE_NEW): an object whose
        // constructor, or a destructor run as that returned, threw is
        // released before the handler runs, and never destructed.
        if let Some(
            Instr::New { dst, .. }
            | Instr::NewV { dst, .. }
            | Instr::NewCall { dst, .. }
            | Instr::NewCallV { dst, .. },
        ) = proto.code.get(throw_pc as usize)
        {
            if let Value::Object(h) = self.reg_get(top, *dst) {
                self.ctor_failed(&h);
            }
            self.reg_set(top, *dst, Value::Null);
        }
        // Thrown while its arguments ran: the object is released
        // without its destructor (zend_cleanup_unfinished_calls).
        for &(start, end, dst) in &proto.new_ranges {
            if throw_pc > start && throw_pc < end {
                // zend_vm_stack_free_args first: the arguments evaluated
                // so far (the temporaries above the object) go before it.
                let n = self.stack[top].regs.len();
                for r in dst as usize + 1..n {
                    if !matches!(self.stack[top].regs[r], Value::Undef | Value::Null) {
                        self.reg_set(top, r as rhp_bytecode::Reg, Value::Null);
                    }
                }
                if let Value::Object(h) = self.reg_get(top, dst) {
                    self.destructibles.retain(|d| !Rc::ptr_eq(d, &h));
                }
                self.reg_set(top, dst, Value::Null);
            }
        }
    }

    /// php's unwind_exit: `exit` (`thrown`) leaves the frames above `floor`
    /// (all but {main}'s when `main`), innermost first. No catch or finally
    /// of theirs runs, but each frame's temporaries and variables are
    /// destructed as it goes, ahead of the shutdown functions. An exception
    /// from such a destructor takes the exit's place; a fatal error's
    /// bailout frees nothing.
    #[cold]
    #[inline(never)]
    pub(crate) fn unwind_exit(
        &mut self,
        thrown: Thrown,
        floor: usize,
        main: bool,
    ) -> Result<UnwindResult, Thrown> {
        let Thrown::Exit(mut code) = thrown else {
            return Err(thrown);
        };
        let keep = floor + main as usize;
        self.unsilence_frames(keep.max(1));
        while self.stack.len() > floor {
            let top = self.stack.len() - 1;
            // (A fatal error left no destructor to run.)
            if self.destructibles.is_empty() {
                self.forget_unmade(keep);
                self.stack.truncate(keep);
                break;
            }
            let proto = self.stack[top].proto.clone();
            let throw_pc = (self.stack[top].pc() as u32).saturating_sub(1);
            self.drop_unfinished_new(top, throw_pc, &proto);
            self.free_try_temps(top, proto.num_cvs);
            let mut left = self.collect_released();
            if top >= keep {
                match self.exit_goes_on(left, &mut code, floor) {
                    None => {}
                    Some(r) => return r,
                }
                let popped = self.stack.pop();
                if let Some(f) = &popped {
                    self.include_writeback(f);
                }
                if !self.readonly_reinit.is_empty() {
                    self.close_reinit(top);
                }
                if let Some((_, ptr)) = self.ctor_frames.pop_if(|c| c.0 == top) {
                    self.destructibles.retain(|d| Rc::as_ptr(d) as usize != ptr);
                }
                if let Some(f) = popped {
                    self.release_left_frame(f);
                }
                left = self.collect_released();
            }
            if let Some(r) = self.exit_goes_on(left, &mut code, floor) {
                return r;
            }
            if top < keep {
                break;
            }
        }
        Err(Thrown::Exit(code))
    }

    /// A destructor run by [`Self::unwind_exit`] ended with `r`: an `exit`
    /// of its own only changes the status, an exception unwinds instead.
    fn exit_goes_on(
        &mut self,
        r: Result<(), Thrown>,
        code: &mut i32,
        floor: usize,
    ) -> Option<Result<UnwindResult, Thrown>> {
        match r {
            Ok(()) => None,
            Err(Thrown::Exit(c)) => {
                *code = c;
                None
            }
            Err(e) if e.is_catchable() => {
                // (EG(exit_status) is set already.)
                self.sapi.exit_status = *code;
                Some(self.unwind(e, floor))
            }
            Err(e) => Some(Err(e)),
        }
    }

    /// The temporaries of an unwound try body (from `from` up), freed in
    /// order before its handler runs.
    pub(crate) fn free_try_temps(&mut self, top: usize, from: rhp_bytecode::Reg) -> bool {
        // The loops inside the try give up their iterators.
        let f = &mut self.stack[top];
        if let Some(r) = f.rare.get_mut() {
            for (pos, arr, by_ref, id) in r.fe_live.extract_if(.., |l| l.0 >= from) {
                crate::dispatch::release_fe_iter(&mut f.regs, pos, arr, by_ref, id);
            }
        }
        let n = self.stack[top].regs.len() as rhp_bytecode::Reg;
        let mut freed = false;
        let mut free = |vm: &mut Vm, r: rhp_bytecode::Reg| {
            if r < from || r >= n {
                return;
            }
            let v = &vm.stack[top].regs[r as usize];
            freed |= matches!(v, Value::Object(_) | Value::Array(_));
            if !matches!(v, Value::Undef | Value::Null) {
                vm.reg_set(top, r, Value::Null);
            }
        };
        // The operands of what failed, then the arguments of the calls that
        // were not made yet (cleanup_unfinished_calls), then the rest
        // (cleanup_live_vars).
        if self.release_pending() {
            let proto = self.stack[top].proto.clone();
            let at = (self.stack[top].pc() as rhp_bytecode::Pc).saturating_sub(1);
            let operands = match proto.code.get(at as usize) {
                Some(
                    Instr::Concat { a, b, .. }
                    | Instr::Add { a, b, .. }
                    | Instr::Sub { a, b, .. }
                    | Instr::Mul { a, b, .. }
                    | Instr::Div { a, b, .. }
                    | Instr::Mod { a, b, .. }
                    | Instr::Pow { a, b, .. }
                    | Instr::Cmp { a, b, .. },
                ) => [*a, *b],
                // (OP_DATA before the dimension.)
                Some(Instr::AssignLval { src, .. }) => [*src; 2],
                Some(Instr::ArrSet { key, val, .. }) => [*val, *key],
                Some(
                    Instr::DimFetch { arr, key, .. }
                    | Instr::DimFetchIs { arr, key, .. }
                    | Instr::DimFetchK { arr, key, .. }
                    | Instr::DimFetchIsK { arr, key, .. },
                ) => [*key, *arr],
                _ => [n; 2],
            };
            for r in operands {
                free(self, r);
            }
            // (A key that `op=` can't fetch by: its value comes after it.)
            let at_key = match proto.code.get(at as usize) {
                Some(Instr::FetchLvalRw { .. }) => (at as usize).wrapping_sub(1),
                _ => at as usize,
            };
            if let Some(Instr::LvalKey { key }) = proto.code.get(at_key) {
                for r in (*key..n).rev() {
                    free(self, r);
                }
            }
            for c in proto
                .arg_ranges
                .iter()
                .filter(|c| c.start <= at && at < c.end)
            {
                for r in c.from..c.to {
                    free(self, r);
                }
                free(self, c.callee);
            }
            // What it had made already (ZEND_HANDLE_EXCEPTION). The object of
            // a method's call goes in an instruction of its own.
            let made = match proto.code.get(at as usize) {
                Some(Instr::ClearTemps { .. }) => at.checked_sub(1),
                _ => Some(at),
            };
            if let Some(
                Instr::Call { dst, .. }
                | Instr::CallV { dst, .. }
                | Instr::CallDyn { dst, .. }
                | Instr::CallDynV { dst, .. }
                | Instr::CallMethod { dst, .. }
                | Instr::CallMethodV { dst, .. }
                | Instr::CallMethodDyn { dst, .. }
                | Instr::CallMethodDynV { dst, .. }
                | Instr::CallStatic { dst, .. }
                | Instr::CallStaticV { dst, .. }
                | Instr::CallStaticDyn { dst, .. }
                | Instr::CallStaticDynV { dst, .. }
                | Instr::CloneObj { dst, .. }
                | Instr::Add { dst, .. }
                | Instr::DimFetch { dst, .. }
                | Instr::DimFetchK { dst, .. },
            ) = made.and_then(|at| proto.code.get(at as usize))
            {
                free(self, *dst);
            }
        }
        for r in from..n {
            free(self, r);
        }
        freed
    }

    /// Record what the finally block starting at `fin` does when it ends.
    pub(crate) fn push_pending(&mut self, top: usize, fin: u32, cont: FinallyCont) {
        let rare = &mut self.stack[top].rare;
        rare.reuse(&mut self.spare_rare);
        let pend = &mut rare.make().pending;
        pend.retain(|(k, _)| *k != fin);
        pend.push((fin, cont));
    }

    /// zend_handle_loops_and_finally for a `return` (`target` None) or a
    /// jump to `target` at `pc`: walking out innermost first, each running
    /// finally block it leaves discards what it was finishing
    /// (ZEND_DISCARD_EXCEPTION) until a try whose finally must run first
    /// (ZEND_FAST_CALL), which is returned; the walk goes on when that block
    /// ends.
    pub(crate) fn leave_finallies(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        pc: u32,
        target: Option<u32>,
    ) -> Option<u32> {
        for r in &proto.exception_table {
            let Some(f) = r.finally else {
                continue;
            };
            let in_try = |p: u32| p >= r.start && p < r.end;
            let in_body = |p: u32| p >= f && p < r.finally_end;
            if in_try(pc) {
                if target.is_some_and(in_try) {
                    return None;
                }
                return Some(f);
            }
            if in_body(pc) {
                if target.is_some_and(in_body) {
                    return None;
                }
                self.stack[top].take_pending(f);
            }
        }
        None
    }

    /// Jump to `target`, first running the innermost enclosing finally that
    /// `target` is outside of (the jump resumes when that block ends).
    pub(crate) fn jump_through_finally(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        pc: u32,
        target: u32,
    ) {
        if let Some(f) = self.leave_finallies(top, proto, pc, Some(target)) {
            self.push_pending(top, f, FinallyCont::Jump(target));
            self.stack[top].set_pc(f as usize);
        } else {
            self.stack[top].set_pc(target as usize);
        }
    }

    /// zend_exception_set_previous: append `prev` at the end of `thrown`'s
    /// `previous` chain. It is dropped instead when it is `thrown` itself,
    /// or when its own chain reaches `thrown` or a link of `thrown`'s chain
    /// walked so far (no cycles).
    pub(crate) fn chain_previous(&self, thrown: &Thrown, prev: Thrown) {
        let (Thrown::Object(ex), Thrown::Object(add)) = (thrown, &prev) else {
            return;
        };
        if Rc::ptr_eq(ex, add) {
            return;
        }
        let previous_of = |o: &ObjectHandle| match o
            .borrow()
            .props()
            .get(&self.declared_prop_key(o, b"previous"))
            .map(deref)
        {
            Some(Value::Object(p)) => Some(p),
            _ => None,
        };
        let mut cur = ex.clone();
        loop {
            let mut anc = previous_of(add);
            while let Some(a) = anc {
                if Rc::ptr_eq(&a, &cur) {
                    return;
                }
                anc = previous_of(&a);
            }
            match previous_of(&cur) {
                None => {
                    let key = self.declared_prop_key(&cur, b"previous");
                    cur.borrow_mut()
                        .props_mut()
                        .insert(key, Value::Object(add.clone()));
                    return;
                }
                Some(p) if Rc::ptr_eq(&p, add) => return,
                Some(p) => cur = p,
            }
        }
    }

    fn thrown_class_id(&self, thrown: &Thrown) -> Option<ClassId> {
        match thrown {
            Thrown::Object(h) => Some(h.borrow().class),
            Thrown::Error { .. } if crate::fibers::is_graceful_exit(thrown) => None,
            Thrown::Error { class, .. } => self.resolve_class_by_name(class.as_bytes()).ok(),
            _ => None,
        }
    }

    fn class_matches(&self, cls: ClassId, catch_name: &rhp_values::PhpStr) -> bool {
        match self.resolve_class_by_str(catch_name) {
            Ok(target) => self.class(cls).ancestors.contains(&target),
            Err(_) => false,
        }
    }

    /// Materialize the thrown value as a `Throwable` object (instantiating the
    /// named class for an engine `Error`).
    fn thrown_to_object(&mut self, thrown: &Thrown) -> Result<Value, Thrown> {
        match thrown {
            Thrown::Object(h) => Ok(Value::Object(h.clone())),
            Thrown::Error { class, message } => {
                let cls = self.resolve_class_by_name(class.as_bytes())?;
                self.update_class_constants(cls)?;
                let obj = self.new_object(cls);
                obj.borrow_mut().props_mut().insert(
                    rhp_values::PhpStr::from("message"),
                    Value::str(&*rhp_values::text::bytes(message)),
                );
                Ok(Value::Object(obj))
            }
            _ => Err(thrown.clone()),
        }
    }

    /// php_verror's html_errors step: a `php_error_docref` message is
    /// escaped as it is made, so the user error handler and
    /// `error_get_last()` see it escaped too.
    pub(crate) fn docref_html<'a>(&mut self, msg: &'a [u8]) -> std::borrow::Cow<'a, [u8]> {
        // ASCII without `&<>"` escapes to itself in every charset html.c
        // knows, so most messages need no ini lookup.
        let plain = |b: &u8| b.is_ascii() && !matches!(b, b'&' | b'<' | b'>' | b'"');
        let escaped = if !msg.iter().all(plain)
            && ini_bool(&self.ini_get(b"html_errors").unwrap_or_default())
        {
            std::borrow::Cow::Owned(builtins::main::sapi::escape_html(self, msg))
        } else {
            std::borrow::Cow::Borrowed(msg)
        };
        match self.docref_link(&escaped) {
            Some(linked) => std::borrow::Cow::Owned(linked),
            None => escaped,
        }
    }

    /// php_verror's manual link: with html_errors and docref_root set, the
    /// origin `func(…)` is followed by ` [<a href='…'>function.func</a>]`.
    fn docref_link(&self, msg: &[u8]) -> Option<Vec<u8>> {
        let root = self.ini_get(b"docref_root").filter(|r| !r.is_empty())?;
        if !ini_bool(&self.ini_get(b"html_errors").unwrap_or_default()) {
            return None;
        }
        let n = msg
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'\\'))
            .count();
        let close = n + msg[n..].iter().position(|&c| c == b')')?;
        if !msg[close + 1..].starts_with(b": ") {
            return None;
        }
        let name = &msg[..n];
        let mut docref = match name.windows(2).position(|w| w == b"::") {
            Some(p) => [&name[..p], b".", &name[p + 2..]].concat(),
            None => {
                let f = name
                    .iter()
                    .position(|&c| c != b'_')
                    .map_or(&name[..0], |i| &name[i..]);
                [&b"function."[..], f].concat()
            }
        };
        for c in docref.iter_mut() {
            if *c == b'_' {
                *c = b'-';
            }
            c.make_ascii_lowercase();
        }
        docref.extend_from_slice(&self.ini_get(b"docref_ext").unwrap_or_default());
        let mut out = msg[..=close].to_vec();
        out.extend_from_slice(b" [<a href='");
        out.extend_from_slice(&root);
        out.extend_from_slice(&docref);
        out.extend_from_slice(b"'>");
        out.extend_from_slice(&docref);
        out.extend_from_slice(b"</a>]");
        out.extend_from_slice(&msg[close + 1..]);
        Some(out)
    }

    /// Raise a diagnostic from inside an instruction; an exception thrown by
    /// the user error handler is returned to be thrown at this point.
    /// zend_register_constant's deprecated names; the constant is declared
    /// all the same (an error handler's exception waits in
    /// `pending_throw`).
    pub(crate) fn const_name_deprecation(&mut self, key: &[u8]) {
        if let Some(msg) = builtins::zend::builtin_functions::const_name_deprecation(key) {
            self.raise_error(builtins::E_DEPRECATED, &msg);
        }
    }

    pub(crate) fn diag(&mut self, level: i64, msg: &(impl Message + ?Sized)) -> Result<(), Thrown> {
        self.raise_error(level, msg);
        if self.hold_throw {
            return Ok(());
        }
        match self.pending_throw.take() {
            Some(t) => Err(t),
            None => Ok(()),
        }
    }
}

/// Whether a diagnostic text is a builtin's `php_error_docref` message:
/// it starts with `name(…): ` (a function or `Class::method`).
pub(crate) fn is_docref_message(b: &[u8]) -> bool {
    let n = b
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b':' | b'\\'))
        .count();
    if n == 0 || b.get(n) != Some(&b'(') {
        return false;
    }
    match b[n..].iter().position(|&c| c == b')') {
        Some(close) => b[n + close + 1..].starts_with(b": "),
        None => false,
    }
}

pub(crate) fn display_errors_mode(v: &[u8]) -> DisplayErrors {
    let lc = v.to_ascii_lowercase();
    match lc.as_slice() {
        b"on" | b"yes" | b"true" | b"stdout" => DisplayErrors::Stdout,
        b"stderr" => DisplayErrors::Stderr,
        _ => match builtins::c_atol(v) as u8 {
            0 => DisplayErrors::Off,
            2 => DisplayErrors::Stderr,
            _ => DisplayErrors::Stdout,
        },
    }
}

/// The strings every trace frame is made of: its keys and the values of
/// `type` (php's ZSTR_KNOWN).
pub(crate) struct TraceNames {
    file: rhp_values::PhpStr,
    line: rhp_values::PhpStr,
    function: rhp_values::PhpStr,
    class: rhp_values::PhpStr,
    object: rhp_values::PhpStr,
    r#type: rhp_values::PhpStr,
    args: rhp_values::PhpStr,
    arrow: rhp_values::PhpStr,
    colons: rhp_values::PhpStr,
    /// The arguments of a call without any.
    no_args: PhpArray,
    /// The keys of the frame of a method and of a function, both called by
    /// PHP code.
    method: PhpArray,
    call: PhpArray,
    /// `method` with the object.
    on_object: PhpArray,
}

impl Default for TraceNames {
    fn default() -> Self {
        let [file, line, function, class, object, ty, args]: [rhp_values::PhpStr; 7] = [
            "file", "line", "function", "class", "object", "type", "args",
        ]
        .map(Into::into);
        let keys = |keys: &[&rhp_values::PhpStr]| {
            let mut a = PhpArray::with_capacity_mixed(8);
            keys.iter()
                .for_each(|&k| a.insert_new(k.clone(), Value::Null));
            a
        };
        TraceNames {
            method: keys(&[&file, &line, &function, &class, &ty, &args]),
            call: keys(&[&file, &line, &function, &args]),
            on_object: keys(&[&file, &line, &function, &class, &object, &ty, &args]),
            file,
            line,
            function,
            class,
            object,
            r#type: ty,
            args,
            arrow: "->".into(),
            colons: "::".into(),
            no_args: PhpArray::new(),
        }
    }
}

/// The current line of frame `f`.
pub(crate) fn frame_line(f: &Frame) -> u32 {
    match param_default_code(f) {
        Some(d) => d.line,
        None => node_line(f),
    }
}

/// The parameter default whose code frame `f` is running.
fn param_default_code(f: &Frame) -> Option<&rhp_bytecode::ParamDefaultCode> {
    let defaults = &f.proto.debug.param_defaults;
    if defaults.is_empty() {
        return None;
    }
    let pc = f.pc().saturating_sub(1) as u32;
    defaults.iter().find(|d| (d.start..d.end).contains(&pc))
}

/// The line of `f`'s current instruction itself; in a constant expression
/// that of the node being evaluated.
fn node_line(f: &Frame) -> u32 {
    let pc = f.pc().saturating_sub(1) as u32;
    let lines = &f.proto.debug.lines;
    // Largest (pc,line) entry whose pc <= the current pc.
    let idx = lines.partition_point(|(p, _)| *p <= pc);
    if idx == 0 {
        0
    } else {
        lines[idx - 1].1
    }
}

/// sodium_remove_param_values_from_backtrace: every frame's `args` emptied.
fn hide_trace_args(trace: &mut PhpArray) {
    let key = ArrayKey::Str(rhp_values::PhpStr::from("args"));
    let n = trace.len();
    for i in 0..n {
        let Some((k, _)) = trace.nth(i) else { break };
        if let Some(Value::Array(frame)) = trace.get_mut(&k) {
            if let Some(a) = frame.get_mut(&key) {
                *a = Value::Array(PhpArray::new());
            }
        }
    }
}
