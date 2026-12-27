//! OOP class table: the linked `ClassEntry`s + `Vm` methods to install
//! (flatten + link) `ClassProto`s, resolve `ClassRef`s, allocate objects, and
//! look up methods/static props. See `docs/design/oop.md`.
//!
//! Inheritance is flattened at link time (parent merged first, own members
//! override) for O(1) dispatch.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexMap;
use rustc_hash::{FxBuildHasher, FxHashMap};

use rhp_bytecode::{
    ClassProto, ClassRef, ConstInitProto, FunctionProto, PropDefaultProto, Reg, TypeHint,
};
use rhp_values::text::lossless;
use rhp_values::{
    ClassFlags, ClassId, ClassKind, ObjectData, ObjectHandle, PhpStr, Thrown, Value, Visibility,
};

use rhp_builtins::zend::object_handlers::{CloneObj, ObjectHandlers};

use crate::calls::Args;
use crate::direct::{CallRegs, Target};
use crate::sites::Site;
use crate::{DeclSlot, UnitFn, UnitId, Vm};

/// A linked class's method table.
pub type MethodTable = IndexMap<MethodName, ResolvedMethod, FxBuildHasher>;
/// A lowercase method name. The table of a class shares the names of its
/// parent's: a class of a deep hierarchy has hundreds.
pub type MethodName = Rc<[u8]>;

/// A linked class: all tables flattened from the inheritance chain.
pub struct ClassEntry {
    pub name: PhpStr,
    pub kind: ClassKind,
    pub flags: ClassFlags,
    pub parent: Option<ClassId>,
    /// self + all transitive parents + interfaces (the instanceof set).
    pub ancestors: Rc<[ClassId]>,
    /// Implemented interfaces in php's `ce->interfaces` order (parent's first,
    /// then own, then interfaces inherited through own interfaces) — what
    /// `class_implements` / `getInterfaceNames` report.
    pub interfaces: Rc<[ClassId]>,
    /// Traits used directly by this class (`class_uses`), in `use` order.
    pub traits: Rc<[ClassId]>,
    /// Flattened vtable, keyed by lowercase method name, in php's member
    /// order (see [`php_member_order`]). Immutable once linked, so the
    /// request's copies of a linked class share it.
    pub methods: Rc<MethodTable>,
    /// Flattened instance-property slots in php's object layout order, keyed
    /// by *storage key*: the plain name for public/protected properties, the
    /// php-mangled `"\0Class\0name"` for private ones — so a parent's private
    /// `$x` and a child's `$x` are two distinct slots (see [`prop_storage_key`]).
    /// Shared by the copies of a linked class; evaluating a default copies
    /// it first (`Rc::make_mut`), as do the constants.
    pub props: Rc<IndexMap<PhpStr, PropEntry, FxBuildHasher>>,
    /// The objects' slot layout: `props`' keys, slot `i` for entry `i`
    /// (a virtual property's slot stays empty).
    pub layout: Rc<rhp_values::PropLayout>,
    /// php's `properties_info`: unmangled name -> storage key of the most-derived
    /// declaration of that name (which may be an inherited parent private).
    pub prop_visible: Rc<FxHashMap<PhpStr, PhpStr>>,
    /// Private instance properties declared by THIS class (incl. trait-imported):
    /// unmangled name -> storage key. Consulted first when this class is the
    /// calling scope, so its methods see their own private slot.
    pub own_private: Rc<FxHashMap<PhpStr, PhpStr>>,
    /// Flattened class constants (case-sensitive), in php's member order.
    pub constants: Rc<IndexMap<Vec<u8>, ClassConst, FxBuildHasher>>,
    /// Flattened static-property slots (shared cells; inherited ones alias).
    pub static_props: IndexMap<Vec<u8>, StaticProp, FxBuildHasher>,
    /// Enum case singletons in declaration order (empty for non-enums).
    pub enum_cases: Vec<ObjectHandle>,
    /// Backing type of a backed enum (`None` for pure enums / non-enums).
    pub enum_backing: Option<rhp_bytecode::EnumBacking>,
    /// Whether the deferred initializers (constants, property defaults,
    /// static properties) have all been evaluated — php's
    /// `ZEND_ACC_CONSTANTS_UPDATED`. See [`Vm::update_class_constants`].
    pub updated: bool,
    /// The declaration this entry was linked from (Reflection metadata:
    /// attributes, doc comments, lines, declared member order).
    pub proto: Rc<ClassProto>,
    /// The unit `proto` was installed with.
    pub unit: UnitId,
    /// Declaring file and line (empty file: a built-in class).
    pub decl_file: PhpStr,
    pub decl_line: u32,
    /// The object handlers: the built-in class's own registration
    /// ([`rhp_builtins::zend::object_handlers::registered`]), else the parent's (php's
    /// inherited `create_object`). `None` for plain classes, so the engine
    /// pays a field test only.
    pub handlers: Option<&'static ObjectHandlers>,
    /// php's `ce->create_object` is set (see
    /// [`rhp_builtins::zend::object_handlers::ClassHandlers::create_object`]).
    pub create_object: bool,
    /// Some property has hooks (php's `ce->num_hooked_props`): property
    /// access takes the hook-aware path only for such classes.
    pub hooked: bool,
    /// php's `ce->get_iterator == zend_hooked_object_get_iterator`: the
    /// class's own body (not a trait) declares a hooked property, or the
    /// parent's iterates so. foreach then walks the properties through
    /// their hooks.
    pub hooked_iter: bool,
    /// zpp may run user code to stringify an object of the class: it has
    /// `__toString()` or a `cast_object` handler.
    pub stringable: bool,
    /// Some static property has a type or a set visibility: static
    /// property writes take the checked path only for such classes.
    pub checked_statics: bool,
    /// What property and method lookups on this class resolved to
    /// (`lookup_cache`).
    pub(crate) cache: crate::lookup_cache::ClassCache,
    /// Names this linked entry for the linked-class cache (`link_cache`):
    /// a copy from the cache keeps the cached entry's stamp.
    pub(crate) stamp: u64,
    /// A digest of the changes this request made to what linking copies
    /// from the class (evaluated constants with their values, property
    /// defaults, static initializers); 0 while there were none.
    pub(crate) state: u64,
}

#[derive(Clone)]
pub struct ResolvedMethod {
    pub proto: Rc<FunctionProto>,
    /// The unit `proto` was installed with (a trait method keeps the
    /// trait's).
    pub unit: UnitId,
    pub defining_class: ClassId,
    pub visibility: Visibility,
    pub is_static: bool,
    pub is_abstract: bool,
    pub is_final: bool,
    /// php's `common.prototype` for a constructor: the class whose abstract
    /// or interface constructor this one implements (see `inherit`).
    pub prototype: Option<ClassId>,
    /// zend_get_function_root_class for a method other than a constructor:
    /// the class of the declaration it overrides at the top of its chain,
    /// else its own. Protected access is checked against it.
    pub root: ClassId,
    /// php's ZEND_ACC_CHANGED: it overrides a private (or changed) parent
    /// method, so a call from that parent's scope may run the parent's.
    pub changed: bool,
}

impl ResolvedMethod {
    pub(crate) fn unit_fn(&self) -> UnitFn {
        unit_fn(&self.proto, self.unit)
    }
}

#[derive(Clone)]
pub struct PropEntry {
    /// Unmangled property name (no `$`).
    pub name: PhpStr,
    pub default: Value,
    /// A not-yet-evaluated non-constant default (evaluated in the declaring
    /// class's scope by [`Vm::update_class_constants`]).
    pub init: Option<UnitFn>,
    pub visibility: Visibility,
    /// Asymmetric write visibility (`private(set)` / `protected(set)`).
    pub set_visibility: Option<Visibility>,
    pub declaring_class: ClassId,
    /// php's `property_info->prototype->ce`: the class of the root declaration
    /// of a redeclared public/protected property (protected access is checked
    /// against it, so sibling classes may read a redeclared property).
    pub prototype: ClassId,
    /// Declared type (`None` = untyped).
    pub ty: Option<Rc<TypeHint>>,
    /// `readonly` (or a member of a readonly class).
    pub readonly: bool,
    /// Declared without a default: a typed one starts uninitialized (its
    /// slot is absent from a new object).
    pub no_default: bool,
    /// The `get` / `set` hooks (php's `prop_info->hooks`); `None` for a
    /// property without hooks.
    pub hooks: Option<Rc<PropHooks>>,
    /// The hooks a user class declared for a property an internal class
    /// serves with its own handlers: Reflection shows them, nothing runs
    /// them ([`PropEntry::declared_hooks`]).
    pub shadowed: Option<Rc<PropHooks>>,
    /// A virtual (unbacked) hooked property: objects have no slot for it.
    pub virt: bool,
    pub is_final: bool,
    pub is_abstract: bool,
    /// Objects start with the slot as after an `unset()` (undefined, without
    /// php's IS_PROP_UNINIT): reading it calls `__get()`.
    pub unset_slot: bool,
}

/// A property's hooks, indexed by [`rhp_bytecode::HookKind`].
pub type PropHooks = [Option<ResolvedMethod>; 2];

impl PropEntry {
    /// A prelude class's hooks stand in for php's read_property and
    /// write_property handlers, which come before the hooks a subclass
    /// declares.
    pub fn has_handlers(&self) -> bool {
        self.hooks
            .iter()
            .flat_map(|h| h.iter().flatten())
            .any(|h| h.proto.is_internal())
    }

    /// The hooks in php's `prop_info->hooks`.
    pub fn declared_hooks(&self) -> Option<&Rc<PropHooks>> {
        if self.has_handlers() {
            self.shadowed.as_ref()
        } else {
            self.hooks.as_ref()
        }
    }

    /// A typed property without a default starts uninitialized.
    pub fn starts_uninit(&self) -> bool {
        self.ty.is_some() && self.no_default && self.init.is_none()
    }
}

#[derive(Clone)]
pub struct StaticProp {
    pub cell: Rc<RefCell<Value>>,
    /// The declared default (php's `default_static_members_table`), shared
    /// like `cell` by inheriting classes; what Reflection reports.
    pub default: Rc<RefCell<Value>>,
    /// A not-yet-evaluated non-constant initializer for `cell`.
    pub init: Option<UnitFn>,
    pub visibility: Visibility,
    pub declaring_class: ClassId,
    /// The root declaration's class of a redeclared public/protected static
    /// (php's `property_info->prototype->ce`), for the protected check.
    pub prototype: ClassId,
    /// Declared type (`None` = untyped).
    pub ty: Option<Rc<TypeHint>>,
    /// Asymmetric write visibility (`private(set)` / `protected(set)`).
    pub set_visibility: Option<Visibility>,
    pub is_final: bool,
}

#[derive(Clone)]
pub struct ClassConst {
    pub value: Value,
    pub visibility: Visibility,
    pub declaring_class: ClassId,
    /// A not-yet-evaluated constant expression (php's `IS_CONSTANT_AST`):
    /// evaluated on first access, in the declaring class's scope.
    pub init: Option<ConstInit>,
    /// Set while the initializer is being evaluated from inside another
    /// constant expression (php's `IS_CONSTANT_VISITED`), to detect cycles.
    pub visited: bool,
    /// Declared type of a typed constant (`None` = untyped).
    pub ty: Option<Rc<TypeHint>>,
    pub is_final: bool,
    /// A `#[\Deprecated]` constant or enum case (ZEND_ACC_DEPRECATED).
    pub deprecated: Option<Rc<DeprecatedConst>>,
}

/// What a deprecated class constant's fetch needs to raise its deprecation.
pub struct DeprecatedConst {
    pub attrs: Vec<rhp_bytecode::AttributeProto>,
    pub is_case: bool,
    pub unit: UnitId,
}

fn deprecated_const(
    attrs: &[rhp_bytecode::AttributeProto],
    is_case: bool,
    unit: UnitId,
) -> Option<Rc<DeprecatedConst>> {
    attrs
        .iter()
        .any(|a| a.name.as_bytes().eq_ignore_ascii_case(b"Deprecated"))
        .then(|| {
            Rc::new(DeprecatedConst {
                attrs: attrs.to_vec(),
                is_case,
                unit,
            })
        })
}

/// A deferred class-constant initializer.
#[derive(Clone)]
pub enum ConstInit {
    /// `const X = <expr>;` — the thunk yields the constant's value.
    Expr(UnitFn),
    /// `case C = <expr>;` of a backed enum — the constant's value is already
    /// the case object; the thunk yields its backing `value` property.
    EnumCase(UnitFn),
}

/// A linked class's flags: the declaration's, the ones an internal class's
/// stub gives it (gen_stub's `ce_flags`), the inherited ones
/// (zend_do_inheritance), and `not_cloneable` from the handlers.
fn link_flags(
    proto: &ClassProto,
    parent: Option<ClassFlags>,
    handlers: Option<&'static ObjectHandlers>,
    internal: bool,
) -> ClassFlags {
    use rhp_bytecode::signatures as sigs;
    let mut f = proto.flags;
    let stub = if internal {
        sigs::class(proto.name.as_bytes()).map_or(0, |c| c.flags)
    } else {
        0
    };
    f.allow_dynamic |= stub & sigs::CLASS_ALLOW_DYNAMIC_PROPERTIES != 0;
    f.no_dynamic |= stub & sigs::CLASS_NO_DYNAMIC_PROPERTIES != 0;
    f.not_serializable |= stub & sigs::CLASS_NOT_SERIALIZABLE != 0;
    if let Some(p) = parent {
        f.allow_dynamic |= p.allow_dynamic;
        f.not_serializable |= p.not_serializable;
    }
    f.not_cloneable = proto.kind == ClassKind::Enum
        || handlers.is_some_and(|h| matches!(h.clone_obj, CloneObj::None));
    f
}

/// The key a declared instance property is stored under in
/// `ObjectData::properties`: the plain name for public/protected, php's mangled
/// `"\0Class\0name"` for private (so shadowed privates are distinct slots).
pub(crate) fn prop_storage_key(class_name: &PhpStr, name: &PhpStr, vis: Visibility) -> PhpStr {
    if vis == Visibility::Private {
        mangle_private(class_name.as_bytes(), name.as_bytes())
    } else {
        name.clone()
    }
}

/// `"\0Class\0name"`.
pub(crate) fn mangle_private(class_name: &[u8], name: &[u8]) -> PhpStr {
    let mut k = Vec::with_capacity(class_name.len() + name.len() + 2);
    k.push(0);
    k.extend_from_slice(class_name);
    k.push(0);
    k.extend_from_slice(name);
    PhpStr::from_bytes(k)
}

/// Outcome of resolving `$obj->name` against the object's class from a scope.
#[derive(Debug)]
pub(crate) enum PropRes {
    /// A declared property slot, by storage key.
    Slot(PhpStr),
    /// Not a declared property visible here: a dynamic property (plain name).
    Dynamic,
    /// Declared but inaccessible from the scope (or a name starting with NUL).
    Denied(Deny),
}

impl PropRes {
    pub(crate) fn slot(&self) -> Option<&PhpStr> {
        match self {
            PropRes::Slot(k) => Some(k),
            _ => None,
        }
    }
}

/// Why a property access was refused.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Deny {
    /// A private / protected declaration the scope cannot see.
    Vis(Visibility),
    /// An undeclared name starting with `"\0"` (php's mangled-name guard).
    BadName,
}

/// php's `zend_get_property_offset`: resolve property `name` on an instance of
/// `cls` as seen from `scope`. The scope's own private property wins (so a
/// parent method sees the parent's private slot even when a child redeclares
/// the name); otherwise the most-derived declaration applies, where a parent's
/// private is invisible (treated as dynamic) and an own private / protected is
/// an access error. Inlined into the property paths, so that its map lookups
/// stay inlined whichever codegen unit this module lands in.
#[inline]
pub(crate) fn resolve_prop(
    classes: &[ClassEntry],
    cls: ClassId,
    scope: Option<ClassId>,
    name: &PhpStr,
) -> PropRes {
    resolve_prop_at(classes, cls, scope, name).0
}

/// [`resolve_prop`] plus the slot of a [`PropRes::Slot`] (php's property
/// offset; `usize::MAX` otherwise), for the paths that then read or write it.
#[inline]
pub(crate) fn resolve_prop_at(
    classes: &[ClassEntry],
    cls: ClassId,
    scope: Option<ClassId>,
    name: &PhpStr,
) -> (PropRes, usize) {
    let entry = &classes[cls as usize];
    if let Some(hit) = entry.cache.prop(name, scope) {
        if let Some((k, pe)) = entry.props.get_index(hit.at) {
            if hit.same_key {
                return (PropRes::Slot(k.clone()), hit.at);
            }
            if pe.name == *name {
                entry.cache.refresh_prop(name, scope);
                return (PropRes::Slot(k.clone()), hit.at);
            }
        }
    }
    let r = resolve_prop_uncached(classes, cls, scope, name);
    if let (PropRes::Slot(_), at) = &r {
        if entry
            .props
            .get_index(*at)
            .is_some_and(|(_, pe)| pe.name == *name)
        {
            entry.cache.put_prop(name, scope, *at, entry.props.len());
        }
    }
    r
}

/// [`resolve_prop_at`] without the cache.
#[inline(never)]
fn resolve_prop_uncached(
    classes: &[ClassEntry],
    cls: ClassId,
    scope: Option<ClassId>,
    name: &PhpStr,
) -> (PropRes, usize) {
    let entry = &classes[cls as usize];
    if let Some(s) = scope {
        if let Some(k) = classes[s as usize].own_private.get(name) {
            if let Some(i) = entry.props.get_index_of(k) {
                return (PropRes::Slot(k.clone()), i);
            }
        }
    }
    let Some(key) = entry.prop_visible.get(name) else {
        if !entry.static_props.is_empty() {
            if let Some(d) = static_as_instance_denied(classes, cls, scope, name) {
                return (PropRes::Denied(d), usize::MAX);
            }
        }
        return (dynamic_or_bad(name), usize::MAX);
    };
    let (i, _, pe) = entry.props.get_full(key).expect("visible property");
    let r = match pe.visibility {
        Visibility::Public => PropRes::Slot(key.clone()),
        Visibility::Protected => {
            if protected_ok(classes, scope, pe.prototype) {
                PropRes::Slot(key.clone())
            } else {
                PropRes::Denied(Deny::Vis(Visibility::Protected))
            }
        }
        // (scope == declaring class was handled by `own_private` above.)
        Visibility::Private if pe.declaring_class != cls => dynamic_or_bad(name),
        Visibility::Private => PropRes::Denied(Deny::Vis(Visibility::Private)),
    };
    let at = if matches!(r, PropRes::Slot(_)) {
        i
    } else {
        usize::MAX
    };
    (r, at)
}

/// A static property reached as `$o->name`, as zend_get_property_offset
/// finds it: `Some(Some(deny))` when the scope may not see it,
/// `Some(None)` when it may (php then notices "Accessing static property
/// as non static" and uses a dynamic property), `None` for no such static
/// (or a parent's private one, which is invisible here).
pub(crate) fn static_as_instance(
    classes: &[ClassEntry],
    cls: ClassId,
    scope: Option<ClassId>,
    name: &PhpStr,
) -> Option<Option<Deny>> {
    let sp = classes[cls as usize].static_props.get(name.as_bytes())?;
    if scope == Some(sp.declaring_class) {
        return Some(None);
    }
    // zend_get_parent_private_property: the scope's own private static,
    // redeclared by a subclass.
    if let Some(s) = scope {
        let own = classes[s as usize].static_props.get(name.as_bytes());
        if own.is_some_and(|p| p.declaring_class == s && p.visibility == Visibility::Private)
            && classes[cls as usize].ancestors.contains(&s)
        {
            return Some(None);
        }
    }
    match sp.visibility {
        Visibility::Public => Some(None),
        Visibility::Protected if protected_ok(classes, scope, sp.prototype) => Some(None),
        Visibility::Protected => Some(Some(Deny::Vis(Visibility::Protected))),
        Visibility::Private if sp.declaring_class != cls => None,
        Visibility::Private => Some(Some(Deny::Vis(Visibility::Private))),
    }
}

fn static_as_instance_denied(
    classes: &[ClassEntry],
    cls: ClassId,
    scope: Option<ClassId>,
    name: &PhpStr,
) -> Option<Deny> {
    static_as_instance(classes, cls, scope, name).flatten()
}

/// An undeclared (dynamic) property name; one starting with NUL is refused
/// (`Cannot access property starting with "\0"`), so mangled private keys
/// can never be reached by name.
fn dynamic_or_bad(name: &PhpStr) -> PropRes {
    if name.as_bytes().first() == Some(&0) {
        PropRes::Denied(Deny::BadName)
    } else {
        PropRes::Dynamic
    }
}

/// A class name for a message (`%pS`: an anonymous one is printed whole).
fn cname(classes: &[ClassEntry], id: ClassId) -> String {
    lossless(classes[id as usize].name.as_bytes()).into_owned()
}

/// php's do_inherit_property for a property the class redeclares: the
/// prototype, `final`, and the hooks (inherit_property_hook). `inh` is the
/// parent's (or a trait's / earlier) entry under the same name.
fn inherit_prop(
    classes: &[ClassEntry],
    class_name: &PhpStr,
    inh: &PropEntry,
    pe: &mut PropEntry,
) -> Result<(), String> {
    // A second trait declaring the same property on the class being linked
    // (not linked yet): trait composition, not inheritance.
    if inh.declaring_class as usize >= classes.len() {
        return Ok(());
    }
    let from_interface = classes
        .get(inh.declaring_class as usize)
        .is_some_and(|c| c.kind == ClassKind::Interface);
    if inh.is_final {
        return Err(format!(
            "Cannot override final property {}::${}",
            cname(classes, inh.declaring_class),
            lossless(pe.name.as_bytes())
        ));
    }
    if inh.visibility == Visibility::Private {
        return Ok(());
    }
    if !from_interface {
        pe.prototype = inh.prototype;
    }
    let pname = lossless(pe.name.as_bytes());
    let cn = lossless(class_name.as_bytes());
    let cn = &*cn;
    if pe.readonly != inh.readonly && !inh.is_abstract {
        let word = |r: bool| if r { "readonly" } else { "non-readonly" };
        return Err(format!(
            "Cannot redeclare {} property {}::${pname} as {} {cn}::${pname}",
            word(inh.readonly),
            cname(classes, inh.declaring_class),
            word(pe.readonly),
        ));
    }
    // The set visibility may not narrow (a get-only virtual parent has
    // none).
    let get_only_virtual = inh.virt
        && inh
            .hooks
            .as_ref()
            .is_some_and(|h| h[rhp_bytecode::HookKind::Set as usize].is_none());
    if let (Some(child_set), false) = (pe.set_visibility, get_only_virtual) {
        let parent = cname(classes, inh.declaring_class);
        let to = (inh.visibility, inh.set_visibility, &*parent);
        if let Some(e) = set_level_error(cn, &pname, child_set, to) {
            return Err(e);
        }
    }
    if rank(pe.visibility) > rank(inh.visibility) {
        return Err(access_level_error(
            cn,
            &pname,
            inh.visibility,
            &cname(classes, inh.declaring_class),
        ));
    }
    if !inh.virt {
        // A backed parent keeps the child backed (its slot holds the value).
        // The default is removed from a hooked parent's slot, which leaves
        // it undefined but not "uninitialized" (do_inherit_property).
        if pe.virt && inh.hooks.is_some() {
            pe.unset_slot = inh.unset_slot || !inh.starts_uninit();
        }
        pe.virt = false;
    }
    if inh.hooks.is_none() && pe.hooks.is_none() {
        return Ok(());
    }
    let inh_hooks = inh.declared_hooks();
    let mut hooks: PropHooks = pe.hooks.as_deref().cloned().unwrap_or_default();
    for kind in 0..2 {
        let Some(parent) = inh_hooks.and_then(|h| h[kind].as_ref()) else {
            continue;
        };
        match &hooks[kind] {
            None => {
                // An abstract parent hook a backed property implements.
                let has_op = !pe.virt && (kind == 0 || !pe.readonly);
                if parent.is_abstract && has_op {
                    continue;
                }
                hooks[kind] = Some(parent.clone());
            }
            Some(_) if parent.visibility == Visibility::Private => {}
            Some(_) if parent.is_final => {
                return Err(format!(
                    "Cannot override final property hook {}::{}()",
                    cname(classes, parent.defining_class),
                    lossless(parent.proto.name.as_bytes())
                ));
            }
            Some(_) => {}
        }
    }
    let hooks = hooks.iter().any(Option::is_some).then(|| Rc::new(hooks));
    if inh.has_handlers() {
        (pe.hooks, pe.shadowed) = (inh.hooks.clone(), hooks);
    } else {
        pe.hooks = hooks;
    }
    Ok(())
}

/// do_inherit_property's "Access level to C::$p must be ..." error.
fn access_level_error(class: &str, prop: &str, parent_vis: Visibility, parent: &str) -> String {
    let (word, tail) = match parent_vis {
        Visibility::Public => ("public", ""),
        Visibility::Protected => ("protected", " or weaker"),
        Visibility::Private => ("private", " or weaker"),
    };
    format!("Access level to {class}::${prop} must be {word} (as in class {parent}){tail}")
}

fn rank(v: Visibility) -> u8 {
    match v {
        Visibility::Public => 0,
        Visibility::Protected => 1,
        Visibility::Private => 2,
    }
}

/// do_inherit_property: the set visibility `child_set` of a redeclared
/// property may not be stricter than that of the parent's (its visibility,
/// set visibility and class).
fn set_level_error(
    class: &str,
    prop: &str,
    child_set: Visibility,
    (vis, set, parent): (Visibility, Option<Visibility>, &str),
) -> Option<String> {
    if rank(child_set) <= rank(set.unwrap_or(vis)) {
        return None;
    }
    let shown = match set {
        Some(Visibility::Private) => "private(set)",
        Some(Visibility::Protected) => "protected(set)",
        _ => "omitted",
    };
    let tail = if set.is_some() { " or weaker" } else { "" };
    Some(format!(
        "Set access level of {class}::${prop} must be {shown} (as in class {parent}){tail}"
    ))
}

/// do_inherit_property's rules for the static properties of `proto` and its
/// `traits`, against the parent's: a final one is not redeclared, static and
/// non-static may not redeclare each other, and a static may not narrow its
/// access level.
fn static_prop_errors(
    classes: &[ClassEntry],
    proto: &ClassProto,
    traits: &[Option<ClassId>],
    parent: &ClassEntry,
) -> Option<String> {
    let cn = lossless(proto.name.as_bytes()).into_owned();
    let final_error = |of: ClassId, name: &[u8]| {
        let of = cname(classes, of);
        format!("Cannot override final property {of}::${}", lossless(name))
    };
    let redeclare = |pstatic: bool, pcls: ClassId, name: &[u8]| {
        let word = |s: bool| if s { "static " } else { "non static " };
        let n = lossless(name);
        format!(
            "Cannot redeclare {}{}::${n} as {}{cn}::${n}",
            word(pstatic),
            cname(classes, pcls),
            word(!pstatic)
        )
    };
    let of_traits = || traits.iter().flatten().map(|&t| &classes[t as usize]);
    let props = proto.props.iter().map(|p| p.name.as_bytes());
    let props = props.chain(of_traits().flat_map(|t| t.props.values().map(|p| p.name.as_bytes())));
    for name in props {
        if let Some(ps) = parent
            .static_props
            .get(name)
            .filter(|ps| ps.visibility != Visibility::Private)
        {
            return Some(match ps.is_final {
                true => final_error(ps.declaring_class, name),
                false => redeclare(true, ps.declaring_class, name),
            });
        }
    }
    let own =
        |sp: &rhp_bytecode::StaticPropProto| (sp.name.clone(), sp.visibility, sp.set_visibility);
    let used = |(k, sp): (&Vec<u8>, &StaticProp)| {
        (PhpStr::from_bytes(k), sp.visibility, sp.set_visibility)
    };
    let statics = proto.static_props.iter().map(own);
    let statics = statics.chain(of_traits().flat_map(|t| t.static_props.iter().map(used)));
    for (key, visibility, set_visibility) in statics {
        let inst = parent
            .prop_visible
            .get(&key)
            .and_then(|k| parent.props.get(k))
            .filter(|p| p.visibility != Visibility::Private);
        if let Some(p) = inst {
            return Some(match p.is_final {
                true => final_error(p.declaring_class, key.as_bytes()),
                false => redeclare(false, p.declaring_class, key.as_bytes()),
            });
        }
        if let Some(ps) = parent
            .static_props
            .get(key.as_bytes())
            .filter(|ps| ps.visibility != Visibility::Private)
        {
            if ps.is_final {
                return Some(final_error(ps.declaring_class, key.as_bytes()));
            }
            let (name, of) = (lossless(key.as_bytes()), cname(classes, ps.declaring_class));
            let to = (ps.visibility, ps.set_visibility, &*of);
            let set = set_visibility.filter(|v| *v != Visibility::Public);
            if let Some(e) = set.and_then(|v| set_level_error(&cn, &name, v, to)) {
                return Some(e);
            }
            if rank(visibility) > rank(ps.visibility) {
                return Some(access_level_error(&cn, &name, ps.visibility, &of));
            }
        }
    }
    None
}

/// php's zend_verify_hooked_property for the class's own hooked
/// properties, once inheritance settled whether each is virtual.
fn verify_hooked_props(
    classes: &[ClassEntry],
    class_name: &PhpStr,
    id: ClassId,
    props: &mut IndexMap<PhpStr, PropEntry, FxBuildHasher>,
) -> Result<(), (String, u32)> {
    let _ = classes;
    let cn = lossless(class_name.as_bytes()).into_owned();
    for pe in props.values_mut() {
        if pe.declaring_class != id {
            continue;
        }
        let Some(hooks) = pe.hooks.clone() else {
            continue;
        };
        // Of a class without a parent, checked once the hooks are compiled.
        let ends = hooks.iter().flatten().map(|h| h.proto.meta.end_line);
        let line = ends.max().unwrap_or(0);
        let fail = |msg: String| Err((msg, line));
        let pn = lossless(pe.name.as_bytes()).into_owned();
        if pe.virt && (!pe.no_default || pe.init.is_some()) {
            return fail(format!(
                "Cannot specify default value for virtual hooked property {cn}::${pn}"
            ));
        }
        if !pe.virt && pe.ty.is_none() && pe.no_default {
            // A backed untyped property defaults to null.
            pe.no_default = false;
        }
        let mut abstract_error = pe.is_abstract;
        for (kind, h) in hooks.iter().enumerate() {
            let Some(h) = h else { continue };
            if kind == 0 && h.proto.returns_ref && !pe.virt && hooks[1].is_some() {
                return fail(format!(
                    "Get hook of backed property {cn}::{pn} with set hook may not return by reference"
                ));
            }
            if h.is_abstract {
                abstract_error = false;
            }
        }
        if abstract_error {
            return fail(format!(
                "Abstract property {cn}::${pn} must specify at least one abstract hook"
            ));
        }
        if pe.virt && pe.set_visibility.is_some() && (hooks[0].is_none() || hooks[1].is_none()) {
            let prefix = if hooks[0].is_none() {
                "set-only"
            } else {
                "get-only"
            };
            return fail(format!(
                "{prefix} virtual property {cn}::${pn} must not specify asymmetric visibility"
            ));
        }
    }
    Ok(())
}

/// php's `zend_asymmetric_property_has_set_access`: may `scope` write the
/// declared slot `key` of an instance of `cls`? (Read access is assumed.)
pub(crate) fn set_access_ok(
    classes: &[ClassEntry],
    cls: ClassId,
    scope: Option<ClassId>,
    key: &PhpStr,
) -> Result<(), (Visibility, ClassId, PhpStr)> {
    let Some(pe) = classes[cls as usize].props.get(key) else {
        return Ok(());
    };
    let Some(sv) = pe.set_visibility else {
        return Ok(());
    };
    if sv == Visibility::Public
        || scope == Some(pe.declaring_class)
        // (the hooks of a prelude class's readonly property stand in for
        // php's write_property handler, which refuses by itself)
        || (pe.readonly && pe.hooks.is_some())
        || (sv == Visibility::Protected && protected_ok(classes, scope, pe.prototype))
    {
        return Ok(());
    }
    // php prints `prop_info->name` with %pS: for a non-public property that
    // is the mangled `"\0C\0name"` / `"\0*\0name"`.
    let name = pe.name.as_bytes();
    let shown = match pe.visibility {
        Visibility::Public => pe.name.clone(),
        Visibility::Protected => PhpStr::from_bytes([b"\0*\0", name].concat()),
        Visibility::Private => {
            let owner = classes[pe.declaring_class as usize].name.as_bytes();
            PhpStr::from_bytes([b"\0", owner, b"\0", name].concat())
        }
    };
    Err((sv, pe.declaring_class, shown))
}

/// `Cannot {op} private(set) property A::$x from {global scope|scope C}`.
pub(crate) fn set_access_err(
    classes: &[ClassEntry],
    called: Option<ClassId>,
    op: &str,
    (sv, decl, name): (Visibility, ClassId, PhpStr),
) -> Thrown {
    // php names a protected(set) readonly property "protected(set) readonly".
    let plain = name.as_bytes().rsplit(|&b| b == 0).next();
    let readonly = classes[decl as usize]
        .props
        .values()
        .any(|pe| pe.declaring_class == decl && Some(pe.name.as_bytes()) == plain && pe.readonly);
    let v = match sv {
        Visibility::Private => "private(set)",
        _ if readonly => "protected(set) readonly",
        _ => "protected(set)",
    };
    let from = match called {
        Some(c) => format!("scope {}", lossless(classes[c as usize].name.as_bytes())),
        None => "global scope".to_string(),
    };
    Thrown::error(
        "Error",
        format!(
            "Cannot {op} {v} property {}::${} from {from}",
            lossless(classes[decl as usize].name.as_bytes()),
            lossless(name.as_bytes()),
        ),
    )
}

fn protected_ok(classes: &[ClassEntry], scope: Option<ClassId>, declaring: ClassId) -> bool {
    match scope {
        Some(c) => {
            classes[c as usize].ancestors.contains(&declaring)
                || classes[declaring as usize].ancestors.contains(&c)
        }
        None => false,
    }
}

/// `Cannot access {private|protected} property C::$name` (C = object's class).
pub(crate) fn prop_access_err(
    classes: &[ClassEntry],
    cls: ClassId,
    name: &[u8],
    deny: Deny,
) -> Thrown {
    let v = match deny {
        Deny::BadName => {
            return Thrown::error("Error", "Cannot access property starting with \"\\0\"")
        }
        Deny::Vis(Visibility::Private) => "private",
        Deny::Vis(Visibility::Protected) => "protected",
        Deny::Vis(Visibility::Public) => "public",
    };
    Thrown::error(
        "Error",
        format!(
            "Cannot access {v} property {}::${}",
            lossless(classes[cls as usize].name.as_bytes()),
            lossless(name),
        ),
    )
}

/// Resolve `name` on `cls` to the storage key to use, or the access error.
pub(crate) fn prop_key(
    classes: &[ClassEntry],
    cls: ClassId,
    scope: Option<ClassId>,
    name: &PhpStr,
) -> Result<PhpStr, Thrown> {
    match resolve_prop(classes, cls, scope, name) {
        PropRes::Slot(k) => Ok(k),
        PropRes::Dynamic => Ok(name.clone()),
        PropRes::Denied(vis) => Err(prop_access_err(classes, cls, name.as_bytes(), vis)),
    }
}

/// php's `zend_check_property_access`: is the object slot stored under `key`
/// the one `$obj->name` reaches from `scope`? Returns its unmangled name if so
/// (drives `get_object_vars`, `foreach` over an object, and friends).
pub(crate) fn slot_accessible(
    classes: &[ClassEntry],
    cls: ClassId,
    scope: Option<ClassId>,
    key: &PhpStr,
) -> Option<PhpStr> {
    let entry = &classes[cls as usize];
    let name = match entry.props.get(key) {
        Some(pe) => pe.name.clone(),
        // A dynamic property under a mangled name (`(object)["\0A\0b" => 1]`)
        // is accessible (zend_check_property_access).
        None if key.as_bytes().first() == Some(&0) => return Some(key.clone()),
        None => key.clone(), // dynamic property
    };
    let ok = match resolve_prop(classes, cls, scope, &name) {
        PropRes::Slot(k) => &k == key,
        PropRes::Dynamic => *key == name && !entry.props.contains_key(key),
        PropRes::Denied(_) => false,
    };
    ok.then_some(name)
}

/// zend_unmangle_property_name: `"\0A\0b"` -> `b`; other names unchanged.
pub(crate) fn unmangle(name: &PhpStr) -> PhpStr {
    let b = name.as_bytes();
    if b.first() != Some(&0) {
        return name.clone();
    }
    match b[1..].iter().position(|&c| c == 0) {
        Some(i) => PhpStr::from_bytes(&b[i + 2..]),
        None => name.clone(),
    }
}

/// php's visibility-mangled form of an object's storage key (what `(array)`,
/// `serialize` and the debug dumpers see): private keys are already mangled,
/// a declared protected property becomes `"\0*\0name"`, everything else
/// (public / dynamic) stays plain.
pub(crate) fn mangled_prop_key(entry: &ClassEntry, key: &PhpStr) -> PhpStr {
    match entry.props.get(key) {
        Some(pe) if pe.visibility == Visibility::Protected => {
            let mut k = Vec::with_capacity(key.len() + 3);
            k.extend_from_slice(b"\0*\0");
            k.extend_from_slice(key.as_bytes());
            PhpStr::from_bytes(k)
        }
        _ => key.clone(),
    }
}

/// Where a program's class declarations go in the declaration table.
pub(crate) struct DeclRanges {
    pub(crate) top: std::ops::Range<usize>,
    pub(crate) anon: std::ops::Range<usize>,
}

/// A program's user class declarations: (top-level, nested, anonymous).
/// The compiler appends the anonymous ones after the top-level ones.
pub(crate) fn decl_layout(prog: &rhp_bytecode::Program) -> (usize, usize, usize) {
    let user = &prog.classes[prog.num_prelude_classes..];
    let anon = user
        .iter()
        .rev()
        .take_while(|c| is_anon_name(c.name.as_bytes()))
        .count();
    (user.len() - anon, prog.cond_classes.len(), anon)
}

/// A generated anonymous-class name (`Prefix@anonymous\0file:line$n`).
pub(crate) fn is_anon_name(name: &[u8]) -> bool {
    name.windows(10).any(|w| w == b"@anonymous")
}

fn kind_word(k: ClassKind) -> &'static str {
    match k {
        ClassKind::Interface => "interface",
        ClassKind::Trait => "trait",
        ClassKind::Enum => "enum",
        _ => "class",
    }
}

fn lc(bytes: &[u8]) -> Vec<u8> {
    bytes.to_ascii_lowercase()
}

/// `f` of `name` lowercased, without allocating when `name` is lowercase
/// already or short (the run-time lookups by name).
pub(crate) fn with_lc<R>(name: &[u8], f: impl FnOnce(&[u8]) -> R) -> R {
    if !name.iter().any(u8::is_ascii_uppercase) {
        return f(name);
    }
    let mut buf = [0u8; 64];
    match buf.get_mut(..name.len()) {
        Some(b) => {
            b.copy_from_slice(name);
            b.make_ascii_lowercase();
            f(b)
        }
        None => f(&name.to_ascii_lowercase()),
    }
}

impl Vm {
    /// The function table index of `name` (any case, a leading `\\`
    /// dropped), without a copy for a name of up to 64 bytes.
    #[inline]
    pub(crate) fn fn_index(&self, name: &[u8]) -> Option<usize> {
        let n = name.strip_prefix(b"\\").unwrap_or(name);
        with_lc(n, |k| self.fn_names.get(k).copied())
    }
}

fn unit_fn(proto: &Rc<FunctionProto>, unit: UnitId) -> UnitFn {
    UnitFn {
        proto: proto.clone(),
        unit,
    }
}

/// Reorder a resolved member table into php's order: the class's own members
/// in declaration order, then trait members, then everything inherited (the
/// parent's table, itself already in this order, followed by interface
/// members). Only the order changes — which member won is decided by the
/// caller. This is what reflection and `get_class_*` enumerate.
fn php_member_order<K: std::hash::Hash + Eq, V, S: std::hash::BuildHasher + Default>(
    map: IndexMap<K, V, S>,
    first: impl IntoIterator<Item = K>,
) -> IndexMap<K, V, S> {
    let n = map.len();
    let mut taken = vec![false; n];
    let mut order = Vec::with_capacity(n);
    for k in first {
        if let Some(i) = map.get_index_of(&k) {
            if !std::mem::replace(&mut taken[i], true) {
                order.push(i);
            }
        }
    }
    // Already in that order: nothing moves.
    if order.iter().enumerate().all(|(j, &i)| i == j) {
        return map;
    }
    order.extend((0..n).filter(|&i| !taken[i]));
    let mut slots: Vec<Option<(K, V)>> = map.into_iter().map(Some).collect();
    let mut out = IndexMap::with_capacity_and_hasher(n, S::default());
    for i in order {
        if let Some((k, v)) = slots[i].take() {
            out.insert(k, v);
        }
    }
    out
}

thread_local! {
    /// The prelude's classes as linked on this thread (php links its
    /// internal classes once, at startup): requests start from a copy
    /// ([`Vm::install_prelude`]). Taken at the thread's second link, so a
    /// thread that runs one request (the CLI) doesn't pay for it.
    static LINKED_PRELUDE: RefCell<Option<Rc<LinkedPrelude>>> = const { RefCell::new(None) };
    /// Whether this thread has linked the prelude before.
    static PRELUDE_LINKED_ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A linked prelude, as no request has used it yet.
struct LinkedPrelude {
    /// The declarations it was linked from. The compiler caches the prelude
    /// per thread, so every program compiled on the thread shares them.
    protos: Vec<Rc<ClassProto>>,
    classes: Vec<ClassEntry>,
    class_ids: FxHashMap<Vec<u8>, ClassId>,
    class_order: Vec<usize>,
    /// The capacities linking left `classes` and `class_order` with: the
    /// copies keep them, so the request's memory accounting is the same.
    capacity: (usize, usize),
}

/// A request's own copy of linked classes: the tables are shared values
/// (their strings and arrays are copy-on-write, their protos immutable),
/// and each static property gets a fresh cell, aliased between classes as
/// in `classes`. Enum case objects are not copied: the caller makes sure
/// there are none.
fn copy_classes(classes: &[ClassEntry], capacity: usize) -> Vec<ClassEntry> {
    let mut cells: FxHashMap<usize, Rc<RefCell<Value>>> = FxHashMap::default();
    let mut fresh = |c: &Rc<RefCell<Value>>| {
        cells
            .entry(Rc::as_ptr(c) as usize)
            .or_insert_with(|| Rc::new(RefCell::new(c.borrow().copy_slot())))
            .clone()
    };
    let mut out = Vec::with_capacity(capacity.max(classes.len()));
    for e in classes {
        let mut static_props =
            IndexMap::with_capacity_and_hasher(e.static_props.len(), FxBuildHasher);
        for (k, sp) in &e.static_props {
            let sp = StaticProp {
                cell: fresh(&sp.cell),
                default: fresh(&sp.default),
                ..sp.clone()
            };
            static_props.insert(k.clone(), sp);
        }
        out.push(ClassEntry {
            name: e.name.clone(),
            kind: e.kind,
            flags: e.flags,
            parent: e.parent,
            ancestors: e.ancestors.clone(),
            interfaces: e.interfaces.clone(),
            traits: e.traits.clone(),
            methods: e.methods.clone(),
            props: e.props.clone(),
            layout: e.layout.clone(),
            prop_visible: e.prop_visible.clone(),
            own_private: e.own_private.clone(),
            constants: e.constants.clone(),
            static_props,
            enum_cases: Vec::new(),
            enum_backing: e.enum_backing,
            updated: e.updated,
            proto: e.proto.clone(),
            unit: e.unit,
            decl_file: e.decl_file.clone(),
            decl_line: e.decl_line,
            handlers: e.handlers,
            create_object: e.create_object,
            hooked: e.hooked,
            hooked_iter: e.hooked_iter,
            stringable: e.stringable,
            checked_statics: e.checked_statics,
            cache: Default::default(),
            stamp: e.stamp,
            state: e.state,
        });
    }
    out
}

impl Vm {
    /// Link the prelude's classes (the main script's unit 0) into the empty
    /// class table, or copy them from this thread's earlier link when the
    /// program carries the same prelude. A prelude with enum cases (it has
    /// none: the compiler takes only its classes and interfaces) is linked
    /// every time, since each request needs its own case objects.
    pub(crate) fn install_prelude(&mut self, protos: &[Rc<ClassProto>]) -> Result<(), Thrown> {
        debug_assert!(self.classes.is_empty() && self.class_ids.is_empty());
        let linked = LINKED_PRELUDE.with(|c| c.borrow().clone()).filter(|p| {
            p.protos.len() == protos.len()
                && p.protos.iter().zip(protos).all(|(a, b)| Rc::ptr_eq(a, b))
        });
        if let Some(p) = linked {
            self.link_cache.on = true;
            crate::link_cache::forget_dead();
            self.classes = copy_classes(&p.classes, p.capacity.0);
            self.class_ids = p.class_ids.clone();
            self.class_order = Vec::with_capacity(p.capacity.1);
            self.class_order.extend_from_slice(&p.class_order);
            // Each request gets its own enum case objects.
            for id in 0..self.classes.len() {
                if self.classes[id].kind == ClassKind::Enum {
                    let proto = self.classes[id].proto.clone();
                    let unit = self.classes[id].unit;
                    self.materialize_enum_cases(id as ClassId, &proto, unit);
                }
            }
            self.incomplete_class = self.class_ids.get(&b"__php_incomplete_class"[..]).copied();
            self.throwable_class = self.class_ids.get(&b"throwable"[..]).copied();
            return Ok(());
        }
        self.install_classes(protos, 0)?;
        self.install_internal_aliases();
        self.incomplete_class = self.class_ids.get(&b"__php_incomplete_class"[..]).copied();
        self.throwable_class = self.class_ids.get(&b"throwable"[..]).copied();
        if PRELUDE_LINKED_ONCE.with(|l| l.replace(true)) {
            // From the thread's second request on, user classes are cached
            // too (`link_cache`).
            self.link_cache.on = true;
            crate::link_cache::forget_dead();
            let p = LinkedPrelude {
                protos: protos.to_vec(),
                classes: copy_classes(&self.classes, 0),
                class_ids: self.class_ids.clone(),
                class_order: self.class_order.clone(),
                capacity: (self.classes.capacity(), self.class_order.capacity()),
            };
            LINKED_PRELUDE.with(|c| *c.borrow_mut() = Some(Rc::new(p)));
        }
        Ok(())
    }

    /// The extensions' internal class aliases (zend_register_class_alias):
    /// class-table keys for an internal class under another name.
    fn install_internal_aliases(&mut self) {
        for (alias, class) in rhp_builtins::zend::object_handlers::class_aliases() {
            if let Some(&id) = self.class_ids.get(&class.to_ascii_lowercase().into_bytes()) {
                self.class_ids
                    .insert(alias.to_ascii_lowercase().into_bytes(), id);
            }
        }
    }

    /// Link every `ClassProto` of `unit` into the class table, in dependency
    /// order so that `extends`/`implements`/`use` (which may be forward
    /// references) resolve.
    pub(crate) fn install_classes(
        &mut self,
        protos: &[Rc<ClassProto>],
        unit: UnitId,
    ) -> Result<(), Thrown> {
        let mut pending: Vec<&Rc<ClassProto>> = protos.iter().collect();
        loop {
            if pending.is_empty() {
                // All classes linked. Deferred initializers (non-constant
                // class consts / static props / property defaults / enum case
                // values) are evaluated lazily, as php does: a constant on
                // first access, the rest on first use of the class (see
                // `update_class_constants`).
                return Ok(());
            }
            let mut progressed = false;
            let mut i = 0;
            while i < pending.len() {
                if self.deps_ready(pending[i]) {
                    let proto = pending.remove(i);
                    self.link_class(proto, unit, false)?;
                    progressed = true;
                } else {
                    i += 1;
                }
            }
            if !progressed {
                // A remaining class names an unlinked dependency. Before failing,
                // try to autoload it (php autoloads a missing parent/interface/
                // trait while declaring a class), then retry the link loop.
                let missing = self.first_missing_dep(pending[0]);
                if let Some(dep) = &missing {
                    if self.try_autoload(dep)? {
                        continue;
                    }
                }
                let p = pending[0];
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Class \"{}\" not found",
                        lossless(&missing.unwrap_or_else(|| p.name.as_bytes().to_vec()))
                    ),
                ));
            }
        }
    }

    /// Append the user class declarations of `unit`'s program to the flat
    /// declaration table, at the unit's base: the top-level ones, the
    /// nested ones, then the anonymous ones (`DeclareClass` numbers the
    /// first two in that order; anonymous classes are found by name).
    /// Returns the table ranges of the top-level and the anonymous ones.
    pub(crate) fn register_decl_classes(
        &mut self,
        prog: &rhp_bytecode::Program,
        unit: UnitId,
    ) -> DeclRanges {
        let start = self.decl_classes.len();
        debug_assert_eq!(start, self.units[unit as usize].classes as usize);
        let (top, nested, anon) = decl_layout(prog);
        let user = &prog.classes[prog.num_prelude_classes..];
        let ordered = user[..top]
            .iter()
            .chain(prog.cond_classes.iter())
            .chain(user[top..].iter());
        for c in ordered {
            self.decl_classes.push(DeclSlot {
                proto: c.clone(),
                unit,
                done: false,
            });
        }
        let anon_start = start + top + nested;
        DeclRanges {
            top: start..start + top,
            anon: anon_start..anon_start + anon,
        }
    }

    /// The position of each class from `from` on in php's class table: a
    /// file's classes have the slots of that file, in the order they end.
    pub(crate) fn compiled_at(&self, from: usize) -> Vec<usize> {
        let mut at: Vec<usize> = Vec::with_capacity(self.decl_classes.len());
        for file in self.decl_classes.chunk_by(|a, b| a.unit == b.unit) {
            let mut ends: Vec<_> = file.iter().map(|s| s.proto.decl_end).collect();
            ends.sort_unstable();
            let start = at.len();
            let slot = |s: &DeclSlot| start + ends.partition_point(|e| *e < s.proto.decl_end);
            at.extend(file.iter().map(slot));
        }
        let order = self.class_order[from..].iter();
        order.map(|&s| at.get(s).copied().unwrap_or(s)).collect()
    }

    /// Hoist (early-bind) the top-level classes in `range`, in declaration
    /// order, as php's compiler does (zend_compile_class_decl): only a class
    /// with no interfaces (an implicit `Stringable` from `__toString`
    /// counts, as do an enum's and an interface's `extends` list) and no
    /// traits, whose parent — if any — is already declared. The others stay
    /// undeclared until their `DeclareClass` runs.
    pub(crate) fn hoist_decl_classes(&mut self, ranges: DeclRanges) -> Result<(), Thrown> {
        for i in ranges.top.clone() {
            if self.decl_classes[i].done {
                continue;
            }
            let proto = self.decl_classes[i].proto.clone();
            if is_anon_name(proto.name.as_bytes()) {
                continue;
            }
            let early = proto.interfaces.is_empty()
                && proto.traits.is_empty()
                && proto.kind != ClassKind::Enum
                && !(proto.kind == ClassKind::Interface && proto.parent.is_some())
                && !proto
                    .methods
                    .iter()
                    .any(|m| m.name.as_bytes().eq_ignore_ascii_case(b"__tostring"))
                && proto
                    .parent
                    .as_ref()
                    .is_none_or(|p| self.class_ids.contains_key(&lc(p.as_bytes())))
                && self.const_types_resolvable(&proto)
                && !self.hook_variance_unresolved(&proto);
            if !early || self.class_ids.contains_key(&lc(proto.name.as_bytes())) {
                continue;
            }
            if self.link_slot_ex(i, &proto, proto.parent.is_some())? {
                self.decl_classes[i].done = true;
            }
        }
        // Anonymous classes (registered with the file's classes under their
        // generated names) without a parent, interfaces or traits are linked
        // up front; the others when `new class` runs (php links those at
        // run time).
        loop {
            let mut progressed = false;
            for i in ranges.anon.clone() {
                let proto = &self.decl_classes[i].proto;
                if self.decl_classes[i].done
                    || !is_anon_name(proto.name.as_bytes())
                    || proto.parent.is_some()
                    || !proto.interfaces.is_empty()
                    || !proto.traits.is_empty()
                    || self.class_ids.contains_key(&lc(proto.name.as_bytes()))
                    || !self.deps_ready(proto)
                {
                    continue;
                }
                let proto = proto.clone();
                self.link_slot(i, &proto)?;
                self.decl_classes[i].done = true;
                progressed = true;
            }
            if !progressed {
                break;
            }
        }
        Ok(())
    }

    /// Run-time class declaration (`DeclareClass`): link the class now,
    /// autoloading missing dependencies. A no-op if it was hoisted; running
    /// an executed declaration again (a nested class in a function called
    /// twice, a loop) is php's redeclaration error.
    pub(crate) fn declare_class_at(&mut self, slot: usize) -> Result<(), Thrown> {
        let Some(decl) = self.decl_classes.get(slot) else {
            return Ok(());
        };
        if decl.done && !self.decl_runtime.contains(&slot) {
            return Ok(());
        }
        let proto = decl.proto.clone();
        if let Some(&old) = self.class_ids.get(&lc(proto.name.as_bytes())) {
            // zend_class_redeclaration_error: a fatal compile error.
            let old = &self.classes[old as usize];
            let name = lossless(old.name.as_bytes());
            let msg = if old.decl_file.is_empty() {
                format!("Cannot redeclare {} {name}", kind_word(old.kind))
            } else {
                format!(
                    "Cannot redeclare {} {name} (previously declared in {}:{})",
                    kind_word(old.kind),
                    lossless(old.decl_file.as_bytes()),
                    old.decl_line
                )
            };
            return Err(self.fatal_compile_error(&rhp_values::text::bytes(&msg)));
        }
        let deps = proto
            .parent
            .iter()
            .map(|n| ("Class", n))
            .chain(proto.interfaces.iter().map(|n| ("Interface", n)))
            .chain(proto.traits.iter().map(|n| ("Trait", n)));
        // php registers the class (unlinked) before loading its dependencies,
        // so a lookup of it from an autoloader finds it and does not recurse
        // into autoloading it again (it just is not usable yet).
        let self_key = lc(proto.name.as_bytes());
        let marked = self.in_autoload.insert(self_key.clone());
        self.push_linking(&proto);
        let mut failed = None;
        for (what, n) in deps.collect::<Vec<_>>() {
            let loaded = self.class_ids.contains_key(&lc(n.as_bytes()))
                || match self.try_autoload(n.as_bytes()) {
                    Ok(b) => b,
                    Err(e) => {
                        failed = Some(e);
                        break;
                    }
                };
            if !loaded {
                failed = Some(Thrown::error(
                    "Error",
                    format!("{what} \"{}\" not found", lossless(n.as_bytes())),
                ));
                break;
            }
        }
        let used = self.pop_linking();
        if marked {
            self.in_autoload.remove(&self_key);
        }
        if let Some(e) = failed {
            // check_unrecoverable_load_failure: a variance check already
            // relied on this class, so it cannot just go away.
            if used {
                let prefix = format!(
                    "During inheritance of {} with variance dependencies",
                    lossless(proto.name.as_bytes())
                );
                return Err(self.uncaught_fatal(&prefix, e));
            }
            return Err(e);
        }
        self.link_slot(slot, &proto)?;
        self.decl_classes[slot].done = true;
        self.decl_runtime.insert(slot);
        Ok(())
    }

    /// Link the class compiled into `decl_classes` slot `slot`, recording
    /// that slot as its class-table position.
    pub(crate) fn link_slot(&mut self, slot: usize, proto: &Rc<ClassProto>) -> Result<(), Thrown> {
        self.link_slot_ex(slot, proto, false).map(|_| ())
    }

    /// [`Self::link_slot`]; `early`: see [`Self::link_class`].
    fn link_slot_ex(
        &mut self,
        slot: usize,
        proto: &Rc<ClassProto>,
        early: bool,
    ) -> Result<bool, Thrown> {
        let id = self.classes.len();
        if !self.link_class(proto, self.decl_classes[slot].unit, early)? {
            return Ok(false);
        }
        if let Some(o) = self.class_order.get_mut(id) {
            *o = slot;
        }
        Ok(true)
    }

    /// php's num_hooked_prop_variance_checks: a set hook whose value type
    /// names a class not declared yet blocks early binding.
    fn hook_variance_unresolved(&self, p: &ClassProto) -> bool {
        use rhp_bytecode::TypeKind as K;
        let unknown = |t: &TypeHint| {
            t.kinds
                .iter()
                .filter_map(|k| match k {
                    K::Named(n) => Some(n),
                    _ => None,
                })
                .chain(t.groups.iter().flatten())
                .any(|n| !self.class_ids.contains_key(&lc(n.as_bytes())))
        };
        p.props.iter().any(|pp| {
            let Some(set) = &pp.hooks[1] else {
                return false;
            };
            let vt = set.proto.params.first().and_then(|p| p.type_hint.as_ref());
            match (vt, &pp.type_hint) {
                (Some(vt), Some(pt)) => vt != pt && (unknown(vt) || unknown(pt)),
                _ => false,
            }
        })
    }

    pub(crate) fn deps_ready(&self, p: &ClassProto) -> bool {
        let known = |n: &PhpStr| self.class_ids.contains_key(&lc(n.as_bytes()));
        p.parent.as_ref().is_none_or(known)
            && p.interfaces.iter().all(known)
            && p.traits.iter().all(known)
    }

    fn first_missing_dep(&self, p: &ClassProto) -> Option<Vec<u8>> {
        let missing = |n: &PhpStr| {
            if self.class_ids.contains_key(&lc(n.as_bytes())) {
                None
            } else {
                Some(n.as_bytes().to_vec())
            }
        };
        p.parent
            .as_ref()
            .and_then(missing)
            .or_else(|| p.interfaces.iter().find_map(missing))
            .or_else(|| p.traits.iter().find_map(missing))
    }

    /// Link `proto` as the next class. `early`: hoisting (php's early
    /// binding); returns `Ok(false)`, linking nothing, when an inheritance
    /// check needs a class that is not declared yet.
    fn link_class(
        &mut self,
        proto: &Rc<ClassProto>,
        unit: UnitId,
        early: bool,
    ) -> Result<bool, Thrown> {
        if let Some(r) = self.link_from_cache(proto, unit, early) {
            return r;
        }
        if !self.link_rec_begin(proto) {
            return self.link_class_fresh(proto, unit, early);
        }
        let r = self.link_class_fresh(proto, unit, early);
        self.link_rec_end(proto, unit, early, matches!(r, Ok(true)));
        r
    }

    /// [`Self::link_class`] without the cache.
    fn link_class_fresh(
        &mut self,
        proto: &Rc<ClassProto>,
        unit: UnitId,
        early: bool,
    ) -> Result<bool, Thrown> {
        let pending = self.pending_throw.is_some();
        self.check_link(proto)?;
        // zend_do_link_class: a `#[\Deprecated]` trait's use.
        for (i, tname) in proto.traits.iter().enumerate() {
            let tid = self.class_ids[&lc(tname.as_bytes())];
            let dup = proto.traits[..i]
                .iter()
                .any(|t| t.as_bytes().eq_ignore_ascii_case(tname.as_bytes()));
            if !dup {
                self.deprecated_trait_use(tid, proto.name.as_bytes())?;
            }
        }
        let used_traits = self.used_traits(proto);
        let mut tm = self.trait_methods(proto, &used_traits)?;
        if !used_traits.is_empty() {
            self.check_trait_constants(proto, &used_traits)?;
            self.check_trait_props(proto, &used_traits)?;
        }
        let id = self.classes.len() as ClassId;
        let parent = match &proto.parent {
            Some(n) => Some(self.class_ids[&lc(n.as_bytes())]),
            None => None,
        };

        // Methods: parent's table, then traits, then own (override by lc name).
        // An *abstract* method is only a requirement: it must never clobber an
        // already-present concrete method (e.g. a trait's `abstract foo()`
        // alongside a concrete `foo()` inherited from the parent class).
        let mut methods: MethodTable = parent
            .map(|p| (*self.classes[p as usize].methods).clone())
            .unwrap_or_default();
        let parent_methods = parent.map(|p| &self.classes[p as usize].methods);
        let insert_method = |methods: &mut MethodTable, k: MethodName, mut m: ResolvedMethod| {
            if m.is_abstract {
                if let Some(existing) = methods.get(&k) {
                    if !existing.is_abstract {
                        return; // keep the concrete method
                    }
                }
            }
            // do_inheritance_check_on_method: the prototype and the
            // ZEND_ACC_CHANGED flag against the parent's method.
            m.root = id;
            m.changed = false;
            if let Some(pm) = parent_methods.and_then(|pms| pms.get(&k)) {
                let private = pm.visibility == Visibility::Private;
                m.changed = private || pm.changed;
                if !(private && !pm.is_abstract) && k[..] != *b"__construct" {
                    m.root = pm.root;
                }
            }
            methods.insert(k, m);
        };
        let trait_order: Vec<MethodName> = tm.concrete.keys().cloned().collect();
        for (k, m) in std::mem::take(&mut tm.concrete) {
            // Trait methods adopt the using class as their defining class.
            insert_method(
                &mut methods,
                k,
                ResolvedMethod {
                    defining_class: id,
                    prototype: None,
                    ..m
                },
            );
        }
        // Final, static, visibility and signature rules: `inherit`.
        for m in &proto.methods {
            insert_method(
                &mut methods,
                lc(m.name.as_bytes()).into(),
                ResolvedMethod {
                    proto: m.proto.clone(),
                    unit,
                    defining_class: id,
                    visibility: m.visibility,
                    is_static: m.is_static,
                    is_abstract: m.is_abstract,
                    is_final: m.is_final,
                    prototype: None,
                    root: id,
                    changed: false,
                },
            );
        }
        // Abstract trait methods are bound after the parent's methods: one
        // that is already there is checked against it (`inherit`), the
        // others are added.
        for (k, m) in &tm.abstracts {
            if !methods.contains_key(&k[..]) {
                insert_method(
                    &mut methods,
                    k[..].into(),
                    ResolvedMethod {
                        defining_class: id,
                        prototype: None,
                        ..m.clone()
                    },
                );
            }
        }
        // php copies interface methods into the implementing class's function
        // table (do_inherit_iface_method): an abstract class / interface lists
        // the abstract methods it inherits from its interfaces.
        // (Built-in prelude classes implement their interfaces natively.)
        let ifaces_for_methods: &[PhpStr] =
            if self.internal_classes > 0 || proto.kind == ClassKind::Interface {
                &proto.interfaces
            } else {
                &[]
            };
        for iname in ifaces_for_methods {
            let iid = self.class_ids[&lc(iname.as_bytes())];
            for (k, m) in self.classes[iid as usize].methods.iter() {
                // An enum's cases()/from()/tryFrom() are the engine's
                // (zend_enum_register_funcs), not UnitEnum's abstract ones.
                if proto.kind == ClassKind::Enum
                    && matches!(&k[..], b"cases" | b"from" | b"tryfrom")
                {
                    continue;
                }
                if !methods.contains_key(k) {
                    methods.insert(k.clone(), m.clone());
                }
            }
        }
        let mut own_methods: Vec<MethodName> = proto
            .methods
            .iter()
            .map(|m| lc(m.name.as_bytes()).into())
            .collect();
        // A prelude class lists its methods in its stub's order, as php's
        // internal classes do.
        if self.internal_classes == 0 {
            let rows = rhp_bytecode::signatures::class_methods(proto.name.as_bytes());
            if !rows.is_empty() {
                own_methods.sort_by_cached_key(|k| {
                    rows.iter()
                        .find(|m| m.name.as_bytes().eq_ignore_ascii_case(k))
                        .map_or(u16::MAX, |m| m.order)
                });
            }
        }
        let mut methods = php_member_order(methods, own_methods.into_iter().chain(trait_order));

        // Instance properties, flattened. A redeclared public/protected property
        // keeps its inherited slot (same plain key, same position); a property
        // whose inherited declaration is a parent *private* gets a fresh slot
        // appended, leaving the parent's private slot in place (php shadowing).
        let mut props: IndexMap<PhpStr, PropEntry, FxBuildHasher> = parent
            .map(|p| (*self.classes[p as usize].props).clone())
            .unwrap_or_default();
        let mut prop_visible: FxHashMap<PhpStr, PhpStr> = parent
            .map(|p| (*self.classes[p as usize].prop_visible).clone())
            .unwrap_or_default();
        let mut own_private: FxHashMap<PhpStr, PhpStr> = FxHashMap::default();
        let classes = &self.classes;
        let mut declare = |props: &mut IndexMap<PhpStr, PropEntry, FxBuildHasher>,
                           mut pe: PropEntry|
         -> Result<(), String> {
            // Redeclaring an inherited public/protected property keeps its
            // root declaration as the prototype.
            let mut fresh_slot = false;
            if let Some(inh) = prop_visible.get(&pe.name).and_then(|k| props.get(k)) {
                // A virtual property has no slot: the redeclaration gets its
                // own, after the inherited ones (do_inherit_property).
                fresh_slot = inh.virt && !pe.virt;
                inherit_prop(classes, &proto.name, inh, &mut pe)?;
            }
            let key = prop_storage_key(&proto.name, &pe.name, pe.visibility);
            if fresh_slot {
                props.shift_remove(&key);
            }
            prop_visible.insert(pe.name.clone(), key.clone());
            if pe.visibility == Visibility::Private {
                own_private.insert(pe.name.clone(), key.clone());
            }
            props.insert(key, pe);
            Ok(())
        };
        let mut link_err: Option<String> = parent.and_then(|p| {
            let of = &self.classes[p as usize];
            static_prop_errors(&self.classes, proto, &used_traits, of)
        });
        // zend_enum_register_props: `name` (and a backed enum's `value`) are
        // public readonly properties.
        if proto.kind == ClassKind::Enum {
            let mut add = |name: &str, kind: rhp_bytecode::TypeKind| {
                let ty = TypeHint {
                    nullable: false,
                    intersection: false,
                    kinds: vec![kind],
                    groups: Vec::new(),
                    group_pos: Vec::new(),
                    explicit_null: false,
                };
                let r = declare(
                    &mut props,
                    PropEntry {
                        name: PhpStr::from(name),
                        default: Value::Null,
                        init: None,
                        visibility: Visibility::Public,
                        set_visibility: Some(Visibility::Protected),
                        declaring_class: id,
                        prototype: id,
                        ty: Some(Rc::new(ty)),
                        readonly: true,
                        no_default: true,
                        hooks: None,
                        virt: false,
                        is_final: false,
                        is_abstract: false,
                        unset_slot: false,
                        shadowed: None,
                    },
                );
                if let Err(e) = r {
                    link_err.get_or_insert(e);
                }
            };
            add("name", rhp_bytecode::TypeKind::String);
            match proto.enum_backing {
                Some(rhp_bytecode::EnumBacking::Int) => add("value", rhp_bytecode::TypeKind::Int),
                Some(rhp_bytecode::EnumBacking::Str) => {
                    add("value", rhp_bytecode::TypeKind::String)
                }
                None => {}
            }
        }
        for pp in &proto.props {
            let (default, init) = match &pp.default {
                PropDefaultProto::Const(v) => (v.clone(), None),
                PropDefaultProto::None => (Value::Null, None),
                // Placeholder until update_class_constants evaluates it.
                PropDefaultProto::Init(thunk) => (Value::Null, Some(unit_fn(thunk, unit))),
            };
            let hooks = pp.has_hooks().then(|| {
                Rc::new(pp.hooks.clone().map(|h| {
                    h.map(|h| ResolvedMethod {
                        proto: h.proto,
                        unit,
                        defining_class: id,
                        visibility: if pp.visibility == Visibility::Private {
                            Visibility::Private
                        } else {
                            Visibility::Public
                        },
                        is_static: false,
                        is_abstract: h.is_abstract,
                        is_final: h.is_final,
                        prototype: None,
                        root: id,
                        changed: false,
                    })
                }))
            });
            let r = declare(
                &mut props,
                PropEntry {
                    name: pp.name.clone(),
                    default,
                    init,
                    visibility: pp.visibility,
                    // zend_declare_typed_property: a public readonly
                    // property is protected(set) unless it says public(set).
                    set_visibility: match pp.set_visibility {
                        Some(Visibility::Public) => None,
                        None if pp.visibility == Visibility::Public
                            && (pp.is_readonly || proto.flags.is_readonly) =>
                        {
                            Some(Visibility::Protected)
                        }
                        sv => sv,
                    },
                    declaring_class: id,
                    prototype: id,
                    ty: pp.type_hint.clone().map(Rc::new),
                    readonly: pp.is_readonly || proto.flags.is_readonly,
                    no_default: matches!(pp.default, PropDefaultProto::None),
                    hooks,
                    virt: pp.is_virtual,
                    // private(set) properties are implicitly final.
                    is_final: pp.is_final || pp.set_visibility == Some(Visibility::Private),
                    is_abstract: pp.is_abstract,
                    unset_slot: false,
                    shadowed: None,
                },
            );
            if let Err(e) = r {
                link_err.get_or_insert(e);
            }
        }
        // Trait properties follow the class's own (php binds traits after
        // compiling the class body); one the class declares itself is skipped.
        for tname in &proto.traits {
            let tid = self.class_ids[&lc(tname.as_bytes())];
            for pe in self.classes[tid as usize].props.values().cloned() {
                // (Conflicts were checked by check_trait_props.)
                if proto.props.iter().any(|pp| pp.name == pe.name) {
                    continue;
                }
                let hooks = pe.hooks.as_ref().map(|h| {
                    Rc::new(h.as_ref().clone().map(|m| {
                        m.map(|m| ResolvedMethod {
                            defining_class: id,
                            ..m
                        })
                    }))
                });
                let r = declare(
                    &mut props,
                    PropEntry {
                        declaring_class: id,
                        prototype: id,
                        hooks,
                        ..pe
                    },
                );
                if let Err(e) = r {
                    link_err.get_or_insert(e);
                }
            }
        }
        drop(declare);
        // Interface properties (do_interface_implementation): a property the
        // class declares is checked against it, any other one is added.
        for iname in &proto.interfaces {
            let iid = self.class_ids[&lc(iname.as_bytes())];
            for ipe in self.classes[iid as usize].props.values() {
                match prop_visible
                    .get(&ipe.name)
                    .and_then(|k| props.get_index_of(k))
                {
                    Some(i) => {
                        let mut pe = props[i].clone();
                        if pe.declaring_class == ipe.declaring_class {
                            continue;
                        }
                        let r = inherit_prop(&self.classes, &proto.name, ipe, &mut pe);
                        match r {
                            Ok(()) => props[i] = pe,
                            Err(e) => {
                                link_err.get_or_insert(e);
                            }
                        }
                    }
                    None => {
                        prop_visible.insert(ipe.name.clone(), ipe.name.clone());
                        props.insert(ipe.name.clone(), ipe.clone());
                    }
                }
            }
        }
        if link_err.is_none() {
            if let Err((msg, line)) =
                verify_hooked_props(&self.classes, &proto.name, id, &mut props)
            {
                let own = parent.is_none() && line != 0;
                let line = if own { line } else { proto.decl_line };
                return Err(self.link_fatal_at(proto, line, 64, &msg));
            }
        }
        if let Some(msg) = link_err {
            return Err(self.link_fatal(proto, 64, &msg));
        }
        let hooked = props.values().any(|pe| pe.hooks.is_some());
        // zend_compile_prop_decl sets get_iterator for the class compiling
        // the hook; zend_do_inheritance copies the parent's. A trait's
        // properties are bound without it (except on Windows). The hooks of
        // a prelude class stand for the C's property handlers, which foreach
        // does not call.
        let hooked_iter = self.internal_classes > 0 && proto.props.iter().any(|p| p.has_hooks())
            || parent.is_some_and(|p| self.classes[p as usize].hooked_iter);

        // Static properties (inherited slots alias; redeclared get a fresh cell).
        let mut static_props: IndexMap<Vec<u8>, StaticProp, FxBuildHasher> = parent
            .map(|p| self.classes[p as usize].static_props.clone())
            .unwrap_or_default();
        // A redeclared inherited public/protected static keeps the root
        // declaration as its prototype.
        let static_proto = |props: &IndexMap<Vec<u8>, StaticProp, FxBuildHasher>, name: &[u8]| {
            props
                .get(name)
                .filter(|inh| inh.visibility != Visibility::Private)
                .map_or(id, |inh| inh.prototype)
        };
        for tname in &proto.traits {
            let tid = self.class_ids[&lc(tname.as_bytes())];
            for (k, sp) in self.classes[tid as usize].static_props.clone() {
                // Each using class gets its own cell, seeded from the trait's
                // (an unevaluated initializer is re-run in the using class).
                let v = sp.default.borrow().clone();
                let prototype = static_proto(&static_props, &k);
                static_props.insert(
                    k,
                    StaticProp {
                        cell: Rc::new(RefCell::new(v.clone())),
                        default: Rc::new(RefCell::new(v)),
                        init: sp.init.clone(),
                        visibility: sp.visibility,
                        declaring_class: id,
                        prototype,
                        ty: sp.ty.clone(),
                        set_visibility: sp.set_visibility,
                        is_final: sp.is_final,
                    },
                );
            }
        }
        for sp in &proto.static_props {
            let cell = Rc::new(RefCell::new(Value::Null));
            let init = match &sp.init {
                ConstInitProto::Const(v) => {
                    *cell.borrow_mut() = v.clone();
                    None
                }
                ConstInitProto::Thunk(thunk) => Some(unit_fn(thunk, unit)),
            };
            let prototype = static_proto(&static_props, sp.name.as_bytes());
            let default = cell.borrow().clone();
            // A typed static without a default starts uninitialized.
            if sp.type_hint.is_some() && !sp.has_default {
                *cell.borrow_mut() = Value::Undef;
            }
            static_props.insert(
                sp.name.as_bytes().to_vec(),
                StaticProp {
                    default: Rc::new(RefCell::new(default)),
                    cell,
                    init,
                    visibility: sp.visibility,
                    declaring_class: id,
                    prototype,
                    ty: sp.type_hint.clone().map(Rc::new),
                    set_visibility: match sp.set_visibility {
                        Some(Visibility::Public) => None,
                        sv => sv,
                    },
                    // private(set) is final.
                    is_final: sp.is_final || sp.set_visibility == Some(Visibility::Private),
                },
            );
        }

        let checked_statics = static_props
            .values()
            .any(|sp| sp.ty.is_some() || sp.set_visibility.is_some());

        // Class constants.
        self.check_const_inheritance(proto, parent)?;
        self.check_const_types(proto, parent)?;
        // A parent's private constants are not inherited (do_inherit_constant).
        let mut constants: IndexMap<Vec<u8>, ClassConst, FxBuildHasher> = parent
            .map(|p| {
                self.classes[p as usize]
                    .constants
                    .iter()
                    .filter(|(_, c)| c.visibility != Visibility::Private)
                    .map(|(k, c)| (k.clone(), c.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for tname in &proto.traits {
            let tid = self.class_ids[&lc(tname.as_bytes())];
            for (k, c) in self.classes[tid as usize]
                .constants
                .iter()
                .map(|(k, c)| (k.clone(), c.clone()))
                .collect::<Vec<_>>()
            {
                constants.insert(
                    k,
                    ClassConst {
                        declaring_class: id,
                        ..c
                    },
                );
            }
        }
        // Constants are inherited from implemented interfaces too (their flattened
        // maps already include their own parent interfaces'); a parent class's
        // constant takes precedence, so don't overwrite.
        for iname in &proto.interfaces {
            let iid = self.class_ids[&lc(iname.as_bytes())];
            for (k, cc) in self.classes[iid as usize]
                .constants
                .iter()
                .map(|(k, c)| (k.clone(), c.clone()))
                .collect::<Vec<_>>()
            {
                constants.entry(k).or_insert(cc);
            }
        }
        for c in &proto.constants {
            let (v, init) = match &c.value {
                ConstInitProto::Const(v) => (v.clone(), None),
                // Placeholder until first access evaluates it.
                ConstInitProto::Thunk(thunk) => {
                    (Value::Null, Some(ConstInit::Expr(unit_fn(thunk, unit))))
                }
            };
            constants.insert(
                c.name.as_bytes().to_vec(),
                ClassConst {
                    value: v,
                    visibility: c.visibility,
                    declaring_class: id,
                    init,
                    visited: false,
                    ty: c.type_hint.clone().map(Rc::new),
                    is_final: c.is_final,
                    deprecated: deprecated_const(&c.meta.attributes, false, unit),
                },
            );
        }
        let own_consts = proto.constants.iter().map(|c| c.name.as_bytes().to_vec());
        let trait_consts: Vec<Vec<u8>> = proto
            .traits
            .iter()
            .flat_map(|t| {
                let tid = self.class_ids[&lc(t.as_bytes())];
                self.classes[tid as usize]
                    .constants
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect();
        // (an internal class declares its constants after it has inherited
        // its parent's: zend_register_internal_class_ex)
        let mut constants = if self.internal_classes == 0 && parent.is_some() {
            constants
        } else {
            php_member_order(constants, own_consts.chain(trait_consts))
        };

        // Ancestors = self + parent's + each interface's closure.
        let mut ancestors = vec![id];
        if let Some(p) = parent {
            ancestors.extend(self.classes[p as usize].ancestors.iter().copied());
        }
        for iname in &proto.interfaces {
            let iid = self.class_ids[&lc(iname.as_bytes())];
            ancestors.push(iid);
            ancestors.extend(self.classes[iid as usize].ancestors.iter().copied());
        }
        ancestors.sort_unstable();
        ancestors.dedup();

        // php's `zend_do_implement_interfaces`: parent's list, then own direct
        // interfaces (deduped), then for each own interface its inherited
        // interfaces appended in reverse (`zend_do_inherit_interfaces`).
        // Without own interfaces php inherits the parent's list through
        // `zend_do_inherit_interfaces`, which walks it backwards.
        let mut interfaces: Vec<ClassId> = Vec::new();
        if self.internal_classes == 0 {
            // A built-in (prelude) class, registered the way php registers
            // internal ones: its own `__toString` implements Stringable when
            // its methods are registered, then the parent's interfaces are
            // inherited (backwards), then each declared interface is
            // implemented (`zend_class_implements`) with its own parents
            // appended backwards.
            let stringable = self.class_ids.get(&b"stringable"[..]).copied();
            let declares_to_string = proto.kind != ClassKind::Interface
                && proto
                    .methods
                    .iter()
                    .any(|m| m.name.as_bytes().eq_ignore_ascii_case(b"__toString"));
            if let (true, Some(sid)) = (declares_to_string, stringable) {
                interfaces.push(sid);
            }
            let add_with_parents = |interfaces: &mut Vec<ClassId>, iid: ClassId| {
                let ce_num = interfaces.len();
                for &inh in self.classes[iid as usize].interfaces.iter().rev() {
                    if !interfaces[..ce_num].contains(&inh) {
                        interfaces.push(inh);
                    }
                }
            };
            if let Some(p) = parent {
                for &inh in self.classes[p as usize].interfaces.iter().rev() {
                    if !interfaces.contains(&inh) {
                        interfaces.push(inh);
                    }
                }
            }
            for iname in &proto.interfaces {
                let iid = self.class_ids[&lc(iname.as_bytes())];
                if !interfaces.contains(&iid) {
                    interfaces.push(iid);
                    add_with_parents(&mut interfaces, iid);
                }
            }
        } else {
            // php's `zend_do_link_class`: with own interfaces the parent's
            // list is copied as is; without, `zend_do_inherit_interfaces`
            // inherits it walking backwards.
            if let Some(p) = parent {
                interfaces = self.classes[p as usize].interfaces.to_vec();
                if proto.interfaces.is_empty() {
                    interfaces.reverse();
                }
            }
            let num_parent = interfaces.len();
            for iname in &proto.interfaces {
                let iid = self.class_ids[&lc(iname.as_bytes())];
                if !interfaces.contains(&iid) {
                    interfaces.push(iid);
                }
            }
            let num_direct = interfaces.len();
            for i in num_parent..num_direct {
                let iid = interfaces[i];
                let ce_num = interfaces.len();
                for &inh in self.classes[iid as usize].interfaces.iter().rev() {
                    if !interfaces[..ce_num].contains(&inh) {
                        interfaces.push(inh);
                    }
                }
            }
        }
        // A `__toString` imported from a trait: php adds Stringable at link
        // time (the compiler only sees the class's own methods).
        if proto.kind != ClassKind::Trait && methods.contains_key(&b"__tostring"[..]) {
            if let Some(&sid) = self.class_ids.get(&b"stringable"[..]) {
                if !ancestors.contains(&sid) {
                    interfaces.push(sid);
                    ancestors.push(sid);
                    ancestors.sort_unstable();
                }
            }
        }
        let traits: Vec<ClassId> = proto
            .traits
            .iter()
            .map(|t| self.class_ids[&lc(t.as_bytes())])
            .collect();

        let parent_entry = parent.map(|p| &self.classes[p as usize]);
        let internal = proto.decl_file.is_empty();
        let reg = internal
            .then(|| rhp_builtins::zend::object_handlers::registered(proto.name.as_bytes()))
            .flatten();
        let handlers = reg
            .map(|r| r.handlers)
            .or_else(|| parent_entry.and_then(|p| p.handlers));
        let create_object = reg.map_or_else(
            || parent_entry.is_some_and(|p| p.create_object),
            |r| r.create_object,
        );
        let flags = link_flags(proto, parent_entry.map(|p| p.flags), handlers, internal);
        let stringable = handlers.is_some_and(|t| t.cast_object.is_some())
            || methods.contains_key(&b"__tostring"[..]);

        self.class_ids.insert(lc(proto.name.as_bytes()), id);
        // Not compiled into a slot (prelude): after everything compiled so far.
        self.class_order.push(self.decl_classes.len());
        let layout = rhp_values::PropLayout::new(props.keys().cloned());
        // (They live as long as the class: no room to grow.)
        methods.shrink_to_fit();
        props.shrink_to_fit();
        prop_visible.shrink_to_fit();
        own_private.shrink_to_fit();
        constants.shrink_to_fit();
        static_props.shrink_to_fit();
        self.classes.push(ClassEntry {
            name: proto.name.clone(),
            kind: proto.kind,
            flags,
            parent,
            ancestors: ancestors.into(),
            interfaces: interfaces.into(),
            traits: traits.into(),
            methods: Rc::new(methods),
            props: Rc::new(props),
            layout,
            prop_visible: Rc::new(prop_visible),
            own_private: Rc::new(own_private),
            constants: Rc::new(constants),
            static_props,
            enum_cases: Vec::new(),
            enum_backing: proto.enum_backing,
            updated: false,
            proto: proto.clone(),
            unit,
            decl_file: proto.decl_file.clone(),
            decl_line: proto.decl_line,
            handlers,
            create_object,
            hooked,
            hooked_iter,
            stringable,
            checked_statics,
            cache: Default::default(),
            stamp: crate::link_cache::fresh_stamp(),
            state: 0,
        });
        let inherits_hooks = {
            let e = &self.classes[id as usize];
            e.parent
                .into_iter()
                .chain(e.interfaces.iter().copied())
                .any(|c| self.classes[c as usize].hooked)
        };
        if (hooked || inherits_hooks) && self.internal_classes > 0 {
            self.verify_hook_types(id)?;
        }
        if proto.kind == ClassKind::Enum {
            self.materialize_enum_cases(id, proto, unit);
        }
        if self.internal_classes > 0
            && !proto.decl_file.is_empty()
            && !self.inheritance_checks(id, early, &tm.abstracts)?
        {
            self.classes.pop();
            self.class_ids.remove(&lc(proto.name.as_bytes()));
            // The id is used again: entries naming it as a scope go.
            self.flush_lookup_caches();
            self.class_order.pop();
            return Ok(false);
        }
        // php verifies abstractness last, after the inheritance checks.
        if self.internal_classes > 0 {
            self.interface_handlers(id)?;
        }
        if matches!(proto.kind, ClassKind::Class | ClassKind::Enum) && self.internal_classes > 0 {
            self.verify_abstract_class(id)?;
        }
        if self.internal_classes > 0 {
            self.check_override(id)?;
            // An error handler threw on an interface handler's warning (or,
            // `pending`, on a compile diagnostic before the link).
            if !pending {
                if let Some(t) = self.pending_throw.take() {
                    return Err(t);
                }
            }
        }
        Ok(true)
    }

    /// Enum cases: one singleton object per case, exposed as a public class
    /// constant, so `E::Case` resolves through `FetchClassConst`.
    pub(crate) fn materialize_enum_cases(&mut self, id: ClassId, proto: &ClassProto, unit: UnitId) {
        self.classes[id as usize].enum_cases.clear();
        for case in &proto.enum_cases {
            let (value, init) = match &case.value {
                None => (None, None),
                Some(ConstInitProto::Const(v)) => (Some(v.clone()), None),
                // The backing value is filled in on first access.
                Some(ConstInitProto::Thunk(t)) => (
                    Some(Value::Null),
                    Some(ConstInit::EnumCase(unit_fn(t, unit))),
                ),
            };
            let obj = self.new_enum_case(id, &case.name, value);
            let constants = Rc::make_mut(&mut self.classes[id as usize].constants);
            match constants.get_mut(case.name.as_bytes()) {
                // (The entry is an earlier request's.)
                Some(c) if c.declaring_class == id && matches!(c.value, Value::Object(_)) => {
                    c.value = Value::Object(obj.clone());
                    c.init = init;
                    c.deprecated = deprecated_const(&case.meta.attributes, true, unit);
                    self.classes[id as usize].enum_cases.push(obj);
                    continue;
                }
                _ => {}
            }
            constants.insert(
                case.name.as_bytes().to_vec(),
                ClassConst {
                    value: Value::Object(obj.clone()),
                    visibility: Visibility::Public,
                    declaring_class: id,
                    init,
                    visited: false,
                    ty: None,
                    is_final: false,
                    deprecated: deprecated_const(&case.meta.attributes, true, unit),
                },
            );
            self.classes[id as usize].enum_cases.push(obj);
        }
    }

    /// An E_COMPILE_ERROR (64) / E_ERROR (1) raised while linking `proto`,
    /// reported at its declaration.
    pub(crate) fn link_fatal(&mut self, proto: &ClassProto, level: i64, msg: &str) -> Thrown {
        self.link_fatal_at(proto, proto.decl_line, level, msg)
    }

    /// [`Vm::link_fatal`] at a line of its own.
    pub(crate) fn link_fatal_at(
        &mut self,
        proto: &ClassProto,
        line: u32,
        level: i64,
        msg: &str,
    ) -> Thrown {
        if rhp_builtins::soap::throw_fatal(self, level, &rhp_values::text::bytes(msg)) {
            return Thrown::Exit(255);
        }
        let trace = self.fatal_trace();
        let file = proto.decl_file.as_bytes().to_vec();
        let line = i64::from(line);
        self.last_error = Some((
            level,
            rhp_values::text::bytes(msg).into_owned(),
            file.clone(),
            line,
        ));
        self.display_error_trace(
            level,
            "Fatal error",
            &rhp_values::text::bytes(msg),
            &file,
            line,
            &trace,
        );
        self.destructibles.clear();
        Thrown::Exit(255)
    }

    /// php's zend_verify_abstract_class: a class that is not declared
    /// abstract must implement every abstract method and property hook.
    fn verify_abstract_class(&mut self, id: ClassId) -> Result<(), Thrown> {
        let e = &self.classes[id as usize];
        let explicit = e.flags.is_abstract;
        let mut names: Vec<String> = Vec::new();
        for m in e.methods.values() {
            if m.is_abstract && (!explicit || m.visibility == Visibility::Private) {
                names.push(format!(
                    "{}::{}",
                    cname(&self.classes, m.defining_class),
                    lossless(m.proto.name.as_bytes())
                ));
            }
        }
        if !explicit {
            for pe in e.props.values() {
                for h in pe.hooks.iter().flat_map(|h| h.iter().flatten()) {
                    if h.is_abstract {
                        names.push(format!(
                            "{}::{}",
                            cname(&self.classes, h.defining_class),
                            lossless(h.proto.name.as_bytes())
                        ));
                    }
                }
            }
        }
        if names.is_empty() {
            return Ok(());
        }
        let cnt = names.len();
        let s = if cnt > 1 { "s" } else { "" };
        let mut list = names.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        if cnt > 3 {
            list.push_str(", ...");
        }
        let n = cname(&self.classes, id);
        let kind = crate::link_checks::kind_uc(e.kind);
        let msg = if !explicit && !is_anon_name(e.name.as_bytes()) && e.kind != ClassKind::Enum {
            format!(
                "{kind} {n} contains {cnt} abstract method{s} and must therefore be declared abstract or implement the remaining method{s} ({list})"
            )
        } else {
            format!("{kind} {n} must implement {cnt} abstract method{s} ({list})")
        };
        let proto = e.proto.clone();
        Err(self.link_fatal(&proto, 1, &msg))
    }

    /// Build an enum case's singleton object: an instance of the enum class with
    /// a read-only `name` property (and `value` for a backed enum).
    fn new_enum_case(
        &mut self,
        class_id: ClassId,
        name: &PhpStr,
        value: Option<Value>,
    ) -> ObjectHandle {
        // The id is assigned on first access (see `touch_enum_case`).
        let oid = 0;
        let mut properties = self.blank_props(class_id);
        properties.insert(PhpStr::from("name"), Value::Str(name.clone()));
        if let Some(v) = value {
            properties.insert(PhpStr::from("value"), v);
        }
        Rc::new(RefCell::new(ObjectData::new(class_id, oid, properties)))
    }

    /// Resolve a `ClassRef` (in the context of frame `top`) to a `ClassId`.
    pub(crate) fn resolve_class(&self, top: usize, class: ClassRef) -> Result<ClassId, Thrown> {
        match class {
            ClassRef::Name(nidx) => {
                self.resolve_class_by_str(&self.stack[top].proto.names[nidx as usize])
            }
            // zend_fetch_class's messages.
            ClassRef::SelfClass => self.stack[top].defining_class.ok_or_else(|| {
                Thrown::error(
                    "Error",
                    "Cannot access \"self\" when no class scope is active",
                )
            }),
            ClassRef::ParentClass => {
                let d = self.stack[top].defining_class.ok_or_else(|| {
                    Thrown::error(
                        "Error",
                        "Cannot access \"parent\" when no class scope is active",
                    )
                })?;
                self.classes[d as usize].parent.ok_or_else(|| {
                    Thrown::error(
                        "Error",
                        "Cannot access \"parent\" when current class scope has no parent",
                    )
                })
            }
            ClassRef::StaticClass => self.stack[top].called_class.ok_or_else(|| {
                Thrown::error(
                    "Error",
                    "Cannot access \"static\" when no class scope is active",
                )
            }),
            ClassRef::Dynamic(reg) => {
                let v = crate::deref(&self.reg_get(top, reg));
                match v {
                    Value::Str(s) => self.resolve_class_by_name(s.as_bytes()),
                    Value::Object(h) => Ok(h.borrow().class),
                    Value::Closure(_) => self.resolve_class_by_name(b"Closure"),
                    _ => Err(Thrown::error(
                        "Error",
                        "Class name must be a valid object or a string",
                    )),
                }
            }
        }
    }

    /// Like [`Self::resolve_class`], but on a miss for a by-name reference it runs the
    /// registered autoloaders and retries (php's autoloading). `self`/`parent`/
    /// `static` and object refs never autoload.
    pub(crate) fn resolve_class_autoload(
        &mut self,
        top: usize,
        class: ClassRef,
    ) -> Result<ClassId, Thrown> {
        match self.resolve_class(top, class) {
            Ok(id) => Ok(id),
            Err(e) => {
                let name: Option<Vec<u8>> = match class {
                    ClassRef::Name(nidx) => Some(
                        self.stack[top].proto.names[nidx as usize]
                            .as_bytes()
                            .to_vec(),
                    ),
                    ClassRef::Dynamic(reg) => match self.reg_r(top, reg)? {
                        crate::Value::Str(s) => Some(s.as_bytes().to_vec()),
                        _ => None,
                    },
                    _ => None,
                };
                // `new class …` whose dependencies were not available at
                // load: declare it now (php's DECLARE_ANON_CLASS).
                if let Some(n) = name.as_ref().filter(|n| is_anon_name(n)) {
                    let slot = self
                        .decl_classes
                        .iter()
                        .position(|d| !d.done && d.proto.name.as_bytes() == &n[..]);
                    if let Some(slot) = slot {
                        self.declare_class_at(slot)?;
                        return self.resolve_class_by_name(n);
                    }
                }
                match name {
                    Some(n) if self.try_autoload(&n)? => self.resolve_class_by_name(&n),
                    _ => Err(e),
                }
            }
        }
    }

    /// Run the registered autoloaders for `name` (php passes the FQCN without a
    /// leading `\`) until the class resolves. Returns whether it became defined.
    pub(crate) fn try_autoload(&mut self, name: &[u8]) -> Result<bool, Thrown> {
        let fqcn = name.strip_prefix(b"\\").unwrap_or(name).to_vec();
        if self.resolve_class_by_name(&fqcn).is_ok() {
            return Ok(true);
        }
        // zend_lookup_class_ex: an invalid class name never reaches the
        // autoloaders (zend_is_valid_class_name). Neither does an empty name
        // nor a lone "\" (GH-23232, php 8.5.11).
        if fqcn.is_empty()
            || !fqcn
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\\' || b >= 0x80)
        {
            return Ok(false);
        }
        let key = lc(&fqcn);
        if !self.in_autoload.insert(key.clone()) {
            return Ok(false); // already being autoloaded further up the stack
        }
        self.autoload_depths.push(self.stack.len());
        let r = (|| {
            // php walks the live list: a loader may (un)register loaders,
            // itself included.
            let mut i = 0;
            while let Some(loader) = self.autoloaders.get(i).cloned() {
                self.run_autoloader(loader.clone(), crate::Value::str(fqcn.clone()))?;
                i = self.autoloader_next(i, &loader);
                if self.resolve_class_by_name(&fqcn).is_ok() {
                    return Ok(true);
                }
            }
            Ok(false)
        })();
        self.autoload_depths.pop();
        self.in_autoload.remove(&key);
        r
    }

    /// The built-in `Closure` class (a closure value's class).
    pub(crate) fn closure_class(&self) -> Option<ClassId> {
        self.resolve_class_by_name(b"Closure").ok()
    }

    /// The class of an object value; a closure is a `Closure` object.
    pub(crate) fn value_class(&self, v: &Value) -> Option<ClassId> {
        match v {
            Value::Object(h) => Some(h.borrow().class),
            Value::Closure(_) => self.closure_class(),
            _ => None,
        }
    }

    pub(crate) fn resolve_class_by_name(&self, name: &[u8]) -> Result<ClassId, Thrown> {
        // A leading namespace separator is insignificant; otherwise match the
        // full (namespaced) name — class names resolve with no global fallback.
        let n = name.strip_prefix(b"\\").unwrap_or(name);
        // Through the VM's cache of names held as bytes; a hit is checked
        // against the class's name (a removed class's id may be reused).
        let hash = crate::lookup_cache::fold_hash(n);
        let named = |id: ClassId| {
            self.classes
                .get(id as usize)
                .is_some_and(|c| c.name.as_bytes().eq_ignore_ascii_case(n))
        };
        if let Some(id) = self.class_bytes.get(hash).filter(|&id| named(id)) {
            return Ok(id);
        }
        match with_lc(n, |k| self.class_ids.get(k).copied()) {
            Some(id) => {
                if named(id) {
                    self.class_bytes.put(hash, id);
                }
                Ok(id)
            }
            None => Err(Thrown::error(
                "Error",
                format!("Class \"{}\" not found", lossless(n)),
            )),
        }
    }

    /// [`Vm::resolve_class_by_name`] for a name a proto holds, through the
    /// VM's class-name cache (php's FETCH_CLASS run-time cache slot).
    #[inline]
    pub(crate) fn resolve_class_by_str(&self, name: &PhpStr) -> Result<ClassId, Thrown> {
        if let Some(hit) = self.class_names.get(name) {
            let id = hit.at as ClassId;
            // The string that last found it (removing a class empties the
            // cache), else a hit whose class has the name.
            if hit.same_key {
                return Ok(id);
            }
            if self
                .classes
                .get(id as usize)
                .is_some_and(|c| c.name.as_bytes().eq_ignore_ascii_case(name.as_bytes()))
            {
                self.class_names.refresh(name);
                return Ok(id);
            }
        }
        // Cached whatever the class is named (an alias, a leading `\\`):
        // a hit by another string with the same hash is checked above.
        let id = self.resolve_class_by_name(name.as_bytes())?;
        self.class_names.put(name, id);
        Ok(id)
    }

    pub(crate) fn class(&self, id: ClassId) -> &ClassEntry {
        &self.classes[id as usize]
    }

    /// Is a member with `vis` declared in `declaring` accessible from `caller`?
    pub(crate) fn check_access(
        &self,
        caller: Option<ClassId>,
        declaring: ClassId,
        vis: Visibility,
    ) -> bool {
        match vis {
            Visibility::Public => true,
            Visibility::Private => caller == Some(declaring),
            Visibility::Protected => match caller {
                // Accessible within the class hierarchy (either direction).
                Some(c) => {
                    self.classes[c as usize].ancestors.contains(&declaring)
                        || self.classes[declaring as usize].ancestors.contains(&c)
                }
                None => false,
            },
        }
    }

    /// php's static-property visibility check (`zend_std_get_static_property_with_info`):
    /// a private is reachable only from its declaring class; a protected from
    /// any class related to the root declaration's class.
    pub(crate) fn static_prop_accessible(&self, caller: Option<ClassId>, sp: &StaticProp) -> bool {
        match sp.visibility {
            Visibility::Public => true,
            Visibility::Private => caller == Some(sp.declaring_class),
            Visibility::Protected => {
                caller == Some(sp.declaring_class)
                    || protected_ok(&self.classes, caller, sp.prototype)
            }
        }
    }

    pub(crate) fn access_err(
        &self,
        what: &str,
        class: ClassId,
        member: &[u8],
        vis: Visibility,
    ) -> Thrown {
        let v = match vis {
            Visibility::Private => "private",
            Visibility::Protected => "protected",
            Visibility::Public => "public",
        };
        Thrown::error(
            "Error",
            format!(
                "Cannot access {v} {what} {}::{}{}",
                lossless(self.classes[class as usize].name.as_bytes()),
                if what == "property" { "$" } else { "" },
                lossless(member),
            ),
        )
    }

    /// The cell of static property `name` (a proto's) of `cls`, through the
    /// class's lookup cache, when frame `top` may access it and there is
    /// nothing left to do first: the class's initializers ran and it is no
    /// trait (what [`Vm::check_static_prop_access`] and
    /// [`Vm::static_prop_cell`] then do with nothing to report). `None`:
    /// take that path.
    #[inline]
    pub(crate) fn static_prop_plain(
        &self,
        top: usize,
        cls: ClassId,
        name: &PhpStr,
    ) -> Option<&StaticProp> {
        let ce = &self.classes[cls as usize];
        if !ce.updated || ce.kind == ClassKind::Trait {
            return None;
        }
        let sp = match ce.cache.static_prop(name) {
            Some(i) => match ce.static_props.get_index(i) {
                Some((k, sp)) if k[..] == *name.as_bytes() => sp,
                _ => return None,
            },
            None => {
                let (i, _, sp) = ce.static_props.get_full(name.as_bytes())?;
                ce.cache.put_static_prop(name, i, ce.static_props.len());
                sp
            }
        };
        if sp.init.is_some() || !self.static_prop_accessible(self.stack[top].defining_class, sp) {
            return None;
        }
        Some(sp)
    }

    pub(crate) fn static_prop_cell(
        &mut self,
        class_id: ClassId,
        name: &[u8],
    ) -> Result<Rc<RefCell<Value>>, Thrown> {
        if self.classes[class_id as usize]
            .static_props
            .contains_key(name)
        {
            self.update_class_constants(class_id)?;
            if self.classes[class_id as usize].kind == ClassKind::Trait {
                let msg = format!(
                    "Accessing static trait property {}::${} is deprecated, it should only be accessed on a class using the trait",
                    lossless(self.classes[class_id as usize].name.as_bytes()),
                    lossless(name)
                );
                self.diag(rhp_builtins::E_DEPRECATED, &rhp_values::text::bytes(&msg))?;
            }
        }
        self.classes[class_id as usize]
            .static_props
            .get(name)
            .map(|sp| sp.cell.clone())
            .ok_or_else(|| {
                Thrown::error(
                    "Error",
                    format!(
                        "Access to undeclared static property {}::${}",
                        lossless(self.classes[class_id as usize].name.as_bytes()),
                        lossless(name)
                    ),
                )
            })
    }

    /// A handle for a new object (rhp_values::handles). A reused handle
    /// drops what the engine still keeps under it (a freed generator's
    /// state, a freed object's unset typed property flags).
    pub(crate) fn alloc_object_id(&mut self) -> u32 {
        if !self.generators.is_empty() {
            self.drop_freed_generators();
        }
        let id = rhp_values::alloc_object_id();
        if !self.generators.is_empty() {
            drop(self.gen_remove(id));
            self.gen_table_changed();
        }
        if !self.unset_typed_props.is_empty() {
            self.unset_typed_props.remove(&id);
        }
        if !self.readonly_reinit.is_empty() {
            self.readonly_reinit.remove(&id);
        }
        id
    }

    /// An empty property table for an object of `class_id`.
    pub(crate) fn blank_props(&self, class_id: ClassId) -> rhp_values::PropTable {
        rhp_values::PropTable::with_layout(&self.classes[class_id as usize].layout)
    }

    /// Whether objects of `cls` record their creation site (file, line and
    /// trace) at creation, before any constructor runs
    /// (zend_default_exception_new).
    pub(crate) fn is_throwable(&self, cls: ClassId) -> bool {
        match self.throwable_class {
            Some(t) => self.classes[cls as usize].ancestors.contains(&t),
            None => self.class_implements(cls, b"Throwable"),
        }
    }

    /// Allocate a fresh instance of `class_id`, materializing property defaults.
    pub(crate) fn new_object(&mut self, class_id: ClassId) -> ObjectHandle {
        let throwable = self.is_throwable(class_id);
        let obj = self.make_object(class_id, throwable);
        self.track_destructible(&obj);
        obj
    }

    /// [`Vm::new_object`], not yet on the destructor list.
    #[inline]
    pub(crate) fn make_object(&mut self, class_id: ClassId, throwable: bool) -> ObjectHandle {
        let id = self.alloc_object_id();
        let mut properties = self.blank_props(class_id);
        for (i, pe) in self.classes[class_id as usize].props.values().enumerate() {
            // An uninitialized typed or a virtual property's slot stays empty.
            if !pe.starts_uninit() && !pe.virt {
                if let Some(s) = properties.slot_mut(i) {
                    *s = pe.default.clone();
                }
            }
        }
        let obj = Rc::new(RefCell::new(ObjectData::new(class_id, id, properties)));
        if throwable {
            self.init_throwable(&obj);
        }
        obj
    }

    /// Look up a method (flattened table) by name on `class_id`.
    pub(crate) fn lookup_method(&self, class_id: ClassId, name: &[u8]) -> Option<ResolvedMethod> {
        let methods = &self.classes[class_id as usize].methods;
        with_lc(name, |k| methods.get(k).cloned())
    }

    /// [`Vm::lookup_method`] for a name a proto holds (an `INIT_METHOD_CALL`
    /// operand), through the class's lookup cache.
    #[inline]
    pub(crate) fn lookup_method_str(
        &self,
        class_id: ClassId,
        name: &PhpStr,
    ) -> Option<ResolvedMethod> {
        let e = &self.classes[class_id as usize];
        if let Some(hit) = e.cache.method(name) {
            if let Some((k, m)) = e.methods.get_index(hit.at) {
                if hit.same_key {
                    return Some(m.clone());
                }
                if k.eq_ignore_ascii_case(name.as_bytes()) {
                    e.cache.refresh_method(name);
                    return Some(m.clone());
                }
            }
        }
        let (i, _, m) = with_lc(name.as_bytes(), |k| e.methods.get_full(k))?;
        e.cache.put_method(name, i, e.methods.len());
        Some(m.clone())
    }

    /// Push a frame for a method call, binding `$this` and the LSB classes.
    #[allow(clippy::too_many_arguments)] // VM call-dispatch frame setup
    pub(crate) fn enter_method(
        &mut self,
        top: usize,
        method: &ResolvedMethod,
        this: Option<ObjectHandle>,
        called_class: ClassId,
        dst: Reg,
        base: Reg,
        argc: u16,
    ) -> Result<(), Thrown> {
        let args = Args::Window { top, base, argc };
        self.push_method_frame(method, this, called_class, args, dst)
    }

    /// Push a frame for the method that a call site remembers, the general
    /// way.
    #[inline(never)]
    pub(crate) fn enter_target(
        &mut self,
        top: usize,
        t: &'static Target,
        this: Option<ObjectHandle>,
        called_class: ClassId,
        call: CallRegs,
    ) -> Result<(), Thrown> {
        let CallRegs { dst, base, argc } = call;
        let args = Args::Window { top, base, argc };
        let class = t.class.expect("a method's class");
        let sites = t.sites;
        self.push_method_of(
            &t.f.proto,
            t.f.unit,
            sites,
            class,
            this,
            called_class,
            args,
            dst,
        )
    }

    /// Push a method frame.
    pub(crate) fn push_method_frame(
        &mut self,
        method: &ResolvedMethod,
        this: Option<ObjectHandle>,
        called_class: ClassId,
        args: Args<'_>,
        dst: Reg,
    ) -> Result<(), Thrown> {
        let class = method.defining_class;
        self.push_method_of(
            &method.proto,
            method.unit,
            std::ptr::null(),
            class,
            this,
            called_class,
            args,
            dst,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn push_method_of(
        &mut self,
        callee: &Rc<FunctionProto>,
        unit: UnitId,
        sites: *const Cell<Site>,
        class: ClassId,
        this: Option<ObjectHandle>,
        called_class: ClassId,
        args: Args<'_>,
        dst: Reg,
    ) -> Result<(), Thrown> {
        let mut frame = self.new_frame(callee.clone(), unit, dst);
        frame.sites = sites;
        if let (Some(this_cv), Some(obj)) = (callee.this_cv, this) {
            frame.regs[this_cv as usize] = Value::Object(obj);
        }
        frame.defining_class = Some(class);
        frame.called_class = Some(called_class);
        frame.internal_caller = self.stack.last().is_some_and(|f| f.proto.is_internal());
        self.bind_frame(&mut frame, args, Some(self.caller_strict()))?;
        self.bind_superglobals(&mut frame);
        if callee.starts_as_generator() {
            self.deliver_generator(frame);
            return Ok(());
        }
        self.stack.push(frame);
        Ok(())
    }

    /// Run a deferred-initializer thunk in `class_id`'s scope.
    pub(crate) fn run_init_thunk(
        &mut self,
        thunk: &UnitFn,
        class_id: ClassId,
    ) -> Result<Value, Thrown> {
        self.run_proto_sync(
            thunk.clone(),
            None,
            Some(class_id),
            Some(class_id),
            Vec::new(),
            None,
        )
    }

    /// php's `update_property`: a property initializer is checked against the
    /// declared type in strict mode (only int -> float widening).
    fn verify_prop_init_type(
        &self,
        v: Value,
        ty: &TypeHint,
        decl: ClassId,
        name: &[u8],
    ) -> Result<Value, Thrown> {
        match self.check_one(&v, ty, true, Some(decl)) {
            Ok(None) => Ok(v),
            Ok(Some(c)) => Ok(c),
            Err(()) => Err(Thrown::type_error(format!(
                "Cannot assign {} to property {}::${} of type {}",
                rhp_builtins::zval_value_name(self, &v),
                lossless(self.classes[decl as usize].name.as_bytes()),
                lossless(name),
                self.prop_type_string(ty, decl, None),
            ))),
        }
    }

    /// php's `zend_verify_class_constant_type` (strict; int -> float widens).
    fn verify_class_const_type(
        &self,
        v: Value,
        ty: &TypeHint,
        decl: ClassId,
        name: &[u8],
    ) -> Result<Value, Thrown> {
        match self.check_one(&v, ty, true, Some(decl)) {
            Ok(None) => Ok(v),
            Ok(Some(c)) => Ok(c),
            Err(()) => {
                let tn = rhp_builtins::zval_type_name(self, &v);
                Err(Thrown::type_error(format!(
                    "Cannot assign {} to class constant {}::{} of type {}",
                    tn,
                    lossless(self.classes[decl as usize].name.as_bytes()),
                    lossless(name),
                    self.type_string_resolved(ty, Some(decl), None),
                )))
            }
        }
    }

    /// Read class constant `name` of `cls`, evaluating its initializer first if
    /// it is still pending (php's `zend_update_class_constant`). `display` is
    /// the class as written at the access site (`self`, `parent`, a name), used
    /// in the cycle error; `in_const_expr` is true when the access itself
    /// comes from a constant expression (only those mark the constant as
    /// visited, exactly like php's `zend_get_class_constant_ex`).
    pub(crate) fn class_const_value(
        &mut self,
        cls: ClassId,
        name: &[u8],
        display: &[u8],
        in_const_expr: bool,
    ) -> Result<Option<Value>, Thrown> {
        let r = self.class_const_value_inner(cls, name, display, in_const_expr)?;
        if let Some(Value::Object(h)) = &r {
            self.touch_enum_case(h);
        }
        Ok(r)
    }

    /// An enum case object gets its object id when its constant is first
    /// evaluated (php creates case objects lazily).
    pub(crate) fn touch_enum_case(&mut self, h: &ObjectHandle) {
        if h.borrow().id == 0 {
            let id = self.alloc_object_id();
            h.borrow_mut().id = id;
        }
    }

    /// [`Vm::touch_enum_case`] for every case of enum `cls`, in order.
    pub(crate) fn touch_enum_cases(&mut self, cls: ClassId) {
        let cases = self.classes[cls as usize].enum_cases.clone();
        for h in &cases {
            self.touch_enum_case(h);
        }
    }

    fn class_const_value_inner(
        &mut self,
        cls: ClassId,
        name: &[u8],
        display: &[u8],
        in_const_expr: bool,
    ) -> Result<Option<Value>, Thrown> {
        let Some(c) = self.classes[cls as usize].constants.get(name) else {
            return Ok(None);
        };
        let Some(init) = c.init.clone() else {
            return Ok(Some(c.value.clone()));
        };
        let decl = c.declaring_class;
        let c_ty = c.ty.clone();
        // An inherited constant is evaluated (once) in its declaring class.
        let owner = if decl != cls && self.classes[decl as usize].constants.contains_key(name) {
            decl
        } else {
            cls
        };
        if owner != cls && self.classes[owner as usize].constants[name].init.is_none() {
            let v = self.classes[owner as usize].constants[name].value.clone();
            self.note_class_change(cls, name, Some(&v));
            let e = Rc::make_mut(&mut self.classes[cls as usize].constants)
                .get_mut(name)
                .unwrap();
            e.value = v.clone();
            e.init = None;
            return Ok(Some(v));
        }
        if in_const_expr {
            if self.classes[owner as usize].constants[name].visited {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Cannot declare self-referencing constant {}::{}",
                        lossless(display),
                        lossless(name)
                    ),
                ));
            }
            Rc::make_mut(&mut self.classes[owner as usize].constants)
                .get_mut(name)
                .unwrap()
                .visited = true;
        }
        let r = match &init {
            ConstInit::Expr(t) | ConstInit::EnumCase(t) => self.run_init_thunk(t, decl),
        };
        if in_const_expr {
            if let Some(e) = Rc::make_mut(&mut self.classes[owner as usize].constants).get_mut(name)
            {
                e.visited = false;
            }
        }
        let mut v = r?;
        if let (ConstInit::Expr(_), Some(ty)) = (&init, &c_ty) {
            v = self.verify_class_const_type(v, ty, decl, name)?;
        }
        // Evaluation may have completed it re-entrantly; finish it only once.
        let e = Rc::make_mut(&mut self.classes[owner as usize].constants)
            .get_mut(name)
            .unwrap();
        if e.init.is_some() {
            e.init = None;
            match init {
                ConstInit::Expr(_) => e.value = v,
                ConstInit::EnumCase(_) => {
                    if let Value::Object(h) = &e.value {
                        h.borrow_mut().props_mut().insert(PhpStr::from("value"), v);
                    }
                }
            }
        }
        let value = e.value.clone();
        self.note_class_change(owner, name, Some(&value));
        if owner != cls {
            self.note_class_change(cls, name, Some(&value));
            let e = Rc::make_mut(&mut self.classes[cls as usize].constants)
                .get_mut(name)
                .unwrap();
            e.value = value.clone();
            e.init = None;
        }
        Ok(Some(value))
    }

    /// php's `zend_update_class_constants`: on first use of a class (object
    /// creation, static-property access, enum case listing, reflection),
    /// evaluate every pending initializer — parent first, then the class's
    /// constants, instance-property defaults and static properties.
    pub(crate) fn update_class_constants(&mut self, cls: ClassId) -> Result<(), Thrown> {
        if self.classes[cls as usize].updated {
            return Ok(());
        }
        self.note_class_change(cls, b"\0update", None);
        self.touch_enum_cases(cls);
        if let Some(p) = self.classes[cls as usize].parent {
            self.update_class_constants(p)?;
        }
        let pending_consts: Vec<Vec<u8>> = self.classes[cls as usize]
            .constants
            .iter()
            .filter(|(_, c)| c.init.is_some())
            .map(|(k, _)| k.clone())
            .collect();
        for name in pending_consts {
            let display = self.classes[cls as usize].name.as_bytes().to_vec();
            self.class_const_value(cls, &name, &display, false)?;
        }
        let pending_props: Vec<PhpStr> = self.classes[cls as usize]
            .props
            .iter()
            .filter(|(_, p)| p.init.is_some())
            .map(|(k, _)| k.clone())
            .collect();
        for name in pending_props {
            let pe = &self.classes[cls as usize].props[&name];
            let decl = pe.declaring_class;
            let thunk = pe.init.clone();
            // An inherited default was already evaluated by the parent.
            let inherited = if decl != cls {
                self.classes[decl as usize]
                    .props
                    .get(&name)
                    .filter(|dp| dp.init.is_none())
                    .map(|dp| dp.default.clone())
            } else {
                None
            };
            let ty = pe.ty.clone();
            let shown = pe.name.clone();
            let v = match (inherited, thunk) {
                (Some(v), _) => v,
                (None, Some(t)) => {
                    let v = self.run_init_thunk(&t, decl)?;
                    match ty {
                        Some(ty) => self.verify_prop_init_type(v, &ty, decl, shown.as_bytes())?,
                        None => v,
                    }
                }
                (None, None) => continue,
            };
            self.note_class_change(cls, name.as_bytes(), Some(&v));
            if let Some(pe) = Rc::make_mut(&mut self.classes[cls as usize].props).get_mut(&name) {
                pe.default = v;
                pe.init = None;
            }
        }
        let pending_statics: Vec<Vec<u8>> = self.classes[cls as usize]
            .static_props
            .iter()
            .filter(|(_, p)| p.init.is_some())
            .map(|(k, _)| k.clone())
            .collect();
        for name in pending_statics {
            let sp = &self.classes[cls as usize].static_props[&name];
            let (decl, cell, thunk) = (sp.declaring_class, sp.cell.clone(), sp.init.clone());
            let default = sp.default.clone();
            let ty = sp.ty.clone();
            // An inherited slot aliases the parent's cell (already updated).
            if decl == cls {
                if let Some(t) = thunk {
                    let mut v = self.run_init_thunk(&t, cls)?;
                    if let Some(ty) = ty {
                        v = self.verify_prop_init_type(v, &ty, cls, &name)?;
                    }
                    self.note_class_change(cls, &name, Some(&v));
                    *default.borrow_mut() = v.clone();
                    *cell.borrow_mut() = v;
                }
            }
            if let Some(sp) = self.classes[cls as usize].static_props.get_mut(&name) {
                sp.init = None;
            }
        }
        if let Some(backing) = self.classes[cls as usize].enum_backing {
            self.build_backed_enum_table(cls, backing)?;
        }
        self.classes[cls as usize].updated = true;
        self.note_class_change(cls, b"\0updated", None);
        Ok(())
    }

    /// php's `zend_enum_build_backed_enum_table`: every case value must have
    /// the enum's backing type, and no two cases may share a value. On
    /// failure the class stays un-updated, so the next use raises again.
    fn build_backed_enum_table(
        &self,
        cls: ClassId,
        backing: rhp_bytecode::EnumBacking,
    ) -> Result<(), Thrown> {
        use rhp_bytecode::EnumBacking;
        let entry = &self.classes[cls as usize];
        let mut seen: Vec<(Value, PhpStr)> = Vec::with_capacity(entry.enum_cases.len());
        for case in &entry.enum_cases {
            let o = case.borrow();
            let name = match o.props().get(&PhpStr::from("name")) {
                Some(Value::Str(s)) => s.clone(),
                _ => PhpStr::from(""),
            };
            let v = o
                .props()
                .get(&PhpStr::from("value"))
                .cloned()
                .unwrap_or(Value::Null);
            let ok = matches!(
                (&v, backing),
                (Value::Int(_), EnumBacking::Int) | (Value::Str(_), EnumBacking::Str)
            );
            if !ok {
                let tn = match &v {
                    Value::Bool(_) => "bool",
                    Value::Int(_) => "int",
                    Value::Float(_) => "float",
                    Value::Str(_) => "string",
                    Value::Array(_) => "array",
                    Value::Null => "null",
                    Value::Resource(_) => "resource",
                    _ => "object",
                };
                return Err(Thrown::type_error(format!(
                    "Enum case type {} does not match enum backing type {}",
                    tn,
                    match backing {
                        EnumBacking::Int => "int",
                        EnumBacking::Str => "string",
                    }
                )));
            }
            let dup = seen.iter().find(|(sv, _)| match (sv, &v) {
                (Value::Int(a), Value::Int(b)) => a == b,
                (Value::Str(a), Value::Str(b)) => a.as_bytes() == b.as_bytes(),
                _ => false,
            });
            if let Some((_, first)) = dup {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Duplicate value in enum {} for cases {} and {}",
                        lossless(entry.name.as_bytes()),
                        lossless(first.as_bytes()),
                        lossless(name.as_bytes()),
                    ),
                ));
            }
            seen.push((v, name));
        }
        Ok(())
    }
}
