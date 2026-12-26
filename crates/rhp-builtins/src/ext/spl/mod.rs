//! A slice of the `SPL` extension: the autoload registry
//! (`spl_autoload_register` and friends). The callables live on the [`Host`]
//! (the VM), which invokes them when a class reference fails to resolve.

mod array;
mod dllist;
mod fixedarray;

pub(crate) use array::prop_exists as array_prop_exists;

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, ObjectData, ObjectHandle, PhpArray, PhpStr, Value};

use crate::zend::object_handlers::{
    is_true, ClassHandlers, CloneObj, DimType, DimensionHandlers, FreeOrder, ObjectHandlers,
};
use crate::zend::zpp::{bool_param, zval_value_name};
use crate::{Host, Thrown};

/// `SplObjectStorage`'s spl_object_storage_compare_objects.
static SPL_OBJECT_STORAGE_HANDLERS: ObjectHandlers = ObjectHandlers {
    compare: Some(spl_object_storage_compare_objects),
    clone_obj: CloneObj::Custom(spl_object_storage_clone),
    unset_dimension: Some(spl_object_storage_unset_dimension),
    free_order: FreeOrder::ObjectThenInfo,
    ..ObjectHandlers::STD
};

/// spl_object_storage_unset_dimension, which unlike offsetUnset() leaves the
/// position alone.
fn spl_object_storage_unset_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: &Value,
) -> Result<bool, Thrown> {
    let it = deref(offset);
    if !matches!(it, Value::Object(_) | Value::Closure(_)) {
        return Ok(false);
    }
    host.call_method(h, b"__unset_dimension", vec![it])
        .map(|r| conv::to_bool(&r))
}

/// spl_object_storage_new_ex's clone attaches the elements one by one, which
/// a running getHash() prohibits.
fn spl_object_storage_clone(
    host: &mut dyn Host,
    src: &ObjectHandle,
    _dst: &ObjectHandle,
) -> Result<(), Thrown> {
    if storage_is_empty(src, "\0SplObjectStorage\0__o") {
        return Ok(());
    }
    refuse_in_get_hash(host)
}

fn storage_is_empty(h: &ObjectHandle, slot: &str) -> bool {
    match h.borrow().props().get(&PhpStr::from(slot)).map(deref) {
        Some(Value::Array(a)) => a.is_empty(),
        _ => true,
    }
}

/// spl_handler_MultipleIterator
static MULTIPLE_ITERATOR_HANDLERS: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::Custom(multiple_iterator_clone),
    dimension: Some(&DimensionHandlers {
        read: multiple_iterator_read_dimension,
        write: multiple_iterator_write_dimension,
        has: multiple_iterator_has_dimension,
        unset: multiple_iterator_unset_dimension,
    }),
    ..ObjectHandlers::STD
};

/// spl_object_storage_clone
fn multiple_iterator_clone(
    host: &mut dyn Host,
    src: &ObjectHandle,
    _dst: &ObjectHandle,
) -> Result<(), Thrown> {
    if storage_is_empty(src, "\0MultipleIterator\0__its") {
        return Ok(());
    }
    refuse_in_get_hash(host)
}

/// spl_object_storage_is_mutating_within_get_hash_call
fn refuse_in_get_hash(host: &mut dyn Host) -> Result<(), Thrown> {
    host.call_callable(&Value::str("SplObjectStorage::__mutating"), &[])
        .map(drop)
}

/// An offset that the dimension handlers of spl_observer.c answer: an
/// object, unless the flag `overridden` (SOS_OVERRIDDEN_*) is set. `None`
/// is zend_std_*_dimension's.
fn storage_offset(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    overridden: i64,
) -> Result<Option<Value>, Thrown> {
    let it = offset
        .map(deref)
        .filter(|v| matches!(v, Value::Object(_) | Value::Closure(_)));
    if it.is_some() {
        let r = host.call_method(h, b"__overridden", vec![Value::Int(overridden)])?;
        if conv::to_bool(&r) {
            return Ok(None);
        }
    }
    Ok(it)
}

/// zend_std_*_dimension: the ArrayAccess method `name` of a subclass that
/// has them.
fn array_access(
    host: &mut dyn Host,
    h: &ObjectHandle,
    name: &str,
    args: Vec<Value>,
) -> Result<Value, Thrown> {
    let class = h.borrow().class;
    let implements = host
        .class_relations(class)
        .is_some_and(|(_, interfaces, _)| {
            interfaces
                .iter()
                .any(|i| i.eq_ignore_ascii_case(b"ArrayAccess"))
        });
    if !implements {
        let class = host.class_name(class).unwrap_or_default();
        return Err(Thrown::error(
            "Error",
            format!(
                "Cannot use object of type {} as array",
                rhp_values::text::lossless(&class)
            ),
        ));
    }
    host.call_method(h, name.as_bytes(), args)
}

fn dimension_arg(offset: Option<&Value>) -> Value {
    offset.map_or(Value::Null, deref)
}

/// The info stored with an iterator, `None` when it is not attached.
fn multiple_iterator_info(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Value,
) -> Result<Option<Value>, Thrown> {
    match host.call_method(h, b"__info", vec![offset])? {
        Value::Array(a) => Ok(a.values().next().map(deref)),
        _ => Ok(None),
    }
}

/// spl_object_storage_read_dimension
fn multiple_iterator_read_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    ty: DimType,
) -> Result<Option<Value>, Thrown> {
    let Some(it) = storage_offset(host, h, offset, 1)? else {
        let key = dimension_arg(offset);
        if ty == DimType::Is {
            let set = array_access(host, h, "offsetexists", vec![key.clone()])?;
            if !is_true(host, &set)? {
                return Ok(None);
            }
        }
        return array_access(host, h, "offsetget", vec![key]).map(Some);
    };
    match multiple_iterator_info(host, h, it)? {
        None if ty != DimType::Is => Err(Thrown::error(
            "UnexpectedValueException",
            "Object not found",
        )),
        info => Ok(info),
    }
}

/// spl_multiple_iterator_write_dimension
fn multiple_iterator_write_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: Option<&Value>,
    value: Value,
) -> Result<(), Thrown> {
    refuse_in_get_hash(host)?;
    let value = deref(&value);
    match storage_offset(host, h, offset, 2)? {
        Some(it) => host.call_method(h, b"__attach", vec![it, value]),
        None => array_access(host, h, "offsetset", vec![dimension_arg(offset), value]),
    }
    .map(drop)
}

/// spl_object_storage_has_dimension: isset() is true for a null info too.
fn multiple_iterator_has_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: &Value,
    check_empty: bool,
) -> Result<bool, Thrown> {
    let Some(it) = storage_offset(host, h, Some(offset), 1)? else {
        let key = deref(offset);
        let set = array_access(host, h, "offsetexists", vec![key.clone()])?;
        if !is_true(host, &set)? || !check_empty {
            return is_true(host, &set);
        }
        let v = array_access(host, h, "offsetget", vec![key])?;
        return is_true(host, &v);
    };
    match multiple_iterator_info(host, h, it)? {
        Some(info) if check_empty => is_true(host, &info),
        info => Ok(info.is_some()),
    }
}

/// spl_object_storage_unset_dimension
fn multiple_iterator_unset_dimension(
    host: &mut dyn Host,
    h: &ObjectHandle,
    offset: &Value,
) -> Result<(), Thrown> {
    refuse_in_get_hash(host)?;
    match storage_offset(host, h, Some(offset), 4)? {
        Some(it) => host.call_method(h, b"__detach", vec![it]),
        None => array_access(host, h, "offsetunset", vec![deref(offset)]),
    }
    .map(drop)
}

/// spl_handlers_rec_it_it, and spl_recursive_it_get_iterator.
static RECURSIVE_IT_HANDLERS: ObjectHandlers = ObjectHandlers {
    get_iterator: Some(recursive_it_get_iterator),
    iterator_made: Some(recursive_it_iterator),
    method_check: Some(recursive_it_method_check),
    frameless_foreach: true,
    ..ObjectHandlers::UNCLONEABLE
};

/// spl_recursive_it_dtor, for the object that stands for foreach's or
/// another iterator's `zend_object_iterator`: when that is freed, a
/// RecursiveIteratorIterator goes back to its first level.
struct RecursiveItIterator(Weak<RefCell<ObjectData>>);

impl Drop for RecursiveItIterator {
    fn drop(&mut self) {
        let Some(h) = self.0.upgrade() else {
            return;
        };
        let level = PhpStr::from("__level");
        let own = |n: &str| PhpStr::from(format!("\0RecursiveIteratorIterator\0{n}").as_str());
        let depth = match h.try_borrow() {
            Ok(b) => b.props().get(&level).map_or(0, conv::to_int),
            Err(_) => 0,
        };
        for l in (1..=depth).rev() {
            for slot in [PhpStr::from("__its"), own("__st"), own("__cc")] {
                let old = match h.borrow_mut().props_mut().get_mut(&slot) {
                    Some(Value::Array(a)) => a.make_mut().remove(&ArrayKey::Int(l)),
                    _ => None,
                };
                // (freed with nothing borrowed)
                drop(old);
            }
        }
        if depth > 0 {
            if let Some(v) = h.borrow_mut().props_mut().get_mut(&level) {
                *v = Value::Int(0);
            }
        }
    }
}

fn recursive_it_iterator(h: &ObjectHandle, iterator: &ObjectHandle) {
    let dtor = RecursiveItIterator(Rc::downgrade(h));
    crate::zend::object_handlers::set_payload(iterator, Rc::new(dtor));
}

/// `__spl_iterator_dtor($iterator)`: an object to hold as long as php holds
/// the iterator that `get_iterator` made for the RecursiveIteratorIterator;
/// null for a class whose own methods are the iterator.
fn fn_iterator_dtor(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(h) = args
        .first()
        .and_then(crate::zend::object_handlers::object_of)
    else {
        return Ok(Value::Null);
    };
    let class = host.class_name(h.borrow().class).unwrap_or_default();
    if class != b"RecursiveIteratorIterator" {
        for m in ["rewind", "valid", "key", "current", "next"] {
            let mut c = PhpArray::with_capacity(2);
            c.push(Value::str(class.clone()));
            c.push(Value::str(m));
            let scope = match host.reflect_op(b"fn", &[Value::Array(c)])? {
                Value::Array(a) => a.get(&ArrayKey::from_bytes(b"class")).map(deref),
                _ => None,
            };
            let scope = scope.map(|v| conv::to_string_bytes(&v)).unwrap_or_default();
            if scope != b"RecursiveIteratorIterator" {
                return Ok(Value::Null);
            }
        }
    }
    let Some(Value::Object(it)) = host.instantiate(b"InternalIterator", Vec::new()) else {
        return Ok(Value::Null);
    };
    recursive_it_iterator(&h, &it);
    Ok(Value::Object(it))
}

fn no_foreach_by_reference(by_ref: bool) -> Result<(), Thrown> {
    if by_ref {
        return Err(Thrown::error(
            "Error",
            "An iterator cannot be used with foreach by reference",
        ));
    }
    Ok(())
}

/// The checks only: the prelude's methods are the iterator's funcs.
fn recursive_it_get_iterator(
    _: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    no_foreach_by_reference(by_ref)?;
    if !recursive_it_ready(h) {
        return Err(Thrown::error("Error", "Object is not initialized"));
    }
    Ok(h.clone())
}

/// spl_recursive_it_get_method
fn recursive_it_method_check(host: &dyn Host, h: &ObjectHandle) -> Result<(), Thrown> {
    if recursive_it_ready(h) {
        return Ok(());
    }
    let class = host.class_name(h.borrow().class).unwrap_or_default();
    Err(Thrown::error(
        "Error",
        format!(
            "The {} instance wasn't initialized properly",
            rhp_values::text::lossless(&class)
        ),
    ))
}

/// spl_filesystem_object_check_handlers
static FILE_CHECK_HANDLERS: ObjectHandlers = ObjectHandlers {
    method_check: Some(filesystem_method_check),
    ..ObjectHandlers::UNCLONEABLE
};

/// The same for GlobIterator, with its foreach.
static GLOB_HANDLERS: ObjectHandlers = ObjectHandlers {
    get_iterator: Some(filesystem_get_iterator),
    method_check: Some(filesystem_method_check),
    ..ObjectHandlers::UNCLONEABLE
};

static DIRECTORY_HANDLERS: ObjectHandlers = ObjectHandlers {
    get_iterator: Some(filesystem_get_iterator),
    ..ObjectHandlers::STD
};

/// spl_filesystem_dir_get_iterator, spl_filesystem_tree_get_iterator: an
/// object whose constructor did not run has no entry, where its methods
/// throw.
fn filesystem_get_iterator(
    host: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    no_foreach_by_reference(by_ref)?;
    if filesystem_ready(h) {
        return Ok(h.clone());
    }
    crate::zend::internal_iterator::create(host, Box::new(NoEntries))
}

struct NoEntries;

impl crate::zend::internal_iterator::IteratorFuncs for NoEntries {
    fn valid(&self, _: &mut dyn Host) -> Result<bool, Thrown> {
        Ok(false)
    }
    fn current(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(None)
    }
    fn key(&self, _: &mut dyn Host) -> Result<Option<Value>, Thrown> {
        Ok(None)
    }
    fn move_forward(&self, _: &mut dyn Host) -> Result<(), Thrown> {
        Ok(())
    }
    fn rewind(&self, _: &mut dyn Host) -> Result<(), Thrown> {
        Ok(())
    }
}

/// Whether the constructor of the SplFileInfo `h` ran.
fn filesystem_ready(h: &ObjectHandle) -> bool {
    let path = PhpStr::from("__path");
    let b = h.borrow();
    !matches!(b.props().get(&path).map(deref), None | Some(Value::Null))
}

/// spl_filesystem_object_get_method_check
fn filesystem_method_check(_: &dyn Host, h: &ObjectHandle) -> Result<(), Thrown> {
    if !filesystem_ready(h) {
        return Err(Thrown::error(
            "Error",
            "The parent constructor was not called: the object is in an invalid state",
        ));
    }
    Ok(())
}

fn recursive_it_ready(h: &ObjectHandle) -> bool {
    let its = PhpStr::from("__its");
    let b = h.borrow();
    matches!(b.props().get(&its).map(deref), Some(Value::Array(_)))
}

/// RecursiveTreeIterator iterates through its methods.
static RECURSIVE_TREE_HANDLERS: ObjectHandlers = ObjectHandlers {
    get_iterator: Some(recursive_tree_get_iterator),
    method_check: Some(recursive_it_method_check),
    ..ObjectHandlers::UNCLONEABLE
};

fn recursive_tree_get_iterator(
    _: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    no_foreach_by_reference(by_ref)?;
    if !recursive_it_ready(h) {
        return Err(Thrown::error(
            "Error",
            "The object is in an invalid state as the parent constructor was not called",
        ));
    }
    Ok(h.clone())
}

/// spl_heap_get_iterator, spl_pqueue_get_iterator.
static HEAP_HANDLERS: ObjectHandlers = ObjectHandlers {
    get_iterator: Some(heap_get_iterator),
    frameless_foreach: true,
    ..ObjectHandlers::STD
};

/// Its `get_current_data` refuses a corrupted heap, which `current()` does
/// not; `next()` finds one that is corrupted later.
fn heap_get_iterator(
    _: &mut dyn Host,
    h: &ObjectHandle,
    by_ref: bool,
) -> Result<ObjectHandle, Thrown> {
    no_foreach_by_reference(by_ref)?;
    let slot = |n: &str| {
        let b = h.borrow();
        ["SplHeap", "SplPriorityQueue"]
            .iter()
            .find_map(|c| {
                b.props()
                    .get(&PhpStr::from(format!("\0{c}\0{n}").as_str()))
                    .map(deref)
            })
            .unwrap_or(Value::Null)
    };
    if conv::to_bool(&slot("__corrupt")) && conv::to_int(&slot("__n")) > 0 {
        return Err(Thrown::error(
            "RuntimeException",
            "Heap is corrupted, heap properties are no longer ensured.",
        ));
    }
    Ok(h.clone())
}

pub(crate) static CLASSES: &[ClassHandlers] = &[
    ClassHandlers {
        class: "SplDoublyLinkedList",
        handlers: &dllist::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "SplObjectStorage",
        handlers: &SPL_OBJECT_STORAGE_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "MultipleIterator",
        handlers: &MULTIPLE_ITERATOR_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "SplFixedArray",
        handlers: &fixedarray::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ArrayObject",
        handlers: &array::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ArrayIterator",
        handlers: &array::HANDLERS,
        create_object: true,
    },
    // spl_handlers_dual_it, spl_handlers_rec_it_it
    ClassHandlers {
        class: "IteratorIterator",
        handlers: &ObjectHandlers::UNCLONEABLE,
        create_object: true,
    },
    ClassHandlers {
        class: "RecursiveIteratorIterator",
        handlers: &RECURSIVE_IT_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "RecursiveTreeIterator",
        handlers: &RECURSIVE_TREE_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "SplHeap",
        handlers: &HEAP_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "SplPriorityQueue",
        handlers: &HEAP_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "DirectoryIterator",
        handlers: &DIRECTORY_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "GlobIterator",
        handlers: &GLOB_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "SplFileObject",
        handlers: &FILE_CHECK_HANDLERS,
        create_object: true,
    },
];

/// spl_object_storage_compare_objects: two plain SplObjectStorage objects
/// compare their storage as zend_hash_compare (unordered): the counts, then
/// each object's info against the other's; a subclass is uncomparable.
fn spl_object_storage_compare_objects(
    host: &mut dyn Host,
    a: &Value,
    b: &Value,
) -> Result<Option<i32>, Thrown> {
    // ZEND_COMPARE_OBJECTS_FALLBACK
    if !crate::zend::object_handlers::has_handlers(host, a, &SPL_OBJECT_STORAGE_HANDLERS)
        || !crate::zend::object_handlers::has_handlers(host, b, &SPL_OBJECT_STORAGE_HANDLERS)
    {
        return Ok(None);
    }
    let (Value::Object(x), Value::Object(y)) = (a, b) else {
        return Ok(None);
    };
    let plain = |h: &ObjectHandle| {
        host.class_name(h.borrow().class)
            .is_some_and(|n| n == b"SplObjectStorage")
    };
    if !plain(x) || !plain(y) {
        return Ok(Some(1));
    }
    let info = |h: &ObjectHandle| match h
        .borrow()
        .props()
        .get(&PhpStr::from("\0SplObjectStorage\0__v"))
        .map(deref)
    {
        Some(Value::Array(a)) => a,
        _ => PhpArray::new(),
    };
    let (s1, s2) = (info(x), info(y));
    if s1.len() != s2.len() {
        return Ok(Some(if s1.len() > s2.len() { 1 } else { -1 }));
    }
    for (k, v) in s1.iter() {
        let Some(w) = s2.get(&k) else {
            return Ok(Some(1));
        };
        match crate::host::host_compare(host, v, w)? {
            std::cmp::Ordering::Equal => {}
            std::cmp::Ordering::Less => return Ok(Some(-1)),
            std::cmp::Ordering::Greater => return Ok(Some(1)),
        }
    }
    Ok(Some(0))
}

/// `spl_autoload_register(?callable $callback = null, bool $throw = true, bool $prepend = false): bool`
fn fn_spl_autoload_register(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    if args.get(1).is_some_and(|v| !conv::to_bool(&deref(v))) {
        host.emit_diagnostic(
            crate::E_NOTICE,
            b"spl_autoload_register(): Argument #2 ($do_throw) has been ignored, spl_autoload_register() will always throw",
        )?;
    }
    let prepend = args
        .get(2)
        .map(|v| conv::to_bool(&deref(v)))
        .unwrap_or(false);
    match args.first().map(deref) {
        // No callback: the default autoloader, spl_autoload().
        None | Some(Value::Null) => {
            host.register_autoloader(&Value::str(b"spl_autoload".to_vec()), prepend)?;
            Ok(Value::Bool(true))
        }
        Some(cb) => {
            if !host.is_callable_value(&cb) {
                return Err(Thrown::error(
                    "TypeError",
                    "spl_autoload_register(): Argument #1 ($callback) must be a valid callback",
                ));
            }
            host.register_autoloader(&args[0], prepend)?;
            Ok(Value::Bool(true))
        }
    }
}

/// `spl_autoload_unregister(callable $callback): bool`: removes the
/// registered callable equal to `$callback` (autoload_func_info_equals).
fn fn_spl_autoload_unregister(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Bool(host.unregister_autoloader(&args[0])?))
}

/// `spl_autoload_functions(): array`
fn fn_spl_autoload_functions(host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let mut a = PhpArray::new();
    for cb in host.autoload_functions() {
        a.push(cb);
    }
    Ok(Value::Array(a))
}

/// `spl_autoload_call(string $class): void`
fn fn_spl_autoload_call(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let name = conv::to_string_bytes(&deref(&args[0]));
    host.autoload_call(&name)?;
    Ok(Value::Null)
}

/// `spl_object_id(object $obj): int` — the object's per-run handle id.
fn fn_spl_object_id(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let v = deref(&args[0]);
    match rhp_values::object_id(&v) {
        Some(id) => Ok(Value::Int(id as i64)),
        None => Err(Thrown::type_error(format!(
            "spl_object_id(): Argument #1 ($object) must be of type object, {} given",
            zval_value_name(host, &v)
        ))),
    }
}

/// `__spl_not_array($fn, $array)`: zpp's error for an `A` parameter, the
/// first, that got neither an array nor an object.
fn fn_spl_not_array(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let func = conv::to_string_bytes(&deref(&args[0]));
    Err(Thrown::type_error(format!(
        "{}(): Argument #1 ($array) must be of type array, {} given",
        rhp_values::text::lossless(&func),
        crate::zval_value_name(host, &deref(&args[1]))
    )))
}

/// `__spl_deprecated($message)`: an E_DEPRECATED raised on behalf of an SPL
/// prelude method (php's `#[\Deprecated]` methods / zend_error notices).
fn fn_spl_deprecated(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let msg = conv::to_string_bytes(&deref(&args[0]));
    host.emit_diagnostic(crate::E_DEPRECATED, &msg)?;
    Ok(Value::Null)
}

/// `__spl_warning($message)`: an E_WARNING of an SPL prelude method.
fn fn_spl_warning(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    host.emit_diagnostic(crate::E_WARNING, &conv::to_string_bytes(&deref(&args[0])))?;
    Ok(Value::Null)
}

/// `__spl_user_props($object)`: the object's properties by mangled name,
/// without the engine slots of SPL prelude classes (for `__debugInfo`).
/// SplFileInfo::getRealPath's VCWD_REALPATH: no open_basedir check.
fn fn_spl_realpath(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let p = rhp_values::conv::to_string_bytes(&deref(&args[0]));
    Ok(crate::zend::virtual_cwd::realpath(&p).map_or(Value::Bool(false), Value::str))
}

/// `__spl_path_arg($fn, $name, $path, $num = 1)`: zpp's `P` for the argument
/// `$num` of a method.
fn fn_spl_path_arg(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let arg = |i: usize| conv::to_string_bytes(&deref(&args[i]));
    if arg(2).contains(&0) {
        let num = args.get(3).map_or(1, |n| conv::to_int(&deref(n)));
        return Err(Thrown::error(
            "ValueError",
            format!(
                "{}(): Argument #{num} (${}) must not contain any null bytes",
                rhp_values::text::lossless(&arg(0)),
                rhp_values::text::lossless(&arg(1))
            ),
        ));
    }
    Ok(Value::Null)
}

/// `__spl_readlink($path)`: SplFileInfo::getLinkTarget().
fn fn_spl_readlink(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = conv::to_string_bytes(&deref(&args[0]));
    match std::fs::read_link(crate::zend::virtual_cwd::os_path(&path)) {
        Ok(p) => Ok(Value::str(p.into_os_string().into_encoded_bytes())),
        Err(e) => Err(Thrown::error(
            "RuntimeException",
            format!(
                "Unable to read link {}, error: {}",
                rhp_values::text::lossless(&path),
                crate::main::streams::strerror(e.raw_os_error().unwrap_or(0))
            ),
        )),
    }
}

/// `__spl_fopen($fn, $filename, $mode, $useIncludePath, $context)`:
/// spl_filesystem_file_open, its messages naming `$fn`.
fn fn_spl_fopen(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = conv::to_string_bytes(&deref(&args[0]));
    let fname = String::from_utf8_lossy(&fname).into_owned();
    let path = deref(&args[1]);
    let eh = crate::diag::replace_error_handling_throw("RuntimeException");
    let is_dir = crate::ext::standard::filestat::is_dir_as(host, &fname, &path);
    if is_dir? {
        return Err(Thrown::error(
            "LogicException",
            "Cannot use SplFileObject with directories",
        ));
    }
    // (a null $context is the default one)
    let last = if matches!(deref(&args[4]), Value::Null) {
        4
    } else {
        5
    };
    let r = crate::ext::standard::file::fopen_as(host, &fname, &args[1..last]);
    drop(eh);
    match r? {
        Value::Bool(false) if !host.has_pending_throw() => Err(Thrown::error(
            "RuntimeException",
            format!(
                "Cannot open file '{}'",
                rhp_values::text::lossless(&conv::to_string_bytes(&path))
            ),
        )),
        v => Ok(v),
    }
}

/// `__spl_no_fclose($stream)`: PHP_STREAM_FLAG_NO_FCLOSE; the stream.
fn fn_spl_no_fclose(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let stream = deref(&args[0]);
    host.stream_no_fclose(&stream, true);
    Ok(stream)
}

/// `__spl_scandir($fn, $directory)`: spl_filesystem_dir_open's entries.
fn fn_spl_scandir(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let fname = conv::to_string_bytes(&deref(&args[0]));
    let fname = String::from_utf8_lossy(&fname).into_owned();
    let path = conv::to_string_bytes(&deref(&args[1]));
    let ctx = host.default_stream_context();
    let eh = crate::diag::replace_error_handling_throw("UnexpectedValueException");
    let r = crate::ext::standard::dir::scandir_names(host, &fname, &path, Some(ctx));
    drop(eh);
    match r? {
        Some(names) => {
            let mut a = PhpArray::new();
            for n in names {
                a.push(Value::str(n));
            }
            Ok(Value::Array(a))
        }
        None if host.has_pending_throw() => Ok(Value::Array(PhpArray::new())),
        None => Err(Thrown::error(
            "UnexpectedValueException",
            format!(
                "Failed to open directory \"{}\"",
                rhp_values::text::lossless(&path)
            ),
        )),
    }
}

fn fn_spl_user_props(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    match deref(&args[0]) {
        Value::Object(h) => {
            // A property table's keys are all strings ("7" too).
            let mut a = rhp_values::PhpArray::new();
            for (k, v) in host.object_props_dup(&h).iter() {
                let k = match k {
                    ArrayKey::Int(n) => PhpStr::from(n.to_string().as_str()),
                    ArrayKey::Str(s) => s.clone(),
                };
                a.insert(ArrayKey::Str(k), v.clone());
            }
            Ok(Value::Array(a))
        }
        _ => Ok(Value::Array(rhp_values::PhpArray::new())),
    }
}

/// `spl_object_hash(object $obj): string`: the handle as 16 hex digits,
/// then 16 zeros (php_spl_object_hash).
fn fn_spl_object_hash(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let v = deref(&args[0]);
    match rhp_values::object_id(&v) {
        Some(id) => Ok(Value::str(
            format!("{id:016x}0000000000000000").into_bytes(),
        )),
        None => Err(Thrown::type_error(format!(
            "spl_object_hash(): Argument #1 ($object) must be of type object, {} given",
            zval_value_name(host, &v)
        ))),
    }
}

/// SPL_LIST_CLASSES, in php's order.
const SPL_CLASSES: &[&str] = &[
    "AppendIterator",
    "ArrayIterator",
    "ArrayObject",
    "BadFunctionCallException",
    "BadMethodCallException",
    "CachingIterator",
    "CallbackFilterIterator",
    "DirectoryIterator",
    "DomainException",
    "EmptyIterator",
    "FilesystemIterator",
    "FilterIterator",
    "GlobIterator",
    "InfiniteIterator",
    "InvalidArgumentException",
    "IteratorIterator",
    "LengthException",
    "LimitIterator",
    "LogicException",
    "MultipleIterator",
    "NoRewindIterator",
    "OuterIterator",
    "OutOfBoundsException",
    "OutOfRangeException",
    "OverflowException",
    "ParentIterator",
    "RangeException",
    "RecursiveArrayIterator",
    "RecursiveCachingIterator",
    "RecursiveCallbackFilterIterator",
    "RecursiveDirectoryIterator",
    "RecursiveFilterIterator",
    "RecursiveIterator",
    "RecursiveIteratorIterator",
    "RecursiveRegexIterator",
    "RecursiveTreeIterator",
    "RegexIterator",
    "RuntimeException",
    "SeekableIterator",
    "SplDoublyLinkedList",
    "SplFileInfo",
    "SplFileObject",
    "SplFixedArray",
    "SplHeap",
    "SplMinHeap",
    "SplMaxHeap",
    "SplObjectStorage",
    "SplObserver",
    "SplPriorityQueue",
    "SplQueue",
    "SplStack",
    "SplSubject",
    "SplTempFileObject",
    "UnderflowException",
    "UnexpectedValueException",
];

/// The interfaces and the classes of [`SPL_CLASSES`], as phpinfo() lists
/// them.
pub(crate) fn class_lists() -> (Vec<&'static str>, Vec<&'static str>) {
    SPL_CLASSES.iter().partition(|n| {
        matches!(
            **n,
            "OuterIterator"
                | "RecursiveIterator"
                | "SeekableIterator"
                | "SplObserver"
                | "SplSubject"
        )
    })
}

/// `spl_classes(): array`: the names of SPL's classes and interfaces, by
/// name.
fn fn_spl_classes(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let mut out = PhpArray::new();
    for n in SPL_CLASSES {
        out.insert(ArrayKey::Str(PhpStr::from(*n)), Value::str(*n));
    }
    Ok(Value::Array(out))
}

/// `__spl_class_arg($fn, $n, $name, $base, $nullable, $class)`: zpp's `C`
/// for a prelude method: the name of the class (autoloaded), which derives
/// from `$base` unless that is "".
fn fn_spl_class_arg(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let arg = |i: usize| conv::to_string_bytes(&deref(&args[i]));
    let base = arg(3);
    let given = deref(&args[5]);
    let or_null = if conv::to_bool(&deref(&args[4])) {
        " or null"
    } else {
        ""
    };
    // Only a string or (in weak mode) a Stringable object names a class.
    let class = match &given {
        Value::Str(s) => Some(s.as_bytes().to_vec()),
        Value::Object(_) if !host.caller_strict_types() => {
            crate::zend::object_handlers::to_string(host, &given)?
        }
        _ => None,
    };
    let Some(class) = class else {
        return Err(Thrown::type_error(format!(
            "{}(): Argument #{} (${}) must be a valid class name{or_null}, {} given",
            rhp_values::text::lossless(&arg(0)),
            rhp_values::text::lossless(&arg(1)),
            rhp_values::text::lossless(&arg(2)),
            zval_value_name(host, &given)
        )));
    };
    if let Some(id) = host.resolve_class_autoload(&class)? {
        let name = host.class_name(id).unwrap_or_default();
        if base.is_empty() || host.reflect_is_a(&name, &base) {
            return Ok(Value::str(name));
        }
    }
    let mut msg = arg(0);
    msg.extend_from_slice(b"(): Argument #");
    msg.extend_from_slice(&arg(1));
    msg.extend_from_slice(b" ($");
    msg.extend_from_slice(&arg(2));
    msg.extend_from_slice(b") must be a ");
    if base.is_empty() {
        msg.extend_from_slice(b"valid class name");
    } else {
        msg.extend_from_slice(b"class name derived from ");
        msg.extend_from_slice(&base);
    }
    msg.extend_from_slice(or_null.as_bytes());
    msg.extend_from_slice(b", \"");
    // zend_parse_arg_impl's 'C' formats its error with `%s`, so a NUL in the
    // name ends it (without a base only the name is cut); Z_PARAM_CLASS,
    // which only setIteratorClass() uses, keeps the whole name.
    let nul = class
        .iter()
        .position(|&b| b == 0)
        .filter(|_| arg(0) != b"ArrayObject::setIteratorClass");
    msg.extend_from_slice(&class[..nul.unwrap_or(class.len())]);
    if nul.is_none() || base.is_empty() {
        msg.extend_from_slice(b"\" given");
    }
    Err(Thrown::Error {
        class: "TypeError",
        message: rhp_values::text::lossless(&msg).into_owned(),
    })
}

/// `__spl_fgetcsv($stream, $line, $separator, $enclosure, $escape)`:
/// spl_filesystem_file_read_csv's php_fgetcsv, which reads on from the
/// stream while an enclosure is open.
fn fn_spl_fgetcsv(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let stream = deref(&args[0]);
    let bytes = |i: usize| conv::to_string_bytes(&deref(&args[i]));
    let ch = |i: usize| bytes(i).first().copied();
    let mut next = || host.stream_gets(&stream);
    Ok(crate::ext::standard::file::csv_record(
        crate::ext::standard::file::php_fgetcsv(
            bytes(1),
            ch(2).unwrap_or(b','),
            ch(3).unwrap_or(b'"'),
            ch(4),
            Some(&mut next),
        ),
    ))
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("spl_autoload_register", fn_spl_autoload_register),
            ("spl_autoload_unregister", fn_spl_autoload_unregister),
            ("spl_autoload_functions", fn_spl_autoload_functions),
            ("spl_classes", fn_spl_classes),
            ("spl_autoload_call", fn_spl_autoload_call),
            ("spl_object_id", fn_spl_object_id),
            ("spl_object_hash", fn_spl_object_hash),
            ("iterator_to_array", fn_iterator_to_array),
            ("class_implements", fn_class_implements),
            ("class_parents", fn_class_parents),
            ("class_uses", fn_class_uses),
        ],
    );
    crate::register_helpers(
        m,
        &[
            ("__spl_deprecated", fn_spl_deprecated, 1, Some(1)),
            ("__spl_iterator_dtor", fn_iterator_dtor, 1, Some(1)),
            ("__spl_warning", fn_spl_warning, 1, Some(1)),
            ("__spl_not_array", fn_spl_not_array, 2, Some(2)),
            ("__spl_user_props", fn_spl_user_props, 1, Some(1)),
            ("__spl_class_arg", fn_spl_class_arg, 6, Some(6)),
            ("__spl_fgetcsv", fn_spl_fgetcsv, 5, Some(5)),
            ("__spl_realpath", fn_spl_realpath, 1, Some(1)),
            ("__spl_path_arg", fn_spl_path_arg, 3, Some(4)),
            ("__spl_readlink", fn_spl_readlink, 1, Some(1)),
            ("__spl_fopen", fn_spl_fopen, 5, Some(5)),
            ("__spl_no_fclose", fn_spl_no_fclose, 1, Some(1)),
            ("__spl_scandir", fn_spl_scandir, 2, Some(2)),
            ("__spl_fcc", fn_spl_fcc, 1, Some(1)),
        ],
    );
    array::register(m);
    fixedarray::register(m);
}

/// `__spl_fcc($callable)`: a callable checked by a `ZPP_CALLABLE` parameter,
/// kept as php keeps its fcc: a name resolved in the caller's scope (`self`,
/// a private method) still calls the same function from another scope.
fn fn_spl_fcc(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let v = args[0].clone();
    Ok(match v {
        Value::Str(_) | Value::Array(_) => host.wrap_callable(v),
        v => v,
    })
}

/// SPL's classes in PHP source:
/// - prelude.php: the core data-structure classes (ArrayIterator and
///   friends), backed by a plain array.
/// - files.php: the filesystem classes (php-src `ext/spl/spl_directory.c`):
///   `SplFileInfo`, `DirectoryIterator`, `FilesystemIterator`,
///   `RecursiveDirectoryIterator`, `GlobIterator`, `SplFileObject` and
///   `SplTempFileObject`. Directory entries come in readdir order (php reads
///   the directory stream lazily, unsorted).
/// - iterators.php: the iterators and data structures (php-src
///   `ext/spl/spl_iterators.c`, `spl_heap.c`, `spl_observer.c`).
///   `RecursiveIteratorIterator` is a port of php's lazy per-level state
///   machine (RS_START / RS_TEST / RS_SELF / RS_CHILD / RS_NEXT, with the
///   overridable hooks); the heaps use php's exact sift-up / sift-down so
///   equal elements come out in php's order.
pub const PRELUDE_PHP: &str = concat!(
    include_str!("prelude.php"),
    include_str!("files.php"),
    include_str!("iterators.php")
);

/// `iterator_to_array($iterable, $preserve_keys = true)`. Only a plain array is
/// supported here: driving a user `Iterator` / `Generator` is done by the VM, so
/// a non-array iterable is deferred-to-VM and yields a TypeError from this
/// builtin. For an array it is a (re-keyed when `!preserve_keys`) passthrough.
fn fn_iterator_to_array(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let preserve = args
        .get(1)
        .map(|v| conv::to_bool(&deref(v)))
        .unwrap_or(true);
    match deref(&args[0]) {
        Value::Array(a) => {
            if preserve {
                Ok(Value::Array(a))
            } else {
                let mut out = PhpArray::new();
                for v in a.values() {
                    out.push(v.clone());
                }
                Ok(Value::Array(out))
            }
        }
        _ => Err(Thrown::type_error(
            "iterator_to_array(): driving a non-array Traversable is handled by the VM, \
             not this builtin",
        )),
    }
}

/// (parents, interfaces, traits) as returned by `Host::class_relations`.
type Relations = (Vec<Vec<u8>>, Vec<Vec<u8>>, Vec<Vec<u8>>);

/// Shared argument handling for `class_implements`/`class_parents`/`class_uses`.
fn relation(
    host: &mut dyn Host,
    args: &[Value],
    func: &str,
    pick: fn(Relations) -> Vec<Vec<u8>>,
) -> Result<Value, Thrown> {
    let v = deref(&args[0]);
    let autoload = bool_param(host, args, 1, func, "autoload", true)?;
    let id = match &v {
        Value::Object(h) => Some(h.borrow().class),
        // A closure is an object of class Closure.
        Value::Closure(_) => host.resolve_class(b"Closure"),
        Value::Str(s) => {
            if autoload {
                host.resolve_class_autoload(s.as_bytes())?
            } else {
                host.resolve_class(s.as_bytes())
            }
        }
        other => {
            return Err(Thrown::type_error(format!(
                "{func}(): Argument #1 ($object_or_class) must be of type object|string, {} given",
                zval_value_name(host, other)
            )))
        }
    };
    let Some(id) = id else {
        // spl_find_ce_by_name
        let mut msg = format!("{func}(): Class ").into_bytes();
        msg.extend_from_slice(&conv::to_string_bytes(&v));
        msg.extend_from_slice(b" does not exist");
        if autoload {
            msg.extend_from_slice(b" and could not be loaded");
        }
        host.emit_diagnostic(crate::E_WARNING, &msg)?;
        return Ok(Value::Bool(false));
    };
    let Some(rel) = host.class_relations(id) else {
        return Ok(Value::Array(PhpArray::new()));
    };
    let mut out = PhpArray::new();
    for n in pick(rel) {
        out.insert(ArrayKey::from_bytes(&n), Value::str(n));
    }
    Ok(Value::Array(out))
}

fn fn_class_implements(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    relation(host, args, "class_implements", |r| r.1)
}

fn fn_class_parents(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    relation(host, args, "class_parents", |r| r.0)
}

fn fn_class_uses(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    relation(host, args, "class_uses", |r| r.2)
}
