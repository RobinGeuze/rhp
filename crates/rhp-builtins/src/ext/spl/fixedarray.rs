//! `SplFixedArray` (ext/spl/spl_fixedarray.c). The elements live in the
//! object's payload; `$a[$i]`, `isset`, `unset` and `foreach` reach them
//! through the class's dimension and iterator handlers, with no method
//! frames. The class itself is in prelude.php: its methods are
//! declarations that call the `__spl_fixedarray_*` helpers here. Its one
//! slot, `__size`, repeats the number of elements, so that `count()` and
//! `getSize()` need no helper call; [`FixedArray::replace`] and
//! [`resized`] keep it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{conv, gc, mem, ArrayKey, ObjectHandle, PhpArray, PhpStr, Value};
use rustc_hash::FxHashMap;

use super::plain::{method, PlainMethod};
use crate::zend::internal_iterator::{self, IteratorFuncs};
use crate::zend::object_handlers::{
    self, CloneObj, DimType, DimensionHandlers, FreeOrder, ObjectHandlers, PropPurpose,
};
use crate::zend::zpp::zval_type_name;
use crate::{Host, Thrown};

pub(super) static HANDLERS: ObjectHandlers = ObjectHandlers {
    get_properties_for: Some(get_properties_for),
    clone_obj: CloneObj::Custom(clone_obj),
    dimension: Some(&DIMENSION),
    get_iterator: Some(get_iterator),
    get_gc: Some(get_gc),
    free_order: FreeOrder::LastFirst,
    count_elements: Some(count_elements),
    ..ObjectHandlers::STD
};

static DIMENSION: DimensionHandlers = DimensionHandlers {
    read: read_dimension,
    write: write_dimension,
    has: has_dimension,
    unset: unset_dimension,
};

/// The size of a zval, which php allocates per element.
const ZVAL_SIZE: usize = 16;

/// Which of its ArrayAccess methods the object's class overrides
/// (`HAS_FIXEDARRAY_ARRAYACCESS_OVERRIDE`, asked once per class).
const OVERRIDES_GET: u8 = 1;
const OVERRIDES_SET: u8 = 2;
const OVERRIDES_EXISTS: u8 = 4;
const OVERRIDES_UNSET: u8 = 8;
/// php's `fptr_count`.
const OVERRIDES_COUNT: u8 = 16;

/// `spl_fixedarray_object`.
struct FixedArray {
    elements: RefCell<Vec<Value>>,
    /// The size asked for by a resize within the running resize; -1 when
    /// none is running.
    cached_resize: Cell<i64>,
    overrides: u8,
    /// The last write fetch gave an object (see [`write_dimension`]).
    fetched_object: Cell<bool>,
}

impl FixedArray {
    fn size(&self) -> i64 {
        self.elements.borrow().len() as i64
    }

    /// Never sized, and not in the middle of a clear, whose destructors
    /// see an empty array too (`spl_fixedarray_resize_in_progress`).
    fn uninitialized(&self) -> bool {
        self.cached_resize.get() < 0 && self.elements.borrow().is_empty()
    }

    /// Give `h`, whose state this is, the elements `v`; returns the old
    /// ones.
    fn replace(&self, h: &ObjectHandle, v: Vec<Value>) -> Vec<Value> {
        let old = self.elements.replace(v);
        resized(h, self);
        old
    }

    /// `spl_fixedarray_init`: `size` nulls in an empty array. Over the
    /// memory limit it stays empty and the engine raises the fatal error
    /// (php's RETURN_OOM).
    fn init(&self, h: &ObjectHandle, size: usize) {
        if let Some(v) = nulls(size) {
            self.replace(h, v);
        }
    }
}

impl Drop for FixedArray {
    /// `spl_fixedarray_dtor`: from the last element to the first
    /// ([`ObjectHandlers::free_order`]).
    fn drop(&mut self) {
        let elements = self.elements.get_mut();
        while let Some(v) = elements.pop() {
            gc::possible_root(&v);
        }
    }
}

/// Repeat the size in the class's `__size` slot.
fn resized(h: &ObjectHandle, st: &FixedArray) {
    let key = PhpStr::from("\0SplFixedArray\0__size");
    let old = h
        .borrow_mut()
        .props_mut()
        .insert(key, Value::Int(st.size()));
    drop(old);
}

/// An empty vector with room for exactly `size` elements, or `None` over
/// the memory limit (safe_femalloc).
fn allocate(size: usize) -> Option<Vec<Value>> {
    let mut v = Vec::new();
    (size == 0 || mem::reserve_safe(size, ZVAL_SIZE, 0) && v.try_reserve_exact(size).is_ok())
        .then_some(v)
}

fn nulls(size: usize) -> Option<Vec<Value>> {
    let mut v = allocate(size)?;
    v.resize(size, Value::Null);
    Some(v)
}

/// The overrides of each subclass met so far, by class id.
type ClassOverrides = FxHashMap<u32, u8>;

/// The methods of `h`'s class that no longer belong to SplFixedArray.
#[cold]
fn overrides_of(host: &mut dyn Host, h: &ObjectHandle) -> Result<u8, Thrown> {
    const KEY: &str = "spl_fixedarray_overrides";
    fn memo(host: &mut dyn Host) -> Option<&mut ClassOverrides> {
        host.module_state(KEY, || Box::<ClassOverrides>::default())?
            .downcast_mut()
    }
    let class = h.borrow().class;
    if let Some(&o) = memo(host).and_then(|m| m.get(&class)) {
        return Ok(o);
    }
    let mut overrides = 0;
    for (name, flag) in [
        ("offsetget", OVERRIDES_GET),
        ("offsetset", OVERRIDES_SET),
        ("offsetexists", OVERRIDES_EXISTS),
        ("offsetunset", OVERRIDES_UNSET),
        ("count", OVERRIDES_COUNT),
    ] {
        let info = host.reflect_op(b"fn", &[method_of(h, name)])?;
        let scope = match &info {
            Value::Array(a) => a.get(&ArrayKey::from_bytes(b"class")).map(deref),
            _ => None,
        };
        if !matches!(scope, Some(Value::Str(s)) if s.as_bytes() == b"SplFixedArray") {
            overrides |= flag;
        }
    }
    if let Some(m) = memo(host) {
        m.insert(class, overrides);
    }
    Ok(overrides)
}

/// `h`'s native state, made on first use (spl_fixedarray_object_new_ex).
#[inline]
fn state(host: &mut dyn Host, h: &ObjectHandle) -> Result<Rc<FixedArray>, Thrown> {
    if let Some(st) = object_handlers::payload_of::<FixedArray>(h) {
        return Ok(st);
    }
    new_state(host, h)
}

#[cold]
fn new_state(host: &mut dyn Host, h: &ObjectHandle) -> Result<Rc<FixedArray>, Thrown> {
    let st = Rc::new(FixedArray {
        elements: RefCell::default(),
        cached_resize: Cell::new(-1),
        overrides: overrides_of(host, h)?,
        fetched_object: Cell::new(false),
    });
    object_handlers::set_payload(h, st.clone());
    Ok(st)
}

/// `[$h, $name]`.
fn method_of(h: &ObjectHandle, name: &str) -> Value {
    let mut m = PhpArray::with_capacity(2);
    m.push(Value::Object(h.clone()));
    m.push(Value::str(name));
    Value::Array(m)
}

/// zend_call_known_instance_method: a user class's own method.
fn call_override(
    host: &mut dyn Host,
    h: &ObjectHandle,
    name: &str,
    args: &[Value],
) -> Result<Value, Thrown> {
    host.call_method(h, name.as_bytes(), args.to_vec())
}

// --- elements ----------------------------------------------------------------

/// `spl_offset_convert_to_ulong`: a negative index becomes one past any
/// array's end.
#[inline]
fn offset_index(host: &mut dyn Host, offset: &Value) -> Result<usize, Thrown> {
    match offset {
        Value::Int(i) => Ok(*i as usize),
        _ => offset_index_slow(host, offset),
    }
}

fn offset_index_slow(host: &mut dyn Host, offset: &Value) -> Result<usize, Thrown> {
    let offset = deref(offset);
    match &offset {
        Value::Int(i) => return Ok(*i as usize),
        Value::Str(s) => {
            if let ArrayKey::Int(i) = ArrayKey::from_bytes(s.as_bytes()) {
                return Ok(i as usize);
            }
        }
        Value::Float(d) => return Ok(crate::zend::operators::dval_to_lval_safe(host, *d)? as usize),
        Value::Bool(b) => return Ok(*b as usize),
        Value::Resource(r) => {
            // zend_use_resource_as_offset
            let id = r.id;
            host.emit_diagnostic(
                crate::E_WARNING,
                &rhp_values::text::bytes(&format!(
                    "Resource ID#{id} used as offset, casting to integer ({id})"
                )),
            )?;
            return Ok(id as usize);
        }
        _ => {}
    }
    Err(Thrown::type_error(format!(
        "Cannot access offset of type {} on SplFixedArray",
        zval_type_name(host, &offset)
    )))
}

#[cold]
fn out_of_range() -> Thrown {
    Thrown::error("OutOfBoundsException", "Index invalid or out of range")
}

#[cold]
fn no_append() -> Thrown {
    Thrown::error("Error", "[] operator not supported for SplFixedArray")
}

/// `spl_fixedarray_object_read_dimension_helper`: the element as stored.
#[inline]
fn read(host: &mut dyn Host, st: &FixedArray, offset: Option<&Value>) -> Result<Value, Thrown> {
    let i = offset_index(host, offset.ok_or_else(no_append)?)?;
    let v = st.elements.borrow().get(i).cloned();
    v.ok_or_else(out_of_range)
}

/// `zend_safe_assign_to_variable_noref`: the old value goes once the new
/// one is in place.
fn assign(st: &FixedArray, i: usize, value: Value) -> Result<(), Thrown> {
    let old = match st.elements.borrow_mut().get_mut(i) {
        Some(e) => std::mem::replace(e, value),
        None => return Err(out_of_range()),
    };
    gc::possible_root(&old);
    drop(old);
    Ok(())
}

/// `spl_fixedarray_object_has_dimension_helper`.
fn has(
    host: &mut dyn Host,
    st: &FixedArray,
    offset: &Value,
    check_empty: bool,
) -> Result<bool, Thrown> {
    let i = offset_index(host, offset)?;
    if check_empty {
        let v = st.elements.borrow().get(i).map(deref);
        return match v {
            Some(v) => object_handlers::is_true(host, &v),
            None => Ok(false),
        };
    }
    let set = !matches!(st.elements.borrow().get(i), None | Some(Value::Null));
    Ok(set)
}

// --- dimension handlers ------------------------------------------------------

/// `spl_fixedarray_object_read_dimension`. A write fetch gets a copy of
/// the element, not its slot: php then raises "Indirect modification of
/// overloaded element".
fn read_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    ty: DimType,
) -> Result<Option<Value>, Thrown> {
    let st = state(host, h)?;
    if ty == DimType::Is && !has_of(host, h, &st, offset.unwrap_or(&Value::Null), false)? {
        return Ok(None);
    }
    let v = if st.overrides & OVERRIDES_GET != 0 {
        let key = offset.map_or(Value::Null, deref);
        call_override(host, h, "offsetget", &[key])?
    } else {
        read(host, &st, offset)?
    };
    if matches!(ty, DimType::R | DimType::Is) {
        return Ok(Some(match v {
            Value::Ref(_) => deref(&v),
            v => v,
        }));
    }
    st.fetched_object
        .set(matches!(v, Value::Object(_) | Value::Closure(_)));
    Ok(Some(v))
}

/// `spl_fixedarray_object_write_dimension`. A `Value::Ref` is `$a[$i] =&
/// $v`, which the engine asks for right after the write fetch: php has no
/// slot to bind.
fn write_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    value: Value,
) -> Result<(), Thrown> {
    let st = state(host, h)?;
    if matches!(value, Value::Ref(_)) {
        if !st.fetched_object.get() {
            let name = host
                .object_class_name(&Value::Object(h.clone()))
                .unwrap_or_default();
            let msg = [
                b"Indirect modification of overloaded element of ".as_slice(),
                &name,
                b" has no effect",
            ]
            .concat();
            host.emit_diagnostic(crate::E_NOTICE, &msg)?;
        }
        return Err(Thrown::error(
            "Error",
            "Cannot assign by reference to an array dimension of an object",
        ));
    }
    if st.overrides & OVERRIDES_SET != 0 {
        let key = offset.map_or(Value::Null, deref);
        call_override(host, h, "offsetset", &[key, value])?;
        return Ok(());
    }
    let i = offset_index(host, offset.ok_or_else(no_append)?)?;
    assign(&st, i, value)
}

fn has_of(
    host: &mut dyn Host,
    h: &ObjectHandle,
    st: &FixedArray,
    offset: &Value,
    check_empty: bool,
) -> Result<bool, Thrown> {
    if st.overrides & OVERRIDES_EXISTS != 0 {
        let r = call_override(host, h, "offsetexists", &[deref(offset)])?;
        return object_handlers::is_true(host, &r);
    }
    has(host, st, offset, check_empty)
}

/// `spl_fixedarray_object_has_dimension`: an overridden `offsetExists()`
/// answers `empty()` alone.
fn has_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: &Value,
    check_empty: bool,
) -> Result<bool, Thrown> {
    let st = state(host, h)?;
    has_of(host, h, &st, offset, check_empty)
}

/// `spl_fixedarray_object_unset_dimension`.
fn unset_dimension(host: &mut dyn Host, h: &ObjectHandle, offset: &Value) -> Result<(), Thrown> {
    let st = state(host, h)?;
    if st.overrides & OVERRIDES_UNSET != 0 {
        call_override(host, h, "offsetunset", &[deref(offset)])?;
        return Ok(());
    }
    let i = offset_index(host, offset)?;
    assign(&st, i, Value::Null)
}

// --- size --------------------------------------------------------------------

/// Whether dropping `v` frees it and that can release an object with a
/// destructor: `v` itself, or something it holds.
fn releases(v: &Value) -> bool {
    let holds = |v: &Value| {
        matches!(
            v,
            Value::Object(_) | Value::Array(_) | Value::Closure(_) | Value::Ref(_)
        )
    };
    match v {
        Value::Object(o) => Rc::strong_count(o) == 1 + gc::extra_refs(o.borrow().id),
        Value::Array(a) => a.ref_count() == 1 && a.values().any(holds),
        Value::Closure(c) => Rc::strong_count(c) == 1,
        Value::Ref(r) => Rc::strong_count(r) == 1 && holds(&r.borrow()),
        _ => false,
    }
}

/// Destroy `dropped`, which the array no longer holds, in order. What each
/// one releases is destructed before the next one goes.
fn destroy(host: &mut dyn Host, dropped: impl Iterator<Item = Value>) -> Result<(), Thrown> {
    let mut pending: Option<Thrown> = None;
    let mut run = |host: &mut dyn Host| -> Result<(), Thrown> {
        match host.run_released_destructors() {
            Err(e) if !e.is_catchable() => return Err(e),
            Err(e) => {
                pending = Some(match pending.take() {
                    Some(prev) => host.chain_thrown(e, prev),
                    None => e,
                })
            }
            Ok(()) => {}
        }
        Ok(())
    };
    for v in dropped {
        gc::possible_root(&v);
        let releases = releases(&v);
        drop(v);
        if releases {
            run(host)?;
        }
    }
    pending.map_or(Ok(()), Err)
}

/// `spl_fixedarray_resize`. A resize asked for by a destructor this one
/// runs is remembered and done afterwards.
fn resize(
    host: &mut dyn Host,
    h: &ObjectHandle,
    st: &FixedArray,
    mut size: i64,
) -> Result<(), Thrown> {
    if size == st.size() {
        return Ok(());
    }
    if st.cached_resize.get() >= 0 {
        st.cached_resize.set(size);
        return Ok(());
    }
    let mut pending: Option<Thrown> = None;
    loop {
        let old = st.size();
        if size == old {
            break;
        }
        if old == 0 {
            st.init(h, size as usize);
            break;
        }
        st.cached_resize.set(size);
        let new = size as usize;
        if size > old {
            let more = new - old as usize;
            let mut e = st.elements.borrow_mut();
            let fits = match new.checked_mul(ZVAL_SIZE) {
                Some(bytes) => mem::reserve_realloc(old as usize * ZVAL_SIZE, bytes),
                None => mem::reserve_safe(new, ZVAL_SIZE, 0),
            };
            if !fits || e.try_reserve_exact(more).is_err() {
                st.cached_resize.set(-1);
                break;
            }
            e.resize(new, Value::Null);
            drop(e);
            resized(h, st);
        } else {
            let r = if new == 0 {
                let all = st.replace(h, Vec::new());
                destroy(host, all.into_iter().rev())
            } else {
                let cut = st.elements.borrow_mut().split_off(new);
                resized(h, st);
                let r = destroy(host, cut.into_iter());
                st.elements.borrow_mut().shrink_to_fit();
                r
            };
            match r {
                Ok(()) => {}
                Err(e) if !e.is_catchable() => {
                    st.cached_resize.set(-1);
                    return Err(e);
                }
                Err(e) => {
                    pending = Some(match pending.take() {
                        Some(prev) => host.chain_thrown(e, prev),
                        None => e,
                    })
                }
            }
        }
        let wanted = st.cached_resize.replace(-1);
        if wanted == size {
            break;
        }
        size = wanted;
    }
    pending.map_or(Ok(()), Err)
}

// --- object handlers ---------------------------------------------------------

/// `spl_fixedarray_object_clone`: the elements, references included.
fn clone_obj(host: &mut dyn Host, src: &ObjectHandle, dst: &ObjectHandle) -> Result<(), Thrown> {
    let (from, to) = (state(host, src)?, state(host, dst)?);
    let from = from.elements.borrow();
    if let Some(mut v) = allocate(from.len()) {
        v.extend(from.iter().cloned());
        to.replace(dst, v);
    }
    Ok(())
}

/// `spl_fixedarray_object_count_elements`.
fn count_elements(host: &mut dyn Host, h: &ObjectHandle) -> Result<i64, Thrown> {
    let st = state(host, h)?;
    if st.overrides & OVERRIDES_COUNT == 0 {
        return Ok(st.size());
    }
    let n = call_override(host, h, "count", &[])?;
    crate::zend::operators::zval_get_long(host, &n)
}

/// `spl_fixedarray_object_get_gc`.
fn get_gc(h: &ObjectHandle, out: &mut Vec<Value>) {
    if let Some(st) = object_handlers::payload_of::<FixedArray>(h) {
        if let Ok(e) = st.elements.try_borrow() {
            out.extend(e.iter().cloned());
        }
    }
}

/// `spl_fixedarray_object_get_properties_for`: the elements (not for
/// get_object_vars()), then the properties.
fn get_properties_for(
    host: &mut dyn Host,
    h: &ObjectHandle,
    purpose: PropPurpose,
) -> Result<Option<PhpArray>, Thrown> {
    if purpose == PropPurpose::Serialize {
        return Ok(None);
    }
    let st = state(host, h)?;
    let props = host.object_props_dup(h);
    if props.is_empty() && st.elements.borrow().is_empty() {
        return Ok(None);
    }
    let mut a = if purpose == PropPurpose::GetObjectVars {
        PhpArray::new()
    } else {
        to_array(&st)
    };
    for (k, v) in props.iter() {
        a.insert(k, v.clone());
    }
    Ok(Some(a))
}

fn to_array(st: &FixedArray) -> PhpArray {
    let e = st.elements.borrow();
    let mut a = PhpArray::with_capacity(e.len());
    let table = a.make_mut();
    for v in e.iter() {
        table.try_push(v.clone());
    }
    a
}

// --- iterator ----------------------------------------------------------------

/// `spl_fixedarray_it`: a position in the live array, so writes and
/// resizes during the loop are seen. It reads the elements themselves,
/// whatever `offsetGet()` the class has.
struct FixedArrayIter {
    /// Keeps the array alive.
    array: ObjectHandle,
    st: Rc<FixedArray>,
    current: Cell<i64>,
}

impl IteratorFuncs for FixedArrayIter {
    fn object(&self) -> Option<&ObjectHandle> {
        Some(&self.array)
    }

    fn valid(&self, _: &mut dyn Host) -> Result<bool, Thrown> {
        Ok((self.current.get() as usize) < self.st.elements.borrow().len())
    }

    fn current(&self, host: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        read(host, &self.st, Some(&Value::Int(self.current.get()))).map(Some)
    }

    fn key(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(Some(Value::Int(self.current.get())))
    }

    fn move_forward(&self, _: &mut dyn Host) -> Result<(), Thrown> {
        self.current.set(self.current.get() + 1);
        Ok(())
    }

    fn rewind(&self, _: &mut dyn Host) -> Result<(), Thrown> {
        self.current.set(0);
        Ok(())
    }

    fn fetch_plain(&self, fetched: bool) -> Option<Option<(ArrayKey, Value)>> {
        if fetched {
            self.current.set(self.current.get() + 1);
        }
        let at = self.current.get();
        let v = self.st.elements.borrow().get(at as usize).cloned();
        Some(v.map(|v| (ArrayKey::Int(at), v)))
    }
}

/// `spl_fixedarray_get_iterator`.
fn get_iterator(
    host: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    if by_ref {
        return Err(Thrown::error(
            "Error",
            "An iterator cannot be used with foreach by reference",
        ));
    }
    let st = state(host, h)?;
    internal_iterator::create(
        host,
        Box::new(FixedArrayIter {
            array: h.clone(),
            st,
            current: Cell::new(0),
        }),
    )
}

// --- methods -----------------------------------------------------------------

/// The `$this` a prelude method passes.
fn this(host: &mut dyn Host, args: &[Value]) -> Result<(ObjectHandle, Rc<FixedArray>), Thrown> {
    let Some(h) = args.first().and_then(object_handlers::object_of) else {
        return Err(Thrown::type_error("SplFixedArray expected"));
    };
    let st = state(host, &h)?;
    Ok((h, st))
}

/// A `$size` argument, checked as `SplFixedArray::$method()` does.
fn size_arg(v: &Value, method: &str) -> Result<i64, Thrown> {
    let size = conv::to_int(&deref(v));
    if size < 0 {
        return Err(Thrown::error(
            "ValueError",
            format!(
                "SplFixedArray::{method}(): Argument #1 ($size) must be greater than or equal to 0"
            ),
        ));
    }
    Ok(size)
}

/// `SplFixedArray::__construct()`: ignored when the array has elements.
fn fn_construct(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let size = size_arg(&args[1], "__construct")?;
    let (h, st) = this(host, args)?;
    if st.uninitialized() {
        st.init(&h, size as usize);
    }
    Ok(Value::Null)
}

fn fn_set_size(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let size = size_arg(&args[1], "setSize")?;
    let (h, st) = this(host, args)?;
    resize(host, &h, &st, size)?;
    Ok(Value::Null)
}

fn fn_get(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (_, st) = this(host, args)?;
    Ok(deref(&read(host, &st, Some(&args[1]))?))
}

fn fn_set(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (_, st) = this(host, args)?;
    let i = offset_index(host, &args[1])?;
    assign(&st, i, deref(&args[2]))?;
    Ok(Value::Null)
}

fn fn_exists(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (_, st) = this(host, args)?;
    Ok(Value::Bool(has(host, &st, &args[1], false)?))
}

fn fn_unset(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (_, st) = this(host, args)?;
    let i = offset_index(host, &args[1])?;
    assign(&st, i, Value::Null)?;
    Ok(Value::Null)
}

fn fn_to_array(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Array(to_array(&this(host, args)?.1)))
}

/// `SplFixedArray::fromArray()`.
fn fn_from_array(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Value::Array(data) = deref(&args[0]) else {
        return Ok(Value::Null);
    };
    let invalid = |msg: &str| Thrown::error("InvalidArgumentException", msg);
    let elements = if data.is_empty() {
        Some(Vec::new())
    } else if conv::to_bool(&deref(&args[1])) {
        let mut max = 0;
        for k in data.keys() {
            match k {
                ArrayKey::Int(i) if i >= 0 => max = max.max(i),
                _ => {
                    return Err(invalid("array must contain only positive integer keys"));
                }
            }
        }
        let size = max
            .checked_add(1)
            .ok_or_else(|| invalid("integer overflow detected"))?;
        nulls(size as usize).map(|mut e| {
            for (k, v) in data.iter() {
                if let ArrayKey::Int(i) = k {
                    e[i as usize] = deref(v);
                }
            }
            e
        })
    } else {
        allocate(data.len()).map(|mut e| {
            e.extend(data.values().map(deref));
            e
        })
    };
    let Some(elements) = elements else {
        return Ok(Value::Null); // RETURN_OOM
    };
    let Some(v @ Value::Object(_)) = host.instantiate(b"SplFixedArray", Vec::new()) else {
        return Ok(Value::Null);
    };
    let (h, st) = this(host, std::slice::from_ref(&v))?;
    st.replace(&h, elements);
    Ok(v)
}

/// `SplFixedArray::getIterator()` (zend_create_internal_iterator_zval).
fn fn_iterator(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, _) = this(host, args)?;
    Ok(Value::Object(get_iterator(host, &h, false)?))
}

/// `__wakeup()`: the properties `$props` an old serialization left become
/// the elements. 1 when they did; the method then removes them.
fn fn_wakeup(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let Value::Array(props) = deref(&args[1]) else {
        return Ok(Value::Null);
    };
    if !st.uninitialized() {
        return Ok(Value::Null);
    }
    let Some(mut e) = allocate(props.len()) else {
        return Ok(Value::Null);
    };
    e.extend(props.values().cloned());
    st.replace(&h, e);
    Ok(Value::Int(1))
}

/// `__serialize()`: the elements, then the members by mangled name.
fn fn_serialize(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let mut a = to_array(&st);
    for (k, v) in host.object_props_dup(&h).iter() {
        if matches!(k, ArrayKey::Str(_)) {
            a.insert(k, v.clone());
        }
    }
    Ok(Value::Array(a))
}

/// `__unserialize()`: the elements of `$data`; returns the members left
/// for `object_properties_load`.
fn fn_unserialize(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let mut members = PhpArray::new();
    let Value::Array(data) = deref(&args[1]) else {
        return Ok(Value::Array(members));
    };
    if st.uninitialized() {
        let Some(mut e) = allocate(data.len()) else {
            return Ok(Value::Array(members));
        };
        for (k, v) in data.iter() {
            match k {
                ArrayKey::Int(_) => e.push(deref(v)),
                k => {
                    members.insert(k, v.clone());
                }
            }
        }
        e.shrink_to_fit();
        st.replace(&h, e);
    }
    Ok(Value::Array(members))
}

// --- without a frame (see `plain`) ---------------------------------------------

type Args<'a> = &'a mut [Value];

fn plain_size(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<FixedArray>(h)?;
    (st.cached_resize.get() < 0).then(|| Value::Int(st.size()))
}

fn plain_get(_: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<FixedArray>(h)?;
    let Value::Int(i) = args[0] else {
        return None;
    };
    let elements = st.elements.try_borrow().ok()?;
    elements.get(usize::try_from(i).ok()?).map(deref)
}

fn plain_set(_: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<FixedArray>(h)?;
    let Value::Int(i) = args[0] else {
        return None;
    };
    let mut elements = st.elements.try_borrow_mut().ok()?;
    match elements.get_mut(usize::try_from(i).ok()?)? {
        Value::Array(_) | Value::Object(_) | Value::Closure(_) => None,
        Value::Ref(_) | Value::Resource(_) => None,
        e => {
            *e = std::mem::replace(&mut args[1], Value::Null);
            Some(Value::Null)
        }
    }
}

const FIXED: &str = "SplFixedArray";

pub(super) static PLAIN: &[PlainMethod] = &[
    method(FIXED, "count", 0, plain_size),
    method(FIXED, "getSize", 0, plain_size),
    method(FIXED, "offsetGet", 1, plain_get),
    method(FIXED, "offsetSet", 2, plain_set),
];

pub(super) fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__spl_fixedarray_construct", fn_construct, 2, Some(2)),
            ("__spl_fixedarray_set_size", fn_set_size, 2, Some(2)),
            ("__spl_fixedarray_get", fn_get, 2, Some(2)),
            ("__spl_fixedarray_set", fn_set, 3, Some(3)),
            ("__spl_fixedarray_exists", fn_exists, 2, Some(2)),
            ("__spl_fixedarray_unset", fn_unset, 2, Some(2)),
            ("__spl_fixedarray_to_array", fn_to_array, 1, Some(1)),
            ("__spl_fixedarray_from_array", fn_from_array, 2, Some(2)),
            ("__spl_fixedarray_iterator", fn_iterator, 1, Some(1)),
            ("__spl_fixedarray_wakeup", fn_wakeup, 2, Some(2)),
            ("__spl_fixedarray_serialize", fn_serialize, 1, Some(1)),
            ("__spl_fixedarray_unserialize", fn_unserialize, 2, Some(2)),
        ],
    );
}
