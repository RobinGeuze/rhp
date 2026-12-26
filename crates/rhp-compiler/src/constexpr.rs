//! Constant-expression validation: zend_eval_const_expr's errors, then
//! zend_compile_const_expr's (zend_is_allowed_in_const_expr and the per-kind
//! checks). Constant expressions are class constants, property defaults,
//! enum case values (no `new`), parameter defaults, attribute arguments and
//! `const` declarations.

use crate::parse::cst::{
    Access, Argument, ArrayElement, BinaryOperator, ClassLikeConstantSelector,
    ClassLikeMemberSelector, Expression, PartialApplication, PartialArgument, UnaryPrefixOperator,
};
use mago_span::HasSpan;

use crate::builder::ProtoBuilder;
use crate::file::FileCtx;

type Fail = (u32, String);

fn fail<T>(e: &Expression, msg: impl Into<String>) -> Result<T, Fail> {
    Err((e.span().start.offset, msg.into()))
}

/// Check `e`; on the first error record it with [`FileCtx::fatal`] and
/// return false. `allow_dynamic` permits `new` and object casts;
/// `scope_known` is zend_is_scope_known for `self`/`parent` checks.
pub(crate) fn check_const_expr(
    cx: &FileCtx,
    e: &Expression,
    allow_dynamic: bool,
    scope_known: bool,
) -> bool {
    if cx.is_prelude {
        return true;
    }
    let r = eval_pass(cx, e, scope_known).and_then(|()| compile_pass(cx, e, allow_dynamic));
    match r {
        Ok(()) => true,
        Err((at, msg)) => {
            cx.fatal(at, msg);
            false
        }
    }
}

/// RECV_INIT's cache rule for default `e`: `None` when its evaluation has
/// side effects (a `new`), else whether any string result may be cached
/// (a lone constant fetch, whose value php interns).
pub(crate) fn recv_init_cacheable(e: &Expression) -> Option<bool> {
    fn has_new(e: &Expression) -> bool {
        matches!(e, Expression::Instantiation(_)) || children(e).into_iter().any(has_new)
    }
    if has_new(e) {
        return None;
    }
    let mut e = e;
    while let Expression::Parenthesized(p) = e {
        e = p.expression;
    }
    Some(matches!(
        e,
        Expression::ConstantAccess(_) | Expression::Access(Access::ClassConstant(_))
    ))
}

/// The nearest expressions below `e`.
fn children<'a>(e: &'a Expression<'a>) -> Vec<&'a Expression<'a>> {
    use crate::parse::cst::Node;
    fn walk<'a>(n: Node<'a, 'a>, out: &mut Vec<&'a Expression<'a>>) {
        for c in n.children() {
            match c {
                Node::Expression(x) => out.push(x),
                other => walk(other, out),
            }
        }
    }
    let mut out = Vec::new();
    walk(Node::Expression(e), &mut out);
    out
}

/// zend_eval_const_expr (children first).
fn eval_pass(cx: &FileCtx, e: &Expression, scope_known: bool) -> Result<(), Fail> {
    match e {
        Expression::Closure(_) | Expression::ArrowFunction(_) | Expression::AnonymousClass(_) => {
            return Ok(())
        }
        Expression::Array(a) => {
            for el in a.elements.iter() {
                if let ArrayElement::Missing(_) = el {
                    return fail(e, "Cannot use empty array elements in arrays");
                }
            }
        }
        Expression::LegacyArray(a) => {
            for el in a.elements.iter() {
                if let ArrayElement::Missing(_) = el {
                    return fail(e, "Cannot use empty array elements in arrays");
                }
            }
        }
        Expression::List(_) => return fail(e, "Cannot use list() as standalone expression"),
        _ => {}
    }
    for c in children(e) {
        eval_pass(cx, c, scope_known)?;
    }
    match e {
        Expression::ArrayAppend(_) => fail(e, "Cannot use [] for reading"),
        Expression::UnaryPrefix(u) if matches!(u.operator, UnaryPrefixOperator::UnsetCast(..)) => {
            fail(e, "The (unset) cast is no longer supported")
        }
        Expression::Access(Access::ClassConstant(cca))
            if is_class_name(&cca.constant) && scope_known =>
        {
            let Some(kind) = fetch_kind(cca.class) else {
                return Ok(());
            };
            match cx.class_scope.borrow().as_ref() {
                None => fail(
                    e,
                    format!("Cannot use \"{kind}\" when no class scope is active"),
                ),
                Some(cs) if kind == "parent" && cs.parent.is_none() => fail(
                    e,
                    "Cannot use \"parent\" when current class scope has no parent",
                ),
                Some(_) => Ok(()),
            }
        }
        _ => Ok(()),
    }
}

/// zend_get_class_fetch_type of a class operand: self/parent/static as a
/// keyword or a string literal.
fn fetch_kind(e: &Expression) -> Option<&'static str> {
    match e {
        Expression::Self_(_) => Some("self"),
        Expression::Parent(_) => Some("parent"),
        Expression::Static(_) => Some("static"),
        Expression::Literal(crate::parse::cst::Literal::String(s)) => {
            let v = s.value.unwrap_or(s.raw);
            ["self", "parent", "static"]
                .into_iter()
                .find(|k| v.eq_ignore_ascii_case(k.as_bytes()))
        }
        _ => None,
    }
}

fn is_class_name(sel: &ClassLikeConstantSelector) -> bool {
    matches!(sel, ClassLikeConstantSelector::Identifier(li) if li.value.eq_ignore_ascii_case(b"class"))
}

fn invalid<T>(e: &Expression) -> Result<T, Fail> {
    fail(e, "Constant expression contains invalid operations")
}

/// zend_compile_const_expr (the node, then its children).
fn compile_pass(cx: &FileCtx, e: &Expression, allow_dynamic: bool) -> Result<(), Fail> {
    use UnaryPrefixOperator as Op;
    match e {
        Expression::Literal(_)
        | Expression::Parenthesized(_)
        | Expression::Conditional(_)
        | Expression::ArrayAccess(_)
        | Expression::Array(_)
        | Expression::LegacyArray(_)
        | Expression::ConstantAccess(_)
        | Expression::Identifier(_)
        | Expression::MagicConstant(_)
        | Expression::Self_(_)
        | Expression::Parent(_)
        | Expression::Static(_)
        | Expression::Access(Access::Property(_) | Access::NullSafeProperty(_)) => {}
        // A heredoc or string without interpolation is a literal.
        Expression::CompositeString(cs)
            if !matches!(cs, crate::parse::cst::CompositeString::ShellExecute(_))
                && cs
                    .parts()
                    .iter()
                    .all(|p| matches!(p, crate::parse::cst::StringPart::Literal(_))) => {}
        Expression::Binary(b) => {
            if matches!(b.operator, BinaryOperator::Instanceof(_)) {
                return invalid(e);
            }
        }
        Expression::UnaryPrefix(u) => match &u.operator {
            Op::Reference(_) | Op::ErrorControl(_) | Op::PreIncrement(_) | Op::PreDecrement(_) => {
                return invalid(e)
            }
            Op::ObjectCast(..) if !allow_dynamic => {
                return fail(e, "Object casts are not supported in this context")
            }
            _ => {}
        },
        Expression::Access(Access::ClassConstant(cca)) => {
            if is_class_name(&cca.constant) {
                match cca.class {
                    _ if fetch_kind(cca.class) == Some("static") => {
                        return fail(
                            e,
                            "static::class cannot be used for compile-time class name resolution",
                        )
                    }
                    Expression::Identifier(_)
                    | Expression::Self_(_)
                    | Expression::Parent(_)
                    | Expression::Literal(_) => {}
                    Expression::Static(_) => {
                        return fail(
                            e,
                            "static::class cannot be used for compile-time class name resolution",
                        )
                    }
                    _ => {
                        return fail(
                            e,
                            "(expression)::class cannot be used in constant expressions",
                        )
                    }
                }
            } else {
                match cca.class {
                    Expression::Identifier(_) | Expression::Self_(_) | Expression::Parent(_) => {}
                    Expression::Static(_) => {
                        return fail(e, "\"static::\" is not allowed in compile-time constants")
                    }
                    // A constant class operand: zend_compile_const_expr_class_const.
                    c if crate::fold::fold_const(cx, c).is_ok() => {
                        if !matches!(crate::fold::fold_const(cx, c), Ok(rhp_values::Value::Str(_))) {
                            return fail(e, "Class name must be a valid object or a string");
                        }
                    }
                    _ => {
                        return fail(
                            e,
                            "Dynamic class names are not allowed in compile-time class constant references",
                        )
                    }
                }
            }
        }
        Expression::Instantiation(inst) => {
            if !allow_dynamic {
                return fail(e, "New expressions are not supported in this context");
            }
            match inst.class {
                Expression::Identifier(_) | Expression::Self_(_) | Expression::Parent(_) => {}
                Expression::Static(_) => {
                    return fail(e, "\"static\" is not allowed in compile-time constants")
                }
                _ => return fail(e, "Cannot use dynamic class name in constant expression"),
            }
            if let Some(args) = &inst.argument_list {
                if crate::expr::refused_placeholder(args).is_some() {
                    return fail(e, "Cannot create Closure for new expression");
                }
                check_args(e, args.arguments.iter())?;
            }
        }
        Expression::AnonymousClass(_) => {
            if !allow_dynamic {
                return fail(e, "New expressions are not supported in this context");
            }
            return fail(e, "Cannot use anonymous class in constant expression");
        }
        Expression::Closure(cl) => {
            if cl.r#static.is_none() {
                return fail(e, "Closures in constant expressions must be static");
            }
            if cl.use_clause.is_some() {
                return fail(e, "Cannot use(...) variables in constant expression");
            }
            return Ok(());
        }
        Expression::PartialApplication(pa) => {
            match pa {
                PartialApplication::Function(f) => {
                    let mut name = f.function;
                    while let Expression::Parenthesized(p) = name {
                        name = p.expression;
                    }
                    if let Expression::Literal(l) = name {
                        if !matches!(l, crate::parse::cst::Literal::String(_)) {
                            return fail(e, "Illegal function name");
                        }
                    } else if !matches!(f.function, Expression::Identifier(_)) {
                        return fail(e, "Cannot use dynamic function name in constant expression");
                    }
                }
                PartialApplication::StaticMethod(s) => {
                    match s.class {
                        Expression::Identifier(_)
                        | Expression::Self_(_)
                        | Expression::Parent(_) => {}
                        Expression::Static(_) => {
                            return fail(e, "\"static\" is not allowed in compile-time constants")
                        }
                        _ => {
                            return fail(e, "Cannot use dynamic class name in constant expression")
                        }
                    }
                    if !matches!(s.method, ClassLikeMemberSelector::Identifier(_)) {
                        return fail(e, "Cannot use dynamic method name in constant expression");
                    }
                }
                PartialApplication::Method(_) => return invalid(e),
            }
            // zend_compile_const_expr_args
            for a in pa.get_argument_list().arguments.iter() {
                if matches!(a, PartialArgument::Positional(p) if p.ellipsis.is_some()) {
                    return fail(
                        e,
                        "Argument unpacking in constant expressions is not supported",
                    );
                }
            }
            if let Err(msg) = ProtoBuilder::check_partial_args(pa.get_argument_list()) {
                return fail(e, msg);
            }
        }
        _ => return invalid(e),
    }
    for c in children(e) {
        compile_pass(cx, c, allow_dynamic)?;
    }
    Ok(())
}

/// zend_compile_const_expr_args.
fn check_args<'a>(
    e: &Expression,
    args: impl Iterator<Item = &'a Argument<'a>>,
) -> Result<(), Fail> {
    let mut named = false;
    for a in args {
        match a {
            Argument::Positional(p) if p.ellipsis.is_some() => {
                return fail(
                    e,
                    "Argument unpacking in constant expressions is not supported",
                )
            }
            Argument::Named(_) => named = true,
            Argument::Positional(_) if named => {
                return fail(e, "Cannot use positional argument after named argument")
            }
            _ => {}
        }
    }
    Ok(())
}
