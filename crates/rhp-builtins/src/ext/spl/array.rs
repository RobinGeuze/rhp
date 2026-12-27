//! `ArrayObject`, `ArrayIterator` and `RecursiveArrayIterator`
//! (ext/spl/spl_array.c). The storage, the flags and the position live in
//! the object's payload; dimensions, properties under `ARRAY_AS_PROPS` and
//! `foreach` reach them through the class's handlers. The classes are in
//! prelude.php: their methods are declarations that call the
//! `__spl_array_*` helpers here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use rhp_values::ops::{copy_elem, deref};
use rhp_values::{conv, gc, ArrayKey, ObjectHandle, PhpArray, PhpRef, PhpStr, Value};
use rustc_hash::FxHashMap;

use super::plain::{method, PlainMethod};
use crate::zend::internal_iterator::{self, IteratorFuncs};
use crate::zend::object_handlers::{
    self, CloneObj, DimType, DimensionHandlers, ObjectHandlers, PropPurpose,
};
use crate::zend::zpp::{zval_type_name, zval_value_name};
use crate::{Host, Thrown};

pub(super) static HANDLERS: ObjectHandlers = ObjectHandlers {
    get_properties_for: Some(get_properties_for),
    clone_obj: CloneObj::Custom(clone_obj),
    compare: Some(compare_objects),
    dimension: Some(&DIMENSION),
    props_as_dims: Some(array_as_props),
    get_iterator: Some(get_iterator),
    get_gc: Some(get_gc),
    count_elements: Some(count_elements),
    ..ObjectHandlers::STD
};

static DIMENSION: DimensionHandlers = DimensionHandlers {
    read: read_dimension,
    write: write_dimension,
    has: has_dimension,
    unset: unset_dimension,
};

const STD_PROP_LIST: i64 = 1;
const ARRAY_AS_PROPS: i64 = 2;
const CHILD_ARRAYS_ONLY: i64 = 4;
/// The object is its own storage.
const IS_SELF: i64 = 0x0100_0000;
/// The storage is another ArrayObject's or ArrayIterator's.
const USE_OTHER: i64 = 0x0200_0000;
const INT_MASK: i64 = 0xFFFF_0000;
const CLONE_MASK: i64 = 0x0100_FFFF;

/// php's `fptr_offset_get` and its siblings: the methods a subclass has of
/// its own.
const OVERRIDES_GET: u8 = 1;
const OVERRIDES_SET: u8 = 2;
const OVERRIDES_EXISTS: u8 = 4;
const OVERRIDES_UNSET: u8 = 8;
const OVERRIDES_COUNT: u8 = 16;

/// `spl_array_object`.
struct SplArray {
    /// The array or object given; undefined for an object that is its own
    /// storage.
    array: RefCell<Value>,
    /// The Closure given; `array` is then its property table.
    closure: RefCell<Option<Value>>,
    flags: Cell<i64>,
    /// `nApplyCount`: the sorts running on this storage.
    sorting: Cell<u32>,
    /// `ht_iter`: the HashTable iterator, 0 before its first use.
    iter: Cell<u32>,
    /// Its position when it was last moved, for a table that replaced the
    /// one it was registered on.
    pos: Cell<usize>,
    /// `ce_get_iterator`; `None` is ArrayIterator.
    iter_class: RefCell<Option<Vec<u8>>>,
    overrides: u8,
}

impl SplArray {
    fn new(overrides: u8) -> Self {
        SplArray {
            array: RefCell::new(Value::Array(PhpArray::new())),
            closure: RefCell::new(None),
            flags: Cell::new(0),
            sorting: Cell::new(0),
            iter: Cell::new(0),
            pos: Cell::new(0),
            iter_class: RefCell::new(None),
            overrides,
        }
    }

    fn has(&self, flag: i64) -> bool {
        self.flags.get() & flag != 0
    }

    /// Replace the storage; the old value goes last.
    fn set_storage(&self, v: Value) {
        let (v, closure) = match v {
            Value::Closure(_) => (Value::Array(PhpArray::new()), Some(v)),
            v => (v, None),
        };
        let old_closure = self.closure.replace(closure);
        let old = self.array.replace(v);
        gc::possible_root(&old);
        drop(old_closure);
    }

    /// The value given as the storage.
    fn given(&self) -> Value {
        let closure = self.closure.borrow().clone();
        closure.unwrap_or_else(|| self.array.borrow().clone())
    }

    fn check_sorting(&self) -> Result<(), Thrown> {
        if self.sorting.get() > 0 {
            return Err(Thrown::error(
                "Error",
                "Modification of ArrayObject during sorting is prohibited",
            ));
        }
        Ok(())
    }

    /// `zend_hash_iterator_del`: the next use starts a new iterator.
    fn drop_iter(&self) {
        let id = self.iter.replace(0);
        if id == 0 {
            return;
        }
        let Ok(v) = self.array.try_borrow().map(|v| v.clone()) else {
            return;
        };
        release_iter(self, v, id, 0);
    }
}

/// Take iterator `id` off the table `st` reaches through its storage `v`.
fn release_iter(st: &SplArray, v: Value, id: u32, depth: u32) {
    match v {
        Value::Array(a) => {
            // (The clone above is one holder.)
            if a.ref_count() == 2 && a.iter_pos(id).is_some() {
                drop(a);
                if let Ok(mut b) = st.array.try_borrow_mut() {
                    if let Value::Array(a) = &mut *b {
                        a.make_mut().iter_del(id);
                    }
                }
            }
        }
        Value::Object(o) if st.has(USE_OTHER) => {
            let other = o.try_borrow().ok().and_then(|b| b.payload::<SplArray>());
            if let Some(other) = other.filter(|_| depth < 1000) {
                let v = other.array.try_borrow().map(|v| v.clone());
                if let Ok(v) = v {
                    release_iter(&other, v, id, depth + 1);
                }
            }
        }
        Value::Object(o) => {
            if let Ok(mut b) = o.try_borrow_mut() {
                b.prop_iter_del(id);
            }
        }
        _ => {}
    }
}

impl Drop for SplArray {
    /// `spl_array_object_free_storage`.
    fn drop(&mut self) {
        self.drop_iter();
        gc::possible_root(self.array.get_mut());
    }
}

/// The overrides of each subclass met so far, by class id.
type ClassOverrides = FxHashMap<u32, u8>;

/// The methods of `h`'s class that are not those of the SPL class it is or
/// extends. (As in php, that is every ArrayIterator method for a subclass of
/// RecursiveArrayIterator.)
#[cold]
fn overrides_of(host: &mut dyn Host, h: &ObjectHandle) -> Result<u8, Thrown> {
    const KEY: &str = "spl_array_overrides";
    fn memo(host: &mut dyn Host) -> Option<&mut ClassOverrides> {
        host.module_state(KEY, || Box::<ClassOverrides>::default())?
            .downcast_mut()
    }
    let class = h.borrow().class;
    if let Some(&o) = memo(host).and_then(|m| m.get(&class)) {
        return Ok(o);
    }
    let name = host.class_name(class).unwrap_or_default();
    let parent: &[u8] = if host.reflect_is_a(&name, b"RecursiveArrayIterator") {
        b"RecursiveArrayIterator"
    } else if host.reflect_is_a(&name, b"ArrayIterator") {
        b"ArrayIterator"
    } else {
        b"ArrayObject"
    };
    let mut overrides = 0;
    if name != parent {
        for (method, flag) in [
            ("offsetget", OVERRIDES_GET),
            ("offsetset", OVERRIDES_SET),
            ("offsetexists", OVERRIDES_EXISTS),
            ("offsetunset", OVERRIDES_UNSET),
            ("count", OVERRIDES_COUNT),
        ] {
            let mut m = PhpArray::with_capacity(2);
            m.push(Value::Object(h.clone()));
            m.push(Value::str(method));
            let info = host.reflect_op(b"fn", &[Value::Array(m)])?;
            let scope = match &info {
                Value::Array(a) => a.get(&ArrayKey::from_bytes(b"class")).map(deref),
                _ => None,
            };
            if !matches!(scope, Some(Value::Str(s)) if s.as_bytes() == parent) {
                overrides |= flag;
            }
        }
    }
    if let Some(m) = memo(host) {
        m.insert(class, overrides);
    }
    Ok(overrides)
}

/// `h`'s native state, made on first use (spl_array_object_new).
#[inline]
fn state(host: &mut dyn Host, h: &ObjectHandle) -> Result<Rc<SplArray>, Thrown> {
    if let Some(st) = object_handlers::payload_of::<SplArray>(h) {
        return Ok(st);
    }
    new_state(host, h)
}

#[cold]
fn new_state(host: &mut dyn Host, h: &ObjectHandle) -> Result<Rc<SplArray>, Thrown> {
    let st = Rc::new(SplArray::new(overrides_of(host, h)?));
    object_handlers::set_payload(h, st.clone());
    Ok(st)
}

fn class_of(host: &dyn Host, h: &ObjectHandle) -> Vec<u8> {
    host.object_class_name(&Value::Object(h.clone()))
        .unwrap_or_default()
}

/// ArrayIterator for it and its subclasses, else ArrayObject.
fn base_class(host: &dyn Host, h: &ObjectHandle) -> &'static str {
    let name = class_of(host, h);
    if host.reflect_is_a(&name, b"ArrayIterator") {
        "ArrayIterator"
    } else {
        "ArrayObject"
    }
}

// --- the table ---------------------------------------------------------------

/// What `spl_array_get_hash_table` finds: the array of the object that owns
/// it, or an object's property table.
enum Table {
    Array(Rc<SplArray>),
    Object(ObjectHandle),
}

/// `spl_array_get_hash_table_ptr`.
fn table(host: &mut dyn Host, h: &ObjectHandle, st: &Rc<SplArray>) -> Result<Table, Thrown> {
    let (mut h, mut st) = (h.clone(), st.clone());
    let mut depth = 0;
    loop {
        if st.has(IS_SELF) {
            return Ok(Table::Object(h));
        }
        let inner = match &*st.array.borrow() {
            Value::Object(o) => Some(o.clone()),
            _ => None,
        };
        let Some(inner) = inner else {
            return Ok(Table::Array(st));
        };
        if !st.has(USE_OTHER) {
            return Ok(Table::Object(host.lazy_props_object(&inner)?));
        }
        depth += 1;
        if depth > 100_000 {
            // (php overflows the stack.)
            return Err(Thrown::error("Error", "ArrayObject is its own storage"));
        }
        st = state(host, &inner)?;
        h = inner;
    }
}

/// The name php's property table has for storage key `key` of `o`, unless
/// the slot is the engine's.
fn table_name(host: &dyn Host, o: &ObjectHandle, key: &PhpStr) -> Option<PhpStr> {
    let class = o.borrow().class;
    (!host.is_internal_slot(class, key)).then(|| host.mangled_prop_name(class, key))
}

/// The storage key of `o`'s property that php's table names `name`.
fn storage_key(host: &dyn Host, o: &ObjectHandle, name: &PhpStr) -> Option<PhpStr> {
    let bare = match name.as_bytes().strip_prefix(b"\0*\0") {
        Some(b) => PhpStr::from_bytes(b.to_vec()),
        None => name.clone(),
    };
    (table_name(host, o, &bare).as_ref() == Some(name)).then_some(bare)
}

fn is_hidden(name: &PhpStr) -> bool {
    name.as_bytes().first() == Some(&0)
}

/// The first position from `pos` on that a loop over `o`'s table stops at,
/// with its name (`spl_array_skip_protected`).
fn object_entry(host: &dyn Host, o: &ObjectHandle, pos: usize) -> Option<(usize, PhpStr)> {
    let n = o.borrow().props().pos_len();
    for p in pos..n {
        let key = match o.borrow().props().get_index(p) {
            Some((k, v)) if !v.is_undef() => k.clone(),
            _ => continue,
        };
        if let Some(name) = table_name(host, o, &key).filter(|n| !is_hidden(n)) {
            return Some((p, name));
        }
    }
    None
}

/// `zend_undefined_offset` / `zend_undefined_index`.
fn undefined_key(host: &mut dyn Host, key: &ArrayKey) -> Result<(), Thrown> {
    let msg = match key {
        ArrayKey::Int(n) => format!("Undefined array key {n}").into_bytes(),
        ArrayKey::Str(s) => [b"Undefined array key \"", s.as_bytes(), b"\""].concat(),
    };
    host.emit_diagnostic(crate::E_WARNING, &msg)
}

/// `get_hash_key`, with `zend_illegal_container_offset` for its failure.
fn hash_key(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: &Value,
    ty: DimType,
) -> Result<ArrayKey, Thrown> {
    match offset {
        Value::Int(n) => return Ok(ArrayKey::Int(*n)),
        Value::Str(s) => return Ok(ArrayKey::from_bytes(s.as_bytes())),
        _ => {}
    }
    Ok(match deref(offset) {
        Value::Null | Value::Undef => {
            host.emit_diagnostic(
                crate::E_DEPRECATED,
                b"Using null as an array offset is deprecated, use an empty string instead",
            )?;
            ArrayKey::Str(PhpStr::from(""))
        }
        Value::Int(n) => ArrayKey::Int(n),
        Value::Str(s) => ArrayKey::from_bytes(s.as_bytes()),
        Value::Bool(b) => ArrayKey::Int(b as i64),
        Value::Float(d) => ArrayKey::Int(crate::zend::operators::dval_to_lval_safe(host, d)?),
        Value::Resource(r) => {
            // zend_use_resource_as_offset
            let id = r.id;
            host.emit_diagnostic(
                crate::E_WARNING,
                format!("Resource ID#{id} used as offset, casting to integer ({id})").as_bytes(),
            )?;
            ArrayKey::Int(id as i64)
        }
        v => {
            let of = zval_type_name(host, &v);
            let on = class_of(host, h);
            let on = String::from_utf8_lossy(&on);
            return Err(Thrown::type_error(match ty {
                DimType::Is => format!("Cannot access offset of type {of} in isset or empty"),
                DimType::Unset => format!("Cannot unset offset of type {of} on {on}"),
                _ => format!("Cannot access offset of type {of} on {on}"),
            }));
        }
    })
}

/// The key as a property name (an object's table has string keys only).
fn prop_name(key: &ArrayKey) -> PhpStr {
    match key {
        ArrayKey::Int(n) => PhpStr::from_bytes(n.to_string().into_bytes()),
        ArrayKey::Str(s) => s.clone(),
    }
}

/// The element as stored.
fn find(host: &dyn Host, t: &Table, key: &ArrayKey) -> Option<Value> {
    match t {
        Table::Array(st) => match &*st.array.borrow() {
            Value::Array(a) => a.get(key).cloned(),
            _ => None,
        },
        Table::Object(o) => {
            let k = storage_key(host, o, &prop_name(key))?;
            let v = o.borrow().props().get(&k).cloned();
            v.filter(|v| !v.is_undef())
        }
    }
}

/// Store `v` under `key` (`None` appends): zend_hash_update_ind, which asks
/// no type. The old value is given back.
fn put(host: &mut dyn Host, t: &Table, key: Option<&ArrayKey>, v: Value) -> Option<Value> {
    match t {
        Table::Array(st) => match (&mut *st.array.borrow_mut(), key) {
            (Value::Array(a), Some(k)) => a.make_mut().insert(k.clone(), v),
            (Value::Array(a), None) => {
                a.make_mut().try_push(v);
                None
            }
            _ => None,
        },
        Table::Object(o) => {
            let name = match key {
                Some(k) => prop_name(k),
                // zend_hash_next_index_insert into the property table.
                None => {
                    let b = o.borrow();
                    let next = b
                        .props()
                        .keys()
                        .filter_map(|k| match ArrayKey::from_bytes(k.as_bytes()) {
                            ArrayKey::Int(n) => Some(n),
                            _ => None,
                        })
                        .max()
                        .map_or(0, |n| n.saturating_add(1));
                    PhpStr::from_bytes(next.to_string().into_bytes())
                }
            };
            let k = storage_key(host, o, &name).unwrap_or(name);
            let old = o.borrow().props().get(&k).cloned();
            host.prop_store(o, &k, Some(v));
            old
        }
    }
}

/// The element's slot as a reference (`ZVAL_NEW_REF`).
fn slot_ref(host: &dyn Host, t: &Table, key: &ArrayKey) -> Option<PhpRef> {
    fn promote(slot: &mut Value) -> PhpRef {
        if let Value::Ref(r) = slot {
            return r.clone();
        }
        let r: PhpRef = Rc::new(RefCell::new(std::mem::replace(slot, Value::Null)));
        *slot = Value::Ref(r.clone());
        r
    }
    match t {
        Table::Array(st) => match &mut *st.array.borrow_mut() {
            Value::Array(a) => a.make_mut().get_mut(key).map(promote),
            _ => None,
        },
        Table::Object(o) => {
            let k = storage_key(host, o, &prop_name(key))?;
            let mut b = o.borrow_mut();
            b.props_mut().get_mut(&k).map(promote)
        }
    }
}

/// The table as an array (`zend_array_dup`).
fn copy_table(host: &dyn Host, t: &Table) -> PhpArray {
    match t {
        Table::Array(st) => match &*st.array.borrow() {
            Value::Array(a) if a.values().any(|v| matches!(v, Value::Ref(_))) => {
                a.iter().map(|(k, v)| (k, copy_elem(v))).collect()
            }
            Value::Array(a) => a.clone(),
            _ => PhpArray::new(),
        },
        Table::Object(o) => string_keys(&host.object_props_dup(o)),
    }
}

/// The keys as a property table has them: strings, numeric names too.
fn string_keys(props: &PhpArray) -> PhpArray {
    let named = |(k, v): (ArrayKey, &Value)| (ArrayKey::Str(prop_name(&k)), v.clone());
    props.iter().map(named).collect()
}

// --- the position ------------------------------------------------------------

/// `spl_array_get_pos_ptr`.
fn position(st: &SplArray, t: &Table) -> usize {
    let id = st.iter.get();
    if id == 0 {
        st.iter.set(rhp_values::next_ht_iter_id());
        set_position(st, t, 0);
        return 0;
    }
    let at = match t {
        Table::Array(root) => match &*root.array.borrow() {
            Value::Array(a) => a.iter_pos(id),
            _ => None,
        },
        Table::Object(o) => o.borrow().prop_iter_pos(id),
    };
    at.unwrap_or(st.pos.get())
}

fn set_position(st: &SplArray, t: &Table, pos: usize) {
    let id = st.iter.get();
    st.pos.set(pos);
    match t {
        Table::Array(root) => {
            if let Value::Array(a) = &mut *root.array.borrow_mut() {
                a.make_mut().iter_add(id, pos);
            }
        }
        Table::Object(o) => o.borrow_mut().prop_iter_set(id, pos),
    }
}

/// The current element: its position, key and value as stored.
fn current(host: &dyn Host, st: &SplArray, t: &Table) -> Option<(usize, ArrayKey, Value)> {
    let pos = position(st, t);
    match t {
        Table::Array(root) => match &*root.array.borrow() {
            Value::Array(a) => a.fetch_from(pos).map(|(p, k, v)| (p, k, v.clone())),
            _ => None,
        },
        Table::Object(o) => {
            let (p, name) = object_entry(host, o, pos)?;
            let v = o.borrow().props().get_index(p)?.1.clone();
            Some((p, ArrayKey::Str(name), v))
        }
    }
}

/// The current key: `None` past the end.
fn current_key(host: &dyn Host, st: &SplArray, t: &Table) -> Option<ArrayKey> {
    let pos = position(st, t);
    match t {
        Table::Array(root) => match &*root.array.borrow() {
            Value::Array(a) => a.fetch_from(pos).map(|(_, k, _)| k),
            _ => None,
        },
        Table::Object(o) => object_entry(host, o, pos).map(|(_, n)| ArrayKey::Str(n)),
    }
}

fn valid(host: &dyn Host, st: &SplArray, t: &Table) -> bool {
    let pos = position(st, t);
    match t {
        Table::Array(root) => match &*root.array.borrow() {
            Value::Array(a) => a.fetch_from(pos).is_some(),
            _ => false,
        },
        Table::Object(o) => object_entry(host, o, pos).is_some(),
    }
}

/// `spl_array_next_ex`.
fn next(host: &dyn Host, st: &SplArray, t: &Table) {
    let pos = position(st, t);
    let at = match t {
        Table::Array(root) => match &*root.array.borrow() {
            Value::Array(a) => a.fetch_from(pos).map(|(p, _, _)| p),
            _ => None,
        },
        Table::Object(o) => object_entry(host, o, pos).map(|(p, _)| p),
    };
    if let Some(p) = at {
        set_position(st, t, p + 1);
    }
}

/// `spl_array_rewind`.
fn rewind(st: &SplArray, t: &Table) {
    if st.iter.get() == 0 {
        position(st, t);
    } else {
        set_position(st, t, 0);
    }
}

// --- dimension handlers ------------------------------------------------------

/// `spl_array_read_dimension_ex`.
fn read_ex(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    ty: DimType,
    inherited: bool,
) -> Result<Option<Value>, Thrown> {
    let st = state(host, h)?;
    if inherited
        && (st.overrides & OVERRIDES_GET != 0
            || ty == DimType::Is && st.overrides & OVERRIDES_EXISTS != 0)
    {
        let key = offset.map_or(Value::Null, deref);
        if ty == DimType::Is && !has_ex(host, h, &key, Check::Isset, true)? {
            return Ok(None);
        }
        if st.overrides & OVERRIDES_GET != 0 {
            let v = host.call_method(h, b"offsetget", vec![key])?;
            return Ok(Some(match ty {
                DimType::R | DimType::Is => deref(&v),
                _ => v,
            }));
        }
    }
    // spl_array_get_dimension_ptr
    let Some(offset) = offset else {
        return Ok(None);
    };
    let write = matches!(ty, DimType::W | DimType::Rw);
    if write {
        st.check_sorting()?;
    }
    let mut key = match hash_key(host, h, offset, ty) {
        Err(e) if ty == DimType::Unset => {
            // php goes on with uninitialized_zval, for which the engine
            // raises this; no error handler is called with an exception
            // pending.
            if host.user_error_handler_mask() & crate::E_NOTICE != 0 {
                return Err(e);
            }
            let msg = [
                b"Indirect modification of overloaded element of ".as_slice(),
                &class_of(host, h),
                b" has no effect",
            ]
            .concat();
            host.emit_diagnostic(crate::E_NOTICE, &msg)?;
            return Err(e);
        }
        k => k?,
    };
    let t = table(host, h, &st)?;
    if matches!(t, Table::Object(_)) {
        key = ArrayKey::Str(prop_name(&key));
    }
    let found = find(host, &t, &key);
    if !write && ty != DimType::Unset {
        if found.is_none() && ty == DimType::R {
            undefined_key(host, &key)?;
        }
        return Ok(found.map(|v| match v {
            Value::Ref(_) => deref(&v),
            v => v,
        }));
    }
    if found.is_none() {
        if !write {
            return Ok(None);
        }
        if ty == DimType::Rw {
            undefined_key(host, &key)?;
        }
        put(host, &t, Some(&key), Value::Null);
    }
    drop(found);
    Ok(slot_ref(host, &t, &key).map(Value::Ref))
}

fn read_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    ty: DimType,
) -> Result<Option<Value>, Thrown> {
    read_ex(host, h, offset, ty, true)
}

/// `spl_array_write_dimension_ex`.
fn write_ex(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    value: Value,
    inherited: bool,
) -> Result<(), Thrown> {
    let st = state(host, h)?;
    // (`$a[$k] =& $v` binds the slot the write fetch gave: no offsetSet().)
    if inherited && st.overrides & OVERRIDES_SET != 0 && !matches!(value, Value::Ref(_)) {
        let key = offset.map_or(Value::Null, deref);
        host.call_method(h, b"offsetset", vec![key, value])?;
        return Ok(());
    }
    st.check_sorting()?;
    let key = match offset {
        // `$a[$k] =& $v`: the write fetch converted the key already.
        Some(k) if matches!(value, Value::Ref(_)) => Some(match deref(k) {
            Value::Str(s) => ArrayKey::from_bytes(s.as_bytes()),
            Value::Null | Value::Undef => ArrayKey::Str(PhpStr::from("")),
            k => ArrayKey::Int(conv::to_int(&k)),
        }),
        None | Some(Value::Null | Value::Undef) => None,
        Some(k) => Some(hash_key(host, h, k, DimType::W)?),
    };
    let t = table(host, h, &st)?;
    if let Some(old) = put(host, &t, key.as_ref(), value) {
        gc::possible_root(&old);
    }
    Ok(())
}

fn write_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    value: Value,
) -> Result<(), Thrown> {
    write_ex(host, h, offset, value, true)
}

/// `spl_array_unset_dimension_ex`.
fn unset_ex(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: &Value,
    inherited: bool,
) -> Result<(), Thrown> {
    let st = state(host, h)?;
    if inherited && st.overrides & OVERRIDES_UNSET != 0 {
        host.call_method(h, b"offsetunset", vec![deref(offset)])?;
        return Ok(());
    }
    st.check_sorting()?;
    let key = hash_key(host, h, offset, DimType::Unset)?;
    let t = table(host, h, &st)?;
    let old = match &t {
        Table::Array(root) => match &mut *root.array.borrow_mut() {
            Value::Array(a) if a.get(&key).is_some() => a.make_mut().remove(&key),
            _ => None,
        },
        Table::Object(o) => {
            let Some(k) = storage_key(host, o, &prop_name(&key)) else {
                return Ok(());
            };
            let before = (st.iter.get() != 0)
                .then(|| object_entry(host, o, position(&st, &t)))
                .flatten();
            let old = o.borrow_mut().remove_prop(&k);
            let declared = o.borrow().props().slot_of(&k).is_some();
            if old.is_some() && declared {
                // A declared property: php moves its own iterator on, wherever
                // it is.
                match before {
                    Some((p, _)) => set_position(&st, &t, p + 1),
                    None => next(host, &st, &t),
                }
            }
            old
        }
    };
    if let Some(old) = old {
        gc::possible_root(&old);
    }
    Ok(())
}

fn unset_dimension(host: &mut dyn Host, h: &ObjectHandle, offset: &Value) -> Result<(), Thrown> {
    unset_ex(host, h, offset, true)
}

/// php's `check_empty`.
#[derive(Clone, Copy, PartialEq)]
enum Check {
    Isset,
    Empty,
    /// offsetExists(): the offset is there, even if null.
    Exists,
}

/// `spl_array_has_dimension_ex`.
fn has_ex(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: &Value,
    check: Check,
    inherited: bool,
) -> Result<bool, Thrown> {
    let st = state(host, h)?;
    let user_get = inherited && st.overrides & OVERRIDES_GET != 0;
    if inherited && st.overrides & OVERRIDES_EXISTS != 0 {
        let r = host.call_method(h, b"offsetexists", vec![deref(offset)])?;
        if !object_handlers::is_true(host, &r)? {
            return Ok(false);
        }
        if check == Check::Isset {
            return Ok(true);
        }
        if user_get {
            let v = read_ex(host, h, Some(offset), DimType::R, true)?;
            return object_handlers::is_true(host, &v.unwrap_or(Value::Null));
        }
    }
    let key = hash_key(host, h, offset, DimType::Is)?;
    let t = table(host, h, &st)?;
    // php does not follow the table's INDIRECT to a declared property's slot:
    // whatever that holds, it is there, not null, and false.
    let declared = match &t {
        Table::Object(o) => storage_key(host, o, &prop_name(&key))
            .is_some_and(|k| o.borrow().props().slot_of(&k).is_some()),
        Table::Array(_) => false,
    };
    if declared && !(check == Check::Empty && user_get) {
        return Ok(check != Check::Empty);
    }
    let Some(found) = find(host, &t, &key) else {
        return Ok(false);
    };
    match check {
        Check::Exists => Ok(true),
        Check::Isset => Ok(!matches!(deref(&found), Value::Null)),
        Check::Empty => {
            let v = if user_get {
                read_ex(host, h, Some(offset), DimType::R, true)?.unwrap_or(Value::Null)
            } else {
                deref(&found)
            };
            object_handlers::is_true(host, &v)
        }
    }
}

fn has_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: &Value,
    check_empty: bool,
) -> Result<bool, Thrown> {
    let check = if check_empty {
        Check::Empty
    } else {
        Check::Isset
    };
    has_ex(host, h, offset, check, true)
}

// --- object handlers ---------------------------------------------------------

/// Whether `h` has the flag `ARRAY_AS_PROPS`.
fn array_as_props(h: &ObjectHandle) -> bool {
    object_handlers::payload_of::<SplArray>(h).is_some_and(|st| st.has(ARRAY_AS_PROPS))
}

/// `spl_array_has_property` with ZEND_PROPERTY_EXISTS, for a name that is
/// no property.
pub(crate) fn prop_exists(
    host: &mut dyn Host,
    h: &ObjectHandle,
    name: &[u8],
) -> Result<bool, Thrown> {
    Ok(array_as_props(h) && has_ex(host, h, &Value::str(name), Check::Exists, true)?)
}

/// `spl_array_get_properties_for`: `(array)`, `var_export` and
/// `json_encode` see the storage. (The debug view is `__debugInfo()`.)
fn get_properties_for(
    host: &mut dyn Host,
    h: &ObjectHandle,
    purpose: PropPurpose,
) -> Result<Option<PhpArray>, Thrown> {
    if !matches!(
        purpose,
        PropPurpose::ArrayCast | PropPurpose::VarExport | PropPurpose::Json
    ) {
        return Ok(None);
    }
    let st = state(host, h)?;
    if st.has(STD_PROP_LIST) {
        return Ok(None);
    }
    Ok(Some(match table(host, h, &st)? {
        // zend_proptable_to_symtable for the cast
        Table::Object(o) => host.object_props_dup(&o),
        t => copy_table(host, &t),
    }))
}

/// `spl_array_object_clone`: an ArrayObject gets a copy of the table, an
/// ArrayIterator uses the original's.
fn clone_obj(host: &mut dyn Host, src: &ObjectHandle, dst: &ObjectHandle) -> Result<(), Thrown> {
    let (from, to) = (state(host, src)?, state(host, dst)?);
    let mut flags = from.flags.get() & CLONE_MASK;
    *to.iter_class.borrow_mut() = from.iter_class.borrow().clone();
    if from.has(IS_SELF) {
        to.set_storage(Value::Undef);
    } else if base_class(host, dst) == "ArrayObject" {
        let t = table(host, src, &from)?;
        let copy = copy_table(host, &t);
        to.set_storage(Value::Array(copy));
    } else {
        to.set_storage(Value::Object(src.clone()));
        flags |= USE_OTHER;
    }
    to.flags.set(flags);
    Ok(())
}

/// `spl_array_compare_objects`.
fn compare_objects(host: &mut dyn Host, a: &Value, b: &Value) -> Result<Option<i32>, Thrown> {
    // ZEND_COMPARE_OBJECTS_FALLBACK
    if !object_handlers::has_handlers(host, a, &HANDLERS)
        || !object_handlers::has_handlers(host, b, &HANDLERS)
    {
        return Ok(None);
    }
    let (Some(x), Some(y)) = (object_handlers::object_of(a), object_handlers::object_of(b)) else {
        return Ok(None);
    };
    let (sx, sy) = (state(host, &x)?, state(host, &y)?);
    let (tx, ty) = (table(host, &x, &sx)?, table(host, &y, &sy)?);
    let own = |t: &Table, h: &ObjectHandle| matches!(t, Table::Object(o) if Rc::ptr_eq(o, h));
    let both_own = own(&tx, &x) && own(&ty, &y);
    let (ax, ay) = (copy_table(host, &tx), copy_table(host, &ty));
    let r = crate::host::host_compare(host, &Value::Array(ax), &Value::Array(ay))? as i32;
    Ok((r != 0 || both_own).then_some(r))
}

/// `spl_array_object_count_elements_helper`.
fn count_table(host: &dyn Host, t: &Table) -> i64 {
    match t {
        Table::Array(st) => match &*st.array.borrow() {
            Value::Array(a) => a.len() as i64,
            _ => 0,
        },
        // The public declared properties and every dynamic one.
        Table::Object(o) => {
            let b = o.borrow();
            let counts = |k: &PhpStr, v: &Value| {
                !v.is_undef()
                    && table_name(host, o, k)
                        .is_some_and(|n| b.props().slot_of(k).is_none() || !is_hidden(&n))
            };
            b.props().iter().filter(|(k, v)| counts(k, v)).count() as i64
        }
    }
}

/// `spl_array_object_count_elements`.
fn count_elements(host: &mut dyn Host, h: &ObjectHandle) -> Result<i64, Thrown> {
    let st = state(host, h)?;
    if st.overrides & OVERRIDES_COUNT != 0 {
        let n = host.call_method(h, b"count", Vec::new())?;
        return crate::zend::operators::zval_get_long(host, &n);
    }
    let t = table(host, h, &st)?;
    Ok(count_table(host, &t))
}

/// `spl_array_get_gc`.
fn get_gc(h: &ObjectHandle, out: &mut Vec<Value>) {
    if let Some(st) = object_handlers::payload_of::<SplArray>(h) {
        if let Ok(a) = st.array.try_borrow() {
            out.push(a.clone());
        }
        if let Ok(c) = st.closure.try_borrow() {
            out.extend(c.clone());
        }
    }
}

// --- foreach -----------------------------------------------------------------

/// `spl_array_iterator`: it moves the ArrayIterator's own position.
struct ArrayIter {
    // (Dropped before the object, whose handle goes back after its storage.)
    st: Rc<SplArray>,
    object: ObjectHandle,
}

impl ArrayIter {
    fn table(&self, host: &mut dyn Host) -> Result<Table, Thrown> {
        table(host, &self.object, &self.st)
    }
}

impl IteratorFuncs for ArrayIter {
    fn object(&self) -> Option<&ObjectHandle> {
        Some(&self.object)
    }

    fn valid(&self, host: &mut dyn Host) -> Result<bool, Thrown> {
        let t = self.table(host)?;
        Ok(valid(host, &self.st, &t))
    }

    fn current(&self, host: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        let t = self.table(host)?;
        Ok(current(host, &self.st, &t).map(|(_, _, v)| v))
    }

    fn key(&self, host: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        let t = self.table(host)?;
        let k = current_key(host, &self.st, &t);
        Ok(Some(k.map_or(Value::Null, |k| k.to_value())))
    }

    fn move_forward(&self, host: &mut dyn Host) -> Result<(), Thrown> {
        let t = self.table(host)?;
        next(host, &self.st, &t);
        Ok(())
    }

    fn rewind(&self, host: &mut dyn Host) -> Result<(), Thrown> {
        let t = self.table(host)?;
        rewind(&self.st, &t);
        Ok(())
    }

    fn fetch_plain(&self, fetched: bool) -> Option<Option<(ArrayKey, Value)>> {
        let st = &*self.st;
        plain_walk(st, |a, id, mut pos| {
            if fetched {
                pos = step_plain(st, a, id, pos);
            }
            a.fetch_from(pos).map(|(_, k, v)| (k, deref(v)))
        })
    }

    /// `spl_array_it_get_current_data` by reference: a typed property of an
    /// object given to this very iterator becomes the reference's source,
    /// and a readonly one gives none.
    fn current_ref(&self, host: &mut dyn Host) -> Result<Option<PhpRef>, Thrown> {
        let t = self.table(host)?;
        let Some((_, key, v)) = current(host, &self.st, &t) else {
            return Ok(None);
        };
        let direct = !self.st.has(IS_SELF | USE_OTHER);
        if let (true, Table::Object(o), false) = (direct, &t, matches!(v, Value::Ref(_))) {
            let name = prop_name(&key);
            if let Some(owner) = readonly_owner(host, o, &name)? {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Cannot acquire reference to readonly property {}::${}",
                        String::from_utf8_lossy(&owner),
                        String::from_utf8_lossy(name.as_bytes())
                    ),
                ));
            }
            let r = slot_ref(host, &t, &key);
            if let Some(r) = &r {
                host.add_ref_type_source(r, o, &name);
            }
            return Ok(r);
        }
        Ok(slot_ref(host, &t, &key))
    }
}

/// The class that declares `o`'s property `name` readonly.
fn readonly_owner(
    host: &mut dyn Host,
    o: &ObjectHandle,
    name: &PhpStr,
) -> Result<Option<Vec<u8>>, Thrown> {
    if o.borrow().props().slot_of(name).is_none() {
        return Ok(None);
    }
    let class = class_of(host, o);
    let info = host.reflect_op(b"prop", &[Value::str(class), Value::Str(name.clone())])?;
    let Value::Array(info) = info else {
        return Ok(None);
    };
    let get = |k: &[u8]| info.get(&ArrayKey::from_bytes(k)).map(deref);
    Ok(match (get(b"readonly"), get(b"class")) {
        (Some(Value::Bool(true)), Some(c)) => Some(conv::to_string_bytes(&c)),
        _ => None,
    })
}

/// `foreach` over an iterator class whose methods are PHP code
/// (`zend_user_it_get_iterator`).
struct UserIter(ObjectHandle);

impl IteratorFuncs for UserIter {
    fn holds_current(&self) -> bool {
        true
    }

    fn object(&self) -> Option<&ObjectHandle> {
        Some(&self.0)
    }

    fn valid(&self, host: &mut dyn Host) -> Result<bool, Thrown> {
        let r = host.call_method(&self.0, b"valid", Vec::new())?;
        object_handlers::is_true(host, &r)
    }
    fn current(&self, host: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        host.call_method(&self.0, b"current", Vec::new()).map(Some)
    }
    fn key(&self, host: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        host.call_method(&self.0, b"key", Vec::new()).map(Some)
    }
    fn move_forward(&self, host: &mut dyn Host) -> Result<(), Thrown> {
        host.call_method(&self.0, b"next", Vec::new()).map(drop)
    }
    fn rewind(&self, host: &mut dyn Host) -> Result<(), Thrown> {
        host.call_method(&self.0, b"rewind", Vec::new()).map(drop)
    }
}

/// `spl_array_get_iterator` for an ArrayIterator; an ArrayObject's is that
/// of the iterator its getIterator() makes.
fn get_iterator(
    host: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    if base_class(host, h) == "ArrayIterator" {
        let st = state(host, h)?;
        let it = ArrayIter {
            object: h.clone(),
            st,
        };
        return internal_iterator::create(host, Box::new(it));
    }
    let it = make_iterator(host, h)?;
    let class = it.borrow().class;
    if user_iterator(host, class)? {
        if by_ref {
            return Err(Thrown::error(
                "Error",
                "An iterator cannot be used with foreach by reference",
            ));
        }
        return internal_iterator::create(host, Box::new(UserIter(it)));
    }
    get_iterator(host, &it, by_ref)
}

/// Whether the class has one of the Iterator methods of its own
/// (zend_implement_iterator).
fn user_iterator(host: &mut dyn Host, class: u32) -> Result<bool, Thrown> {
    let name = host.class_name(class).unwrap_or_default();
    if name == b"ArrayIterator" || name == b"RecursiveArrayIterator" {
        return Ok(false);
    }
    for m in ["rewind", "valid", "key", "current", "next"] {
        let mut c = PhpArray::with_capacity(2);
        c.push(Value::str(name.clone()));
        c.push(Value::str(m));
        let scope = match host.reflect_op(b"fn", &[Value::Array(c)])? {
            Value::Array(a) => a.get(&ArrayKey::from_bytes(b"class")).map(deref),
            _ => None,
        };
        if !matches!(scope, Some(Value::Str(s)) if s.as_bytes() == b"ArrayIterator") {
            return Ok(true);
        }
    }
    Ok(false)
}

/// ArrayObject::getIterator(): an object of the iterator class that uses
/// `h`'s storage, without a constructor call.
fn make_iterator(host: &mut dyn Host, h: &ObjectHandle) -> Result<ObjectHandle, Thrown> {
    let st = state(host, h)?;
    let class = st.iter_class.borrow().clone();
    let v = match &class {
        None => host.instantiate(b"ArrayIterator", Vec::new()),
        Some(c) => Some(host.reflect_new_instance(c, Vec::new(), false)?),
    };
    let Some(Value::Object(it)) = v else {
        return Err(Thrown::error("Error", "Cannot instantiate ArrayIterator"));
    };
    let to = state(host, &it)?;
    to.flags.set(st.flags.get() & CLONE_MASK | USE_OTHER);
    *to.iter_class.borrow_mut() = class;
    to.set_storage(Value::Object(h.clone()));
    Ok(it)
}

// --- methods -----------------------------------------------------------------

/// The `$this` a prelude method passes.
fn this(host: &mut dyn Host, args: &[Value]) -> Result<(ObjectHandle, Rc<SplArray>), Thrown> {
    let Some(h) = args.first().and_then(object_handlers::object_of) else {
        return Err(Thrown::type_error("ArrayObject expected"));
    };
    let st = state(host, &h)?;
    Ok((h, st))
}

/// The classes whose handlers have a get_properties or get_properties_for
/// of their own.
const OVERLOADED: &[&[u8]] = &[
    b"SensitiveParameterValue",
    b"WeakMap",
    b"BcMath\\Number",
    b"DateTime",
    b"DateTimeImmutable",
    b"DateTimeZone",
    b"DateInterval",
    b"DatePeriod",
    b"PDORow",
    b"SimpleXMLElement",
    b"SplFixedArray",
    b"ZipArchive",
];

/// `spl_array_set_array`. `method` is the running method, for the
/// deprecation; `flags` is `None` when only the storage was given.
fn set_array(
    host: &mut dyn Host,
    h: &ObjectHandle,
    st: &SplArray,
    array: Value,
    flags: Option<i64>,
    method: &str,
) -> Result<(), Thrown> {
    st.check_sorting()?;
    let mut flags_of = flags;
    let mut kind = 0;
    let mut storage = array;
    if !matches!(storage, Value::Array(_)) {
        let base = base_class(host, h);
        host.emit_diagnostic(
            crate::E_DEPRECATED,
            format!(
                "{method}(): Using an object as a backing array for {base} is deprecated, as it allows violating class constraints and invariants"
            )
            .as_bytes(),
        )?;
        if let Value::Object(o) = &storage {
            if object_handlers::has_handlers(host, &storage, &HANDLERS) {
                if flags.is_none() {
                    let other = state(host, o)?;
                    flags_of = Some(other.flags.get() & !INT_MASK);
                }
                if Rc::ptr_eq(o, h) {
                    kind = IS_SELF;
                } else {
                    kind = USE_OTHER;
                }
            } else {
                let (name, own) = (class_of(host, &o.clone()), class_of(host, h));
                let lossy = String::from_utf8_lossy;
                if object_handlers::handlers_of(host, &storage)
                    .is_some_and(|t| t.get_properties_for.is_some())
                    && OVERLOADED.iter().any(|c| host.reflect_is_a(&name, c))
                {
                    return Err(Thrown::error(
                        "InvalidArgumentException",
                        format!(
                            "Overloaded object of type {} is not compatible with {}",
                            lossy(&name),
                            lossy(&own)
                        ),
                    ));
                }
                if host.is_enum_class(o.borrow().class) {
                    return Err(Thrown::error(
                        "InvalidArgumentException",
                        format!("Enums are not compatible with {}", lossy(&own)),
                    ));
                }
            }
        }
        if kind == IS_SELF {
            storage = Value::Undef;
        }
    }
    st.drop_iter();
    st.flags
        .set(st.flags.get() & !IS_SELF & !USE_OTHER | flags_of.unwrap_or(0) | kind);
    st.set_storage(storage);
    Ok(())
}

/// A method name the prelude passes.
fn method_arg(v: &Value) -> String {
    String::from_utf8_lossy(&conv::to_string_bytes(&deref(v))).into_owned()
}

/// `__spl_array_set($this, $array, $flags, $method)`: the storage given to
/// the constructor (`$flags` null when it was the only argument),
/// exchangeArray() or an unserialize method.
fn fn_set(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let array = deref(&args[1]);
    let method = method_arg(&args[3]);
    if !matches!(
        array,
        Value::Array(_) | Value::Object(_) | Value::Closure(_)
    ) {
        return Err(Thrown::type_error(format!(
            "{method}(): Argument #1 ($array) must be of type array, {} given",
            zval_value_name(host, &array)
        )));
    }
    let (h, st) = this(host, args)?;
    let flags = match deref(&args[2]) {
        Value::Null => None,
        f => Some(conv::to_int(&f) & !INT_MASK),
    };
    set_array(host, &h, &st, array, flags, &method)?;
    Ok(Value::Null)
}

/// `__spl_array_flags($this[, $flags])`: the flags, or setFlags().
fn fn_flags(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (_, st) = this(host, args)?;
    if let Some(f) = args.get(1) {
        let f = conv::to_int(&deref(f));
        st.flags
            .set(st.flags.get() & INT_MASK | f & 0xFFFF_FFFF & !INT_MASK);
        return Ok(Value::Null);
    }
    Ok(Value::Int(st.flags.get() & !INT_MASK))
}

/// `__spl_array_iterator_class($this[, $class])`.
fn fn_iterator_class(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (_, st) = this(host, args)?;
    if let Some(c) = args.get(1) {
        let c = conv::to_string_bytes(&deref(c));
        *st.iter_class.borrow_mut() = (c != b"ArrayIterator").then_some(c);
        return Ok(Value::Null);
    }
    let c = st.iter_class.borrow().clone();
    Ok(Value::str(c.unwrap_or(b"ArrayIterator".to_vec())))
}

fn fn_iterator(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, _) = this(host, args)?;
    make_iterator(host, &h).map(Value::Object)
}

fn fn_exists(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, _) = this(host, args)?;
    has_ex(host, &h, &args[1], Check::Exists, false).map(Value::Bool)
}

fn fn_get(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, _) = this(host, args)?;
    let v = read_ex(host, &h, Some(&args[1]), DimType::R, false)?;
    Ok(v.unwrap_or(Value::Null))
}

fn fn_put(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, _) = this(host, args)?;
    let key = deref(&args[1]);
    write_ex(host, &h, Some(&key), deref(&args[2]), false)?;
    Ok(Value::Null)
}

fn fn_unset(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, _) = this(host, args)?;
    unset_ex(host, &h, &args[1], false)?;
    Ok(Value::Null)
}

/// `spl_array_iterator_append`.
fn fn_append(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    if !matches!(table(host, &h, &st)?, Table::Array(st) if st.closure.borrow().is_none()) {
        return Err(Thrown::error(
            "Error",
            format!(
                "Cannot append properties to objects, use {}::offsetSet() instead",
                String::from_utf8_lossy(&class_of(host, &h))
            ),
        ));
    }
    write_ex(host, &h, None, deref(&args[1]), true)?;
    Ok(Value::Null)
}

fn fn_copy(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let t = table(host, &h, &st)?;
    let mut copy = copy_table(host, &t);
    if !copy.is_empty() {
        // zend_array_dup: storage of its own, now.
        copy.make_mut();
    }
    Ok(Value::Array(copy))
}

fn fn_count(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let t = table(host, &h, &st)?;
    Ok(Value::Int(count_table(host, &t)))
}

/// `__spl_array_lock($this[, $check])`: exchangeArray() and the unserialize
/// methods refuse during a sort.
fn fn_lock(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    this(host, args)?.1.check_sorting()?;
    Ok(Value::Null)
}

/// `spl_array_method` around the array function: given its name, the table
/// to sort, and the object is locked; then the sorted one.
fn fn_sort(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let t = table(host, &h, &st)?;
    let sorted = deref(&args[1]);
    if let Value::Str(f) = &sorted {
        if !host.is_callable_value(&sorted) {
            let f = String::from_utf8_lossy(f.as_bytes());
            return Err(Thrown::error(
                "Error",
                format!("Cannot call method {f} when function {f} is disabled"),
            ));
        }
        st.sorting.set(st.sorting.get() + 1);
        return Ok(Value::Array(match &t {
            Table::Array(root) => match &*root.array.borrow() {
                Value::Array(a) => a.clone(),
                _ => PhpArray::new(),
            },
            t => copy_table(host, t),
        }));
    }
    st.sorting.set(st.sorting.get().saturating_sub(1));
    let Value::Array(sorted) = sorted else {
        return Ok(Value::Null);
    };
    match &t {
        Table::Array(root) => {
            let old = root.array.replace(Value::Array(sorted));
            gc::possible_root(&old);
        }
        Table::Object(o) => {
            // The dynamic properties, in the new order (declared ones keep
            // their slots).
            for (k, _) in sorted.iter() {
                let name = prop_name(&k);
                if is_hidden(&name) || o.borrow().props().slot_of(&name).is_some() {
                    continue;
                }
                let v = o.borrow_mut().remove_prop(&name);
                if let Some(v) = v {
                    host.prop_store(o, &name, Some(v));
                }
            }
        }
    }
    Ok(Value::Null)
}

/// `__spl_array_state($this)`: `[flags, storage]` as the serialize methods
/// write them; the storage is null for an object that is its own.
fn fn_state(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (_, st) = this(host, args)?;
    let mut a = PhpArray::with_capacity(2);
    a.push(Value::Int(st.flags.get() & CLONE_MASK));
    a.push(if st.has(IS_SELF) {
        Value::Null
    } else {
        st.given()
    });
    Ok(Value::Array(a))
}

/// `__spl_array_restore($this, $flags, $storage, $method)`: the flags and
/// the storage of a serialized object.
fn fn_restore(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let flags = conv::to_int(&deref(&args[1]));
    st.flags
        .set(st.flags.get() & !CLONE_MASK | flags & CLONE_MASK);
    if flags & IS_SELF != 0 {
        st.drop_iter();
        st.set_storage(Value::Undef);
        return Ok(Value::Null);
    }
    let storage = deref(&args[2]);
    let method = method_arg(&args[3]);
    // (unserialize() asks a serialized object for its flags before that
    // object's delayed __unserialize() has set them.)
    let flags = method.ends_with("::unserialize").then_some(0);
    set_array(host, &h, &st, storage, flags, &method)?;
    Ok(Value::Null)
}

/// `spl_array_get_debug_info`: the properties and, unless the object is its
/// own storage, that as the base class's private `storage`.
fn fn_debug_info(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let mut a = string_keys(&host.object_props_dup(&h));
    if !st.has(IS_SELF) {
        let name = format!("\0{}\0storage", base_class(host, &h));
        a.insert(ArrayKey::Str(PhpStr::from(name.as_str())), st.given());
    }
    Ok(Value::Array(a))
}

fn fn_rewind(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let t = table(host, &h, &st)?;
    rewind(&st, &t);
    Ok(Value::Null)
}

fn fn_valid(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let t = table(host, &h, &st)?;
    Ok(Value::Bool(valid(host, &st, &t)))
}

fn fn_key(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let t = table(host, &h, &st)?;
    let k = current_key(host, &st, &t);
    Ok(k.map_or(Value::Null, |k| k.to_value()))
}

fn fn_current(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let t = table(host, &h, &st)?;
    let v = current(host, &st, &t);
    Ok(v.map_or(Value::Null, |(_, _, v)| deref(&v)))
}

fn fn_next(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let t = table(host, &h, &st)?;
    next(host, &st, &t);
    Ok(Value::Null)
}

/// ArrayIterator::seek().
fn fn_seek(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let to = conv::to_int(&deref(&args[1]));
    if to >= 0 {
        let t = table(host, &h, &st)?;
        rewind(&st, &t);
        let mut left = to;
        while left > 0 && valid(host, &st, &t) {
            next(host, &st, &t);
            left -= 1;
        }
        if left == 0 && valid(host, &st, &t) {
            return Ok(Value::Null);
        }
    }
    Err(Thrown::error(
        "OutOfBoundsException",
        format!("Seek position {to} is out of range"),
    ))
}

/// `__spl_array_child($this, $get)`: RecursiveArrayIterator::hasChildren(),
/// or for getChildren() `[element, flags]` of the iterator to make, the
/// element itself when it is one already, or null.
fn fn_child(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, st) = this(host, args)?;
    let get = conv::to_bool(&deref(&args[1]));
    let t = table(host, &h, &st)?;
    let Some(v) = current(host, &st, &t).map(|(_, _, v)| deref(&v)) else {
        return Ok(if get { Value::Null } else { Value::Bool(false) });
    };
    let object = matches!(v, Value::Object(_) | Value::Closure(_));
    if !get {
        return Ok(Value::Bool(
            matches!(v, Value::Array(_)) || object && !st.has(CHILD_ARRAYS_ONLY),
        ));
    }
    if object {
        if st.has(CHILD_ARRAYS_ONLY) {
            return Ok(Value::Null);
        }
        let name = host.object_class_name(&v).unwrap_or_default();
        if host.reflect_is_a(&name, &class_of(host, &h)) {
            return Ok(v);
        }
    }
    let mut a = PhpArray::with_capacity(2);
    a.push(v);
    a.push(Value::Int(st.flags.get()));
    Ok(Value::Array(a))
}

// --- without a frame (see `plain`) ---------------------------------------------

/// `f` of the array that `st` stands for: its own, or that of the object it
/// is an iterator of.
#[inline]
fn plain_table<R>(st: &SplArray, f: impl FnOnce(&mut PhpArray) -> Option<R>) -> Option<R> {
    if st.has(IS_SELF) {
        return None;
    }
    let other = match &*st.array.try_borrow().ok()? {
        Value::Array(_) => None,
        Value::Object(o) if st.has(USE_OTHER) => {
            let other = object_handlers::payload_of::<SplArray>(o)?;
            Some(other).filter(|o| !o.has(IS_SELF))
        }
        _ => return None,
    };
    let root = other.as_deref().unwrap_or(st);
    let mut table = root.array.try_borrow_mut().ok()?;
    match &mut *table {
        Value::Array(a) => f(a),
        _ => None,
    }
}

/// [`plain_table`] with the position of `st` in it, once it has one: `f`
/// gets the array, the iterator's id and the position.
#[inline]
fn plain_walk<R>(st: &SplArray, f: impl FnOnce(&mut PhpArray, u32, usize) -> R) -> Option<R> {
    let id = st.iter.get();
    if id == 0 {
        return None;
    }
    plain_table(st, |a| {
        let pos = a.iter_pos(id)?;
        Some(f(a, id, pos))
    })
}

/// `spl_array_next_ex` from `pos`: the new position.
#[inline]
fn step_plain(st: &SplArray, a: &mut PhpArray, id: u32, pos: usize) -> usize {
    let Some((p, _, _)) = a.fetch_from(pos) else {
        return pos;
    };
    st.pos.set(p + 1);
    a.make_mut().iter_add(id, p + 1);
    p + 1
}

/// The key that `offset` is without a conversion.
#[inline]
fn plain_key(offset: &Value) -> Option<ArrayKey> {
    match offset {
        Value::Int(n) => Some(ArrayKey::Int(*n)),
        Value::Str(s) => Some(ArrayKey::from_php_str(s)),
        _ => None,
    }
}

type Args<'a> = &'a mut [Value];

fn plain_count(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    plain_table(&st, |a| Some(Value::Int(a.len() as i64)))
}

fn plain_exists(_: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    let key = plain_key(&args[0])?;
    plain_table(&st, |a| Some(Value::Bool(a.contains_key(&key))))
}

fn plain_get(_: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    let key = plain_key(&args[0])?;
    plain_table(&st, |a| a.get(&key).map(deref))
}

fn plain_set(_: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    let key = match &args[0] {
        Value::Null => None,
        k => Some(plain_key(k)?),
    };
    plain_store(&st, key, &mut args[1])
}

fn plain_append(_: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    if st.overrides & OVERRIDES_SET != 0 {
        return None;
    }
    plain_store(&st, None, &mut args[0])
}

fn plain_store(st: &SplArray, key: Option<ArrayKey>, v: &mut Value) -> Option<Value> {
    // (A Closure given has an empty array here. Another object's table is
    // rare.)
    if st.sorting.get() > 0 || st.has(USE_OTHER) || st.closure.try_borrow().ok()?.is_some() {
        return None;
    }
    plain_table(st, |a| a.store_in_place(key, v).then_some(Value::Null))
}

fn plain_valid(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    plain_walk(&st, |a, _, pos| Value::Bool(a.fetch_from(pos).is_some()))
}

fn plain_current(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    plain_walk(&st, |a, _, pos| {
        a.fetch_from(pos).map_or(Value::Null, |(_, _, v)| deref(v))
    })
}

fn plain_position(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    plain_walk(&st, |a, _, pos| {
        a.fetch_from(pos)
            .map_or(Value::Null, |(_, k, _)| k.to_value())
    })
}

fn plain_next(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    plain_walk(&st, |a, id, pos| step_plain(&st, a, id, pos))?;
    Some(Value::Null)
}

fn plain_rewind(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    let st = object_handlers::payload_of::<SplArray>(h)?;
    plain_walk(&st, |a, id, _| {
        st.pos.set(0);
        a.make_mut().iter_add(id, 0);
    })?;
    Some(Value::Null)
}

pub(super) static PLAIN: &[PlainMethod] = &[
    method("ArrayObject", "offsetExists", 1, plain_exists),
    method("ArrayObject", "offsetGet", 1, plain_get),
    method("ArrayObject", "offsetSet", 2, plain_set),
    method("ArrayObject", "append", 1, plain_append),
    method("ArrayObject", "count", 0, plain_count),
    method("ArrayIterator", "offsetExists", 1, plain_exists),
    method("ArrayIterator", "offsetGet", 1, plain_get),
    method("ArrayIterator", "offsetSet", 2, plain_set),
    method("ArrayIterator", "append", 1, plain_append),
    method("ArrayIterator", "count", 0, plain_count),
    method("ArrayIterator", "valid", 0, plain_valid),
    method("ArrayIterator", "current", 0, plain_current),
    method("ArrayIterator", "key", 0, plain_position),
    method("ArrayIterator", "next", 0, plain_next),
    method("ArrayIterator", "rewind", 0, plain_rewind),
];

pub(super) fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__spl_array_set", fn_set, 4, Some(4)),
            ("__spl_array_flags", fn_flags, 1, Some(2)),
            ("__spl_array_iterator_class", fn_iterator_class, 1, Some(2)),
            ("__spl_array_iterator", fn_iterator, 1, Some(1)),
            ("__spl_array_exists", fn_exists, 2, Some(2)),
            ("__spl_array_get", fn_get, 2, Some(2)),
            ("__spl_array_put", fn_put, 3, Some(3)),
            ("__spl_array_unset", fn_unset, 2, Some(2)),
            ("__spl_array_append", fn_append, 2, Some(2)),
            ("__spl_array_copy", fn_copy, 1, Some(1)),
            ("__spl_array_count", fn_count, 1, Some(1)),
            ("__spl_array_lock", fn_lock, 1, Some(1)),
            ("__spl_array_sort", fn_sort, 2, Some(2)),
            ("__spl_array_state", fn_state, 1, Some(1)),
            ("__spl_array_restore", fn_restore, 4, Some(4)),
            ("__spl_array_debug_info", fn_debug_info, 1, Some(1)),
            ("__spl_array_rewind", fn_rewind, 1, Some(1)),
            ("__spl_array_valid", fn_valid, 1, Some(1)),
            ("__spl_array_key", fn_key, 1, Some(1)),
            ("__spl_array_current", fn_current, 1, Some(1)),
            ("__spl_array_next", fn_next, 1, Some(1)),
            ("__spl_array_seek", fn_seek, 2, Some(2)),
            ("__spl_array_child", fn_child, 2, Some(2)),
        ],
    );
}
