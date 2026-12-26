//! The state of the SPL structures whose methods are prelude declarations:
//! private properties of the base class, which come first in every object of
//! it and so have a fixed slot.

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, ObjectHandle, PhpArray, Value};
use rustc_hash::FxHashMap;

use crate::{Host, Thrown};

/// The int in slot `i`, `None` for null.
#[inline]
pub(super) fn int(h: &ObjectHandle, i: usize) -> Option<i64> {
    match h.borrow().props().slot(i) {
        Some(Value::Int(n)) => Some(*n),
        _ => None,
    }
}

#[inline]
pub(super) fn is_true(h: &ObjectHandle, i: usize) -> bool {
    matches!(h.borrow().props().slot(i), Some(Value::Bool(true)))
}

/// Store a scalar over a scalar in slot `i`.
#[inline]
pub(super) fn set(h: &ObjectHandle, i: usize, v: Value) {
    if let Some(slot) = h.borrow_mut().props_mut().slot_mut(i) {
        debug_assert!(matches!(slot, Value::Null | Value::Int(_) | Value::Bool(_)));
        *slot = v;
    }
}

pub(super) fn set_int(h: &ObjectHandle, i: usize, n: Option<i64>) {
    set(h, i, n.map_or(Value::Null, Value::Int));
}

/// Look at the array in slot `i` (behind a reference, once a method passed it
/// to `reset()` and the like). `f` runs no code of the program.
#[inline]
pub(super) fn array<R>(h: &ObjectHandle, i: usize, f: impl FnOnce(&PhpArray) -> R) -> Option<R> {
    match h.borrow().props().slot(i) {
        Some(Value::Array(a)) => Some(f(a)),
        Some(Value::Ref(r)) => match &*r.borrow() {
            Value::Array(a) => Some(f(a)),
            _ => None,
        },
        _ => None,
    }
}

/// Change the array in slot `i`. `f` drops no value: that could run code
/// which uses the object.
#[inline]
pub(super) fn array_mut<R>(
    h: &ObjectHandle,
    i: usize,
    f: impl FnOnce(&mut PhpArray) -> R,
) -> Option<R> {
    match h.borrow_mut().props_mut().slot_mut(i) {
        Some(Value::Array(a)) => Some(f(a)),
        Some(Value::Ref(r)) => match &mut *r.borrow_mut() {
            Value::Array(a) => Some(f(a)),
            _ => None,
        },
        _ => None,
    }
}

/// The class that has the method `name` of `h` (`func->common.scope`).
pub(super) fn method_scope(
    host: &mut dyn Host,
    h: &ObjectHandle,
    name: &str,
) -> Result<Vec<u8>, Thrown> {
    let mut m = PhpArray::with_capacity(2);
    m.push(Value::Object(h.clone()));
    m.push(Value::str(name));
    let info = host.reflect_op(b"fn", &[Value::Array(m)])?;
    let scope = match &info {
        Value::Array(a) => a.get(&ArrayKey::from_bytes(b"class")).map(deref),
        _ => None,
    };
    Ok(match scope {
        Some(Value::Str(s)) => s.as_bytes().to_vec(),
        _ => Vec::new(),
    })
}

/// What `ask` finds out about the class of `h` (which methods a subclass
/// overrides), asked once per class; `family` names the answers.
#[inline]
pub(super) fn of_class(
    host: &mut dyn Host,
    h: &ObjectHandle,
    family: &'static str,
    ask: fn(&mut dyn Host, &ObjectHandle) -> Result<u8, Thrown>,
) -> Result<u8, Thrown> {
    type Known = FxHashMap<u32, u8>;
    fn known<'h>(host: &'h mut dyn Host, family: &'static str) -> Option<&'h mut Known> {
        host.module_state(family, || Box::<Known>::default())?
            .downcast_mut()
    }
    let class = h.borrow().class;
    if let Some(&o) = known(host, family).and_then(|m| m.get(&class)) {
        return Ok(o);
    }
    let bits = ask(host, h)?;
    if let Some(m) = known(host, family) {
        m.insert(class, bits);
    }
    Ok(bits)
}
