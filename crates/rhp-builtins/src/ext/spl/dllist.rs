//! `SplDoublyLinkedList` (ext/spl/spl_dllist.c). The class is in
//! prelude.php, its methods declarations around the `__spl_dll_*` helpers
//! here. An element has an id, never used again, and the list is made of
//! arrays by id: the values, and the ids of the next and the previous
//! element where these are not the ids next to its own. So a list that only
//! grows and shrinks at its ends has no links at all.
//!
//! `get_iterator` (spl_dllist_get_iterator): a `foreach` walks the list with
//! its own traverse pointer and position, so nested loops over one list (and
//! the list's own `current()`) don't disturb each other.

use std::cell::Cell;

use rhp_values::ops::deref;
use rhp_values::{ArrayKey, ObjectHandle, PhpArray, Value};

use super::plain::{method, PlainMethod};
use super::slots;
use crate::zend::internal_iterator::{self, IteratorFuncs};
use crate::zend::object_handlers::{CloneObj, FreeOrder, ObjectHandlers};
use crate::{Host, Thrown};

pub(super) static HANDLERS: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::Custom(clone),
    get_iterator: Some(get_iterator),
    free_order: FreeOrder::Linked(from_tail),
    ..ObjectHandlers::STD
};

const VALUES: usize = 0;
const NEXT: usize = 1;
const PREV: usize = 2;
const HEAD: usize = 3;
const TAIL: usize = 4;
const COUNT: usize = 5;
const LAST_ID: usize = 6;
const TRAVERSE: usize = 7;
const POSITION: usize = 8;
const FLAGS: usize = 9;

const IT_DELETE: i64 = 1;
const IT_LIFO: i64 = 2;
/// SPL_DLLIST_IT_FIX: the direction can't change.
const IT_FIX: i64 = 4;

fn count(h: &ObjectHandle) -> i64 {
    slots::int(h, COUNT).unwrap_or(0)
}

/// intern->flags; the class's own until something sets them
/// (spl_dllist_object_new_ex).
#[inline]
fn flags(host: &mut dyn Host, h: &ObjectHandle) -> i64 {
    match slots::int(h, FLAGS) {
        Some(f) => f,
        None => class_flags(host, h),
    }
}

#[cold]
fn class_flags(host: &mut dyn Host, h: &ObjectHandle) -> i64 {
    let class = host.class_name(h.borrow().class).unwrap_or_default();
    let f = if host.reflect_is_a(&class, b"SplStack") {
        IT_FIX | IT_LIFO
    } else if host.reflect_is_a(&class, b"SplQueue") {
        IT_FIX
    } else {
        0
    };
    slots::set(h, FLAGS, Value::Int(f));
    f
}

/// The element after (`next`) or before the element `id`; none once that
/// left the list.
fn link(h: &ObjectHandle, id: i64, next: bool) -> Option<i64> {
    let (end, links, by) = if next {
        (TAIL, NEXT, 1)
    } else {
        (HEAD, PREV, -1)
    };
    if slots::int(h, end) == Some(id) {
        return None;
    }
    let key = ArrayKey::Int(id);
    if !slots::array(h, VALUES, |a| a.contains_key(&key))? {
        return None;
    }
    let other = slots::array(h, links, |a| match a.get(&key) {
        Some(Value::Int(i)) => Some(*i),
        _ => None,
    });
    Some(other.flatten().unwrap_or(id + by))
}

/// The ids from the tail to the head (spl_dllist_object_free_storage pops
/// the elements); `None` for a list without links, which has them in order.
fn from_tail(h: &ObjectHandle) -> Option<Vec<i64>> {
    if slots::array(h, PREV, PhpArray::is_empty)? {
        return None;
    }
    let mut ids = Vec::new();
    let mut at = slots::int(h, TAIL);
    while let Some(id) = at {
        ids.push(id);
        at = link(h, id, false);
    }
    Some(ids)
}

/// Make `a` and `b` neighbours; `None`: beyond that end of the list. The
/// element at an end has no link there: an element put behind it later may be
/// the one next to its id.
fn join(h: &ObjectHandle, a: Option<i64>, b: Option<i64>) {
    let put = |links: usize, id: i64, to: i64, plain: bool| {
        slots::array_mut(h, links, |l| match plain {
            true if l.is_empty() => {}
            true => drop(l.remove(&ArrayKey::Int(id))),
            false => l.insert(ArrayKey::Int(id), Value::Int(to)),
        });
    };
    if let (Some(a), Some(b)) = (a, b) {
        put(NEXT, a, b, b == a + 1);
        put(PREV, b, a, b == a + 1);
        return;
    }
    if a.is_none() {
        slots::set_int(h, HEAD, b);
        if let Some(b) = b {
            put(PREV, b, 0, true);
        }
    }
    if b.is_none() {
        slots::set_int(h, TAIL, a);
        if let Some(a) = a {
            put(NEXT, a, 0, true);
        }
    }
}

/// Put `v` between the neighbours `before` and `after`.
fn add(h: &ObjectHandle, v: Value, before: Option<i64>, after: Option<i64>) {
    let id = slots::int(h, LAST_ID).unwrap_or(0) + 1;
    slots::set(h, LAST_ID, Value::Int(id));
    slots::array_mut(h, VALUES, |a| a.insert(ArrayKey::Int(id), v));
    join(h, before, Some(id));
    join(h, Some(id), after);
    slots::set(h, COUNT, Value::Int(count(h) + 1));
}

fn push(h: &ObjectHandle, v: Value) {
    add(h, v, slots::int(h, TAIL), None);
}

/// Unlink the element `id`; its value.
fn take(h: &ObjectHandle, id: i64) -> Value {
    let (before, after) = (link(h, id, false), link(h, id, true));
    let key = ArrayKey::Int(id);
    for links in [NEXT, PREV] {
        slots::array_mut(h, links, |a| {
            if !a.is_empty() {
                drop(a.remove(&key));
            }
        });
    }
    if before.is_none() && after.is_none() {
        slots::set(h, HEAD, Value::Null);
        slots::set(h, TAIL, Value::Null);
    } else {
        join(h, before, after);
    }
    slots::set(h, COUNT, Value::Int(count(h) - 1));
    let v = slots::array_mut(h, VALUES, |a| a.remove(&key));
    v.flatten().unwrap_or(Value::Null)
}

/// spl_ptr_llist_pop (`back`) or spl_ptr_llist_shift.
fn take_end(h: &ObjectHandle, back: bool) -> Option<Value> {
    let end = slots::int(h, if back { TAIL } else { HEAD })?;
    Some(take(h, end))
}

fn value(h: &ObjectHandle, id: i64) -> Option<Value> {
    slots::array(h, VALUES, |a| a.get(&ArrayKey::Int(id)).map(deref)).flatten()
}

/// Where a walk stands: the element's id, and the position.
type Walk = (Option<i64>, i64);

/// spl_dllist_it_helper_move_forward; also the value it took off the list.
fn move_forward(h: &ObjectHandle, flags: i64, (at, position): Walk) -> (Walk, Option<Value>) {
    let Some(old) = at else {
        return ((at, position), None);
    };
    let back = flags & IT_LIFO != 0;
    let next = link(h, old, !back);
    if flags & IT_DELETE != 0 {
        let position = if back { position - 1 } else { position };
        return ((next, position), take_end(h, back));
    }
    ((next, if back { position - 1 } else { position + 1 }), None)
}

/// spl_dllist_it_helper_rewind
fn start(h: &ObjectHandle, flags: i64) -> Walk {
    if flags & IT_LIFO != 0 {
        (slots::int(h, TAIL), count(h) - 1)
    } else {
        (slots::int(h, HEAD), 0)
    }
}

/// `spl_dllist_it`.
struct DllIter {
    list: ObjectHandle,
    flags: i64,
    walk: Cell<Walk>,
}

impl IteratorFuncs for DllIter {
    fn object(&self) -> Option<&ObjectHandle> {
        Some(&self.list)
    }

    fn valid(&self, _: &mut dyn Host) -> Result<bool, Thrown> {
        Ok(self.walk.get().0.is_some())
    }

    fn current(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(self.walk.get().0.and_then(|e| value(&self.list, e)))
    }

    fn key(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(Some(Value::Int(self.walk.get().1)))
    }

    fn move_forward(&self, _: &mut dyn Host) -> Result<(), Thrown> {
        let (walk, gone) = move_forward(&self.list, self.flags, self.walk.get());
        self.walk.set(walk);
        drop(gone);
        Ok(())
    }

    fn fetch_plain(&self, fetched: bool) -> Option<Option<(ArrayKey, Value)>> {
        if self.flags & IT_DELETE != 0 {
            return None;
        }
        if fetched {
            let (walk, _) = move_forward(&self.list, self.flags, self.walk.get());
            self.walk.set(walk);
        }
        let (at, position) = self.walk.get();
        Some(at.map(|e| {
            let v = value(&self.list, e).unwrap_or(Value::Null);
            (ArrayKey::Int(position), v)
        }))
    }

    fn rewind(&self, _: &mut dyn Host) -> Result<(), Thrown> {
        self.walk.set(start(&self.list, self.flags));
        Ok(())
    }
}

/// spl_dllist_get_iterator.
fn get_iterator(
    host: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    super::no_foreach_by_reference(by_ref)?;
    let it = DllIter {
        list: h.clone(),
        flags: flags(host, h),
        walk: Cell::new(own_walk(h)),
    };
    internal_iterator::create(host, Box::new(it))
}

/// spl_dllist_object_new_ex's clone stands on its head, at position 0.
fn clone(_: &mut dyn Host, _: &ObjectHandle, new: &ObjectHandle) -> Result<(), Thrown> {
    set_walk(new, (slots::int(new, HEAD), 0));
    Ok(())
}

// --- the methods -------------------------------------------------------------

/// `$this`, the first argument of every helper.
fn this(args: &[Value]) -> Result<&ObjectHandle, Thrown> {
    match &args[0] {
        Value::Object(h) => Ok(h),
        _ => Err(Thrown::error("Error", "no list")),
    }
}

#[cold]
fn empty(what: &str) -> Thrown {
    Thrown::error(
        "RuntimeException",
        format!("Can't {what} an empty datastructure"),
    )
}

/// intern->traverse_pointer and intern->traverse_position.
fn own_walk(h: &ObjectHandle) -> Walk {
    (
        slots::int(h, TRAVERSE),
        slots::int(h, POSITION).unwrap_or(0),
    )
}

fn set_walk(h: &ObjectHandle, (at, position): Walk) {
    slots::set_int(h, TRAVERSE, at);
    slots::set(h, POSITION, Value::Int(position));
}

/// `__spl_dll_flags($this)`
fn fn_flags(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(flags(host, this(args)?)))
}

/// `__spl_dll_push($this, $value)`
fn fn_push(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    push(this(args)?, args[1].clone());
    Ok(Value::Null)
}

/// `__spl_dll_unshift($this, $value)`
fn fn_unshift(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    add(h, args[1].clone(), None, slots::int(h, HEAD));
    Ok(Value::Null)
}

/// `__spl_dll_pop($this)`
fn fn_pop(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    take_end(this(args)?, true).ok_or_else(|| empty("pop from"))
}

/// `__spl_dll_shift($this)`
fn fn_shift(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    take_end(this(args)?, false).ok_or_else(|| empty("shift from"))
}

/// `__spl_dll_end($this, $last)`: top() and bottom().
fn fn_end(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    let last = matches!(args[1], Value::Bool(true));
    let end = slots::int(h, if last { TAIL } else { HEAD });
    end.and_then(|e| value(h, e))
        .ok_or_else(|| empty("peek at"))
}

/// `__spl_dll_next($this, $id)`: the id after `$id` (none given: the first).
fn fn_next(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    let next = match args[1] {
        Value::Int(id) => link(h, id, true),
        _ => slots::int(h, HEAD),
    };
    Ok(next.map_or(Value::Null, Value::Int))
}

/// `__spl_dll_list($this)`: the values in their order.
fn fn_list(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    let mut list = PhpArray::new();
    let mut at = slots::int(h, HEAD);
    while let Some(e) = at {
        list.push(value(h, e).unwrap_or(Value::Null));
        at = link(h, e, true);
    }
    Ok(Value::Array(list))
}

/// spl_ptr_llist_offset for the index in `args[1]`, checked by the method.
fn offset(host: &mut dyn Host, args: &[Value]) -> Result<i64, Thrown> {
    let h = this(args)?;
    let back = flags(host, h) & IT_LIFO != 0;
    let mut at = slots::int(h, if back { TAIL } else { HEAD });
    if let Value::Int(n) = args[1] {
        for _ in 0..n {
            at = at.and_then(|e| link(h, e, !back));
        }
    }
    at.ok_or_else(|| Thrown::error("OutOfRangeException", "Offset invalid"))
}

/// `__spl_dll_get($this, $index)`
fn fn_get(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let e = offset(host, args)?;
    Ok(value(this(args)?, e).unwrap_or(Value::Null))
}

/// `__spl_dll_set($this, $index, $value)`: the old value, for the caller to
/// drop.
fn fn_set(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let e = ArrayKey::Int(offset(host, args)?);
    let old = slots::array_mut(this(args)?, VALUES, |a| {
        a.get_mut(&e).map(|v| std::mem::replace(v, args[2].clone()))
    });
    Ok(old.flatten().unwrap_or(Value::Null))
}

/// `__spl_dll_add($this, $index, $value)`: before the element there.
fn fn_add(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let e = offset(host, args)?;
    let h = this(args)?;
    add(h, args[2].clone(), link(h, e, false), Some(e));
    Ok(Value::Null)
}

/// `__spl_dll_unset($this, $index)`: the value, for the caller to drop (a
/// destructor may use the list).
fn fn_unset(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let e = offset(host, args)?;
    let h = this(args)?;
    let v = take(h, e);
    if slots::int(h, TRAVERSE) == Some(e) {
        slots::set(h, TRAVERSE, Value::Null);
    }
    Ok(v)
}

/// `__spl_dll_rewind($this)`
fn fn_rewind(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    let f = flags(host, h);
    set_walk(h, start(h, f));
    Ok(Value::Null)
}

/// `__spl_dll_current($this)`
fn fn_current(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    let v = slots::int(h, TRAVERSE).and_then(|e| value(h, e));
    Ok(v.unwrap_or(Value::Null))
}

/// `__spl_dll_move($this, $toggle)`: next(), or prev() with IT_MODE_LIFO to
/// toggle. The value it took off the list, for the caller to drop.
fn fn_move(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    let toggle = match args[1] {
        Value::Int(n) => n,
        _ => 0,
    };
    let f = flags(host, h) ^ toggle;
    let (walk, gone) = move_forward(h, f, own_walk(h));
    set_walk(h, walk);
    Ok(gone.unwrap_or(Value::Null))
}

// --- without a frame (see `plain`) ---------------------------------------------

type Args<'a> = &'a mut [Value];

fn plain_count(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::int(h, COUNT).map(Value::Int)
}

fn plain_is_empty(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::int(h, COUNT).map(|n| Value::Bool(n == 0))
}

/// push() onto an empty list, or one that ends in the newest element: no
/// links.
fn plain_push(_: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let (last, tail) = (slots::int(h, LAST_ID)?, slots::int(h, TAIL));
    if tail.is_some_and(|t| t != last) {
        return None;
    }
    let id = last + 1;
    let stored = slots::array_mut(h, VALUES, |a| {
        a.store_in_place(Some(ArrayKey::Int(id)), &mut args[0])
    });
    if stored != Some(true) {
        return None;
    }
    slots::set(h, LAST_ID, Value::Int(id));
    if tail.is_none() {
        slots::set(h, HEAD, Value::Int(id));
    }
    slots::set(h, TAIL, Value::Int(id));
    slots::set(h, COUNT, Value::Int(count(h) + 1));
    Some(Value::Null)
}

fn plain_pop(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    take_end(h, true)
}

fn plain_shift(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    take_end(h, false)
}

fn plain_top(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    value(h, slots::int(h, TAIL)?)
}

fn plain_bottom(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    value(h, slots::int(h, HEAD)?)
}

fn plain_valid(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    Some(Value::Bool(slots::int(h, TRAVERSE).is_some()))
}

fn plain_current(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let v = slots::int(h, TRAVERSE).and_then(|e| value(h, e));
    Some(v.unwrap_or(Value::Null))
}

fn plain_position(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::int(h, POSITION).map(Value::Int)
}

fn plain_next(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let f = slots::int(h, FLAGS).filter(|f| f & IT_DELETE == 0)?;
    set_walk(h, move_forward(h, f, own_walk(h)).0);
    Some(Value::Null)
}

fn plain_rewind(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    set_walk(h, start(h, slots::int(h, FLAGS)?));
    Some(Value::Null)
}

const LIST: &str = "SplDoublyLinkedList";

pub(super) static PLAIN: &[PlainMethod] = &[
    method(LIST, "count", 0, plain_count),
    method(LIST, "isEmpty", 0, plain_is_empty),
    method(LIST, "push", 1, plain_push),
    method(LIST, "pop", 0, plain_pop),
    method(LIST, "shift", 0, plain_shift),
    method(LIST, "top", 0, plain_top),
    method(LIST, "bottom", 0, plain_bottom),
    method(LIST, "valid", 0, plain_valid),
    method(LIST, "current", 0, plain_current),
    method(LIST, "key", 0, plain_position),
    method(LIST, "next", 0, plain_next),
    method(LIST, "rewind", 0, plain_rewind),
    method("SplQueue", "enqueue", 1, plain_push),
    method("SplQueue", "dequeue", 0, plain_shift),
];

pub(super) fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__spl_dll_flags", fn_flags, 1, Some(1)),
            ("__spl_dll_push", fn_push, 2, Some(2)),
            ("__spl_dll_unshift", fn_unshift, 2, Some(2)),
            ("__spl_dll_pop", fn_pop, 1, Some(1)),
            ("__spl_dll_shift", fn_shift, 1, Some(1)),
            ("__spl_dll_end", fn_end, 2, Some(2)),
            ("__spl_dll_next", fn_next, 2, Some(2)),
            ("__spl_dll_list", fn_list, 1, Some(1)),
            ("__spl_dll_get", fn_get, 2, Some(2)),
            ("__spl_dll_set", fn_set, 3, Some(3)),
            ("__spl_dll_add", fn_add, 3, Some(3)),
            ("__spl_dll_unset", fn_unset, 2, Some(2)),
            ("__spl_dll_rewind", fn_rewind, 1, Some(1)),
            ("__spl_dll_current", fn_current, 1, Some(1)),
            ("__spl_dll_move", fn_move, 2, Some(2)),
        ],
    );
}
