//! `SplHeap` and `SplPriorityQueue` (ext/spl/spl_heap.c): the heap proper.
//! The classes are in iterators.php, their methods declarations around the
//! `__spl_heap_*` helpers here. The elements are a packed array in a slot,
//! those of a priority queue as pairs: the data, then the priority.

use std::cmp::Ordering;

use rhp_values::{conv, ArrayKey, ObjectHandle, PhpArray, PhpStr, Value};
use smallvec::SmallVec;

use super::plain::{method, PlainMethod};
use super::slots;
use crate::host::host_compare;
use crate::zend::internal_iterator::{self, IteratorFuncs};
use crate::zend::object_handlers::ObjectHandlers;
use crate::{Host, Thrown};

/// spl_heap_get_iterator, spl_pqueue_get_iterator.
pub(super) static HANDLERS: ObjectHandlers = ObjectHandlers {
    get_iterator: Some(get_iterator),
    ..ObjectHandlers::STD
};

// The slots of both classes; the second has one more.
const ELEMENTS: usize = 0;
const COUNT: usize = 1;
const CORRUPT: usize = 2;
const LOCKED: usize = 3;
const EXTRACT: usize = 4;

const EXTR_DATA: i64 = 1;
const EXTR_PRIORITY: i64 = 2;
const EXTR_BOTH: i64 = 3;

/// How the elements compare: `heap->cmp`.
#[derive(Clone, Copy, PartialEq)]
enum Cmp {
    /// The class's own `compare()` (`fptr_cmp`).
    User,
    Max,
    Min,
    Queue,
}

/// The heap of `h`.
#[derive(Clone, Copy)]
struct Heap<'h> {
    h: &'h ObjectHandle,
    cmp: Cmp,
    /// Values per element.
    width: usize,
}

const USER: u8 = 1;
const MIN: u8 = 2;
const QUEUE: u8 = 4;

fn kind(host: &mut dyn Host, h: &ObjectHandle) -> Result<u8, Thrown> {
    let class = host.class_name(h.borrow().class).unwrap_or_default();
    let queue = host.reflect_is_a(&class, b"SplPriorityQueue");
    let own = match slots::method_scope(host, h, "compare")?.as_slice() {
        b"SplMinHeap" => MIN,
        b"SplMaxHeap" | b"SplPriorityQueue" => 0,
        _ => USER,
    };
    Ok(own | if queue { QUEUE } else { 0 })
}

/// spl_heap_consistency_validations
fn check(h: &ObjectHandle, write: bool) -> Result<(), Thrown> {
    if slots::is_true(h, CORRUPT) {
        return Err(runtime_error(
            "Heap is corrupted, heap properties are no longer ensured.",
        ));
    }
    if write && slots::is_true(h, LOCKED) {
        return Err(runtime_error(
            "Heap cannot be changed when it is already being modified.",
        ));
    }
    Ok(())
}

#[cold]
fn runtime_error(message: &str) -> Thrown {
    Thrown::error("RuntimeException", message)
}

fn count(h: &ObjectHandle) -> usize {
    slots::int(h, COUNT).unwrap_or(0) as usize
}

impl<'h> Heap<'h> {
    #[inline]
    fn of(host: &mut dyn Host, h: &'h ObjectHandle) -> Result<Heap<'h>, Thrown> {
        let k = slots::of_class(host, h, "spl_heap", kind)?;
        let (cmp, width) = match k {
            k if k & USER != 0 => (Cmp::User, if k & QUEUE != 0 { 2 } else { 1 }),
            k if k & QUEUE != 0 => (Cmp::Queue, 2),
            MIN => (Cmp::Min, 1),
            _ => (Cmp::Max, 1),
        };
        Ok(Heap { h, cmp, width })
    }

    /// The part of element `i` that is compared.
    fn compared(&self, i: usize) -> Value {
        let at = i * self.width + self.width - 1;
        slots::array(self.h, ELEMENTS, |a| {
            a.get(&ArrayKey::Int(at as i64)).cloned()
        })
        .flatten()
        .unwrap_or(Value::Null)
    }

    fn cmp(&self, host: &mut dyn Host, a: Value, b: Value) -> Result<Ordering, Thrown> {
        let (a, b) = match self.cmp {
            Cmp::User => {
                let r = host.call_method(self.h, b"compare", vec![a, b])?;
                let n = match r {
                    Value::Int(n) => n,
                    r => conv::to_int(&r),
                };
                return Ok(n.cmp(&0));
            }
            Cmp::Min => (b, a),
            Cmp::Max | Cmp::Queue => (a, b),
        };
        match (&a, &b) {
            (Value::Int(a), Value::Int(b)) => Ok(a.cmp(b)),
            _ => host_compare(host, &a, &b),
        }
    }

    /// Put element `from` at `to` too.
    fn copy(&self, to: usize, from: usize) {
        for i in 0..self.width {
            let v = slots::array(self.h, ELEMENTS, |a| {
                a.get(&ArrayKey::Int((from * self.width + i) as i64))
                    .cloned()
            });
            self.put(to * self.width + i, v.flatten().unwrap_or(Value::Null));
        }
    }

    /// Store `v` at the index `at`. What was there is held elsewhere too.
    fn put(&self, at: usize, v: Value) {
        slots::array_mut(self.h, ELEMENTS, |a| a.insert(ArrayKey::Int(at as i64), v));
    }

    /// The end of a change: `count` elements, and corrupted when a
    /// comparison threw.
    fn unlock(&self, count: usize, thrown: bool) {
        slots::set(self.h, COUNT, Value::Int(count as i64));
        slots::set(self.h, LOCKED, Value::Bool(false));
        if thrown {
            slots::set(self.h, CORRUPT, Value::Bool(true));
        }
    }

    /// spl_ptr_heap_insert
    fn insert(&self, host: &mut dyn Host, elem: &[Value]) -> Result<(), Thrown> {
        debug_assert_eq!(elem.len(), self.width);
        slots::set(self.h, LOCKED, Value::Bool(true));
        let n = count(self.h);
        let mut pos = n;
        let mut r = Ok(());
        while pos > 0 {
            let parent = (pos - 1) / 2;
            let own = elem[self.width - 1].clone();
            match self.cmp(host, self.compared(parent), own) {
                Ok(Ordering::Less) => self.copy(pos, parent),
                Ok(_) => break,
                Err(e) => {
                    r = Err(e);
                    break;
                }
            }
            pos = parent;
        }
        self.unlock(count(self.h) + 1, r.is_err());
        for (i, v) in elem.iter().enumerate() {
            self.put(pos * self.width + i, v.clone());
        }
        r
    }

    /// spl_ptr_heap_delete_top of a heap that is not empty: the element, and
    /// what a comparison threw.
    fn delete_top(&self, host: &mut dyn Host) -> (Vec<Value>, Result<(), Thrown>) {
        slots::set(self.h, LOCKED, Value::Bool(true));
        let w = self.width;
        let element = |i: usize| -> Vec<Value> {
            slots::array(self.h, ELEMENTS, |a| {
                (i * w..(i + 1) * w)
                    .map(|i| a.get(&ArrayKey::Int(i as i64)).cloned())
                    .map(|v| v.unwrap_or(Value::Null))
                    .collect()
            })
            .unwrap_or_default()
        };
        let limit = (count(self.h) - 1) / 2;
        let n = count(self.h) - 1;
        slots::set(self.h, COUNT, Value::Int(n as i64));
        let (top, bottom) = (element(0), element(n));
        let mut parent = 0;
        let r = loop {
            if parent >= limit {
                break Ok(());
            }
            let mut child = parent * 2 + 1;
            if child != n {
                match self.cmp(host, self.compared(child + 1), self.compared(child)) {
                    Ok(Ordering::Greater) => child += 1,
                    Ok(_) => {}
                    Err(e) => break Err(e),
                }
            }
            match self.cmp(host, bottom[w - 1].clone(), self.compared(child)) {
                Ok(Ordering::Less) => self.copy(parent, child),
                Ok(_) => break Ok(()),
                Err(e) => break Err(e),
            }
            parent = child;
        };
        self.unlock(n, r.is_err());
        if parent != n {
            for (i, v) in bottom.iter().enumerate() {
                self.put(parent * w + i, v.clone());
            }
        }
        // (`top` and `bottom` hold what this leaves out.)
        slots::array_mut(self.h, ELEMENTS, |a| {
            for i in (n * w..(n + 1) * w).rev() {
                a.remove(&ArrayKey::Int(i as i64));
            }
        });
        (top, r)
    }

    /// spl_pqueue_extract_helper, or a plain heap's element.
    fn value(&self, elem: Vec<Value>) -> Value {
        let mut elem = elem.into_iter();
        let data = elem.next().unwrap_or(Value::Null);
        let Some(priority) = elem.next() else {
            return data;
        };
        match slots::int(self.h, EXTRACT) {
            Some(EXTR_BOTH) => pair(data, priority),
            Some(EXTR_PRIORITY) => priority,
            _ => {
                debug_assert_eq!(slots::int(self.h, EXTRACT), Some(EXTR_DATA));
                data
            }
        }
    }

    /// The first element, of a heap that has one.
    fn top(&self) -> Option<Value> {
        if count(self.h) == 0 {
            return None;
        }
        let first = slots::array(self.h, ELEMENTS, |a| {
            a.values().take(self.width).cloned().collect()
        })?;
        Some(self.value(first))
    }
}

fn pair(data: Value, priority: Value) -> Value {
    let mut a = PhpArray::with_capacity(2);
    a.insert(ArrayKey::Str(PhpStr::from("data")), data);
    a.insert(ArrayKey::Str(PhpStr::from("priority")), priority);
    Value::Array(a)
}

/// `$this`, the first argument of every helper.
fn this(args: &[Value]) -> Result<&ObjectHandle, Thrown> {
    match &args[0] {
        Value::Object(h) => Ok(h),
        _ => Err(Thrown::error("Error", "no heap")),
    }
}

/// `__spl_heap_insert($this, $value)`, `__spl_heap_insert($this, $value,
/// $priority)`
fn fn_insert(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    check(h, true)?;
    let heap = Heap::of(host, h)?;
    heap.insert(host, &args[1..])?;
    Ok(Value::Bool(true))
}

/// `__spl_heap_extract($this)`
fn fn_extract(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    check(h, true)?;
    if count(h) == 0 {
        return Err(runtime_error("Can't extract from an empty heap"));
    }
    let heap = Heap::of(host, h)?;
    let (top, r) = heap.delete_top(host);
    r?;
    Ok(heap.value(top))
}

/// `__spl_heap_top($this)`
fn fn_top(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    check(h, false)?;
    let top = Heap::of(host, h)?.top();
    top.ok_or_else(|| runtime_error("Can't peek at an empty heap"))
}

/// `__spl_heap_current($this)`: null for an empty heap; a corrupted one is
/// not refused.
fn fn_current(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let top = Heap::of(host, this(args)?)?.top();
    Ok(top.unwrap_or(Value::Null))
}

/// `__spl_heap_next($this)`: the element that went, for the caller to drop.
fn fn_next(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let h = this(args)?;
    check(h, true)?;
    move_forward(host, h)
}

fn move_forward(host: &mut dyn Host, h: &ObjectHandle) -> Result<Value, Thrown> {
    if count(h) == 0 {
        return Ok(Value::Null);
    }
    let heap = Heap::of(host, h)?;
    let (top, r) = heap.delete_top(host);
    r?;
    Ok(list(top.into_iter()))
}

fn list(vs: impl Iterator<Item = Value>) -> Value {
    let mut a = PhpArray::new();
    vs.for_each(|v| a.push(v));
    Value::Array(a)
}

/// `__spl_heap_elements($this)`: a list of the elements, a priority queue's
/// as arrays (spl_pqueue_elem).
fn fn_elements(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let heap = Heap::of(host, this(args)?)?;
    let n = count(heap.h) * heap.width;
    let all: Vec<Value> = slots::array(heap.h, ELEMENTS, |a| a.values().take(n).cloned().collect())
        .unwrap_or_default();
    if heap.width == 1 {
        return Ok(list(all.into_iter()));
    }
    Ok(list(
        all.as_chunks::<2>()
            .0
            .iter()
            .map(|e| pair(e[0].clone(), e[1].clone())),
    ))
}

/// The iterator of a `foreach`: always at the top element.
struct HeapIter(ObjectHandle);

impl IteratorFuncs for HeapIter {
    fn object(&self) -> Option<&ObjectHandle> {
        Some(&self.0)
    }

    fn valid(&self, _: &mut dyn Host) -> Result<bool, Thrown> {
        Ok(count(&self.0) != 0)
    }

    fn current(&self, host: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        check(&self.0, false)?;
        Ok(Heap::of(host, &self.0)?.top())
    }

    fn key(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(Some(Value::Int(count(&self.0) as i64 - 1)))
    }

    fn move_forward(&self, host: &mut dyn Host) -> Result<(), Thrown> {
        check(&self.0, true)?;
        move_forward(host, &self.0).map(drop)
    }

    fn rewind(&self, _: &mut dyn Host) -> Result<(), Thrown> {
        Ok(())
    }
}

fn get_iterator(
    host: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    super::no_foreach_by_reference(by_ref)?;
    internal_iterator::create(host, Box::new(HeapIter(h.clone())))
}

// --- without a frame (see `plain`) ---------------------------------------------

type Args<'a> = &'a mut [Value];

fn plain_count(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::int(h, COUNT).map(Value::Int)
}

fn plain_is_empty(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::int(h, COUNT).map(|n| Value::Bool(n == 0))
}

fn plain_valid(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::int(h, COUNT).map(|n| Value::Bool(n > 0))
}

/// The heap of `h` with its class's own order, when a change of it now is
/// allowed and calls no code.
fn plain_heap<'h>(host: &mut dyn Host, h: &'h ObjectHandle) -> Option<Heap<'h>> {
    check(h, true).ok()?;
    Heap::of(host, h).ok().filter(|p| p.cmp != Cmp::User)
}

impl Heap<'_> {
    /// Whether the int `a` is less than the int `b` in the heap's order.
    fn below(&self, a: i64, b: i64) -> bool {
        match self.cmp {
            Cmp::Min => b < a,
            _ => a < b,
        }
    }

    /// The int that element `i` of `list` is compared by.
    fn int_at(&self, list: &[Value], i: usize) -> Option<i64> {
        match list.get(i * self.width + self.width - 1)? {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    fn swap(&self, list: &mut [Value], a: usize, b: usize) {
        for i in 0..self.width {
            list.swap(a * self.width + i, b * self.width + i);
        }
    }

    /// The path of the last element of `list` when it takes the place of
    /// the first: spl_ptr_heap_delete_top's comparisons, all of ints.
    fn path_down(&self, list: &[Value], n: usize) -> Option<SmallVec<[usize; 32]>> {
        let mut path = SmallVec::new();
        let bottom = self.int_at(list, n)?;
        let mut parent = 0;
        while parent < n / 2 {
            let mut child = parent * 2 + 1;
            let mut at = self.int_at(list, child)?;
            if child != n {
                let other = self.int_at(list, child + 1)?;
                if self.below(at, other) {
                    (child, at) = (child + 1, other);
                }
            }
            if !self.below(bottom, at) {
                break;
            }
            path.push(child);
            parent = child;
        }
        Some(path)
    }
}

/// insert() where ints are compared.
fn plain_insert(host: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let heap = plain_heap(host, h)?;
    let w = heap.width;
    let Value::Int(own) = *args.get(w - 1)? else {
        return None;
    };
    let n = count(h);
    slots::array_mut(h, ELEMENTS, |a| {
        if a.ref_count() != 1 || a.len() != n * w || a.data().table_size() < (n + 1) * w {
            return None;
        }
        let mut path: SmallVec<[usize; 32]> = SmallVec::new();
        let list = a.make_mut().list_mut()?;
        let mut pos = n;
        while pos > 0 {
            let parent = (pos - 1) / 2;
            if !heap.below(heap.int_at(list, parent)?, own) {
                break;
            }
            path.push(parent);
            pos = parent;
        }
        for (i, v) in args.iter_mut().enumerate() {
            let v = std::mem::replace(v, Value::Null);
            a.insert(ArrayKey::Int((n * w + i) as i64), v);
        }
        let list = a.make_mut().list_mut()?;
        let mut pos = n;
        for parent in path {
            heap.swap(list, pos, parent);
            pos = parent;
        }
        Some(())
    })??;
    slots::set(h, COUNT, Value::Int(n as i64 + 1));
    Some(Value::Bool(true))
}

/// extract() where ints are compared, of a priority queue the data.
fn plain_extract(host: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let heap = plain_heap(host, h)?;
    let w = heap.width;
    if w == 2 && slots::int(h, EXTRACT) != Some(EXTR_DATA) {
        return None;
    }
    let n = count(h).checked_sub(1)?;
    let top = slots::array_mut(h, ELEMENTS, |a| {
        if a.ref_count() != 1 || a.len() != (n + 1) * w {
            return None;
        }
        let list = a.make_mut().list_mut()?;
        // (The priority goes, so it is an int too.)
        if w == 2 {
            heap.int_at(list, 0)?;
        }
        let path = heap.path_down(list, n)?;
        heap.swap(list, 0, n);
        let mut parent = 0;
        for child in path {
            heap.swap(list, parent, child);
            parent = child;
        }
        let mut last = None;
        for i in (n * w..(n + 1) * w).rev() {
            last = a.make_mut().remove_at(i);
        }
        last.map(|(_, v)| v)
    })??;
    slots::set(h, COUNT, Value::Int(n as i64));
    Some(top)
}

const HEAP: &str = "SplHeap";
const PRIORITY_QUEUE: &str = "SplPriorityQueue";

pub(super) static PLAIN: &[PlainMethod] = &[
    method(HEAP, "count", 0, plain_count),
    method(HEAP, "isEmpty", 0, plain_is_empty),
    method(HEAP, "valid", 0, plain_valid),
    method(HEAP, "insert", 1, plain_insert),
    method(HEAP, "extract", 0, plain_extract),
    method(PRIORITY_QUEUE, "count", 0, plain_count),
    method(PRIORITY_QUEUE, "isEmpty", 0, plain_is_empty),
    method(PRIORITY_QUEUE, "valid", 0, plain_valid),
    method(PRIORITY_QUEUE, "insert", 2, plain_insert),
    method(PRIORITY_QUEUE, "extract", 0, plain_extract),
];

pub(super) fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__spl_heap_insert", fn_insert, 2, Some(3)),
            ("__spl_heap_extract", fn_extract, 1, Some(1)),
            ("__spl_heap_top", fn_top, 1, Some(1)),
            ("__spl_heap_current", fn_current, 1, Some(1)),
            ("__spl_heap_next", fn_next, 1, Some(1)),
            ("__spl_heap_elements", fn_elements, 1, Some(1)),
        ],
    );
}
