//! `$t = &$a; $a[] = $t;`: an array stored in itself.
//!
//! php separates the containers of a write first and reads the value after
//! that (ZEND_ASSIGN_DIM): when the variable that is read refers to one of
//! them, that array becomes its own element. The other ways to assign hold
//! the value while they separate, which leaves a copy. (`$a[] = $a` copies
//! in php too: the compiler reads the value into a temporary first,
//! zend_is_assign_to_self.)

use std::cell::RefCell;
use std::rc::Rc;

use rhp_bytecode::Reg;
use rhp_values::{gc, ArrayKey, ClassId, PhpArray, PhpStr, Value};

use crate::append::append_key;
use crate::lvalue::{plain_key, CursorRoot, CursorStep};
use crate::Vm;

/// The cell the variable `v` refers to, when that holds an array, or
/// null, which the write may make one.
#[inline(always)]
pub(crate) fn array_cell(v: &Value) -> Option<*const RefCell<Value>> {
    let Value::Ref(rc) = v else { return None };
    // (Held by `v` alone, it is on no path.)
    if Rc::strong_count(rc) == 1 {
        return None;
    }
    let array = matches!(
        rc.try_borrow().as_deref(),
        Ok(Value::Array(_) | Value::Null)
    );
    array.then_some(Rc::as_ptr(rc))
}

impl Vm {
    /// The write of variable `src` at the open cursor, when the path goes
    /// through `own`, the cell of the array it holds ([`array_cell`]).
    /// Gives what was there. `None`, with nothing changed, when it is none of
    /// them or something else has a say in the write.
    #[cold]
    #[inline(never)]
    pub(crate) fn store_in_itself(
        &mut self,
        top: usize,
        src: Reg,
        own: *const RefCell<Value>,
    ) -> Option<Value> {
        if self.deferred_undef_key.is_some() || !self.static_root_plain()? {
            return None;
        }
        let scope = self.stack[top].defining_class;
        let steps = &self.cursor_steps[..];
        let root: *mut Value = match &self.cursor_root {
            CursorRoot::Cv(cv) if *cv == src => return None,
            CursorRoot::Cv(cv) => &mut self.stack[top].regs[*cv as usize],
            CursorRoot::Cell(rc) => rc.as_ptr(),
        };
        let at_root = matches!(&self.cursor_root, CursorRoot::Cell(rc) if Rc::as_ptr(rc) == own);
        // SAFETY: a live slot; the look changes nothing.
        if !self.goes_through(unsafe { &*root }, steps, scope, own)? && !at_root {
            return None;
        }
        // SAFETY: nothing runs and nothing is released between here and the
        // write, and no `RefCell` on the way is borrowed (just looked at).
        unsafe {
            let slot = self.slot_below(root, steps, scope)?;
            let v = match &self.stack[top].regs[src as usize] {
                Value::Ref(rc) => rc.borrow().clone(),
                _ => return None,
            };
            if let Value::Array(a) = &v {
                gc::note_own_array(a.rc());
            }
            Some(std::ptr::replace(slot, v))
        }
    }

    /// Whether `steps` below `v` lead through the cell `own`; `None` when
    /// they do not go over elements and plain properties alone.
    fn goes_through(
        &self,
        v: &Value,
        steps: &[CursorStep],
        scope: Option<ClassId>,
        own: *const RefCell<Value>,
    ) -> Option<bool> {
        if let Value::Ref(rc) = v {
            let v = rc.try_borrow().ok()?;
            // (A type says nothing about the elements of an array.)
            if self.typed_refs.has(rc) && (steps.is_empty() || !matches!(*v, Value::Array(_))) {
                return None;
            }
            let below = self.goes_through(&v, steps, scope, own)?;
            return Some(below || Rc::as_ptr(rc) == own && !steps.is_empty());
        }
        let Some((step, rest)) = steps.split_first() else {
            return Some(false);
        };
        match (v, step) {
            // (A place that is not there yet becomes an array.)
            (Value::Undef | Value::Null, CursorStep::Key(_) | CursorStep::Append) => {
                (self.own_key(step).is_some() || matches!(step, CursorStep::Append))
                    .then_some(())?;
                self.goes_through(&Value::Null, rest, scope, own)
            }
            (Value::Array(a), _) => {
                if a.has_iters() && a.ref_count() != 1 {
                    return None;
                }
                let next = match step {
                    CursorStep::Append => {
                        a.data().next_append_key()?;
                        None
                    }
                    _ => a.get(&self.own_key(step)?),
                };
                self.goes_through(next.unwrap_or(&Value::Null), rest, scope, own)
            }
            (Value::Object(h), CursorStep::Prop(name)) => {
                let key = append_key(&self.classes, h, name, scope)?;
                let od = h.try_borrow().ok()?;
                let v = od.props().get(&key)?;
                if !matches!(v, Value::Object(_)) && !self.may_write_slot(od.class, &key, scope)
                    || rest.is_empty()
                        && self
                            .class(od.class)
                            .props
                            .get(&key)
                            .is_some_and(|p| p.ty.is_some())
                {
                    return None;
                }
                self.goes_through(v, rest, scope, own)
            }
            _ => None,
        }
    }

    /// The key `step` writes at. A diagnostic it has came before.
    fn own_key(&self, step: &CursorStep) -> Option<ArrayKey> {
        match step {
            CursorStep::Key(Value::Null) => Some(ArrayKey::from_php_str(&PhpStr::from(""))),
            CursorStep::Key(Value::Bool(b)) => Some(ArrayKey::Int((*b).into())),
            CursorStep::Key(Value::Float(f)) => Some(ArrayKey::Int(rhp_values::float_to_int(*f))),
            _ => plain_key(step),
        }
    }

    /// The slot at `steps` below `v`, made if it is not there.
    ///
    /// # Safety
    /// [`Vm::goes_through`] took the path; the slot is good until something
    /// writes or runs.
    unsafe fn slot_below(
        &self,
        v: *mut Value,
        steps: &[CursorStep],
        scope: Option<ClassId>,
    ) -> Option<*mut Value> {
        if let Value::Ref(rc) = &*v {
            return self.slot_below(rc.as_ptr(), steps, scope);
        }
        let Some((step, rest)) = steps.split_first() else {
            return Some(v);
        };
        if let Value::Undef | Value::Null = &*v {
            *v = Value::Array(PhpArray::new());
        }
        let next: *mut Value = match (&mut *v, step) {
            (Value::Array(a), CursorStep::Append) => a.append_mut()?,
            (Value::Array(a), _) => {
                let key: ArrayKey = self.own_key(step)?;
                a.get_or_insert_mut(key)
            }
            (Value::Object(h), CursorStep::Prop(name)) => {
                let key = append_key(&self.classes, h, name, scope)?;
                (*h.as_ptr()).props_mut().get_mut(&key)?
            }
            _ => return None,
        };
        self.slot_below(next, rest, scope)
    }
}
