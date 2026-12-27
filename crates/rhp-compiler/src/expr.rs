//! Expression lowering: each returns the register holding the result.

use crate::parse::cst::{
    Access, Argument, ArrayElement, BinaryOperator, ClassLikeMemberSelector, CompositeString,
    Construct, Expression, Identifier, Literal, MagicConstant, Node, Statement, StringPart,
    UnaryPrefixOperator, Variable,
};
use rhp_bytecode::{ClassRef, CmpKind, IncludeKind, Instr, Quiet, Reg, VarFetch};
use rhp_values::{PhpArray, Thrown, Value};

use crate::assign::{as_reference, check_globals_write, is_globals_var};
use crate::builder::{ProtoBuilder, ScopeKind};
use crate::fold::{literal_array, literal_value, php_swaps_operands};
use crate::names::{identifier_name, NameKind};
use crate::oop::Sel;
use crate::util::{compile_error, dirname, strip_dollar};

impl ProtoBuilder<'_> {
    pub(crate) fn compile_expr(&mut self, expr: &Expression) -> Result<Reg, Thrown> {
        rhp_values::stack::deep(|| self.compile_expr_deep(expr))
    }

    fn compile_expr_deep(&mut self, expr: &Expression) -> Result<Reg, Thrown> {
        use mago_span::HasSpan;
        if self.scope_kind == ScopeKind::Init || self.in_param_default {
            // A constant expression reports at the line of the node being
            // evaluated (zend_ast_evaluate_ex's EG(lineno_override)).
            let line = self.cx.line_of(expr.span().start.offset);
            let saved = std::mem::replace(&mut self.cur_line, line);
            let r = self.compile_expr_at(expr);
            self.cur_line = saved;
            return r;
        }
        // zend_compile_expr sets CG(zend_lineno), and leaves it so.
        self.cur_line = self.cx.line_of(crate::stmt::ast_offset(expr));
        self.compile_expr_at(expr)
    }

    fn compile_expr_at(&mut self, expr: &Expression) -> Result<Reg, Thrown> {
        use mago_span::HasSpan;
        let addr = expr as *const Expression as usize;
        let inner = self.sc_inner == addr;
        let link = chain_object(expr);
        if let Some(obj) = link {
            self.sc_inner = obj as *const Expression as usize;
        } else if inner {
            self.sc_inner = 0;
        }
        if link.is_none() || inner {
            return self
                .compile_expr_inner(expr)
                .map_err(|e| self.cx.locate(e, expr.span().start.offset));
        }
        // The outermost link of a chain: a nullsafe guard anywhere in it
        // makes the whole chain null.
        let (r, jumps) = self
            .chain_scope(false, |c| c.compile_expr_inner(expr))
            .map_err(|e| self.cx.locate(e, expr.span().start.offset))?;
        self.end_chain(jumps, Instr::LoadNull { dst: r });
        Ok(r)
    }

    /// `e`, compiled next, continues the open chain
    /// (zend_short_circuiting_mark_inner).
    pub(crate) fn mark_inner(&mut self, e: &Expression) {
        let e = crate::util::unparen(e);
        if chain_object(e).is_some() {
            self.sc_inner = e as *const Expression as usize;
        }
    }

    /// The scanner's "Octal escape sequence overflow" warnings for a string
    /// body starting at source `offset`.
    fn octal_overflow_warnings(&self, raw: &[u8], offset: u32) {
        for (at, digits) in crate::strings::octal_overflows(raw) {
            self.cx.scan_diag(
                rhp_values::E_COMPILE_WARNING,
                offset + at as u32,
                format!("Octal escape sequence overflow \\{digits} is greater than \\377"),
            );
        }
    }

    /// The scanner's 8.5 deprecation of the long cast spellings.
    fn cast_deprecation(&self, op: &UnaryPrefixOperator) {
        use mago_span::HasSpan;
        use UnaryPrefixOperator as Op;
        let (from, to) = match op {
            Op::BinaryCast(..) => ("binary", "string"),
            Op::BooleanCast(..) => ("boolean", "bool"),
            Op::DoubleCast(..) => ("double", "float"),
            Op::IntegerCast(..) => ("integer", "int"),
            _ => return,
        };
        self.cx.scan_diag(
            rhp_values::E_DEPRECATED,
            op.span().start.offset,
            format!("Non-canonical cast ({from}) is deprecated, use the ({to}) cast instead"),
        );
    }

    /// The scanner's diagnostics in code php scans but never compiles
    /// (the right side of `false && ...`, assert() under
    /// zend.assertions=-1): long cast spellings and octal overflows.
    pub(crate) fn scanner_diags(&self, node: crate::parse::cst::Node) {
        use crate::parse::cst::DocumentKind;
        use mago_span::HasSpan;
        match node {
            Node::UnaryPrefix(u) => self.cast_deprecation(&u.operator),
            Node::LiteralString(s) if matches!(s.raw.first(), Some(b'"' | b'b' | b'B')) => {
                self.octal_overflow_warnings(s.raw, s.span().start.offset)
            }
            Node::CompositeString(cs) => {
                let (parts, escapes) = match cs {
                    CompositeString::Interpolated(i) => (&i.parts, true),
                    CompositeString::Document(d) => (&d.parts, d.kind != DocumentKind::Nowdoc),
                    CompositeString::ShellExecute(s) => (&s.parts, true),
                };
                for part in parts.iter() {
                    match part {
                        StringPart::Literal(l) => {
                            if escapes {
                                self.octal_overflow_warnings(l.raw, l.span.start.offset);
                            }
                        }
                        p => self.scanner_diags(Node::StringPart(p)),
                    }
                }
                return;
            }
            _ => {}
        }
        for child in node.children() {
            self.scanner_diags(child);
        }
    }

    /// The value of a branch goes to the expression's register; a temporary
    /// that held it does not hold it any longer (php's QM_ASSIGN).
    pub(crate) fn mov_branch(&mut self, dst: Reg, src: Reg) {
        let used_again = self.expr_regs.iter().any(|&(_, r)| r == src);
        self.emit(if src < self.num_cvs || used_again {
            Instr::Mov { dst, src }
        } else {
            Instr::MovTake { dst, src }
        });
    }

    /// A nullsafe guard on `src` for the open chain.
    pub(crate) fn nullsafe_guard(&mut self, src: Reg, quiet: bool) {
        // JMP_NULL reads its operand (an undefined variable warns, but not
        // under isset(), empty() or `??`).
        if src < self.num_cvs && !quiet && !self.sc_isset {
            self.emit(Instr::CheckCv { cv: src });
        }
        let pos = self.code.len();
        self.emit(Instr::Nop);
        self.sc_jumps.push((pos, src));
    }

    fn compile_expr_inner(&mut self, expr: &Expression) -> Result<Reg, Thrown> {
        if !self.expr_regs.is_empty() {
            let addr = expr as *const Expression as usize;
            if let Some(&(_, r)) = self.expr_regs.iter().find(|(a, _)| *a == addr) {
                return Ok(r);
            }
        }
        // (A constant expression is evaluated from the tree: no fetch waits.)
        if is_fetch(expr) && !self.in_const_expr() {
            return self.fetch_chain(expr, None);
        }
        match expr {
            Expression::Literal(lit) => self.compile_literal(lit),
            Expression::Parenthesized(p) => self.compile_expr(p.expression),
            Expression::Variable(Variable::Direct(d)) if strip_dollar(d.name) == b"GLOBALS" => {
                let dst = self.alloc_temp();
                self.emit(Instr::FetchGlobals { dst });
                Ok(dst)
            }
            Expression::Variable(Variable::Direct(d)) if strip_dollar(d.name) == b"this" => {
                Ok(self.this_reg())
            }
            Expression::Variable(Variable::Direct(d)) => Ok(self.cv(strip_dollar(d.name))),
            Expression::Variable(v) => self.compile_variable(v),
            Expression::Binary(b) => self.compile_binary(b),
            Expression::UnaryPrefix(u) => self.compile_unary_prefix(u),
            Expression::UnaryPostfix(u) => self.compile_unary_postfix(u),
            Expression::Assignment(a) => self.compile_assignment(a),
            Expression::Conditional(c) => self.compile_conditional(c),
            Expression::Array(arr) => self.compile_array(arr.elements.iter()),
            Expression::LegacyArray(arr) => self.compile_array(arr.elements.iter()),
            Expression::ArrayAccess(aa) => {
                let arr = self.compile_expr(aa.array)?;
                let key = self.compile_expr(aa.index)?;
                self.emit(Instr::ConstExprDim { arr });
                let dst = self.alloc_temp();
                self.emit(Instr::DimFetch { dst, arr, key });
                Ok(dst)
            }
            Expression::ConstantAccess(ca) => self.compile_constant(&ca.name),
            Expression::Identifier(id) => self.compile_constant(id),
            Expression::CompositeString(cs) => self.compile_composite(cs),
            Expression::Match(m) => self.compile_match(m),
            Expression::Instantiation(inst) => {
                use mago_span::HasSpan;
                // ZEND_AST_NEW takes its class name's line.
                self.call_lines
                    .push(self.cx.line_of(inst.class.span().start.offset));
                if let Some(at) = inst.argument_list.as_ref().and_then(refused_placeholder) {
                    let line = self.call_lines[self.call_lines.len() - 1];
                    let msg = "Cannot create Closure for new expression".into();
                    self.cx.fatal_line(at, line, msg);
                }
                let r = self.compile_new(inst);
                self.call_lines.pop();
                r
            }
            Expression::AnonymousClass(ac) => {
                use mago_span::HasSpan;
                self.call_lines
                    .push(self.cx.line_of(ac.span().start.offset));
                let r = self.compile_new_anon(ac);
                self.call_lines.pop();
                r
            }
            Expression::Access(acc) => self.compile_access(acc),
            Expression::Clone(cl) => {
                let src = self.compile_expr(cl.object)?;
                let dst = self.alloc_temp();
                self.emit(Instr::CloneObj { dst, src });
                self.free_operand(cl.object, src);
                Ok(dst)
            }
            Expression::Throw(t) => {
                let src = self.compile_expr(t.exception)?;
                self.emit(Instr::Throw { src });
                // `throw` never returns; the dst is unreachable.
                let dst = self.alloc_temp();
                Ok(dst)
            }
            Expression::Construct(c) => self.compile_construct(c),
            Expression::Call(call) => {
                use crate::parse::cst::Call;
                use mago_span::HasSpan;
                let at = match call {
                    // php's `callable_expr argument_list`: the line the
                    // argument list starts on (a plain name keeps its own).
                    Call::Function(fc) if !matches!(fc.function, Expression::Identifier(_)) => {
                        fc.argument_list.left_parenthesis
                    }
                    Call::Function(fc) => fc.function.span(),
                    Call::Method(mc) => mc.method.span(),
                    Call::NullSafeMethod(mc) => mc.method.span(),
                    Call::StaticMethod(smc) => smc.method.span(),
                };
                let args = match call {
                    Call::Function(fc) => &fc.argument_list,
                    Call::Method(mc) => &mc.argument_list,
                    Call::NullSafeMethod(mc) => &mc.argument_list,
                    Call::StaticMethod(smc) => &smc.argument_list,
                };
                self.check_arg_order(args);
                if let Some(at) = refused_placeholder(args) {
                    // The line of what was compiled last: a bound argument,
                    // or the method's name.
                    let bound = args.arguments.iter().rev().find_map(|a| match a {
                        Argument::Positional(p) if p.ellipsis.is_some() => None,
                        _ if matches!(a.value(), Expression::Error(_)) => None,
                        _ => Some(crate::stmt::ast_offset(a.value())),
                    });
                    let last = bound.unwrap_or_else(|| match call {
                        Call::NullSafeMethod(mc) => mc.method.span().start.offset,
                        _ => at,
                    });
                    self.cx.fatal_line(
                        at,
                        self.cx.line_of(last),
                        "Cannot combine nullsafe operator with Closure creation".into(),
                    );
                }
                self.call_lines.push(self.cx.line_of(at.start.offset));
                let r = self.compile_call(call);
                self.call_lines.pop();
                r
            }
            Expression::Pipe(p) => self.compile_pipe(p),
            // zend_compile_func_decl leaves CG(zend_lineno) at the
            // function's last line: what follows reports there.
            Expression::ArrowFunction(af) => {
                use mago_span::HasSpan;
                let r = self.compile_arrow(af);
                self.cur_line = self.cx.line_of(af.span().end.offset.saturating_sub(1));
                r
            }
            Expression::Closure(cl) => {
                use mago_span::HasSpan;
                let r = self.compile_closure(cl);
                self.cur_line = self.cx.line_of(cl.span().end.offset.saturating_sub(1));
                r
            }
            Expression::PartialApplication(pa) => self.compile_fcc(pa),
            Expression::Yield(y) => self.compile_yield(y),
            Expression::MagicConstant(mc) => self.compile_magic_const(mc),
            Expression::ArrayAppend(ap) if self.func_arg_read => {
                // (The fetch of a variable is the refused one itself.)
                if !matches!(ap.array, Expression::Variable(_)) {
                    self.compile_expr(ap.array)?;
                }
                let k = self.intern_const(Value::str("Cannot use [] for reading"));
                self.emit(Instr::ThrowError { k });
                Ok(self.alloc_temp())
            }
            Expression::ArrayAppend(_) => {
                Err(compile_error("Cannot use [] for reading", self.cur_line))
            }
            Expression::List(_) => Err(compile_error(
                "Cannot use list() as standalone expression",
                self.cur_line,
            )),
            other => Err(Thrown::unsupported(
                format!("{} expression", expr_kind(other)),
                "not implemented",
            )),
        }
    }

    /// Lower a magic constant (`__DIR__`, `__FILE__`, `__LINE__`, `__FUNCTION__`,
    /// `__CLASS__`, `__METHOD__`, `__NAMESPACE__`) — all resolved at compile time.
    fn compile_magic_const(&mut self, mc: &MagicConstant) -> Result<Reg, Thrown> {
        use mago_span::HasSpan;
        let dst = self.alloc_temp();
        if let MagicConstant::Line(_) = mc {
            let n = self.cx.line_of(mc.span().start.offset) as i64;
            self.emit(Instr::LoadInt { dst, n });
            return Ok(dst);
        }
        if matches!(mc, MagicConstant::Class(_))
            && self.class_name.is_some()
            && self.cx.in_trait.get()
        {
            // Inside a trait, `__CLASS__` is the class using it (php resolves
            // it at runtime, like `self::class`).
            let name = self.intern_name(b"class");
            self.emit(Instr::FetchClassConst {
                dst,
                class: ClassRef::SelfClass,
                name,
                site: 0,
            });
            return Ok(dst);
        }
        if let MagicConstant::Property(_) = mc {
            let name = match (&self.hook, self.scope_kind) {
                (Some(h), _) => h.0.clone(),
                (None, ScopeKind::Init) => {
                    self.cx.cur_property.borrow().clone().unwrap_or_default()
                }
                _ => Vec::new(),
            };
            let k = self.intern_const(Value::str(name));
            self.emit(Instr::LoadConst { dst, k });
            return Ok(dst);
        }
        let s: Vec<u8> = match mc {
            MagicConstant::File(_) => self.cx.file_name(),
            MagicConstant::Directory(_) => dirname(self.cx.builtins, &self.cx.file_name()),
            MagicConstant::Function(_) => self.magic_function_name(),
            MagicConstant::Method(_) => self.magic_method_name(),
            // __TRAIT__ is "" outside a trait.
            MagicConstant::Trait(_) if !self.cx.in_trait.get() => Vec::new(),
            MagicConstant::Class(_) | MagicConstant::Trait(_) => self
                .class_name
                .as_ref()
                .map(|c| c.as_bytes().to_vec())
                .unwrap_or_default(),
            MagicConstant::Namespace(_) => self.cx.cur_ns(),
            MagicConstant::Line(_) | MagicConstant::Property(_) => unreachable!(),
        };
        let k = self.intern_const(Value::str(s));
        self.emit(Instr::LoadConst { dst, k });
        Ok(dst)
    }

    /// `__FUNCTION__`: "" at top level, the function/method name, or a closure's
    /// generated `{closure:…}` name.
    pub(crate) fn magic_function_name(&self) -> Vec<u8> {
        match self.scope_kind {
            ScopeKind::Main => Vec::new(),
            ScopeKind::Init => {
                let names = self.init_names.as_ref();
                names.map(|n| n.0.clone()).unwrap_or_default()
            }
            ScopeKind::Function | ScopeKind::Method => self.name.as_bytes().to_vec(),
            ScopeKind::Closure => self
                .magic_fn_name
                .as_ref()
                .map(|n| n.as_bytes().to_vec())
                .unwrap_or_else(|| b"{closure}".to_vec()),
        }
    }

    /// `__METHOD__`: "Class::method" in a method, the function name in a free
    /// function, the closure name in a closure, "" at top level.
    pub(crate) fn magic_method_name(&self) -> Vec<u8> {
        match self.scope_kind {
            ScopeKind::Method => {
                let mut v = self
                    .class_name
                    .as_ref()
                    .map(|c| c.as_bytes().to_vec())
                    .unwrap_or_default();
                v.extend_from_slice(b"::");
                v.extend_from_slice(self.name.as_bytes());
                v
            }
            ScopeKind::Function | ScopeKind::Closure => self.magic_function_name(),
            ScopeKind::Main => Vec::new(),
            ScopeKind::Init => {
                let names = self.init_names.as_ref();
                names.map(|n| n.1.clone()).unwrap_or_default()
            }
        }
    }

    fn compile_literal(&mut self, lit: &Literal) -> Result<Reg, Thrown> {
        if let Literal::String(s) = lit {
            if matches!(s.raw.first(), Some(b'"') | Some(b'b' | b'B')) {
                use mago_span::HasSpan;
                self.octal_overflow_warnings(s.raw, s.span().start.offset);
            }
        }
        let dst = self.alloc_temp();
        match literal_value(lit) {
            Value::Null => self.emit(Instr::LoadNull { dst }),
            Value::Bool(b) => self.emit(Instr::LoadBool { dst, b }),
            Value::Int(n) => self.emit(Instr::LoadInt { dst, n }),
            v => {
                let k = self.intern_const(v);
                self.emit(Instr::LoadConst { dst, k });
            }
        }
        Ok(dst)
    }

    /// After both operands of `.` are compiled: php casts a constant array
    /// operand to string (ZEND_CAST, which warns) before the concat.
    fn concat_const_array_cast(&mut self, e: &Expression, r: Reg) -> Reg {
        if matches!(e, Expression::Array(_) | Expression::LegacyArray(_))
            && matches!(crate::fold::fold_const(self.cx, e), Ok(Value::Array(_)))
        {
            let dst = self.alloc_temp();
            self.emit(Instr::CastString { dst, a: r });
            return dst;
        }
        r
    }

    /// Emit the instruction that takes `e`, compiled last: php's opline has
    /// the line CG(zend_lineno) was left at, that of the last node compiled.
    pub(crate) fn emit_after(&mut self, e: &Expression, instr: Instr) {
        use mago_span::HasSpan;
        let mut last = e;
        loop {
            last = match last {
                Expression::Parenthesized(p) => p.expression,
                Expression::Binary(b) => b.rhs,
                Expression::UnaryPrefix(u) => u.operand,
                Expression::CompositeString(cs) => match cs.parts().last() {
                    Some(StringPart::Expression(e)) => e,
                    Some(StringPart::BracedExpression(b)) => b.expression,
                    _ => break,
                },
                _ => break,
            };
        }
        let line = self.cx.line_of(last.span().start.offset);
        // (A constant expression reports at the node's own line.)
        let line = match self.scope_kind {
            ScopeKind::Init => self.cur_line,
            _ if self.in_param_default => self.cur_line,
            _ => line.max(self.cur_line),
        };
        let saved = std::mem::replace(&mut self.cur_line, line);
        self.emit(instr);
        self.cur_line = saved;
    }

    fn compile_binary(&mut self, b: &crate::parse::cst::Binary) -> Result<Reg, Thrown> {
        use BinaryOperator as Op;
        // Short-circuit operators lower to branches.
        match &b.operator {
            Op::And(_) | Op::LowAnd(_) => return self.compile_logical(b, true),
            Op::Or(_) | Op::LowOr(_) => return self.compile_logical(b, false),
            Op::NullCoalesce(_) => return self.compile_coalesce(b),
            Op::Instanceof(_) => {
                // zend_compile_instanceof: a constant is no instance, and
                // the class is not looked at.
                if crate::fold::fold_const(self.cx, b.lhs).is_ok() {
                    return Ok(self.load_const(Value::Bool(false)));
                }
                let val = self.compile_expr(b.lhs)?;
                let class = self.class_ref(b.rhs)?;
                self.class_of_temp(b.rhs, class);
                let dst = self.alloc_temp();
                // (The instruction frees `val`.)
                self.emit(Instr::InstanceOf {
                    dst,
                    val,
                    class,
                    site: 0,
                });
                return Ok(dst);
            }
            _ => {}
        }

        let mark = self.next_temp;
        let (mut a, mut r) = (self.compile_expr(b.lhs)?, self.compile_expr(b.rhs)?);
        if let Op::StringConcat(_) = &b.operator {
            a = self.concat_const_array_cast(b.lhs, a);
            r = self.concat_const_array_cast(b.rhs, r);
        }
        // zend_vm's SPEC_RULE_COMMUTATIVE: php swaps the operands of these
        // opcodes when op1's kind is lower than op2's, which decides whose
        // object handler runs first.
        let commutative = matches!(
            &b.operator,
            Op::Multiplication(_)
                | Op::BitwiseAnd(_)
                | Op::BitwiseOr(_)
                | Op::BitwiseXor(_)
                | Op::Equal(_)
                | Op::NotEqual(_)
                | Op::AngledNotEqual(_)
                | Op::Identical(_)
                | Op::NotIdentical(_)
        );
        let (a, r) = if commutative && php_swaps_operands(self.cx, b.lhs, b.rhs) {
            (r, a)
        } else {
            (a, r)
        };
        let dst = self.alloc_temp();
        let cmp = |k| Instr::Cmp {
            dst,
            a,
            b: r,
            kind: k,
            free: a >= self.num_cvs || r >= self.num_cvs,
        };
        let instr = match &b.operator {
            Op::Addition(_) => Instr::Add { dst, a, b: r },
            Op::Subtraction(_) => Instr::Sub { dst, a, b: r },
            Op::Multiplication(_) => Instr::Mul { dst, a, b: r },
            Op::Division(_) => Instr::Div { dst, a, b: r },
            Op::Modulo(_) => Instr::Mod { dst, a, b: r },
            Op::Exponentiation(_) => Instr::Pow { dst, a, b: r },
            Op::BitwiseAnd(_) => Instr::BitAnd { dst, a, b: r },
            Op::BitwiseOr(_) => Instr::BitOr { dst, a, b: r },
            Op::BitwiseXor(_) => Instr::BitXor { dst, a, b: r },
            Op::LeftShift(_) => Instr::Shl { dst, a, b: r },
            Op::RightShift(_) => Instr::Shr { dst, a, b: r },
            Op::StringConcat(_) => Instr::Concat { dst, a, b: r },
            Op::Equal(_) => cmp(CmpKind::Eq),
            Op::NotEqual(_) | Op::AngledNotEqual(_) => cmp(CmpKind::Ne),
            Op::Identical(_) => cmp(CmpKind::Identical),
            Op::NotIdentical(_) => cmp(CmpKind::NotIdentical),
            Op::LessThan(_) => cmp(CmpKind::Lt),
            Op::LessThanOrEqual(_) => cmp(CmpKind::Le),
            Op::GreaterThan(_) => cmp(CmpKind::Gt),
            Op::GreaterThanOrEqual(_) => cmp(CmpKind::Ge),
            Op::Spaceship(_) => cmp(CmpKind::Spaceship),
            Op::LowXor(_) => {
                // ZEND_BOOL_XOR: (bool)a !== (bool)b.
                let (ta, tb) = (self.alloc_temp(), self.alloc_temp());
                self.emit(Instr::CastBool { dst: ta, a });
                self.emit(Instr::CastBool { dst: tb, a: r });
                Instr::Cmp {
                    dst,
                    a: ta,
                    b: tb,
                    kind: CmpKind::NotIdentical,
                    free: false,
                }
            }
            Op::And(_)
            | Op::Or(_)
            | Op::LowAnd(_)
            | Op::LowOr(_)
            | Op::NullCoalesce(_)
            | Op::Instanceof(_) => {
                unreachable!("handled above")
            }
        };
        self.emit_after(b.rhs, instr);
        Ok(self.reclaim_temps_but(mark, dst))
    }

    /// The tests of an `isset()`: for each operand a `Nop` in the place of a
    /// jump, the register it looks at, and whether that holds the answer (a
    /// bool) or the value (set unless null).
    pub(crate) fn compile_isset_tests(
        &mut self,
        i: &crate::parse::cst::IssetConstruct,
    ) -> Result<Vec<(usize, Reg, bool)>, Thrown> {
        for v in i.values.iter() {
            let mut e: &Expression = v;
            while let Expression::Parenthesized(p) = e {
                e = p.expression;
            }
            if !crate::assign::is_variable(e) {
                return Err(compile_error(
                    "Cannot use isset() on the result of an expression (you can use \"null !== expression\" instead)",
                    self.cur_line,
                ));
            }
        }
        let mut tests = Vec::new();
        for v in i.values.iter() {
            let v = crate::util::unparen(v);
            let mut is_bool = true;
            let (r, jumps) = self.chain_scope(true, |c| {
                // isset($this): ZEND_ISSET_ISEMPTY_THIS, no error.
                if crate::util::is_this(v) {
                    is_bool = false;
                    return Ok(c.cv(b"this"));
                }
                let r = c.isset_or_empty(v, Quiet::Isset)?;
                is_bool = !matches!(v, Expression::Variable(Variable::Direct(_)));
                Ok(r)
            })?;
            debug_assert!(is_bool || r < self.num_cvs || jumps.is_empty());
            self.end_chain(jumps, Instr::LoadBool { dst: r, b: false });
            tests.push((self.code.len(), r, is_bool));
            self.emit(Instr::Nop);
        }
        Ok(tests)
    }

    /// What `isset()` or `empty()` (`want`) answers about `v`, as a bool; or
    /// the value of a plain variable. Its nullsafe guards are left to the
    /// caller.
    fn isset_or_empty(&mut self, v: &Expression, want: Quiet) -> Result<Reg, Thrown> {
        let empty = want == Quiet::Empty;
        // `isset($o->prop)` must consult `__isset`, not `__get`.
        let prop = match v {
            Expression::Access(Access::Property(pa)) => Some((pa.object, &pa.property, false)),
            Expression::Access(Access::NullSafeProperty(pa)) => {
                Some((pa.object, &pa.property, true))
            }
            _ => None,
        };
        if let Some((object, property, null_safe)) = prop {
            let obj = self.fetch_link(object, Some(Quiet::Value))?;
            // (A constant name of null gives the guard's answer anyway.)
            if null_safe && !matches!(property, ClassLikeMemberSelector::Identifier(_)) {
                self.emit_delayed();
                self.nullsafe_guard(obj, true);
            }
            let dst = self.alloc_temp();
            let sel = self.compile_prop_selector(property)?;
            self.emit_delayed();
            self.emit(match (sel, empty) {
                (Sel::Static(name), false) => Instr::IssetProp { dst, obj, name },
                (Sel::Dyn(name), false) => Instr::IssetPropDyn { dst, obj, name },
                (Sel::Static(name), true) => Instr::EmptyProp { dst, obj, name },
                (Sel::Dyn(name), true) => Instr::EmptyPropDyn { dst, obj, name },
            });
            return Ok(dst);
        }
        // `isset($c[$k])`: a string offset out of range reads as "" (not
        // null), so these have opcodes of their own.
        if let Expression::ArrayAccess(aa) = v {
            if !is_globals_var(aa.array) {
                let arr = self.fetch_link(aa.array, Some(Quiet::Value))?;
                let key = self.compile_expr(aa.index)?;
                let dst = self.alloc_temp();
                let test = match empty {
                    false => Instr::IssetDim { dst, arr, key },
                    true => Instr::EmptyDim { dst, arr, key },
                };
                let test = self.with_literal_key(test, aa.index);
                self.emit_delayed();
                self.emit(test);
                return Ok(dst);
            }
        }
        self.fetch_chain(v, Some(want))
    }

    /// A condition: jumps, still without their target, for when the truth
    /// of `expr` is `on`; the code goes on when it is not. `!`, `&&`, `||`
    /// and `isset()` become jumps themselves, and leave no bool behind.
    pub(crate) fn compile_cond(
        &mut self,
        expr: &Expression,
        on: bool,
    ) -> Result<Vec<usize>, Thrown> {
        rhp_values::stack::deep(|| self.compile_cond_deep(expr, on))
    }

    fn compile_cond_deep(&mut self, expr: &Expression, on: bool) -> Result<Vec<usize>, Thrown> {
        use mago_span::HasSpan;
        use BinaryOperator as Op;
        // (An operand compiled before is in its register.)
        if self.expr_regs.is_empty() {
            match expr {
                Expression::Parenthesized(p) => return self.compile_cond(p.expression, on),
                Expression::UnaryPrefix(u) if matches!(u.operator, UnaryPrefixOperator::Not(_)) => {
                    return self.compile_cond(u.operand, !on);
                }
                Expression::Binary(b) if literal_bool(b.lhs).is_none() => {
                    let is_and = match b.operator {
                        Op::And(_) | Op::LowAnd(_) => Some(true),
                        Op::Or(_) | Op::LowOr(_) => Some(false),
                        _ => None,
                    };
                    if let Some(is_and) = is_and {
                        self.cur_line = self.cx.line_of(crate::stmt::ast_offset(expr));
                        // The left side decides alone when it is not `is_and`.
                        let mut out = self.compile_cond(b.lhs, !is_and)?;
                        if on != is_and {
                            out.extend(self.compile_cond(b.rhs, on)?);
                            return Ok(out);
                        }
                        let decided = out;
                        let out = self.compile_cond(b.rhs, on)?;
                        let end = self.here();
                        self.patch_cond(&decided, end);
                        return Ok(out);
                    }
                }
                Expression::Construct(Construct::Isset(i)) => {
                    self.cur_line = self.cx.line_of(crate::stmt::ast_offset(expr));
                    let tests = self
                        .compile_isset_tests(i)
                        .map_err(|e| self.cx.locate(e, expr.span().start.offset))?;
                    let n = tests.len();
                    let (mut set, mut unset) = (Vec::new(), Vec::new());
                    for (k, (pos, r, is_bool)) in tests.into_iter().enumerate() {
                        // All but the last can only answer "not set".
                        let on = on && k + 1 == n;
                        self.code[pos] = match (is_bool, on) {
                            (true, true) => Instr::JmpTrue { cond: r, target: 0 },
                            (true, false) => Instr::JmpFalse { cond: r, target: 0 },
                            (false, true) => Instr::JmpNotNull { src: r, target: 0 },
                            (false, false) => Instr::JmpNull { src: r, target: 0 },
                        };
                        if on { &mut set } else { &mut unset }.push(pos);
                    }
                    if !on {
                        return Ok(unset);
                    }
                    let end = self.here();
                    self.patch_cond(&unset, end);
                    return Ok(set);
                }
                _ => {}
            }
        }
        let cond = self.compile_expr(expr)?;
        let pos = self.code.len();
        self.emit(if on {
            Instr::JmpTrue { cond, target: 0 }
        } else {
            Instr::JmpFalse { cond, target: 0 }
        });
        Ok(vec![pos])
    }

    /// `&&`/`and` (is_and=true) or `||`/`or` lowered to short-circuit branches,
    /// materializing a bool in `dst`. On the short path `&&`→false, `||`→true;
    /// on the full path `dst = (bool)rhs`.
    fn compile_logical(
        &mut self,
        b: &crate::parse::cst::Binary,
        is_and: bool,
    ) -> Result<Reg, Thrown> {
        // zend_compile_short_circuiting: a constant left side that decides
        // the result leaves the right side uncompiled (no diagnostics).
        if let Some(v) = literal_bool(b.lhs) {
            if v != is_and {
                self.scanner_diags(crate::parse::cst::Node::Expression(b.lhs));
                self.scanner_diags(crate::parse::cst::Node::Expression(b.rhs));
                let dst = self.alloc_temp();
                self.emit(Instr::LoadBool { dst, b: v });
                return Ok(dst);
            }
        }
        let dst = self.alloc_temp();
        let short_jumps = self.compile_cond(b.lhs, !is_and)?;
        let rb = self.compile_expr(b.rhs)?;
        self.emit(Instr::CastBool { dst, a: rb });
        let jend = self.code.len();
        self.emit(Instr::Nop); // Jmp end
        let short = self.code.len() as u32;
        self.emit(Instr::LoadBool { dst, b: !is_and });
        let end = self.code.len() as u32;
        self.patch_cond(&short_jumps, short);
        self.code[jend] = Instr::Jmp { target: end };
        Ok(dst)
    }

    fn compile_coalesce(&mut self, b: &crate::parse::cst::Binary) -> Result<Reg, Thrown> {
        let dst = self.alloc_temp();
        let a = self.compile_quiet(b.lhs)?;
        if a < self.num_cvs {
            self.emit(Instr::MovIs { dst, src: a });
        } else {
            self.mov_branch(dst, a);
        }
        let jnn = self.code.len();
        self.emit(Instr::Nop); // JmpNotNull dst -> end
        let r = self.compile_expr(b.rhs)?;
        self.mov_branch(dst, r);
        let end = self.code.len() as u32;
        self.code[jnn] = Instr::JmpNotNull {
            src: dst,
            target: end,
        };
        Ok(dst)
    }

    fn compile_unary_prefix(&mut self, u: &crate::parse::cst::UnaryPrefix) -> Result<Reg, Thrown> {
        use UnaryPrefixOperator as Op;
        match &u.operator {
            Op::PreIncrement(_) => return self.compile_inc_dec(u.operand, true, 1),
            Op::PreDecrement(_) => return self.compile_inc_dec(u.operand, true, -1),
            Op::UnsetCast(..) => {
                return Err(compile_error(
                    "The (unset) cast is no longer supported",
                    self.cur_line,
                ))
            }
            Op::BinaryCast(..) | Op::BooleanCast(..) | Op::DoubleCast(..) | Op::IntegerCast(..) => {
                self.cast_deprecation(&u.operator)
            }
            // Only a statement (php's grammar refuses it elsewhere): see
            // `compile_discarded`.
            Op::VoidCast(..) => return self.compile_expr(u.operand),
            Op::RealCast(..) => {
                return Err(Thrown::unsupported(
                    "(real) cast",
                    "removed/refused in PHP 8",
                ))
            }
            Op::Reference(_) => return Err(Thrown::unsupported("& reference", "not implemented")),
            Op::ErrorControl(_) => {
                self.emit(Instr::BeginSilence);
                let a = self.compile_expr(u.operand)?;
                let dst = self.alloc_temp();
                self.mov_branch(dst, a);
                self.emit(Instr::EndSilence);
                return Ok(dst);
            }
            _ => {}
        }
        let a = self.compile_expr(u.operand)?;
        let dst = self.alloc_temp();
        let instr = match &u.operator {
            Op::Negation(_) => Instr::Neg { dst, a },
            Op::Plus(_) => Instr::CastInt { dst, a }, // +x coerces to number; refined below
            Op::Not(_) => Instr::Not { dst, a },
            Op::BitwiseNot(_) => Instr::BitNot { dst, a },
            Op::IntCast(..) | Op::IntegerCast(..) => Instr::CastInt { dst, a },
            Op::FloatCast(..) | Op::DoubleCast(..) => Instr::CastFloat { dst, a },
            Op::StringCast(..) | Op::BinaryCast(..) => Instr::CastString { dst, a },
            Op::BoolCast(..) | Op::BooleanCast(..) => Instr::CastBool { dst, a },
            Op::ArrayCast(..) => Instr::CastArray { dst, a },
            Op::ObjectCast(..) => Instr::CastObject { dst, a },
            _ => unreachable!("handled above"),
        };
        // php compiles `+x` to `x * 1`.
        if matches!(u.operator, Op::Plus(_)) {
            let one = self.alloc_temp();
            self.emit(Instr::LoadInt { dst: one, n: 1 });
            self.emit(Instr::Mul { dst, a, b: one });
            return Ok(dst);
        }
        self.emit(instr);
        Ok(dst)
    }

    fn compile_unary_postfix(
        &mut self,
        u: &crate::parse::cst::UnaryPostfix,
    ) -> Result<Reg, Thrown> {
        use crate::parse::cst::UnaryPostfixOperator as Op;
        match &u.operator {
            Op::PostIncrement(_) => self.compile_inc_dec(u.operand, false, 1),
            Op::PostDecrement(_) => self.compile_inc_dec(u.operand, false, -1),
        }
    }

    fn compile_inc_dec(
        &mut self,
        target: &Expression,
        pre: bool,
        delta: i8,
    ) -> Result<Reg, Thrown> {
        check_globals_write(target, self.cur_line)?;
        self.check_write_target(target, self.cur_line)?;
        match target {
            Expression::Variable(Variable::Direct(d)) => {
                let cv = self.cv(strip_dollar(d.name));
                let dst = self.alloc_temp();
                self.emit(Instr::IncDec {
                    dst,
                    cv,
                    pre,
                    delta,
                });
                Ok(dst)
            }
            Expression::Parenthesized(p) => self.compile_inc_dec(p.expression, pre, delta),
            Expression::ArrayAccess(_)
            | Expression::ArrayAppend(_)
            | Expression::Variable(_)
            | Expression::Access(Access::Property(_))
            | Expression::Access(Access::StaticProperty(_)) => {
                let mut steps = Vec::new();
                let root = self.collect_lvalue_steps(target, &mut steps)?;
                self.emit_cursor_mode(root, &steps, crate::assign::LvalMode::Rw);
                let dst = self.alloc_temp();
                self.emit(Instr::IncDecLval { dst, pre, delta });
                Ok(dst)
            }
            // zend_ensure_writable_variable.
            Expression::Call(c) => {
                use crate::parse::cst::Call;
                use mago_span::HasSpan;
                let msg = match c {
                    Call::Function(_) => "Can't use function return value in write context",
                    _ => "Can't use method return value in write context",
                };
                self.cx.fatal(target.span().start.offset, msg.into());
                Ok(self.alloc_temp())
            }
            _ => Err(self
                .ensure_writable(target, self.cur_line)
                .err()
                .unwrap_or_else(|| {
                    Thrown::unsupported("++/-- target", "variables, array elements, properties")
                })),
        }
    }

    fn compile_conditional(&mut self, c: &crate::parse::cst::Conditional) -> Result<Reg, Thrown> {
        // zend_compile_conditional: nested unparenthesized ternaries.
        if let Expression::Conditional(inner) = c.condition {
            let msg = match (inner.then.is_some(), c.then.is_some()) {
                (true, true) => Some("Unparenthesized `a ? b : c ? d : e` is not supported. Use either `(a ? b : c) ? d : e` or `a ? b : (c ? d : e)`"),
                (true, false) => Some("Unparenthesized `a ? b : c ?: d` is not supported. Use either `(a ? b : c) ?: d` or `a ? b : (c ?: d)`"),
                (false, true) => Some("Unparenthesized `a ?: b ? c : d` is not supported. Use either `(a ?: b) ? c : d` or `a ?: (b ? c : d)`"),
                (false, false) => None,
            };
            if let Some(msg) = msg {
                return Err(compile_error(msg, self.cur_line));
            }
        }
        let dst = self.alloc_temp();
        let jf = match &c.then {
            Some(then) => {
                let jf = self.compile_cond(c.condition, false)?;
                let t = self.compile_expr(then)?;
                self.mov_branch(dst, t);
                jf
            }
            // Elvis: the condition is the value when truthy. The jump frees
            // a temporary.
            None => {
                let cond = self.compile_expr(c.condition)?;
                let early = cond >= self.num_cvs;
                if early {
                    self.emit(Instr::Mov { dst, src: cond });
                }
                let jf = self.code.len();
                self.emit(Instr::JmpFalse { cond, target: 0 });
                if !early {
                    self.emit(Instr::Mov { dst, src: cond });
                }
                vec![jf]
            }
        };
        let jend = self.code.len();
        self.emit(Instr::Nop); // Jmp end
        let else_label = self.code.len() as u32;
        let e = self.compile_expr(c.r#else)?;
        self.mov_branch(dst, e);
        let end = self.code.len() as u32;
        self.patch_cond(&jf, else_label);
        self.code[jend] = Instr::Jmp { target: end };
        Ok(dst)
    }

    /// zend_try_ct_eval_array: "Cannot use empty array elements in arrays",
    /// at the line of the last element before the gap.
    pub(crate) fn check_no_empty_elements<'a>(
        &self,
        els: impl Iterator<Item = &'a ArrayElement<'a>>,
    ) -> Result<(), Thrown> {
        use mago_span::HasSpan;
        let mut line = self.cur_line;
        for el in els {
            if let ArrayElement::Missing(_) = el {
                return Err(compile_error(
                    "Cannot use empty array elements in arrays",
                    line,
                ));
            }
            line = self.cx.line_of(el.span().start.offset);
        }
        Ok(())
    }

    fn compile_array<'a>(
        &mut self,
        els: impl Iterator<Item = &'a ArrayElement<'a>> + Clone,
    ) -> Result<Reg, Thrown> {
        self.check_no_empty_elements(els.clone())?;
        // zend_try_ct_eval_array: a constant array unpacking a non-array.
        let has_spread = els
            .clone()
            .any(|el| matches!(el, ArrayElement::Variadic(_)));
        let folded: Option<Vec<(bool, rhp_values::Value)>> = has_spread
            .then(|| els.clone())
            .into_iter()
            .flatten()
            .map(|el| match el {
                ArrayElement::Value(v) if as_reference(v.value).is_none() => {
                    crate::fold::fold_const(self.cx, v.value)
                        .ok()
                        .map(|x| (false, x))
                }
                ArrayElement::KeyValue(kv) if as_reference(kv.value).is_none() => {
                    crate::fold::fold_const(self.cx, kv.key).ok()?;
                    crate::fold::fold_const(self.cx, kv.value)
                        .ok()
                        .map(|x| (false, x))
                }
                ArrayElement::Variadic(v) => crate::fold::fold_const(self.cx, v.value)
                    .ok()
                    .map(|x| (true, x)),
                _ => None,
            })
            .collect();
        if let Some(vals) = folded.filter(|_| has_spread) {
            if let Some((_, v)) = vals
                .iter()
                .find(|(spread, v)| *spread && !matches!(v, rhp_values::Value::Array(_)))
            {
                return Err(compile_error(
                    format!(
                        "Only arrays and Traversables can be unpacked, {} given",
                        crate::oop::value_name(v)
                    ),
                    self.cur_line,
                ));
            }
        }
        // An array of plain literals (CallMap-style data files) is one
        // constant: no per-element temporaries, no runtime building.
        if let Some(v) = literal_array(self.cx, els.clone()) {
            let k = self.intern_const(v);
            let dst = self.alloc_temp();
            self.emit(Instr::LoadConst { dst, k });
            return Ok(dst);
        }
        if let Some(shape) = self.known_shape(els.clone()) {
            return self.compile_shaped_array(els, shape);
        }
        let dst = self.alloc_temp();
        // ZEND_INIT_ARRAY's size: the number of elements.
        let cap = els.clone().count() as u32;
        self.emit(Instr::NewArray { dst, cap });
        let mark = self.next_temp;
        for el in els {
            self.reclaim_temps(mark);
            match el {
                ArrayElement::KeyValue(kv) => {
                    let key = self.compile_expr(kv.key)?;
                    if let Some(inner) = as_reference(kv.value) {
                        self.check_ref_element(inner)?;
                        let val = self.compile_ref_source(inner)?;
                        self.emit(Instr::ArrSetRef { arr: dst, key, val });
                    } else {
                        let val = self.compile_expr(kv.value)?;
                        self.emit(Instr::ArrSet { arr: dst, key, val });
                    }
                }
                ArrayElement::Value(v) => {
                    if let Some(inner) = as_reference(v.value) {
                        self.check_ref_element(inner)?;
                        let val = self.compile_ref_source(inner)?;
                        self.emit(Instr::ArrPushRef { arr: dst, val });
                    } else {
                        let val = self.compile_expr(v.value)?;
                        self.emit(Instr::ArrPush { arr: dst, val });
                    }
                }
                ArrayElement::Variadic(v) => {
                    let src = self.compile_expr(v.value)?;
                    if self.in_const_expr() {
                        self.const_unpack_check(src);
                    }
                    self.emit(Instr::ArrSpread { arr: dst, src });
                }
                ArrayElement::Missing(_) => {}
            }
        }
        Ok(dst)
    }

    /// The array with the keys of a literal that are known now, all different
    /// (`None` inside: a list). `None`: one is not, or there is a reference or
    /// an unpack among the elements, or many of them.
    fn known_shape<'a>(
        &self,
        els: impl Iterator<Item = &'a ArrayElement<'a>>,
    ) -> Option<Option<PhpArray>> {
        use rhp_values::ArrayKey;
        const MOST: usize = 32;
        if self.in_const_expr() {
            return None;
        }
        let mut shape = PhpArray::new();
        let mut n = 0;
        let mut list = true;
        for el in els {
            let value = match el {
                ArrayElement::KeyValue(kv) => {
                    let key = match crate::fold::fold_const(self.cx, kv.key).ok()? {
                        Value::Int(n) => ArrayKey::Int(n),
                        k @ Value::Str(_) => ArrayKey::from_value(&k)?,
                        _ => return None,
                    };
                    list = false;
                    shape.insert(key, Value::Null);
                    kv.value
                }
                ArrayElement::Value(v) => {
                    if !shape.try_push(Value::Null) {
                        return None;
                    }
                    v.value
                }
                _ => return None,
            };
            n += 1;
            if n > MOST || shape.len() != n || as_reference(value).is_some() {
                return None;
            }
        }
        // (A list with its keys written out keeps to the general way.)
        match (n, list) {
            (0, _) => None,
            (_, true) => Some(None),
            _ => (!shape.data().is_packed()).then_some(Some(shape)),
        }
    }

    /// The literal `els` with the keys of `shape`: its values in registers
    /// that follow each other, then the array at once.
    fn compile_shaped_array<'a>(
        &mut self,
        els: impl Iterator<Item = &'a ArrayElement<'a>> + Clone,
        shape: Option<PhpArray>,
    ) -> Result<Reg, Thrown> {
        let dst = self.alloc_temp();
        let n = els.clone().count() as u16;
        let base = self.alloc_temps(n);
        let mark = self.next_temp;
        for (slot, el) in (base..).zip(els) {
            self.reclaim_temps(mark);
            let e = match el {
                ArrayElement::KeyValue(kv) => kv.value,
                ArrayElement::Value(v) => v.value,
                _ => unreachable!("known_shape"),
            };
            let from = self.code.len();
            let src = self.compile_expr(e)?;
            let alone = self.code.len() == from + 1;
            match self.code.last_mut() {
                // (A value that is one instruction goes to its place.)
                Some(
                    Instr::LoadConst { dst, .. }
                    | Instr::LoadInt { dst, .. }
                    | Instr::LoadBool { dst, .. }
                    | Instr::LoadNull { dst },
                ) if alone && *dst == src => *dst = slot,
                _ if src >= self.num_cvs => {
                    self.emit(Instr::MovTake { dst: slot, src });
                }
                _ => {
                    self.emit(Instr::Mov { dst: slot, src });
                }
            }
        }
        let shape = shape.map_or(rhp_bytecode::NO_SHAPE, |s| {
            self.intern_const(Value::Array(s))
        });
        self.emit(Instr::ArrMake {
            dst,
            base,
            n,
            shape,
        });
        Ok(dst)
    }

    /// zend_ast_add_unpacked_element: a constant expression unpacks
    /// arrays only (`is_array($src)` or throw).
    fn const_unpack_check(&mut self, src: Reg) {
        let base = self.alloc_temps(1);
        self.emit(Instr::Mov { dst: base, src });
        let name = self.intern_name(b"is_array");
        let fallback = self.intern_fallback(&None);
        let ok = self.alloc_temp();
        self.emit(Instr::Call {
            dst: ok,
            name,
            base,
            argc: 1,
            fallback,
            flags: rhp_bytecode::CallFlags::default(),
            site: 0,
        });
        let jpos = self.code.len();
        self.emit(Instr::Nop);
        let k = self.intern_const(Value::str(
            "Only arrays can be unpacked in constant expression",
        ));
        self.emit(Instr::ThrowError { k });
        let after = self.here();
        self.code[jpos] = Instr::JmpTrue {
            cond: ok,
            target: after,
        };
    }

    /// zend_compile_shell_exec: `` `cmd` `` is deprecated and calls the
    /// global `shell_exec()` (a fully qualified name) with the string.
    fn compile_shell_exec(&mut self, cs: &CompositeString) -> Result<Reg, Thrown> {
        use mago_span::HasSpan;
        self.cx.diag(
            rhp_values::E_DEPRECATED,
            cs.span().start.offset,
            "The backtick (`) operator is deprecated, use shell_exec() instead".into(),
        );
        let cmd = self.compile_composite_parts(cs)?;
        let (name, fallback) = (b"shell_exec".to_vec(), None);
        let base = self.alloc_temps(1);
        self.emit(Instr::MovTake {
            dst: base,
            src: cmd,
        });
        let name = self.intern_name(&name);
        let fallback = self.intern_fallback(&fallback);
        let dst = self.alloc_temp();
        self.emit(Instr::Call {
            dst,
            name,
            base,
            argc: 1,
            fallback,
            flags: rhp_bytecode::CallFlags::default(),
            site: 0,
        });
        Ok(dst)
    }

    /// Interpolated (`"...$x..."`) and heredoc strings: concatenate the parts,
    /// stringifying each via `Concat` (which routes to `ops::concat` →
    /// `conv::to_string_bytes`).
    fn compile_composite(&mut self, cs: &CompositeString) -> Result<Reg, Thrown> {
        if matches!(cs, CompositeString::ShellExecute(_)) {
            return self.compile_shell_exec(cs);
        }
        self.compile_composite_parts(cs)
    }

    fn compile_composite_parts(&mut self, cs: &CompositeString) -> Result<Reg, Thrown> {
        let parts = match cs {
            CompositeString::Interpolated(i) => &i.parts,
            CompositeString::Document(d) => &d.parts,
            CompositeString::ShellExecute(s) => &s.parts,
        };
        // Start from "" so every part is stringified uniformly.
        let dst = self.alloc_temp();
        let empty = self.intern_const(Value::str(""));
        self.emit(Instr::LoadConst { dst, k: empty });
        let mark = self.next_temp;
        use crate::parse::cst::DocumentKind;
        let escapes = !matches!(cs, CompositeString::Document(d) if d.kind == DocumentKind::Nowdoc);
        for part in parts.iter() {
            self.reclaim_temps(mark);
            let pr = match part {
                StringPart::Literal(l) => {
                    if escapes {
                        self.octal_overflow_warnings(l.raw, l.span.start.offset);
                    }
                    let v = l.value.unwrap_or(l.raw).to_vec();
                    let r = self.alloc_temp();
                    let k = self.intern_const(Value::str(v));
                    self.emit(Instr::LoadConst { dst: r, k });
                    r
                }
                // Simple syntax `"$a[key]"`: an unquoted key is a string
                // literal, not a constant.
                StringPart::Expression(Expression::ArrayAccess(aa))
                    if matches!(aa.index, Expression::Identifier(_)) =>
                {
                    let Expression::Identifier(id) = aa.index else {
                        unreachable!()
                    };
                    let k = self.intern_const(Value::str(id.value()));
                    let key = self.alloc_temp();
                    self.emit(Instr::LoadConst { dst: key, k });
                    let r = self.alloc_temp();
                    if is_globals_var(aa.array) {
                        self.emit(Instr::FetchGlobal {
                            dst: r,
                            name: key,
                            write: false,
                        });
                    } else {
                        let arr = self.compile_expr(aa.array)?;
                        self.emit(Instr::DimFetch { dst: r, arr, key });
                    }
                    r
                }
                StringPart::Expression(Expression::Variable(Variable::Indirect(iv))) => {
                    use mago_span::HasSpan;
                    // The encaps list's lineno: its first part's.
                    let list_line = parts
                        .first()
                        .map_or(self.cur_line, |p| self.cx.line_of(p.span().start.offset));
                    self.compile_dollar_brace(iv, list_line)?
                }
                StringPart::Expression(e) => self.compile_expr(e)?,
                StringPart::BracedExpression(b) => self.compile_expr(b.expression)?,
            };
            let instr = Instr::Concat { dst, a: dst, b: pr };
            match part {
                StringPart::Expression(e) => self.emit_after(e, instr),
                StringPart::BracedExpression(b) => self.emit_after(b.expression, instr),
                StringPart::Literal(_) => self.emit(instr),
            }
        }
        Ok(dst)
    }

    /// `"${name}"`, `"${name[expr]}"` (php 8.2: "Using ${var} in strings is
    /// deprecated") and `"${expr}"` (a variable variable, deprecated too).
    fn compile_dollar_brace(
        &mut self,
        iv: &crate::parse::cst::IndirectVariable,
        list_line: u32,
    ) -> Result<Reg, Thrown> {
        let at = iv.dollar_left_brace.start.offset;
        let src = self.cx.src;
        let name =
            crate::strings::dollar_brace_varname(src, iv.dollar_left_brace.end.offset as usize);
        let Some(name) = name else {
            // zend_compile_encaps_list, at the list's line; the fetch runs
            // at the variable's own line.
            self.cx.diag_line(
                rhp_values::E_DEPRECATED,
                at,
                list_line,
                "Using ${expr} (variable variables) in strings is deprecated, use {${expr}} instead".into(),
            );
            let saved = std::mem::replace(&mut self.cur_line, self.cx.line_of(at));
            let r = self.compile_variable(&Variable::Indirect(iv.clone()));
            self.cur_line = saved;
            return r;
        };
        self.cx.diag(
            rhp_values::E_DEPRECATED,
            at,
            "Using ${var} in strings is deprecated, use {$var} instead".into(),
        );
        let var = |this: &mut Self| -> Reg {
            if name == b"this" || name == b"GLOBALS" {
                let k = this.intern_const(Value::str(name));
                let n = this.alloc_temp();
                this.emit(Instr::LoadConst { dst: n, k });
                let dst = this.alloc_temp();
                this.emit(Instr::FetchVarVar {
                    dst,
                    name: n,
                    mode: VarFetch::Read,
                });
                dst
            } else {
                this.cv(name)
            }
        };
        match iv.expression {
            Expression::ArrayAccess(aa) => {
                let arr = var(self);
                let key = self.compile_expr(aa.index)?;
                let dst = self.alloc_temp();
                let read = self.with_literal_key(Instr::DimFetch { dst, arr, key }, aa.index);
                self.emit(read);
                Ok(dst)
            }
            _ => Ok(var(self)),
        }
    }

    fn compile_constant(&mut self, id: &Identifier) -> Result<Reg, Thrown> {
        let name = identifier_name(id);
        let dst = self.alloc_temp();
        // `namespace\true` and `a\true` are ordinary constants.
        if matches!(id, Identifier::Qualified(_)) {
            let (primary, _) = self.cx.resolve_name(id, NameKind::Const);
            let n = self.intern_name(&primary);
            self.emit(Instr::FetchConst {
                dst,
                name: n,
                fallback: rhp_bytecode::NO_NAME,
                site: 0,
            });
            return Ok(dst);
        }
        // zend_get_halt_offset_constant: the file's own halt offset.
        if let Some(n) = self.cx.halt_offset {
            let halt = match id {
                Identifier::Local(l) => l.value == b"__COMPILER_HALT_OFFSET__",
                Identifier::FullyQualified(f) => f.value == b"\\__COMPILER_HALT_OFFSET__",
                Identifier::Qualified(_) => false,
            };
            if halt {
                self.emit(Instr::LoadInt { dst, n });
                return Ok(dst);
            }
        }
        match name {
            b"true" | b"TRUE" | b"True" => self.emit(Instr::LoadBool { dst, b: true }),
            b"false" | b"FALSE" | b"False" => self.emit(Instr::LoadBool { dst, b: false }),
            b"null" | b"NULL" | b"Null" => self.emit(Instr::LoadNull { dst }),
            _ => {
                let (primary, fallback) = self.cx.resolve_name(id, NameKind::Const);
                let n = self.intern_name(&primary);
                let fb = self.intern_fallback(&fallback);
                self.emit(Instr::FetchConst {
                    dst,
                    name: n,
                    fallback: fb,
                    site: 0,
                });
            }
        }
        Ok(dst)
    }

    /// Lower `include`/`require`/`*_once $path` to an `Include` opcode; the VM
    /// resolves, compiles and runs the file at runtime, leaving its return in `dst`.
    fn compile_include(
        &mut self,
        path_expr: &Expression,
        kind: IncludeKind,
    ) -> Result<Reg, Thrown> {
        let path = self.compile_expr(path_expr)?;
        let dst = self.alloc_temp();
        self.emit_at_operand_line(path_expr, Instr::Include { dst, path, kind });
        Ok(dst)
    }

    /// Emit an include/eval opcode at its operand's line: php's
    /// ZEND_AST_INCLUDE_OR_EVAL takes its child's lineno (a heredoc's is
    /// the line its body starts on).
    fn emit_at_operand_line(&mut self, operand: &Expression, instr: Instr) {
        use crate::parse::cst::{CompositeString, Literal};
        use mago_span::HasSpan;
        let mut line = self.cx.line_of(operand.span().start.offset);
        let doc = match operand {
            Expression::CompositeString(CompositeString::Document(_)) => true,
            Expression::Literal(Literal::String(s)) => s.raw.starts_with(b"<<<"),
            _ => false,
        };
        if doc {
            line += 1;
        }
        let saved = std::mem::replace(&mut self.cur_line, line);
        self.emit(instr);
        self.cur_line = saved;
    }

    fn compile_construct(&mut self, c: &Construct) -> Result<Reg, Thrown> {
        match c {
            Construct::Print(p) => {
                let src = self.compile_expr(p.value)?;
                let dst = self.alloc_temp();
                self.emit(Instr::Print { dst, src });
                Ok(dst)
            }
            Construct::Eval(e) => {
                let src = self.compile_expr(e.value)?;
                let dst = self.alloc_temp();
                self.emit_at_operand_line(e.value, Instr::Eval { dst, src });
                Ok(dst)
            }
            Construct::Include(i) => self.compile_include(i.value, IncludeKind::Include),
            Construct::IncludeOnce(i) => self.compile_include(i.value, IncludeKind::IncludeOnce),
            Construct::Require(i) => self.compile_include(i.value, IncludeKind::Require),
            Construct::RequireOnce(i) => self.compile_include(i.value, IncludeKind::RequireOnce),
            Construct::Isset(i) => {
                // (The operands' temporaries come after the result.)
                let dst = self.alloc_temp();
                // AND over each operand: true iff every value is non-null.
                let jumps = self.compile_isset_tests(i)?;
                if let [(pos, r, true)] = jumps[..] {
                    // One dimension or property: its test is the answer.
                    debug_assert_eq!(pos + 1, self.code.len());
                    self.drop_last();
                    return Ok(r);
                }
                self.emit(Instr::LoadBool { dst, b: true });
                let jend = self.code.len();
                self.emit(Instr::Nop); // Jmp end
                let lfalse = self.here();
                self.emit(Instr::LoadBool { dst, b: false });
                let lend = self.here();
                for (pos, r, is_bool) in jumps {
                    self.code[pos] = if is_bool {
                        Instr::JmpFalse {
                            cond: r,
                            target: lfalse,
                        }
                    } else {
                        Instr::JmpNull {
                            src: r,
                            target: lfalse,
                        }
                    };
                }
                self.code[jend] = Instr::Jmp { target: lend };
                Ok(dst)
            }
            Construct::Empty(e) => {
                // `empty($o->prop)` = !isset($o->prop) || !$o->prop: an
                // inaccessible / unset property is empty (no error), via
                // `__isset` then `__get` like php.
                let v = crate::util::unparen(e.value);
                let this = crate::util::is_this(v);
                if !this
                    && matches!(
                        v,
                        Expression::Access(
                            Access::Property(_)
                                | Access::NullSafeProperty(_)
                                | Access::StaticProperty(_)
                        ) | Expression::ArrayAccess(_)
                            | Expression::Variable(Variable::Indirect(_) | Variable::Nested(_))
                    )
                {
                    let (r, jumps) =
                        self.chain_scope(true, |c| c.isset_or_empty(v, Quiet::Empty))?;
                    self.end_chain(jumps, Instr::LoadBool { dst: r, b: true });
                    return Ok(r);
                }
                // empty(x) == !to_bool(x); absent/null -> true (Not handles it).
                let r = if this {
                    self.cv(b"this")
                } else {
                    self.compile_quiet(v)?
                };
                // A variable is read quietly (ZEND_ISSET_ISEMPTY_CV / _THIS).
                let r = if r < self.num_cvs {
                    let t = self.alloc_temp();
                    self.emit(Instr::MovIs { dst: t, src: r });
                    t
                } else {
                    r
                };
                let dst = self.alloc_temp();
                self.emit(Instr::Not { dst, a: r });
                Ok(dst)
            }
            Construct::Exit(e) => self.compile_exit(e.arguments.as_ref()),
            Construct::Die(d) => self.compile_exit(d.arguments.as_ref()),
        }
    }

    /// `exit`/`die` with an optional single argument (a status int or a message
    /// string to print). Evaluates the argument (or null) and emits `Exit`.
    fn compile_exit(
        &mut self,
        arguments: Option<&crate::parse::cst::ArgumentList>,
    ) -> Result<Reg, Thrown> {
        // php 8.4: exit(int|string $status = 0), named arguments included.
        let arg = match arguments.and_then(|a| a.arguments.first()) {
            Some(Argument::Positional(p)) => self.compile_expr(p.value)?,
            Some(Argument::Named(n)) if n.name.value == b"status" => self.compile_expr(n.value)?,
            _ => Reg::MAX,
        };
        self.emit(Instr::Exit { arg });
        // `exit` never returns a value, but expressions expect a result register.
        let dst = self.alloc_temp();
        self.emit(Instr::LoadNull { dst });
        Ok(dst)
    }

    /// `yield` / `yield $v` / `yield $k => $v`. The result register receives the
    /// value sent in via `Generator::send()` when execution resumes.
    fn compile_yield(&mut self, y: &crate::parse::cst::Yield) -> Result<Reg, Thrown> {
        use crate::parse::cst::Yield;
        self.mark_generator()?;
        let (key, value) = match y {
            Yield::Value(v) => {
                let value = match v.value {
                    // A by-reference generator yields a reference to the
                    // variable / element / property (ZEND_YIELD, BP_VAR_W).
                    Some(e) if self.returns_ref => self.compile_yield_ref(e)?,
                    Some(e) => self.compile_expr(e)?,
                    None => {
                        let t = self.alloc_temp();
                        self.emit(Instr::LoadNull { dst: t });
                        if self.returns_ref {
                            // A bare `yield` yields null, without the
                            // "Only variable references" notice.
                            let r = self.alloc_temp();
                            self.emit(Instr::MakeRefVal { dst: r, src: t });
                            r
                        } else {
                            t
                        }
                    }
                };
                (Reg::MAX, value)
            }
            Yield::Pair(p) => {
                let key = self.compile_expr(p.key)?;
                let value = if self.returns_ref {
                    self.compile_yield_ref(p.value)?
                } else {
                    self.compile_expr(p.value)?
                };
                (key, value)
            }
            Yield::From(_) if self.returns_ref => {
                return Err(compile_error(
                    "Cannot use \"yield from\" inside a by-reference generator",
                    self.cur_line,
                ))
            }
            Yield::From(yf) => return self.compile_yield_from(yf.iterator),
        };
        let dst = self.alloc_temp();
        self.emit(Instr::Yield { dst, key, value });
        Ok(dst)
    }

    /// zend_mark_function_as_generator: `yield` needs a function whose
    /// return type admits a Generator.
    fn mark_generator(&mut self) -> Result<(), Thrown> {
        if self.scope_kind == ScopeKind::Main {
            return Err(compile_error(
                "The \"yield\" expression can only be used inside a function",
                self.cur_line,
            ));
        }
        Ok(())
    }

    /// zend_compile_params: "Returning by reference from a void function
    /// is deprecated" (`function &f(): void`).
    pub(crate) fn check_void_by_ref(&self, display: &str, hint: Option<&crate::parse::cst::Hint>) {
        use mago_span::HasSpan;
        let (Some(t), Some(h)) = (&self.ret_type, hint) else {
            return;
        };
        if self.returns_ref && t.kinds.contains(&rhp_bytecode::TypeKind::Void) {
            self.cx.diag(
                rhp_values::E_DEPRECATED,
                h.span().start.offset,
                format!("{display}(): Returning by reference from a void function is deprecated"),
            );
        }
    }

    /// zend_mark_function_as_generator's return type check. php runs it
    /// after the parameters, at the declaration's line.
    pub(crate) fn check_generator_type(&self, line: u32) -> Result<(), Thrown> {
        if !self.is_generator {
            return Ok(());
        }
        let Some(t) = &self.ret_type else {
            return Ok(());
        };
        let (mask, _) = crate::checks::type_mask(t);
        let named = t.kinds.iter().any(|k| match k {
            rhp_bytecode::TypeKind::Named(n) => [&b"traversable"[..], b"iterator", b"generator"]
                .iter()
                .any(|g| n.as_bytes().eq_ignore_ascii_case(g)),
            rhp_bytecode::TypeKind::Iterable => true,
            _ => false,
        });
        if mask & crate::checks::OBJECT == 0 && !named {
            return Err(compile_error(
                format!(
                    "Generator return type must be a supertype of Generator, {} given",
                    crate::checks::type_string(t)
                ),
                line,
            ));
        }
        Ok(())
    }

    /// The value a by-reference generator yields: a reference to a variable
    /// / element / property, or a by-reference call's result; anything else
    /// is a plain value, which the VM's `Yield` answers with php's "Only
    /// variable references should be yielded by reference" notice.
    fn compile_yield_ref(&mut self, e: &Expression) -> Result<Reg, Thrown> {
        self.compile_ref_source(e)
    }

    /// `yield from $iterable` (ZEND_YIELD_FROM): `YieldFrom` delegates to a
    /// Generator (the frame resumes at `end` with its return value in
    /// `dst`); an array or other Traversable falls through to a
    /// foreach-style loop re-yielding each element, keys preserved, and
    /// evaluates to null.
    fn compile_yield_from(&mut self, iterable: &Expression) -> Result<Reg, Thrown> {
        let src = self.compile_expr(iterable)?;
        let dst = self.alloc_temp();
        self.alloc_temp(); // arr_reg - 1: the current value (see FeReset)
        let arr_reg = self.alloc_temp();
        let pos_reg = self.alloc_temp();
        self.alloc_temp(); // pos_reg + 1: the iterator handle (see FeReset)
        let key_cv = self.alloc_temp();
        let val_cv = self.alloc_temp();

        let yf_pos = self.code.len();
        self.emit(Instr::Nop); // YieldFrom
        let reset_pos = self.code.len();
        self.emit(Instr::Nop); // FeReset
        let fetch_label = self.here();
        let fetch_pos = self.code.len();
        self.emit(Instr::Nop); // FeFetch
        self.emit(Instr::YieldValues {
            key: key_cv,
            value: val_cv,
        });
        self.emit(Instr::Jmp {
            target: fetch_label,
        });
        let end = self.here();
        self.code[yf_pos] = Instr::YieldFrom { dst, src, end };
        self.code[reset_pos] = Instr::FeReset {
            arr_reg,
            pos_reg,
            src,
            end,
            delegate: true,
        };
        self.code[fetch_pos] = Instr::FeFetch {
            arr_reg,
            pos_reg,
            key_cv,
            val_cv,
            end,
        };
        // The delegation is over: what the iterator holds and its handle go.
        self.emit(Instr::ClearTemps {
            from: arr_reg - 1,
            to: arr_reg,
        });
        self.emit(Instr::ClearTemps {
            from: pos_reg + 1,
            to: pos_reg + 2,
        });
        Ok(dst)
    }

    /// Load a byte-string constant into a fresh register.
    pub(crate) fn load_string_const(&mut self, bytes: &[u8]) -> Reg {
        let k = self.intern_const(Value::str(bytes));
        let dst = self.alloc_temp();
        self.emit(Instr::LoadConst { dst, k });
        dst
    }

    /// Build a two-element `[first, second-string]` array (a callable pair).
    pub(crate) fn build_pair(&mut self, first: Reg, second: &[u8]) -> Reg {
        let arr = self.alloc_temp();
        self.emit(Instr::NewArray { dst: arr, cap: 2 });
        self.emit(Instr::ArrPush { arr, val: first });
        let s = self.load_string_const(second);
        self.emit(Instr::ArrPush { arr, val: s });
        arr
    }

    /// [`Self::build_pair`] with the method named by a selector, which may
    /// be dynamic (`$o->$name(...)`, `$o->{expr}(...)`).
    pub(crate) fn build_pair_sel(
        &mut self,
        first: Reg,
        sel: &crate::parse::cst::ClassLikeMemberSelector,
    ) -> Result<Reg, Thrown> {
        if let ClassLikeMemberSelector::Identifier(li) = sel {
            return Ok(self.build_pair(first, li.value));
        }
        let name = match self.compile_selector(sel)? {
            crate::oop::Sel::Dyn(r) => r,
            crate::oop::Sel::Static(_) => unreachable!("identifier handled above"),
        };
        let arr = self.alloc_temp();
        self.emit(Instr::NewArray { dst: arr, cap: 2 });
        self.emit(Instr::ArrPush { arr, val: first });
        self.emit(Instr::ArrPush { arr, val: name });
        Ok(arr)
    }
}

/// Does a function body contain a top-level `yield` (making it a generator)?
/// Does not descend into nested function-likes (their yields are their own).
pub(crate) fn block_has_yield(stmts: &crate::parse::cst::Sequence<Statement>) -> bool {
    stmts.iter().any(stmt_has_yield)
}

pub(crate) fn stmt_has_yield(s: &Statement) -> bool {
    node_has_yield(Node::Statement(s))
}

pub(crate) fn expr_has_yield(e: &Expression) -> bool {
    node_has_yield(Node::Expression(e))
}

/// Any `yield` / `yield from` below `node`, not counting nested function-likes
/// and class bodies (their yields are their own).
fn node_has_yield(node: Node) -> bool {
    match node {
        Node::Expression(Expression::Yield(_)) => return true,
        Node::Closure(_)
        | Node::ArrowFunction(_)
        | Node::Function(_)
        | Node::Class(_)
        | Node::Interface(_)
        | Node::Trait(_)
        | Node::Enum(_)
        | Node::AttributeList(_) => return false,
        Node::AnonymousClass(ac) => {
            return ac
                .argument_list
                .as_ref()
                .is_some_and(|l| node_has_yield(Node::PartialArgumentList(l)));
        }
        _ => {}
    }
    let mut found = false;
    node.visit_children(|ch| found = found || crate::deep_node(ch, || node_has_yield(ch)));
    found
}

/// The object (or class, or array) of a chain link that nullsafe
/// short-circuiting runs through. (php's syntax tree has no parentheses.)
fn chain_object<'a>(e: &'a Expression<'a>) -> Option<&'a Expression<'a>> {
    use crate::parse::cst::Call;
    let object = match e {
        Expression::Access(Access::Property(p)) => Some(p.object),
        Expression::Access(Access::NullSafeProperty(p)) => Some(p.object),
        Expression::Access(Access::StaticProperty(p)) => Some(p.class),
        Expression::Call(Call::Method(c)) => Some(c.object),
        Expression::Call(Call::NullSafeMethod(c)) => Some(c.object),
        Expression::Call(Call::StaticMethod(c)) => Some(c.class),
        Expression::ArrayAccess(a) => Some(a.array),
        _ => None,
    };
    object.map(crate::util::unparen)
}

/// Whether `e` reads an element or a property.
fn is_fetch(e: &Expression) -> bool {
    match e {
        Expression::ArrayAccess(_) => true,
        Expression::Access(a) => !matches!(a, Access::ClassConstant(_)),
        _ => false,
    }
}

fn expr_kind(e: &Expression) -> &'static str {
    match e {
        Expression::CompositeString(_) => "interpolated-string",
        Expression::Match(_) => "match",
        Expression::Closure(_) => "closure",
        Expression::ArrayAccess(_) => "array-access",
        Expression::Throw(_) => "throw",
        _ => "this",
    }
}

/// The truth value of a literal (`0`, `'x'`, `true`, `null`, ...), which
/// php's compiler knows as a constant, or of `!` and `&&` / `||` over
/// such constants (zend_compile_short_circuiting's constant result).
pub(crate) fn literal_bool(e: &Expression) -> Option<bool> {
    let mut e = e;
    while let Expression::Parenthesized(p) = e {
        e = p.expression;
    }
    match e {
        Expression::UnaryPrefix(u) if matches!(u.operator, UnaryPrefixOperator::Not(_)) => {
            literal_bool(u.operand).map(|v| !v)
        }
        Expression::Binary(b) => {
            let is_and = match b.operator {
                BinaryOperator::And(_) | BinaryOperator::LowAnd(_) => true,
                BinaryOperator::Or(_) | BinaryOperator::LowOr(_) => false,
                _ => return None,
            };
            match rhp_values::stack::deep(|| literal_bool(b.lhs))? {
                v if v != is_and => Some(v),
                _ => literal_bool(b.rhs),
            }
        }
        Expression::Literal(l) => Some(rhp_values::conv::to_bool(&crate::fold::literal_value(l))),
        Expression::ConstantAccess(ca) => {
            let n = ca.name.value();
            let n = n.strip_prefix(b"\\").unwrap_or(n);
            if n.eq_ignore_ascii_case(b"true") {
                Some(true)
            } else if n.eq_ignore_ascii_case(b"false") || n.eq_ignore_ascii_case(b"null") {
                Some(false)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// The offset of the first placeholder in the argument list of a call that
/// can't be partially applied.
pub(crate) fn refused_placeholder(args: &crate::parse::cst::ArgumentList) -> Option<u32> {
    args.arguments.iter().find_map(|a| match a.value() {
        Expression::Error(span) => Some(span.start.offset),
        _ => None,
    })
}
