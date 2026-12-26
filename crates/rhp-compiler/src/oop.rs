//! Object expressions: class references, member names, property access and `new`.

use crate::assign::{CursorStep, LvalRoot};
use crate::parse::cst::{Access, ClassLikeMemberSelector, Expression, Variable};
use mago_span::HasSpan;
use rhp_bytecode::{ClassRef, Instr, NIdx, Quiet, Reg, VarFetch};
use rhp_values::{Thrown, Value};

use crate::assign::is_globals_var;
use crate::builder::ProtoBuilder;
use crate::builder::ScopeKind;
use crate::calls::{has_named, has_spread, ArgRefTarget};
use crate::decl::compile_anon_class;
use crate::fold::fold_const;
use crate::util::{compile_error, is_superglobal, strip_dollar};

/// zend_zval_value_name of a compile-time constant.
pub(crate) fn value_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(true) => "true",
        Value::Bool(false) => "false",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Str(_) => "string",
        Value::Array(_) => "array",
        _ => "object",
    }
}

/// A compiled member selector: a static interned name, or a runtime name in a
/// register (dynamic `$o->$x` / `$o->{expr}`).
#[derive(Clone, Copy)]
pub(crate) enum Sel {
    Static(NIdx),
    Dyn(Reg),
}

impl ProtoBuilder<'_> {
    /// Resolve the class part of `new`/`::`/`instanceof` to a `ClassRef`.
    pub(crate) fn class_ref(&mut self, expr: &Expression) -> Result<ClassRef, Thrown> {
        match expr {
            Expression::Identifier(id) => Ok(ClassRef::Name(
                self.intern_name(&self.cx.resolve_class_name(id)),
            )),
            Expression::Self_(_) => {
                self.ensure_valid_class_fetch("self")?;
                Ok(ClassRef::SelfClass)
            }
            Expression::Static(_) => {
                self.ensure_valid_class_fetch("static")?;
                Ok(ClassRef::StaticClass)
            }
            Expression::Parent(_) => {
                self.ensure_valid_class_fetch("parent")?;
                Ok(ClassRef::ParentClass)
            }
            other => {
                // zend_compile_class_ref: a constant that is no string.
                if fold_const(self.cx, other).is_ok_and(|v| !matches!(v, Value::Str(_))) {
                    return Err(compile_error("Illegal class name", self.cur_line));
                }
                Ok(ClassRef::Dynamic(self.compile_expr(other)?))
            }
        }
    }

    /// `X::class` (zend_compile_class_name).
    fn compile_class_name(&mut self, class: &Expression) -> Result<Reg, Thrown> {
        let mut e = class;
        while let Expression::Parenthesized(p) = e {
            e = p.expression;
        }
        let class = match e {
            Expression::Identifier(id) => {
                let k = self.intern_const(Value::str(self.cx.resolve_class_name(id)));
                let dst = self.alloc_temp();
                self.emit(Instr::LoadConst { dst, k });
                return Ok(dst);
            }
            Expression::Self_(_) | Expression::Static(_) | Expression::Parent(_) => {
                self.class_ref(e)?
            }
            // zend_try_compile_const_expr_resolve_class_name: a string names
            // the class as written (one leading `\` dropped), or self/parent/
            // static.
            Expression::Literal(crate::parse::cst::Literal::String(s)) => {
                let name = s.value.unwrap_or(s.raw);
                let class = if name.eq_ignore_ascii_case(b"self") {
                    ClassRef::SelfClass
                } else if name.eq_ignore_ascii_case(b"parent") {
                    ClassRef::ParentClass
                } else if name.eq_ignore_ascii_case(b"static") {
                    ClassRef::StaticClass
                } else {
                    let name = name.strip_prefix(b"\\").unwrap_or(name);
                    let k = self.intern_const(Value::str(name));
                    let dst = self.alloc_temp();
                    self.emit(Instr::LoadConst { dst, k });
                    return Ok(dst);
                };
                let kind = std::str::from_utf8(name).unwrap_or("").to_ascii_lowercase();
                self.ensure_valid_class_fetch(&kind)?;
                class
            }
            Expression::Literal(_) => {
                return Err(compile_error("Illegal class name", self.cur_line))
            }
            other => {
                if let Ok(v) = fold_const(self.cx, other) {
                    return Err(compile_error(
                        format!("Cannot use \"::class\" on {}", value_name(&v)),
                        self.cur_line,
                    ));
                }
                ClassRef::Dynamic(self.compile_expr(other)?)
            }
        };
        let dst = self.alloc_temp();
        let const_expr = self.in_const_expr();
        self.emit(Instr::FetchClassName {
            dst,
            class,
            const_expr,
        });
        self.free_class_operand(e, class);
        Ok(dst)
    }

    /// zend_is_scope_known: whether `self`/`parent` are known at compile time.
    pub(crate) fn scope_known(&self) -> bool {
        if self.scope_kind == ScopeKind::Closure {
            return false;
        }
        match self.cx.class_scope.borrow().as_ref() {
            Some(cs) => !cs.is_trait,
            None => matches!(self.scope_kind, ScopeKind::Function | ScopeKind::Method),
        }
    }

    /// zend_ensure_valid_class_fetch_type.
    pub(crate) fn ensure_valid_class_fetch(&self, kind: &str) -> Result<(), Thrown> {
        // Constant expressions check `X::class` only (constexpr.rs).
        if !self.scope_known() || self.in_const_expr() {
            return Ok(());
        }
        let msg = match self.cx.class_scope.borrow().as_ref() {
            None => format!("Cannot use \"{kind}\" when no class scope is active"),
            Some(cs) if kind == "parent" && cs.parent.is_none() => {
                "Cannot use \"parent\" when current class scope has no parent".to_string()
            }
            Some(_) => return Ok(()),
        };
        Err(compile_error(msg, self.cur_line))
    }

    /// [`Self::compile_selector`] for a property name: a constant array is
    /// converted while compiling (zend_delayed_compile_prop), so its "Array
    /// to string conversion" warning comes once, at compile time.
    pub(crate) fn compile_prop_selector(
        &mut self,
        sel: &crate::parse::cst::ClassLikeMemberSelector,
    ) -> Result<Sel, Thrown> {
        if let ClassLikeMemberSelector::Expression(e) = sel {
            if let Ok(Value::Array(_)) = crate::fold::fold_const(self.cx, e.expression) {
                self.cx.diag_line(
                    rhp_values::E_WARNING,
                    mago_span::HasSpan::span(e.expression).start.offset,
                    self.cur_line,
                    "Array to string conversion".into(),
                );
                return Ok(Sel::Static(self.intern_name(b"Array")));
            }
        }
        self.compile_selector(sel)
    }

    /// A member selector as either a static interned name or a runtime name
    /// register (`$o->$x` / `$o->{expr}`).
    pub(crate) fn compile_selector(
        &mut self,
        sel: &crate::parse::cst::ClassLikeMemberSelector,
    ) -> Result<Sel, Thrown> {
        // The name is compiled as an expression.
        if self.scope_kind != crate::builder::ScopeKind::Init {
            self.cur_line = self.cx.line_of(mago_span::HasSpan::span(sel).start.offset);
        }
        match sel {
            ClassLikeMemberSelector::Identifier(li) => Ok(Sel::Static(self.intern_name(li.value))),
            ClassLikeMemberSelector::Variable(Variable::Direct(d)) => {
                Ok(Sel::Dyn(match strip_dollar(d.name) {
                    b"GLOBALS" => {
                        let dst = self.alloc_temp();
                        self.emit(Instr::FetchGlobals { dst });
                        dst
                    }
                    b"this" => self.this_reg(),
                    n => self.cv(n),
                }))
            }
            ClassLikeMemberSelector::Variable(v) => Ok(Sel::Dyn(self.compile_variable(v)?)),
            ClassLikeMemberSelector::Expression(e) => {
                Ok(Sel::Dyn(self.compile_expr(e.expression)?))
            }
            _ => Err(Thrown::unsupported(
                "dynamic member name",
                "variable-variable member names deferred",
            )),
        }
    }

    /// The name of `C::$name` (static) or `C::${expr}` / `C::$$x` (runtime).
    pub(crate) fn static_prop_sel(&mut self, v: &Variable) -> Result<Sel, Thrown> {
        if self.scope_kind != crate::builder::ScopeKind::Init {
            self.cur_line = self.cx.line_of(mago_span::HasSpan::span(v).start.offset);
        }
        match v {
            Variable::Direct(d) => Ok(Sel::Static(self.intern_name(strip_dollar(d.name)))),
            other => Ok(Sel::Dyn(self.var_name_reg(other)?)),
        }
    }

    /// The register holding a variable-variable's *name*: `${expr}` is the
    /// expression's value, `$$x` the value of `$x` (recursively). For a direct
    /// `$x` (only reached as the root of `C::$x` lowering) the name itself.
    pub(crate) fn var_name_reg(&mut self, v: &Variable) -> Result<Reg, Thrown> {
        match v {
            Variable::Indirect(iv) => self.compile_expr(iv.expression),
            Variable::Nested(nv) => self.compile_variable(nv.variable),
            Variable::Direct(d) => Ok(self.load_string_const(strip_dollar(d.name))),
        }
    }

    /// A variable in value context: a CV, or a variable-variable read.
    pub(crate) fn compile_variable(&mut self, v: &Variable) -> Result<Reg, Thrown> {
        match v {
            Variable::Direct(d) => Ok(self.cv(strip_dollar(d.name))),
            other => {
                let name = self.var_name_reg(other)?;
                let dst = self.alloc_temp();
                self.emit(Instr::FetchVarVar {
                    dst,
                    name,
                    mode: VarFetch::Read,
                });
                Ok(dst)
            }
        }
    }

    /// `new class(args) extends P implements I { … }`: declare the class under
    /// its generated name and instantiate it.
    pub(crate) fn compile_new_anon(
        &mut self,
        ac: &crate::parse::cst::AnonymousClass,
    ) -> Result<Reg, Thrown> {
        use crate::parse::cst::PartialArgument;
        let proto = compile_anon_class(self.cx, ac)?;
        let class = ClassRef::Name(self.intern_name(proto.name.as_bytes()));
        self.cx.anon_classes.borrow_mut().push(proto);
        // With arguments, the object exists before they run (ZEND_NEW).
        let early = ac.argument_list.as_ref().is_some_and(|l| {
            !l.arguments.is_empty()
                && l.arguments.iter().all(|a| {
                    matches!(
                        a,
                        PartialArgument::Positional(_) | PartialArgument::Named(_)
                    )
                })
        });
        let obj = early.then(|| {
            let dst = self.alloc_temp();
            let start = self.code.len() as rhp_bytecode::Pc;
            self.emit(Instr::NewObj {
                dst,
                class,
                site: 0,
            });
            (dst, start)
        });
        // `new class(...$a)` / `new class(name: $v)`: the arguments as an
        // array, placed by the constructor's parameters (NewCallV).
        if let (Some((dst, start)), Some(list)) = (obj, &ac.argument_list) {
            let spread = list.arguments.iter().any(|a| {
                matches!(a, PartialArgument::Positional(p) if p.ellipsis.is_some())
                    || matches!(a, PartialArgument::Named(_))
            });
            if spread {
                let v: Vec<crate::parse::cst::Argument> = list
                    .arguments
                    .iter()
                    .filter_map(|a| match a {
                        PartialArgument::Positional(p) => {
                            Some(crate::parse::cst::Argument::Positional(p.clone()))
                        }
                        PartialArgument::Named(n) => {
                            Some(crate::parse::cst::Argument::Named(n.clone()))
                        }
                        _ => None,
                    })
                    .collect();
                // The object exists: its constructor is asked.
                let ctor = self.intern_name(b"__construct");
                let args = self.build_args_array_of(
                    list.left_parenthesis.start.offset,
                    &v,
                    None,
                    Some(ArgRefTarget::Method(dst, ctor)),
                )?;
                self.new_ranges
                    .push((start, self.code.len() as rhp_bytecode::Pc, dst));
                self.emit(Instr::NewCallV { dst, args });
                return Ok(dst);
            }
        }
        let mut v = Vec::new();
        if let Some(list) = &ac.argument_list {
            for arg in list.arguments.iter() {
                match arg {
                    PartialArgument::Positional(p) if p.ellipsis.is_none() => {
                        v.push(crate::parse::cst::Argument::Positional(p.clone()))
                    }
                    PartialArgument::VariadicPlaceholder(_)
                    | PartialArgument::Placeholder(_)
                    | PartialArgument::NamedPlaceholder(_) => {
                        return Err(compile_error(
                            "Cannot create Closure for new expression",
                            self.cur_line,
                        ))
                    }
                    _ => {
                        return Err(Thrown::unsupported(
                            "anonymous class argument",
                            "named or unpacked arguments deferred",
                        ))
                    }
                }
            }
        }
        // By-reference constructor parameters (SEND_VAR_EX / SEND_FUNC_ARG),
        // as for a named class.
        let ctor = self.intern_name(b"__construct");
        self.new_object = obj.map(|(r, _)| r);
        let (base, argc) =
            self.compile_arg_window_of(&v, Some(ArgRefTarget::Static(class, ctor)))?;
        if let Some((dst, start)) = obj {
            self.new_ranges
                .push((start, self.code.len() as rhp_bytecode::Pc, dst));
            self.emit(Instr::NewCall { dst, base, argc });
            return Ok(dst);
        }
        let dst = self.alloc_temp();
        self.emit(Instr::New {
            dst,
            class,
            base,
            argc,
            site: 0,
        });
        Ok(dst)
    }

    pub(crate) fn compile_new(
        &mut self,
        inst: &crate::parse::cst::Instantiation,
    ) -> Result<Reg, Thrown> {
        if let Expression::AnonymousClass(ac) = inst.class {
            return self.compile_new_anon(ac);
        }
        let class = self.class_ref(inst.class)?;
        let args = inst
            .argument_list
            .as_ref()
            .filter(|l| !l.arguments.is_empty());
        let Some(list) = args else {
            let dst = self.alloc_temp();
            self.emit(Instr::New {
                dst,
                class,
                base: 0,
                argc: 0,
                site: 0,
            });
            return Ok(dst);
        };
        // ZEND_NEW creates the object before the arguments run (the ids
        // of nested `new`s follow from that).
        let dst = self.alloc_temp();
        let start = self.code.len() as rhp_bytecode::Pc;
        self.emit(Instr::NewObj {
            dst,
            class,
            site: 0,
        });
        let at = inst.span().start.offset;
        self.known_callee =
            self.spans_lines(list) && self.knows_static(inst.class, b"__construct", at);
        if has_spread(list) || has_named(list) {
            // The object exists: its constructor is asked.
            let ctor = self.intern_name(b"__construct");
            let args = self.build_args_array(Some(list), Some(ArgRefTarget::Method(dst, ctor)))?;
            self.new_ranges
                .push((start, self.code.len() as rhp_bytecode::Pc, dst));
            self.emit(Instr::NewCallV { dst, args });
            return Ok(dst);
        }
        let ctor = self.intern_name(b"__construct");
        self.new_object = Some(dst);
        let (base, argc) =
            self.compile_arg_window_t(Some(list), Some(ArgRefTarget::Static(class, ctor)))?;
        self.new_ranges
            .push((start, self.code.len() as rhp_bytecode::Pc, dst));
        self.emit(Instr::NewCall { dst, base, argc });
        Ok(dst)
    }

    /// Compile `e` in php's BP_VAR_IS mode (an isset / empty / `??` operand):
    /// the property, static-property and dim fetches along its container chain
    /// are quiet (an inaccessible or missing property is null, no access
    /// error, `__isset` consulted before `__get`). Keys, dynamic member names
    /// and anything that is not a fetch compile normally.
    pub(crate) fn compile_quiet(&mut self, e: &Expression) -> Result<Reg, Thrown> {
        let (r, jumps) = self.chain_scope(false, |c| c.fetch_chain(e, Some(Quiet::Value)))?;
        self.end_chain(jumps, Instr::LoadNull { dst: r });
        Ok(r)
    }

    /// Run `f`, which compiles one chain, and return the nullsafe guards that
    /// leave it (zend_short_circuiting_checkpoint). `isset`: the operand of
    /// `isset()` or `empty()`.
    pub(crate) fn chain_scope(
        &mut self,
        isset: bool,
        f: impl FnOnce(&mut Self) -> Result<Reg, Thrown>,
    ) -> Result<(Reg, Vec<(usize, Reg)>), Thrown> {
        let saved = std::mem::take(&mut self.sc_jumps);
        let outer = std::mem::replace(&mut self.sc_isset, isset);
        let waiting = std::mem::take(&mut self.delayed);
        let r = f(self);
        debug_assert!(r.is_err() || self.delayed.is_empty());
        self.delayed = waiting;
        self.sc_isset = outer;
        let jumps = std::mem::replace(&mut self.sc_jumps, saved);
        Ok((r?, jumps))
    }

    /// The nullsafe guards `jumps` go to `load`, the chain's result when an
    /// object is null; the chain itself goes past it.
    pub(crate) fn end_chain(&mut self, jumps: Vec<(usize, Reg)>, load: Instr) {
        if jumps.is_empty() {
            return;
        }
        let jend = self.code.len();
        self.emit(Instr::Nop);
        let lnull = self.here();
        self.emit(load);
        let end = self.here();
        self.code[jend] = Instr::Jmp { target: end };
        for (pos, src) in jumps {
            self.code[pos] = Instr::JmpNull { src, target: lnull };
        }
    }

    /// An instruction of the open chain that waits for the rest of it
    /// (zend_delayed_emit_op).
    fn delay(&mut self, instr: Instr) {
        self.delayed.push((instr, self.cur_line));
    }

    /// zend_delayed_compile_end.
    pub(crate) fn emit_delayed(&mut self) {
        let line = self.cur_line;
        for (instr, at) in std::mem::take(&mut self.delayed) {
            self.cur_line = at;
            self.emit(instr);
        }
        self.cur_line = line;
    }

    /// The whole of a chain of fetches: see [`ProtoBuilder::fetch_link`].
    pub(crate) fn fetch_chain(
        &mut self,
        e: &Expression,
        want: Option<Quiet>,
    ) -> Result<Reg, Thrown> {
        let r = self.fetch_link(e, want)?;
        self.emit_delayed();
        Ok(r)
    }

    /// A read of an element, a property or a variable, as a link of the open
    /// chain (zend_delayed_compile_var): every key and name of a chain runs
    /// before its first fetch, but for what stands before a `?->`. `want`: a
    /// quiet read (BP_VAR_IS). A static property, a global or a variable
    /// variable then gives the answer of `isset()` or `empty()` instead when
    /// that is wanted.
    pub(crate) fn fetch_link(
        &mut self,
        e: &Expression,
        want: Option<Quiet>,
    ) -> Result<Reg, Thrown> {
        rhp_values::stack::deep(|| self.fetch_link_deep(e, want))
    }

    fn fetch_link_deep(&mut self, e: &Expression, want: Option<Quiet>) -> Result<Reg, Thrown> {
        // (What this link is a part of.)
        let part = want.map(|_| Quiet::Value);
        self.sc_inner = 0;
        if want.is_none() {
            // An operand compiled before.
            let addr = e as *const Expression as usize;
            if let Some(&(_, r)) = self.expr_regs.iter().find(|(a, _)| *a == addr) {
                return Ok(r);
            }
        }
        match e {
            Expression::Parenthesized(p) => self.fetch_link(p.expression, want),
            Expression::ArrayAccess(aa) if is_globals_var(aa.array) => {
                let name = self.compile_expr(aa.index)?;
                let dst = self.alloc_temp();
                self.delay(match want {
                    Some(want) => Instr::FetchGlobalIs { dst, name, want },
                    None => Instr::FetchGlobal {
                        dst,
                        name,
                        write: false,
                    },
                });
                Ok(dst)
            }
            Expression::ArrayAccess(aa) => {
                let arr = self.fetch_link(aa.array, part)?;
                let key = self.compile_expr(aa.index)?;
                let dst = self.alloc_temp();
                if want.is_some() {
                    let read = self.with_literal_key(Instr::DimFetchIs { dst, arr, key }, aa.index);
                    self.delay(read);
                    return Ok(dst);
                }
                let read = self.with_literal_key(Instr::DimFetch { dst, arr, key }, aa.index);
                self.delay(read);
                // FETCH_DIM_R frees a call's result once the element is
                // out, so the rest of the statement no longer holds it.
                if matches!(aa.array, Expression::Call(_)) && arr >= self.num_cvs {
                    self.delay(Instr::LoadNull { dst: arr });
                }
                Ok(dst)
            }
            Expression::Access(Access::Property(pa)) => {
                let obj = self.fetch_link(pa.object, part)?;
                self.fetch_link_prop(obj, &pa.property, want.is_some())
            }
            Expression::Access(Access::NullSafeProperty(npa)) => {
                // `$o?->p`: null short-circuits the whole chain. ($this is
                // never null.)
                let obj = self.fetch_link(npa.object, part)?;
                self.emit_delayed();
                if !crate::util::is_this(npa.object) {
                    self.nullsafe_guard(obj, want.is_some());
                }
                self.fetch_link_prop(obj, &npa.property, want.is_some())
            }
            Expression::Access(Access::StaticProperty(spa)) => {
                self.mark_inner(spa.class);
                let class = self.fetch_class_ref(spa.class)?;
                let sel = self.static_prop_sel(&spa.property)?;
                let dst = self.alloc_temp();
                self.delay(match (sel, want) {
                    (Sel::Static(name), None) => Instr::FetchStaticProp {
                        dst,
                        class,
                        name,
                        write: false,
                        site: 0,
                    },
                    (Sel::Dyn(name), None) => Instr::FetchStaticPropDyn {
                        dst,
                        class,
                        name,
                        write: false,
                    },
                    (Sel::Static(name), Some(want)) => Instr::FetchStaticPropIs {
                        dst,
                        class,
                        name,
                        want,
                    },
                    (Sel::Dyn(name), Some(want)) => Instr::FetchStaticPropDynIs {
                        dst,
                        class,
                        name,
                        want,
                    },
                });
                Ok(dst)
            }
            Expression::Variable(v @ (Variable::Indirect(_) | Variable::Nested(_)))
                if !crate::util::is_this(e) =>
            {
                let name = self.var_name_reg(v)?;
                let dst = self.alloc_temp();
                self.delay(Instr::FetchVarVar {
                    dst,
                    name,
                    mode: want.map_or(VarFetch::Read, VarFetch::Quiet),
                });
                Ok(dst)
            }
            _ => {
                debug_assert!(self.delayed.is_empty());
                self.mark_inner(e);
                if let Expression::Call(crate::parse::cst::Call::NullSafeMethod(c)) = e {
                    if want.is_some() {
                        self.sc_quiet = c.object as *const Expression as usize;
                    }
                }
                self.compile_expr(e)
            }
        }
    }

    fn fetch_link_prop(
        &mut self,
        obj: Reg,
        sel: &ClassLikeMemberSelector,
        quiet: bool,
    ) -> Result<Reg, Thrown> {
        let sel = self.compile_prop_selector(sel)?;
        let dst = self.alloc_temp();
        let site = 0;
        self.delay(match (sel, quiet) {
            (Sel::Static(name), false) => Instr::FetchProp {
                dst,
                obj,
                name,
                site,
            },
            (Sel::Dyn(name), false) => Instr::FetchPropDyn { dst, obj, name },
            (Sel::Static(name), true) => Instr::FetchPropIs {
                dst,
                obj,
                name,
                site,
            },
            (Sel::Dyn(name), true) => Instr::FetchPropDynIs { dst, obj, name },
        });
        Ok(dst)
    }

    /// The object of a property write: a property access or ArrayAccess
    /// element there is php's BP_VAR_W fetch (`$o->a->b = v` fetches
    /// `$o->a` for writing).
    pub(crate) fn compile_write_object(&mut self, e: &Expression) -> Result<Reg, Thrown> {
        let mut steps = Vec::new();
        let root = self.write_object_steps(e, &mut steps, false)?;
        Ok(self.emit_write_fetches(root, &steps))
    }

    /// The parts of [`Self::compile_write_object`] php evaluates before the
    /// assigned value (zend_delayed_compile_var): offsets, names, and an
    /// object that is no fetch. The fetches themselves run after the value
    /// ([`Self::emit_write_fetches`]). `memoized`: the target of `??=`, whose
    /// parts are read twice.
    pub(crate) fn write_object_steps(
        &mut self,
        e: &Expression,
        steps: &mut Vec<CursorStep>,
        memoized: bool,
    ) -> Result<LvalRoot, Thrown> {
        match e {
            // `$a[]->p = v`: FETCH_DIM_W with no dimension. An array gets a
            // null element, so the property write then fails ("Attempt to
            // assign property on null"); an ArrayAccess object gives
            // offsetGet(null)'s object.
            Expression::ArrayAppend(ap) if !is_globals_var(ap.array) => {
                let root = self.write_object_steps(ap.array, steps, memoized)?;
                steps.push(CursorStep::Append);
                Ok(root)
            }
            Expression::ArrayAccess(aa) if is_globals_var(aa.array) => {
                Ok(LvalRoot::Global(self.compile_expr(aa.index)?))
            }
            Expression::ArrayAccess(aa) => {
                let root = self.write_object_steps(aa.array, steps, memoized)?;
                let key = self.compile_expr(aa.index)?;
                steps.push(CursorStep::Key(key));
                Ok(root)
            }
            Expression::Access(Access::StaticProperty(spa)) => {
                let class = if memoized {
                    self.class_ref(spa.class)?
                } else {
                    self.fetch_class_ref(spa.class)?
                };
                Ok(match self.static_prop_sel(&spa.property)? {
                    Sel::Static(name) => LvalRoot::StaticProp(class, name),
                    Sel::Dyn(name) => LvalRoot::StaticPropDyn(class, name),
                })
            }
            Expression::Access(Access::Property(pa)) => {
                let root = self.write_object_steps(pa.object, steps, memoized)?;
                steps.push(match self.compile_prop_selector(&pa.property)? {
                    Sel::Static(name) => CursorStep::Prop(name),
                    Sel::Dyn(name) => CursorStep::PropDyn(name),
                });
                Ok(root)
            }
            Expression::Variable(v @ (Variable::Indirect(_) | Variable::Nested(_))) => {
                Ok(LvalRoot::VarVar(self.var_name_reg(v)?))
            }
            _ if memoized => Ok(LvalRoot::Cv(self.compile_quiet(e)?)),
            _ => Ok(LvalRoot::Cv(self.compile_expr(e)?)),
        }
    }

    /// The BP_VAR_W fetches of `steps` below `root`: the register of the
    /// object they lead to.
    pub(crate) fn emit_write_fetches(&mut self, root: LvalRoot, steps: &[CursorStep]) -> Reg {
        let mut cur = match root {
            LvalRoot::Cv(r) => r,
            root => {
                let dst = self.alloc_temp();
                self.emit(match root {
                    LvalRoot::StaticProp(class, name) => Instr::FetchStaticProp {
                        dst,
                        class,
                        name,
                        write: true,
                        site: 0,
                    },
                    LvalRoot::StaticPropDyn(class, name) => Instr::FetchStaticPropDyn {
                        dst,
                        class,
                        name,
                        write: true,
                    },
                    LvalRoot::VarVar(name) => Instr::FetchVarVar {
                        dst,
                        name,
                        mode: VarFetch::Write,
                    },
                    LvalRoot::Global(name) => Instr::FetchGlobal {
                        dst,
                        name,
                        write: true,
                    },
                    LvalRoot::Cv(_) => unreachable!("handled above"),
                });
                dst
            }
        };
        for step in steps {
            let dst = self.alloc_temp();
            self.emit(match *step {
                CursorStep::Key(key) => Instr::DimFetchW { dst, arr: cur, key },
                CursorStep::Append => Instr::DimAppendW { dst, arr: cur },
                CursorStep::Prop(name) => Instr::FetchPropW {
                    dst,
                    obj: cur,
                    name,
                },
                CursorStep::PropDyn(name) => Instr::FetchPropDynW {
                    dst,
                    obj: cur,
                    name,
                },
            });
            cur = dst;
        }
        cur
    }

    /// `C::$s` as the object of a property write or unset.
    fn static_prop_object(
        &mut self,
        spa: &crate::parse::cst::StaticPropertyAccess,
    ) -> Result<Reg, Thrown> {
        let class = self.fetch_class_ref(spa.class)?;
        let dst = self.alloc_temp();
        match self.static_prop_sel(&spa.property)? {
            Sel::Static(name) => self.emit(Instr::FetchStaticProp {
                dst,
                class,
                name,
                write: true,
                site: 0,
            }),
            Sel::Dyn(name) => self.emit(Instr::FetchStaticPropDyn {
                dst,
                class,
                name,
                write: true,
            }),
        }
        Ok(dst)
    }

    /// The object of `unset($o->p)`: php fetches the properties along it
    /// with BP_VAR_UNSET, which `get_property_ptr_ptr` serves like a write
    /// (SimpleXML creates a missing element); elements are read.
    pub(crate) fn compile_unset_object(&mut self, e: &Expression) -> Result<Reg, Thrown> {
        match e {
            Expression::ArrayAccess(aa) if !is_globals_var(aa.array) => {
                let arr = self.compile_unset_object(aa.array)?;
                let key = self.compile_expr(aa.index)?;
                let dst = self.alloc_temp();
                self.emit(Instr::DimFetchUnset { dst, arr, key });
                Ok(dst)
            }
            Expression::Access(Access::Property(pa)) => {
                let obj = self.compile_unset_object(pa.object)?;
                let dst = self.alloc_temp();
                match self.compile_prop_selector(&pa.property)? {
                    Sel::Static(name) => self.emit(Instr::FetchPropUnset { dst, obj, name }),
                    Sel::Dyn(name) => self.emit(Instr::FetchPropDynUnset { dst, obj, name }),
                }
                Ok(dst)
            }
            Expression::Access(Access::StaticProperty(spa)) => self.static_prop_object(spa),
            // (`$GLOBALS['x']`: BP_VAR_UNSET, no warning.)
            Expression::ArrayAccess(_) => self.compile_quiet(e),
            Expression::Variable(v @ (Variable::Indirect(_) | Variable::Nested(_))) => {
                let name = self.var_name_reg(v)?;
                let dst = self.alloc_temp();
                self.emit(Instr::FetchVarVar {
                    dst,
                    name,
                    mode: VarFetch::Unset,
                });
                Ok(dst)
            }
            Expression::Variable(Variable::Direct(d)) if is_superglobal(strip_dollar(d.name)) => {
                let src = self.cv(strip_dollar(d.name));
                let dst = self.alloc_temp();
                self.emit(Instr::MovIs { dst, src });
                Ok(dst)
            }
            _ => self.compile_expr(e),
        }
    }

    /// `obj->sel` in a constant expression, which converts the name when it is
    /// evaluated.
    fn const_expr_prop(&mut self, obj: Reg, sel: &ClassLikeMemberSelector) -> Result<Reg, Thrown> {
        let sel = self.compile_selector(sel)?;
        let name = match sel {
            Sel::Dyn(r) => r,
            Sel::Static(_) => Reg::MAX,
        };
        self.emit(Instr::ConstExprProp { obj, name });
        let dst = self.alloc_temp();
        self.emit(match sel {
            Sel::Static(name) => Instr::FetchProp {
                dst,
                obj,
                name,
                site: 0,
            },
            Sel::Dyn(name) => Instr::FetchPropDyn { dst, obj, name },
        });
        Ok(dst)
    }

    /// Compiling a constant expression (an initializer thunk, a parameter
    /// default or a `const` value).
    pub(crate) fn in_const_expr(&self) -> bool {
        self.scope_kind == ScopeKind::Init || self.in_const_decl
    }

    /// A class constant; or, in a constant expression, a property
    /// ([`ProtoBuilder::fetch_chain`] compiles them elsewhere).
    pub(crate) fn compile_access(&mut self, acc: &Access) -> Result<Reg, Thrown> {
        match acc {
            Access::Property(pa) => {
                let obj = self.compile_expr(pa.object)?;
                self.const_expr_prop(obj, &pa.property)
            }
            Access::NullSafeProperty(npa) => {
                let obj = self.compile_expr(npa.object)?;
                self.nullsafe_guard(obj, false);
                self.const_expr_prop(obj, &npa.property)
            }
            Access::StaticProperty(_) => Err(compile_error(
                "Constant expression contains invalid operations",
                self.cur_line,
            )),
            Access::ClassConstant(cca) => {
                // `Name::class` is a COMPILE-TIME fully-qualified-name string — the
                // class need not exist (php uses `Foo::class` as a bareword FQN,
                // e.g. `function_exists(u::class)`). `self/static/parent::class`
                // and `$obj::class` stay runtime.
                if let crate::parse::cst::ClassLikeConstantSelector::Identifier(li) = &cca.constant
                {
                    if li.value.eq_ignore_ascii_case(b"class") {
                        return self.compile_class_name(cca.class);
                    }
                }
                let class = self.fetch_class_ref(cca.class)?;
                let name = match &cca.constant {
                    crate::parse::cst::ClassLikeConstantSelector::Identifier(li) => {
                        self.intern_name(li.value)
                    }
                    crate::parse::cst::ClassLikeConstantSelector::Expression(e) => {
                        let name = self.compile_expr(e.expression)?;
                        let dst = self.alloc_temp();
                        self.emit(Instr::FetchClassConstDyn { dst, class, name });
                        self.free_class_operand(cca.class, class);
                        return Ok(dst);
                    }
                    _ => return Err(Thrown::unsupported("dynamic class constant", "deferred")),
                };
                let dst = self.alloc_temp();
                self.emit(Instr::FetchClassConst {
                    dst,
                    class,
                    name,
                    site: 0,
                });
                self.free_class_operand(cca.class, class);
                Ok(dst)
            }
        }
    }
}
