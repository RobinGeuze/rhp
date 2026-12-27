//! `SplObjectStorage` (ext/spl/spl_observer.c). The class is in
//! iterators.php; the `__spl_storage_*` helpers here find, add and remove
//! its elements, and the dimension handlers and the iterator reach them
//! without the methods. The elements are two arrays by hash, the objects and
//! what comes with them; the internal pointer of the first is intern->pos.

use rhp_values::ops::deref;
use rhp_values::{gc, ArrayKey, ObjectHandle, PhpArray, Value};
use rustc_hash::FxHashMap;

use super::plain::{method, PlainMethod};
use super::slots;
use crate::zend::internal_iterator::{self, IteratorFuncs};
use crate::zend::object_handlers::{
    is_true, CloneObj, DimType, DimensionHandlers, FreeOrder, ObjectHandlers,
};
use crate::zend::zpp::zval_value_name;
use crate::{Host, Thrown};

pub(super) static HANDLERS: ObjectHandlers = ObjectHandlers {
    compare: Some(super::spl_object_storage_compare_objects),
    clone_obj: CloneObj::Custom(super::spl_object_storage_clone),
    dimension: Some(&DimensionHandlers {
        read: read_dimension,
        write: write_dimension,
        has: has_dimension,
        unset: unset_dimension,
    }),
    get_iterator: Some(get_iterator),
    free_order: FreeOrder::ObjectThenInfo,
    ..ObjectHandlers::STD
};

const OBJECTS: usize = 0;
const INFOS: usize = 1;
const INDEX: usize = 2;

/// What a subclass overrides: getHash() (fptr_get_hash), and the
/// SOS_OVERRIDDEN_* flags.
const HASH: u8 = 1;
const READ: u8 = 2;
const WRITE: u8 = 4;
const UNSET: u8 = 8;

/// The module's globals.
#[derive(Default)]
struct Globals {
    /// The overridden methods by class id.
    classes: FxHashMap<u32, u8>,
    /// spl_object_storage_get_hash_depth: how many overriding getHash()
    /// calls are running, in any storage.
    depth: u32,
}

fn globals(host: &mut dyn Host) -> Option<&mut Globals> {
    host.module_state("spl_observer", || Box::<Globals>::default())?
        .downcast_mut()
}

/// The overridden methods of the class of `h`.
#[inline]
fn overridden(host: &mut dyn Host, h: &ObjectHandle) -> Result<u8, Thrown> {
    let class = h.borrow().class;
    match globals(host).and_then(|g| g.classes.get(&class)) {
        Some(&o) => Ok(o),
        None => ask_overridden(host, h, class),
    }
}

#[cold]
fn ask_overridden(host: &mut dyn Host, h: &ObjectHandle, class: u32) -> Result<u8, Thrown> {
    let mut bits = 0;
    if host.class_name(class).unwrap_or_default() != b"SplObjectStorage" {
        // (class_type->arrayaccess_funcs_ptr has every subclass's methods,
        // inherited ones too.)
        bits = READ | WRITE | UNSET;
        if slots::method_scope(host, h, "gethash")? != b"SplObjectStorage" {
            bits |= HASH;
        }
    }
    if let Some(g) = globals(host) {
        g.classes.insert(class, bits);
    }
    Ok(bits)
}

/// spl_object_storage_is_mutating_within_get_hash_call
pub(super) fn refuse_in_get_hash(host: &mut dyn Host) -> Result<(), Thrown> {
    if globals(host).is_some_and(|g| g.depth > 0) {
        return Err(Thrown::error(
            "Error",
            "Modification of SplObjectStorage during getHash() is prohibited",
        ));
    }
    Ok(())
}

fn object_id(v: &Value) -> Option<u32> {
    match v {
        Value::Object(o) => Some(o.borrow().id),
        Value::Closure(c) => Some(c.id),
        _ => None,
    }
}

/// spl_object_storage_get_hash for an object that `overridden` (of the
/// storage's class) is known for: its handle, or what an overriding
/// getHash() returns.
#[inline]
fn hash(
    host: &mut dyn Host,
    h: &ObjectHandle,
    overridden: u8,
    object: &Value,
) -> Result<ArrayKey, Thrown> {
    if overridden & HASH == 0 {
        let id = object_id(object).unwrap_or(0);
        return Ok(ArrayKey::Int(i64::from(id)));
    }
    user_hash(host, h, object)
}

#[cold]
fn user_hash(host: &mut dyn Host, h: &ObjectHandle, object: &Value) -> Result<ArrayKey, Thrown> {
    if let Some(g) = globals(host) {
        g.depth += 1;
    }
    let r = host.call_method(h, b"gethash", vec![object.clone()]);
    if let Some(g) = globals(host) {
        g.depth -= 1;
    }
    match r? {
        Value::Str(s) => Ok(ArrayKey::Str(s)),
        v => {
            let class = host.class_name(h.borrow().class).unwrap_or_default();
            Err(Thrown::type_error(format!(
                "{}::getHash(): Return value must be of type string, {} returned",
                rhp_values::text::lossless(&class),
                zval_value_name(host, &v)
            )))
        }
    }
}

fn info(h: &ObjectHandle, key: &ArrayKey) -> Option<Value> {
    slots::array(h, INFOS, |a| a.get(key).map(deref)).flatten()
}

/// Store `info` under `key`; the info it replaces. An object that is there
/// stays.
fn store(h: &ObjectHandle, key: ArrayKey, object: Value, info: Value) -> Option<Value> {
    let old = slots::array_mut(h, INFOS, |a| {
        if let Some(v) = a.get_mut(&key) {
            return Ok(std::mem::replace(v, info));
        }
        a.insert(key.clone(), info);
        Err(key)
    })?;
    match old {
        Ok(old) => Some(old),
        Err(key) => {
            slots::array_mut(h, OBJECTS, |a| a.insert(key, object));
            None
        }
    }
}

/// Remove the element at `key`: its object and info.
fn remove(h: &ObjectHandle, key: &ArrayKey) -> Option<(Value, Value)> {
    let object = slots::array_mut(h, OBJECTS, |a| a.remove(key)).flatten()?;
    let info = slots::array_mut(h, INFOS, |a| a.remove(key)).flatten();
    Some((object, info.unwrap_or(Value::Null)))
}

/// Let go of a value the storage held.
fn release(v: Value) {
    gc::possible_root(&v);
    drop(v);
}

// --- dimension handlers ------------------------------------------------------

/// The object `offset` when the storage's class leaves it to the handlers
/// (`flag`: SOS_OVERRIDDEN_*); `None` is zend_std_*_dimension's.
fn own_offset(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    flag: u8,
) -> Result<Option<Value>, Thrown> {
    let Some(o) = offset.map(deref).filter(|v| object_id(v).is_some()) else {
        return Ok(None);
    };
    Ok((overridden(host, h)? & flag == 0).then_some(o))
}

fn key_of(object: &Value) -> ArrayKey {
    ArrayKey::Int(i64::from(object_id(object).unwrap_or(0)))
}

/// spl_object_storage_read_dimension
fn read_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    ty: DimType,
) -> Result<Option<Value>, Thrown> {
    let Some(o) = own_offset(host, h, offset, READ)? else {
        return super::std_read_dimension(host, h, offset, ty);
    };
    match info(h, &key_of(&o)) {
        None if ty != DimType::Is => Err(not_found()),
        info => Ok(info),
    }
}

#[cold]
fn not_found() -> Thrown {
    Thrown::error("UnexpectedValueException", "Object not found")
}

/// spl_object_storage_write_dimension
fn write_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    value: Value,
) -> Result<(), Thrown> {
    refuse_in_get_hash(host)?;
    let value = deref(&value);
    let Some(o) = own_offset(host, h, offset, WRITE)? else {
        let args = vec![super::dimension_arg(offset), value];
        return super::array_access(host, h, "offsetset", args).map(drop);
    };
    if let Some(old) = store(h, key_of(&o), o, value) {
        release(old);
    }
    Ok(())
}

/// spl_object_storage_has_dimension: isset() is true for a null info too.
fn has_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: &Value,
    check_empty: bool,
) -> Result<bool, Thrown> {
    let Some(o) = own_offset(host, h, Some(offset), READ)? else {
        return super::std_has_dimension(host, h, offset, check_empty);
    };
    match info(h, &key_of(&o)) {
        Some(info) if check_empty => is_true(host, &info),
        info => Ok(info.is_some()),
    }
}

/// spl_object_storage_unset_dimension, which unlike offsetUnset() leaves the
/// position alone.
fn unset_dimension(host: &mut dyn Host, h: &ObjectHandle, offset: &Value) -> Result<(), Thrown> {
    refuse_in_get_hash(host)?;
    let Some(o) = own_offset(host, h, Some(offset), UNSET)? else {
        return super::array_access(host, h, "offsetunset", vec![deref(offset)]).map(drop);
    };
    if let Some((object, info)) = remove(h, &key_of(&o)) {
        release(object);
        release(info);
    }
    Ok(())
}

// --- the iterator ------------------------------------------------------------

/// php iterates the class through its methods, which all work on the
/// storage's own position.
struct StorageIter(ObjectHandle);

impl IteratorFuncs for StorageIter {
    fn holds_current(&self) -> bool {
        true
    }

    fn object(&self) -> Option<&ObjectHandle> {
        Some(&self.0)
    }

    fn valid(&self, _: &mut dyn Host) -> Result<bool, Thrown> {
        Ok(slots::array(&self.0, OBJECTS, |a| a.current().is_some()).unwrap_or(false))
    }

    fn current(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(slots::array(&self.0, OBJECTS, |a| a.current().map(|(_, v)| v.clone())).flatten())
    }

    fn key(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(Some(Value::Int(slots::int(&self.0, INDEX).unwrap_or(0))))
    }

    fn move_forward(&self, _: &mut dyn Host) -> Result<(), Thrown> {
        step(&self.0);
        Ok(())
    }

    fn fetch_plain(&self, fetched: bool) -> Option<Option<(ArrayKey, Value)>> {
        if fetched {
            step(&self.0);
        }
        let object = slots::array(&self.0, OBJECTS, |a| a.current().map(|(_, v)| v.clone()))?;
        let index = slots::int(&self.0, INDEX).unwrap_or(0);
        Some(object.map(|o| (ArrayKey::Int(index), o)))
    }

    fn rewind(&self, _: &mut dyn Host) -> Result<(), Thrown> {
        rewind(&self.0);
        Ok(())
    }
}

fn step(h: &ObjectHandle) {
    slots::array_mut(h, OBJECTS, |a| a.make_mut().ptr_next());
    let index = slots::int(h, INDEX).unwrap_or(0);
    slots::set(h, INDEX, Value::Int(index.wrapping_add(1)));
}

pub(super) fn rewind(h: &ObjectHandle) {
    let first = slots::array(h, OBJECTS, |a| {
        a.pos() == a.fetch_from(0).map_or(0, |(p, _, _)| p)
    });
    if first == Some(false) {
        slots::array_mut(h, OBJECTS, |a| a.make_mut().ptr_reset());
    }
    slots::set(h, INDEX, Value::Int(0));
}

fn get_iterator(
    host: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    super::no_foreach_by_reference(by_ref)?;
    internal_iterator::create(host, Box::new(StorageIter(h.clone())))
}

// --- the methods -------------------------------------------------------------

/// `$this` and the object, the first arguments of the helpers. `method`: the
/// one whose parameter it is, untyped in its declaration.
fn this_and_object<'a>(
    host: &mut dyn Host,
    args: &'a [Value],
    method: &str,
) -> Result<(&'a ObjectHandle, &'a Value), Thrown> {
    let Value::Object(h) = &args[0] else {
        return Err(Thrown::error("Error", "no storage"));
    };
    if object_id(&args[1]).is_none() {
        return Err(Thrown::type_error(format!(
            "SplObjectStorage::{method}(): Argument #1 ($object) must be of type object, {} given",
            zval_value_name(host, &args[1])
        )));
    }
    Ok((h, &args[1]))
}

/// `__spl_storage_mutating()`
fn fn_mutating(host: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    refuse_in_get_hash(host).map(|()| Value::Null)
}

/// `__spl_storage_attach($this, $object, $info)` (spl_object_storage_attach):
/// the info it replaced, for the caller to drop.
fn fn_attach(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, o) = this_and_object(host, args, "offsetSet")?;
    refuse_in_get_hash(host)?;
    let flags = overridden(host, h)?;
    let key = hash(host, h, flags, o)?;
    Ok(store(h, key, o.clone(), args[2].clone()).unwrap_or(Value::Null))
}

/// `__spl_storage_detach($this, $object)` (spl_object_storage_detach): null
/// for an object that is not there, else what the storage held, for the
/// caller to drop.
fn fn_detach(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, o) = this_and_object(host, args, "offsetUnset")?;
    refuse_in_get_hash(host)?;
    let flags = overridden(host, h)?;
    let key = hash(host, h, flags, o)?;
    let Some((object, info)) = remove(h, &key) else {
        return Ok(Value::Null);
    };
    let mut held = PhpArray::with_capacity(2);
    held.push(object);
    held.push(info);
    Ok(Value::Array(held))
}

/// `__spl_storage_has($this, $object)` (spl_object_storage_contains)
fn fn_has(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, o) = this_and_object(host, args, "offsetExists")?;
    let flags = overridden(host, h)?;
    let key = hash(host, h, flags, o)?;
    let has = slots::array(h, OBJECTS, |a| a.contains_key(&key));
    Ok(Value::Bool(has.unwrap_or(false)))
}

/// `__spl_storage_get($this, $object)`: offsetGet()
fn fn_get(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (h, o) = this_and_object(host, args, "offsetGet")?;
    let flags = overridden(host, h)?;
    let key = hash(host, h, flags, o)?;
    info(h, &key).ok_or_else(not_found)
}

/// `__spl_storage_step($this, $by)`: next() for 1, prev() for -1, else
/// rewind().
fn fn_step(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (Value::Object(h), Value::Int(by)) = (&args[0], &args[1]) else {
        return Ok(Value::Null);
    };
    match by {
        1 => step(h),
        -1 => {
            slots::array_mut(h, OBJECTS, |a| a.make_mut().ptr_prev());
            let index = slots::int(h, INDEX).unwrap_or(0);
            slots::set(h, INDEX, Value::Int(index - 1));
        }
        _ => rewind(h),
    }
    Ok(Value::Null)
}

// --- without a frame (see `plain`) ---------------------------------------------

type Args<'a> = &'a mut [Value];

/// The key of the object `o` in the storage `h`, unless its class has a
/// getHash() of its own.
#[inline]
fn plain_key(host: &mut dyn Host, h: &ObjectHandle, o: &Value) -> Option<ArrayKey> {
    let id = object_id(o)?;
    let own = overridden(host, h).ok()? & HASH == 0;
    own.then_some(ArrayKey::Int(i64::from(id)))
}

fn plain_has(host: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let key = plain_key(host, h, &args[0])?;
    slots::array(h, OBJECTS, |a| Value::Bool(a.contains_key(&key)))
}

fn plain_get(host: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let key = plain_key(host, h, &args[0])?;
    info(h, &key)
}

/// offsetSet() for an object that is there: its new info.
fn plain_set(host: &mut dyn Host, h: &ObjectHandle, args: Args) -> Option<Value> {
    let key = plain_key(host, h, &args[0])?;
    if globals(host)?.depth > 0 {
        return None;
    }
    let stored = slots::array_mut(h, INFOS, |a| {
        a.contains_key(&key) && a.store_in_place(Some(key), &mut args[1])
    });
    (stored == Some(true)).then_some(Value::Null)
}

fn plain_count(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::array(h, OBJECTS, |a| Value::Int(a.len() as i64))
}

fn plain_valid(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::array(h, OBJECTS, |a| Value::Bool(a.current().is_some()))
}

fn plain_current(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::array(h, OBJECTS, |a| a.current().map(|(_, v)| deref(v))).flatten()
}

fn plain_position(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    slots::int(h, INDEX).map(Value::Int)
}

fn plain_next(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    step(h);
    Some(Value::Null)
}

fn plain_rewind(_: &mut dyn Host, h: &ObjectHandle, _: Args) -> Option<Value> {
    rewind(h);
    Some(Value::Null)
}

const STORAGE: &str = "SplObjectStorage";

pub(super) static PLAIN: &[PlainMethod] = &[
    method(STORAGE, "offsetExists", 1, plain_has),
    method(STORAGE, "offsetGet", 1, plain_get),
    method(STORAGE, "offsetSet", 2, plain_set),
    method(STORAGE, "count", 0, plain_count),
    method(STORAGE, "valid", 0, plain_valid),
    method(STORAGE, "current", 0, plain_current),
    method(STORAGE, "key", 0, plain_position),
    method(STORAGE, "next", 0, plain_next),
    method(STORAGE, "rewind", 0, plain_rewind),
];

pub(super) fn register(m: &mut crate::Registry) {
    crate::register_helpers(
        m,
        &[
            ("__spl_storage_mutating", fn_mutating, 0, Some(0)),
            ("__spl_storage_attach", fn_attach, 3, Some(3)),
            ("__spl_storage_detach", fn_detach, 2, Some(2)),
            ("__spl_storage_has", fn_has, 2, Some(2)),
            ("__spl_storage_get", fn_get, 2, Some(2)),
            ("__spl_storage_step", fn_step, 2, Some(2)),
        ],
    );
}
