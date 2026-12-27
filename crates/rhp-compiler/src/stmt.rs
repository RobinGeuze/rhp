//! Statement lowering.

use crate::parse::cst::{Access, ClassLikeConstantSelector, Expression, Statement, Variable};
use rhp_bytecode::{ClassProto, Instr, Reg};
use rhp_values::{Thrown, Value};

use crate::builder::ProtoBuilder;
use crate::decl::{compile_class, compile_enum, compile_interface, compile_trait};
use crate::fold::{fold_const, fold_const_with};
use crate::functions::compile_function;
use crate::names::{identifier_raw, join_ns};
use crate::util::{compile_error, strip_dollar};

impl ProtoBuilder<'_> {
    /// zend_eval_const_expr of a static variable's initializer: `None` when
    /// it needs the run time.
    fn static_init(&self, e: &Expression) -> Option<Value> {
        let leaf = |e: &Expression| match e {
            Expression::ConstantAccess(ca) => self.ct_constant(&ca.name),
            Expression::Access(a @ Access::ClassConstant(c)) => {
                let class = crate::util::unparen(c.class);
                let is_self = match class {
                    Expression::Self_(_) => true,
                    Expression::Identifier(id) => identifier_raw(id).eq_ignore_ascii_case(b"self"),
                    _ => false,
                };
                if is_self && !self.scope_known() {
                    return None;
                }
                let named = |id: &str| matches!(&c.constant, ClassLikeConstantSelector::Identifier(i) if i.value.eq_ignore_ascii_case(id.as_bytes()));
                if is_self && named("class") {
                    let scope = self.cx.class_scope.borrow();
                    return scope.as_ref().map(|s| Value::str(&s.name[..]));
                }
                crate::fold::class_name_const(self.cx, a)
                    .or_else(|| crate::decl::own_class_const(self.cx, e))
            }
            _ => None,
        };
        fold_const_with(self.cx, e, &leaf).ok()
    }

    /// Record a nested class declaration and emit its `DeclareClass`.
    fn emit_cond_class(&mut self, proto: ClassProto) {
        self.cur_line = proto.decl_line;
        let class_idx = self.cx.add_cond_class(proto);
        self.emit(Instr::DeclareClass { class_idx });
    }

    pub(crate) fn compile_stmt(&mut self, stmt: &Statement) -> Result<(), Thrown> {
        use mago_span::HasSpan;
        if matches!(
            stmt,
            Statement::Class(_)
                | Statement::Interface(_)
                | Statement::Trait(_)
                | Statement::Enum(_)
        ) && self.cx.class_scope.borrow().is_some()
        {
            return Err(compile_error(
                "Class declarations may not be nested",
                self.cx.line_of(stmt.span().start.offset),
            ));
        }
        self.compile_stmt_inner(stmt)
            .map_err(|e| self.cx.locate(e, stmt.span().start.offset))?;
        if !self.cx.ticks.is_empty() {
            self.emit_tick(stmt);
        }
        Ok(())
    }

    /// zend_emit_tick after a statement compiled under `declare(ticks)`:
    /// not for an empty statement, a statement list, a label or a plain or
    /// reference assignment, nor right after another tick.
    fn emit_tick(&mut self, stmt: &Statement) {
        use mago_span::HasSpan;
        if matches!(
            stmt,
            Statement::OpeningTag(_)
                | Statement::ClosingTag(_)
                | Statement::Noop(_)
                | Statement::Block(_)
                | Statement::Label(_)
        ) || is_plain_assignment(stmt)
        {
            return;
        }
        self.tick_at(stmt.span().end.offset);
    }

    /// The tick for code ending at `end`, if ticks are on there.
    fn tick_at(&mut self, end: u32) {
        let n = self.cx.ticks_at(end);
        if n != 0 && !matches!(self.code.last(), Some(Instr::Ticks { .. })) {
            self.emit(Instr::Ticks { n });
        }
    }

    /// echo, global, static and unset lists are statement lists in php:
    /// each item is a statement of its own, ticked after it.
    pub(crate) fn tick_item(&mut self, item: &impl mago_span::HasSpan) {
        if !self.cx.ticks.is_empty() {
            self.tick_at(item.span().end.offset);
        }
    }

    fn compile_stmt_inner(&mut self, stmt: &Statement) -> Result<(), Thrown> {
        use mago_span::HasSpan;
        self.cur_line = self.cx.line_of(stmt.span().start.offset);
        match stmt {
            Statement::OpeningTag(_) | Statement::ClosingTag(_) | Statement::Noop(_) => {}
            Statement::Inline(inline) => {
                if inline.kind.is_text() {
                    let text = self
                        .cx
                        .strip_close_tag_newline(inline.span().start.offset, inline.value);
                    // php's `?>` token includes the newline: the HTML after
                    // it starts on the next line.
                    let skipped = inline.value.len() - text.len();
                    if skipped > 0 {
                        self.cur_line =
                            self.cx.line_of(inline.span().start.offset + skipped as u32);
                    }
                    if !text.is_empty() {
                        let k = self.intern_const(Value::str(text));
                        self.emit(Instr::EchoConst { k });
                    }
                }
            }
            Statement::Echo(e) => {
                for v in e.values.iter() {
                    let r = self.compile_expr(v)?;
                    self.emit_after(v, Instr::Echo { src: r });
                    self.tick_item(v);
                }
            }
            Statement::EchoTag(e) => {
                for v in e.values.iter() {
                    let r = self.compile_expr(v)?;
                    self.emit_after(v, Instr::Echo { src: r });
                    self.tick_item(v);
                }
            }
            Statement::Expression(s) => {
                // Track the temporaries this statement touches so they can be
                // released at its end (php frees an expression's temporaries,
                // running destructors, before the next statement).
                let from = self.next_temp;
                let saved_hw = self.high_water;
                self.high_water = self.next_temp;
                self.result_unused = matches!(s.expression, Expression::Assignment(_));
                self.call_result_unused = matches!(
                    s.expression,
                    Expression::Call(crate::parse::cst::Call::Function(_))
                );
                let r = self.compile_discarded(s.expression);
                self.call_result_unused = false;
                self.result_unused = false;
                r?;
                let to = self.high_water;
                self.high_water = saved_hw.max(to);
                if to > from {
                    self.emit(Instr::ClearTemps { from, to });
                }
            }
            Statement::Block(b) => {
                for s in b.statements.iter() {
                    self.compile_stmt(s)?;
                }
            }
            Statement::HaltCompiler(_) => self.emit(Instr::Halt),
            // A function reached here is NOT a hoisted file-top-level declaration
            // (the {main} loop skips those) — it is nested in control flow or a
            // function body, so declare it at runtime (php conditional functions).
            Statement::Function(f) => {
                let proto = compile_function(self.cx, f)?;
                let idx = self.cx.add_closure(proto);
                self.emit(Instr::DeclareFunc { idx });
            }
            // A class-like reached here is nested in control flow or a function
            // body: declared at run time when execution reaches it.
            Statement::Class(cl) => {
                let proto = compile_class(self.cx, cl)?;
                self.emit_cond_class(proto);
            }
            Statement::Interface(i) => {
                let proto = compile_interface(self.cx, i)?;
                self.emit_cond_class(proto);
            }
            Statement::Trait(t) => {
                let proto = compile_trait(self.cx, t)?;
                self.emit_cond_class(proto);
            }
            Statement::Enum(e) => {
                let proto = compile_enum(self.cx, e)?;
                self.emit_cond_class(proto);
            }
            Statement::Constant(c) => {
                // zend_compile_const_decl: attributes take one constant.
                let attrs = if c.attribute_lists.is_empty() {
                    None
                } else {
                    if c.items.len() > 1 {
                        self.cx.fatal(
                            c.r#const.span.start.offset,
                            "Cannot apply attributes to multiple constants at once".into(),
                        );
                    }
                    let at = c
                        .items
                        .iter()
                        .next()
                        .map_or(c.r#const.span.start.offset, |i| i.name.span.start.offset);
                    let list = crate::decl::compile_attributes(
                        self.cx,
                        &c.attribute_lists,
                        self.class_name.as_ref(),
                        &crate::attrs::AttrTarget::new(crate::attrs::TARGET_CONST, at),
                    )?;
                    self.const_attrs.push(std::rc::Rc::new(list));
                    Some((self.const_attrs.len() - 1) as u32)
                };
                for item in c.items.iter() {
                    // zend_compile_const_decl: true/false/null in any case.
                    let short: &[u8] = item.name.value;
                    if [&b"true"[..], b"false", b"null"]
                        .iter()
                        .any(|s| short.eq_ignore_ascii_case(s))
                    {
                        let msg = format!(
                            "Cannot redeclare constant '{}'",
                            String::from_utf8_lossy(short)
                        );
                        self.cx.fatal(stmt.span().start.offset, msg);
                    }
                    if !crate::constexpr::check_const_expr(
                        self.cx,
                        item.value,
                        true,
                        self.scope_known(),
                    ) {
                        continue;
                    }
                    self.in_const_decl = true;
                    let src = self.compile_expr(item.value);
                    self.in_const_decl = false;
                    let src = src?;
                    let name = self.intern_name(&join_ns(&self.cx.cur_ns(), item.name.value));
                    match attrs {
                        Some(attrs) => self.emit(Instr::DeclareAttrConst { name, src, attrs }),
                        None => self.emit(Instr::DeclareConst { name, src }),
                    }
                }
            }
            Statement::If(i) => self.compile_if(i)?,
            Statement::While(w) => self.compile_while(w)?,
            Statement::DoWhile(d) => self.compile_do_while(d)?,
            Statement::For(f) => self.compile_for(f)?,
            Statement::Switch(s) => self.compile_switch(s)?,
            Statement::Foreach(fe) => self.compile_foreach(fe)?,
            Statement::Try(t) => self.compile_try(t)?,
            Statement::Global(g) => {
                for v in g.variables.iter() {
                    if matches!(v, Variable::Direct(d) if strip_dollar(d.name) == b"this") {
                        return Err(compile_error(
                            "Cannot use $this as global variable",
                            self.cur_line,
                        ));
                    }
                    if let Variable::Direct(d) = v {
                        let var = strip_dollar(d.name);
                        let cv = self.cv(var);
                        let name = self.intern_name(var);
                        self.emit(Instr::BindGlobal { cv, name });
                    } else {
                        let name = self.var_name_reg(v)?;
                        self.emit(Instr::BindGlobalDyn { name });
                    }
                    self.tick_item(v);
                }
            }
            Statement::Static(s) => {
                for item in s.items.iter() {
                    use crate::parse::cst::StaticItem;
                    let var = match item {
                        StaticItem::Abstract(a) => &a.variable,
                        StaticItem::Concrete(c) => &c.variable,
                    };
                    let vname = strip_dollar(var.name);
                    if vname == b"this" {
                        return Err(compile_error(
                            "Cannot use $this as static variable",
                            self.cur_line,
                        ));
                    }
                    if self.static_vars.iter().any(|n| n == vname) {
                        return Err(compile_error(
                            format!(
                                "Duplicate declaration of static variable ${}",
                                String::from_utf8_lossy(vname)
                            ),
                            self.cur_line,
                        ));
                    }
                    self.static_vars.push(vname.to_vec());
                    let (dvar, init) = match item {
                        StaticItem::Abstract(a) => (&a.variable, u32::MAX),
                        // zend_eval_const_expr: a builtin constant folds too.
                        StaticItem::Concrete(c) => {
                            match self.static_init(c.value) {
                                Some(v) => (&c.variable, self.intern_const(v)),
                                None => {
                                    // php 8.3+: an arbitrary initializer, evaluated
                                    // once on the first execution of the statement.
                                    let var = strip_dollar(c.variable.name);
                                    let cv = self.cv(var);
                                    let name = self.intern_name(var);
                                    let jpos = self.code.len();
                                    self.emit(Instr::Nop); // BindStaticOrJmp (patched)
                                    let src = self.compile_expr(c.value)?;
                                    self.emit(Instr::BindStaticInit { cv, name, src });
                                    let after = self.here();
                                    self.code[jpos] = Instr::BindStaticOrJmp {
                                        cv,
                                        name,
                                        target: after,
                                    };
                                    self.tick_item(item);
                                    continue;
                                }
                            }
                        }
                    };
                    let var = strip_dollar(dvar.name);
                    let cv = self.cv(var);
                    let name = self.intern_name(var);
                    self.emit(Instr::BindStatic { cv, name, init });
                    self.tick_item(item);
                }
            }
            Statement::Unset(u) => self.compile_unset(u)?,
            Statement::Return(r) => {
                let line = self.cur_line;
                if self.finally_rets.is_empty() {
                    match r.value {
                        // By-ref function: `return $lval` yields a reference.
                        _ if self.returns_ref && !self.is_generator => {
                            self.compile_return_ref(r.value, line, r.span().start.offset)?
                        }
                        Some(e) => {
                            let src = self.compile_expr(e)?;
                            self.return_deprecations(r.value, r.span().start.offset);
                            self.check_return(r.value, line)?;
                            self.emit_loop_frees();
                            self.emit(Instr::Ret { src });
                        }
                        None => {
                            self.return_deprecations(None, r.span().start.offset);
                            self.check_return(None, line)?;
                            self.emit_loop_frees();
                            self.emit(Instr::RetNull)
                        }
                    }
                } else {
                    // Route the return through the innermost enclosing finally.
                    if self.returns_ref && !self.is_generator {
                        let (src, kind) = self.return_ref_operand(r.value)?;
                        self.return_deprecations(r.value, r.span().start.offset);
                        self.check_return(r.value, line)?;
                        self.emit_loop_frees();
                        self.emit(Instr::SetPendingRetRef { src, kind });
                    } else {
                        let src = match r.value {
                            Some(e) => self.compile_expr(e)?,
                            None => {
                                let t = self.alloc_temp();
                                self.emit(Instr::LoadNull { dst: t });
                                t
                            }
                        };
                        self.return_deprecations(r.value, r.span().start.offset);
                        self.check_return(r.value, line)?;
                        self.emit_loop_frees();
                        self.emit(Instr::SetPendingRet { src });
                    }
                    let pos = self.code.len();
                    self.emit(Instr::Nop); // Jmp -> finally (patched)
                    self.finally_rets.last_mut().unwrap().push(pos);
                }
            }
            Statement::Break(b) => {
                self.compile_break_continue(b.level, true, b.span().start.offset)?
            }
            Statement::Continue(c) => {
                self.compile_break_continue(c.level, false, c.span().start.offset)?
            }
            // `declare(strict_types=1|ticks=…|encoding=…)` — the directives are
            // no-ops for this engine; compile the body (usually just `;`).
            Statement::Declare(d) => {
                use crate::parse::cst::DeclareBody;
                self.check_declare(d);
                match &d.body {
                    DeclareBody::Statement(s) => self.compile_stmt(s)?,
                    DeclareBody::ColonDelimited(c) => {
                        for s in c.statements.iter() {
                            self.compile_stmt(s)?;
                        }
                    }
                }
            }
            // A label marks a jump target; duplicates are php's compile error.
            Statement::Label(l) => {
                let name = l.name.value.to_vec();
                if self.labels.contains_key(&name) {
                    return Err(compile_error(
                        format!("Label '{}' already defined", String::from_utf8_lossy(&name)),
                        self.cur_line,
                    ));
                }
                let here = self.here();
                self.labels.insert(name, (here, self.goto_scope.clone()));
            }
            // Bound to its label when the function is finished. Inside a
            // try/catch with a finally, the jump runs the finally blocks it
            // leaves (JmpFinally leaves any that contain the target alone).
            Statement::Goto(g) => {
                let depth = self.finally_rets.len();
                let n = self
                    .loops
                    .iter()
                    .rev()
                    .take_while(|l| l.finally_depth >= depth)
                    .filter(|l| l.free.is_some())
                    .count();
                let pos = self.code.len() + n;
                self.emit_goto_frees(pos);
                if self.finally_rets.is_empty() {
                    self.emit(Instr::Nop);
                } else {
                    self.emit(Instr::JmpFinally { target: 0 });
                }
                self.gotos.push((
                    pos,
                    g.label.value.to_vec(),
                    self.goto_scope.clone(),
                    self.cur_line,
                ));
            }
            other => {
                return Err(Thrown::unsupported(
                    format!("{} statement", stmt_kind(other)),
                    "not implemented",
                ))
            }
        }
        self.reset_temps();
        Ok(())
    }
}

impl ProtoBuilder<'_> {
    /// zend_emit_return_type_check's compile-time errors for `return`.
    /// zend_compile_return in a by-reference function: a variable is
    /// fetched for writing, anything else is returned with php's notice
    /// (ZEND_RETURNS_FUNCTION / ZEND_RETURNS_VALUE, checked when it runs).
    fn compile_return_ref(
        &mut self,
        value: Option<&Expression>,
        line: u32,
        at: u32,
    ) -> Result<(), Thrown> {
        // ZEND_VERIFY_RETURN_TYPE reads the variable before RETURN_BY_REF
        // makes it a reference, and once more when a loop was freed.
        if let Some(cv) = self.verified_variable(value) {
            self.emit(Instr::CheckCv { cv });
            let checked = self.code.len();
            self.emit_loop_frees();
            if self.code.len() != checked {
                self.emit(Instr::CheckCv { cv });
            }
            let (src, kind) = self.return_ref_operand(value)?;
            self.return_deprecations(value, at);
            self.check_return(value, line)?;
            self.emit(Instr::RetRef { src, kind });
            return Ok(());
        }
        let (src, kind) = self.return_ref_operand(value)?;
        self.return_deprecations(value, at);
        self.check_return(value, line)?;
        self.emit_loop_frees();
        self.emit(Instr::RetRef { src, kind });
        Ok(())
    }

    /// The variable whose type a `return` of `value` checks: php checks none
    /// for mixed. (`$this` and the superglobals are no compiled variables.)
    fn verified_variable(&mut self, value: Option<&Expression>) -> Option<Reg> {
        let Expression::Variable(Variable::Direct(d)) = crate::util::unparen(value?) else {
            return None;
        };
        let name = strip_dollar(d.name);
        let ty = self.ret_type.as_ref()?;
        let plain = name != b"this" && !crate::util::is_superglobal(name);
        (plain && !ty.kinds.contains(&rhp_bytecode::TypeKind::Mixed)).then(|| self.cv(name))
    }

    /// The operand of a by-reference `return` and its `RET_REF_*` kind.
    fn return_ref_operand(&mut self, value: Option<&Expression>) -> Result<(Reg, u8), Thrown> {
        use crate::assign::{is_call, is_variable};
        use rhp_bytecode::{RET_REF_FUNC, RET_REF_IMPLICIT, RET_REF_VALUE, RET_REF_VAR};
        let Some(e) = value else {
            let src = self.alloc_temp();
            self.emit(Instr::LoadNull { dst: src });
            return Ok((src, RET_REF_IMPLICIT));
        };
        let bare = crate::util::unparen(e);
        self.check_no_short_circuit(bare)?;
        Ok(if crate::assign::is_globals_var(bare) {
            (self.compile_expr(e)?, RET_REF_VAR)
        } else if is_variable(bare) {
            (self.compile_ref_source(bare)?, RET_REF_VAR)
        } else if is_call(bare) {
            (self.compile_expr(e)?, RET_REF_FUNC)
        } else {
            (self.compile_expr(e)?, RET_REF_VALUE)
        })
    }

    /// An arrow function's body, compiled as php does: `return <expr>;`.
    pub(crate) fn compile_arrow_return(&mut self, e: &Expression) -> Result<(), Thrown> {
        if self.returns_ref && !self.is_generator {
            let line = self.cur_line;
            return self.compile_return_ref(
                Some(e),
                line,
                mago_span::HasSpan::span(e).start.offset,
            );
        }
        let src = self.compile_expr(e)?;
        self.emit(Instr::Ret { src });
        Ok(())
    }

    /// zend_emit_final_return: the implicit `return null` at the end of a
    /// body (by reference in a by-reference function, with its notice).
    pub(crate) fn emit_final_return(&mut self, end: u32) {
        // (zend_compile_func_decl puts it on the really last line.)
        self.cur_line = self.cx.line_of(end);
        if self.returns_ref && !self.is_generator {
            let src = self.alloc_temp();
            self.emit(Instr::LoadNull { dst: src });
            self.emit(Instr::RetRef {
                src,
                kind: rhp_bytecode::RET_REF_IMPLICIT,
            });
        } else {
            self.emit(Instr::RetNull);
        }
    }

    /// What php calls the method being compiled when it is a constructor or
    /// a destructor.
    pub(crate) fn ctor_or_dtor(&self) -> Option<&'static str> {
        if self.scope_kind != crate::builder::ScopeKind::Method || self.hook.is_some() {
            return None;
        }
        let name = self.name.as_bytes();
        if name.eq_ignore_ascii_case(b"__construct") {
            Some("constructor")
        } else if name.eq_ignore_ascii_case(b"__destruct") {
            Some("destructor")
        } else {
            None
        }
    }

    /// zend_compile_return's deprecations, raised once the value is
    /// compiled: at the line of the expression php compiled last.
    fn return_deprecations(&self, value: Option<&Expression>, at: u32) {
        if self.cx.is_prelude {
            return;
        }
        let what = value.and_then(|_| self.ctor_or_dtor());
        let in_finally = self.finally_bodies() > 0;
        if what.is_none() && !in_finally {
            return;
        }
        let at = value.map_or(at, |e| last_compiled(self.cx, e));
        let raise = |msg: String| self.cx.diag(rhp_values::E_DEPRECATED, at, msg);
        if let Some(what) = what {
            raise(format!("Returning a value from a {what} is deprecated"));
        }
        if in_finally {
            raise("Returning from a finally block is deprecated".into());
        }
    }

    fn check_return(&self, value: Option<&Expression>, line: u32) -> Result<(), Thrown> {
        use crate::checks::{type_mask, NEVER, NULL, VOID};
        let Some(t) = &self.ret_type else {
            return Ok(());
        };
        if self.is_generator {
            return Ok(());
        }
        let what = if self.cx.class_scope.borrow().is_some() {
            "method"
        } else {
            "function"
        };
        let (mask, _) = type_mask(t);
        if mask & VOID != 0 {
            return match value {
                None => Ok(()),
                Some(e) if matches!(fold_const(self.cx, e), Ok(Value::Null)) => Err(compile_error(
                    format!("A void {what} must not return a value (did you mean \"return;\" instead of \"return null;\"?)"),
                    line,
                )),
                Some(_) => Err(compile_error(
                    format!("A void {what} must not return a value"),
                    line,
                )),
            };
        }
        if mask & NEVER != 0 {
            return Err(compile_error(
                format!("A never-returning {what} must not return"),
                line,
            ));
        }
        if value.is_none() {
            let hint = if mask & NULL != 0 {
                " (did you mean \"return null;\" instead of \"return;\"?)"
            } else {
                ""
            };
            return Err(compile_error(
                format!("A {what} with return type must return a value{hint}"),
                line,
            ));
        }
        Ok(())
    }

    /// zend_compile_declare's checks: literal values, where encoding and
    /// strict_types may appear, strict_types' value and form, unknown
    /// directives.
    fn check_declare(&mut self, d: &crate::parse::cst::Declare) {
        use crate::parse::cst::DeclareBody;
        use mago_span::HasSpan;
        let cx = self.cx;
        let at = d.declare.span.start.offset;
        let first = cx
            .first_declares
            .iter()
            .find(|(o, _)| *o == at)
            .map(|&(_, nop)| nop);
        for item in d.items.iter() {
            let name = item.name.value;
            let shown = String::from_utf8_lossy(name);
            let off = item.span().start.offset;
            if !declare_literal(item.value) {
                cx.fatal(off, format!("declare({shown}) value must be a literal"));
                return;
            }
            if name.eq_ignore_ascii_case(b"ticks") {
            } else if name.eq_ignore_ascii_case(b"encoding") {
                if first != Some(false) {
                    cx.fatal(
                        off,
                        "Encoding declaration pragma must be the very first statement in the script".into(),
                    );
                    return;
                }
            } else if name.eq_ignore_ascii_case(b"strict_types") {
                if first.is_none() {
                    cx.fatal(
                        off,
                        "strict_types declaration must be the very first statement in the script"
                            .into(),
                    );
                    return;
                }
                let block = !matches!(&d.body, DeclareBody::Statement(Statement::Noop(_)));
                if block {
                    cx.fatal(
                        off,
                        "strict_types declaration must not use block mode".into(),
                    );
                    return;
                }
                if !matches!(fold_const(cx, item.value), Ok(Value::Int(0 | 1))) {
                    cx.fatal(
                        off,
                        "strict_types declaration must have 0 or 1 as its value".into(),
                    );
                    return;
                }
            } else {
                cx.diag(
                    rhp_values::E_COMPILE_WARNING,
                    off,
                    format!("Unsupported declare '{shown}'"),
                );
            }
        }
    }
}

/// Whether php's parser leaves a declare value as a ZEND_AST_ZVAL: a
/// number, plain string or heredoc, parenthesised or concatenated
/// (zend_ast_create_concat_op folds those). `true`, `-1` and magic
/// constants are not.
fn declare_literal(e: &Expression) -> bool {
    use crate::parse::cst::{BinaryOperator, CompositeString, Literal, StringPart};
    match e {
        Expression::Literal(Literal::String(_) | Literal::Integer(_) | Literal::Float(_)) => true,
        Expression::CompositeString(CompositeString::Document(d)) => {
            d.parts.iter().all(|p| matches!(p, StringPart::Literal(_)))
        }
        Expression::Parenthesized(p) => declare_literal(p.expression),
        Expression::Binary(b) if matches!(b.operator, BinaryOperator::StringConcat(_)) => {
            declare_literal(b.lhs) && declare_literal(b.rhs)
        }
        _ => false,
    }
}

fn stmt_kind(s: &Statement) -> &'static str {
    match s {
        Statement::If(_) => "if",
        Statement::While(_) => "while",
        Statement::DoWhile(_) => "do-while",
        Statement::For(_) => "for",
        Statement::Foreach(_) => "foreach",
        Statement::Switch(_) => "switch",
        Statement::Function(_) => "function",
        Statement::Return(_) => "return",
        Statement::Class(_) => "class",
        Statement::Interface(_) => "interface",
        Statement::Trait(_) => "trait",
        Statement::Enum(_) => "enum",
        Statement::Try(_) => "try",
        Statement::Namespace(_) => "namespace",
        Statement::Use(_) => "use",
        Statement::Declare(_) => "declare",
        Statement::Goto(_) => "goto",
        Statement::Label(_) => "label",
        Statement::Block(_) => "block",
        Statement::Global(_) => "global",
        Statement::Static(_) => "static",
        Statement::Unset(_) => "unset",
        Statement::Constant(_) => "const",
        Statement::Echo(_) => "echo",
        Statement::Expression(_) => "expression",
        Statement::HaltCompiler(_) => "__halt_compiler",
        _ => "this",
    }
}

impl ProtoBuilder<'_> {
    /// Compile an expression whose value is freed (an expression statement,
    /// a `for` list entry): php's zend_do_free marks a call compiled last
    /// as having an unused result, which `#[\NoDiscard]` warns about. A
    /// `(void)` cast frees its operand without that mark.
    pub(crate) fn compile_discarded(&mut self, e: &Expression) -> Result<Reg, Thrown> {
        use crate::parse::cst::UnaryPrefixOperator;
        if let Expression::UnaryPrefix(u) = e {
            if matches!(u.operator, UnaryPrefixOperator::VoidCast(..)) {
                return self.compile_expr(u.operand);
            }
        }
        let r = self.compile_expr(e)?;
        // A nullsafe chain ends `call; Jmp end; LoadNull` (php's call is
        // still the last opline there).
        let mut at = self.code.len().wrapping_sub(1);
        if let [.., Instr::Jmp { target }, Instr::LoadNull { dst }] = self.code[..] {
            if dst == r && target as usize == self.code.len() {
                at = self.code.len() - 3;
            }
        }
        // (A method's call is followed by the release of its object.)
        if let (Some(Instr::ClearTemps { .. }), Some(before)) =
            (self.code.get(at), at.checked_sub(1))
        {
            at = before;
        }
        let dst = match self.code.get(at) {
            Some(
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
                | Instr::CallStaticDynV { dst, .. },
            ) => Some(*dst),
            _ => None,
        };
        if dst == Some(r) {
            self.discard_calls.push(at as rhp_bytecode::Pc);
        }
        Ok(r)
    }
}

/// Where php's AST node for `e` starts, its line: a node takes the smallest
/// line of its children, so not that of a keyword, a prefix operator or `(`.
pub(crate) fn ast_offset(mut e: &Expression) -> u32 {
    use crate::parse::cst::{Access, Call};
    use mago_span::HasSpan;
    // (A loop: a chain of operators may be thousands deep.)
    loop {
        e = match e {
            Expression::Parenthesized(p) => p.expression,
            Expression::UnaryPrefix(u) => u.operand,
            Expression::UnaryPostfix(u) => u.operand,
            Expression::Binary(b) => b.lhs,
            Expression::Conditional(c) => c.condition,
            Expression::Assignment(a) => a.lhs,
            Expression::ArrayAccess(a) => a.array,
            Expression::Access(Access::Property(p)) => p.object,
            Expression::Access(Access::NullSafeProperty(p)) => p.object,
            Expression::Access(Access::ClassConstant(c)) => c.class,
            Expression::Access(Access::StaticProperty(p)) => p.class,
            Expression::Call(Call::Function(c)) => c.function,
            Expression::Call(Call::Method(c)) => c.object,
            Expression::Call(Call::NullSafeMethod(c)) => c.object,
            Expression::Call(Call::StaticMethod(c)) => c.class,
            Expression::Instantiation(i) => i.class,
            e => return e.span().start.offset,
        };
    }
}

/// Offset of the expression zend_compile_expr enters last while it compiles
/// `e`: CG(zend_lineno) afterwards.
pub(crate) fn last_compiled(cx: &crate::file::FileCtx, e: &Expression) -> u32 {
    use crate::parse::cst::{
        Access, Argument, ArgumentList, AssignmentOperator, BinaryOperator, Call,
        ClassLikeConstantSelector, Construct, MatchArm, StringPart, Yield,
    };
    use mago_span::HasSpan;
    let last = |e: &Expression| last_compiled(cx, e);
    // The callee is known where php has compiled or built in the function;
    // a variable sent to any other keeps the argument list's line.
    let args = |list: &ArgumentList, name: u32, known: bool| {
        let value = match list.arguments.iter().last() {
            None => return name,
            Some(Argument::Positional(p)) if p.ellipsis.is_some() => return last(p.value),
            Some(Argument::Positional(p)) => p.value,
            Some(Argument::Named(n)) => n.value,
        };
        match (value, list.arguments.iter().next()) {
            (Expression::Variable(_), Some(first)) if !known => match first {
                Argument::Positional(p) => ast_offset(p.value),
                Argument::Named(n) => n.span().start.offset,
            },
            _ => last(value),
        }
    };
    match e {
        Expression::Parenthesized(p) => last(p.expression),
        Expression::Closure(c) => c.span().end.offset - 1,
        Expression::ArrowFunction(f) => last(f.expression),
        _ if fold_const(cx, e).is_ok() => ast_offset(e),
        Expression::Array(a) => last_element(cx, a.elements.iter().last(), ast_offset(e)),
        Expression::LegacyArray(a) => last_element(cx, a.elements.iter().last(), ast_offset(e)),
        // The class name after `instanceof` is no expression.
        Expression::Binary(b)
            if matches!(b.operator, BinaryOperator::Instanceof(_))
                && matches!(
                    b.rhs,
                    Expression::Identifier(_)
                        | Expression::Self_(_)
                        | Expression::Static(_)
                        | Expression::Parent(_)
                ) =>
        {
            last(b.lhs)
        }
        Expression::Binary(b) => last(b.rhs),
        Expression::UnaryPrefix(u) => last(u.operand),
        Expression::UnaryPostfix(u) => last(u.operand),
        Expression::Conditional(c) => last(c.r#else),
        Expression::Assignment(a) => match (&a.operator, a.lhs) {
            (AssignmentOperator::Assign(_), _) if crate::assign::as_reference(a.rhs).is_some() => {
                last(a.rhs)
            }
            (AssignmentOperator::Assign(_), Expression::Variable(_)) => ast_offset(a.lhs),
            (AssignmentOperator::Assign(_), Expression::Array(l)) => {
                last_element(cx, l.elements.iter().last(), ast_offset(a.lhs))
            }
            (AssignmentOperator::Assign(_), Expression::List(l)) => {
                last_element(cx, l.elements.iter().last(), ast_offset(a.lhs))
            }
            // The target is fetched again, for writing.
            (AssignmentOperator::Coalesce(_), lhs) => last(lhs),
            _ => last(a.rhs),
        },
        Expression::ArrayAccess(a) => last(a.index),
        Expression::Access(Access::Property(p)) => p.property.span().start.offset,
        Expression::Access(Access::NullSafeProperty(p)) => p.property.span().start.offset,
        Expression::Access(Access::StaticProperty(p)) => p.property.span().start.offset,
        Expression::Access(Access::ClassConstant(c)) => match &c.constant {
            ClassLikeConstantSelector::Identifier(l) if l.value.eq_ignore_ascii_case(b"class") => {
                last(c.class)
            }
            ClassLikeConstantSelector::Expression(s) => last(s.expression),
            sel => sel.span().start.offset,
        },
        Expression::Call(Call::Function(c)) => {
            let known = match c.function {
                Expression::Identifier(id) => {
                    let name = crate::names::identifier_name(id);
                    let name = name.strip_prefix(b"\\").unwrap_or(name);
                    (cx.cur_ns().is_empty()
                        || matches!(id, crate::parse::cst::Identifier::FullyQualified(_)))
                        && crate::calls::builtin_sig(cx, &name.to_ascii_lowercase()).is_some()
                }
                _ => false,
            };
            args(&c.argument_list, last(c.function), known)
        }
        Expression::Call(Call::Method(c)) => {
            args(&c.argument_list, c.method.span().start.offset, false)
        }
        Expression::Call(Call::NullSafeMethod(c)) => {
            args(&c.argument_list, c.method.span().start.offset, false)
        }
        Expression::Call(Call::StaticMethod(c)) => {
            args(&c.argument_list, c.method.span().start.offset, false)
        }
        Expression::Instantiation(i) => {
            let at = ast_offset(e);
            i.argument_list
                .as_ref()
                .map_or(at, |list| args(list, at, false))
        }
        Expression::Pipe(p) => last(p.input),
        Expression::Clone(c) => last(c.object),
        Expression::Throw(t) => last(t.exception),
        Expression::CompositeString(s) => {
            // A heredoc's text is one token in php, one part per line here.
            let mut at = ast_offset(e);
            let mut in_text = false;
            for part in s.parts().iter() {
                match part {
                    StringPart::Literal(l) if !in_text => at = l.span.start.offset,
                    StringPart::Literal(_) => {}
                    StringPart::Expression(e) => at = last(e),
                    StringPart::BracedExpression(b) => at = last(b.expression),
                }
                in_text = matches!(part, StringPart::Literal(_));
            }
            at
        }
        Expression::Match(m) => match m.arms.iter().last() {
            Some(MatchArm::Expression(a)) => last(a.expression),
            Some(MatchArm::Default(a)) => last(a.expression),
            None => last(m.expression),
        },
        Expression::Yield(Yield::Value(y)) => y.value.map_or(ast_offset(e), last),
        Expression::Yield(Yield::Pair(y)) => last(y.value),
        Expression::Yield(Yield::From(y)) => last(y.iterator),
        Expression::Construct(c) => match c {
            Construct::Isset(i) => i.values.iter().last().map_or(ast_offset(e), |v| last(v)),
            Construct::Empty(i) => last(i.value),
            Construct::Eval(i) => last(i.value),
            Construct::Include(i) => last(i.value),
            Construct::IncludeOnce(i) => last(i.value),
            Construct::Require(i) => last(i.value),
            Construct::RequireOnce(i) => last(i.value),
            Construct::Print(i) => last(i.value),
            Construct::Exit(x) => x
                .arguments
                .as_ref()
                .map_or(ast_offset(e), |list| args(list, ast_offset(e), true)),
            Construct::Die(x) => x
                .arguments
                .as_ref()
                .map_or(ast_offset(e), |list| args(list, ast_offset(e), true)),
        },
        _ => ast_offset(e),
    }
}

/// [`last_compiled`] of an array's last element, `at` when it has none.
fn last_element(
    cx: &crate::file::FileCtx,
    element: Option<&crate::parse::cst::ArrayElement>,
    at: u32,
) -> u32 {
    use crate::parse::cst::ArrayElement;
    match element {
        Some(ArrayElement::KeyValue(kv)) => last_compiled(cx, kv.value),
        Some(ArrayElement::Value(v)) => last_compiled(cx, v.value),
        Some(ArrayElement::Variadic(v)) => last_compiled(cx, v.value),
        _ => at,
    }
}

/// `$a = v;` and `$a = &$b;` (ZEND_AST_ASSIGN and ZEND_AST_ASSIGN_REF).
fn is_plain_assignment(stmt: &Statement) -> bool {
    let Statement::Expression(e) = stmt else {
        return false;
    };
    matches!(
        crate::util::unparen(e.expression),
        Expression::Assignment(a)
            if matches!(a.operator, crate::parse::cst::AssignmentOperator::Assign(_))
    )
}
