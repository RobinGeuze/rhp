//! The methods php's compiler already knows at a call (`fbc` in
//! zend_compile_static_call, zend_compile_new and zend_compile_method_call).
//! Only the line a plain variable is read at depends on it: php compiles an
//! argument for a known function on the variable's line, else on that of the
//! argument list (zend_compile_args_ex).
//!
//! php also finds classes other files declared; this compiler sees one file
//! (opcache shares its bytecode), so those count as unknown.

use std::collections::HashMap;
use std::rc::Rc;

use mago_span::{HasSpan, Span};
use rhp_bytecode::signatures as sigs;

use crate::builder::ProtoBuilder;
use crate::decl::has_modifier;
use crate::names::{join_ns, resolve_in, NameKind, NsContext};
use crate::parse::cst::{
    ArgumentList, ClassLikeMember, ClassLikeMemberSelector, Expression, Method, Modifier,
    Statement, Variable,
};

/// A class of the file php binds while compiling it.
pub(crate) struct EarlyClass {
    /// Where its declaration ends: known from here on.
    end: u32,
    /// Lowercase.
    parent: Option<Vec<u8>>,
    /// Where the names of the public methods are.
    methods: Vec<Span>,
}

/// The classes at the top level of a file that php links while compiling
/// (zend_compile_class_decl), by lowercase name.
pub(crate) fn early_classes(flat: &[(Rc<NsContext>, &Statement)]) -> HashMap<Vec<u8>, EarlyClass> {
    let mut out: HashMap<Vec<u8>, EarlyClass> = HashMap::new();
    for (ns, stmt) in flat {
        let Statement::Class(c) = stmt else { continue };
        let methods = || {
            c.members.iter().filter_map(|m| match m {
                ClassLikeMember::Method(m) => Some(m),
                _ => None,
            })
        };
        // Interfaces (Stringable is one) and traits are linked at run time.
        if c.implements.is_some()
            || c.members
                .iter()
                .any(|m| matches!(m, ClassLikeMember::TraitUse(_)))
            || methods().any(|m| m.name.value.eq_ignore_ascii_case(b"__tostring"))
        {
            continue;
        }
        let parent = c.extends.as_ref().and_then(|e| e.types.iter().next());
        let parent = parent.map(|p| resolve_in(ns, p, NameKind::Class).0.to_ascii_lowercase());
        let linked = parent.as_ref().is_none_or(|p| {
            sigs::class(p).is_some() || out.get(p).is_some_and(|k| k.end <= c.span().start.offset)
        });
        if !linked {
            continue;
        }
        let public = |m: &&Method| {
            !has_modifier(&m.modifiers, |m| {
                matches!(m, Modifier::Private(_) | Modifier::Protected(_))
            })
        };
        out.entry(join_ns(&ns.ns, c.name.value).to_ascii_lowercase())
            .or_insert(EarlyClass {
                end: c.span().end.offset,
                parent,
                methods: methods().filter(public).map(|m| m.name.span).collect(),
            });
    }
    out
}

/// A method of an internal class, inherited ones included.
fn internal_method(class: &[u8], method: &[u8]) -> bool {
    let mut class = sigs::class(class);
    while let Some(c) = class {
        if sigs::method(c.name.as_bytes(), method).is_some() {
            return true;
        }
        class = sigs::class(c.parent.as_bytes());
    }
    false
}

impl ProtoBuilder<'_> {
    /// Whether the source at `at` is `method`.
    fn names(&self, at: Span, method: &[u8]) -> bool {
        let at = at.start.offset as usize..at.end.offset as usize;
        self.cx.src[at].eq_ignore_ascii_case(method)
    }

    /// Whether a call's argument list is on more than one line, so that
    /// knowing the function can make a difference.
    pub(crate) fn spans_lines(&self, list: &ArgumentList) -> bool {
        let line = |s: Span| self.cx.line_of(s.start.offset);
        line(list.left_parenthesis) != line(list.right_parenthesis)
    }

    /// Whether `class::method()` (or `new class`, with `__construct`)
    /// written at `at` calls a method php's compiler knows.
    pub(crate) fn knows_static(&self, class: &Expression, method: &[u8], at: u32) -> bool {
        let method = method.to_ascii_lowercase();
        let scope = self.cx.class_scope.borrow().clone();
        // The class being compiled has the methods compiled so far.
        let active = || {
            scope.as_ref().is_some_and(|s| {
                s.methods
                    .borrow()
                    .iter()
                    .any(|(n, _)| self.names(*n, &method))
            })
        };
        match class {
            Expression::Self_(_) => self.scope_known() && active(),
            Expression::Identifier(id) => {
                let mut name = self.cx.resolve_class_name(id).to_ascii_lowercase();
                if !self.cx.early_classes.contains_key(&name)
                    && scope
                        .as_ref()
                        .is_some_and(|s| s.name.eq_ignore_ascii_case(&name))
                {
                    return active();
                }
                while let Some(k) = self.cx.early_classes.get(&name) {
                    if k.end > at {
                        // (Its own methods, inside it.)
                        return scope
                            .as_ref()
                            .is_some_and(|s| s.name.eq_ignore_ascii_case(&name))
                            && active();
                    }
                    if k.methods.iter().any(|n| self.names(*n, &method)) {
                        return true;
                    }
                    match &k.parent {
                        Some(p) => name.clone_from(p),
                        None => return false,
                    }
                }
                internal_method(&name, &method)
            }
            _ => false,
        }
    }

    /// [`Self::knows_static`] for a static call. php resolves a constructor
    /// named in one at run time.
    pub(crate) fn knows_static_call(
        &self,
        class: &Expression,
        method: &ClassLikeMemberSelector,
    ) -> bool {
        let ClassLikeMemberSelector::Identifier(m) = method else {
            return false;
        };
        !m.value.eq_ignore_ascii_case(b"__construct")
            && self.knows_static(class, m.value, m.span.start.offset)
    }

    /// Whether `$this->method()` calls a method php's compiler knows: one
    /// no other class can replace.
    pub(crate) fn knows_method(
        &self,
        object: &Expression,
        method: &ClassLikeMemberSelector,
    ) -> bool {
        let ClassLikeMemberSelector::Identifier(m) = method else {
            return false;
        };
        matches!(object, Expression::Variable(Variable::Direct(d)) if d.name == b"$this")
            && self.this_guaranteed()
            && self.scope_known()
            && self.cx.class_scope.borrow().as_ref().is_some_and(|s| {
                s.methods
                    .borrow()
                    .iter()
                    .any(|(n, fixed)| *fixed && self.names(*n, m.value))
            })
    }
}
