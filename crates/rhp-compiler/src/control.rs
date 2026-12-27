//! Control-flow lowering: conditionals, loops, switch/match, try and jumps.

use crate::parse::cst::{
    Access, Expression, ForBody, ForeachBody, ForeachTarget, IfBody, Literal, Match, MatchArm,
    Statement, SwitchBody, SwitchCase, UnaryPrefixOperator, Variable, WhileBody,
};
use rhp_bytecode::{ClassRef, CmpKind, Instr, Pc, Reg, NO_PC};
use rhp_values::{Thrown, Value};

use crate::assign::{check_globals_write, globals_index};
use crate::builder::{LoopCtx, ProtoBuilder};
use crate::hints::hint_class_names;
use crate::oop::Sel;
use crate::util::{compile_error, is_this, reassign_this, strip_dollar};

impl ProtoBuilder<'_> {
    /// Compile a single statement or a colon-delimited statement sequence.
    fn compile_stmts<'a>(
        &mut self,
        stmts: impl Iterator<Item = &'a Statement<'a>>,
    ) -> Result<(), Thrown> {
        for s in stmts {
            self.compile_stmt(s)?;
        }
        Ok(())
    }

    pub(crate) fn compile_if(&mut self, i: &crate::parse::cst::If) -> Result<(), Thrown> {
        // Jumps to the end of the whole if/elseif/else chain, patched at the end.
        let mut end_jumps = Vec::new();

        // Emit one (condition, body) clause: returns nothing; leaves a JmpFalse
        // targeting the next clause's start. Like php, the last clause has
        // no jump to the end (declare(ticks) skips a tick right after one).
        macro_rules! clause {
            ($cond:expr, $last:expr, $body:block) => {{
                let jf = self.compile_cond($cond, false)?; // -> next clause
                $body
                if !$last {
                    end_jumps.push(self.code.len());
                    self.emit(Instr::Nop); // Jmp -> end
                }
                let next = self.here();
                self.patch_cond(&jf, next);
            }};
        }

        match &i.body {
            IfBody::Statement(b) => {
                let n = b.else_if_clauses.len();
                let has_else = b.else_clause.is_some();
                clause!(i.condition, n == 0 && !has_else, {
                    self.compile_stmt(b.statement)?;
                });
                for (k, c) in b.else_if_clauses.iter().enumerate() {
                    clause!(c.condition, k + 1 == n && !has_else, {
                        self.compile_stmt(c.statement)?;
                    });
                }
                if let Some(e) = &b.else_clause {
                    self.compile_stmt(e.statement)?;
                }
            }
            IfBody::ColonDelimited(b) => {
                let n = b.else_if_clauses.len();
                let has_else = b.else_clause.is_some();
                clause!(i.condition, n == 0 && !has_else, {
                    self.compile_stmts(b.statements.iter())?;
                });
                for (k, c) in b.else_if_clauses.iter().enumerate() {
                    clause!(c.condition, k + 1 == n && !has_else, {
                        self.compile_stmts(c.statements.iter())?;
                    });
                }
                if let Some(e) = &b.else_clause {
                    self.compile_stmts(e.statements.iter())?;
                }
            }
        }

        let end = self.here();
        for j in end_jumps {
            self.patch_jmp(j, end);
        }
        Ok(())
    }

    /// php compiles `while` and `for` with a jump to the condition at the
    /// bottom, and a jump checks for interrupts (a pending out-of-memory
    /// error is raised before the first iteration). The condition stays at
    /// the top here, behind a jump to it.
    fn emit_loop_entry(&mut self) {
        let next = self.here() + 1;
        self.emit(Instr::Jmp { target: next });
    }

    pub(crate) fn compile_while(&mut self, w: &crate::parse::cst::While) -> Result<(), Thrown> {
        self.emit_loop_entry();
        let top = self.here();
        let jf = self.compile_cond(w.condition, false)?; // -> end
        self.loops.push(self.loop_ctx(false));
        self.enter_goto_scope(false);
        match &w.body {
            WhileBody::Statement(s) => self.compile_stmt(s)?,
            WhileBody::ColonDelimited(b) => self.compile_stmts(b.statements.iter())?,
        }
        let ctx = self.loops.pop().unwrap();
        self.goto_scope.pop();
        self.emit(Instr::Jmp { target: top });
        let end = self.here();
        self.patch_cond(&jf, end);
        self.patch_all(ctx.break_jumps, end);
        self.patch_all(ctx.continue_jumps, top);
        Ok(())
    }

    pub(crate) fn compile_do_while(
        &mut self,
        d: &crate::parse::cst::DoWhile,
    ) -> Result<(), Thrown> {
        let top = self.here();
        self.loops.push(self.loop_ctx(false));
        self.enter_goto_scope(false);
        self.compile_stmt(d.statement)?;
        let ctx = self.loops.pop().unwrap();
        self.goto_scope.pop();
        let cont = self.here(); // continue -> re-test the condition
        let jt = self.compile_cond(d.condition, true)?;
        self.patch_cond(&jt, top);
        let end = self.here();
        self.patch_all(ctx.break_jumps, end);
        self.patch_all(ctx.continue_jumps, cont);
        Ok(())
    }

    /// An expression of a `for` whose value is not used: php frees it at once
    /// (zend_compile_expr_list and zend_do_free).
    fn compile_for_part(&mut self, e: &Expression) -> Result<(), Thrown> {
        use crate::parse::cst::AssignmentOperator as Op;
        let from = self.next_temp;
        self.compile_discarded(e)?;
        let owns = match crate::util::unparen(e) {
            // (The value of the others is no handle, and the loop's step.)
            Expression::Assignment(a) => {
                matches!(a.operator, Op::Assign(_) | Op::Coalesce(_)) && may_own(a.rhs)
            }
            e => may_own(e),
        };
        let to = self.next_temp;
        if owns && to > from {
            self.emit(Instr::ClearTemps { from, to });
        }
        Ok(())
    }

    pub(crate) fn compile_for(&mut self, f: &crate::parse::cst::For) -> Result<(), Thrown> {
        for e in f.initializations.iter() {
            self.compile_for_part(e)?;
        }
        self.emit_loop_entry();
        let top = self.here();
        // All conditions evaluated for side effects; the LAST controls the loop.
        let jf = if f.conditions.is_empty() {
            None
        } else {
            let mut exits = Vec::new();
            let n = f.conditions.len();
            for (i, e) in f.conditions.iter().enumerate() {
                if i + 1 < n {
                    self.compile_for_part(e)?;
                } else {
                    exits = self.compile_cond(e, false)?;
                }
            }
            Some(exits)
        };
        self.loops.push(self.loop_ctx(false));
        self.enter_goto_scope(false);
        match &f.body {
            ForBody::Statement(s) => self.compile_stmt(s)?,
            ForBody::ColonDelimited(b) => self.compile_stmts(b.statements.iter())?,
        }
        let ctx = self.loops.pop().unwrap();
        self.goto_scope.pop();
        let cont = self.here(); // continue -> increments
        for e in f.increments.iter() {
            self.compile_for_part(e)?;
        }
        self.emit(Instr::Jmp { target: top });
        let end = self.here();
        if let Some(jf) = jf {
            self.patch_cond(&jf, end);
        }
        self.patch_all(ctx.break_jumps, end);
        self.patch_all(ctx.continue_jumps, cont);
        Ok(())
    }

    pub(crate) fn compile_switch(&mut self, sw: &crate::parse::cst::Switch) -> Result<(), Thrown> {
        let subject = self.compile_expr(sw.expression)?;
        // Protect the subject register across the fall-through case bodies.
        let saved_floor = self.temp_floor;
        self.temp_floor = self.next_temp;

        let cases: Vec<&SwitchCase> = match &sw.body {
            SwitchBody::BraceDelimited(b) => b.cases.iter().collect(),
            SwitchBody::ColonDelimited(b) => b.cases.iter().collect(),
        };

        // zend_compile_switch's per-case checks.
        let mut has_default = false;
        for case in &cases {
            use crate::parse::cst::SwitchCaseSeparator;
            use mago_span::HasSpan;
            let (sep, is_default) = match case {
                SwitchCase::Expression(c) => (&c.separator, false),
                SwitchCase::Default(c) => (&c.separator, true),
            };
            let at = case.span().start.offset;
            if matches!(sep, SwitchCaseSeparator::SemiColon(_)) {
                self.cx.diag(
                    rhp_values::E_DEPRECATED,
                    at,
                    "Case statements followed by a semicolon (;) are deprecated, use a colon (:) instead".into(),
                );
            }
            if is_default {
                if has_default {
                    return Err(compile_error(
                        "Switch statements may only contain one default clause",
                        self.cx.line_of(at),
                    ));
                }
                has_default = true;
            }
        }
        // Dispatch: compare the subject against each case (loose ==), in order.
        let mut dispatch: Vec<(usize, usize, Reg)> = Vec::new(); // (case idx, jmp pos, cond reg)
        let mark = self.next_temp;
        for (idx, case) in cases.iter().enumerate() {
            self.reclaim_temps(mark);
            if let SwitchCase::Expression(c) = case {
                // The comparison is on the case's line (an undefined subject
                // warns there).
                use mago_span::HasSpan;
                let saved_line = self.cur_line;
                self.cur_line = self.cx.line_of(c.expression.span().start.offset);
                let cexpr = self.compile_expr(c.expression)?;
                let t = self.alloc_temp();
                self.emit(Instr::Cmp {
                    dst: t,
                    a: subject,
                    b: cexpr,
                    kind: CmpKind::Eq,
                    free: false,
                });
                self.free_operand(c.expression, cexpr);
                let pos = self.code.len();
                self.emit(Instr::Nop); // JmpTrue t -> case body
                self.cur_line = saved_line;
                dispatch.push((idx, pos, t));
            }
        }
        let default_idx = cases
            .iter()
            .position(|c| matches!(c, SwitchCase::Default(_)));
        let no_match_pos = self.code.len();
        self.emit(Instr::Nop); // Jmp -> default body or end

        // Case bodies in source order (fall-through: no jumps between them).
        self.loops.push(self.loop_ctx(true)); // switch is one break/continue level
        self.enter_goto_scope(false);
        let mut starts = vec![0u32; cases.len()];
        for (idx, case) in cases.iter().enumerate() {
            starts[idx] = self.here();
            match case {
                SwitchCase::Expression(c) => self.compile_stmts(c.statements.iter())?,
                SwitchCase::Default(c) => self.compile_stmts(c.statements.iter())?,
            }
        }
        let ctx = self.loops.pop().unwrap();
        self.goto_scope.pop();
        let end = self.here();

        for (idx, pos, cond) in dispatch {
            self.code[pos] = Instr::JmpTrue {
                cond,
                target: starts[idx],
            };
        }
        let no_match_target = default_idx.map(|i| starts[i]).unwrap_or(end);
        self.patch_jmp(no_match_pos, no_match_target);
        // In a switch, continue (level 1) behaves like break.
        self.patch_all(ctx.break_jumps, end);
        self.patch_all(ctx.continue_jumps, end);
        self.free_operand(sw.expression, subject);

        self.temp_floor = saved_floor;
        Ok(())
    }

    /// The FREE of a temporary its only reader is done with, where it may
    /// hold the last handle of an object: a `switch` or `match` subject after
    /// the bodies, a case's value after its comparison, the operand of
    /// `clone` or a cast, a class operand.
    pub(crate) fn free_operand(&mut self, e: &Expression, r: Reg) {
        if may_own(e) {
            self.free_receiver(e, r);
        }
    }

    /// The class operand `e` where php fetches the class first and frees the
    /// operand then: a static call, the right side of `instanceof`.
    pub(crate) fn class_of_temp(&mut self, e: &Expression, class: ClassRef) {
        if let ClassRef::Dynamic(reg) = class {
            if reg >= self.num_cvs && may_own(e) {
                self.emit(Instr::ClassOfTemp { reg });
            }
        }
    }

    /// The class before `::` of a property or constant (ZEND_FETCH_CLASS,
    /// which frees its operand).
    pub(crate) fn fetch_class_ref(&mut self, e: &Expression) -> Result<ClassRef, Thrown> {
        let class = self.class_ref(e)?;
        self.class_of_temp(e, class);
        Ok(class)
    }

    /// [`ProtoBuilder::free_operand`] for the operand of `expr::`.
    pub(crate) fn free_class_operand(&mut self, e: &Expression, class: ClassRef) {
        if let ClassRef::Dynamic(r) = class {
            self.free_operand(e, r);
        }
    }

    pub(crate) fn compile_foreach(
        &mut self,
        fe: &crate::parse::cst::Foreach,
    ) -> Result<(), Thrown> {
        // Resolve key + value targets. A value target may be a destructuring
        // pattern, which binds into a protected element register per iteration.
        // php compiles the iterated expression, then the value variable, then
        // the key variable: their CVs (so the global symbol table's and
        // get_defined_vars()'s order) are created in that order.
        let (key_expr, val_expr) = match &fe.target {
            ForeachTarget::Value(t) => (None, t.value),
            ForeachTarget::KeyValue(t) => (Some(t.key), t.value),
        };
        match key_expr {
            Some(Expression::UnaryPrefix(u))
                if matches!(u.operator, UnaryPrefixOperator::Reference(_)) =>
            {
                return Err(compile_error(
                    "Key element cannot be a reference",
                    self.cur_line,
                ));
            }
            Some(Expression::Array(_) | Expression::List(_) | Expression::LegacyArray(_)) => {
                return Err(compile_error(
                    "Cannot use list as key element",
                    self.cur_line,
                ));
            }
            _ => {}
        }
        let inner_val = match val_expr {
            Expression::UnaryPrefix(u)
                if matches!(u.operator, UnaryPrefixOperator::Reference(_)) =>
            {
                u.operand
            }
            e => e,
        };
        if is_this(inner_val) || key_expr.is_some_and(is_this) {
            return Err(reassign_this(self.cur_line));
        }
        check_globals_write(inner_val, self.cur_line)?;
        if let Some(k) = key_expr {
            check_globals_write(k, self.cur_line)?;
        }

        // By-reference foreach: `foreach ($a as &$v)` / `... as $k => &$v`,
        // or a pattern that binds a reference (`as [&$x, $y]`).
        let by_ref = match val_expr {
            Expression::UnaryPrefix(u) => {
                matches!(u.operator, UnaryPrefixOperator::Reference(_))
            }
            Expression::Array(a) => crate::assign::list_has_refs(a.elements.iter()),
            Expression::List(l) => crate::assign::list_has_refs(l.elements.iter()),
            _ => false,
        };

        if by_ref {
            // The source must be assignable so its elements can be referenced: a
            // simple variable uses its slot directly; a property / array-element /
            // static-property is promoted to a reference held in a temp (the VM's
            // `FeFetchRef` derefs an `arr_cv` that holds a `Ref`).
            let source = crate::util::unparen(fe.expression);
            self.check_no_builtin_result(source)?;
            let arr_cv = match source {
                Expression::Variable(Variable::Direct(sd)) => self.cv(strip_dollar(sd.name)),
                // Not writable (`C['a']`, `(new A)->b`): iterated by value.
                e if !crate::assign::can_write_to_variable(e) => self.compile_expr(e)?,
                Expression::ArrayAccess(_)
                | Expression::ArrayAppend(_)
                | Expression::Access(Access::Property(_))
                | Expression::Access(Access::StaticProperty(_)) => {
                    self.check_write_chain(source, false, self.cur_line)?;
                    let mut steps = Vec::new();
                    let root = self.collect_lvalue_steps(source, &mut steps)?;
                    self.emit_cursor(root, &steps);
                    let r = self.alloc_temp();
                    self.emit(Instr::MakeRefLval { dst: r });
                    r
                }
                // `$$name`: the variable of that name.
                Expression::Variable(_) => self.compile_ref_source(source)?,
                // Any other expression (a call, `new`, a literal …): php
                // iterates the temporary itself (FE_RESET_RW on a TMP) — a
                // by-ref generator / its elements are referenced in place.
                _ => self.compile_expr(source)?,
            };
            // `&$v` binds the variable; any other target gets the element's
            // reference through a temporary.
            let (val_cv, ref_target) = match val_expr {
                Expression::UnaryPrefix(u) => match u.operand {
                    Expression::Variable(Variable::Direct(d)) => {
                        (self.cv(strip_dollar(d.name)), None)
                    }
                    other => (self.alloc_temp(), Some(other)),
                },
                pattern => (self.alloc_temp(), Some(pattern)),
            };
            let (key_cv, key_target) = self.foreach_key_target(key_expr)?;
            // php assigns the key after the value target, which may use it
            let key_after = (ref_target.is_some() && key_target.is_none() && key_cv != Reg::MAX)
                .then_some(key_cv);
            let key_cv = if key_after.is_some() {
                self.alloc_temp()
            } else {
                key_cv
            };
            let pos_reg = self.alloc_temp();
            self.alloc_temp(); // pos_reg + 1: the iterator handle (see FeReset)
            let saved_floor = self.temp_floor;
            self.temp_floor = self.next_temp;

            let reset_pos = self.code.len();
            self.emit(Instr::Nop); // FeResetRef
            let fetch_label = self.here();
            let fetch_pos = self.code.len();
            self.emit(Instr::Nop); // FeFetchRef

            let prologue = self.next_temp;
            match ref_target {
                Some(Expression::Array(arr)) => {
                    self.destructure_into(arr.elements.iter(), val_cv, false)?
                }
                Some(Expression::List(lst)) => {
                    self.destructure_into(lst.elements.iter(), val_cv, true)?
                }
                Some(t) => {
                    self.assign_ref_to(t, val_cv)?;
                }
                None => {}
            }
            if let Some(cv) = key_after {
                self.emit(Instr::Assign { cv, src: key_cv });
            }
            if let Some(k) = key_target {
                self.store_to_target(k, key_cv)?;
            }
            if ref_target.is_some() {
                // FE_FETCH_RW's result and the pattern's fetches are freed
                // once bound.
                self.emit(Instr::ClearTemps {
                    from: val_cv,
                    to: val_cv + 1,
                });
                if self.next_temp > prologue {
                    self.emit(Instr::ClearTemps {
                        from: prologue,
                        to: self.next_temp,
                    });
                }
            }

            let free = Instr::FeFree {
                arr: arr_cv,
                pos_reg,
                by_ref: true,
                clear_arr: arr_cv >= self.num_cvs,
                end: NO_PC,
            };
            self.loops.push(LoopCtx {
                free: Some(free),
                ..self.loop_ctx(false)
            });

            self.enter_goto_scope(false);
            self.loops.last_mut().unwrap().scope = *self.goto_scope.last().unwrap();
            match &fe.body {
                ForeachBody::Statement(s) => self.compile_stmt(s)?,
                ForeachBody::ColonDelimited(b) => self.compile_stmts(b.statements.iter())?,
            }
            let ctx = self.loops.pop().unwrap();
            self.goto_scope.pop();
            self.emit(Instr::Jmp {
                target: fetch_label,
            });
            let end = self.here();
            self.code[reset_pos] = Instr::FeResetRef {
                arr_cv,
                pos_reg,
                end,
            };
            self.code[fetch_pos] = Instr::FeFetchRef {
                arr_cv,
                pos_reg,
                key_cv,
                val_cv,
                end,
            };
            self.patch_all(ctx.break_jumps, end);
            self.patch_all(ctx.continue_jumps, fetch_label);
            self.temp_floor = saved_floor;
            // FE_FREE: the iterator, and an iterated temporary (a reference
            // to `$a['k']` / `$o->p`, or a value), go away with the loop.
            self.close_loop_frees(&ctx.free_sites, ctx.scope, end);
            self.emit(free);
            return Ok(());
        }

        self.alloc_temp(); // (for arr_reg - 1, see FeReset)
        let from = self.next_temp;
        let saved_hw = std::mem::replace(&mut self.high_water, from);
        let src = self.compile_expr(fe.expression)?;
        // What the expression's other temporaries hold (a nested literal's
        // elements) does not outlive it.
        let to = self.high_water;
        self.high_water = saved_hw.max(to);
        for (from, to) in [
            (from, to.min(src.max(from))),
            (from.max(src.saturating_add(1)), to),
        ] {
            if from < to {
                self.emit(Instr::ClearTemps { from, to });
            }
        }
        // FE_RESET_R moves a temporary into the loop variable: the loop
        // holds the only copy, freed by FE_FREE.
        let arr_reg = if src >= from.max(self.num_cvs) {
            src
        } else {
            self.alloc_temp()
        };
        let pos_reg = self.alloc_temp();
        self.alloc_temp(); // pos_reg + 1: the iterator handle (see FeReset)

        let (val_cv, val_pattern): (Reg, Option<&Expression>) = match val_expr {
            Expression::Variable(Variable::Direct(d)) => (self.cv(strip_dollar(d.name)), None),
            // Destructuring, `$$n`, `$a[k]`, `$o->p`: fetch into a temporary
            // and store it like a list() element.
            _ => (self.alloc_temp(), Some(val_expr)),
        };
        // The key variable is created after the value variable, as php does
        // (observable in the order of `$GLOBALS`).
        let (key_cv, key_target) = self.foreach_key_target(key_expr)?;
        // php stores the value target before assigning the key, so a key
        // variable used inside the target (`$k => $$k`) is the previous one.
        let (fetch_key, key_after) =
            if val_pattern.is_some() && key_cv != Reg::MAX && key_target.is_none() {
                (self.alloc_temp(), Some(key_cv))
            } else {
                (key_cv, None)
            };

        let saved_floor = self.temp_floor;
        self.temp_floor = self.next_temp; // protect iterator + element regs across the body

        let reset_pos = self.code.len();
        self.emit(Instr::Nop); // FeReset (needs end)
        let fetch_label = self.here();
        let fetch_pos = self.code.len();
        self.emit(Instr::Nop); // FeFetch (needs end)

        let prologue = self.next_temp;
        let saved_hw = std::mem::replace(&mut self.high_water, prologue);
        // Destructure the fetched element into the pattern, if any.
        if let Some(pattern) = val_pattern {
            match pattern {
                Expression::Array(arr) => {
                    self.destructure_into(arr.elements.iter(), val_cv, false)?
                }
                Expression::List(lst) => {
                    self.destructure_into(lst.elements.iter(), val_cv, true)?
                }
                other => self.store_to_target(other, val_cv)?,
            }
        }
        if let Some(cv) = key_after {
            self.emit(Instr::Assign { cv, src: fetch_key });
        }
        if let Some(k) = key_target {
            self.store_to_target(k, fetch_key)?;
        }
        if val_pattern.is_some() {
            // The fetched element and what the pattern read are freed once
            // stored.
            let to = self.high_water;
            for (from, to) in [(val_cv, val_cv + 1), (prologue, to)] {
                if from < to {
                    self.emit(Instr::ClearTemps { from, to });
                }
            }
        }
        self.high_water = self.high_water.max(saved_hw);

        let free = Instr::FeFree {
            arr: arr_reg,
            pos_reg,
            by_ref: false,
            clear_arr: true,
            end: NO_PC,
        };
        self.loops.push(LoopCtx {
            free: Some(free),
            ..self.loop_ctx(false)
        });

        self.enter_goto_scope(false);
        self.loops.last_mut().unwrap().scope = *self.goto_scope.last().unwrap();
        match &fe.body {
            ForeachBody::Statement(s) => self.compile_stmt(s)?,
            ForeachBody::ColonDelimited(b) => self.compile_stmts(b.statements.iter())?,
        }
        let ctx = self.loops.pop().unwrap();
        self.goto_scope.pop();
        self.emit(Instr::Jmp {
            target: fetch_label,
        });
        let end = self.here();
        self.code[reset_pos] = Instr::FeReset {
            arr_reg,
            pos_reg,
            src,
            end,
            delegate: false,
        };
        self.code[fetch_pos] = Instr::FeFetch {
            arr_reg,
            pos_reg,
            key_cv: fetch_key,
            val_cv,
            end,
        };
        self.close_loop_frees(&ctx.free_sites, ctx.scope, end);
        self.patch_all(ctx.break_jumps, end);
        self.patch_all(ctx.continue_jumps, fetch_label);
        self.temp_floor = saved_floor;
        self.emit(free);
        Ok(())
    }

    /// Point the FE_FREEs that jumps out of a closing foreach emitted at its
    /// end (the FE_FREE at `end`).
    fn close_loop_frees(&mut self, sites: &[usize], scope: u32, end: Pc) {
        let set = |i: &mut Instr| {
            if let Instr::FeFree { end: e, .. } = i {
                *e = end;
            }
        };
        for &at in sites {
            set(&mut self.code[at]);
        }
        for f in self.goto_frees.iter_mut().filter(|f| f.3 == scope) {
            set(&mut f.2);
        }
    }

    /// Emit the FE_FREE of the open loop `idx` for a jump out of it.
    fn emit_jump_free(&mut self, idx: usize) {
        if let Some(f) = self.loops[idx].free {
            let at = self.code.len();
            self.emit(f);
            self.loops[idx].free_sites.push(at);
        }
    }

    /// FE_FREE for the enclosing foreach loops a `return` leaves, innermost
    /// first (zend_handle_loops_and_finally). Only those inside the
    /// innermost try with a finally: php frees the outer ones after that
    /// finally ran; here they go with the frame.
    pub(crate) fn emit_loop_frees(&mut self) {
        for idx in (0..self.loops.len()).rev() {
            if self.loops[idx].finally_depth < self.finally_rets.len() {
                break;
            }
            self.emit_jump_free(idx);
        }
    }

    /// Placeholders for the FE_FREEs a `goto` at `goto_pos` may need; the
    /// ones for loops it leaves are filled in when it is resolved.
    pub(crate) fn emit_goto_frees(&mut self, goto_pos: usize) {
        let depth = self.finally_rets.len();
        let frees: Vec<(Instr, u32)> = self
            .loops
            .iter()
            .rev()
            .take_while(|l| l.finally_depth >= depth)
            .filter_map(|l| l.free.map(|f| (f, l.scope)))
            .collect();
        for (f, sid) in frees {
            let at = self.code.len();
            self.emit(Instr::Nop);
            self.goto_frees.push((goto_pos, at, f, sid));
        }
    }

    /// The register a foreach key lands in: the variable, or a temporary
    /// stored into the key target (`$o->p`, `$a[k]`) after the value.
    fn foreach_key_target<'e>(
        &mut self,
        key: Option<&'e Expression<'e>>,
    ) -> Result<(Reg, Option<&'e Expression<'e>>), Thrown> {
        match key {
            None => Ok((Reg::MAX, None)),
            Some(Expression::Variable(Variable::Direct(d))) => {
                Ok((self.cv(strip_dollar(d.name)), None))
            }
            Some(k) => Ok((self.alloc_temp(), Some(k))),
        }
    }

    pub(crate) fn compile_unset(&mut self, u: &crate::parse::cst::Unset) -> Result<(), Thrown> {
        for v in u.values.iter() {
            self.ensure_writable(v, self.cur_line)?;
            if matches!(v, Expression::ArrayAppend(ap) if crate::assign::is_globals_var(ap.array)) {
                return Err(compile_error("Cannot use [] for unsetting", self.cur_line));
            }
            check_globals_write(v, self.cur_line)?;
            if is_this(v) {
                return Err(compile_error("Cannot unset $this", self.cur_line));
            }
            self.check_write_chain(v, true, self.cur_line)?;
            match v {
                Expression::Variable(Variable::Direct(d)) => {
                    let cv = self.cv(strip_dollar(d.name));
                    self.emit(Instr::UnsetCv { cv });
                }
                Expression::Variable(var) => {
                    let name = self.var_name_reg(var)?;
                    self.emit(Instr::UnsetVarVar { name });
                }
                Expression::ArrayAccess(_) if globals_index(v).is_some() => {
                    let name = self.compile_expr(globals_index(v).unwrap())?;
                    self.emit(Instr::UnsetGlobal { name });
                }
                Expression::ArrayAccess(_) => {
                    let mut steps = Vec::new();
                    let root = self.collect_lvalue_steps(v, &mut steps)?;
                    self.emit_cursor_mode(root, &steps, crate::assign::LvalMode::Unset);
                    self.emit(Instr::UnsetLval);
                    self.free_write_path(crate::assign::path_root(v), &root, &steps, None);
                }
                // `unset($o->prop)`: remove a declared property, else `__unset`.
                Expression::Access(Access::Property(pa)) => {
                    let obj = self.compile_unset_object(pa.object)?;
                    match self.compile_prop_selector(&pa.property)? {
                        Sel::Static(name) => self.emit(Instr::UnsetProp { obj, name }),
                        Sel::Dyn(name) => self.emit(Instr::UnsetPropDyn { obj, name }),
                    }
                }
                Expression::Access(Access::StaticProperty(spa)) => {
                    let class = self.fetch_class_ref(spa.class)?;
                    let name = match self.static_prop_sel(&spa.property)? {
                        Sel::Dyn(r) => r,
                        Sel::Static(n) => {
                            let r = self.alloc_temp();
                            let k = self.intern_const(rhp_values::Value::Str(
                                self.names[n as usize].clone(),
                            ));
                            self.emit(Instr::LoadConst { dst: r, k });
                            r
                        }
                    };
                    self.emit(Instr::UnsetStaticProp { class, name });
                }
                _ => {
                    return Err(Thrown::unsupported(
                        "unset target",
                        "only variables, array elements, and properties",
                    ))
                }
            }
            self.tick_item(v);
        }
        Ok(())
    }

    pub(crate) fn compile_try(&mut self, t: &crate::parse::cst::Try) -> Result<(), Thrown> {
        use rhp_bytecode::{CatchArm, ExRegion};
        let has_finally = t.finally_clause.is_some();
        if !has_finally && t.catch_clauses.is_empty() {
            use mago_span::HasSpan;
            let line = self.cx.line_of(t.span().start.offset);
            return Err(compile_error(
                "Cannot use try without catch or finally",
                line,
            ));
        }
        if has_finally {
            self.finally_rets.push(Vec::new());
            self.finally_breaks.push(Vec::new());
            // A label right before the try is outside it: a `goto` to it
            // from the body leaves the try (and runs the finally).
            let here = self.here();
            if self.labels.values().any(|(pc, _)| *pc == here) {
                self.emit(Instr::Nop);
            }
        }
        let try_start = self.here();
        let temps = self.next_temp;
        self.compile_stmts(t.block.statements.iter())?;
        let try_end = self.here();
        // Normal completion jumps past the catch bodies to finally/after.
        let norm_jmp = self.code.len();
        self.emit(Instr::Nop);

        let mut catch_arms = Vec::new();
        let mut end_jumps = vec![norm_jmp];
        let n_catches = t.catch_clauses.len();
        for (ci, clause) in t.catch_clauses.iter().enumerate() {
            let target = self.here();
            let classes = hint_class_names(self.cx, &clause.hint)?;
            if clause
                .variable
                .as_ref()
                .is_some_and(|v| strip_dollar(v.name) == b"this")
            {
                use mago_span::HasSpan;
                return Err(reassign_this(self.cx.line_of(clause.span().start.offset)));
            }
            let var_reg = clause
                .variable
                .as_ref()
                .map(|v| self.cv(strip_dollar(v.name)));
            if var_reg.is_some() {
                // The catch line: a typed reference refusing the exception
                // throws from here.
                use mago_span::HasSpan;
                self.cur_line = self.cx.line_of(clause.span().start.offset);
                self.emit(Instr::Nop);
            }
            self.compile_stmts(clause.block.statements.iter())?;
            // As in php, the last catch without a finally falls through.
            if ci + 1 < n_catches || has_finally {
                let j = self.code.len();
                self.emit(Instr::Nop);
                end_jumps.push(j);
            }
            catch_arms.push(CatchArm {
                classes,
                var_reg,
                target,
            });
        }

        let catches_end = self.here();
        let mut finally_end = 0;
        let mut breaks = Vec::new();
        let finally_pc = if let Some(fin) = &t.finally_clause {
            // Stop routing returns into THIS finally while compiling its body.
            let pending_rets = self.finally_rets.pop().unwrap();
            breaks = self.finally_breaks.pop().unwrap();
            let fpc = self.here();
            self.enter_goto_scope(true);
            self.compile_stmts(fin.block.statements.iter())?;
            self.goto_scope.pop();
            finally_end = self.here();
            self.emit(Instr::FinallyEnd);
            // Patch `return`s that crossed out of try/catch to enter the finally.
            for pos in pending_rets {
                self.code[pos] = Instr::Jmp { target: fpc };
            }
            Some(fpc)
        } else {
            None
        };

        let after = self.here();
        let norm_target = finally_pc.unwrap_or(after);
        for j in end_jumps {
            self.patch_jmp(j, norm_target);
        }
        self.emit_break_throughs(breaks);

        let has_catches = !catch_arms.is_empty();
        self.exception_table.push(ExRegion {
            start: try_start,
            end: try_end,
            catches: catch_arms,
            finally: finally_pc,
            finally_end,
            temps,
        });
        // An exception escaping a catch body still runs the finally.
        if finally_pc.is_some() && has_catches {
            self.exception_table.push(ExRegion {
                start: try_end,
                end: catches_end,
                catches: Vec::new(),
                finally: finally_pc,
                finally_end,
                temps,
            });
        }
        Ok(())
    }

    /// zend_compile_break_continue: the level must be a positive integer
    /// literal within the enclosing loops (compile errors otherwise).
    pub(crate) fn compile_break_continue(
        &mut self,
        level: Option<&Expression>,
        is_break: bool,
        offset: u32,
    ) -> Result<(), Thrown> {
        let kw = if is_break { "break" } else { "continue" };
        let line = self.cx.line_of(offset);
        let mut lit = level;
        while let Some(Expression::Parenthesized(p)) = lit {
            lit = Some(p.expression);
        }
        let n: u64 = match lit {
            None => 1,
            Some(Expression::Literal(Literal::Integer(i))) => match i.value {
                Some(v) if v >= 1 && v <= i64::MAX as u64 => v,
                _ => {
                    return Err(compile_error(
                        format!("'{kw}' operator accepts only positive integers"),
                        line,
                    ))
                }
            },
            Some(Expression::Literal(_)) => {
                return Err(compile_error(
                    format!("'{kw}' operator accepts only positive integers"),
                    line,
                ))
            }
            Some(_) => {
                return Err(compile_error(
                    format!("'{kw}' operator with non-integer operand is no longer supported"),
                    line,
                ))
            }
        };
        if self.loops.is_empty() {
            return Err(compile_error(
                format!("'{kw}' not in the 'loop' or 'switch' context"),
                line,
            ));
        }
        if (self.loops.len() as u64) < n {
            let s = if n == 1 { "" } else { "s" };
            return Err(compile_error(format!("Cannot '{kw}' {n} level{s}"), line));
        }
        let n = n as usize;
        let target = &self.loops[self.loops.len() - n];
        if target.finally_bodies < self.finally_bodies() {
            // pass_two's zend_check_finally_breakout.
            return Err(compile_error(
                "jump out of a finally block is disallowed",
                line,
            ));
        }
        if !is_break && target.is_switch {
            let outer = self.loops.len() > n;
            let msg = match (n, outer) {
                (1, false) => "\"continue\" targeting switch is equivalent to \"break\"".to_string(),
                (1, true) => "\"continue\" targeting switch is equivalent to \"break\". Did you mean to use \"continue 2\"?".to_string(),
                (n, false) => format!("\"continue {n}\" targeting switch is equivalent to \"break {n}\""),
                (n, true) => format!(
                    "\"continue {n}\" targeting switch is equivalent to \"break {n}\". Did you mean to use \"continue {}\"?",
                    n + 1
                ),
            };
            self.cx.diag(rhp_values::E_WARNING, offset, msg);
        }
        let idx = self.loops.len() - n;
        // The inner loops this leaves free their temps (FE_FREE).
        // (Loops outside the innermost try with a finally are not freed
        // here; see emit_loop_frees.)
        for i in (idx + 1..self.loops.len()).rev() {
            if self.loops[i].finally_depth < self.finally_rets.len() {
                break;
            }
            self.emit_jump_free(i);
        }
        self.emit_loop_jump(idx, is_break, line);
        Ok(())
    }

    /// The jump of a `break`/`continue` to loop `idx`, after the frees of
    /// the loops inside the innermost try with a finally: through that
    /// finally when there is one. When loops outside it need freeing too,
    /// the jump goes to code after the try statement that frees them and
    /// goes on (`compile_try`), as php's zend_handle_loops_and_finally
    /// interleaves FAST_CALLs and FE_FREEs.
    fn emit_loop_jump(&mut self, idx: usize, is_break: bool, line: u32) {
        let pos = self.code.len();
        let depth = self.finally_rets.len();
        if depth > self.loops[idx].finally_depth {
            self.emit(Instr::JmpFinally { target: 0 }); // patched later
            let frees_outside = self.loops[idx + 1..]
                .iter()
                .any(|l| l.finally_depth < depth && l.free.is_some());
            if frees_outside {
                self.finally_breaks[depth - 1].push(crate::builder::BreakThrough {
                    pos,
                    loop_idx: idx,
                    is_break,
                    line,
                });
                return;
            }
        } else {
            self.emit(Instr::Nop); // patched to Jmp at loop close
        }
        if is_break {
            self.loops[idx].break_jumps.push(pos);
        } else {
            self.loops[idx].continue_jumps.push(pos);
        }
    }

    /// After a try statement whose finally `breaks` jumped through: per
    /// jump, free the loops between this finally and the next one out (or
    /// the target loop), then go on.
    fn emit_break_throughs(&mut self, breaks: Vec<crate::builder::BreakThrough>) {
        if breaks.is_empty() {
            return;
        }
        let over = self.code.len();
        self.emit(Instr::Nop); // Jmp past the stubs
        let saved_line = self.cur_line;
        for b in breaks {
            let stub = self.here();
            self.patch_jmp(b.pos, stub);
            self.cur_line = b.line;
            for i in (b.loop_idx + 1..self.loops.len()).rev() {
                if self.loops[i].finally_depth < self.finally_rets.len() {
                    break;
                }
                self.emit_jump_free(i);
            }
            self.emit_loop_jump(b.loop_idx, b.is_break, b.line);
        }
        self.cur_line = saved_line;
        let after = self.here();
        self.patch_jmp(over, after);
    }

    fn patch_all(&mut self, positions: Vec<usize>, target: u32) {
        for p in positions {
            self.patch_jmp(p, target);
        }
    }

    /// zend_compile_match's jump table (ZEND_MATCH): two or more conditions,
    /// every one a constant int or string.
    fn match_uses_jumptable(&self, arms: &[&MatchArm]) -> bool {
        let mut n = 0;
        for arm in arms {
            if let MatchArm::Expression(a) = arm {
                for cond in a.conditions.iter() {
                    match crate::fold::fold_const(self.cx, cond) {
                        Ok(Value::Int(_) | Value::Str(_)) => n += 1,
                        _ => return false,
                    }
                }
            }
        }
        n >= 2
    }

    pub(crate) fn compile_match(&mut self, m: &Match) -> Result<Reg, Thrown> {
        let subject = self.compile_expr(m.expression)?;
        let dst = self.alloc_temp();
        let arms: Vec<&MatchArm> = m.arms.iter().collect();
        let mut has_default = false;
        for arm in &arms {
            if let MatchArm::Default(d) = arm {
                if has_default {
                    use mago_span::HasSpan;
                    return Err(compile_error(
                        "Match expressions may only contain one default arm",
                        self.cx.line_of(d.span().start.offset),
                    ));
                }
                has_default = true;
            }
        }

        // php reads the subject once when it uses a jump table, else in each
        // comparison: an undefined variable warns that many times.
        let subject = if subject < self.num_cvs && self.match_uses_jumptable(&arms) {
            self.emit(Instr::CheckCv { cv: subject });
            let t = self.alloc_temp();
            self.emit(Instr::MovIs {
                dst: t,
                src: subject,
            });
            t
        } else {
            subject
        };
        // can_match_use_jumptable folds the conditions, up to the first that
        // is no int or string: a folded one has the subject's line.
        let subject_line = self.cur_line;
        let mut folding = true;
        // Dispatch: strict === against each arm condition, in order.
        let mut dispatch: Vec<(usize, usize, Reg)> = Vec::new();
        let mut default_idx = None;
        let mark = self.next_temp;
        for (idx, arm) in arms.iter().enumerate() {
            match arm {
                MatchArm::Expression(a) => {
                    for cond in a.conditions.iter() {
                        self.reclaim_temps(mark);
                        let c = self.compile_expr(cond)?;
                        if folding {
                            let known = match cond {
                                Expression::ConstantAccess(ca) => {
                                    crate::fold::ct_constant(self.cx, &ca.name)
                                }
                                _ => crate::fold::fold_const(self.cx, cond).ok(),
                            };
                            let folded = match cond {
                                Expression::Literal(l) => {
                                    use crate::parse::cst::Literal as L;
                                    matches!(l, L::True(_) | L::False(_) | L::Null(_))
                                }
                                _ => known.is_some(),
                            };
                            if folded {
                                self.cur_line = subject_line;
                            }
                            folding = matches!(known, Some(Value::Int(_) | Value::Str(_)));
                        }
                        let t = self.alloc_temp();
                        self.emit(Instr::Cmp {
                            dst: t,
                            a: subject,
                            b: c,
                            kind: CmpKind::Identical,
                            free: false,
                        });
                        self.free_operand(cond, c);
                        let pos = self.code.len();
                        self.emit(Instr::Nop); // JmpTrue t -> arm body
                        dispatch.push((idx, pos, t));
                    }
                }
                MatchArm::Default(_) => default_idx = Some(idx),
            }
        }
        let no_match_pos = self.code.len();
        self.emit(Instr::Nop); // Jmp -> default arm or throw

        // Arm bodies.
        let mut starts = vec![0u32; arms.len()];
        let mut end_jumps = Vec::new();
        for (idx, arm) in arms.iter().enumerate() {
            starts[idx] = self.here();
            self.reclaim_temps(mark);
            let e = match arm {
                MatchArm::Expression(a) => a.expression,
                MatchArm::Default(a) => a.expression,
            };
            let r = self.compile_expr(e)?;
            self.mov_branch(dst, r);
            end_jumps.push(self.code.len());
            self.emit(Instr::Nop); // Jmp -> end
        }
        let throw_label = self.here();
        self.emit(Instr::ThrowMatchError { subject });
        let end = self.here();

        for (idx, pos, cond) in dispatch {
            self.code[pos] = Instr::JmpTrue {
                cond,
                target: starts[idx],
            };
        }
        let nm_target = default_idx.map(|i| starts[i]).unwrap_or(throw_label);
        self.patch_jmp(no_match_pos, nm_target);
        for j in end_jumps {
            self.patch_jmp(j, end);
        }
        self.free_operand(m.expression, subject);
        Ok(dst)
    }
}

/// Whether the value of `e`, in a temporary, can be a handle that something
/// else lets go of before the temporary is written again, or never held.
pub(crate) fn may_own(e: &Expression) -> bool {
    use crate::parse::cst::{Access, BinaryOperator, UnaryPrefixOperator, Variable};
    match crate::util::unparen(e) {
        Expression::Binary(b) => matches!(b.operator, BinaryOperator::NullCoalesce(_)),
        Expression::Access(a) => !matches!(a, Access::ClassConstant(_)),
        Expression::Variable(v) => !matches!(v, Variable::Direct(_)),
        Expression::UnaryPrefix(u) => matches!(
            u.operator,
            UnaryPrefixOperator::ErrorControl(_)
                | UnaryPrefixOperator::ArrayCast(..)
                | UnaryPrefixOperator::ObjectCast(..)
        ),
        e => owns(e),
    }
}

fn owns(e: &Expression) -> bool {
    matches!(
        e,
        Expression::Call(_)
            | Expression::Instantiation(_)
            | Expression::AnonymousClass(_)
            | Expression::Assignment(_)
            | Expression::Conditional(_)
            | Expression::Match(_)
            | Expression::Clone(_)
            | Expression::Pipe(_)
            | Expression::ArrayAccess(_)
            | Expression::Array(_)
            | Expression::LegacyArray(_)
            | Expression::Closure(_)
            | Expression::ArrowFunction(_)
            | Expression::PartialApplication(_)
    )
}
