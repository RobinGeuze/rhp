//! Object handlers for internal classes: the part of php's
//! `zend_object_handlers` rhp routes, registered by the extension that owns
//! the class and inherited by its subclasses. Native per-object state lives
//! in the object's payload ([`rhp_values::Payload`]). See
//! docs/design/object-handlers.md.

use std::rc::Rc;
use std::sync::OnceLock;

pub use rhp_values::ops::CastTarget;
use rhp_values::{conv, ObjectHandle, PhpArray, Thrown, Value};

use crate::Host;

/// What a property table is fetched for (php's `zend_prop_purpose`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PropPurpose {
    /// `var_dump`, `print_r` (php's default: the `__debugInfo()` result,
    /// else the properties).
    Debug,
    /// `(array)`.
    ArrayCast,
    /// `serialize` of an object without `__serialize` / `__sleep`.
    Serialize,
    /// `var_export`.
    VarExport,
    /// `json_encode` of an object that is not `JsonSerializable`.
    Json,
    /// `get_object_vars`.
    GetObjectVars,
}

/// The operator a `do_operation` handler is asked for (php's opcode). `-$x`
/// arrives as `Mul` by -1 and `++` / `--` as `Add` / `Sub` of 1, as php
/// compiles them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Shl,
    Shr,
    BitOr,
    BitAnd,
    BitXor,
    Concat,
    /// Unary: the second operand is `None`.
    BitNot,
}

/// `get_properties_for`: the table `purpose` sees, keyed as php's property
/// table is (mangled names, or integer keys), or `None` for the default view
/// (php's `zend_std_get_properties_for`).
pub type GetPropertiesFor =
    fn(&mut dyn Host, &ObjectHandle, PropPurpose) -> Result<Option<PhpArray>, Thrown>;

/// `clone_obj` beyond the default copy: runs after the properties were
/// copied into `dst` (which has no payload yet) and before `__clone`.
pub type CloneFn = fn(&mut dyn Host, &ObjectHandle, &ObjectHandle) -> Result<(), Thrown>;

/// `compare(op1, op2)`, called with the operands in order for the object
/// operand whose class registered it (op1 when both are objects).
/// `Ok(None)` is php's `zend_std_compare_objects` (what a handler that
/// starts with `ZEND_COMPARE_OBJECTS_FALLBACK` returns for a pair it does
/// not handle); an error is php's exception, which makes the comparison
/// uncomparable.
pub type CompareFn = fn(&mut dyn Host, &Value, &Value) -> Result<Option<i32>, Thrown>;

/// `do_operation(op, op1, op2)`. `Ok(None)` is FAILURE: the engine goes on
/// with its normal operator (casting the object with `cast_object`, or
/// raising php's operator error). An error is php's SUCCESS with an
/// exception set.
pub type DoOperationFn =
    fn(&mut dyn Host, Op, &Value, Option<&Value>) -> Result<Option<Value>, Thrown>;

/// `cast_object`: the converted value, or `Ok(None)` for FAILURE. A class
/// that registers one replaces php's default for every target, so it hands
/// the targets it does not convert to [`Host::std_cast_object`] (php's
/// `zend_std_cast_object_tostring`), as curl's and SimpleXML's do.
pub type CastFn = fn(&mut dyn Host, &ObjectHandle, CastTarget) -> Result<Option<Value>, Thrown>;

/// `dtor_obj` (once, with a host, before the object's `__destruct`) and
/// `free_obj_host` (once, with a host, after it).
pub type DtorFn = fn(&mut dyn Host, &ObjectHandle) -> Result<(), Thrown>;

/// `dtor_obj_after` (once, with a host, right after `__destruct`, if there
/// is one). The last argument: that threw, and the exception is pending.
pub type AfterDtorFn = fn(&mut dyn Host, &ObjectHandle, bool) -> Result<(), Thrown>;

/// The fetch a `read_dimension` serves (php's `BP_VAR_*`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DimType {
    /// A read (`$o[k]`).
    R,
    /// A quiet read (`$o[k] ?? …`): an absent element is no error.
    Is,
    /// Below a write (`$o[k][] = …`, `&$o[k]`).
    W,
    /// Below a read-modify-write (`$o[k]++`, `$o[k] .= …`).
    Rw,
    /// Below an unset (`unset($o[k][j])`).
    Unset,
}

/// php's dimension handlers (`read_dimension`, `write_dimension`,
/// `has_dimension`, `unset_dimension`) for a class that answers `$o[k]`
/// natively instead of through its `ArrayAccess` methods. An offset of
/// `None` is `$o[]`.
/// `read_dimension` (see [`DimensionHandlers::read`]).
pub type ReadDimFn =
    fn(&mut dyn Host, &ObjectHandle, Option<&Value>, DimType) -> Result<Option<Value>, Thrown>;

/// `write_dimension` (see [`DimensionHandlers::write`]).
pub type WriteDimFn = fn(&mut dyn Host, &ObjectHandle, Option<&Value>, Value) -> Result<(), Thrown>;

pub struct DimensionHandlers {
    /// The element: `R`/`Is`/`Unset` a copy (`Is`: `None` when absent),
    /// `W`/`Rw` the element's own slot as a `Value::Ref` that writes go
    /// through (php's `ZVAL_MAKE_REF` on the stored zval).
    pub read: ReadDimFn,
    /// Store the value (a `Value::Ref` is stored as the reference: `=&`).
    pub write: WriteDimFn,
    /// `isset` (`false`) or `!empty` (`true`, php's `check_empty`).
    pub has: fn(&mut dyn Host, &ObjectHandle, &Value, bool) -> Result<bool, Thrown>,
    pub unset: fn(&mut dyn Host, &ObjectHandle, &Value) -> Result<(), Thrown>,
}

/// See [`ObjectHandlers::unset_dimension`]: whether the element is unset.
pub type UnsetDimFn = fn(&mut dyn Host, &ObjectHandle, &Value) -> Result<bool, Thrown>;

/// `ce->get_iterator`: the iterator `foreach` drives, an `InternalIterator`,
/// or the object itself when its `Iterator` methods are the iterator's funcs
/// object (zend/internal_iterator.rs); `by_ref` for `foreach (… as &$v)`.
pub type GetIteratorFn = fn(&mut dyn Host, &ObjectHandle, bool) -> Result<ObjectHandle, Thrown>;

/// The class's own part of php's `write_property` / `unset_property`
/// handlers, run before the standard write or unset of property `name`
/// (PDOStatement's read-only `queryString`); an error stops it.
pub type PropCheckFn = fn(&mut dyn Host, &ObjectHandle, &[u8]) -> Result<(), Thrown>;

/// See [`ObjectHandlers::property`]: php's `write_property`,
/// `get_property_ptr_ptr` and `unset_property` for names that live in the
/// object's native state. The object's property table holds a copy of what
/// `read_property` answers, so that reads need no handler.
pub struct PropertyHandlers {
    /// Whether the native state holds `name`. A write fetch of one (`&$o->p`,
    /// `$o->p[] = …`) works on a copy (`get_property_ptr_ptr` gives NULL).
    pub owns: fn(&ObjectHandle, &[u8]) -> bool,
    /// The write: `None` when it is done, else the value back for
    /// zend_std_write_property.
    pub write: WritePropFn,
    /// Whether php's own property table has the name yet (its
    /// `get_properties` ran): a standard write or unset finds them only then.
    pub in_table: fn(&ObjectHandle, &[u8]) -> bool,
    /// php's `get_properties`, called for each element a loop over the live
    /// table fetches: bring the property table up to date. Whether that
    /// table is all the loop sees (else it walks the
    /// [`ObjectHandlers::get_properties_for`] view).
    pub get_properties: fn(&ObjectHandle) -> bool,
    /// Write the state into the property table again, after a standard write
    /// or unset of an owned name (given).
    pub refresh: fn(&ObjectHandle, &[u8]),
    /// Whether `has_property` reads the property first: isset() of a name
    /// only magic methods know then calls `__get` as well.
    pub has_reads: fn(&ObjectHandle) -> bool,
}

/// See [`PropertyHandlers::write`].
pub type WritePropFn =
    fn(&mut dyn Host, &ObjectHandle, &[u8], Value) -> Result<Option<Value>, Thrown>;

/// See [`ObjectHandlers::has_property`]. The flag is php's `check_empty`:
/// the caller is `empty()` (ZEND_PROPERTY_NOT_EMPTY).
pub type PropHasFn = fn(&mut dyn Host, &ObjectHandle, &[u8], bool) -> Result<Option<bool>, Thrown>;

/// `get_gc`: push the values the object's native state holds (what php's
/// handler returns besides the properties), for the cycle collector. A
/// value must be one the payload really holds a reference to; leaving
/// one out only keeps garbage alive.
pub type GetGcFn = fn(&ObjectHandle, &mut Vec<Value>);

/// See [`ObjectHandlers::method_check`].
pub type MethodCheckFn = fn(&dyn Host, &ObjectHandle) -> Result<(), Thrown>;

/// See [`ObjectHandlers::count_elements`].
pub type CountFn = fn(&mut dyn Host, &ObjectHandle) -> Result<i64, Thrown>;

/// php's `clone_obj` slot.
#[derive(Clone, Copy)]
pub enum CloneObj {
    /// `zend_objects_clone_obj`: copy the properties. The copy gets no
    /// payload.
    Std,
    /// The copy, then this.
    Custom(CloneFn),
    /// NULL: "Trying to clone an uncloneable object of class X".
    None,
}

/// See [`ObjectHandlers::free_order`].
#[derive(Clone, Copy)]
pub enum FreeOrder {
    /// As they are stored.
    Stored,
    /// From the last to the first.
    LastFirst,
    /// The other properties, then the array in the first one from its last
    /// to its first element. The function gives the keys in that order when
    /// it is not the array's own (`SplDoublyLinkedList`).
    Linked(fn(&ObjectHandle) -> Option<Vec<i64>>),
    /// Each object, then its data (`SplObjectStorage`, whose first two
    /// properties are the objects and the data).
    ObjectThenInfo,
}

/// One internal class's handlers. `free_obj` is the payload's `Drop`
/// ([`rhp_values::Payload`]).
#[derive(Clone, Copy)]
pub struct ObjectHandlers {
    pub get_properties_for: Option<GetPropertiesFor>,
    /// php has only `get_properties` / `get_debug_info` here: a subclass
    /// with hooked properties shows zend_std_get_properties_for's hooked
    /// table to `get_object_vars`, `json_encode` and `var_export`.
    pub hooks_replace_properties: bool,
    /// Its table is php's `get_properties` and more than the declared
    /// properties: foreach walks it too.
    pub foreach_properties: bool,
    /// Whether that table is a copy each time: json_encode() guards the
    /// table against recursion, so a cycle through such an object only ends
    /// at the depth limit.
    pub properties_copied: bool,
    /// The prelude class's `__get`, `__set`, `__isset` and `__unset` stand
    /// for php's property handlers (SimpleXML), which never call the magic
    /// methods of a subclass.
    pub accessors_are_handlers: bool,
    pub clone_obj: CloneObj,
    pub compare: Option<CompareFn>,
    pub do_operation: Option<DoOperationFn>,
    pub cast_object: Option<CastFn>,
    pub dtor_obj: Option<DtorFn>,
    /// The part of php's `dtor_obj` after its call of `__destruct`, which
    /// runs even if that kept the object (ZipArchive gives up its archive).
    pub dtor_obj_after: Option<AfterDtorFn>,
    /// The part of php's `free_obj` that may call PHP (ZipArchive closing
    /// its archive runs the archive's callbacks): run by the destructor
    /// pass right after `__destruct` (in its place when there is none),
    /// unless the destructor kept a reference to the object.
    pub free_obj_host: Option<DtorFn>,
    /// `free_obj_host` runs only for the objects that `Host::track_object`
    /// names (a PDO statement whose driver has to talk to a server).
    pub free_on_request: bool,
    /// Native dimension access (WeakMap); `None` goes through the
    /// class's `ArrayAccess` methods.
    pub dimension: Option<&'static DimensionHandlers>,
    /// `unset_dimension` of a class without the other three; `false` leaves
    /// the unset to its offsetUnset().
    pub unset_dimension: Option<UnsetDimFn>,
    /// php's property handlers of ArrayObject: while this says so for the
    /// object, a property that does not exist (`zend_std_has_property` with
    /// ZEND_PROPERTY_EXISTS) is the dimension of that name.
    pub props_as_dims: Option<fn(&ObjectHandle) -> bool>,
    /// php's `ce->get_iterator` for `foreach` (a class field in php, kept
    /// here with the handlers); `None` uses `getIterator()` / `Iterator`.
    pub get_iterator: Option<GetIteratorFn>,
    /// `get_iterator` answered the object itself (given first): attach to
    /// the object that stands for the iterator a state whose drop is the
    /// `dtor` of php's iterator funcs.
    pub iterator_made: Option<fn(&ObjectHandle, &ObjectHandle)>,
    pub get_gc: Option<GetGcFn>,
    /// The order in which php's `free_obj` lets go of the elements.
    pub free_order: FreeOrder,
    /// `count_elements`: what `count($o)` answers, instead of calling the
    /// class's `count()` method.
    pub count_elements: Option<CountFn>,
    /// Checks before a property write (`write_property`).
    pub write_property: Option<PropCheckFn>,
    /// The refusal of a write fetch (`&$o->p`, `$o->p[] = …`) by a class
    /// whose `get_property_ptr_ptr` gives NULL for the property and whose
    /// `read_property` then throws (XSLTProcessor). Its `create_object` sets
    /// such properties: Reflection shows no default for them.
    pub write_fetch: Option<PropCheckFn>,
    /// Checks before a property unset (`unset_property`).
    pub unset_property: Option<PropCheckFn>,
    /// Properties kept in the native state (DateInterval).
    pub property: Option<&'static PropertyHandlers>,
    /// php has its own `read_property` and `write_property` here, but the
    /// standard `get_property_ptr_ptr` and `unset_property`: a reference, a
    /// compound assignment and an unset reach the declared slot, which no
    /// read shows (mysqli).
    pub hooks_leave_slot: bool,
    /// Only the unset is standard: it reaches the declared slot, while
    /// `get_property_ptr_ptr` is php's own (ZipArchive).
    pub unset_leaves_hooks: bool,
    /// php's `has_property` for a prelude-hooked property under `isset()`
    /// / `empty()` / `??`: whether it is set, or not empty, without running
    /// the get hook; `None` leaves the answer to the property's value.
    pub has_property: Option<PropHasFn>,
    /// The part of php's `get_method` handler that finds methods the class
    /// does not declare (PDO's driver methods) or declares static
    /// (`XMLReader::open`): `(name, helper)` pairs, where calling `name`
    /// on an object runs the class's hidden `__`-prefixed prelude method
    /// `helper`.
    pub get_method: &'static [(&'static str, &'static str)],
    /// The part of php's `get_method` handler that refuses every `$o->m()`
    /// of an object whose constructor did not run (SplFileObject,
    /// RecursiveIteratorIterator), the methods of a subclass included.
    pub method_check: Option<MethodCheckFn>,
    /// `get_iterator` answers the object itself, whose methods stand for
    /// iterator funcs that php runs without a call frame: a trace leaves
    /// out the frames `foreach` made (RecursiveIteratorIterator).
    pub frameless_foreach: bool,
}

impl ObjectHandlers {
    /// Whether a property write has to ask the class first.
    #[inline(always)]
    pub fn checks_writes(&self) -> bool {
        self.write_property.is_some() || self.property.is_some()
    }
    /// php's `std_object_handlers`.
    pub const STD: ObjectHandlers = ObjectHandlers {
        get_properties_for: None,
        hooks_replace_properties: false,
        foreach_properties: false,
        properties_copied: false,
        accessors_are_handlers: false,
        clone_obj: CloneObj::Std,
        compare: None,
        do_operation: None,
        cast_object: None,
        dtor_obj: None,
        dtor_obj_after: None,
        free_obj_host: None,
        free_on_request: false,
        dimension: None,
        unset_dimension: None,
        props_as_dims: None,
        get_iterator: None,
        iterator_made: None,
        get_gc: None,
        free_order: FreeOrder::Stored,
        count_elements: None,
        write_property: None,
        write_fetch: None,
        unset_property: None,
        property: None,
        hooks_leave_slot: false,
        unset_leaves_hooks: false,
        has_property: None,
        get_method: &[],
        method_check: None,
        frameless_foreach: false,
    };
    /// `clone_obj = NULL`.
    pub const UNCLONEABLE: ObjectHandlers = ObjectHandlers {
        clone_obj: CloneObj::None,
        ..ObjectHandlers::STD
    };
    /// `clone_obj = NULL`, `compare = zend_objects_not_comparable`: the
    /// opaque handle classes (`Socket`, `XMLParser`, the OpenSSL keys…).
    pub const OPAQUE: ObjectHandlers = ObjectHandlers {
        clone_obj: CloneObj::None,
        compare: Some(not_comparable),
        ..ObjectHandlers::STD
    };
}

/// An extension's registration of its class's handlers (php's
/// `ce->create_object` and handler table, set in MINIT).
pub struct ClassHandlers {
    pub class: &'static str,
    pub handlers: &'static ObjectHandlers,
    /// php gives the class a `create_object` (its objects carry native
    /// state); false when it only replaces `default_object_handlers`
    /// (`Directory`). `ReflectionClass::newInstanceWithoutConstructor`
    /// refuses a final internal class that has one. Inherited.
    pub create_object: bool,
}

/// `zend_objects_not_comparable`: equal only to itself (the engine checks
/// identity first), uncomparable to anything else.
pub fn not_comparable(_: &mut dyn Host, _: &Value, _: &Value) -> Result<Option<i32>, Thrown> {
    Ok(Some(1))
}

/// php's `zend_std_cast_object_tostring` for every target but strings,
/// which need the engine to call `__toString()` (see
/// [`Host::std_cast_object`]).
pub fn std_cast_non_string(target: CastTarget) -> Option<Value> {
    match target {
        CastTarget::Bool => Some(Value::Bool(true)),
        _ => None,
    }
}

/// SensitiveParameterValue's `get_properties_for`: NULL (no properties)
/// for every purpose.
fn sensitive_value_properties_for(
    _: &mut dyn Host,
    _: &ObjectHandle,
    purpose: PropPurpose,
) -> Result<Option<PhpArray>, Thrown> {
    Ok((purpose != PropPurpose::GetObjectVars).then(PhpArray::new))
}

/// The engine's own classes with handlers (Zend/, and Reflection, which
/// php registers like an extension but rhp keeps in its core prelude).
const CORE: &[ClassHandlers] = &[
    // default_exception_handlers
    ClassHandlers {
        class: "Exception",
        handlers: &ObjectHandlers::UNCLONEABLE,
        create_object: true,
    },
    ClassHandlers {
        class: "Error",
        handlers: &ObjectHandlers::UNCLONEABLE,
        create_object: true,
    },
    ClassHandlers {
        class: "Generator",
        handlers: &ObjectHandlers::UNCLONEABLE,
        create_object: true,
    },
    // attributes_object_handlers_sensitive_parameter_value
    ClassHandlers {
        class: "SensitiveParameterValue",
        handlers: &ObjectHandlers {
            get_properties_for: Some(sensitive_value_properties_for),
            ..ObjectHandlers::STD
        },
        create_object: false,
    },
    ClassHandlers {
        class: "Fiber",
        handlers: &ObjectHandlers {
            clone_obj: CloneObj::None,
            dtor_obj: Some(crate::zend::fibers::object_dtor),
            ..ObjectHandlers::STD
        },
        create_object: true,
    },
    // zend_internal_iterator_handlers
    ClassHandlers {
        class: "InternalIterator",
        handlers: &ObjectHandlers::UNCLONEABLE,
        create_object: true,
    },
    // dir_class_object_handlers
    ClassHandlers {
        class: "Directory",
        handlers: &ObjectHandlers::OPAQUE,
        create_object: false,
    },
    // Classes with a create_object and the default handlers.
    ClassHandlers {
        class: "Closure",
        handlers: &ObjectHandlers::STD,
        create_object: true,
    },
    ClassHandlers {
        class: "__PHP_Incomplete_Class",
        handlers: &ObjectHandlers::STD,
        create_object: true,
    },
    ClassHandlers {
        class: "HashContext",
        handlers: &crate::ext::hash::CONTEXT_HANDLERS,
        create_object: true,
    },
];

/// The classes php gives `reflection_object_handlers` (`clone_obj = NULL`);
/// their subclasses inherit them.
const REFLECTION: &[ClassHandlers] = &[
    ClassHandlers {
        class: "ReflectionFunctionAbstract",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionGenerator",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionParameter",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionType",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionClass",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionProperty",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionClassConstant",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionExtension",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionZendExtension",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionReference",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionAttribute",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionFiber",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "ReflectionConstant",
        handlers: &crate::ext::reflection::HANDLERS,
        create_object: true,
    },
];

/// The registration of the internal class `name` (any case), if any. The
/// engine looks this up once per internal class, when it links it; a
/// subclass takes its parent's.
pub fn registered(name: &[u8]) -> Option<&'static ClassHandlers> {
    fn cmp_ci(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
        a.iter()
            .map(u8::to_ascii_lowercase)
            .cmp(b.iter().map(u8::to_ascii_lowercase))
    }
    static TABLE: OnceLock<Vec<&'static ClassHandlers>> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t: Vec<&'static ClassHandlers> = CORE
            .iter()
            .chain(REFLECTION)
            .chain(crate::zend::weakrefs::CLASSES)
            .chain(crate::ext::class_handlers())
            .collect();
        t.sort_by(|a, b| cmp_ci(a.class.as_bytes(), b.class.as_bytes()));
        for w in t.windows(2) {
            assert!(
                cmp_ci(w[0].class.as_bytes(), w[1].class.as_bytes()).is_ne(),
                "handlers for {} registered twice",
                w[0].class
            );
        }
        t
    });
    t.binary_search_by(|r| cmp_ci(r.class.as_bytes(), name))
        .ok()
        .map(|i| t[i])
}

/// The internal class aliases (zend_register_class_alias): (alias, class).
/// The engine adds them to the class table after linking the prelude.
pub fn class_aliases() -> &'static [(&'static str, &'static str)] {
    crate::ext::class_aliases()
}

/// The object behind `v` (through a reference).
pub fn object_of(v: &Value) -> Option<ObjectHandle> {
    match v {
        Value::Object(h) => Some(h.clone()),
        Value::Ref(r) => object_of(&r.borrow()),
        _ => None,
    }
}

/// The payload of the object `v`, when it is a `T`.
pub fn payload<T: std::any::Any>(v: &Value) -> Option<Rc<T>> {
    object_of(v)?.borrow().payload::<T>()
}

/// The payload of `h`, when it is a `T`.
pub fn payload_of<T: std::any::Any>(h: &ObjectHandle) -> Option<Rc<T>> {
    h.borrow().payload::<T>()
}

/// Attach `state` to `h`, dropping any previous payload after the borrow.
pub fn set_payload<T: std::any::Any>(h: &ObjectHandle, state: Rc<T>) {
    let old = h.borrow_mut().set_payload(state);
    drop(old);
}

/// The hidden helper method `get_method` maps `name` to, if any.
pub fn driver_method(t: &ObjectHandlers, name: &[u8]) -> Option<&'static str> {
    t.get_method
        .iter()
        .find(|(n, _)| n.as_bytes().eq_ignore_ascii_case(name))
        .map(|(_, h)| *h)
}

/// The class's own handlers for `v`'s object, through the host.
pub fn handlers_of(host: &dyn Host, v: &Value) -> Option<&'static ObjectHandlers> {
    let h = object_of(v)?;
    let class = h.borrow().class;
    host.object_handlers(class)
}

/// php's `zend_get_properties_for` from a builtin: the handler's table for
/// `purpose`, or `None` when the class has none for it (the caller then
/// builds the default view).
pub fn properties_for(
    host: &mut dyn Host,
    h: &ObjectHandle,
    purpose: PropPurpose,
) -> Result<Option<PhpArray>, Thrown> {
    let class = h.borrow().class;
    let table = host.object_handlers(class);
    if table.is_some_and(|t| t.hooks_replace_properties)
        && matches!(
            purpose,
            PropPurpose::GetObjectVars | PropPurpose::Json | PropPurpose::VarExport
        )
        && host.has_user_hooks(class)
    {
        return host.hooked_properties_for(h, purpose);
    }
    match table.and_then(|t| t.get_properties_for) {
        Some(f) => f(host, h, purpose),
        None => host.hooked_properties_for(h, purpose),
    }
}

/// Whether `v` is an object whose class has the handler table `table`
/// (php's checks on an object's handlers, e.g.
/// `ZEND_COMPARE_OBJECTS_FALLBACK`).
pub fn has_handlers(host: &dyn Host, v: &Value, table: &'static ObjectHandlers) -> bool {
    handlers_of(host, v).is_some_and(|t| std::ptr::eq(t, table))
}

/// The `cast_object` handler of `v`'s class applied to `v`; `None` when `v`
/// is not an object with one, or the handler fails. The caller then goes
/// on as for any object.
pub fn cast(host: &mut dyn Host, v: &Value, target: CastTarget) -> Result<Option<Value>, Thrown> {
    let Some(h) = object_of(v) else {
        return Ok(None);
    };
    let class = h.borrow().class;
    match host.object_handlers(class).and_then(|t| t.cast_object) {
        Some(f) => f(host, &h, target),
        None => Ok(None),
    }
}

/// `cast_object(IS_STRING)` of an object, as `zval_get_string` and
/// `zend_parse_arg_str_weak` do it: the class's handler, else
/// `__toString()`. `None` when `v` is not an object or has no string form.
pub fn to_string(host: &mut dyn Host, v: &Value) -> Result<Option<Vec<u8>>, Thrown> {
    let Some(h) = object_of(v) else {
        return Ok(None);
    };
    let class = h.borrow().class;
    let cast = match host.object_handlers(class).and_then(|t| t.cast_object) {
        Some(f) => f(host, &h, CastTarget::Str)?,
        None => host.std_cast_object(&h, CastTarget::Str)?,
    };
    Ok(cast.map(|s| conv::to_string_bytes(&s)))
}

/// php's `zend_is_true`: an object's `cast_object(_IS_BOOL)` (a zero GMP,
/// an empty SimpleXML list are false), else the value's truthiness.
pub fn is_true(host: &mut dyn Host, v: &Value) -> Result<bool, Thrown> {
    Ok(match cast(host, v, CastTarget::Bool)? {
        Some(b) => conv::to_bool(&b),
        None => conv::to_bool(v),
    })
}

/// `zval_get_long` / `zval_get_double` of an object (`(int)`, `intval()`,
/// …): its `cast_object`, else php's "could not be converted" warning
/// (`convert_object_to_type`) and 1. `None` when `v` is not an object.
pub fn object_to_number(
    host: &mut dyn Host,
    v: &Value,
    target: CastTarget,
) -> Result<Option<Value>, Thrown> {
    let class = match v {
        Value::Object(h) => {
            let class = h.borrow().class;
            host.class_name(class).unwrap_or_default()
        }
        Value::Closure(_) => b"Closure".to_vec(),
        Value::Ref(r) => {
            let inner = r.borrow().clone();
            return object_to_number(host, &inner, target);
        }
        _ => return Ok(None),
    };
    if let Some(n) = cast(host, v, target)? {
        return Ok(Some(n));
    }
    let (ty, one) = match target {
        CastTarget::Float => ("float", Value::Float(1.0)),
        _ => ("int", Value::Int(1)),
    };
    host.emit_diagnostic(
        crate::E_WARNING,
        &rhp_values::text::bytes(&format!(
            "Object of class {} could not be converted to {ty}",
            rhp_values::text::lossless(&class)
        )),
    )?;
    Ok(Some(one))
}

#[cfg(test)]
mod tests;
