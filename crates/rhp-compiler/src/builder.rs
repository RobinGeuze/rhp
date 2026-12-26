//! `ProtoBuilder`: one function body under construction, its registers, pools and line table.

use std::collections::HashMap;
use std::rc::Rc;

use crate::parse::cst::{Expression, Identifier};
use rhp_bytecode::{CIdx, FunctionProto, Instr, NIdx, ProtoFlags, Reg};
use rhp_values::{PhpStr, Thrown, Value};

use crate::file::FileCtx;
use crate::fold::const_eq;
use crate::names::NameKind;
use crate::util::{compile_error, is_superglobal};

/// Where the values of a pool are, once it is too long to look through at
/// each addition (a class map has tens of thousands of strings).
#[derive(Default)]
pub(crate) struct PoolIndex(HashMap<PoolKey, u32>);

#[derive(PartialEq, Eq, Hash)]
enum PoolKey {
    Null,
    Bool(bool),
    Int(i64),
    Float(u64),
    Str(PhpStr),
}

impl PoolKey {
    /// `None`: a value equal to no other ([`const_eq`]).
    fn of(v: &Value) -> Option<PoolKey> {
        Some(match v {
            Value::Null => PoolKey::Null,
            Value::Bool(b) => PoolKey::Bool(*b),
            Value::Int(n) => PoolKey::Int(*n),
            Value::Float(f) => PoolKey::Float(f.to_bits()),
            Value::Str(s) => PoolKey::Str(s.clone()),
            _ => return None,
        })
    }
}

/// Pools up to this length are looked through.
const SHORT_POOL: usize = 32;

/// The sends into an argument window, for the call that takes it.
pub(crate) struct PendingSends {
    pub(crate) base: Reg,
    /// `(argument index, SEND_*)`: see [`FunctionProto::send_kinds`].
    pub(crate) kinds: Vec<(u16, u8)>,
    /// See [`FunctionProto::sent_vars`]; `call` is not known yet.
    pub(crate) vars: Vec<rhp_bytecode::SentVar>,
}

/// What kind of scope a proto is, for the `__FUNCTION__`/`__METHOD__` magic
/// constants (which read differently at top level vs in a function/method/closure).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScopeKind {
    Main,
    Function,
    Method,
    Closure,
    Init,
}

pub(crate) struct ProtoBuilder<'c> {
    /// The file this body belongs to.
    pub(crate) cx: &'c FileCtx<'c>,
    pub(crate) name: PhpStr,
    /// Enclosing class/trait/enum name for `__CLASS__`/`__METHOD__` (None outside).
    pub(crate) class_name: Option<PhpStr>,
    /// `function &f()` — this proto returns by reference (affects `return`).
    pub(crate) returns_ref: bool,
    /// The scope discriminator for `__FUNCTION__`/`__METHOD__`.
    pub(crate) scope_kind: ScopeKind,
    /// For a closure, PHP 8.5's generated name `{closure:<scope>:<line>}` used by
    /// `__FUNCTION__`/`__METHOD__` inside it (the proto name stays "{closure}").
    pub(crate) magic_fn_name: Option<PhpStr>,
    /// Overrides the enclosing scope in the closure names this builder
    /// generates (an attribute thunk names closures after the function).
    pub(crate) closure_qual: Option<Vec<u8>>,
    pub(crate) code: Vec<Instr>,
    pub(crate) consts: Vec<Value>,
    const_index: PoolIndex,
    pub(crate) names: Vec<PhpStr>,
    name_index: PoolIndex,
    pub(crate) cv_map: Vec<Vec<u8>>, // index = Reg, value = variable name bytes
    pub(crate) exception_table: Vec<rhp_bytecode::ExRegion>,
    /// Per enclosing try-with-finally: positions of pending-return jump
    /// placeholders to patch to the finally entry.
    pub(crate) finally_rets: Vec<Vec<usize>>,
    /// Per enclosing try-with-finally (in step with `finally_rets`): the
    /// `break`/`continue` jumps through it that leave foreach loops outside
    /// it, which are freed once the finally ran (see `compile_try`).
    pub(crate) finally_breaks: Vec<Vec<BreakThrough>>,
    pub(crate) num_cvs: u16,
    pub(crate) next_temp: Reg,
    pub(crate) high_water: Reg,
    /// The assignment being compiled is a statement of its own: its value
    /// is not used.
    pub(crate) result_unused: bool,
    /// See [`FunctionProto::const_attrs`] / [`FunctionProto::discard_calls`].
    pub(crate) const_attrs: Vec<Rc<Vec<rhp_bytecode::AttributeProto>>>,
    pub(crate) discard_calls: Vec<rhp_bytecode::Pc>,
    /// See [`FunctionProto::new_ranges`].
    pub(crate) new_ranges: Vec<(rhp_bytecode::Pc, rhp_bytecode::Pc, Reg)>,
    /// See [`FunctionProto::arg_ranges`].
    pub(crate) arg_ranges: Vec<rhp_bytecode::ArgRange>,
    /// See [`FunctionProto::send_kinds`].
    pub(crate) send_kinds: Vec<(rhp_bytecode::Pc, u16, u8)>,
    /// The object whose constructor takes the argument window compiled next.
    pub(crate) new_object: Option<rhp_bytecode::Reg>,
    /// See [`FunctionProto::send_checks`].
    pub(crate) send_checks: Vec<rhp_bytecode::SendCheck>,
    /// See [`FunctionProto::sent_vars`].
    pub(crate) sent_vars: Vec<rhp_bytecode::SentVar>,
    /// The sends of an argument window not yet followed by its call.
    pub(crate) pending_sends: Option<PendingSends>,
    /// The function call about to be compiled is an expression statement.
    pub(crate) call_result_unused: bool,
    /// Temporaries below this are protected from `reset_temps` (e.g. a `switch`
    /// subject held live across fall-through case bodies).
    pub(crate) temp_floor: Reg,
    /// Stack of enclosing loops/switches, for `break`/`continue` resolution.
    pub(crate) loops: Vec<LoopCtx>,
    /// Current source line (set per statement); recorded into `lines` on change.
    pub(crate) cur_line: u32,
    /// (pc, line) pairs, appended whenever `cur_line` changes at an emit point.
    pub(crate) lines: Vec<(rhp_bytecode::Pc, u32)>,
    /// Lines of the enclosing call / `new` expressions (innermost last): php
    /// gives the call opcode the line of the callee name (or `new`), not the
    /// statement's, which is what getLine() and traces report.
    pub(crate) call_lines: Vec<u32>,
    /// Set once the CV pre-pass is done: every `$var` of the body must already
    /// have its slot (a later slot would alias a temporary).
    pub(crate) cvs_frozen: bool,
    /// The body refers to `$this` (php's ZEND_ACC_USES_THIS).
    pub(crate) uses_this: bool,
    /// The enclosing loop/switch and finally-body scopes (unique ids; finally
    /// bodies have the high bit set), for checking `goto` jumps.
    pub(crate) goto_scope: Vec<u32>,
    pub(crate) goto_serial: u32,
    /// `label:` name -> (pc, scope path at the label).
    pub(crate) labels: HashMap<Vec<u8>, (u32, Vec<u32>)>,
    /// Pending `goto`s: placeholder position, label, scope path, line.
    pub(crate) gotos: Vec<(usize, Vec<u8>, Vec<u32>, u32)>,
    /// FE_FREE placeholders before a `goto`: (goto position, placeholder
    /// position, the free, the loop's scope id); kept for the loops the
    /// jump leaves.
    pub(crate) goto_frees: Vec<(usize, usize, Instr, u32)>,
    /// In a property hook: the property's name and the hook (php's
    /// `active_property_info_name` / `active_property_hook_kind`).
    pub(crate) hook: Option<(Vec<u8>, rhp_bytecode::HookKind)>,
    /// The declared return type, for zend_emit_return_type_check's
    /// compile-time checks.
    pub(crate) ret_type: Option<rhp_bytecode::TypeHint>,
    /// The op_array's static_variables: `static` names and closure bindings.
    pub(crate) static_vars: Vec<Vec<u8>>,
    /// Compiling the by-value side of a SEND_FUNC_ARG argument: `[]` there
    /// is a runtime Error, not a compile error.
    pub(crate) func_arg_read: bool,
    /// Nullsafe short-circuiting (zend_short_circuiting_commit): the object
    /// node of the chain link being compiled, which continues its chain...
    pub(crate) sc_inner: usize,
    /// ...and the pending `JmpNull` guards of the open chain, jumping to
    /// where its outermost link's result is set to null.
    pub(crate) sc_jumps: Vec<(usize, Reg)>,
    /// The fetches of the open chain that wait for its keys, each with its
    /// line.
    pub(crate) delayed: Vec<(Instr, u32)>,
    /// The open chain is the operand of `isset()` or `empty()`: none of its
    /// guards warns.
    pub(crate) sc_isset: bool,
    /// The object of a `?->m()` whose guard does not warn (BP_VAR_IS).
    pub(crate) sc_quiet: usize,
    /// Compiling a `const` declaration's value (a constant expression).
    pub(crate) in_const_decl: bool,
    /// Compiling a parameter's default value: each node reports at its own
    /// line, as in a constant-expression thunk.
    pub(crate) in_param_default: bool,
    /// The keys [`ProtoBuilder::note_owned_key`] noted.
    pub(crate) owned_keys: Vec<Reg>,
    pub(crate) param_defaults: Vec<rhp_bytecode::ParamDefaultCode>,
    /// CV 0 is `$this`, always set (instance methods and hooks).
    pub(crate) this_bound: bool,
    /// The body contains `yield`.
    pub(crate) is_generator: bool,
    /// The call whose arguments are compiled next is to a method php's
    /// compiler knows ([`crate::known`]).
    pub(crate) known_callee: bool,
    /// php's CG(context).in_jmp_frameless_branch: the arguments of a call
    /// that may be frameless at run time are compiled.
    pub(crate) in_frameless: bool,
    /// `__FUNCTION__` and `__METHOD__` in a constant expression that belongs
    /// to a function (a parameter's default value).
    pub(crate) init_names: Option<(Vec<u8>, Vec<u8>)>,
    /// Synthetic nodes standing for values already in a register (the
    /// pipe operator's operand and callee), by node address.
    pub(crate) expr_regs: Vec<(usize, Reg)>,
}

/// A `break`/`continue` through a finally (see `ProtoBuilder::finally_breaks`).
#[derive(Clone, Copy)]
pub(crate) struct BreakThrough {
    /// The `JmpFinally` to point at the code that frees the loops.
    pub(crate) pos: usize,
    /// The target loop.
    pub(crate) loop_idx: usize,
    pub(crate) is_break: bool,
    pub(crate) line: u32,
}

/// A break/continue target under construction. Jump placeholders are recorded
/// as code positions and patched once the loop's exit/continue labels are known.
#[derive(Default)]
pub(crate) struct LoopCtx {
    /// `finally_rets.len()` when the loop was entered: a break/continue
    /// inside more try-with-finally levels than this must run them.
    pub(crate) finally_depth: usize,
    /// Finally bodies around the loop: a jump from a deeper one leaves a
    /// finally block.
    pub(crate) finally_bodies: usize,
    pub(crate) is_switch: bool,
    pub(crate) break_jumps: Vec<usize>,
    pub(crate) continue_jumps: Vec<usize>,
    /// The loop's FE_FREE (a foreach): a `break N` / `continue N`,
    /// `return` or `goto` leaving the loop runs it first.
    pub(crate) free: Option<Instr>,
    /// The loop's `goto_scope` id.
    pub(crate) scope: u32,
    /// FE_FREEs a jump out of the loop emitted: their `end` is set to the
    /// loop's end when it closes.
    pub(crate) free_sites: Vec<usize>,
}

/// See [`ProtoBuilder::reclaim_temps`].
const MANY_TEMPS: Reg = 20_000;

impl<'c> ProtoBuilder<'c> {
    pub(crate) fn new(cx: &'c FileCtx<'c>, name: PhpStr) -> Self {
        ProtoBuilder {
            cx,
            name,
            class_name: None,
            returns_ref: false,
            scope_kind: ScopeKind::Function,
            magic_fn_name: None,
            closure_qual: None,
            code: Vec::new(),
            consts: Vec::new(),
            const_index: PoolIndex::default(),
            names: Vec::new(),
            name_index: PoolIndex::default(),
            cv_map: Vec::new(),
            exception_table: Vec::new(),
            finally_rets: Vec::new(),
            finally_breaks: Vec::new(),
            num_cvs: 0,
            next_temp: 0,
            high_water: 0,
            result_unused: false,
            const_attrs: Vec::new(),
            discard_calls: Vec::new(),
            new_ranges: Vec::new(),
            arg_ranges: Vec::new(),
            send_kinds: Vec::new(),
            send_checks: Vec::new(),
            new_object: None,
            sent_vars: Vec::new(),
            pending_sends: None,
            call_result_unused: false,
            temp_floor: 0,
            loops: Vec::new(),
            cur_line: 0,
            lines: Vec::new(),
            call_lines: Vec::new(),
            cvs_frozen: false,
            uses_this: false,
            goto_scope: Vec::new(),
            goto_serial: 0,
            labels: HashMap::new(),
            gotos: Vec::new(),
            goto_frees: Vec::new(),
            hook: None,
            ret_type: None,
            this_bound: false,
            in_const_decl: false,
            in_param_default: false,
            owned_keys: Vec::new(),
            param_defaults: Vec::new(),
            sc_inner: 0,
            sc_jumps: Vec::new(),
            delayed: Vec::new(),
            sc_isset: false,
            sc_quiet: 0,
            func_arg_read: false,
            static_vars: Vec::new(),
            is_generator: false,
            known_callee: false,
            in_frameless: false,
            init_names: None,
            expr_regs: Vec::new(),
        }
    }

    /// Enter a loop/switch (`finally == false`) or finally-body scope.
    /// A new loop (or switch) level for break/continue.
    pub(crate) fn loop_ctx(&self, is_switch: bool) -> LoopCtx {
        LoopCtx {
            finally_depth: self.finally_rets.len(),
            finally_bodies: self.finally_bodies(),
            is_switch,
            ..LoopCtx::default()
        }
    }

    /// The finally bodies being compiled.
    pub(crate) fn finally_bodies(&self) -> usize {
        self.goto_scope
            .iter()
            .filter(|s| *s & (1 << 31) != 0)
            .count()
    }

    pub(crate) fn enter_goto_scope(&mut self, finally: bool) {
        self.goto_serial += 1;
        let id = self.goto_serial | if finally { 1 << 31 } else { 0 };
        self.goto_scope.push(id);
    }

    /// Bind each `goto` to its label (php's zend_resolve_goto_label plus the
    /// finally checks of pass_two): the label must exist, must not be inside a
    /// loop/switch the `goto` is not in, and the jump may not cross a finally
    /// body boundary. A jump out of a try/catch with a finally runs it first.
    fn resolve_gotos(&mut self) -> Result<(), Thrown> {
        for (pos, name, scope, line) in std::mem::take(&mut self.gotos) {
            let label = String::from_utf8_lossy(&name).into_owned();
            let Some((target, lscope)) = self.labels.get(&name) else {
                return Err(compile_error(
                    format!("'goto' to undefined label '{label}'"),
                    line,
                ));
            };
            let common = scope
                .iter()
                .zip(lscope.iter())
                .take_while(|(a, b)| a == b)
                .count();
            if lscope[common..].iter().any(|id| id & (1 << 31) != 0) {
                return Err(compile_error(
                    "jump into a finally block is disallowed",
                    line,
                ));
            }
            if scope[common..].iter().any(|id| id & (1 << 31) != 0) {
                return Err(compile_error(
                    "jump out of a finally block is disallowed",
                    line,
                ));
            }
            if common < lscope.len() {
                return Err(compile_error(
                    "'goto' into loop or switch statement is disallowed",
                    line,
                ));
            }
            let target = *target;
            for (_, at, free, sid) in self.goto_frees.iter().filter(|f| f.0 == pos) {
                if scope[common..].contains(sid) {
                    self.code[*at] = *free;
                }
            }
            self.code[pos] = match self.code[pos] {
                Instr::JmpFinally { .. } => Instr::JmpFinally { target },
                _ => Instr::Jmp { target },
            };
        }
        Ok(())
    }

    pub(crate) fn finish(mut self) -> Result<FunctionProto, Thrown> {
        self.resolve_gotos()?;
        let mut proto = FunctionProto::new(self.name);
        proto.num_cvs = self.num_cvs;
        proto.num_registers = self.high_water.max(self.num_cvs);
        // The VM doesn't look for the end of the code.
        if !matches!(self.code.last(), Some(Instr::RetNull)) {
            self.code.push(Instr::RetNull);
        }
        if self.is_generator
            && self
                .code
                .iter()
                .any(|i| matches!(i, Instr::CreateGenerator))
        {
            proto
                .flags
                .insert(rhp_bytecode::ProtoFlags::CREATES_GENERATOR);
        }
        proto.send_checks = self.send_checks;
        proto.send_checks.shrink_to_fit();
        proto.code = self.code;
        proto.names = self.names;
        proto.number_sites();
        proto.consts = self.consts;
        proto.exception_table = self.exception_table;
        proto.const_attrs = self.const_attrs;
        proto.discard_calls = self.discard_calls;
        proto.discard_calls.shrink_to_fit();
        proto.new_ranges = self.new_ranges;
        proto.arg_ranges = self.arg_ranges;
        proto.arg_ranges.shrink_to_fit();
        proto.send_kinds = self.send_kinds;
        proto.send_kinds.shrink_to_fit();
        proto.sent_vars = self.sent_vars;
        proto.sent_vars.shrink_to_fit();
        proto.cv_var_names = self
            .cv_map
            .iter()
            .map(|n| PhpStr::from_bytes(n.clone()))
            .collect();
        proto.debug.lines = self.lines;
        proto.debug.param_defaults = self.param_defaults;
        proto.debug.param_defaults.shrink_to_fit();
        proto.debug.file = self.cx.file.clone();
        proto.superglobals = self
            .cv_map
            .iter()
            .enumerate()
            .filter(|(_, n)| is_superglobal(n))
            .map(|(i, n)| (i as Reg, PhpStr::from_bytes(n.clone())))
            .collect();
        proto.strict_types = self.cx.strict_types;
        proto.returns_ref = self.returns_ref;
        if self.cx.is_prelude {
            proto.flags.insert(ProtoFlags::INTERNAL);
            let class = self.class_name.as_ref().map(|c| c.as_bytes());
            proto.flags.insert((self.cx.builtins.prelude_flags)(
                class,
                proto.name.as_bytes(),
            ));
        }
        if self.uses_this {
            proto.flags.insert(ProtoFlags::USES_THIS);
        }
        // The VM keeps the proto as it is for as long as the program lives
        // (with opcache, across requests): drop the growth slack.
        proto.code.shrink_to_fit();
        proto.consts.shrink_to_fit();
        proto.names.shrink_to_fit();
        proto.exception_table.shrink_to_fit();
        proto.debug.lines.shrink_to_fit();
        proto.superglobals.shrink_to_fit();
        Ok(proto)
    }

    /// The read `instr` of an element whose key `index` was compiled last: a
    /// literal key becomes part of the instruction.
    pub(crate) fn with_literal_key(&mut self, instr: Instr, index: &Expression) -> Instr {
        let (Expression::Literal(_), Some(&Instr::LoadConst { dst: r, k })) =
            (index, self.code.last())
        else {
            return instr;
        };
        let fused = match instr {
            Instr::DimFetch { dst, arr, key } if key == r => Instr::DimFetchK { dst, arr, key, k },
            Instr::DimFetchIs { dst, arr, key } if key == r => {
                Instr::DimFetchIsK { dst, arr, key, k }
            }
            Instr::IssetDim { dst, arr, key } if key == r => Instr::IssetDimK { dst, arr, key, k },
            _ => return instr,
        };
        self.code.pop();
        let end = self.code.len() as rhp_bytecode::Pc;
        self.lines.pop_if(|(pc, _)| *pc >= end);
        fused
    }

    pub(crate) fn emit(&mut self, instr: Instr) {
        let line = match (&instr, self.call_lines.last()) {
            (
                Instr::Call { .. }
                | Instr::CallV { .. }
                | Instr::CallDyn { .. }
                | Instr::CallDynV { .. }
                | Instr::InitDynCall { .. }
                | Instr::InitMethod { .. }
                | Instr::InitMethodDyn { .. }
                | Instr::InitStatic { .. }
                | Instr::InitStaticDyn { .. }
                | Instr::New { .. }
                | Instr::NewObj { .. }
                | Instr::NewCall { .. }
                | Instr::NewCallV { .. }
                | Instr::NewV { .. }
                | Instr::CallMethod { .. }
                | Instr::CallMethodV { .. }
                | Instr::CallMethodDyn { .. }
                | Instr::CallStatic { .. }
                | Instr::CallParentHook { .. }
                | Instr::CallStaticV { .. }
                | Instr::CallStaticDyn { .. }
                | Instr::CallMethodDynV { .. }
                | Instr::CallStaticDynV { .. },
                Some(&l),
            ) if l != 0 => l,
            _ => self.cur_line,
        };
        // Record a line entry whenever the source line changes (for debug info).
        if self.lines.last().map(|(_, l)| *l) != Some(line) {
            self.lines.push((self.code.len() as rhp_bytecode::Pc, line));
        }
        if self.pending_sends.is_some() {
            self.attach_sends(&instr);
        }
        self.code.push(instr);
    }

    /// The call that consumes the pending argument window gets its sends.
    fn attach_sends(&mut self, instr: &Instr) {
        let base = match *instr {
            Instr::Call { base, .. }
            | Instr::CallDyn { base, .. }
            | Instr::CallMethod { base, .. }
            | Instr::CallMethodDyn { base, .. }
            | Instr::CallStatic { base, .. }
            | Instr::CallStaticDyn { base, .. }
            | Instr::CallParentHook { base, .. }
            | Instr::New { base, .. }
            | Instr::NewCall { base, .. } => base,
            _ => return,
        };
        if let Some(s) = self.pending_sends.take_if(|s| s.base == base) {
            let call = self.code.len() as rhp_bytecode::Pc;
            self.send_kinds
                .extend(s.kinds.into_iter().map(|(i, k)| (call, i, k)));
            let vars = s.vars.into_iter();
            self.sent_vars
                .extend(vars.map(|v| rhp_bytecode::SentVar { call, ..v }));
        }
    }

    pub(crate) fn alloc_temp(&mut self) -> Reg {
        self.alloc_temps(1)
    }

    /// The temporaries from `mark` up are dead: use them again. Only once
    /// many are taken, by an expression of tens of thousands of operands.
    pub(crate) fn reclaim_temps(&mut self, mark: Reg) {
        if self.next_temp > MANY_TEMPS {
            self.next_temp = mark;
        }
    }

    /// [`Self::reclaim_temps`], keeping the value in temporary `r`.
    pub(crate) fn reclaim_temps_but(&mut self, mark: Reg, r: Reg) -> Reg {
        if self.next_temp <= MANY_TEMPS || r <= mark {
            return r;
        }
        self.next_temp = mark;
        let dst = self.alloc_temp();
        self.emit(Instr::MovTake { dst, src: r });
        dst
    }

    /// Allocate `n` contiguous temporaries (for a call arg window).
    pub(crate) fn alloc_temps(&mut self, n: u16) -> Reg {
        let base = self.next_temp;
        let Some(next) = base.checked_add(n) else {
            self.out_of_registers();
            self.next_temp = self.temp_floor;
            return 0;
        };
        self.next_temp = next;
        self.high_water = self.high_water.max(self.next_temp);
        base
    }

    /// A register index has 16 bits. (The compile goes on, and fails with
    /// this.)
    pub(crate) fn out_of_registers(&self) {
        let e = "Expression too complex, try splitting it";
        let at = (0, self.cur_line.max(1), e.to_string());
        self.cx.fatal.borrow_mut().get_or_insert(at);
    }

    /// Free temporaries back to the current floor (end of a statement).
    pub(crate) fn reset_temps(&mut self) {
        self.next_temp = self.temp_floor;
    }

    /// Patch a placeholder `Nop` at `pos` into a jump to `target`.
    pub(crate) fn patch_jmp(&mut self, pos: usize, target: u32) {
        self.code[pos] = match self.code[pos] {
            Instr::JmpFinally { .. } => Instr::JmpFinally { target },
            _ => Instr::Jmp { target },
        };
    }

    /// Point the conditional jumps at `positions` to `target`.
    pub(crate) fn patch_cond(&mut self, positions: &[usize], to: u32) {
        for &p in positions {
            match &mut self.code[p] {
                Instr::JmpFalse { target, .. }
                | Instr::JmpTrue { target, .. }
                | Instr::JmpNull { target, .. }
                | Instr::JmpNotNull { target, .. } => *target = to,
                i => unreachable!("no conditional jump: {i:?}"),
            }
        }
    }

    /// Take back the instruction emitted last, to which nothing jumps.
    pub(crate) fn drop_last(&mut self) {
        self.code.pop();
        if self.lines.last().map(|&(pc, _)| pc as usize) == Some(self.code.len()) {
            self.lines.pop();
        }
    }

    pub(crate) fn here(&self) -> u32 {
        self.code.len() as u32
    }

    /// php's this_guaranteed_exists: an instance method (or hook), whose
    /// CV 0 always holds the object.
    pub(crate) fn this_guaranteed(&self) -> bool {
        self.this_bound
    }

    /// The register of `$this` for a read (ZEND_FETCH_THIS): checked
    /// unless the object is guaranteed.
    pub(crate) fn this_reg(&mut self) -> Reg {
        let cv = self.cv(b"this");
        if !self.this_guaranteed() {
            self.emit(Instr::CheckThis { cv });
        }
        cv
    }

    pub(crate) fn cv(&mut self, var_name: &[u8]) -> Reg {
        if self.cvs_frozen && var_name == b"this" {
            self.uses_this = true;
        }
        if let Some(i) = self.cv_map.iter().position(|n| n == var_name) {
            return i as Reg;
        }
        debug_assert!(
            !self.cvs_frozen,
            "CV ${} was missed by the pre-pass (its slot would alias a temporary)",
            String::from_utf8_lossy(var_name)
        );
        let r = self.cv_map.len() as Reg;
        self.cv_map.push(var_name.to_vec());
        r
    }

    pub(crate) fn intern_name(&mut self, bytes: &[u8]) -> NIdx {
        if self.names.len() <= SHORT_POOL {
            if let Some(i) = self.names.iter().position(|n| n.as_bytes() == bytes) {
                return i as NIdx;
            }
            self.names.push(PhpStr::from_bytes(bytes));
            return self.names.len() as NIdx - 1;
        }
        let index = &mut self.name_index.0;
        if index.is_empty() {
            let known = self.names.iter().enumerate();
            index.extend(known.map(|(i, n)| (PoolKey::Str(n.clone()), i as u32)));
        }
        let name = PhpStr::from_bytes(bytes);
        let next = self.names.len() as u32;
        let i = *index.entry(PoolKey::Str(name.clone())).or_insert(next);
        if i == next {
            self.names.push(name);
        }
        i as NIdx
    }

    /// Intern an optional global-fallback name, or `NO_NAME` when there is none.
    pub(crate) fn intern_fallback(&mut self, fb: &Option<Vec<u8>>) -> NIdx {
        match fb {
            Some(f) => self.intern_name(f),
            None => rhp_bytecode::NO_NAME,
        }
    }

    /// The register holding the unresolved callee `name` (then `fallback`)
    /// of the call being compiled, emitting its `ResolveFunc` the first time.
    pub(crate) fn resolve_callee(
        &mut self,
        callee: &mut Option<Reg>,
        name: &[u8],
        fallback: &Option<Vec<u8>>,
    ) -> Reg {
        if let Some(r) = *callee {
            return r;
        }
        let dst = self.alloc_temp();
        let shown = self.intern_name(name);
        let name = self.intern_name(&name.to_ascii_lowercase());
        let fallback = self.intern_fallback(&fallback.as_ref().map(|f| f.to_ascii_lowercase()));
        self.emit(Instr::ResolveFunc {
            dst,
            name,
            fallback,
            shown,
        });
        *callee = Some(dst);
        dst
    }

    /// Resolve a first-class-callable's target function to a single name. An
    /// unqualified reference inside a namespace prefers the namespaced user
    /// function when one is declared, else the global name (builtins are
    /// global), returned with the namespaced name it fell back from.
    pub(crate) fn resolve_callable_name(&self, id: &Identifier) -> (Vec<u8>, Option<Vec<u8>>) {
        let (primary, fallback) = self.cx.resolve_name(id, NameKind::Func);
        match fallback {
            None => (primary, None),
            Some(global) => {
                if self.cx.sigs.contains_key(&primary.to_ascii_lowercase()) {
                    (primary, None)
                } else {
                    (global, Some(primary))
                }
            }
        }
    }

    /// After the code of the parameters, if there is any (`needed`).
    pub(crate) fn emit_create_generator(&mut self, line: u32, needed: bool) {
        if self.is_generator && needed {
            let was = std::mem::replace(&mut self.cur_line, line);
            self.emit(Instr::CreateGenerator);
            self.cur_line = was;
        }
    }

    /// Emit prologue code for non-constant parameter defaults (e.g.
    /// `$v = self::CONST`): for each, `JmpIfArg index -> after` skips the init when
    /// the argument was passed, else the default expression is evaluated into the
    /// param's CV (in the callee's scope, so `self::`/`static::` resolve).
    /// A typed parameter's default is then checked against its type
    /// (php's RECV_INIT), at the parameter's line.
    pub(crate) fn emit_param_defaults(
        &mut self,
        defs: &[crate::functions::ComputedDefault],
    ) -> Result<(), Thrown> {
        for &(index, cv, expr, param_line, typed) in defs {
            let jpos = self.code.len();
            self.emit(Instr::Nop); // JmpIfArg index -> after (patched)
            let cache = crate::constexpr::recv_init_cacheable(expr);
            let cpos = self.code.len();
            if cache.is_some() {
                self.emit(Instr::Nop); // RecvInitCached index -> check (patched)
            }
            let saved_line = self.cur_line;
            let start = self.here();
            self.in_const_decl = true;
            self.in_param_default = true;
            let t = self.compile_expr(expr);
            self.in_param_default = false;
            self.in_const_decl = false;
            self.cur_line = saved_line;
            if !self.cx.is_prelude {
                self.param_defaults.push(rhp_bytecode::ParamDefaultCode {
                    start,
                    end: self.here(),
                    line: param_line,
                    plain: matches!(expr, Expression::ConstantAccess(_)),
                });
            }
            let t = t?;
            self.emit(Instr::Mov { dst: cv, src: t });
            if let Some(strings) = cache {
                self.emit(Instr::RecvInitStore { index, strings });
                self.code[cpos] = Instr::RecvInitCached {
                    index,
                    target: self.here(),
                };
            }
            if typed {
                let saved = std::mem::replace(&mut self.cur_line, param_line);
                self.emit(Instr::RecvInitCheck { index });
                self.cur_line = saved;
            }
            let after = self.here();
            self.code[jpos] = Instr::JmpIfArg {
                index,
                target: after,
            };
            self.reset_temps();
        }
        Ok(())
    }

    pub(crate) fn intern_const(&mut self, v: Value) -> CIdx {
        if self.consts.len() <= SHORT_POOL {
            if let Some(i) = self.consts.iter().position(|c| const_eq(c, &v)) {
                return i as CIdx;
            }
            self.consts.push(v);
            return self.consts.len() as CIdx - 1;
        }
        let index = &mut self.const_index.0;
        if index.is_empty() {
            let known = self.consts.iter().enumerate();
            index.extend(known.filter_map(|(i, c)| Some((PoolKey::of(c)?, i as u32))));
        }
        let next = self.consts.len() as u32;
        let i = match PoolKey::of(&v) {
            Some(k) => *index.entry(k).or_insert(next),
            None => next,
        };
        if i == next {
            self.consts.push(v);
        }
        i as CIdx
    }
}
