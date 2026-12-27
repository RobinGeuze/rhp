//! `$a[$k] = v`, `$a[] = v`, the same below a property (`$o->p[$k] = v`),
//! and the compound assignments of ints and strings to such a place, in one
//! step: ZEND_ASSIGN_DIM's, ZEND_ASSIGN_DIM_OP's and ZEND_ASSIGN_OBJ_OP's
//! straight line.
//!
//! The compiler emits the instructions of a write one after the other, from
//! the one that opens the lvalue cursor to its `AssignLval`, with nothing in
//! between ([`rhp_bytecode::Instr::LvalCv`]). The first one looks at those
//! that follow and, when they have one of these shapes, does the work of all
//! of them without a cursor. **Look first, then write**: whatever has a
//! diagnostic, a conversion, a reference or an object with a say on its way
//! is declined with nothing changed, and the instructions run one by one.

use rhp_bytecode::{FunctionProto, Instr, Reg};
use rhp_values::{gc, ArrayKey, ClassId, PhpArray, PhpStr, Value};

use crate::dispatch::{int_of, is_scalar};
use crate::memory::{append_in, concat_operand};
use crate::Vm;

/// The longest string made anew here: far from any limit.
const SHORT: usize = 64 * 1024;

/// Where below the variable the write goes.
#[derive(Clone, Copy)]
enum Last {
    Key(Reg),
    Append,
}

/// The key `v` writes at, unless that has a diagnostic or a conversion.
#[inline(always)]
fn key_of(v: &Value) -> Option<ArrayKey> {
    match v {
        Value::Int(n) => Some(ArrayKey::Int(*n)),
        Value::Str(s) => Some(ArrayKey::from_php_str(s)),
        Value::Ref(rc) => match &*rc.try_borrow().ok()? {
            Value::Int(n) => Some(ArrayKey::Int(*n)),
            Value::Str(s) => Some(ArrayKey::from_php_str(s)),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the temporary `r` is dropped by `next`, the instruction after.
#[inline(always)]
fn dead(next: Instr, r: Reg) -> bool {
    matches!(next, Instr::ClearTemps { from, to } if (from..to).contains(&r))
}

/// Put `val` at `key` (`None`: `[]`) of `a`, the old value into `val`.
/// `None`, with `val` left: there is a reference, or no next element, or a
/// foreach by reference walks `a`.
#[inline(always)]
fn swap_elem(a: &mut PhpArray, key: Option<ArrayKey>, val: &mut Value) -> Option<()> {
    if a.has_iters() {
        return None;
    }
    let slot = match key {
        None => a.append_mut()?,
        Some(k) => a.get_or_insert_mut(k),
    };
    if let Value::Ref(_) = slot {
        return None;
    }
    std::mem::swap(slot, val);
    Some(())
}

/// The table of `v`, read through a reference: the array it is written to
/// may be this one and become its own element (`own_store`).
#[inline(always)]
fn table_of(v: &Value) -> usize {
    match v {
        Value::Array(a) => a.data_ptr(),
        _ => 0,
    }
}

/// `s .= tail`; false, with nothing done: the general path has to.
#[inline(always)]
fn append_to(s: &mut PhpStr, tail: &[u8]) -> bool {
    if append_in(s, Some(tail)) {
        return true;
    }
    // (php has strings of one byte once.)
    if !(2..=SHORT).contains(&(s.len() + tail.len())) {
        return false;
    }
    *s = PhpStr::concat(s.as_bytes(), tail);
    true
}

/// The operator of a compound assignment and its right operand.
#[derive(Clone, Copy)]
enum Compound {
    /// Of two ints that give one.
    Int(fn(i64, i64) -> Option<i64>, i64),
    Concat(Reg),
}

impl Vm {
    /// The array in variable `cv`, or in its property `name`.
    ///
    /// # Safety
    /// `regs` is the register file of the running frame `top`.
    #[inline(always)]
    unsafe fn with_array<R>(
        &self,
        top: usize,
        regs: *mut Value,
        cv: Reg,
        name: Option<&PhpStr>,
        f: impl FnOnce(&mut PhpArray) -> Option<R>,
    ) -> Option<R> {
        if let Some(name) = name {
            return self.with_cached_array(top, cv, name, f);
        }
        match &mut *regs.add(cv as usize) {
            Value::Array(a) => f(a),
            Value::Ref(rc) if !self.typed_refs.has(rc) => {
                match rc.try_borrow_mut().as_deref_mut() {
                    Ok(Value::Array(a)) => f(a),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The write that the `LvalCv` at `ip` opens. Gives how many
    /// instructions that was; `None`: nothing was done.
    ///
    /// # Safety
    /// `ip` is an instruction of `proto`, which frame `top` runs with the
    /// registers `regs`.
    #[inline(never)]
    pub(crate) unsafe fn assign_direct(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        regs: *mut Value,
        ip: *const Instr,
        cv: Reg,
    ) -> Option<usize> {
        // (A body ends with a return, so none of these looks is past it.)
        let mut n = 1;
        let mut name = None;
        if let Instr::LvalProp { name: p } = *ip.add(n) {
            name = Some(&proto.names[p as usize]);
            n += 1;
        }
        let last = match *ip.add(n) {
            Instr::LvalKey { key } => Last::Key(key),
            Instr::LvalAppend => Last::Append,
            _ => return None,
        };
        let Instr::AssignLval { src, dst } = *ip.add(n + 1) else {
            return None;
        };
        let after = *ip.add(n + 2);
        let key = match last {
            Last::Key(r) => Some(key_of(&*regs.add(r as usize))?),
            Last::Append => None,
        };
        debug_assert!(self.deferred_undef_key.is_none());
        let source = regs.add(src as usize);
        // (The end of a statement: the temporary moves.)
        let moves = dead(after, src) && !matches!(*source, Value::Ref(_) | Value::Undef);
        let mut own = 0;
        let mut val = if moves {
            std::ptr::replace(source, Value::Null)
        } else {
            match &*source {
                Value::Undef => return None,
                Value::Ref(rc) => match &*rc.try_borrow().ok()? {
                    Value::Undef => return None,
                    v => {
                        own = table_of(v);
                        v.clone()
                    }
                },
                v => v.clone(),
            }
        };
        let res = (dst != src && !dead(after, dst)).then(|| val.clone());
        if self
            .with_array(top, regs, cv, name, |a| {
                if own == a.data_ptr() {
                    return None;
                }
                swap_elem(a, key, &mut val)
            })
            .is_none()
        {
            if moves {
                *source = val;
            }
            return None;
        }
        if !is_scalar(&val) {
            if !matches!(val, Value::Str(_)) {
                self.note_drop(&val);
                gc::possible_root(&val);
            }
            drop(val);
        }
        if let Some(v) = res {
            self.reg_set(top, dst, v);
        }
        Some(n + 2)
    }

    /// The `unset($a[$k])` or `unset($o->p[$k])` that the `LvalCvUnset` at
    /// `ip` opens. As [`Vm::assign_direct`].
    ///
    /// # Safety
    /// As [`Vm::assign_direct`].
    #[inline(never)]
    pub(crate) unsafe fn unset_direct(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        regs: *mut Value,
        ip: *const Instr,
        cv: Reg,
    ) -> Option<usize> {
        let mut n = 1;
        let mut name = None;
        if let Instr::LvalProp { name: p } = *ip.add(n) {
            name = Some(&proto.names[p as usize]);
            n += 1;
        }
        let (Instr::LvalKey { key }, Instr::UnsetLval) = (*ip.add(n), *ip.add(n + 1)) else {
            return None;
        };
        let key = key_of(&*regs.add(key as usize))?;
        let old = self.with_array(top, regs, cv, name, |a| match a.data().get(&key) {
            Some(Value::Ref(_)) => None,
            _ if a.has_iters() => None,
            // (php separates a shared array also when it has no such key,
            // which moves an internal pointer that is past a hole.)
            _ => Some(a.remove(&key)),
        })?;
        if let Some(old) = old.filter(|v| !is_scalar(v)) {
            self.note_drop(&old);
        }
        Some(n + 2)
    }

    /// The write that the `LvalStaticProp` at `ip` opens, of the property
    /// `name` of class `cls` or of an element of it. As
    /// [`Vm::assign_direct`].
    ///
    /// # Safety
    /// As [`Vm::assign_direct`].
    #[inline(never)]
    pub(crate) unsafe fn assign_static_direct(
        &mut self,
        top: usize,
        regs: *mut Value,
        ip: *const Instr,
        cls: ClassId,
        name: &PhpStr,
    ) -> Option<usize> {
        let (last, n) = match *ip.add(1) {
            Instr::LvalKey { key } => (Some(Last::Key(key)), 2),
            Instr::LvalAppend => (Some(Last::Append), 2),
            _ => (None, 1),
        };
        let Instr::AssignLval { src, dst } = *ip.add(n) else {
            return None;
        };
        let (cell, ty) = {
            let sp = self.static_prop_plain(top, cls, name)?;
            if sp.set_visibility.is_some() {
                return None;
            }
            (
                sp.cell.clone(),
                sp.ty.as_ref().map(|t| (t.clone(), sp.declaring_class)),
            )
        };
        let mut own = 0;
        let mut val = match &*regs.add(src as usize) {
            Value::Undef => return None,
            Value::Ref(rc) => match &*rc.try_borrow().ok()? {
                Value::Undef => return None,
                v => {
                    own = table_of(v);
                    v.clone()
                }
            },
            v => v.clone(),
        };
        let res = (dst != src && !dead(*ip.add(n + 1), dst)).then(|| val.clone());
        {
            let mut place = cell.try_borrow_mut().ok()?;
            match (last, &mut *place) {
                (None, Value::Ref(_)) => return None,
                (None, place) => {
                    if ty.is_some_and(|(t, decl)| !self.exact_type(&t, &val, decl)) {
                        return None;
                    }
                    std::mem::swap(place, &mut val);
                }
                (Some(last), Value::Array(a)) => {
                    let key = match last {
                        Last::Key(r) => Some(key_of(&*regs.add(r as usize))?),
                        Last::Append => None,
                    };
                    if own == a.data_ptr() {
                        return None;
                    }
                    swap_elem(a, key, &mut val)?;
                }
                _ => return None,
            }
        }
        if self.release_pending() && dead(*ip.add(n + 1), src) {
            // (Before the old value's destructor.)
            *regs.add(src as usize) = Value::Null;
        }
        if !is_scalar(&val) {
            if !matches!(val, Value::Str(_)) {
                self.note_drop(&val);
                gc::possible_root(&val);
            }
            drop(val);
        }
        if let Some(v) = res {
            self.reg_set(top, dst, v);
        }
        Some(n + 1)
    }

    /// The compound assignment that the `LvalCvRw` at `ip` opens, when its
    /// result is unused. As [`Vm::assign_direct`].
    ///
    /// # Safety
    /// As [`Vm::assign_direct`].
    #[inline(never)]
    pub(crate) unsafe fn compound_direct(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        regs: *mut Value,
        ip: *const Instr,
        cv: Reg,
    ) -> Option<usize> {
        let mut n = 1;
        let mut name = None;
        let mut key = None;
        if let Instr::LvalProp { name: p } = *ip.add(n) {
            name = Some(&proto.names[p as usize]);
            n += 1;
        }
        if let Instr::LvalKey { key: k } = *ip.add(n) {
            key = Some(k);
            n += 1;
        }
        let Instr::FetchLvalRw { dst: old } = *ip.add(n) else {
            return None;
        };
        type IntOp = fn(i64, i64) -> Option<i64>;
        let (res, a, b, f): (Reg, Reg, Reg, Option<IntOp>) = match *ip.add(n + 1) {
            Instr::Add { dst, a, b } => (dst, a, b, Some(|x, y| x.checked_add(y))),
            Instr::Sub { dst, a, b } => (dst, a, b, Some(|x, y| x.checked_sub(y))),
            Instr::Mul { dst, a, b } => (dst, a, b, Some(|x, y| x.checked_mul(y))),
            Instr::BitOr { dst, a, b } => (dst, a, b, Some(|x, y| Some(x | y))),
            Instr::BitAnd { dst, a, b } => (dst, a, b, Some(|x, y| Some(x & y))),
            Instr::Concat { dst, a, b } => (dst, a, b, None),
            _ => return None,
        };
        let Instr::AssignLval { src, dst } = *ip.add(n + 2) else {
            return None;
        };
        let after = *ip.add(n + 3);
        if a != old || b == old || src != res || ![old, res, dst].iter().all(|&r| dead(after, r)) {
            return None;
        }
        let op = match f {
            Some(f) => Compound::Int(f, int_of(&*regs.add(b as usize))?),
            None => Compound::Concat(b),
        };
        let key = match key {
            Some(r) => Some(key_of(&*regs.add(r as usize))?),
            None => None,
        };
        let mut digits = [0; 20];
        let tail = match op {
            Compound::Concat(b) => Some(concat_operand(&*regs.add(b as usize), &mut digits)?),
            Compound::Int(..) => None,
        };
        // (An int stays an int, a string one: the type of the property that
        // allowed it allows the new one.)
        let write = |slot: &mut Value| match (op, slot) {
            (Compound::Int(f, y), Value::Int(x)) => {
                *x = f(*x, y)?;
                Some(())
            }
            (Compound::Concat(_), Value::Str(s)) => {
                append_to(s, tail.as_ref()?.bytes()).then_some(())
            }
            _ => None,
        };
        match (name, key) {
            (_, Some(key)) => self.with_array(top, regs, cv, name, |a| {
                // (A shared array is copied only for a write that goes
                // through.)
                if a.has_iters() || a.ref_count() != 1 {
                    return None;
                }
                write(a.get_mut(&key)?)
            }),
            (Some(name), None) => self.with_cached_prop(top, cv, name, |slot, _| write(slot)),
            (None, None) => None,
        }?;
        Some(n + 3)
    }

    /// `$a .= $b`, whose result is unused: the `Concat` at `ip` and the
    /// assignment after it. False: nothing was done.
    ///
    /// # Safety
    /// As [`Vm::assign_direct`]; `regs` holds `a` and `b`.
    #[inline(always)]
    pub(crate) unsafe fn append_direct(
        &mut self,
        regs: *mut Value,
        ip: *const Instr,
        [dst, a, b]: [Reg; 3],
    ) -> bool {
        let Instr::AssignOp { cv, src } = *ip.add(1) else {
            return false;
        };
        if cv != a || src != dst || a == b || !dead(*ip.add(2), dst) {
            return false;
        }
        let mut digits = [0; 20];
        let Some(tail) = concat_operand(&*regs.add(b as usize), &mut digits) else {
            return false;
        };
        match &mut *regs.add(a as usize) {
            Value::Str(s) => append_to(s, tail.bytes()),
            Value::Ref(rc) => match rc.try_borrow_mut().as_deref_mut() {
                Ok(Value::Str(s)) => append_to(s, tail.bytes()),
                _ => false,
            },
            _ => false,
        }
    }
}
