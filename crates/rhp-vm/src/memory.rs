//! `memory_limit` enforcement, as php 8.5 delays an out-of-memory error
//! (Zend/zend_alloc.c: zend_mm_delayed_error, zend_handle_delayed_oom).
//!
//! The allocator records that the limit was crossed (`rhp_values::mem`).
//! The VM notes where at the next instruction boundary, then raises the
//! fatal error at php's next interrupt check: a jump, entering or leaving a
//! user function, a builtin returning, the end of the main script or of a
//! shutdown function. Instructions in between still run, as in php.
//! Raising unwinds like `exit` (no `finally`, no destructors afterwards).

use rhp_builtins::Host;
use rhp_bytecode::{FunctionProto, Instr, Reg};
use rhp_values::mem::{self, Oom};
use rhp_values::{ArrayKey, PhpArray, PhpStr, StrMut, Thrown, Value};

use crate::{ini_bool, Vm};

/// A recorded crossing waiting for an interrupt point.
pub(crate) struct DelayedOom {
    message: String,
    file: Vec<u8>,
    line: i64,
    /// The stack depth and next pc at the last check: the next check finds
    /// `(depth, pc + 1)` unless control flow jumped, entered or left a
    /// function.
    at: (usize, usize),
}

/// `$x . ''` of strings: php's ZEND_CONCAT hands on the other operand of an empty
/// string, unless that one is a constant: then it allocates the result,
/// also one of a single byte. (`dst` is `a` in an interpolated string,
/// which php does not start from a constant.)
#[inline]
pub(crate) fn note_own_char(proto: &FunctionProto, pc: usize, regs: [Reg; 3], v: &Value) {
    if let Value::Str(s) = v {
        if s.len() == 1 && regs[0] != regs[1] && has_const_empty(proto, pc, regs) {
            s.mark_own_char();
        }
    }
}

/// Whether the instruction before `pc` loads a constant `''` for `a` or `b`.
/// `$x .= ''` leaves `$x` as it is.
#[cold]
fn has_const_empty(proto: &FunctionProto, pc: usize, [dst, a, b]: [Reg; 3]) -> bool {
    if matches!(proto.code.get(pc + 1), Some(Instr::AssignOp { cv, src }) if (*cv, *src) == (a, dst))
    {
        return false;
    }
    let before = pc.checked_sub(1).and_then(|i| proto.code.get(i));
    matches!(before, Some(Instr::LoadConst { dst, k })
        if (*dst == a || *dst == b)
            && matches!(proto.consts.get(*k as usize), Some(Value::Str(c)) if c.is_empty()))
}

impl Vm {
    /// The between-instructions check, while a crossing is recorded or
    /// waiting (`self.mem.attention()`) or a cycle collection is due
    /// (`self.mem.tick()` covers both): run the collection; note the
    /// crossing, or raise it if the instruction that just ran was an
    /// interrupt point. `top` / `pc`: the frame and instruction about to
    /// run.
    #[cold]
    pub(crate) fn oom_tick(&mut self, top: usize, pc: usize) -> Result<(), Thrown> {
        if self.mem.gc_is_due() {
            // The automatic cycle collection (php runs it where the root
            // buffer filled up).
            self.gc_auto()?;
            if !self.mem.attention() {
                return Ok(());
            }
        }
        let depth = self.stack.len();
        if let Some(oom) = self.mem.take_oom() {
            if let Oom::Hard { .. } = oom {
                return Err(self.hard_limit_exit(oom));
            }
            let (file, line) = self.throw_site();
            self.delayed_oom = Some(Box::new(DelayedOom {
                message: oom.message(),
                file,
                line: line as i64,
                at: (depth, pc),
            }));
            return match self.leaves_prelude(top, pc) {
                Some(true) => Err(self.raise_oom()),
                _ => Ok(()),
            };
        }
        let Some(d) = self.delayed_oom.as_deref() else {
            return Ok(());
        };
        let (d0, p0) = d.at;
        let interrupt = match self.leaves_prelude(top, pc) {
            Some(leaves) => leaves,
            None => depth != d0 || !self.follows(top, p0, pc) || self.jump_checks(top, p0),
        };
        if interrupt {
            return Err(self.raise_oom());
        }
        if let Some(d) = self.delayed_oom.as_deref_mut() {
            d.at = (depth, pc);
        }
        Ok(())
    }

    /// Frame `top` runs a method php has in C (`None`: it does not), and
    /// returns to the program next: php's interrupt check comes then, with
    /// the method on the trace.
    pub(crate) fn leaves_prelude(&self, top: usize, pc: usize) -> Option<bool> {
        if !self.stack[top].proto.is_internal() {
            return None;
        }
        let returns = matches!(
            self.stack[top].proto.code.get(pc),
            Some(Instr::Ret { .. } | Instr::RetRef { .. } | Instr::RetNull)
        );
        Some(returns && (top == 0 || !self.stack[top - 1].proto.is_internal()))
    }

    /// Whether the program's code called frame `top` itself, not a builtin
    /// it is waiting for (which checks for interrupts when it returns).
    pub(crate) fn called_by_program(&self, top: usize) -> bool {
        top > 0
            && !self.stack[top - 1].proto.is_internal()
            && self.native_calls.last().is_none_or(|n| n.caller != top - 1)
    }

    /// Whether `pc` comes right after the instruction at `p0`: that one ran
    /// alone, or did the work of those between with its own (`write_direct`,
    /// `dims_in_place`). One of them may be a jump that was not taken.
    fn follows(&self, top: usize, p0: usize, pc: usize) -> bool {
        let opens = |i: &Instr| {
            matches!(
                i,
                Instr::Assign { .. }
                    | Instr::AssignOp { .. }
                    | Instr::Concat { .. }
                    | Instr::FetchProp { .. }
                    | Instr::FetchPropIs { .. }
                    | Instr::DimFetch { .. }
                    | Instr::DimFetchK { .. }
                    | Instr::DimFetchIs { .. }
                    | Instr::DimFetchIsK { .. }
                    | Instr::LvalCv { .. }
                    | Instr::LvalCvRw { .. }
                    | Instr::LvalCvUnset { .. }
                    | Instr::LvalStaticProp { .. }
            )
        };
        let jumps = |i: &Instr| matches!(i, Instr::JmpTrue { .. } | Instr::JmpFalse { .. });
        let code = &self.stack[top].proto.code;
        pc == p0 + 1
            || pc > p0 && code.get(p0).is_some_and(opens) && !code[p0..pc - 1].iter().any(jumps)
    }

    /// Did the instruction at `pc` in frame `top`, which went on to the next
    /// one, check for interrupts? A jump always does (the one to a loop's
    /// condition, see the compiler); a conditional jump not taken does
    /// unless its condition is a bool (php's fast path).
    fn jump_checks(&self, top: usize, pc: usize) -> bool {
        let f = &self.stack[top];
        match f.proto.code.get(pc) {
            Some(Instr::Jmp { .. }) => true,
            Some(Instr::JmpTrue { cond, .. } | Instr::JmpFalse { cond, .. }) => {
                !matches!(self.reg_get(top, *cond), Value::Bool(_))
            }
            _ => false,
        }
    }

    /// An interrupt point outside the instruction loop (a builtin returned,
    /// the main script or a shutdown function ended): raise a recorded
    /// crossing.
    #[inline]
    pub(crate) fn oom_interrupt(&mut self) -> Result<(), Thrown> {
        if self.mem.attention() {
            return self.oom_interrupt_slow();
        }
        Ok(())
    }

    #[cold]
    fn oom_interrupt_slow(&mut self) -> Result<(), Thrown> {
        if let Some(oom) = self.mem.take_oom() {
            if let Oom::Hard { .. } = oom {
                return Err(self.hard_limit_exit(oom));
            }
            let (file, line) = self.throw_site();
            self.delayed_oom = Some(Box::new(DelayedOom {
                message: oom.message(),
                file,
                line: line as i64,
                at: (0, 0),
            }));
        }
        match self.delayed_oom {
            Some(_) => Err(self.raise_oom()),
            None => Ok(()),
        }
    }

    /// sapi_handle_post: request parsing crossed the limit (php stops
    /// parsing there). The error is raised before the script runs, in
    /// Unknown on line 0, and the request ends as after a fatal error.
    pub(crate) fn oom_startup(&mut self) -> Result<(), Thrown> {
        if !self.mem.attention() {
            return Ok(());
        }
        let message = match self.mem.take_oom() {
            Some(oom @ Oom::Hard { .. }) => return Err(self.hard_limit_exit(oom)),
            Some(oom) => oom.message(),
            // Noted already (a builtin call while building the request).
            None => match self.delayed_oom.take() {
                Some(d) => d.message,
                None => return Ok(()),
            },
        };
        self.delayed_oom = Some(Box::new(DelayedOom {
            message,
            file: b"Unknown".to_vec(),
            line: 0,
            at: (0, 0),
        }));
        Err(self.raise_oom())
    }

    /// zend_handle_delayed_oom: report the E_ERROR (php_error_cb drops every
    /// output buffer first, unless a handler is running; the backtrace stops
    /// after its first frame while an OOM is handled), then bail out like a
    /// fatal error: objects are no longer destructed, exit status 255.
    fn raise_oom(&mut self) -> Thrown {
        self.mem.oom_raised();
        let Some(d) = self.delayed_oom.take() else {
            return Thrown::Exit(255);
        };
        // (A SoapServer's fault takes the output first.)
        if rhp_builtins::soap::error_cb(self, 1) != rhp_builtins::soap::ErrorCb::Log {
            self.output_discard_all_unlocked();
        }
        let backtraces = self.ini_get(b"fatal_error_backtraces").unwrap_or_default();
        let trace = if ini_bool(&backtraces) {
            let mut first = PhpArray::new();
            if let Some((_, frame)) = self.build_trace_ex(false, false).iter().next() {
                let mut frame = frame.clone();
                if let Value::Array(f) = &mut frame {
                    self.oom_trampoline_frame(f);
                }
                first.push(frame);
            }
            rhp_builtins::zend::exceptions::trace_to_string(self, &Value::Array(first))
        } else {
            Vec::new()
        };
        let msg = d.message.into_bytes();
        self.last_error = Some((1, msg.clone(), d.file.clone(), d.line));
        self.display_error_trace(1, "Fatal error", &msg, &d.file, d.line, &trace);
        self.mark_objects_destructed();
        Thrown::Exit(255)
    }

    /// ZEND_DO_FCALL raises a pending error before it runs a `__call` /
    /// `__callStatic` trampoline: the trace names the method called, with
    /// the arguments as they were passed.
    fn oom_trampoline_frame(&self, frame: &mut PhpArray) {
        let [.., caller, f] = &self.stack[..] else {
            return;
        };
        let magic =
            |n: &[u8]| n.eq_ignore_ascii_case(b"__call") || n.eq_ignore_ascii_case(b"__callstatic");
        if f.pc() != 0 || !magic(f.proto.name.as_bytes()) {
            return;
        }
        let call = caller
            .pc()
            .checked_sub(1)
            .and_then(|p| caller.proto.code.get(p));
        if let Some(
            Instr::CallMethod { name, .. }
            | Instr::CallMethodV { name, .. }
            | Instr::CallStatic { name, .. }
            | Instr::CallStaticV { name, .. },
        ) = call
        {
            if magic(caller.proto.names[*name as usize].as_bytes()) {
                return;
            }
        }
        let args_key = ArrayKey::Str("args".into());
        let Some(Value::Array(args)) = frame.get(&args_key) else {
            return;
        };
        let mut args = args.values().map(crate::deref);
        if let (Some(name @ Value::Str(_)), Some(Value::Array(passed))) = (args.next(), args.next())
        {
            frame.insert(ArrayKey::Str("function".into()), name);
            frame.insert(args_key, Value::Array(passed));
        }
    }

    /// php's CONCAT / ASSIGN_OP on a string it holds the only reference
    /// to: extend it instead of copying both operands (`a . b . c` needs one
    /// result buffer, and `$s .= $x` appends, as in php). `a` is a temporary
    /// (dead after this instruction), the destination itself, or a variable
    /// that the next instruction (`code[pc + 1]`) assigns the result to.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn concat_in_place(
        &mut self,
        top: usize,
        code: &[Instr],
        pc: usize,
        num_cvs: u16,
        dst: Reg,
        a: Reg,
        b: Reg,
    ) -> bool {
        if a != dst && a < num_cvs {
            let assigns_back = matches!(code.get(pc + 1),
                Some(Instr::Assign { cv, src } | Instr::AssignOp { cv, src })
                    if *cv == a && *src == dst);
            return assigns_back && dst != b && self.concat_assign_in_place(top, dst, a, b);
        }
        if a == b {
            return false;
        }
        let regs = &mut self.stack[top].regs;
        let mut digits = [0; 20];
        let Some(tail) = concat_operand(&regs[b as usize], &mut digits) else {
            return false;
        };
        let Value::Str(head) = &mut regs[a as usize] else {
            return false;
        };
        let Some(buf) = head.get_mut() else {
            return false;
        };
        append(buf, Some(tail.bytes()));
        let v = std::mem::replace(&mut regs[a as usize], Value::Null);
        self.reg_set(top, dst, v);
        true
    }

    /// `$cv .= $x`: append to the variable's string (through a reference
    /// too), then leave the result in `dst` for the Assign that follows.
    fn concat_assign_in_place(&mut self, top: usize, dst: Reg, a: Reg, b: Reg) -> bool {
        // `dst` may still hold the previous `.=`'s result (the same string).
        self.reg_set(top, dst, Value::Null);
        let regs = &mut self.stack[top].regs;
        let mut digits = [0; 20];
        let tail = if a == b {
            None
        } else {
            match concat_operand(&regs[b as usize], &mut digits) {
                Some(s) => Some(s),
                None => return false,
            }
        };
        let tail = tail.as_ref().map(Operand::bytes);
        let result = match &mut regs[a as usize] {
            Value::Ref(rc) => {
                let rc = rc.clone();
                let mut cell = rc.borrow_mut();
                append_unique(&mut cell, tail)
            }
            v => append_unique(v, tail),
        };
        match result {
            Some(s) => {
                regs[dst as usize] = Value::Str(s);
                true
            }
            None => false,
        }
    }

    /// zend_mm_hard_limit_error: php prints the message to stderr and exits
    /// with status 137 on the spot (no shutdown functions, no output flush).
    /// Only a SAPI that says so does that here (php-cli, php-cgi); under any
    /// other the request ends as a fatal error, so one script can't take the
    /// whole process down.
    fn hard_limit_exit(&mut self, oom: Oom) -> Thrown {
        let (file, line) = self.throw_site();
        self.hard_limit_exit_at(oom, file, line)
    }

    /// Compiling went past php's hard memory limit
    /// (`IncludeError::HardLimit`): php exits there, naming the executing
    /// code, or with none (the main script, preloading) the file and line
    /// it was compiling (zend_get_compiled_filename / _lineno): `at`.
    pub fn compile_hard_limit(&mut self, at: Option<(&[u8], u32)>) -> Thrown {
        let oom = self
            .mem
            .take_oom()
            .unwrap_or(Oom::Hard { limit: 0, tried: 0 });
        match at {
            Some((file, line)) => self.hard_limit_exit_at(oom, file.to_vec(), line),
            None => self.hard_limit_exit(oom),
        }
    }

    fn hard_limit_exit_at(&mut self, oom: Oom, file: Vec<u8>, line: u32) -> Thrown {
        let (file, line) = if file.is_empty() {
            (b"Unknown".to_vec(), 0)
        } else {
            (file, line)
        };
        if self.sapi.sapi.exits_on_hard_limit() {
            let mut m = oom.message().into_bytes();
            m.extend_from_slice(b" in ");
            m.extend_from_slice(&file);
            m.extend_from_slice(format!(" on line {line}\n").as_bytes());
            let _ = self.sapi.sapi.flush();
            use std::io::Write;
            let _ = std::io::stderr().write_all(&m);
            rhp_builtins::main::php_open_temporary_file::unlink_tracked();
            std::process::exit(137);
        }
        self.mem.oom_raised();
        self.delayed_oom = Some(Box::new(DelayedOom {
            message: oom.message(),
            file,
            line: line as i64,
            at: (0, 0),
        }));
        self.raise_oom()
    }

    /// php_request_shutdown starts with no OOM pending: shutdown code may
    /// run out of memory again.
    pub(crate) fn oom_reset(&mut self) {
        self.delayed_oom = None;
        self.mem.reset_oom();
    }
}

/// What a concatenation appends.
pub(crate) enum Operand<'a> {
    Str(PhpStr),
    Digits(&'a [u8]),
    Text(Vec<u8>),
}

impl Operand<'_> {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Operand::Str(s) => s.as_bytes(),
            Operand::Digits(d) => d,
            Operand::Text(t) => t,
        }
    }
}

/// A register's string, or its number, bool or null as one, also through a
/// reference (a global variable). `None`: the conversion has something to
/// say or to run.
pub(crate) fn concat_operand<'a>(v: &Value, digits: &'a mut [u8; 20]) -> Option<Operand<'a>> {
    Some(match v {
        Value::Str(s) => Operand::Str(s.clone()),
        Value::Int(n) => Operand::Digits(rhp_values::conv::int_digits(*n, digits)),
        Value::Float(f) if !f.is_nan() => Operand::Text(rhp_values::conv::to_string_bytes(v)),
        Value::Bool(_) | Value::Null => Operand::Text(rhp_values::conv::to_string_bytes(v)),
        Value::Ref(rc) => match &*rc.borrow() {
            Value::Ref(_) => return None,
            v => return concat_operand(v, digits),
        },
        _ => return None,
    })
}

/// Append `tail` (`None`: the string itself) to a string only `v` holds;
/// the new value, or `None` when `v` is not such a string.
pub(crate) fn append_unique(v: &mut Value, tail: Option<&[u8]>) -> Option<PhpStr> {
    let Value::Str(s) = v else {
        return None;
    };
    append_in(s, tail).then(|| s.clone())
}

/// [`append_unique`] to `s`; false: others hold it too.
pub(crate) fn append_in(s: &mut PhpStr, tail: Option<&[u8]>) -> bool {
    match s.get_mut() {
        Some(buf) => {
            append(buf, tail);
            true
        }
        None => false,
    }
}

/// php's zend_string_extend: grow to the new length's block (the string
/// keeps its block at its length's size), checking the limit with php's
/// string sizes. Past the hard limit nothing is appended: the VM stops at
/// its next check.
fn append(mut buf: StrMut<'_>, tail: Option<&[u8]>) {
    let old = buf.len();
    let new = old + tail.map_or(old, <[u8]>::len);
    let (from, to) = (mem::zstr_size(old), mem::zstr_size(new));
    if mem::block_size(to) != mem::block_size(from) && !mem::realloc_check(from, to) {
        return;
    }
    match tail {
        Some(t) => buf.extend_from_slice(t),
        None => buf.extend_self(),
    }
}
