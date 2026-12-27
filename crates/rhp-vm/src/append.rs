//! `lval .= v` in place, whatever the path to the string is made of: php
//! extends a string that only its place holds, and a copy per append makes
//! a loop of them quadratic. The shapes most loops use have a shorter way
//! ([`Vm::append_to_lval`]); this takes the rest.

use rhp_bytecode::{Instr, Reg};
use rhp_values::{ClassId, ObjectHandle, PhpStr, Thrown, Value};

use crate::classes::{self, ClassEntry, PropRes};
use crate::lvalue::{plain_key, CursorRoot, CursorStep};
use crate::memory::append_unique;
use crate::Vm;

impl Vm {
    /// Append `tail` to the string at the open cursor's place, when only
    /// that place holds it (beside `held`, which must be that very string and
    /// is let go) and nothing else has a say in the write: gives the result.
    /// `None`, with nothing changed, otherwise.
    #[cold]
    #[inline(never)]
    pub(crate) fn append_at_cursor(
        &mut self,
        top: usize,
        held: &mut Option<PhpStr>,
        tail: Option<&[u8]>,
    ) -> Option<PhpStr> {
        if self.cursor_null_key || self.deferred_undef_key.is_some() {
            return None;
        }
        if !self.static_root_plain()? {
            return None;
        }
        let scope = self.stack[top].defining_class;
        let found = |s: &PhpStr| match &*held {
            Some(h) => h.ptr_eq(s) && s.ref_count() == 2,
            None => s.ref_count() == 1,
        };
        let steps = &self.cursor_steps[..];
        let there = match &self.cursor_root {
            CursorRoot::Cv(cv) => {
                self.string_at(&self.stack[top].regs[*cv as usize], steps, scope, &found)
            }
            CursorRoot::Cell(rc) => self.string_at(&*rc.try_borrow().ok()?, steps, scope, &found),
        };
        if !there {
            return None;
        }
        *held = None;
        let classes = &self.classes[..];
        let slot = |v: &mut Value| append_below(classes, v, steps, scope, tail);
        match &self.cursor_root {
            CursorRoot::Cv(cv) => slot(&mut self.stack[top].regs[*cv as usize]),
            CursorRoot::Cell(rc) => slot(&mut *rc.try_borrow_mut().ok()?),
        }
    }

    /// Whether `steps` below `v` lead to a string that `found` takes, over
    /// set elements and plain properties the scope may write.
    fn string_at(
        &self,
        v: &Value,
        steps: &[CursorStep],
        scope: Option<ClassId>,
        found: &dyn Fn(&PhpStr) -> bool,
    ) -> bool {
        match (v, steps.split_first()) {
            (Value::Ref(rc), _) => rc
                .try_borrow()
                .is_ok_and(|v| self.string_at(&v, steps, scope, found)),
            (Value::Str(s), None) => found(s),
            (Value::Array(a), Some((step, rest))) => {
                // (The copy a shared array needs shares its strings.)
                a.ref_count() == 1
                    && !a.has_iters()
                    && plain_key(step)
                        .and_then(|k| a.get(&k))
                        .is_some_and(|v| self.string_at(v, rest, scope, found))
            }
            (Value::Object(h), Some((CursorStep::Prop(name), rest))) => {
                let Some(key) = append_key(&self.classes, h, name, scope) else {
                    return false;
                };
                let Ok(od) = h.try_borrow() else {
                    return false;
                };
                let Some(v) = od.props().get(&key) else {
                    return false;
                };
                // (What an object in a property holds is not the property's.)
                (matches!(v, Value::Object(_)) || self.may_write_slot(od.class, &key, scope))
                    && self.string_at(v, rest, scope, found)
            }
            _ => false,
        }
    }

    /// Whether a write of the set property stored as `key` needs nothing
    /// but its slot.
    pub(crate) fn may_write_slot(
        &self,
        cls: ClassId,
        key: &PhpStr,
        scope: Option<ClassId>,
    ) -> bool {
        self.class(cls).props.get(key).is_none_or(|pe| !pe.readonly)
            && classes::set_access_ok(&self.classes, cls, scope, key).is_ok()
    }

    /// [`Vm::concat_object`] of a `Concat` (`a` and `dst`: its registers):
    /// `x .= $y` with an object `y` appends in place too.
    pub(crate) fn concat_or_append(
        &mut self,
        top: usize,
        regs: (Reg, Reg),
        x: &mut Value,
        y: &Value,
    ) -> Result<Value, Thrown> {
        match self.append_object(top, regs, x, y)? {
            Some(v) => Ok(v),
            // concat_function() with one zval as both operands and the
            // result makes it a string once.
            None if self.appends_itself(top, x) => {
                let s = self.to_string_vm(x)?;
                let s = Value::Str(PhpStr::from(&s[..]));
                Ok(rhp_values::ops::concat(&s, &s))
            }
            // (`$a[k] .= $o`: __toString may write too.)
            None => self.with_saved_cursor(|vm| vm.concat_object(x, y)),
        }
    }

    /// The frame is at `$v .= $v`, with a value whose class has no operator
    /// of its own. (A reference is not its own value.)
    fn appends_itself(&self, top: usize, v: &Value) -> bool {
        let f = &self.stack[top];
        let pc = f.pc();
        let (Some(&Instr::Concat { dst, a, b }), Some(&Instr::AssignOp { cv, src })) =
            (f.proto.code.get(pc.wrapping_sub(1)), f.proto.code.get(pc))
        else {
            return false;
        };
        a == b
            && (cv, src) == (a, dst)
            // (A global's cell, which only the table shares, is no reference.)
            && match &f.regs[a as usize] {
                Value::Ref(rc) => f.global_scope && std::rc::Rc::strong_count(rc) <= 2,
                _ => true,
            }
            && !matches!(v, Value::Object(h) if self
                .handlers_of(h)
                .is_some_and(|t| t.do_operation.is_some()))
    }

    /// `x .= $y` with an object `y` whose class has no operator of its own:
    /// `y` as a string, appended in place when `x` is still what the place
    /// holds. `None`: the general way must run, and nothing did.
    fn append_object(
        &mut self,
        top: usize,
        (dst, a): (Reg, Reg),
        x: &mut Value,
        y: &Value,
    ) -> Result<Option<Value>, Thrown> {
        let (Value::Str(_), Value::Object(h)) = (&*x, y) else {
            return Ok(None);
        };
        if self
            .handlers_of(h)
            .is_some_and(|t| t.do_operation.is_some())
        {
            return Ok(None);
        }
        let f = &self.stack[top];
        let cv = match f.proto.code.get(f.pc()) {
            Some(Instr::AssignLval { src, .. }) if *src == dst => None,
            Some(Instr::Assign { cv, src } | Instr::AssignOp { cv, src })
                if *src == dst && *cv == a =>
            {
                Some(a)
            }
            _ => return Ok(None),
        };
        let tail = self.with_saved_cursor(|vm| vm.to_string_vm(y))?;
        let Value::Str(head) = std::mem::replace(x, Value::Null) else {
            unreachable!("a string, see above");
        };
        let mut held = Some(head);
        // (The operand's register, and the last append's result.)
        self.reg_set(top, dst, Value::Null);
        let done = match cv {
            None => {
                self.reg_set(top, a, Value::Null);
                self.append_at_cursor(top, &mut held, Some(&tail))
            }
            Some(cv) => append_held(
                &mut self.stack[top].regs[cv as usize],
                &mut held,
                Some(&tail),
            ),
        };
        Ok(Some(match (done, held) {
            (Some(s), _) => Value::Str(s),
            (None, Some(head)) => Value::str([head.as_bytes(), &tail].concat()),
            (None, None) => unreachable!("let go only for an append that is done"),
        }))
    }
}

/// The key of property `name` of `h`, seen from `scope`, when reading and
/// writing it is up to neither a hook, a handler nor a lazy initializer.
pub(crate) fn append_key(
    classes: &[ClassEntry],
    h: &ObjectHandle,
    name: &PhpStr,
    scope: Option<ClassId>,
) -> Option<PhpStr> {
    let od = h.try_borrow().ok()?;
    let entry = &classes[od.class as usize];
    if od.is_lazy()
        || od.lazy().is_some()
        || entry.handlers.is_some_and(|t| t.write_property.is_some())
    {
        return None;
    }
    let key = match classes::resolve_prop(classes, od.class, scope, name) {
        PropRes::Slot(k) => k,
        PropRes::Dynamic => name.clone(),
        PropRes::Denied(_) => return None,
    };
    if entry.props.get(&key).is_some_and(|pe| pe.hooks.is_some()) {
        return None;
    }
    Some(key)
}

/// [`append_unique`] at `steps` below `v`, the way [`Vm::string_at`] found.
fn append_below(
    classes: &[ClassEntry],
    v: &mut Value,
    steps: &[CursorStep],
    scope: Option<ClassId>,
    tail: Option<&[u8]>,
) -> Option<PhpStr> {
    match (v, steps.split_first()) {
        (Value::Ref(rc), _) => {
            append_below(classes, &mut *rc.try_borrow_mut().ok()?, steps, scope, tail)
        }
        (v, None) => append_unique(v, tail),
        (Value::Array(a), Some((step, rest))) => {
            append_below(classes, a.get_mut(&plain_key(step)?)?, rest, scope, tail)
        }
        (Value::Object(h), Some((CursorStep::Prop(name), rest))) => {
            let key = append_key(classes, h, name, scope)?;
            let mut od = h.try_borrow_mut().ok()?;
            append_below(classes, od.props_mut().get_mut(&key)?, rest, scope, tail)
        }
        _ => None,
    }
}

/// Append `tail` to a variable that still holds the string `held` and
/// shares it with nothing else; lets `held` go then.
fn append_held(v: &mut Value, held: &mut Option<PhpStr>, tail: Option<&[u8]>) -> Option<PhpStr> {
    match v {
        Value::Ref(rc) => append_held(&mut *rc.try_borrow_mut().ok()?, held, tail),
        Value::Str(s)
            if s.ref_count() == 2 && held.as_ref().is_some_and(|h: &PhpStr| h.ptr_eq(s)) =>
        {
            *held = None;
            append_unique(v, tail)
        }
        _ => None,
    }
}
