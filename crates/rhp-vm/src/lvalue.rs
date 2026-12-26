//! Array element reads and lvalue paths (the cursor opcodes): nested writes,
//! references, unset, variable variables and ArrayAccess.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use rhp_builtins as builtins;
use rhp_builtins::zend::object_handlers::DimType;
use rhp_bytecode::{FunctionProto, Instr, Reg, TypeKind};
use rhp_values::text::lossless;
use rhp_values::{
    conv, ArrayKey, ClassId, ObjectData, ObjectHandle, PhpArray, PhpStr, Thrown, Value,
};

use crate::classes::PropRes;
use crate::{classes, deref, scope, Vm};

/// The open cursor's steps: inline for the usual few, so an element
/// write allocates nothing for its path.
pub(crate) type CursorSteps = smallvec::SmallVec<[CursorStep; 4]>;

/// A pending lvalue step (an evaluated key, an append, or an object property).
#[derive(Clone)]
pub(crate) enum CursorStep {
    Key(Value),
    Append,
    Prop(rhp_values::PhpStr),
}

/// When `$a[k] = $undef` reports its value ([`Vm::undef_src_order`]).
pub(crate) enum UndefSrc {
    /// Before the write (a property, an offsetSet argument).
    Read,
    /// Once the containers were fetched from an object.
    Fetched,
    /// After the element was found, which still holds its old value; before
    /// an element is appended; after a string offset's checks.
    Held,
    /// After the element was made; not when its container is refused.
    Late,
}

/// What [`Vm::undef_src_held`] leaves to do.
pub(crate) enum HeldSrc {
    /// Write null, then throw what the warning's handler threw.
    Write(Option<Thrown>),
    /// The error handler released the string: nothing to write.
    Gone,
}

/// What an open write points into while user code (an error handler,
/// `__toString`) runs: php fetched it already, and goes on writing there
/// when that code gives the variable another value (see [`Vm::hold_target`]).
pub(crate) enum HeldTarget {
    /// The array with the element: its address (php takes no reference, so
    /// neither does this), and the element's own reference.
    Table(usize, Option<Weak<RefCell<Value>>>),
    /// The object with the property.
    Object(Weak<RefCell<ObjectData>>),
}

/// Where a cursor path first meets a property php routes through `__get`
/// (missing or inaccessible on its object, with an unguarded `__get`).
pub(crate) enum MagicSplit {
    /// No such property: the plain path functions handle the whole path.
    Plain,
    /// The final step is such a property of this object.
    Leaf(ObjectHandle, PhpStr),
    /// Step `.0` (not the last) is such a property: writes below it go into
    /// whatever `__get` returns.
    Nested(usize, ObjectHandle, PhpStr),
    /// Step `.0` (a key / append) indexes this ArrayAccess object: the leaf
    /// is `offsetSet`/`offsetUnset`, a deeper path goes through `offsetGet`.
    Offset(usize, ObjectHandle),
    /// Step `.0` reaches a lazy slot (or an undefined property) of this
    /// lazy object: it initializes, and the path continues on the instance.
    Lazy(usize, ObjectHandle),
    /// A property of this `__PHP_Incomplete_Class` object: writing through
    /// it throws.
    Incomplete(ObjectHandle),
}

/// A cursor rooted at a static property with a type or set visibility:
/// entry `at` of class `cls`'s static properties, whose cell was at `cell`.
/// The address is only compared with the open cursor's root. A cursor left
/// open by an exception can leave this behind, but not past its cell: a cell
/// is replaced by an lvalue instruction, which ends in `cursor_release`.
#[derive(Clone, Copy)]
pub(crate) struct StaticRoot {
    cell: *const RefCell<Value>,
    cls: ClassId,
    at: u32,
}

/// The property of a [`StaticRoot`]: what its checks need.
pub(crate) struct StaticInfo {
    pub(crate) cell: Rc<RefCell<Value>>,
    /// The class the property was reached through.
    pub(crate) cls: ClassId,
    pub(crate) name: PhpStr,
    pub(crate) decl: ClassId,
    pub(crate) set_vis: Option<rhp_values::Visibility>,
    pub(crate) ty: Option<Rc<rhp_bytecode::TypeHint>>,
}

/// The operation on a cursor rooted at a static property, for its
/// asymmetric visibility and type checks.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum StaticOp {
    /// `C::$p = v` (ZEND_ASSIGN_STATIC_PROP) or the write of `C::$p[..] = v`.
    Assign,
    /// `C::$p = &$x` (ZEND_ASSIGN_STATIC_PROP_REF).
    Ref,
    /// `C::$p op= v`, `++C::$p` (BP_VAR_RW).
    Rw,
    /// `&C::$p`, `C::$p[] = v` (ZEND_FETCH_STATIC_PROP_W).
    Fetch,
    /// `unset(C::$p[k])` (ZEND_FETCH_STATIC_PROP_UNSET).
    Unset,
}

/// What [`Vm::cursor_through_check`] found.
#[derive(PartialEq)]
pub(crate) enum Through {
    /// Nothing in the way.
    Plain,
    /// The reference target is a readonly / set-restricted property
    /// holding an object: the reference gets a copy.
    Copy,
    /// An unset below an uninitialized such property: nothing to do.
    Stop,
}

/// How an ArrayAccess element is fetched below a nested write (php's
/// BP_VAR_W / BP_VAR_RW / BP_VAR_UNSET).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DimFetch {
    W,
    Rw,
    Unset,
}

/// What an lvalue path is opened for ([`Vm::path_op`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathOp {
    Write,
    /// A compound assignment, or `++`/`--`.
    Rw {
        incdec: bool,
    },
    Unset,
}

/// What follows the steps [`Vm::settle_path`] runs.
enum SettleNext {
    /// A key, `last`: of the whole path.
    Key { last: bool },
    /// The property a compound assignment works on.
    Prop(PhpStr),
}

/// Where an lvalue cursor is rooted.
/// A typed slot a reference is being bound to.
enum RefBind {
    Static(ClassId, PhpStr),
    Prop(ObjectHandle, PhpStr),
}

#[derive(Clone)]
pub(crate) enum CursorRoot {
    /// A register (compiled variable) in the current frame.
    Cv(Reg),
    /// A shared static-property cell.
    Cell(Rc<RefCell<Value>>),
}

/// The fetch kind of a dimension read: php's `BP_VAR_R`, `BP_VAR_IS`
/// (isset / `??`) and `ZEND_FETCH_LIST_R`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum DimMode {
    Read,
    Is,
    List,
}

/// Read the value at a cursor path (Null if any step is absent); non-mutating.
/// Property-name resolution context for cursor paths: the class table and
/// the calling scope, so `$o->p[...]` / `&$o->p` hit the same slot (and the
/// same visibility errors) as a plain `$o->p`.
struct PropCtx<'a> {
    classes: &'a [classes::ClassEntry],
    /// The typed references (writes through one go back to the VM).
    typed: &'a crate::refsrc::TypedRefs,
    scope: Option<ClassId>,
    /// The called (LSB) class, named by asymmetric-visibility errors.
    called: Option<ClassId>,
    /// The write is a `++`/`--` (zend_throw_non_object_error names it).
    incdec: bool,
    /// The path starts at a `Ref` that is only a variable's shared cell
    /// ([`Vm::reg_is_php_ref`]): cleared as a walk enters it.
    root_cell: std::cell::Cell<bool>,
}

impl PropCtx<'_> {
    /// zend_zval_type_name, with the class names this context knows.
    fn type_name(&self, v: &Value) -> String {
        rhp_builtins::zval_type_name_by(v, |o| self.class_name(o))
    }

    /// zend_zval_value_name, with the class names this context knows.
    fn value_name(&self, v: &Value) -> String {
        rhp_builtins::zval_value_name_by(v, |o| self.class_name(o))
    }

    fn class_name(&self, o: &Value) -> Option<Vec<u8>> {
        match o {
            Value::Object(h) => h
                .try_borrow()
                .ok()
                .map(|b| self.classes[b.class as usize].name.as_bytes().to_vec()),
            _ => None,
        }
    }

    /// Storage key for `name` on an instance of `cls`, or the access error.
    fn key(&self, cls: ClassId, name: &PhpStr) -> Result<PhpStr, Thrown> {
        classes::prop_key(self.classes, cls, self.scope, name)
    }

    /// Storage key for writing through `$o->name` (with `rest` steps still to
    /// go): also enforces `private(set)` / `protected(set)`. Writing into an
    /// object held by such a property is allowed (handle semantics); anything
    /// else is php's "Cannot (indirectly) modify private(set) property".
    fn write_key(
        &self,
        od: &ObjectData,
        name: &PhpStr,
        leaf_op: &str,
        rest: &[CursorStep],
    ) -> Result<PhpStr, Thrown> {
        let (key, dynamic) = match classes::resolve_prop(self.classes, od.class, self.scope, name) {
            PropRes::Slot(k) => (k, false),
            PropRes::Dynamic => (name.clone(), true),
            PropRes::Denied(vis) => {
                return Err(classes::prop_access_err(
                    self.classes,
                    od.class,
                    name.as_bytes(),
                    vis,
                ))
            }
        };
        let entry = &self.classes[od.class as usize];
        if dynamic
            && !entry.static_props.is_empty()
            && !entry.methods.contains_key(&b"__get"[..])
            && matches!(
                classes::static_as_instance(self.classes, od.class, self.scope, name),
                Some(None)
            )
        {
            path_diag(
                builtins::E_NOTICE,
                format!(
                    "Accessing static property {}::${} as non static",
                    lossless(entry.name.as_bytes()),
                    lossless(name.as_bytes())
                ),
            );
        }
        if let Err(e) = classes::set_access_ok(self.classes, od.class, self.scope, &key) {
            let holds_object = !rest.is_empty()
                && matches!(od.props().get(&key).map(deref), Some(Value::Object(_)));
            if !holds_object {
                let op = if rest.is_empty() {
                    leaf_op
                } else {
                    "indirectly modify"
                };
                return Err(classes::set_access_err(self.classes, self.called, op, e));
            }
        }
        Ok(key)
    }
}

/// What a read-modify-write fetch holds while an undefined-key warning
/// runs (see [`Vm::cursor_rw_checks`]).
enum RwHold {
    /// The array missing the key at path level `.0` (its clone makes a
    /// write by the handler separate it, as php's GC_ADDREF does).
    Array(usize, PhpArray),
    /// A null root php turns into an array first: destroyed when the
    /// variable no longer holds null.
    RootNull,
}

/// A diagnostic of a read-modify-write fetch: the step it is about, its
/// level and text.
type RwWarning = (usize, i64, String);

/// Where [`assign_path`] stopped for the VM: a write through a typed
/// reference (done by the VM, with the value), or an array that cannot be
/// auto-initialized inside a typed reference / typed property.
enum TypedStop {
    Leaf(Rc<RefCell<Value>>, Value),
    RefInit(Rc<RefCell<Value>>),
    PropInit(ClassId, PhpStr),
    /// The false before the last `.0` steps is an array now; the value is
    /// still to be written, once the deprecation is out.
    False(usize, Value),
}

/// php's promotes_to_array: null, false (and an undefined slot).
fn promotes_to_array(v: &Value) -> bool {
    matches!(v, Value::Null | Value::Undef | Value::Bool(false))
}

thread_local! {
    /// Diagnostics raised inside the pure cursor-path walkers
    /// ([`assign_path`] / [`make_ref_path`] / [`unset_path`]), emitted by
    /// the VM right after the walk ([`Vm::flush_path_diags`]).
    static PATH_DIAGS: RefCell<Vec<(i64, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
    /// The value of the last string offset assignment: the byte written,
    /// or null when none was ([`assign_string_offset`]).
    static STRING_OFFSET_RESULT: RefCell<Option<Value>> = const { RefCell::new(None) };
    /// [`assign_string_offset`] stopped at an object value: the caller
    /// converts it with `__toString` and writes again.
    static STRING_OFFSET_OBJECT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many of a string offset write's diagnostics are out already; the
    /// write waits for them, because a handler that throws prevents it.
    static STRING_OFFSET_SHOWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// [`assign_string_offset`] stopped for diagnostics that are not:
    /// the value.
    static STRING_OFFSET_WAITS: RefCell<Option<Value>> = const { RefCell::new(None) };
}

/// The value of the string offset assignment the last cursor write made,
/// if it made one.
pub(crate) fn take_string_offset_result() -> Option<Value> {
    STRING_OFFSET_RESULT.with(|r| r.borrow_mut().take())
}

fn set_string_offset_result(v: Value) {
    STRING_OFFSET_RESULT.with(|r| *r.borrow_mut() = Some(v));
}

/// A new engine: nothing a walk of an earlier one left behind.
pub(crate) fn reset_path_diags() {
    PATH_DIAGS.with(|d| d.borrow_mut().clear());
}

impl Vm {
    /// Read the value at the current cursor (root + steps) for a compound
    /// assignment / increment: a magic property along the way reads via `__get`.
    pub(crate) fn cursor_read(&mut self, top: usize) -> Result<Value, Thrown> {
        self.cursor_settle_offsets(top)?;
        let mut steps = std::mem::take(&mut self.cursor_steps);
        let r = self.cursor_read_open(top, &mut steps, false, false);
        self.cursor_steps = steps;
        r
    }

    /// The value at the open cursor's whole path `steps`. When the error
    /// handler of an undefined key's warning drops the array missing it,
    /// php goes on with a null of its own: the cursor moves there.
    /// `more`: the path goes on after `steps`.
    fn cursor_read_open(
        &mut self,
        top: usize,
        steps: &mut CursorSteps,
        incdec: bool,
        more: bool,
    ) -> Result<Value, Thrown> {
        loop {
            match self.cursor_magic_split(top, steps) {
                MagicSplit::Plain => {}
                split => return self.cursor_read_split(top, steps, incdec, split),
            }
            match self.cursor_rw_checks(top, steps, incdec, true, more)? {
                None => {
                    self.settle_cast_keys(top, steps);
                    return Ok(self.cursor_read_steps(top, steps));
                }
                // (`++` works on the fetched element, an operator with the
                // fetch of its own is dropped.)
                Some(level) if incdec || level + 1 < steps.len() => {
                    self.cursor_detach();
                    steps.drain(..=level);
                }
                Some(_) => {
                    self.rw_aborted = true;
                    return Ok(Value::Null);
                }
            }
        }
    }

    /// `incdec`: for `++`/`--` (else a compound assignment), which only
    /// changes the error for a string offset.
    pub(crate) fn cursor_read_magic(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        incdec: bool,
    ) -> Result<Value, Thrown> {
        let split = self.cursor_magic_split(top, steps);
        self.cursor_read_split(top, steps, incdec, split)
    }

    fn cursor_read_split(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        incdec: bool,
        split: MagicSplit,
    ) -> Result<Value, Thrown> {
        match split {
            MagicSplit::Incomplete(h) => Err(self.incomplete_error(&h, "modify a property")),
            MagicSplit::Plain => {
                if self
                    .cursor_rw_checks(top, steps, incdec, false, false)?
                    .is_some()
                {
                    self.rw_aborted = true;
                    return Ok(Value::Null);
                }
                Ok(self.cursor_read_steps(top, steps))
            }
            // (A by-reference `__get` result is read as a copy.)
            MagicSplit::Leaf(h, name) => self
                .prop_fetch(top, Value::Object(h), name)
                .map(|v| deref(&v)),
            MagicSplit::Lazy(i, h) => {
                let cell = self.lazy_cursor_cell(&h)?;
                self.with_cursor_root(cell, |vm| vm.cursor_read_magic(top, &steps[i..], incdec))
            }
            MagicSplit::Nested(i, h, name) if self.cursor_hooked(top, &h, &name) => {
                let cell = self.magic_write_cell(top, h, name, false)?;
                let rest = &steps[i + 1..];
                self.with_cursor_root(cell, |vm| vm.cursor_read_magic(top, rest, incdec))
            }
            MagicSplit::Nested(i, h, name) => {
                let got = self.fetching_as(builtins::MagicFetch::Write, |vm| {
                    vm.prop_fetch(top, Value::Object(h), name)
                })?;
                let rest = &steps[i + 1..];
                if let Value::Object(o) = deref(&got) {
                    // An object holds on: its own magic or ArrayAccess
                    // takes the rest of the path.
                    let cell = Rc::new(RefCell::new(Value::Object(o)));
                    return self
                        .with_cursor_root(cell, |vm| vm.cursor_read_magic(top, rest, incdec));
                }
                let cx = PropCtx {
                    classes: &self.classes,
                    typed: &self.typed_refs,
                    scope: self.stack[top].defining_class,
                    called: self.stack[top].called_class,
                    incdec: false,
                    root_cell: Default::default(),
                };
                Ok(read_path(&got, rest, &cx))
            }
            MagicSplit::Offset(i, h) => {
                let key = aa_key(&steps[i]).unwrap_or(Value::Null);
                if i + 1 == steps.len() {
                    return match self.aa_offset_get(&h, key) {
                        // zend_binary_assign_op_obj_dim: no element to work
                        // on. (ArrayObject's read hands out a null.)
                        Err(t)
                            if !incdec && t.is_catchable() && self.spl_array_base(&h).is_none() =>
                        {
                            use rhp_builtins::Host;
                            let cls = h.borrow().class;
                            let e = Thrown::error(
                                "Error",
                                format!(
                                    "Cannot use object of type {} as array",
                                    self.class_name_lossy(cls)
                                ),
                            );
                            Err(self.chain_thrown(e, t))
                        }
                        r => r.map(|v| deref(&v)),
                    };
                }
                let cell = self.aa_fetch_w(&h, &steps[i], key, DimFetch::Rw)?;
                let rest = &steps[i + 1..];
                self.with_cursor_root(cell, |vm| vm.cursor_read_magic(top, rest, incdec))
            }
        }
    }

    /// Put `v` where the open cursor starts. False, changing nothing, when
    /// a type or set visibility has a say in it.
    fn cursor_root_replace(&mut self, top: usize, v: Value) -> bool {
        let rc = match &self.cursor_root {
            CursorRoot::Cv(cv) => match &mut self.stack[top].regs[*cv as usize] {
                Value::Ref(rc) => rc.clone(),
                slot => {
                    *slot = v;
                    return true;
                }
            },
            CursorRoot::Cell(rc) => rc.clone(),
        };
        if self.typed_refs.has(&rc) || self.cursor_static.is_some() {
            return false;
        }
        *rc.borrow_mut() = v;
        true
    }

    /// The error handler of an undefined variable's warning threw `e` while
    /// the variable was fetched to be worked on: php goes on to the next
    /// step, which makes it an array, or refuses it as an object.
    #[cold]
    #[inline(never)]
    pub(crate) fn undef_rw_root_threw(&mut self, top: usize, cv: Reg, e: Thrown) -> Thrown {
        use rhp_builtins::Host;
        if !e.is_catchable() || !self.stack[top].regs[cv as usize].is_undef() {
            return e;
        }
        let f = &self.stack[top];
        let code = &f.proto.code;
        let pc = f.pc();
        match code.get(pc) {
            Some(Instr::LvalKey { .. } | Instr::LvalAppend) => {
                self.stack[top].regs[cv as usize] = Value::Array(PhpArray::new());
                self.cv_define(top, cv);
                e
            }
            Some(Instr::LvalProp { name }) => {
                let what = match code.get(pc + 1) {
                    Some(Instr::FetchLvalRw { .. }) => "assign",
                    Some(Instr::IncDecLval { .. }) => "increment/decrement",
                    _ => "modify",
                };
                let name = lossless(f.proto.names[*name as usize].as_bytes()).into_owned();
                let refused = Thrown::error(
                    "Error",
                    format!("Attempt to {what} property \"{name}\" on null"),
                );
                self.chain_thrown(refused, e)
            }
            _ => e,
        }
    }

    /// Drop the cursor's hold on a by-name / static-property cell once the
    /// write is done, so a value released later (`unset($$n)`) is freed then.
    pub(crate) fn cursor_release(&mut self) {
        self.rw_null_keys = 0;
        self.cursor_static = None;
        self.deferred_undef_src = None;
        self.skip_false_dep = 0;
        self.typed_write_result = None;
        if matches!(self.cursor_root, CursorRoot::Cell(_)) {
            let root = std::mem::replace(&mut self.cursor_root, CursorRoot::Cv(0));
            self.note_root_drop(&root);
        }
    }

    /// `root` is about to go: a cell nothing else holds (a temporary for
    /// what `__get` or offsetGet returned, a variable gone meanwhile) goes
    /// with it.
    #[inline(always)]
    fn note_root_drop(&mut self, root: &CursorRoot) {
        if let CursorRoot::Cell(rc) = root {
            if Rc::strong_count(rc) == 1 && self.release_pending() {
                self.dtor_check = true;
            }
        }
    }

    /// The diagnostics of php's read-for-write fetches along a compound
    /// assignment / `++` path (FETCH_DIM_RW / FETCH_OBJ_RW, then the leaf
    /// read): "Undefined array key" for each key missing from an array (or
    /// indexed under a null about to be autovivified), "Undefined property"
    /// for an absent property, and the "must not be accessed before
    /// initialization" Error for an uninitialized typed one. A container
    /// that is refused is so here, before the operator runs.
    /// `Some(level)`: an error handler dropped the array at that level.
    /// `cast`: also what a float or resource as a key has to say (else the
    /// write says it, see [`Vm::settle_cast_keys`]).
    fn cursor_rw_checks(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        incdec: bool,
        cast: bool,
        more: bool,
    ) -> Result<Option<usize>, Thrown> {
        // `None`: the slot does not exist yet (the write creates it as null).
        let mut cur = Some(deref(&self.cursor_root_value(top)));
        let mut warnings: Vec<RwWarning> = Vec::new();
        // The containers of null and undefined keys, held while the warning
        // runs (GC_ADDREF in slow_index_convert_w and
        // zend_undefined_index_write), with the warning's index.
        let mut holds: Vec<(usize, RwHold)> = Vec::new();
        let mut refused = None;
        for (i, step) in steps.iter().enumerate() {
            cur = match (cur, step) {
                // A string container: no read-modify-write through its offsets.
                (Some(Value::Str(_)), CursorStep::Append) => {
                    self.flush_rw_warnings(top, steps, warnings)?;
                    return Err(Thrown::error(
                        "Error",
                        "[] operator not supported for strings",
                    ));
                }
                (Some(Value::Str(_)), CursorStep::Key(k)) => {
                    self.flush_rw_warnings(top, steps, warnings)?;
                    let cx = PropCtx {
                        classes: &self.classes,
                        typed: &self.typed_refs,
                        scope: self.stack[top].defining_class,
                        called: self.stack[top].called_class,
                        incdec: false,
                        root_cell: Default::default(),
                    };
                    let checked = string_offset(k, false, &cx);
                    self.flush_path_diags()?;
                    checked?;
                    let rest = &steps[i + 1..];
                    return Err(match rest.first() {
                        None if incdec => {
                            Thrown::error("Error", "Cannot increment/decrement string offsets")
                        }
                        None => Thrown::error(
                            "Error",
                            "Cannot use assign-op operators with string offsets",
                        ),
                        Some(_) => string_offset_misuse(rest, false),
                    });
                }
                (c @ (None | Some(Value::Null)), CursorStep::Key(k)) => {
                    let root = i == 0 && c.is_some();
                    if self.rw_key_diag(i, k, cast, &mut warnings) && root {
                        holds.push((warnings.len() - 1, RwHold::RootNull));
                    }
                    match ArrayKey::from_value(&deref(k)) {
                        Some(key) => {
                            if root {
                                holds.push((warnings.len(), RwHold::RootNull));
                            }
                            warnings.push((i, builtins::E_WARNING, undefined_key_msg(&key)))
                        }
                        None => {
                            self.flush_rw_warnings(top, steps, warnings)?;
                            return Err(self.rw_illegal_offset(top, &steps[..=i], k));
                        }
                    }
                    None
                }
                (Some(Value::Array(a)), CursorStep::Key(k)) => {
                    if self.rw_key_diag(i, k, cast, &mut warnings) {
                        holds.push((warnings.len() - 1, RwHold::Array(i, a.clone())));
                    }
                    let Some(key) = ArrayKey::from_value(&deref(k)) else {
                        // The fetch for read-write rejects the key before
                        // the operator runs.
                        self.flush_rw_warnings(top, steps, warnings)?;
                        return Err(self.rw_illegal_offset(top, &steps[..=i], k));
                    };
                    match a.get(&key) {
                        Some(v) => Some(deref(v)),
                        None => {
                            holds.push((warnings.len(), RwHold::Array(i, a.clone())));
                            warnings.push((i, builtins::E_WARNING, undefined_key_msg(&key)));
                            None
                        }
                    }
                }
                // The array false becomes is in place before its deprecation.
                (Some(Value::Bool(false)), CursorStep::Key(_) | CursorStep::Append) => {
                    self.flush_rw_warnings(top, steps, std::mem::take(&mut warnings))?;
                    let made = PhpArray::new();
                    let fetch = incdec || more || i + 1 < steps.len();
                    let quiet = fetch && self.path_is_ref(top, &steps[..i]);
                    if self.false_replace(top, &steps[..=i], &made)? {
                        if !quiet {
                            if let Err(e) = self.diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY) {
                                // (The fetch goes on: `[]` adds its element.)
                                if matches!(step, CursorStep::Append) && made.ref_count() >= 2 {
                                    if !fetch {
                                        self.rw_leaf_threw = true;
                                        return Err(e);
                                    }
                                    self.path_put(top, &steps[..=i], Value::Null);
                                }
                                return Err(e);
                            }
                            // (GC_DELREF(ht) == 0: the handler replaced it.)
                            if made.ref_count() < 2 {
                                return Ok(Some(i));
                            }
                        }
                    } else {
                        if !quiet {
                            self.diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY)?;
                        }
                        self.skip_false_dep += 1;
                    }
                    if let CursorStep::Key(k) = step {
                        self.rw_key_diag(i, k, cast, &mut warnings);
                        match ArrayKey::from_value(&deref(k)) {
                            Some(key) => {
                                warnings.push((i, builtins::E_WARNING, undefined_key_msg(&key)))
                            }
                            None => {
                                self.flush_rw_warnings(top, steps, warnings)?;
                                return Err(self.rw_illegal_offset(top, &steps[..=i], k));
                            }
                        }
                    }
                    None
                }
                (None | Some(Value::Null) | Some(Value::Array(_)), CursorStep::Append) => None,
                (Some(Value::Object(h)), CursorStep::Prop(name)) => {
                    let cls = h.borrow().class;
                    let scope = self.stack[top].defining_class;
                    let (key, dynamic) =
                        match classes::resolve_prop(&self.classes, cls, scope, name) {
                            PropRes::Slot(k) => (k, false),
                            PropRes::Dynamic => (name.clone(), true),
                            PropRes::Denied(_) => {
                                refused = Some(i);
                                break;
                            }
                        };
                    // (What may not be modified indirectly is refused before
                    // the next step is looked at.)
                    let restricted = self
                        .class(cls)
                        .props
                        .get(&key)
                        .is_some_and(|p| p.readonly || p.set_visibility.is_some());
                    // (An uninitialized one is an error of the read.)
                    if restricted
                        && !dynamic
                        && i + 1 < steps.len()
                        && h.borrow().props().contains_key(&key)
                    {
                        self.flush_rw_warnings(top, steps, std::mem::take(&mut warnings))?;
                        holds.clear();
                        self.cursor_readonly_check(top, &steps[..i + 2], false)?;
                    }
                    let present = h.borrow().props().get(&key).map(deref);
                    match present {
                        Some(v) => Some(v),
                        None => {
                            // Absent and typed: never initialized, or unset
                            // with no `__get` to defer to.
                            if let Some(e) = self.typed_slot(cls, &key) {
                                return Err(e);
                            }
                            if dynamic {
                                // zend_std_get_property_ptr_ptr (BP_VAR_RW):
                                // the dynamic-property rules, then the
                                // property exists (null) before the warning.
                                self.flush_rw_warnings(top, steps, std::mem::take(&mut warnings))?;
                                holds.clear();
                                let r = self.check_dynamic_prop_held(top, &h, 1, name);
                                let made = r.is_ok() || std::mem::take(&mut self.dyn_prop_threw);
                                if made {
                                    h.borrow_mut().props_mut().insert(key.clone(), Value::Null);
                                }
                                if r.is_err() {
                                    self.rw_leaf_threw = made && i + 1 == steps.len();
                                    return r.map(|_| None);
                                }
                            }
                            let msg = format!(
                                "Undefined property: {}::${}",
                                lossless(self.class(cls).name.as_bytes()),
                                lossless(name.as_bytes())
                            );
                            if !holds.is_empty() {
                                warnings.push((i, builtins::E_WARNING, msg));
                            } else {
                                self.flush_rw_warnings(top, steps, std::mem::take(&mut warnings))?;
                                if let Err(e) = self.diag(builtins::E_WARNING, &msg) {
                                    // (ZVAL_NULL comes before the warning.)
                                    let mut o = h.borrow_mut();
                                    o.props_mut().get_or_insert_null(key);
                                    self.rw_leaf_threw = i + 1 == steps.len();
                                    return Err(e);
                                }
                            }
                            None
                        }
                    }
                }
                _ => {
                    refused = Some(i);
                    break;
                }
            };
        }
        if holds.is_empty() {
            self.flush_rw_warnings(top, steps, warnings)?;
            return match refused {
                Some(i) => self.rw_refused(top, steps, i, incdec, more),
                None => Ok(None),
            };
        }
        let mut holds = holds.into_iter().peekable();
        for (i, w) in warnings.into_iter().enumerate() {
            let hold = holds.next_if(|(at, _)| *at == i);
            let owners = match &hold {
                Some((_, RwHold::Array(_, a))) => a.ref_count(),
                _ => 0,
            };
            self.rw_warn(top, steps, w)?;
            let Some((_, hold)) = hold else {
                continue;
            };
            let gone = match &hold {
                RwHold::Array(level, a) => (
                    *level,
                    a.ref_count() > owners || !self.path_holds(top, &steps[..*level], a),
                ),
                RwHold::RootNull => (
                    0,
                    !matches!(deref(&self.cursor_root_value(top)), Value::Null),
                ),
            };
            if let (level, true) = gone {
                return Ok(Some(level));
            }
        }
        match refused {
            Some(i) => self.rw_refused(top, steps, i, incdec, more),
            None => Ok(None),
        }
    }

    /// The container before step `at` of a read-modify-write path takes no
    /// such step: the error of the write, which leaves the containers it made
    /// on the way.
    #[cold]
    #[inline(never)]
    fn rw_refused(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        at: usize,
        incdec: bool,
        more: bool,
    ) -> Result<Option<usize>, Thrown> {
        let mut path = CursorSteps::from(steps);
        self.settle_cast_keys(top, &mut path);
        let fetch = more || at + 1 < steps.len();
        if more {
            path.push(CursorStep::Key(Value::Int(0)));
        }
        let was = std::mem::replace(&mut self.incdec_write, incdec);
        let r = self.cursor_write(top, &path, Value::Null);
        self.incdec_write = was;
        let Err(e) = r else {
            return Ok(None);
        };
        // zend_binary_assign_op_obj_dim: read_dimension throws, then the
        // operation on its missing result.
        if !fetch
            && !incdec
            && !matches!(steps[at], CursorStep::Prop(_))
            && matches!(
                deref(&self.cursor_read_steps(top, &steps[..at])),
                Value::Object(_) | Value::Closure(_)
            )
        {
            use rhp_builtins::Host;
            if let Thrown::Error { .. } = e {
                return Err(self.chain_thrown(e.clone(), e));
            }
        }
        Err(e)
    }

    /// The last of `steps`, the key `k`, is none an array takes: php made
    /// the array before it looked.
    #[cold]
    #[inline(never)]
    fn rw_illegal_offset(&mut self, top: usize, steps: &[CursorStep], k: &Value) -> Thrown {
        if let Err(e) = self.cursor_readonly_check(top, steps, false) {
            return e;
        }
        let path = &steps[..steps.len() - 1];
        if matches!(deref(&self.cursor_read_steps(top, path)), Value::Null) {
            self.path_put(top, path, Value::Array(PhpArray::new()));
        }
        self.illegal_array_offset(top, k)
    }

    /// Put `made` where the last of `steps` finds false. False, changing
    /// nothing, when a type has a say in it.
    fn false_replace(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        made: &PhpArray,
    ) -> Result<bool, Thrown> {
        let path = &steps[..steps.len() - 1];
        if path.is_empty() {
            return Ok(self.cursor_root_replace(top, Value::Array(made.clone())));
        }
        self.cursor_readonly_check(top, steps, false)?;
        if self.cursor_leaf_ref(top, path).is_some() || self.cursor_leaf_slot(top, path).is_some() {
            return Ok(false);
        }
        self.path_put(top, path, Value::Array(made.clone()));
        Ok(true)
    }

    /// Store `v` at `steps`, whose checks are done, without a word.
    #[cold]
    #[inline(never)]
    fn path_put(&mut self, top: usize, steps: &[CursorStep], v: Value) {
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: self.stack[top].defining_class,
            called: self.stack[top].called_class,
            incdec: false,
            root_cell: Default::default(),
        };
        let said = PATH_DIAGS.with(|d| std::mem::take(&mut *d.borrow_mut()));
        let _ = match &self.cursor_root {
            CursorRoot::Cv(r) => assign_path(&mut self.stack[top].regs[*r as usize], steps, v, &cx),
            CursorRoot::Cell(rc) => {
                let rc = rc.clone();
                assign_cell(&rc, steps, v, &cx)
            }
        };
        PATH_DIAGS.with(|d| *d.borrow_mut() = said);
        self.note_replaced();
    }

    /// [`PropCtx::root_cell`] of the open cursor.
    fn root_is_cell(&self, top: usize) -> std::cell::Cell<bool> {
        std::cell::Cell::new(match &self.cursor_root {
            CursorRoot::Cv(cv) => {
                matches!(self.stack[top].regs[*cv as usize], Value::Ref(_))
                    && !self.reg_is_php_ref(top, *cv)
            }
            // (Walked as a `Ref` when it is one.)
            CursorRoot::Cell(_) => false,
        })
    }

    /// Whether the open cursor starts at a global (by its name) that is a
    /// PHP reference.
    fn root_is_ref_global(&self) -> bool {
        matches!(self.cursor_root, CursorRoot::Cell(_))
            && self
                .cursor_global
                .as_ref()
                .is_some_and(|n| self.ref_globals.contains(&n[..]))
    }

    /// Whether what `steps` lead to is held by a reference.
    #[cold]
    #[inline(never)]
    fn path_is_ref(&self, top: usize, steps: &[CursorStep]) -> bool {
        let Some((last, path)) = steps.split_last() else {
            return match &self.cursor_root {
                CursorRoot::Cv(cv) => self.reg_is_php_ref(top, *cv),
                CursorRoot::Cell(rc) => {
                    matches!(&*rc.borrow(), Value::Ref(_)) || self.root_is_ref_global()
                }
            };
        };
        match (deref(&self.cursor_read_steps(top, path)), last) {
            (Value::Array(a), CursorStep::Key(k)) => {
                ArrayKey::from_value(k).is_some_and(|k| matches!(a.get(&k), Some(Value::Ref(_))))
            }
            (Value::Object(h), CursorStep::Prop(name)) => {
                let o = h.borrow();
                let scope = self.stack[top].defining_class;
                let v = match classes::resolve_prop(&self.classes, o.class, scope, name) {
                    PropRes::Slot(k) => o.props().get(&k),
                    _ => o.props().get(name),
                };
                matches!(v, Some(Value::Ref(_)))
            }
            _ => false,
        }
    }

    /// Whether the path still leads to the array `a`, which the caller
    /// holds: php separates a held table on any write to it.
    fn path_holds(&self, top: usize, path: &[CursorStep], a: &PhpArray) -> bool {
        matches!(deref(&self.cursor_read_steps(top, path)), Value::Array(x) if x.data_ptr() == a.data_ptr())
    }

    /// Root the open cursor at a null of its own: what is written there is
    /// lost.
    fn cursor_detach(&mut self) {
        self.cursor_reroot(Rc::new(RefCell::new(Value::Null)));
    }

    fn cursor_reroot(&mut self, cell: Rc<RefCell<Value>>) {
        let old = std::mem::replace(&mut self.cursor_root, CursorRoot::Cell(cell));
        self.note_root_drop(&old);
        self.cursor_static = None;
        self.cursor_global = None;
        self.cursor_leaf = None;
        self.rw_null_keys = 0;
        self.skip_false_dep = 0;
    }

    /// The array element or property the open cursor's path `steps` leads
    /// to, as php holds it between its fetch and the write. Arrays on the
    /// way are separated, as by php's fetch. `None`: none of the two, or
    /// something on the way has no plain address.
    #[cold]
    #[inline(never)]
    pub(crate) fn hold_target(&mut self, top: usize, steps: &[CursorStep]) -> Option<HeldTarget> {
        let scope = self.stack[top].defining_class;
        let classes = &self.classes;
        match &self.cursor_root {
            CursorRoot::Cv(r) => hold_path(
                &mut self.stack[top].regs[*r as usize],
                steps,
                classes,
                scope,
            ),
            CursorRoot::Cell(rc) => {
                hold_path(&mut *rc.try_borrow_mut().ok()?, steps, classes, scope)
            }
        }
    }

    /// User code ran since `held` was taken for `steps`: when the path leads
    /// elsewhere now, the write goes to what php still points to.
    #[cold]
    #[inline(never)]
    pub(crate) fn follow_target(&mut self, top: usize, steps: &mut CursorSteps, held: HeldTarget) {
        let Some((_, path)) = steps.split_last() else {
            return;
        };
        // (Compared before anything is allocated: a new array could get the
        // old one's address.)
        match (&held, deref(&self.cursor_read_steps(top, path))) {
            (HeldTarget::Table(a, _), Value::Array(b)) if *a == b.data_ptr() => return,
            (HeldTarget::Object(a), Value::Object(b)) if a.as_ptr() == Rc::as_ptr(&b) => return,
            _ => {}
        }
        match held {
            HeldTarget::Table(_, elem) => {
                match elem.and_then(|w| w.upgrade()) {
                    Some(rc) => self.cursor_reroot(rc),
                    None => self.cursor_detach(),
                }
                steps.clear();
            }
            HeldTarget::Object(w) => match w.upgrade() {
                Some(h) => {
                    let leaf = self.cursor_leaf.take();
                    self.cursor_reroot(Rc::new(RefCell::new(Value::Object(h))));
                    self.cursor_leaf = leaf;
                    steps.drain(..steps.len() - 1);
                }
                None => {
                    self.cursor_detach();
                    steps.clear();
                }
            },
        }
    }

    fn illegal_array_offset(&self, top: usize, k: &Value) -> Thrown {
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: self.stack[top].defining_class,
            called: self.stack[top].called_class,
            incdec: self.incdec_write,
            root_cell: Default::default(),
        };
        illegal_offset_on_array(&deref(k), &cx)
    }

    fn flush_rw_warnings(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        warnings: Vec<RwWarning>,
    ) -> Result<(), Thrown> {
        for w in warnings {
            self.rw_warn(top, steps, w)?;
        }
        Ok(())
    }

    /// One warning about the key `steps[at]`. When its handler throws, the
    /// array the key was looked up in stays, made by then.
    fn rw_warn(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        (at, level, msg): RwWarning,
    ) -> Result<(), Thrown> {
        let r = self.diag(level, &msg);
        if r.is_err() && matches!(steps[at], CursorStep::Key(_)) {
            let path = &steps[..at];
            let restricted = self
                .cursor_readonly_check(top, &steps[..=at], false)
                .is_err()
                || self.cursor_leaf_ref(top, path).is_some()
                || self.cursor_leaf_slot(top, path).is_some();
            if !restricted && matches!(deref(&self.cursor_read_steps(top, path)), Value::Null) {
                self.path_put(top, path, Value::Array(PhpArray::new()));
            }
        }
        r
    }

    /// The warning of an undefined variable that is the last key of an
    /// assignment's path, in php's order: ZEND_ASSIGN_DIM reads the key
    /// after checking the container. A false container is converted first
    /// (with its deprecation); a string container is held while the key
    /// is read. When the handler released either, php writes nothing:
    /// `Ok(true)`, with the cursor released and the result `dst` null.
    #[cold]
    #[inline(never)]
    pub(crate) fn assign_undef_key(&mut self, top: usize, dst: Reg) -> Result<bool, Thrown> {
        let key = self.deferred_undef_key.take().expect("a deferred key");
        match self.assign_undef_key_in(top, key) {
            Ok(false) => Ok(false),
            r => {
                self.cursor_steps.clear();
                self.cursor_release();
                if r.is_ok() {
                    self.reg_set(top, dst, Value::Null);
                }
                r
            }
        }
    }

    fn assign_undef_key_in(&mut self, top: usize, key: Reg) -> Result<bool, Thrown> {
        let container = |vm: &Vm| {
            let n = vm.cursor_steps.len();
            deref(&if n <= 1 {
                vm.cursor_root_value(top)
            } else {
                vm.cursor_read_steps(top, &vm.cursor_steps[..n - 1])
            })
        };
        let steps = self.cursor_steps.clone();
        match container(self) {
            Value::Bool(false) if self.false_replace(top, &steps, &PhpArray::new())? => {
                let Value::Array(made) = container(self) else {
                    return Ok(true);
                };
                let gone = |vm: &Vm| !matches!(container(vm), Value::Array(a) if a.data_ptr() == made.data_ptr());
                self.diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY)?;
                if gone(self) {
                    return Ok(true);
                }
                self.undef_cv(top, key)?;
                if gone(self) {
                    return Ok(true);
                }
            }
            Value::Bool(false) => {
                self.diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY)?;
                if !matches!(container(self), Value::Bool(false)) {
                    return Ok(true);
                }
                self.skip_false_dep += 1;
                self.undef_cv(top, key)?;
                // php's converted array is gone when the handler replaced
                // the variable.
                if !matches!(container(self), Value::Bool(false)) {
                    return Ok(true);
                }
            }
            Value::Str(s) => {
                self.undef_cv(top, key)?;
                if !matches!(container(self), Value::Str(t) if t.ptr_eq(&s)) {
                    self.diag(builtins::E_WARNING, "String offset cast occurred")?;
                    return Ok(true);
                }
            }
            // "Cannot use a scalar value as an array" comes first; the key
            // is not read.
            Value::Int(_) | Value::Float(_) | Value::Bool(true) | Value::Resource(_) => {}
            c => {
                let cv = matches!(self.cursor_root, CursorRoot::Cv(_));
                let owners = |c: &Value| match c {
                    Value::Array(a) => a.ref_count(),
                    _ => 0,
                };
                let before = owners(&c);
                self.lval_undef_key(top, key)?;
                // The handler copied it (GC_DELREF(ht) != 1).
                if owners(&c) > before {
                    return Ok(true);
                }
                // The handler replaced the variable: php's array is gone.
                if cv
                    && matches!(self.cursor_root, CursorRoot::Cell(_))
                    && matches!(c, Value::Array(_) | Value::Null)
                {
                    return Ok(true);
                }
            }
        }
        self.cursor_null_key = true;
        Ok(false)
    }

    /// When ZEND_ASSIGN_DIM reads its undefined value.
    #[cold]
    #[inline(never)]
    pub(crate) fn undef_src_order(&self, top: usize, steps: &[CursorStep]) -> UndefSrc {
        match self.cursor_magic_split(top, steps) {
            MagicSplit::Plain => {}
            MagicSplit::Nested(..) => return UndefSrc::Fetched,
            MagicSplit::Offset(i, _) if i + 1 < steps.len() => return UndefSrc::Fetched,
            _ => return UndefSrc::Read,
        }
        let Some((last @ (CursorStep::Key(_) | CursorStep::Append), path)) = steps.split_last()
        else {
            return UndefSrc::Read;
        };
        match (deref(&self.cursor_read_steps(top, path)), last) {
            (Value::Object(_) | Value::Closure(_), _) => UndefSrc::Read,
            (Value::Str(_), CursorStep::Key(_)) | (Value::Array(_), CursorStep::Append) => {
                UndefSrc::Held
            }
            (Value::Array(a), CursorStep::Key(k)) => {
                match ArrayKey::from_value(&deref(k)).is_some_and(|k| a.get(&k).is_some()) {
                    true => UndefSrc::Held,
                    false => UndefSrc::Late,
                }
            }
            _ => UndefSrc::Late,
        }
    }

    /// [`UndefSrc::Held`]: the diagnostics of the path's keys, then the
    /// undefined value's, while the element still holds its old value. The
    /// keys are left converted, so that the write is quiet about them.
    #[cold]
    #[inline(never)]
    pub(crate) fn undef_src_held(
        &mut self,
        top: usize,
        steps: &mut CursorSteps,
        src: Reg,
    ) -> Result<HeldSrc, Thrown> {
        self.cursor_readonly_check(top, steps, false)?;
        let last = steps.len() - 1;
        let mut held = None;
        let mut table = None;
        for i in 0..steps.len() {
            let container = deref(&self.cursor_read_steps(top, &steps[..i]));
            let CursorStep::Key(k) = &steps[i] else {
                if let Value::Array(a) = container {
                    table = Some(a);
                }
                continue;
            };
            let cx = PropCtx {
                classes: &self.classes,
                typed: &self.typed_refs,
                scope: self.stack[top].defining_class,
                called: self.stack[top].called_class,
                incdec: self.incdec_write,
                root_cell: Default::default(),
            };
            let key = match &container {
                Value::Str(s) if i == last => {
                    held = Some(s.clone());
                    string_offset(k, false, &cx).map(Value::Int)
                }
                Value::Array(_) => write_key_of(k, &cx).map(|k| match k {
                    ArrayKey::Int(n) => Value::Int(n),
                    ArrayKey::Str(s) => Value::Str(s),
                }),
                _ => continue,
            };
            self.flush_path_diags()?;
            steps[i] = CursorStep::Key(key?);
        }
        let Some(s) = held else {
            // An append holds the array: any write to it by the handler
            // leaves it to be destroyed.
            if let Some(a) = table {
                let r = self.undef_cv(top, src);
                return match (self.path_holds(top, &steps[..last], &a), r) {
                    (true, r) => Ok(HeldSrc::Write(r.err())),
                    (false, r) => r.map(|_| HeldSrc::Gone),
                };
            }
            let target = self.hold_target(top, steps);
            let r = self.undef_cv(top, src);
            if let Some(t) = target {
                self.follow_target(top, steps, t);
            }
            return Ok(HeldSrc::Write(r.err()));
        };
        // zend_assign_to_string_offset holds the string meanwhile: when
        // the error handler released it, nothing is written.
        let gone = |vm: &Self, steps: &[CursorStep]| !matches!(deref(&vm.cursor_read_steps(top, &steps[..last])), Value::Str(t) if t.ptr_eq(&s));
        if gone(self, steps) {
            return Ok(HeldSrc::Gone);
        }
        if matches!(&steps[last], CursorStep::Key(Value::Int(n)) if *n < -(s.len() as i64)) {
            return Ok(HeldSrc::Write(None));
        }
        self.undef_cv(top, src)?;
        if gone(self, steps) {
            return Ok(HeldSrc::Gone);
        }
        Ok(HeldSrc::Write(None))
    }

    /// The next key of the open cursor is an undefined variable. php runs one
    /// fetch per step, so what the steps before it have to say (their keys'
    /// diagnostics, a false that becomes an array, a container that is
    /// refused) comes before that variable's warning.
    #[cold]
    #[inline(never)]
    pub(crate) fn settle_path_so_far(&mut self, top: usize) -> Result<(), Thrown> {
        let op = self.path_op(top);
        let f = &self.stack[top];
        let last = !f.proto.code.get(f.pc()).is_some_and(is_lval_step);
        self.settle_before(top, op, SettleNext::Key { last })
    }

    /// The same before an undefined variable that names a property.
    #[cold]
    #[inline(never)]
    pub(crate) fn settle_before_prop(&mut self, top: usize) -> Result<(), Thrown> {
        let op = self.path_op(top);
        self.settle_before(top, op, SettleNext::Prop(PhpStr::from("")))
    }

    /// Run the fetches of the open cursor's steps, which `next` follows.
    fn settle_before(&mut self, top: usize, op: PathOp, next: SettleNext) -> Result<(), Thrown> {
        let r = self.settle_path(top, op, next);
        if r.is_err() {
            self.cursor_steps.clear();
            self.cursor_release();
        }
        r
    }

    /// The first step that fetches an uninitialized typed property.
    fn uninit_step(&self, top: usize, steps: &[CursorStep]) -> Option<usize> {
        (0..steps.len()).find(|&i| {
            let CursorStep::Prop(name) = &steps[i] else {
                return false;
            };
            let Value::Object(h) = deref(&self.cursor_read_steps(top, &steps[..i])) else {
                return false;
            };
            let cls = h.borrow().class;
            let scope = self.stack[top].defining_class;
            match classes::resolve_prop(&self.classes, cls, scope, name) {
                PropRes::Slot(k) => {
                    !h.borrow().is_lazy()
                        && !h.borrow().props().contains_key(&k)
                        && self.typed_slot(cls, &k).is_some()
                }
                _ => false,
            }
        })
    }

    fn settle_path(&mut self, top: usize, op: PathOp, next: SettleNext) -> Result<(), Thrown> {
        let dim = match op {
            PathOp::Write => DimFetch::W,
            PathOp::Rw { .. } => DimFetch::Rw,
            PathOp::Unset => DimFetch::Unset,
        };
        // What `__get` or offsetGet hands out for a step: the path goes on there.
        loop {
            let steps = self.cursor_steps.clone();
            let (cell, at) = match self.cursor_magic_split(top, &steps) {
                MagicSplit::Plain => break,
                MagicSplit::Incomplete(_) => return Ok(()),
                MagicSplit::Leaf(h, name) => (
                    self.magic_write_cell(top, h, name, op == PathOp::Unset)?,
                    steps.len(),
                ),
                MagicSplit::Nested(i, h, name) => (
                    self.magic_write_cell(top, h, name, op == PathOp::Unset)?,
                    i + 1,
                ),
                MagicSplit::Offset(i, h) => {
                    let key = aa_key(&steps[i]).unwrap_or(Value::Null);
                    (self.aa_fetch_w(&h, &steps[i], key, dim)?, i + 1)
                }
                MagicSplit::Lazy(i, h) => (self.lazy_cursor_cell(&h)?, i),
            };
            self.cursor_reroot(cell);
            self.cursor_steps = CursorSteps::from(&steps[at..]);
            self.cursor_null_key = false;
            self.cursor_ref_null = self.cursor_ref_null.checked_shr(at as u32).unwrap_or(0);
        }
        let mut steps = self.cursor_steps.clone();
        // The path with some key: its write or unset fails as php's fetches
        // of the steps before that key do.
        let mut probe = steps.clone();
        probe.push(match &next {
            SettleNext::Key { .. } => CursorStep::Key(Value::Int(0)),
            SettleNext::Prop(p) => CursorStep::Prop(p.clone()),
        });
        // ZEND_UNSET_DIM and ZEND_ASSIGN_DIM_OP read their key, and
        // ZEND_ASSIGN_OBJ_OP its operand, before they look at the container.
        let end_waits = match &next {
            SettleNext::Key { last } => {
                *last && matches!(op, PathOp::Unset | PathOp::Rw { incdec: false })
            }
            SettleNext::Prop(_) => true,
        };
        let kind = match op {
            PathOp::Unset => StaticOp::Unset,
            _ => StaticOp::Fetch,
        };
        self.cursor_static_check(top, &probe, kind, Value::Null)?;
        if op != PathOp::Unset {
            // (A read-write fetch stops at an uninitialized property.)
            let stop = match op {
                PathOp::Rw { .. } => self.uninit_step(top, &steps),
                _ => None,
            };
            match stop {
                Some(i) => {
                    let mut before = CursorSteps::from(&steps[..i]);
                    before.push(CursorStep::Key(Value::Int(0)));
                    self.cursor_readonly_check(top, &before, false)?;
                }
                None => {
                    self.cursor_readonly_check(top, &probe, false)?;
                }
            }
            self.cursor_static_auto_init(top, &probe)?;
        }
        for i in 0..steps.len() + usize::from(!end_waits) {
            let c = deref(&self.cursor_read_steps(top, &steps[..i]));
            let refused = match (&c, steps.get(i)) {
                (Value::Object(h), Some(CursorStep::Prop(p))) => {
                    let cls = h.borrow().class;
                    let scope = self.stack[top].defining_class;
                    match classes::resolve_prop(&self.classes, cls, scope, p) {
                        PropRes::Denied(_) => true,
                        PropRes::Slot(k) if !h.borrow().props().contains_key(&k) => {
                            // (Unset or uninitialized: the read of a
                            // read-write path sees to it, a write has its own
                            // order.)
                            match op {
                                PathOp::Rw { .. } => break,
                                _ => return Ok(()),
                            }
                        }
                        PropRes::Dynamic if !h.borrow().props().contains_key(p) => {
                            match op {
                                PathOp::Write => {}
                                PathOp::Rw { .. } => break,
                                PathOp::Unset => return Ok(()),
                            }
                            let r = self.check_dynamic_prop(top, cls, p);
                            if r.is_err() && !std::mem::take(&mut self.dyn_prop_threw) {
                                return r;
                            }
                            h.borrow_mut().props_mut().get_or_insert_null(p.clone());
                            r?;
                            false
                        }
                        _ => false,
                    }
                }
                (Value::Object(h), Some(_)) => !self.offset_object(h),
                (Value::Object(_) | Value::Closure(_), None) => false,
                (_, Some(CursorStep::Prop(_))) | (Value::Str(_), Some(_)) => true,
                (Value::Int(_) | Value::Float(_) | Value::Bool(true) | Value::Resource(_), _)
                | (Value::Closure(_), Some(_)) => true,
                (Value::Array(_), Some(CursorStep::Key(k)))
                | (Value::Null, Some(CursorStep::Key(k))) => {
                    op != PathOp::Unset && ArrayKey::from_value(&deref(k)).is_none()
                }
                (Value::Null | Value::Bool(false), None) => {
                    op != PathOp::Unset && self.takes_no_array(top, &steps)
                }
                _ => false,
            };
            if refused {
                probe.truncate(i + 2);
                return match op {
                    PathOp::Unset => self.cursor_unset(top, &probe),
                    _ => self.cursor_write(top, &probe, Value::Null),
                };
            }
        }
        if op == PathOp::Unset {
            return self.settle_unset(top, end_waits);
        }
        if let (PathOp::Rw { incdec }, false) = (op, steps.is_empty()) {
            self.cursor_read_open(top, &mut steps, incdec, true)?;
            if std::mem::take(&mut self.rw_aborted) {
                self.cursor_detach();
                steps.clear();
            }
        } else {
            self.w_key_diags_of(top, true)?;
            steps = std::mem::take(&mut self.cursor_steps);
        }
        for step in &mut steps {
            if let CursorStep::Key(Value::Null) = step {
                *step = CursorStep::Key(Value::str(Vec::new()));
            }
        }
        self.rw_null_keys = 0;
        self.cursor_null_key = false;
        self.make_containers(top, &mut steps, &next)?;
        self.typed_write_result = None;
        self.cursor_steps = steps;
        Ok(())
    }

    /// [`Vm::settle_path`] for an unset: only arrays have something to say
    /// about a key, and what is not there stays so.
    /// (`end_waits`: the last key is read before its container is looked at.)
    fn settle_unset(&mut self, top: usize, end_waits: bool) -> Result<(), Thrown> {
        for i in 0..self.cursor_steps.len() + usize::from(!end_waits) {
            let path = CursorSteps::from(&self.cursor_steps[..i]);
            match (
                deref(&self.cursor_read_steps(top, &path)),
                self.cursor_steps.get(i),
            ) {
                (Value::Array(_), Some(CursorStep::Key(k))) => {
                    let k = deref(k);
                    let Some(key) = ArrayKey::from_value(&k) else {
                        return Err(self.illegal_array_offset(top, &k));
                    };
                    for (level, msg) in key_diag_msgs(&k, true) {
                        self.diag(level, &msg)?;
                    }
                    self.cursor_steps[i] = CursorStep::Key(match key {
                        ArrayKey::Int(n) => Value::Int(n),
                        ArrayKey::Str(s) => Value::Str(s),
                    });
                }
                (Value::Bool(false), _) => {
                    if !self.path_is_ref(top, &path) {
                        self.diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY)?;
                    }
                    self.cursor_detach();
                    self.cursor_steps.clear();
                    return Ok(());
                }
                (Value::Object(_), Some(CursorStep::Prop(_))) => {}
                _ => break,
            }
        }
        Ok(())
    }

    /// What the path being opened is for: the instruction after its steps.
    pub(crate) fn path_op(&self, top: usize) -> PathOp {
        let f = &self.stack[top];
        match f.proto.code[f.pc()..].iter().find(|i| !is_lval_step(i)) {
            Some(Instr::FetchLvalRw { .. }) => PathOp::Rw { incdec: false },
            Some(Instr::IncDecLval { .. }) => PathOp::Rw { incdec: true },
            Some(Instr::UnsetLval) => PathOp::Unset,
            _ => PathOp::Write,
        }
    }

    /// Whether the null or false at `path` is in a typed property or
    /// reference that cannot become an array.
    fn takes_no_array(&mut self, top: usize, path: &[CursorStep]) -> bool {
        if let Some(rc) = self.cursor_leaf_ref(top, path) {
            return !self.typed_refs.accepts_array(&self.classes, &rc);
        }
        self.cursor_leaf_slot(top, path).is_some_and(|(h, k)| {
            self.class(h.borrow().class)
                .props
                .get(&k)
                .and_then(|p| p.ty.as_ref())
                .is_some_and(|t| !crate::refsrc::takes_array(t))
        })
    }

    /// The array at the end of `steps`, for a key that follows: php's
    /// fetches have made it, and what leads to it, by the time that key is
    /// read. An append on the way becomes the key it got.
    fn make_containers(
        &mut self,
        top: usize,
        steps: &mut CursorSteps,
        next: &SettleNext,
    ) -> Result<(), Thrown> {
        for i in 0..steps.len() {
            if !matches!(steps[i], CursorStep::Append) {
                continue;
            }
            if !matches!(
                deref(&self.cursor_read_steps(top, &steps[..i])),
                Value::Array(_) | Value::Null
            ) {
                return Ok(());
            }
            self.cursor_write(top, &steps[..=i], Value::Null)?;
            if let Value::Array(a) = deref(&self.cursor_read_steps(top, &steps[..i])) {
                if let Some((k, _)) = a.last() {
                    steps[i] = CursorStep::Key(match k {
                        ArrayKey::Int(n) => Value::Int(n),
                        ArrayKey::Str(s) => Value::Str(s),
                    });
                }
            }
        }
        if let SettleNext::Prop(_) = next {
            // The element is made, null, for the property to be refused on.
            return match deref(&self.cursor_read_steps(top, steps)) {
                Value::Null if !steps.is_empty() => self.cursor_write(top, steps, Value::Null),
                _ => Ok(()),
            };
        }
        match deref(&self.cursor_read_steps(top, steps)) {
            Value::Null if !steps.is_empty() => {
                self.cursor_write(top, steps, Value::Array(PhpArray::new()))
            }
            Value::Null if matches!(self.cursor_root, CursorRoot::Cell(_)) => {
                self.cursor_root_replace(top, Value::Array(PhpArray::new()));
                Ok(())
            }
            Value::Bool(false) => {
                // (The last key of an assignment: `assign_undef_key`.)
                let f = &self.stack[top];
                let next = f.proto.code.get(f.pc());
                if matches!(next, Some(Instr::AssignLval { .. })) {
                    return Ok(());
                }
                // (A compound assignment's own fetch says it.)
                let quiet = !matches!(next, Some(Instr::FetchLvalRw { .. }))
                    && self.path_is_ref(top, steps);
                self.false_to_array(top, steps, quiet)
            }
            _ => Ok(()),
        }
    }

    /// The false at `path` becomes an array, with the deprecation; not one
    /// whose type has a say in it.
    fn false_to_array(
        &mut self,
        top: usize,
        path: &[CursorStep],
        quiet: bool,
    ) -> Result<(), Thrown> {
        let made = Value::Array(PhpArray::new());
        let done = if path.is_empty() {
            self.cursor_root_replace(top, made)
        } else if path.iter().all(|s| matches!(s, CursorStep::Key(_)))
            && self.cursor_leaf_ref(top, path).is_none()
        {
            self.cursor_write(top, path, made)?;
            true
        } else {
            false
        };
        if done && !quiet {
            self.diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY)?;
        }
        Ok(())
    }

    /// The null, float and resource keys of an assignment's path: php's
    /// write fetches convert them (with the diagnostic) before the assigned
    /// value is read; the write then converts them quietly. True: the handler
    /// dropped the array the element is for, nothing is written.
    #[cold]
    pub(crate) fn w_key_diags(&mut self, top: usize) -> Result<bool, Thrown> {
        self.w_key_diags_of(top, false)
    }

    /// `more`: the open cursor's steps are not the whole path yet.
    fn w_key_diags_of(&mut self, top: usize, more: bool) -> Result<bool, Thrown> {
        let mut i = 0;
        while let Some(step) = self.cursor_steps.get(i) {
            let CursorStep::Key(k) = step else {
                if !more {
                    break;
                }
                i += 1;
                continue;
            };
            let k = k.clone();
            let path = CursorSteps::from(&self.cursor_steps[..i]);
            let mut c = deref(&self.cursor_read_steps(top, &path));
            if !matches!(c, Value::Array(_) | Value::Null) {
                break;
            }
            i += 1;
            let msgs = key_diag_msgs(&k, true);
            if msgs.is_empty() {
                continue;
            }
            // A null variable is an array by now.
            if let (Value::Null, true, CursorRoot::Cv(cv)) =
                (&c, path.is_empty(), &self.cursor_root)
            {
                let cv = *cv;
                let slot = &self.stack[top].regs[cv as usize];
                if !matches!(slot, Value::Ref(rc) if self.typed_refs.has(rc)) {
                    c = Value::Array(PhpArray::new());
                    self.cv_assign_raw(top, cv, c.clone());
                }
            }
            let owners = match &c {
                Value::Array(a) => a.ref_count(),
                _ => 0,
            };
            for (level, msg) in msgs {
                self.diag(level, &msg)?;
            }
            match cast_key(&k) {
                Some(n) => self.cursor_steps[i - 1] = CursorStep::Key(n),
                None => self.rw_null_keys += 1,
            }
            let Value::Array(a) = c else { continue };
            if a.ref_count() > owners || !self.path_holds(top, &path, &a) {
                // slow_index_convert_w: the array went with the variable, or
                // is shared now.
                if i == self.cursor_steps.len() && !more {
                    return Ok(true);
                }
                self.cursor_detach();
                self.cursor_steps.drain(..i);
                i = 0;
            }
        }
        Ok(false)
    }

    /// Whether [`Vm::w_key_diags`] has something to do.
    pub(crate) fn has_diag_key(&self) -> bool {
        self.rw_null_keys == 0
            && (self.cursor_null_key || self.cursor_steps.iter().any(is_cast_key))
    }

    /// The diagnostics of a null, float or resource key on a
    /// read-modify-write path: php converts it when it fetches the element,
    /// before the undefined-key warning; the write then converts it quietly.
    /// True: there are some.
    fn rw_key_diag(
        &mut self,
        at: usize,
        k: &Value,
        cast: bool,
        warnings: &mut Vec<RwWarning>,
    ) -> bool {
        let k = deref(k);
        if let Value::Null = k {
            self.rw_null_keys += 1;
        } else if !cast {
            return false;
        }
        let msgs = key_diag_msgs(&k, true);
        let any = !msgs.is_empty();
        warnings.extend(msgs.into_iter().map(|(level, msg)| (at, level, msg)));
        any
    }

    /// The float and resource keys of arrays on the path, whose diagnostics
    /// [`Vm::cursor_rw_checks`] raised, become ints.
    fn settle_cast_keys(&self, top: usize, steps: &mut CursorSteps) {
        if !steps.iter().any(is_cast_key) {
            return;
        }
        for i in 0..steps.len() {
            if !is_cast_key(&steps[i]) {
                continue;
            }
            let c = deref(&self.cursor_read_steps(top, &steps[..i]));
            let (Value::Array(_) | Value::Null, CursorStep::Key(k)) = (c, &steps[i]) else {
                continue;
            };
            if let Some(n) = cast_key(k) {
                steps[i] = CursorStep::Key(n);
            }
        }
    }

    /// The cursor root's current value.
    fn cursor_root_value(&self, top: usize) -> Value {
        match &self.cursor_root {
            CursorRoot::Cv(r) => self.stack[top].regs[*r as usize].clone(),
            CursorRoot::Cell(rc) => rc.borrow().clone(),
        }
    }

    /// Walk the cursor path to the first property php would route through
    /// `__get` (zend_std_get_property_ptr_ptr returns NULL for a missing or
    /// inaccessible property when the class has an unguarded `__get`).
    pub(crate) fn cursor_magic_split(&self, top: usize, steps: &[CursorStep]) -> MagicSplit {
        let scope = self.stack[top].defining_class;
        let mut cur = self.cursor_root_value(top);
        for (i, step) in steps.iter().enumerate() {
            let next = match (deref(&cur), step) {
                (Value::Array(a), CursorStep::Key(k)) => {
                    match ArrayKey::from_value(k).and_then(|key| a.get(&key).cloned()) {
                        Some(v) => v,
                        None => return MagicSplit::Plain,
                    }
                }
                (Value::Object(h), CursorStep::Prop(name)) => {
                    if self.incomplete_class == Some(h.borrow().class) {
                        return MagicSplit::Incomplete(h);
                    }
                    if self.cursor_hooked(top, &h, name) {
                        return if i + 1 == steps.len() {
                            MagicSplit::Leaf(h, name.clone())
                        } else {
                            MagicSplit::Nested(i, h, name.clone())
                        };
                    }
                    let cls = h.borrow().class;
                    let present = match classes::resolve_prop(&self.classes, cls, scope, name) {
                        PropRes::Slot(k) => h.borrow().props().get(&k).cloned(),
                        PropRes::Dynamic => h.borrow().props().get(name).cloned(),
                        PropRes::Denied(_) => None,
                    };
                    let uninit = match classes::resolve_prop(&self.classes, cls, scope, name) {
                        PropRes::Slot(k) => present.is_none() && self.uninit_typed(&h, &k),
                        _ => false,
                    };
                    if present.is_none() {
                        let lazy = match classes::resolve_prop(&self.classes, cls, scope, name) {
                            PropRes::Slot(k) => self.lazy_slot(&h, Some(&k)),
                            PropRes::Dynamic => {
                                self.lazy_slot(&h, None)
                                    && self.magic(&h, cls, b"__get", name).is_none()
                            }
                            PropRes::Denied(_) => false,
                        };
                        if lazy {
                            return MagicSplit::Lazy(i, h);
                        }
                    }
                    match present {
                        Some(v) => v,
                        None if uninit => return MagicSplit::Plain,
                        None if self.magic(&h, cls, b"__get", name).is_some() => {
                            return if i + 1 == steps.len() {
                                MagicSplit::Leaf(h, name.clone())
                            } else {
                                MagicSplit::Nested(i, h, name.clone())
                            };
                        }
                        None => return MagicSplit::Plain,
                    }
                }
                (Value::Object(h), CursorStep::Key(_) | CursorStep::Append) => {
                    let cls = h.borrow().class;
                    // Native dimension handlers (PDORow) count too.
                    return if self.handlers_of(&h).is_some_and(|t| t.dimension.is_some())
                        || self.class_implements(cls, b"ArrayAccess")
                    {
                        MagicSplit::Offset(i, h)
                    } else {
                        MagicSplit::Plain
                    };
                }
                _ => return MagicSplit::Plain,
            };
            cur = next;
        }
        MagicSplit::Plain
    }

    /// How many compiler-temporary registers (not CVs) across the live frames
    /// hold a `Ref` to `rc`. Such leftovers are not PHP-visible references.
    pub(crate) fn temp_ref_holders(&self, rc: &Rc<RefCell<Value>>) -> usize {
        self.stack
            .iter()
            .map(|f| {
                let ncv = f.proto.num_cvs as usize;
                f.regs
                    .iter()
                    .skip(ncv)
                    .filter(|v| matches!(v, Value::Ref(r) if Rc::ptr_eq(r, rc)))
                    .count()
            })
            .sum()
    }

    /// Initialize the lazy object `h`: a cell holding the object the
    /// cursor path continues on.
    fn lazy_cursor_cell(&mut self, h: &ObjectHandle) -> Result<Rc<RefCell<Value>>, Thrown> {
        let inst = self.lazy_init(h)?;
        Ok(Rc::new(RefCell::new(Value::Object(inst))))
    }

    /// A read-modify-write of property `step` of `h`, which its fetch just
    /// initialized: a readonly or private(set) slot is written through
    /// write_property on `h` itself, and a proxy's own slot is not set.
    fn lazy_leaf_check(
        &mut self,
        top: usize,
        h: &ObjectHandle,
        step: &CursorStep,
    ) -> Result<(), Thrown> {
        let CursorStep::Prop(name) = step else {
            return Ok(());
        };
        let cls = h.borrow().class;
        let scope = self.stack[top].defining_class;
        let PropRes::Slot(key) = classes::resolve_prop(&self.classes, cls, scope, name) else {
            return Ok(());
        };
        let present = h.borrow().props().contains_key(&key);
        let called = self.stack[top].called_class;
        self.check_readonly_write(h, &key, present, scope, called, "modify")
    }

    /// zend_std_get_property_ptr_ptr's lazy_init: initialize `h` and run `f`
    /// on the instance's cell; a fetch the proxy's `__get` guard let through
    /// holds the same guard on the instance.
    fn lazy_ptr_fetch<T>(
        &mut self,
        h: &ObjectHandle,
        step: &CursorStep,
        f: impl FnOnce(&mut Self, Rc<RefCell<Value>>) -> Result<T, Thrown>,
    ) -> Result<T, Thrown> {
        let guard = match step {
            CursorStep::Prop(name) => {
                let cls = h.borrow().class;
                let held = self.lookup_method(cls, b"__get").is_some()
                    && self.magic(h, cls, b"__get", name).is_none();
                held.then(|| name.clone())
            }
            _ => None,
        };
        let cell = self.lazy_cursor_cell(h)?;
        let inst = match &*cell.borrow() {
            Value::Object(o) if guard.is_some() => Some(o.clone()),
            _ => None,
        };
        match (inst, guard) {
            (Some(inst), Some(name)) => {
                let icls = inst.borrow().class;
                let has_get = self.lookup_method(icls, b"__get").is_some();
                self.with_guard(&inst, has_get, b"__get", &name, |vm| f(vm, cell))
            }
            _ => f(self, cell),
        }
    }

    /// Whether register `r` holds a PHP reference (IS_REFERENCE), not just a
    /// cell rhp shares with the symbol table: a global-scope variable is
    /// one only once made so (`ref_globals`), and an include frame's
    /// variables are bound to its caller's.
    pub(crate) fn reg_is_php_ref(&self, top: usize, r: Reg) -> bool {
        let f = &self.stack[top];
        if !matches!(f.regs[r as usize], Value::Ref(_)) {
            return false;
        }
        match f.proto.cv_var_names.get(r as usize) {
            Some(name) if f.global_scope => self.ref_globals.contains(name.as_bytes()),
            Some(_) => f.include_caller().is_none(),
            None => true,
        }
    }

    /// Run `f` with the cursor temporarily re-rooted at `cell`.
    fn with_cursor_root<T>(
        &mut self,
        cell: Rc<RefCell<Value>>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let saved = std::mem::replace(&mut self.cursor_root, CursorRoot::Cell(cell));
        let r = f(self);
        let cell = std::mem::replace(&mut self.cursor_root, saved);
        self.note_root_drop(&cell);
        r
    }

    /// The cell a nested write below a magic property lands in: the `__get`
    /// result itself when it is a reference, else a temporary (php: "Indirect
    /// modification of overloaded property has no effect", which still lets
    /// writes reach an object the temporary holds).
    fn magic_write_cell(
        &mut self,
        top: usize,
        h: ObjectHandle,
        name: PhpStr,
        unset: bool,
    ) -> Result<Rc<RefCell<Value>>, Thrown> {
        if self.cursor_hooked(top, &h, &name) {
            return Ok(match self.hook_write_fetch(top, &h, &name)? {
                Value::Ref(rc) => rc,
                other => Rc::new(RefCell::new(other)),
            });
        }
        // (zend_std_read_property: a readonly or set-restricted property that
        // was unset is refused without `__get`.)
        let cls = h.borrow().class;
        let scope = self.stack[top].defining_class;
        if let PropRes::Slot(k) = classes::resolve_prop(&self.classes, cls, scope, &name) {
            let pe = &self.class(cls).props[&k];
            if pe.readonly
                || pe.set_visibility.is_some()
                    && classes::set_access_ok(&self.classes, cls, scope, &k).is_err()
            {
                return match unset {
                    true => Ok(Rc::new(RefCell::new(Value::Null))),
                    false => Err(self.indirect_modification_err(top, cls, &k)),
                };
            }
        }
        let got = self.fetching_as(builtins::MagicFetch::Write, |vm| {
            vm.prop_fetch(top, Value::Object(h), name)
        })?;
        Ok(match got {
            Value::Ref(rc) => rc,
            other => Rc::new(RefCell::new(other)),
        })
    }

    /// Promote the cursor target to a shared cell (`&$o->p[...]`, by-ref
    /// argument passing); a magic property along the way yields its `__get`
    /// result (or a temporary) like php's BP_VAR_W fetch.
    pub(crate) fn cursor_make_ref(
        &mut self,
        top: usize,
        steps: &[CursorStep],
    ) -> Result<Rc<RefCell<Value>>, Thrown> {
        if self.cursor_readonly_check(top, steps, true)? {
            let v = self.cursor_read_steps(top, steps);
            return Ok(Rc::new(RefCell::new(deref(&v))));
        }
        let (i, h, name) = match self.cursor_magic_split(top, steps) {
            MagicSplit::Incomplete(h) => return Err(self.incomplete_error(&h, "modify a property")),
            MagicSplit::Plain => {
                // `&$GLOBALS['x']`: the symbol-table cell is the variable.
                if let (true, CursorRoot::Cell(rc), Some(n)) =
                    (steps.is_empty(), &self.cursor_root, &self.cursor_global)
                {
                    let rc = rc.clone();
                    if !self.ref_globals.contains(&n[..]) {
                        self.ref_globals.insert(n.clone());
                    }
                    crate::dispatch::cell_define(&rc);
                    return Ok(rc);
                }
                if let Err(e) = self.cursor_dyn_check(top, steps, true) {
                    // (The property is made all the same.)
                    let at = self.missing_prop_at(top, steps);
                    return Err(match at {
                        Some(n) if std::mem::take(&mut self.dyn_prop_threw) => {
                            self.go_on(e, |vm| vm.cursor_write(top, &steps[..n], Value::Null))
                        }
                        _ => e,
                    });
                }
                // ZEND_FETCH_REF on a typed property: the reference gets
                // it as a type source.
                let leaf = if steps.is_empty() {
                    self.cursor_static_prop().map(|st| (None, st.cls, st.name))
                } else if matches!(steps.last(), Some(CursorStep::Prop(_))) {
                    self.cursor_leaf_slot(top, steps)
                        .map(|(h, k)| (Some(h), 0, k))
                } else {
                    None
                };
                let cx = PropCtx {
                    classes: &self.classes,
                    typed: &self.typed_refs,
                    scope: self.stack[top].defining_class,
                    called: self.stack[top].called_class,
                    incdec: false,
                    root_cell: self.root_is_cell(top),
                };
                let r = match &self.cursor_root {
                    CursorRoot::Cv(r) => {
                        let r = *r as usize;
                        make_ref_path(&mut self.stack[top].regs[r], steps, &cx)
                    }
                    CursorRoot::Cell(rc) => {
                        let rc = rc.clone();
                        if self.root_is_ref_global() && !steps.is_empty() {
                            make_ref_path(&mut Value::Ref(rc), steps, &cx)
                        } else {
                            make_ref_cell(&rc, steps, &cx)
                        }
                    }
                };
                if let (Ok(rc), Some((obj, cls, key))) = (&r, leaf) {
                    match obj {
                        Some(h) => self.add_prop_ref_source(rc, &h, &key),
                        None => self.add_static_ref_source(rc, cls, key.as_bytes()),
                    }
                }
                self.flush_path_diags()?;
                return r;
            }
            MagicSplit::Leaf(h, name) => (steps.len() - 1, h, name),
            MagicSplit::Nested(i, h, name) => (i, h, name),
            MagicSplit::Lazy(i, h) => {
                return self.lazy_ptr_fetch(&h, &steps[i], |vm, cell| {
                    vm.with_cursor_root(cell, |vm| vm.cursor_make_ref(top, &steps[i..]))
                });
            }
            MagicSplit::Offset(i, h) => {
                let key = aa_key(&steps[i]).unwrap_or(Value::Null);
                let cell = self.aa_fetch_w(&h, &steps[i], key, DimFetch::W)?;
                let rest = &steps[i + 1..];
                if rest.is_empty() {
                    return Ok(cell);
                }
                return self.with_cursor_root(cell, |vm| vm.cursor_make_ref(top, rest));
            }
        };
        let cell = self.magic_write_cell(top, h, name, false)?;
        let rest = &steps[i + 1..];
        if rest.is_empty() {
            return Ok(cell);
        }
        self.with_cursor_root(cell, |vm| vm.cursor_make_ref(top, rest))
    }

    pub(crate) fn cursor_read_steps(&self, top: usize, steps: &[CursorStep]) -> Value {
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: self.stack[top].defining_class,
            called: self.stack[top].called_class,
            incdec: self.incdec_write,
            root_cell: Default::default(),
        };
        match &self.cursor_root {
            CursorRoot::Cv(r) => read_path(&self.stack[top].regs[*r as usize], steps, &cx),
            CursorRoot::Cell(rc) => read_path(&rc.borrow(), steps, &cx),
        }
    }

    /// Readonly and asymmetric visibility along a cursor path: writing the
    /// property itself follows the readonly / set visibility rules; writing
    /// *through* one (`$o->ro[] = 1`, `unset($o->ro[0])`) or taking a
    /// reference is php's "Cannot indirectly modify" (zend_std_read_property
    /// for BP_VAR_W/RW/UNSET), ahead of the uninitialized check, unless it
    /// holds an object (then a reference gets a copy: `Ok(true)`).
    fn cursor_readonly_check(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        make_ref: bool,
    ) -> Result<bool, Thrown> {
        self.cursor_through_check(top, steps, make_ref, false)
            .map(|r| r == Through::Copy)
    }

    pub(crate) fn cursor_through_check(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        make_ref: bool,
        unset: bool,
    ) -> Result<Through, Thrown> {
        self.cursor_leaf = None;
        // Only properties along the path are checked.
        if !steps.iter().any(|s| matches!(s, CursorStep::Prop(_))) {
            return Ok(Through::Plain);
        }
        let scope = self.stack[top].defining_class;
        let mut cur = self.cursor_root_value(top);
        for (i, step) in steps.iter().enumerate() {
            let next = match (deref(&cur), step) {
                (Value::Array(a), CursorStep::Key(k)) => {
                    match ArrayKey::from_value(k).and_then(|key| a.get(&key).cloned()) {
                        Some(v) => v,
                        None => return Ok(Through::Plain),
                    }
                }
                (Value::Object(h), CursorStep::Prop(name)) => {
                    let cls = h.borrow().class;
                    let PropRes::Slot(key) = classes::resolve_prop(&self.classes, cls, scope, name)
                    else {
                        return Ok(Through::Plain);
                    };
                    let mut val = h.borrow().props().get(&key).cloned();
                    let Some(pe) = self.class(cls).props.get(&key) else {
                        return Ok(Through::Plain);
                    };
                    // The typed property a write to the leaf lands in.
                    let typed_leaf = match &pe.ty {
                        Some(ty) if i + 1 == steps.len() => {
                            Some((cls, pe.declaring_class, pe.name.clone(), ty.clone()))
                        }
                        _ => None,
                    };
                    let checked = pe.readonly || pe.set_visibility.is_some();
                    if typed_leaf.is_some() {
                        self.cursor_leaf = typed_leaf;
                    }
                    if checked {
                        let ro = self.class(cls).props[&key].readonly;
                        let last = i + 1 == steps.len();
                        if last && !make_ref {
                            if !unset {
                                let called = self.stack[top].called_class;
                                self.check_readonly_write(
                                    &h,
                                    &key,
                                    val.is_some(),
                                    scope,
                                    called,
                                    "modify",
                                )?;
                                // The write uses up the `__clone` window.
                                if ro && val.is_some() {
                                    self.consume_reinit(&h, &key);
                                }
                            }
                        } else if self.class(cls).props[&key].hooks.is_none()
                            && (ro
                                || classes::set_access_ok(&self.classes, cls, scope, &key).is_err())
                        {
                            // (A hooked property is read through its get
                            // hook, which has no such check.)
                            // The fetch initializes a lazy object first.
                            if val.is_none() && h.borrow().is_lazy() {
                                let inst = self.lazy_init(&h)?;
                                val = inst.borrow().props().get(&key).cloned();
                            }
                            match val.as_ref().map(deref) {
                                Some(Value::Object(_)) if last => return Ok(Through::Copy),
                                Some(Value::Object(_)) => {}
                                None if unset => return Ok(Through::Stop),
                                _ => return Err(self.indirect_modification_err(top, cls, &key)),
                            }
                        }
                    }
                    match val {
                        Some(v) => v,
                        None => return Ok(Through::Plain),
                    }
                }
                _ => return Ok(Through::Plain),
            };
            cur = next;
        }
        Ok(Through::Plain)
    }

    /// The dynamic-property rules (deprecation, or php's "Cannot create
    /// dynamic property" Error) for the first absent undeclared property
    /// a write or reference along `steps` creates (zend_std_get_property_
    /// ptr_ptr for the fetches, zend_std_write_property for a leaf with no
    /// `__set`). `make_ref`: the leaf is fetched for a reference.
    fn cursor_dyn_check(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        make_ref: bool,
    ) -> Result<(), Thrown> {
        if !steps.iter().any(|s| matches!(s, CursorStep::Prop(_))) {
            return Ok(());
        }
        let scope = self.stack[top].defining_class;
        let mut cur = self.cursor_root_value(top);
        for (i, step) in steps.iter().enumerate() {
            let next = match (deref(&cur), step) {
                (Value::Array(a), CursorStep::Key(k)) => {
                    match ArrayKey::from_value(k).and_then(|key| a.get(&key).cloned()) {
                        Some(v) => v,
                        None => return Ok(()),
                    }
                }
                (Value::Object(h), CursorStep::Prop(name)) => {
                    let cls = h.borrow().class;
                    let (key, dynamic) =
                        match classes::resolve_prop(&self.classes, cls, scope, name) {
                            PropRes::Slot(k) => (k, false),
                            PropRes::Dynamic => (name.clone(), true),
                            PropRes::Denied(_) => return Ok(()),
                        };
                    let val = h.borrow().props().get(&key).cloned();
                    match val {
                        Some(v) => v,
                        None => {
                            let leaf = i + 1 == steps.len();
                            let set =
                                !make_ref && leaf && self.magic(&h, cls, b"__set", name).is_some();
                            if dynamic && !set {
                                // Held here by `h`, and by `cur` unless
                                // that is a reference.
                                let locals = 1 + usize::from(
                                    matches!(&cur, Value::Object(o) if Rc::ptr_eq(o, &h)),
                                );
                                self.check_dynamic_prop_held(top, &h, locals, name)?;
                            }
                            return Ok(());
                        }
                    }
                }
                _ => return Ok(()),
            };
            cur = next;
        }
        Ok(())
    }

    /// The length of the path up to the first property its object lacks.
    fn missing_prop_at(&self, top: usize, steps: &[CursorStep]) -> Option<usize> {
        (0..steps.len())
            .find(|&i| {
                let (Value::Object(h), CursorStep::Prop(p)) =
                    (deref(&self.cursor_read_steps(top, &steps[..i])), &steps[i])
                else {
                    return false;
                };
                let o = h.borrow();
                let scope = self.stack[top].defining_class;
                match classes::resolve_prop(&self.classes, o.class, scope, p) {
                    PropRes::Slot(k) => !o.props().contains_key(&k),
                    _ => !o.props().contains_key(p),
                }
            })
            .map(|i| i + 1)
    }

    /// `unset($o->p[k])` fetches `p` for the unset: an absent dynamic
    /// property is created as null (zend_std_get_property_ptr_ptr).
    fn cursor_unset_create(&mut self, top: usize, steps: &[CursorStep]) -> Result<(), Thrown> {
        let scope = self.stack[top].defining_class;
        let mut cur = deref(&self.cursor_root_value(top));
        for step in &steps[..steps.len().saturating_sub(1)] {
            let next = match (&cur, step) {
                (Value::Array(a), CursorStep::Key(k)) => {
                    ArrayKey::from_value(k).and_then(|key| a.get(&key).map(deref))
                }
                (Value::Object(h), CursorStep::Prop(name)) => {
                    let cls = h.borrow().class;
                    let (key, dynamic) =
                        match classes::resolve_prop(&self.classes, cls, scope, name) {
                            PropRes::Slot(k) => (k, false),
                            PropRes::Dynamic => (name.clone(), true),
                            PropRes::Denied(_) => return Ok(()),
                        };
                    let v = h.borrow().props().get(&key).map(deref);
                    if v.is_none() && dynamic {
                        self.check_dynamic_prop(top, cls, name)?;
                        h.borrow_mut().props_mut().insert(key, Value::Null);
                    }
                    v
                }
                _ => None,
            };
            match next {
                Some(v) => cur = v,
                None => return Ok(()),
            }
        }
        Ok(())
    }

    /// Write `v` at the current cursor (root + steps).
    pub(crate) fn cursor_write(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        v: Value,
    ) -> Result<(), Thrown> {
        // (`$o->p = &$x` fetches the property for a reference.)
        self.cursor_readonly_check(top, steps, matches!(v, Value::Ref(_)))?;
        let mut v = v;
        let mut bind = None;
        match self.cursor_magic_split(top, steps) {
            MagicSplit::Incomplete(h) => return Err(self.incomplete_error(&h, "modify a property")),
            MagicSplit::Plain => {
                self.flush_deferred_undef(top)?;
                if let Err(e) = self.cursor_dyn_check(top, steps, false) {
                    if !std::mem::take(&mut self.dyn_prop_threw) {
                        return Err(e);
                    }
                    // (A property on the way is made, and that is all.)
                    let at = self.missing_prop_at(top, steps);
                    return Err(self.go_on(e, |vm| match at {
                        Some(n) if n < steps.len() => {
                            vm.cursor_write(top, &steps[..n], Value::Null)
                        }
                        _ => vm.cursor_write(top, steps, v),
                    }));
                }
                // zend_assign_to_typed_prop / zend_binary_assign_op_typed_prop.
                if steps.is_empty() && !matches!(v, Value::Ref(_)) && self.cursor_static.is_some() {
                    v = self.cursor_static_coerce(top, v)?;
                } else if !matches!(v, Value::Ref(_)) {
                    if let Some((cls, decl, name, ty)) = self.cursor_leaf.take() {
                        let strict = self.stack[top].proto.strict_types;
                        v =
                            self.verify_type_for_prop(&ty, decl, cls, name.as_bytes(), v, strict)?;
                        self.typed_write_result = Some(v.clone());
                    }
                }
                if matches!(v, Value::Ref(_)) {
                    bind = self.cursor_bind_ref_check(top, steps, &v)?;
                } else if self.cursor_static.is_some() {
                    self.cursor_static_auto_init(top, steps)?;
                }
            }
            // `$o->p = &$x` through a hook (zend_assign_to_property_reference):
            // the write fetch runs the get hook, then the reference cannot be
            // made.
            MagicSplit::Leaf(h, name)
                if matches!(v, Value::Ref(_)) && self.cursor_hooked(top, &h, &name) =>
            {
                let e = Thrown::error("Error", "Cannot assign by reference to overloaded object");
                return Err(match self.hook_write_fetch(top, &h, &name) {
                    Ok(_) => e,
                    Err(prev) => {
                        use rhp_builtins::Host;
                        self.chain_thrown(e, prev)
                    }
                });
            }
            // ZEND_ASSIGN_OBJ_REF on a property served by `__get`: the
            // write fetch reads it, then the reference cannot be made.
            MagicSplit::Leaf(h, name) if matches!(v, Value::Ref(_)) => {
                self.fetching_as(builtins::MagicFetch::Write, |vm| {
                    vm.prop_fetch(top, Value::Object(h), name)
                })?;
                return Err(Thrown::error(
                    "Error",
                    "Cannot assign by reference to overloaded object",
                ));
            }
            MagicSplit::Leaf(h, name) => {
                self.flush_deferred_undef(top)?;
                return self.prop_store(top, Value::Object(h), name, v);
            }
            // (`$o->p = &$x` is a write fetch: get_property_ptr_ptr.)
            MagicSplit::Lazy(i, h) if matches!(v, Value::Ref(_)) => {
                return self.lazy_ptr_fetch(&h, &steps[i], |vm, cell| {
                    vm.with_cursor_root(cell, |vm| vm.cursor_write(top, &steps[i..], v))
                });
            }
            MagicSplit::Lazy(i, h) => {
                let cell = self.lazy_cursor_cell(&h)?;
                return self.with_cursor_root(cell, |vm| vm.cursor_write(top, &steps[i..], v));
            }
            MagicSplit::Nested(i, h, name) => {
                let cell = self.magic_write_cell(top, h, name, false)?;
                let rest = &steps[i + 1..];
                return self.with_cursor_root(cell, |vm| vm.cursor_write(top, rest, v));
            }
            // `$obj[$k] = v` / `$obj[] = v` on an ArrayAccess object ->
            // offsetSet; below it, the element is fetched with offsetGet.
            MagicSplit::Offset(i, h) => {
                let mut key = aa_key(&steps[i]).unwrap_or(Value::Null);
                if i + 1 == steps.len() {
                    self.flush_deferred_undef(top)?;
                    if let Some(d) = self.handlers_of(&h).and_then(|t| t.dimension) {
                        (d.write)(self, &h, aa_key_opt(&steps[i]).as_ref(), v)?;
                        if !self.destructibles.is_empty() {
                            self.dtor_check = true;
                        }
                        return Ok(());
                    }
                    // spl_array_write_dimension_ex: a reference to null is
                    // an offset (get_hash_key's deprecation), not an append.
                    if i < 64
                        && self.cursor_ref_null & (1 << i) != 0
                        && matches!(steps[i], CursorStep::Key(Value::Null))
                        && self.spl_array_owner(&h, b"offsetset").is_some()
                    {
                        self.diag(builtins::E_DEPRECATED, NULL_OFFSET_DEPRECATION)?;
                        key = Value::str(Vec::new());
                    }
                    let cls = h.borrow().class;
                    // (Its handler throws, without a frame of a method.)
                    if let Some(owner) = self.spl_array_owner(&h, b"offsetset") {
                        self.spl_array_check_sorting(&h, owner)?;
                    }
                    if let Some(m) = self.lookup_method(cls, b"offsetset") {
                        self.call_sync(&m, Some(h), cls, vec![key, v])?;
                    }
                    return Ok(());
                }
                let cell = self.aa_fetch_w(&h, &steps[i], key, DimFetch::W)?;
                let rest = &steps[i + 1..];
                return self.with_cursor_root(cell, |vm| vm.cursor_write(top, rest, v));
            }
        }
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: self.stack[top].defining_class,
            called: self.stack[top].called_class,
            incdec: self.incdec_write,
            root_cell: self.root_is_cell(top),
        };
        // An object written to a string offset is converted afterwards.
        let obj_val = matches!(v, Value::Object(_) | Value::Closure(_)).then(|| v.clone());
        let bound = bind.is_some().then(|| v.clone());
        let r = match &self.cursor_root {
            CursorRoot::Cv(r) => {
                let r = *r as usize;
                assign_path(&mut self.stack[top].regs[r], steps, v, &cx)
            }
            CursorRoot::Cell(rc) => {
                let rc = rc.clone();
                // A global's cell that is itself a typed reference
                // (`$GLOBALS['x']` bound to a typed property): written
                // through it as a reference.
                if (cx.typed.has(&rc) || self.root_is_ref_global())
                    && !(steps.is_empty() && matches!(v, Value::Ref(_)))
                {
                    assign_path(&mut Value::Ref(rc), steps, v, &cx)
                } else {
                    assign_cell(&rc, steps, v, &cx)
                }
            }
        };
        self.note_replaced();
        let r = match r {
            Ok(Some(stop)) => match *stop {
                TypedStop::False(left, v) => return self.write_past_false(top, steps, left, v),
                stop => self.typed_stop(top, stop),
            },
            Ok(None) => Ok(()),
            Err(e) => Err(e),
        };
        if let (Some(b), Some(bv), true) = (bind, &bound, r.is_ok()) {
            self.finish_ref_bind(b, bv);
        }
        let object = STRING_OFFSET_OBJECT.with(|f| f.replace(false));
        let waits = STRING_OFFSET_WAITS.with(|w| w.borrow_mut().take());
        if object || waits.is_some() {
            return self.string_offset_go_on(top, steps, if object { obj_val } else { waits }, r);
        }
        self.flush_path_diags()?;
        r
    }

    /// The warning of an undefined assigned variable whose read was put
    /// off until the containers were fetched.
    fn flush_deferred_undef(&mut self, top: usize) -> Result<(), Thrown> {
        match self.deferred_undef_src.take() {
            Some(r) => self.undef_cv(top, r).map(|_| ()),
            None => Ok(()),
        }
    }

    /// Remember the static property a cursor is rooted at, when it has a
    /// type or a set visibility to check.
    pub(crate) fn note_cursor_static(
        &mut self,
        cell: &Rc<RefCell<Value>>,
        cls: ClassId,
        name: &[u8],
    ) {
        self.cursor_static = None;
        if !self.class(cls).checked_statics {
            return;
        }
        let Some((at, _, sp)) = self.class(cls).static_props.get_full(name) else {
            return;
        };
        if sp.ty.is_some() || sp.set_visibility.is_some() {
            self.cursor_static = Some(StaticRoot {
                cell: Rc::as_ptr(cell),
                cls,
                at: at as u32,
            });
        }
    }

    /// The static property the open cursor is rooted at, while the root is
    /// still its cell.
    pub(crate) fn cursor_static_prop(&self) -> Option<StaticInfo> {
        let st = self.cursor_static?;
        let CursorRoot::Cell(cell) = &self.cursor_root else {
            return None;
        };
        if Rc::as_ptr(cell) != st.cell {
            return None;
        }
        let (name, sp) = self.class(st.cls).static_props.get_index(st.at as usize)?;
        Some(StaticInfo {
            cell: cell.clone(),
            cls: st.cls,
            name: PhpStr::from_bytes(&name[..]),
            decl: sp.declaring_class,
            set_vis: sp.set_visibility,
            ty: sp.ty.clone(),
        })
    }

    /// "Typed static property C::$p must not be accessed before
    /// initialization".
    pub(crate) fn uninit_static_err(&self, cls: ClassId, name: &[u8]) -> Thrown {
        let decl = self
            .class(cls)
            .static_props
            .get(name)
            .map_or(cls, |sp| sp.declaring_class);
        Thrown::error(
            "Error",
            format!(
                "Typed static property {}::${} must not be accessed before initialization",
                lossless(self.class(decl).name.as_bytes()),
                lossless(name)
            ),
        )
    }

    /// php's asymmetric visibility and typed checks for a cursor rooted
    /// at a static property (ZEND_ASSIGN_STATIC_PROP and friends). Returns
    /// `v`.
    pub(crate) fn cursor_static_check(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        op: StaticOp,
        v: Value,
    ) -> Result<Value, Thrown> {
        let Some(StaticInfo {
            cls,
            name,
            decl,
            set_vis,
            ty,
            ..
        }) = self.cursor_static_prop()
        else {
            return Ok(v);
        };
        let cur = self.cursor_root_value(top);
        let undef = match &self.cursor_root {
            CursorRoot::Cell(rc) => rc.borrow().is_undef(),
            CursorRoot::Cv(_) => false,
        };
        let direct = steps.is_empty();
        let op = if direct || matches!(op, StaticOp::Fetch | StaticOp::Unset) {
            op
        } else {
            StaticOp::Fetch
        };
        if let Some(sv) = set_vis {
            let scope = self.stack[top].defining_class;
            let ok = scope == Some(decl)
                || (sv == rhp_values::Visibility::Protected
                    && scope.is_some_and(|s| {
                        self.class(s).ancestors.contains(&decl)
                            || self.class(decl).ancestors.contains(&s)
                    }));
            if !ok {
                let what = match op {
                    StaticOp::Assign => Some("modify"),
                    StaticOp::Ref | StaticOp::Rw => Some("indirectly modify"),
                    // An object below a nested write is used as is; a
                    // reference to the static itself is refused (php's
                    // ZEND_FETCH_REF makes the slot a reference first).
                    StaticOp::Fetch => match deref(&cur) {
                        Value::Object(_) if !direct => None,
                        _ => Some("indirectly modify"),
                    },
                    StaticOp::Unset if undef || matches!(deref(&cur), Value::Object(_)) => None,
                    StaticOp::Unset => Some("indirectly modify"),
                };
                if let Some(what) = what {
                    let vis = if sv == rhp_values::Visibility::Private {
                        "private(set)"
                    } else {
                        "protected(set)"
                    };
                    let from = match self.stack[top].called_class {
                        Some(c) => format!("scope {}", lossless(self.class(c).name.as_bytes())),
                        None => "global scope".into(),
                    };
                    return Err(Thrown::error(
                        "Error",
                        format!(
                            "Cannot {what} {vis} property {}::${} from {from}",
                            lossless(self.class(decl).name.as_bytes()),
                            lossless(name.as_bytes())
                        ),
                    ));
                }
            }
        }
        if ty.is_some() && op == StaticOp::Rw && undef {
            return Err(self.uninit_static_err(cls, name.as_bytes()));
        }
        // zend_fetch_static_property_address: a reference to it starts as
        // null, which the type must allow.
        if let (Some(ty), StaticOp::Fetch, true, true) = (&ty, op, direct, undef) {
            if self.check_one(&Value::Null, ty, true, Some(decl)).is_err() {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Cannot access uninitialized non-nullable property {}::${} by reference",
                        lossless(self.class(decl).name.as_bytes()),
                        lossless(name.as_bytes())
                    ),
                ));
            }
        }
        Ok(v)
    }

    /// `v` coerced to the type of the typed static property the cursor is
    /// rooted at (zend_verify_property_type), for a write to the root.
    fn cursor_static_coerce(&mut self, top: usize, v: Value) -> Result<Value, Thrown> {
        let Some(StaticInfo {
            cls,
            name,
            decl,
            ty: Some(ty),
            ..
        }) = self.cursor_static_prop()
        else {
            return Ok(v);
        };
        let strict = self.stack[top].proto.strict_types;
        let v = self.verify_type_for_prop(&ty, decl, cls, name.as_bytes(), v, strict)?;
        self.typed_write_result = Some(v.clone());
        Ok(v)
    }

    /// The readonly / set visibility error a write to the leaf of `steps`
    /// would raise, if any.
    pub(crate) fn cursor_readonly_leaf_err(
        &mut self,
        top: usize,
        steps: &[CursorStep],
    ) -> Option<Thrown> {
        self.cursor_readonly_check(top, steps, false).err()
    }

    /// The declared typed property the leaf of a cursor path is (php's
    /// zend_object_fetch_property_type_info on the fetched slot): its
    /// object's class and storage key.
    pub(crate) fn cursor_leaf_typed(
        &self,
        top: usize,
        steps: &[CursorStep],
    ) -> Option<(ClassId, PhpStr)> {
        self.cursor_leaf_slot(top, steps)
            .map(|(h, k)| (h.borrow().class, k))
    }

    /// [`Vm::cursor_leaf_typed`] with the object.
    pub(crate) fn cursor_leaf_slot(
        &self,
        top: usize,
        steps: &[CursorStep],
    ) -> Option<(ObjectHandle, PhpStr)> {
        let (CursorStep::Prop(name), prefix) = steps.split_last()? else {
            return None;
        };
        let parent = if prefix.is_empty() {
            self.cursor_root_value(top)
        } else {
            self.cursor_read_steps(top, prefix)
        };
        let Value::Object(h) = deref(&parent) else {
            return None;
        };
        let cls = h.borrow().class;
        let PropRes::Slot(key) =
            classes::resolve_prop(&self.classes, cls, self.stack[top].defining_class, name)
        else {
            return None;
        };
        self.class(cls).props.get(&key)?.ty.as_ref()?;
        Some((h, key))
    }

    /// The rest of a write that made an array of the false before its last
    /// `left` steps: the deprecation, then the write. When the handler
    /// throws, php fetches that one element still.
    #[cold]
    #[inline(never)]
    fn write_past_false(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        left: usize,
        v: Value,
    ) -> Result<(), Thrown> {
        let at = steps.len() - left;
        self.flush_path_diags()?;
        let mut path = CursorSteps::from(steps);
        // (The keys before it have had their say.)
        for i in 0..at {
            if let CursorStep::Key(k) = &path[i] {
                path[i] = CursorStep::Key(match ArrayKey::from_value(&deref(k)) {
                    Some(ArrayKey::Int(n)) => Value::Int(n),
                    Some(ArrayKey::Str(s)) => Value::Str(s),
                    None => continue,
                });
            }
        }
        if self.skip_false_dep > 0 {
            self.skip_false_dep -= 1;
        } else {
            let Value::Array(made) = deref(&self.cursor_read_steps(top, &path[..at])) else {
                unreachable!("made by the walk")
            };
            if let Err(e) = self.diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY) {
                if self.path_holds(top, &path[..at], &made) {
                    drop(made);
                    self.path_put(top, &path[..=at], Value::Null);
                }
                return Err(e);
            }
            if !self.path_holds(top, &path[..at], &made) {
                return Ok(());
            }
        }
        self.cursor_write(top, &path, v)
    }

    /// What [`assign_path`] left to the VM (see [`TypedStop`]): the write
    /// through a typed reference, or the auto-initialization error.
    #[cold]
    #[inline(never)]
    fn typed_stop(&mut self, top: usize, stop: TypedStop) -> Result<(), Thrown> {
        match stop {
            TypedStop::False(..) => Ok(()),
            TypedStop::Leaf(rc, v) => {
                let strict = self.stack[top].proto.strict_types;
                let (c, old) = self.assign_to_ref(&rc, v, strict)?;
                self.typed_write_result = Some(c);
                self.note_drop(&old);
                Ok(())
            }
            TypedStop::RefInit(rc) => self.verify_ref_array_assignable(&rc),
            TypedStop::PropInit(cls, key) => match self.prop_src_info(cls, &key) {
                Some(info) => self.check_auto_init(&info),
                None => Ok(()),
            },
        }
    }

    /// The typed reference the leaf of a cursor path holds, if any.
    pub(crate) fn cursor_leaf_ref(
        &mut self,
        top: usize,
        steps: &[CursorStep],
    ) -> Option<Rc<RefCell<Value>>> {
        if self.typed_refs.is_empty() {
            return None;
        }
        let scope = self.stack[top].defining_class;
        let mut cur = match &self.cursor_root {
            // A global's cell may be the typed reference itself.
            CursorRoot::Cell(rc) if self.typed_refs.has(rc) => Value::Ref(rc.clone()),
            _ => self.cursor_root_value(top),
        };
        for step in steps {
            let next = match (deref(&cur), step) {
                (Value::Array(a), CursorStep::Key(k)) => {
                    ArrayKey::from_value(k).and_then(|key| a.get(&key).cloned())
                }
                (Value::Object(h), CursorStep::Prop(name)) => {
                    let cls = h.borrow().class;
                    let key = match classes::resolve_prop(&self.classes, cls, scope, name) {
                        PropRes::Slot(k) => k,
                        PropRes::Dynamic => name.clone(),
                        PropRes::Denied(_) => return None,
                    };
                    let v = h.borrow().props().get(&key).cloned();
                    v
                }
                _ => None,
            };
            cur = next?;
        }
        match cur {
            Value::Ref(rc) if self.typed_refs.has(&rc) => Some(rc),
            _ => None,
        }
    }

    /// A write below a typed static property at the cursor root that would
    /// make it an array (ZEND_FETCH_STATIC_PROP_W with ZEND_FETCH_DIM_WRITE).
    #[cold]
    #[inline(never)]
    fn cursor_static_auto_init(&self, top: usize, steps: &[CursorStep]) -> Result<(), Thrown> {
        if !matches!(steps.first(), Some(CursorStep::Key(_) | CursorStep::Append)) {
            return Ok(());
        }
        let Some(st) = self.cursor_static_prop() else {
            return Ok(());
        };
        let cur = self.cursor_root_value(top);
        if !promotes_to_array(&deref(&cur)) {
            return Ok(());
        }
        match self.static_src_info(st.cls, st.name.as_bytes()) {
            Some(info) => self.check_auto_init(&info),
            None => Ok(()),
        }
    }

    /// zend_throw_auto_init_in_prop_error unless typed property `s` takes
    /// an array.
    fn check_auto_init(&self, s: &crate::refsrc::SrcInfo) -> Result<(), Thrown> {
        use rhp_bytecode::TypeKind as K;
        if s.ty
            .kinds
            .iter()
            .any(|k| matches!(k, K::Array | K::Iterable | K::Mixed))
        {
            return Ok(());
        }
        Err(Thrown::type_error(format!(
            "Cannot auto-initialize an array inside property {}::${} of type {}",
            lossless(self.class(s.decl).name.as_bytes()),
            lossless(s.name.as_bytes()),
            self.prop_type_string(&s.ty, s.decl, Some(s.cls))
        )))
    }

    /// The typed slot a `lval = &$x` binds (zend_assign_to_typed_property_
    /// reference): checks the reference against it and drops the old
    /// reference's source. What to add as a source after the bind.
    #[cold]
    #[inline(never)]
    fn cursor_bind_ref_check(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        v: &Value,
    ) -> Result<Option<RefBind>, Thrown> {
        let strict = self.stack[top].proto.strict_types;
        if steps.is_empty() {
            let Some(st) = self.cursor_static_prop() else {
                return Ok(None);
            };
            let Some(info) = self.static_src_info(st.cls, st.name.as_bytes()) else {
                return Ok(None);
            };
            self.verify_prop_assignable_by_ref(&info, v, strict)?;
            if let Value::Ref(old) = &*st.cell.borrow() {
                self.del_static_ref_source(old, info.decl, st.name.as_bytes());
            }
            return Ok(Some(RefBind::Static(st.cls, st.name)));
        }
        let Some((h, key)) = self.cursor_leaf_slot(top, steps) else {
            return Ok(None);
        };
        let cls = h.borrow().class;
        let Some(info) = self.prop_src_info(cls, &key) else {
            return Ok(None);
        };
        self.verify_prop_assignable_by_ref(&info, v, strict)?;
        let old = h.borrow().props().get(&key).cloned();
        if let Some(Value::Ref(old)) = old {
            self.del_prop_ref_source(&old, &h, &key);
        }
        Ok(Some(RefBind::Prop(h, key)))
    }

    /// Add the source [`Vm::cursor_bind_ref_check`] found.
    #[cold]
    #[inline(never)]
    fn finish_ref_bind(&mut self, bind: RefBind, v: &Value) {
        let Value::Ref(rc) = v else { return };
        match bind {
            RefBind::Static(cls, name) => self.add_static_ref_source(rc, cls, name.as_bytes()),
            RefBind::Prop(h, key) => self.add_prop_ref_source(rc, &h, &key),
        }
    }

    pub(crate) fn cursor_unset(&mut self, top: usize, steps: &[CursorStep]) -> Result<(), Thrown> {
        if self.cursor_through_check(top, steps, false, true)? == Through::Stop {
            return Ok(());
        }
        match self.cursor_magic_split(top, steps) {
            MagicSplit::Incomplete(h) => return Err(self.incomplete_error(&h, "modify a property")),
            MagicSplit::Plain | MagicSplit::Leaf(..) => {
                // A property leaf is unset by its object (zend_std_unset_property).
                if let Some((CursorStep::Prop(name), prefix)) = steps.split_last() {
                    let parent = if prefix.is_empty() {
                        self.cursor_root_value(top)
                    } else {
                        self.cursor_read_steps(top, prefix)
                    };
                    if let Value::Object(h) = deref(&parent) {
                        return self.prop_unset(top, Value::Object(h), name.clone());
                    }
                }
                self.cursor_unset_create(top, steps)?;
            }
            MagicSplit::Lazy(i, h) => {
                let cell = self.lazy_cursor_cell(&h)?;
                return self.with_cursor_root(cell, |vm| vm.cursor_unset(top, &steps[i..]));
            }
            MagicSplit::Nested(i, h, name) => {
                let cell = self.magic_write_cell(top, h, name, true)?;
                let rest = &steps[i + 1..];
                return self.with_cursor_root(cell, |vm| vm.cursor_unset(top, rest));
            }
            // `unset($obj[$k])` on an ArrayAccess object -> offsetUnset; one
            // deeper in the path is fetched with offsetGet first.
            MagicSplit::Offset(i, h) => {
                let key = aa_key(&steps[i]).unwrap_or(Value::Null);
                if i + 1 == steps.len() {
                    if let Some(d) = self.handlers_of(&h).and_then(|t| t.dimension) {
                        (d.unset)(self, &h, &key)?;
                        if !self.destructibles.is_empty() {
                            self.dtor_check = true;
                        }
                        return Ok(());
                    }
                    if let Some(base) = self.spl_array_owner(&h, b"offsetunset") {
                        self.spl_array_check_sorting(&h, base)?;
                        // ArrayIterator's own offsetUnset keeps its position.
                        if self.class(base).name.as_bytes() == b"ArrayObject" {
                            return self.spl_array_unset_dim(&h, base, &key);
                        }
                        self.spl_array_key_in(&h, &key, SplKeyUse::Unset)?;
                    }
                    let cls = h.borrow().class;
                    if let Some(m) = self.lookup_method(cls, b"offsetunset") {
                        self.call_sync(&m, Some(h), cls, vec![key])?;
                    }
                    return Ok(());
                }
                let cell = self.aa_fetch_w(&h, &steps[i], key, DimFetch::Unset)?;
                let rest = &steps[i + 1..];
                return self.with_cursor_root(cell, |vm| vm.cursor_unset(top, rest));
            }
        }
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: self.stack[top].defining_class,
            called: self.stack[top].called_class,
            incdec: self.incdec_write,
            root_cell: self.root_is_cell(top),
        };
        let r = match &self.cursor_root {
            CursorRoot::Cv(r) => unset_path(&mut self.stack[top].regs[*r as usize], steps, &cx),
            CursorRoot::Cell(rc) => {
                let rc = rc.clone();
                if self.root_is_ref_global() {
                    unset_path(&mut Value::Ref(rc), steps, &cx)
                } else {
                    unset_cell(&rc, steps, &cx)
                }
            }
        };
        self.note_replaced();
        self.flush_path_diags()?;
        r
    }

    /// zend_assign_to_string_offset with an object value: after the
    /// offset's checks, the value goes through `__toString`, then the
    /// write runs again with the string (its offset diagnostics already
    /// shown).
    ///
    /// Any other value waits for each diagnostic: when its handler throws
    /// or replaces the string, nothing is written.
    #[cold]
    #[inline(never)]
    fn string_offset_go_on(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        v: Option<Value>,
        r: Result<(), Thrown>,
    ) -> Result<(), Thrown> {
        let string = |vm: &Self| match deref(&vm.cursor_read_steps(top, &steps[..steps.len() - 1]))
        {
            Value::Str(s) => Some(s),
            _ => None,
        };
        let mut shown = PATH_DIAGS.with(|d| d.borrow().len());
        let mut held = string(self);
        self.flush_path_diags()?;
        r?;
        let Some(mut v) = v else {
            return Ok(());
        };
        if let Value::Object(_) | Value::Closure(_) = v {
            v = Value::str(self.to_string_vm(&v)?);
        }
        loop {
            // zend_assign_to_string_offset holds the string meanwhile.
            if !matches!((&held, string(self)), (Some(a), Some(b)) if a.ptr_eq(&b)) {
                set_string_offset_result(Value::Null);
                return Ok(());
            }
            held = None;
            STRING_OFFSET_SHOWN.set(shown);
            let r = self.string_offset_assign(top, steps, v.clone());
            STRING_OFFSET_SHOWN.set(0);
            let waits = STRING_OFFSET_WAITS
                .with(|w| w.borrow_mut().take())
                .is_some();
            if waits {
                held = string(self);
            }
            let diags = PATH_DIAGS.with(|d| std::mem::take(&mut *d.borrow_mut()));
            for (level, msg) in diags.iter().skip(shown) {
                self.diag(*level, msg)?;
            }
            if !waits {
                return r;
            }
            shown = diags.len();
        }
    }

    fn string_offset_assign(
        &mut self,
        top: usize,
        steps: &[CursorStep],
        s: Value,
    ) -> Result<(), Thrown> {
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: self.stack[top].defining_class,
            called: self.stack[top].called_class,
            incdec: false,
            root_cell: Default::default(),
        };
        let r = match &self.cursor_root {
            CursorRoot::Cv(r) => assign_path(&mut self.stack[top].regs[*r as usize], steps, s, &cx),
            CursorRoot::Cell(rc) => {
                let rc = rc.clone();
                assign_cell(&rc, steps, s, &cx)
            }
        };
        self.note_replaced();
        r.map(|_| ())
    }

    /// `$str[$k]->…` written: the offset's own checks, then "Cannot use
    /// string offset as an object" (or "as an array" for an element of it,
    /// `dst`, which the next instruction fetches).
    pub(crate) fn string_offset_as_object(&mut self, top: usize, k: &Value, dst: Reg) -> Thrown {
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: self.stack[top].defining_class,
            called: self.stack[top].called_class,
            incdec: self.incdec_write,
            root_cell: Default::default(),
        };
        let checked = string_offset(k, false, &cx);
        if let Err(t) = self.flush_path_diags() {
            return t;
        }
        let f = &self.stack[top];
        let element = matches!(f.proto.code.get(f.pc()),
            Some(Instr::DimFetchW { arr, .. } | Instr::DimAppendW { arr, .. }
                | Instr::DimFetchUnset { arr, .. }) if *arr == dst);
        match checked {
            Err(t) => t,
            Ok(_) if element => Thrown::error("Error", "Cannot use string offset as an array"),
            Ok(_) => Thrown::error("Error", "Cannot use string offset as an object"),
        }
    }

    /// Emit the diagnostics a cursor-path walk queued ([`path_diag`]).
    fn flush_path_diags(&mut self) -> Result<(), Thrown> {
        let diags = PATH_DIAGS.with(|d| std::mem::take(&mut *d.borrow_mut()));
        for (level, msg) in diags {
            if self.rw_null_keys > 0 && msg == NULL_OFFSET_DEPRECATION.as_bytes() {
                self.rw_null_keys -= 1;
                continue;
            }
            if self.skip_false_dep > 0 && msg == FALSE_TO_ARRAY.as_bytes() {
                self.skip_false_dep -= 1;
                continue;
            }
            self.diag(level, &msg)?;
        }
        Ok(())
    }

    /// Whether `$h[k]` goes through the object's dimension handlers: an
    /// ArrayAccess class, or one with native ones (ResourceBundle).
    pub(crate) fn offset_object(&self, h: &ObjectHandle) -> bool {
        self.handlers_of(h).is_some_and(|t| t.dimension.is_some())
            || self.class_implements(h.borrow().class, b"ArrayAccess")
    }

    /// [`Instr::DimFetchW`] of a container that is no ArrayAccess object
    /// (zend_fetch_dimension_address(BP_VAR_W)): a missing element is made,
    /// null, without a word.
    pub(crate) fn dim_fetch_w(
        &mut self,
        top: usize,
        arr: Reg,
        a: &Value,
        key: &Value,
    ) -> Result<Value, Thrown> {
        match a {
            Value::Array(arr) => {
                if let Value::Int(_) | Value::Str(_) = key {
                    let k = self.dim_key(key, false)?;
                    if let Some(v) = k.and_then(|k| arr.get(&k)) {
                        return Ok(deref(v));
                    }
                }
            }
            Value::Null | Value::Undef | Value::Bool(false) => {}
            Value::Object(_) | Value::Closure(_) => return self.dim_read(a, key, DimMode::Read),
            _ => {
                return Err(Thrown::error(
                    "Error",
                    "Cannot use a scalar value as an array",
                ))
            }
        }
        self.make_fetched(top, arr, a, CursorStep::Key(key.clone()))
    }

    /// [`Instr::DimAppendW`]: FETCH_DIM_W with no dimension, as the object
    /// of a property write.
    pub(crate) fn dim_append_w(&mut self, top: usize, arr: Reg) -> Result<Value, Thrown> {
        let a = self.reg_get(top, arr);
        match &a {
            Value::Object(h) if self.offset_object(h) => {
                let cell = self.aa_fetch_w(h, &CursorStep::Append, Value::Null, DimFetch::W)?;
                let v = cell.borrow().clone();
                return Ok(v);
            }
            Value::Str(_) => {
                return Err(Thrown::error(
                    "Error",
                    "[] operator not supported for strings",
                ))
            }
            Value::Object(h) => {
                let name = self.classes[h.borrow().class as usize].name.clone();
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Cannot use object of type {} as array",
                        lossless(name.as_bytes())
                    ),
                ));
            }
            Value::Closure(_) => {
                return Err(Thrown::error(
                    "Error",
                    "Cannot use object of type Closure as array",
                ))
            }
            Value::Null | Value::Undef | Value::Array(_) | Value::Bool(false) => {}
            _ => {
                return Err(Thrown::error(
                    "Error",
                    "Cannot use a scalar value as an array",
                ))
            }
        }
        self.make_fetched(top, arr, &a, CursorStep::Append)
    }

    /// The element `step` of the array, null or false `a`, which register
    /// `arr` holds for a property write: null, unless it is there. It is made
    /// where the container was fetched from.
    #[cold]
    #[inline(never)]
    fn make_fetched(
        &mut self,
        top: usize,
        arr: Reg,
        a: &Value,
        step: CursorStep,
    ) -> Result<Value, Thrown> {
        let open = self.open_fetched(top, arr);
        let r = self.make_fetched_at(top, open, a, step);
        self.cursor_steps.clear();
        self.cursor_release();
        r
    }

    fn make_fetched_at(
        &mut self,
        top: usize,
        open: bool,
        a: &Value,
        step: CursorStep,
    ) -> Result<Value, Thrown> {
        let mut steps = self.cursor_steps.clone();
        steps.push(step.clone());
        if let Value::Bool(false) = a {
            let made = PhpArray::new();
            if !open {
                self.diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY)?;
            } else if self.false_replace(top, &steps, &made)?
                && !self.path_is_ref(top, &steps[..steps.len() - 1])
            {
                if let Err(e) = self.diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY) {
                    // (The fetch goes on.)
                    if made.ref_count() >= 2 {
                        self.path_put(top, &steps, Value::Null);
                    }
                    return Err(e);
                }
                if made.ref_count() < 2 {
                    return Ok(Value::Null);
                }
            }
        }
        if let CursorStep::Key(key) = &step {
            let Some(k) = self.dim_key(key, false)? else {
                return Err(match open {
                    true => self.rw_illegal_offset(top, &steps, key),
                    false => self.illegal_array_offset(top, key),
                });
            };
            if let Value::Array(arr) = a {
                if let Some(v) = arr.get(&k) {
                    return Ok(deref(v));
                }
            }
            *steps.last_mut().expect("the step") = CursorStep::Key(match k {
                ArrayKey::Int(n) => Value::Int(n),
                ArrayKey::Str(s) => Value::Str(s),
            });
        }
        if open {
            self.cursor_write(top, &steps, Value::Null)?;
        }
        Ok(Value::Null)
    }

    /// Open the cursor where the fetches for a property write that led to
    /// register `r` went. False: it holds a value of its own, or user code
    /// (`__get`, offsetGet) had a hand in it.
    fn open_fetched(&mut self, top: usize, r: Reg) -> bool {
        self.cursor_root = CursorRoot::Cv(0);
        self.cursor_static = None;
        self.cursor_global = None;
        self.rw_null_keys = 0;
        self.cursor_null_key = false;
        self.cursor_ref_null = 0;
        self.cursor_steps.clear();
        let mut steps = CursorSteps::new();
        let (mut r, mut pc) = (r, self.stack[top].pc());
        let proto = self.stack[top].proto.clone();
        // (A reference `__get` handed out is written through.)
        while r >= proto.num_cvs && !matches!(self.stack[top].regs[r as usize], Value::Ref(_)) {
            let made = |i: &Instr| match *i {
                Instr::DimFetchW { dst, .. }
                | Instr::DimAppendW { dst, .. }
                | Instr::FetchPropW { dst, .. }
                | Instr::FetchPropDynW { dst, .. }
                | Instr::FetchStaticProp { dst, .. }
                | Instr::FetchGlobal { dst, .. } => dst == r,
                _ => false,
            };
            let Some(at) = proto.code[..pc].iter().rposition(made) else {
                return false;
            };
            pc = at;
            match proto.code[at] {
                Instr::DimFetchW { arr, key, .. } => {
                    let k = self.reg_get(top, key);
                    steps.push(CursorStep::Key(match ArrayKey::from_value(&k) {
                        Some(ArrayKey::Int(n)) => Value::Int(n),
                        Some(ArrayKey::Str(s)) => Value::Str(s),
                        None => return false,
                    }));
                    r = arr;
                }
                // (Resolved below: the last element now.)
                Instr::DimAppendW { arr, .. } => {
                    steps.push(CursorStep::Append);
                    r = arr;
                }
                Instr::FetchPropW { obj, name, .. } => {
                    steps.push(CursorStep::Prop(proto.names[name as usize].clone()));
                    r = obj;
                    if !matches!(deref(&self.reg_get(top, obj)), Value::Object(_)) {
                        return false;
                    }
                    break;
                }
                Instr::FetchPropDynW { obj, name, .. } => {
                    let n = conv::to_string_bytes(&self.reg_get(top, name));
                    steps.push(CursorStep::Prop(PhpStr::from(&n[..])));
                    r = obj;
                    if !matches!(deref(&self.reg_get(top, obj)), Value::Object(_)) {
                        return false;
                    }
                    break;
                }
                Instr::FetchGlobal {
                    name, write: true, ..
                } => {
                    let n = conv::to_string_bytes(&self.reg_get(top, name));
                    self.cursor_root = CursorRoot::Cell(self.global_cell(&n));
                    break;
                }
                Instr::FetchStaticProp {
                    class,
                    name,
                    write: true,
                    ..
                } => {
                    let name = &proto.names[name as usize];
                    let Ok(cls) = self.resolve_class_autoload(top, class) else {
                        return false;
                    };
                    let Ok(cell) = self.static_prop_cell(cls, name.as_bytes()) else {
                        return false;
                    };
                    self.note_cursor_static(&cell, cls, name.as_bytes());
                    self.cursor_root = CursorRoot::Cell(cell);
                    break;
                }
                _ => return false,
            }
        }
        if let CursorRoot::Cv(_) = self.cursor_root {
            self.cursor_root = CursorRoot::Cv(r);
        }
        steps.reverse();
        for i in 0..steps.len() {
            if let CursorStep::Append = steps[i] {
                let Value::Array(a) = deref(&self.cursor_read_steps(top, &steps[..i])) else {
                    return false;
                };
                let Some((k, _)) = a.last() else {
                    return false;
                };
                steps[i] = CursorStep::Key(match k {
                    ArrayKey::Int(n) => Value::Int(n),
                    ArrayKey::Str(s) => Value::Str(s),
                });
            }
        }
        let plain = matches!(self.cursor_magic_split(top, &steps), MagicSplit::Plain);
        self.cursor_steps = steps;
        plain
    }

    /// `offsetGet($key)` on an ArrayAccess object.
    pub(crate) fn aa_offset_get(&mut self, h: &ObjectHandle, key: Value) -> Result<Value, Thrown> {
        if let Some(d) = self.handlers_of(h).and_then(|t| t.dimension) {
            return Ok((d.read)(self, h, Some(&key), DimType::R)?.unwrap_or(Value::Null));
        }
        // spl_array_read_dimension: no call, so no frame.
        if let Some(owner) = self.spl_array_owner(h, b"offsetget") {
            let storage = self.spl_array_storage(h, owner)?;
            let is_array = matches!(&*storage.borrow(), Value::Array(_));
            if is_array {
                let akey = self.spl_array_key(h, &key)?;
                let found = match &*storage.borrow() {
                    Value::Array(a) => a.get(&akey).map(deref),
                    _ => None,
                };
                if found.is_none() {
                    self.undefined_key(&akey)?;
                }
                return Ok(found.unwrap_or(Value::Null));
            }
        }
        if let Some(v) = self.storage_dim(h, &key) {
            return v;
        }
        let cls = h.borrow().class;
        match self.lookup_method(cls, b"offsetget") {
            Some(m) => self.call_sync(&m, Some(h.clone()), cls, vec![key]),
            None => Ok(Value::Null),
        }
    }

    /// spl_object_storage_read_dimension of a SplObjectStorage (not of a
    /// subclass) and an object: no call, so no frame.
    fn storage_dim(&self, h: &ObjectHandle, key: &Value) -> Option<Result<Value, Thrown>> {
        let cls = h.borrow().class;
        let id = match key {
            Value::Object(k) if self.class(cls).name.as_bytes() == b"SplObjectStorage" => {
                k.borrow().id as i64
            }
            _ => return None,
        };
        let element = |name: &str| -> Option<Value> {
            let name = PhpStr::from(name);
            let k = classes::resolve_prop(&self.classes, cls, Some(cls), &name);
            let PropRes::Slot(k) = k else { return None };
            match h.borrow().props().get(&k).map(deref)? {
                Value::Array(a) => a.get(&ArrayKey::Int(id)).map(deref),
                _ => None,
            }
        };
        Some(match element("__v") {
            Some(v) => Ok(v),
            None => Err(Thrown::error(
                "UnexpectedValueException",
                "Object not found",
            )),
        })
    }

    /// `offsetExists($key)` on an ArrayAccess object, as a bool.
    pub(crate) fn aa_offset_exists(
        &mut self,
        h: &ObjectHandle,
        key: Value,
    ) -> Result<bool, Thrown> {
        if let Some(d) = self.handlers_of(h).and_then(|t| t.dimension) {
            return (d.has)(self, h, &key, false);
        }
        let cls = h.borrow().class;
        let m = self.lookup_method(cls, b"offsetexists").unwrap();
        let r = self.call_sync(&m, Some(h.clone()), cls, vec![key])?;
        Ok(conv::to_bool(&r))
    }

    /// Before a read-modify-write (compound assignment / `++`) through an
    /// ArrayAccess object that is not the leaf: fetch that element once (php's
    /// single FETCH_DIM_RW), and re-root the open cursor at the result so the
    /// read and the following write both go there.
    pub(crate) fn cursor_settle_offsets(&mut self, top: usize) -> Result<(), Thrown> {
        loop {
            let steps = std::mem::take(&mut self.cursor_steps);
            match self.cursor_magic_split(top, &steps) {
                MagicSplit::Offset(i, h) if i + 1 < steps.len() => {
                    let key = aa_key(&steps[i]).unwrap_or(Value::Null);
                    let cell = self.aa_fetch_w(&h, &steps[i], key, DimFetch::Rw)?;
                    self.cursor_root = CursorRoot::Cell(cell);
                    self.cursor_steps = CursorSteps::from(&steps[i + 1..]);
                }
                // (`__get` runs once, and what it returns by reference is
                // read and written.)
                MagicSplit::Nested(i, h, name) => {
                    let cell = self.magic_write_cell(top, h, name, false)?;
                    self.cursor_reroot(cell);
                    self.cursor_steps = CursorSteps::from(&steps[i + 1..]);
                }
                MagicSplit::Lazy(i, h) => {
                    let cell = match self.lazy_cursor_cell(&h) {
                        Ok(c) => c,
                        Err(e) => {
                            self.cursor_steps = steps;
                            return Err(e);
                        }
                    };
                    if i + 1 == steps.len() {
                        if let Err(e) = self.lazy_leaf_check(top, &h, &steps[i]) {
                            self.cursor_steps = steps;
                            return Err(e);
                        }
                    }
                    self.cursor_root = CursorRoot::Cell(cell);
                    self.cursor_steps = CursorSteps::from(&steps[i..]);
                }
                _ => {
                    self.cursor_steps = steps;
                    return Ok(());
                }
            }
        }
    }

    /// Where the variable `name` of frame `top` lives, for a variable-variable:
    /// its compiled slot, else a cell in the frame's by-name table ({main}'s is
    /// the globals table, shared with `global`). `None` when the variable does
    /// not exist. (Auto-globals are resolved at compile time in php, so
    /// `$$n` with `$n = '_SERVER'` inside a function is undefined.)
    pub(crate) fn var_var_lookup(
        &self,
        top: usize,
        name: &[u8],
    ) -> Option<Result<Reg, Rc<RefCell<Value>>>> {
        if let Some(i) = scope::named_cv(&self.stack[top].proto, name) {
            return Some(Ok(i));
        }
        // The global scope ({main}, top-level includes) is the global
        // symbol table.
        if self.stack[top].global_scope {
            return self.globals.get(name).map(|c| Err(c.clone()));
        }
        // An include/eval frame has no scope of its own: a variable it has no
        // slot for lives in the including scope.
        if let Some(caller) = self.stack[top].include_caller() {
            return match self.var_var_lookup(caller, name)? {
                Ok(cv) => Some(Err(self.slot_cell_ro(caller, cv))),
                Err(cell) => Some(Err(cell)),
            };
        }
        let vars = &self.stack[top].rare.get()?.dyn_vars;
        vars.get(name).map(|c| Err(c.clone()))
    }

    /// Make the variable `name` of frame `top` (a variable-variable) an alias
    /// of `cell`, as `global $$n` does.
    pub(crate) fn var_var_bind(&mut self, top: usize, name: &[u8], cell: Rc<RefCell<Value>>) {
        if self.stack[top].global_scope {
            // Re-points the symbol-table entry and every live global-scope
            // frame's slot of that name.
            self.rebind_global(name, cell);
            return;
        }
        if let Some(i) = scope::named_cv(&self.stack[top].proto, name) {
            self.stack[top].regs[i as usize] = Value::Ref(cell);
            self.sync_global_cv(top, i);
        } else if let Some(caller) = self.stack[top].include_caller() {
            self.var_var_bind(caller, name, cell);
        } else {
            let vars = &mut self.stack[top].rare.make().dyn_vars;
            vars.insert(name.to_vec(), cell);
        }
    }

    /// `unset($$n)`: drop frame `top`'s variable `name` (a compiled slot
    /// becomes undefined, as `unset($x)` does; a by-name variable is removed).
    pub(crate) fn var_var_unset(&mut self, top: usize, name: &[u8]) {
        if self.stack[top].global_scope {
            self.unset_global(name);
            return;
        }
        if let Some(i) = scope::named_cv(&self.stack[top].proto, name) {
            self.unset_cv(top, i);
        } else if let Some(caller) = self.stack[top].include_caller() {
            self.var_var_unset(caller, name);
        } else if let Some(r) = self.stack[top].rare.get_mut() {
            if let Some(c) = r.dyn_vars.shift_remove(name) {
                self.note_drop(&Value::Ref(c));
            }
        }
    }

    /// The cell behind CV `cv` of frame `top` when it is already a reference,
    /// else a detached copy (read-only use).
    fn slot_cell_ro(&self, top: usize, cv: Reg) -> Rc<RefCell<Value>> {
        match &self.stack[top].regs[cv as usize] {
            Value::Ref(rc) => rc.clone(),
            v => Rc::new(RefCell::new(v.clone())),
        }
    }

    /// [`Self::var_var_lookup`], creating the variable when it does not exist.
    pub(crate) fn var_var_slot(
        &mut self,
        top: usize,
        name: &[u8],
    ) -> Result<Reg, Rc<RefCell<Value>>> {
        if let Some(i) = scope::named_cv(&self.stack[top].proto, name) {
            return Ok(i);
        }
        if self.stack[top].global_scope {
            return Err(self.global_cell(name));
        }
        if let Some(caller) = self.stack[top].include_caller() {
            return Err(match self.var_var_slot(caller, name) {
                Ok(cv) => self.promote_slot(caller, cv),
                Err(cell) => cell,
            });
        }
        Err(self.stack[top].rare.make().dyn_vars.cell(name))
    }

    /// An ArrayAccess element fetched for writing below it (php's
    /// FETCH_DIM_W/RW/UNSET on an object): `offsetGet`, whose result is the
    /// cell further writes land in — a temporary unless it returned by
    /// reference ("Indirect modification of overloaded element" notice when
    /// that temporary is not an object, which writes could still reach).
    /// ArrayObject / ArrayIterator without a user `offsetGet` hand out their
    /// storage element directly (spl_array_get_dimension_ptr).
    pub(crate) fn aa_fetch_w(
        &mut self,
        h: &ObjectHandle,
        step: &CursorStep,
        key: Value,
        mode: DimFetch,
    ) -> Result<Rc<RefCell<Value>>, Thrown> {
        if let Some(cell) = self.spl_array_dim_ptr(h, step, &key, mode)? {
            return Ok(cell);
        }
        if let Some(d) = self.handlers_of(h).and_then(|t| t.dimension) {
            let ty = match mode {
                DimFetch::W => DimType::W,
                DimFetch::Rw => DimType::Rw,
                DimFetch::Unset => DimType::Unset,
            };
            let got = (d.read)(self, h, aa_key_opt(step).as_ref(), ty)?;
            return Ok(match got {
                Some(Value::Ref(rc)) => rc,
                other => {
                    let other = other.unwrap_or(Value::Null);
                    if !matches!(other, Value::Object(_) | Value::Closure(_)) {
                        self.indirect_overloaded_notice(h)?;
                    }
                    Rc::new(RefCell::new(other))
                }
            });
        }
        if matches!(step, CursorStep::Append) && self.spl_array_base(h).is_some() {
            return self.spl_array_append_fetch(h);
        }
        let fetch = match mode {
            DimFetch::W | DimFetch::Rw => builtins::MagicFetch::Write,
            DimFetch::Unset => builtins::MagicFetch::Read,
        };
        let got = self.fetching_as(fetch, |vm| vm.aa_offset_get(h, key))?;
        Ok(match got {
            Value::Ref(rc) => rc,
            other => {
                if !matches!(other, Value::Object(_) | Value::Closure(_)) {
                    self.indirect_overloaded_notice(h)?;
                }
                Rc::new(RefCell::new(other))
            }
        })
    }

    /// The ArrayObject / ArrayIterator class `h` is or derives from.
    pub(crate) fn spl_array_base(&self, h: &ObjectHandle) -> Option<ClassId> {
        let cls = h.borrow().class;
        self.class(cls).ancestors.iter().copied().find(|&a| {
            let n = self.class(a).name.as_bytes();
            n == b"ArrayObject" || n == b"ArrayIterator"
        })
    }

    /// spl_array_has_dimension_ex: `isset($ao[$k])` (`check_empty` false)
    /// or `!empty($ao[$k])`. A user offsetExists is asked first; the
    /// storage is read directly unless a user offsetGet must supply the
    /// value.
    pub(crate) fn spl_array_has_dim(
        &mut self,
        h: &ObjectHandle,
        base: ClassId,
        k: Value,
        check_empty: bool,
    ) -> Result<bool, Thrown> {
        let user_has = self.spl_array_owner(h, b"offsetexists").is_none();
        let user_get = self.spl_array_owner(h, b"offsetget").is_none();
        let mut value = None;
        if user_has {
            if !self.aa_offset_exists(h, k.clone())? {
                return Ok(false);
            }
            if !check_empty {
                return Ok(true);
            }
            if user_get {
                value = Some(self.aa_offset_get(h, k.clone())?);
            }
        }
        let value = match value {
            Some(v) => v,
            None => {
                let storage = self.spl_array_storage(h, base)?;
                let akey = self.spl_array_key_in(h, &k, SplKeyUse::Isset)?;
                let found = match &*storage.borrow() {
                    Value::Array(a) => a.get(&akey).map(deref),
                    _ => None,
                };
                let Some(found) = found else {
                    return Ok(false);
                };
                if check_empty && user_get {
                    self.aa_offset_get(h, k)?
                } else {
                    found
                }
            }
        };
        if check_empty {
            self.truthy(&deref(&value))
        } else {
            Ok(!matches!(deref(&value), Value::Null))
        }
    }

    /// spl_array_read_dimension_ex in BP_VAR_IS (`$ao[$k] ?? ...`, a
    /// nested isset): one key conversion, no warning for a missing key.
    fn spl_array_read_is(
        &mut self,
        h: &ObjectHandle,
        base: ClassId,
        k: Value,
    ) -> Result<Value, Thrown> {
        let user_has = self.spl_array_owner(h, b"offsetexists").is_none();
        let user_get = self.spl_array_owner(h, b"offsetget").is_none();
        if user_get || user_has {
            if !self.spl_array_has_dim(h, base, k.clone(), false)? {
                return Ok(Value::Null);
            }
            if user_get {
                return self.aa_offset_get(h, k);
            }
        }
        let storage = self.spl_array_storage(h, base)?;
        let akey = self.spl_array_key_in(h, &k, SplKeyUse::Isset)?;
        let found = match &*storage.borrow() {
            Value::Array(a) => a.get(&akey).map(deref),
            _ => None,
        };
        Ok(found.unwrap_or(Value::Null))
    }

    /// spl_array_unset_dimension_ex for ArrayObject's built-in offsetUnset.
    fn spl_array_unset_dim(
        &mut self,
        h: &ObjectHandle,
        base: ClassId,
        k: &Value,
    ) -> Result<(), Thrown> {
        self.spl_array_check_sorting(h, base)?;
        let akey = self.spl_array_key_in(h, k, SplKeyUse::Unset)?;
        let storage = self.spl_array_storage(h, base)?;
        if let Value::Array(a) = &mut *storage.borrow_mut() {
            a.remove(&akey);
        }
        // Backed by an object: its property table too.
        {
            let cx = PropCtx {
                classes: &self.classes,
                typed: &self.typed_refs,
                scope: Some(base),
                called: Some(base),
                incdec: false,
                root_cell: Default::default(),
            };
            let mut obj = Value::Object(h.clone());
            let o = make_ref_path(&mut obj, &[CursorStep::Prop(PhpStr::from("__o"))], &cx)?;
            let backing = o.borrow().clone();
            if let Value::Object(o) = backing {
                let key = match akey {
                    rhp_values::ArrayKey::Int(n) => PhpStr::from_bytes(n.to_string().into_bytes()),
                    rhp_values::ArrayKey::Str(s) => s,
                };
                rhp_builtins::Host::prop_store(self, &o, &key, None);
            }
        }
        self.collect_released()
    }

    /// spl_array_read_dimension_ex for `$ao[]` with a user offsetGet: it is
    /// called with an undefined offset, so a required `$offset` fails ("not
    /// passed") and the result is php's uninitialized_zval (the notice).
    fn spl_array_append_fetch(&mut self, h: &ObjectHandle) -> Result<Rc<RefCell<Value>>, Thrown> {
        let cls = h.borrow().class;
        let Some(m) = self.lookup_method(cls, b"offsetget") else {
            self.indirect_overloaded_notice(h)?;
            return Ok(Rc::new(RefCell::new(Value::Null)));
        };
        // (zend_handle_undef_args: only a RECV_INIT takes its default; a
        // variadic one fails too, without a name.)
        let got = match m.proto.params.first() {
            Some(p) if p.default.is_none() => {
                let pname = if p.variadic {
                    String::new()
                } else {
                    let n = &m.proto.names[p.name as usize];
                    format!(" (${})", lossless(n.as_bytes()))
                };
                Err(Thrown::error(
                    "ArgumentCountError",
                    format!(
                        "{}::{}(): Argument #1{pname} not passed",
                        self.class_name_lossy(m.defining_class),
                        lossless(m.proto.name.as_bytes()),
                    ),
                ))
            }
            _ => self.fetching_as(builtins::MagicFetch::Write, |vm| {
                vm.call_sync(&m, Some(h.clone()), cls, vec![])
            }),
        };
        match got {
            Ok(Value::Ref(rc)) => Ok(rc),
            Ok(v @ (Value::Object(_) | Value::Closure(_))) => Ok(Rc::new(RefCell::new(v))),
            Err(e) => {
                self.indirect_overloaded_notice(h)?;
                Err(e)
            }
            Ok(v) => {
                self.indirect_overloaded_notice(h)?;
                Ok(Rc::new(RefCell::new(v)))
            }
        }
    }

    pub(crate) fn indirect_overloaded_notice(&mut self, h: &ObjectHandle) -> Result<(), Thrown> {
        let cls = h.borrow().class;
        let msg = format!(
            "Indirect modification of overloaded element of {} has no effect",
            lossless(self.class(cls).name.as_bytes())
        );
        self.diag(builtins::E_NOTICE, &msg)
    }

    /// The built-in ArrayObject / ArrayIterator class `h` derives from, when
    /// its `method` is still the built-in one (not overridden in user code).
    pub(crate) fn spl_array_owner(&self, h: &ObjectHandle, method: &[u8]) -> Option<ClassId> {
        let cls = h.borrow().class;
        let m = self.lookup_method(cls, method)?;
        let owner = self.class(m.defining_class).name.as_bytes();
        (owner == b"ArrayObject" || owner == b"ArrayIterator").then_some(m.defining_class)
    }

    /// A reference to the backing array of a built-in ArrayObject /
    /// ArrayIterator (`owner` declares the storage property).
    pub(crate) fn spl_array_storage(
        &mut self,
        h: &ObjectHandle,
        owner: ClassId,
    ) -> Result<Rc<RefCell<Value>>, Thrown> {
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: Some(owner),
            called: Some(owner),
            incdec: false,
            root_cell: Default::default(),
        };
        let mut obj = Value::Object(h.clone());
        make_ref_path(&mut obj, &[CursorStep::Prop(PhpStr::from("__s"))], &cx)
    }

    /// spl_array_object's nApplyCount (the prelude's `__n`): no write while
    /// the array is being sorted.
    fn spl_array_check_sorting(&mut self, h: &ObjectHandle, owner: ClassId) -> Result<(), Thrown> {
        let k = classes::resolve_prop(
            &self.classes,
            h.borrow().class,
            Some(owner),
            &PhpStr::from("__n"),
        );
        let PropRes::Slot(k) = k else { return Ok(()) };
        if matches!(h.borrow().props().get(&k).map(deref), Some(Value::Int(n)) if n > 0) {
            return Err(Thrown::error(
                "Error",
                "Modification of ArrayObject during sorting is prohibited",
            ));
        }
        Ok(())
    }

    /// The object a built-in ArrayIterator is backed by (its `__o`).
    pub(crate) fn spl_array_backing(
        &mut self,
        h: &ObjectHandle,
        owner: ClassId,
    ) -> Result<Option<ObjectHandle>, Thrown> {
        if self.class(owner).name.as_bytes() != b"ArrayIterator" {
            return Ok(None);
        }
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: Some(owner),
            called: Some(owner),
            incdec: false,
            root_cell: Default::default(),
        };
        let mut obj = Value::Object(h.clone());
        let o = make_ref_path(&mut obj, &[CursorStep::Prop(PhpStr::from("__o"))], &cx)?;
        let v = o.borrow().clone();
        Ok(match v {
            Value::Object(o) => Some(o),
            _ => None,
        })
    }

    /// The storage key of offset `key` of the built-in ArrayObject /
    /// ArrayIterator `h` (spl_array_get_dimension_ptr's conversion).
    pub(crate) fn spl_array_key(
        &mut self,
        h: &ObjectHandle,
        key: &Value,
    ) -> Result<rhp_values::ArrayKey, Thrown> {
        self.spl_array_key_in(h, key, SplKeyUse::Access)
    }

    /// spl_array's get_hash_key, failing with zend_illegal_container_offset's
    /// message for the fetch type.
    fn spl_array_key_in(
        &mut self,
        h: &ObjectHandle,
        key: &Value,
        how: SplKeyUse,
    ) -> Result<rhp_values::ArrayKey, Thrown> {
        let akey = self.dim_key(&deref(key), false)?;
        akey.ok_or_else(|| {
            let ty = rhp_builtins::zval_type_name(self, key);
            // (%pS: an anonymous class's whole name.)
            let on = self.class_name_lossy(h.borrow().class);
            Thrown::type_error(match how {
                SplKeyUse::Access => format!("Cannot access offset of type {ty} on {on}"),
                SplKeyUse::Isset => format!("Cannot access offset of type {ty} in isset or empty"),
                SplKeyUse::Unset => format!("Cannot unset offset of type {ty} on {on}"),
            })
        })
    }

    /// zend_undefined_offset / zend_undefined_index.
    fn undefined_key(&mut self, key: &ArrayKey) -> Result<(), Thrown> {
        let msg = match key.to_value() {
            Value::Int(n) => format!("Undefined array key {n}"),
            k => format!(
                "Undefined array key \"{}\"",
                lossless(&conv::to_string_bytes(&k))
            ),
        };
        self.diag(builtins::E_WARNING, &msg)
    }

    /// php's spl_array_get_dimension_ptr for a built-in ArrayObject /
    /// ArrayIterator whose `offsetGet` is not overridden: the storage element
    /// itself (created as null for a write; "Undefined array key" first for a
    /// read-modify-write). `None`: not such an object.
    fn spl_array_dim_ptr(
        &mut self,
        h: &ObjectHandle,
        step: &CursorStep,
        key: &Value,
        mode: DimFetch,
    ) -> Result<Option<Rc<RefCell<Value>>>, Thrown> {
        let Some(owner) = self.spl_array_owner(h, b"offsetget") else {
            return Ok(None);
        };
        // `$ao[][...]`: no offset — php's uninitialized_zval.
        if matches!(step, CursorStep::Append) {
            self.indirect_overloaded_notice(h)?;
            return Ok(Some(Rc::new(RefCell::new(Value::Null))));
        }
        if !matches!(mode, DimFetch::Unset) {
            self.spl_array_check_sorting(h, owner)?;
        }
        let storage = self.spl_array_storage(h, owner)?;
        let akey = match mode {
            // uninitialized_zval after the TypeError: the notice follows.
            DimFetch::Unset => match self.spl_array_key_in(h, key, SplKeyUse::Unset) {
                Ok(k) => k,
                Err(e) => {
                    self.indirect_overloaded_notice(h)?;
                    return Err(e);
                }
            },
            _ => self.spl_array_key(h, key)?,
        };
        let exists = matches!(&*storage.borrow(), Value::Array(a) if a.get(&akey).is_some());
        if !exists {
            match mode {
                DimFetch::Unset => {
                    self.indirect_overloaded_notice(h)?;
                    return Ok(Some(Rc::new(RefCell::new(Value::Null))));
                }
                DimFetch::Rw => self.undefined_key(&akey)?,
                DimFetch::W => {}
            }
        }
        let cx = PropCtx {
            classes: &self.classes,
            typed: &self.typed_refs,
            scope: Some(owner),
            called: Some(owner),
            incdec: false,
            root_cell: Default::default(),
        };
        let mut slot = storage.borrow_mut();
        make_ref_path(&mut slot, &[CursorStep::Key(akey.to_value())], &cx).map(Some)
    }

    /// Promote a CV slot to a shared reference cell, returning the cell. If the
    /// slot already holds a `Ref`, its cell is reused. An undefined variable
    /// becomes null: a PHP reference always holds a value.
    pub(crate) fn promote(&mut self, top: usize, cv: Reg) -> Rc<RefCell<Value>> {
        let rc = self.promote_slot(top, cv);
        crate::dispatch::cell_define(&rc);
        rc
    }

    /// [`Vm::promote`] keeping an undefined variable undefined: the cell is
    /// the variable's storage shared by name (an include's scope), not a PHP
    /// reference.
    pub(crate) fn promote_slot(&mut self, top: usize, cv: Reg) -> Rc<RefCell<Value>> {
        let f = &self.stack[top];
        if f.global_scope {
            if let Some(n) = f.proto.cv_var_names.get(cv as usize) {
                if !self.ref_globals.contains(n.as_bytes()) {
                    self.ref_globals.insert(n.as_bytes().to_vec());
                }
            }
        }
        let slot = &mut self.stack[top].regs[cv as usize];
        match slot {
            Value::Ref(rc) => rc.clone(),
            other => {
                let v = std::mem::replace(other, Value::Undef);
                let rc = Rc::new(RefCell::new(v));
                *other = Value::Ref(rc.clone());
                rc
            }
        }
    }

    /// php's array-offset key conversion for a read (`zend_fetch_dimension_
    /// address_inner` / `slow_index_convert`), with its diagnostics. `None`:
    /// an illegal offset type (TypeError raised by the caller).
    #[inline]
    fn dim_key(&mut self, key: &Value, quiet: bool) -> Result<Option<ArrayKey>, Thrown> {
        let _ = quiet;
        match key {
            Value::Int(n) => return Ok(Some(ArrayKey::Int(*n))),
            Value::Str(s) => return Ok(Some(ArrayKey::from_php_str(s))),
            _ => {}
        }
        self.dim_key_slow(key)
    }

    #[inline(never)]
    fn dim_key_slow(&mut self, key: &Value) -> Result<Option<ArrayKey>, Thrown> {
        match key {
            Value::Null => self.diag(
                builtins::E_DEPRECATED,
                "Using null as an array offset is deprecated, use an empty string instead",
            )?,
            Value::Float(f) => {
                for (level, msg) in builtins::zend::operators::dval_to_lval_safe_msgs(*f) {
                    self.diag(level, &msg)?;
                }
            }
            Value::Resource(r) => self.diag(
                builtins::E_WARNING,
                &format!(
                    "Resource ID#{} used as offset, casting to integer ({})",
                    r.id, r.id
                ),
            )?,
            _ => {}
        }
        Ok(ArrayKey::from_value(key))
    }

    /// The key of an array literal element (ZEND_INIT_ARRAY /
    /// ZEND_ADD_ARRAY_ELEMENT): php's offset diagnostics, and
    /// zend_illegal_container_offset's TypeError for an unusable key.
    pub(crate) fn init_array_key(&mut self, k: &Value) -> Result<ArrayKey, Thrown> {
        match k {
            Value::Int(n) => Ok(ArrayKey::Int(*n)),
            Value::Str(s) => Ok(ArrayKey::from_php_str(s)),
            _ => match self.dim_key(k, false)? {
                Some(key) => Ok(key),
                None => Err(Thrown::type_error(format!(
                    "Cannot access offset of type {} on array",
                    rhp_builtins::zval_type_name(self, k)
                ))),
            },
        }
    }

    /// `isset($c[$k])` / `empty($c[$k])` on anything but an ArrayAccess
    /// object (ZEND_ISSET_ISEMPTY_DIM_OBJ: zend_find_array_dim_slow,
    /// zend_isset_dim_slow, zend_isempty_dim_slow). The result is
    /// `isset` or, with `empty`, `empty`.
    pub(crate) fn isset_isempty_dim(
        &mut self,
        container: &Value,
        key: &Value,
        empty: bool,
    ) -> Result<bool, Thrown> {
        let key = &deref(key);
        match deref(container) {
            Value::Array(a) => {
                let k = match key {
                    Value::Int(n) => ArrayKey::Int(*n),
                    Value::Str(s) => ArrayKey::from_php_str(s),
                    // slow_index_convert: an error handler that drops the
                    // last reference destroys the array (php's GC_DELREF
                    // check); only this fetch's two copies are left then.
                    Value::Float(_) => {
                        let before = a.ref_count();
                        let k = self.dim_key(key, true)?;
                        let after = a.ref_count();
                        if after < before && after <= 2 {
                            return Ok(empty);
                        }
                        k.unwrap_or(ArrayKey::Int(0))
                    }
                    _ => match self.dim_key(key, true)? {
                        Some(k) => k,
                        None => {
                            return Err(Thrown::type_error(format!(
                                "Cannot access offset of type {} in isset or empty",
                                rhp_builtins::zval_type_name(self, key)
                            )))
                        }
                    },
                };
                let v = a.get(&k).map(deref);
                if empty {
                    match v {
                        Some(v) => Ok(!self.truthy(&v)?),
                        None => Ok(true),
                    }
                } else {
                    Ok(!matches!(v, None | Some(Value::Null)))
                }
            }
            Value::Str(s) => {
                let off = match key {
                    Value::Int(n) => Some(*n),
                    Value::Null => Some(0),
                    Value::Bool(b) => Some(*b as i64),
                    // zval_get_long_ex(is_strict): the float warning, then
                    // the deprecation when the value changed.
                    Value::Float(f) => {
                        let l = self.dval_to_lval(*f)?;
                        if l as f64 != *f {
                            let shown = rhp_values::fmt::float_serialize(*f);
                            self.diag(
                                builtins::E_DEPRECATED,
                                &[
                                    b"Implicit conversion from float ".as_slice(),
                                    &shown,
                                    b" to int loses precision",
                                ]
                                .concat(),
                            )?;
                        }
                        Some(l)
                    }
                    Value::Str(ks) => match conv::numeric_string(ks.as_bytes()) {
                        Some(conv::Num::Int(n))
                            if ks.as_bytes().first().is_some_and(|&c| c <= b'9') =>
                        {
                            Some(n)
                        }
                        _ => None,
                    },
                    _ => None,
                };
                let bytes = s.as_bytes();
                let len = bytes.len() as i64;
                let at = off
                    .map(|o| if o < 0 { o + len } else { o })
                    .filter(|&i| i >= 0 && i < len);
                Ok(match at {
                    Some(i) if empty => bytes[i as usize] == b'0',
                    Some(_) => true,
                    None => empty,
                })
            }
            // zend_std_has_dimension without ArrayAccess.
            Value::Object(h) => {
                if let Some(d) = self.handlers_of(&h).and_then(|t| t.dimension) {
                    return (d.has)(self, &h, key, empty);
                }
                let cls = h.borrow().class;
                Err(Thrown::error(
                    "Error",
                    format!(
                        "Cannot use object of type {} as array",
                        lossless(self.class(cls).name.as_bytes())
                    ),
                ))
            }
            Value::Closure(_) => Err(Thrown::error(
                "Error",
                "Cannot use object of type Closure as array",
            )),
            _ => Ok(empty),
        }
    }

    /// A dimension read `$c[$k]` with php's diagnostics: undefined keys,
    /// string offsets, scalar containers and ArrayAccess dispatch.
    pub(crate) fn dim_read(
        &mut self,
        container: &Value,
        key: &Value,
        mode: DimMode,
    ) -> Result<Value, Thrown> {
        let quiet = mode == DimMode::Is;
        match container {
            Value::Array(a) => {
                let Some(k) = self.dim_key(key, quiet)? else {
                    return Err(Thrown::type_error(format!(
                        "Cannot access offset of type {} on array",
                        rhp_builtins::zval_type_name(self, key)
                    )));
                };
                match a.get(&k) {
                    Some(v) => Ok(deref(v)),
                    None => {
                        if !quiet {
                            let msg = match &k {
                                ArrayKey::Int(n) => format!("Undefined array key {n}"),
                                ArrayKey::Str(s) => {
                                    format!("Undefined array key \"{}\"", lossless(s.as_bytes()))
                                }
                            };
                            self.diag(builtins::E_WARNING, &msg)?;
                        }
                        Ok(Value::Null)
                    }
                }
            }
            Value::Object(h) => {
                // A native read_dimension (WeakMap, ResourceBundle) answers
                // BP_VAR_IS itself.
                if let Some(d) = self.handlers_of(h).and_then(|t| t.dimension) {
                    let ty = if quiet { DimType::Is } else { DimType::R };
                    return Ok((d.read)(self, h, Some(key), ty)?.unwrap_or(Value::Null));
                }
                let cls = h.borrow().class;
                if self.class_implements(cls, b"ArrayAccess") {
                    if let (true, Some(base)) = (quiet, self.spl_array_base(h)) {
                        return self.spl_array_read_is(h, base, key.clone());
                    }
                    // zend_std_read_dimension(BP_VAR_IS): offsetExists first.
                    if quiet && !self.aa_offset_exists(h, key.clone())? {
                        return Ok(Value::Null);
                    }
                    return self.aa_offset_get(h, key.clone());
                }
                // A class with native dimension handlers (PDORow).
                if let Some(d) = self.handlers_of(h).and_then(|t| t.dimension) {
                    let t = if quiet { DimType::Is } else { DimType::R };
                    return Ok((d.read)(self, h, Some(key), t)?.unwrap_or(Value::Null));
                }
                Err(Thrown::error(
                    "Error",
                    format!(
                        "Cannot use object of type {} as array",
                        lossless(self.class(cls).name.as_bytes())
                    ),
                ))
            }
            Value::Closure(_) => Err(Thrown::error(
                "Error",
                "Cannot use object of type Closure as array",
            )),
            Value::Str(s) if mode != DimMode::List => {
                // The error handler released the string while a warning for
                // its offset was raised (first the undefined offset's own):
                // `container` is its last holder. (php's one-byte strings
                // are interned.)
                let released = || s.ref_count() == 1 && s.len() > 1;
                if matches!(key, Value::Null) && released() {
                    return Ok(Value::Null);
                }
                let bytes = s.as_bytes();
                let offset = match key {
                    Value::Int(n) => *n,
                    Value::Str(ks) => {
                        let kb = ks.as_bytes();
                        match conv::scan_number(kb) {
                            Some((conv::Num::Int(n), end)) => {
                                let trailing =
                                    !kb[end..].iter().all(|b| b" \t\n\r\x0b\x0c".contains(b));
                                if trailing {
                                    self.diag(
                                        builtins::E_WARNING,
                                        &[b"Illegal string offset \"".as_slice(), kb, b"\""]
                                            .concat(),
                                    )?;
                                    if released() {
                                        return Ok(Value::Null);
                                    }
                                }
                                n
                            }
                            _ => {
                                if quiet {
                                    return Ok(Value::Null);
                                }
                                return Err(Thrown::type_error(
                                    "Cannot access offset of type string on string",
                                ));
                            }
                        }
                    }
                    Value::Float(_) | Value::Null | Value::Bool(_) => {
                        if !quiet {
                            self.diag(builtins::E_WARNING, "String offset cast occurred")?;
                            if released() {
                                return Ok(Value::Null);
                            }
                        }
                        conv::to_int(key)
                    }
                    _ => {
                        return Err(Thrown::type_error(format!(
                            "Cannot access offset of type {} on string",
                            rhp_builtins::zval_type_name(self, key)
                        )));
                    }
                };
                let len = bytes.len() as i64;
                let i = if offset < 0 { len + offset } else { offset };
                if i >= 0 && i < len {
                    Ok(Value::str(vec![bytes[i as usize]]))
                } else if quiet {
                    Ok(Value::Null)
                } else {
                    self.diag(
                        builtins::E_WARNING,
                        &format!("Uninitialized string offset {offset}"),
                    )?;
                    Ok(Value::str(""))
                }
            }
            Value::Null => Ok(Value::Null).and_then(|v| {
                if mode == DimMode::Read {
                    self.diag(builtins::E_WARNING, "Trying to access array offset on null")?;
                }
                Ok(v)
            }),
            other => {
                if !quiet {
                    // zend_zval_type_name for list(), else zend_zval_value_name
                    let msg = if mode == DimMode::List {
                        format!(
                            "Cannot use {} as array",
                            rhp_builtins::zval_type_name(self, other)
                        )
                    } else {
                        format!(
                            "Trying to access array offset on {}",
                            rhp_builtins::zval_value_name(self, other)
                        )
                    };
                    self.diag(builtins::E_WARNING, &msg)?;
                }
                Ok(Value::Null)
            }
        }
    }

    /// Whether the open lvalue cursor is one property step (`$o->p`), the
    /// shape the cursor fast paths below take.
    #[inline(always)]
    pub(crate) fn cursor_one_prop(&self) -> bool {
        matches!(&self.cursor_steps[..], [CursorStep::Prop(_)])
    }

    /// `FetchLvalRw`: the open cursor's value for a compound assignment;
    /// the cursor stays open for its `AssignLval`.
    #[inline(never)]
    pub(crate) fn fetch_lval_rw(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
    ) -> Result<(), Thrown> {
        let pc = self.stack[top].pc();
        if let Some(&Instr::Concat { dst: res, a, b }) = proto.code.get(pc) {
            if a == dst && b != res && self.append_to_lval(top, res, b) {
                self.stack[top].set_pc(pc + 2);
                return Ok(());
            }
        }
        let direct = if self.cursor_one_prop() {
            self.with_cursor_prop_slot(top, |slot, _| Some(slot.clone()))
        } else if self.cursor_steps.is_empty() {
            self.with_cursor_cell(|slot| Some(slot.clone()))
        } else {
            self.with_cursor_array(top, |a, steps| elem_at(a, steps).cloned())
        };
        match direct {
            Some(v) => {
                self.reg_set(top, dst, v);
                Ok(())
            }
            None => self.fetch_lval_rw_slow(top, proto, dst),
        }
    }

    /// `lval .= $b` on a string only the open cursor's place holds: extend
    /// it there, as php does (a copy each time makes a loop of appends
    /// quadratic). Leaves the result in `res`, with the work of the
    /// `Concat` and the `AssignLval` done. False, changing nothing, when
    /// anything else has a say.
    #[inline(never)]
    fn append_to_lval(&mut self, top: usize, res: Reg, b: Reg) -> bool {
        let mut digits = [0; 20];
        let Some(tail) =
            crate::memory::concat_operand(&self.stack[top].regs[b as usize], &mut digits)
        else {
            return false;
        };
        // (It may hold the last append's result: the same string.)
        self.reg_set(top, res, Value::Null);
        let tail = Some(tail.bytes());
        let done = if self.cursor_one_prop() {
            self.with_cursor_prop_slot(top, |slot, _| crate::memory::append_unique(slot, tail))
        } else if self.cursor_steps.is_empty() {
            self.with_cursor_cell(|slot| crate::memory::append_unique(slot, tail))
        } else {
            self.with_cursor_array(top, |a, steps| append_elem(a, steps, tail))
        };
        let done = match done {
            None => self.append_at_cursor(top, &mut None, tail),
            done => done,
        };
        let Some(s) = done else {
            return false;
        };
        self.cursor_steps.clear();
        self.cursor_release();
        self.reg_set(top, res, Value::Str(s));
        true
    }

    #[inline(never)]
    fn fetch_lval_rw_slow(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
    ) -> Result<(), Thrown> {
        if self.cursor_static.is_some() {
            let steps = std::mem::take(&mut self.cursor_steps);
            let r = self.cursor_static_check(top, &steps, StaticOp::Rw, Value::Null);
            self.cursor_steps = steps;
            r?;
        }
        // ZEND_ASSIGN_OBJ_OP, and ZEND_ASSIGN_DIM_OP on an object, read the
        // operand before the property or element.
        let next = self.stack[top].proto.code.get(self.stack[top].pc());
        if let Some((res, _, b)) = next.and_then(crate::dispatch::bin_regs) {
            if self.stack[top].regs[b as usize].is_undef() {
                if let Some(CursorStep::Prop(p)) = self.cursor_steps.last().cloned() {
                    // (What refuses a step before it comes first.)
                    if self.cursor_steps.len() > 1 {
                        self.cursor_steps.pop();
                        let next = SettleNext::Prop(p.clone());
                        self.settle_before(top, PathOp::Rw { incdec: false }, next)?;
                        self.cursor_steps.push(CursorStep::Prop(p));
                    }
                } else {
                    self.cursor_settle_offsets(top)?;
                }
                let steps = self.cursor_steps.clone();
                let object = match steps.split_last() {
                    Some((CursorStep::Prop(_), _)) => true,
                    Some((_, path)) => matches!(
                        deref(&self.cursor_read_steps(top, path)),
                        Value::Object(_) | Value::Closure(_)
                    ),
                    None => false,
                };
                if object {
                    return self.compound_undef_operand(top, dst, res, b);
                }
            }
        }
        let v = match self.cursor_read(top) {
            Ok(v) => v,
            Err(e) if std::mem::take(&mut self.rw_leaf_threw) => {
                return Err(self.compound_after_fetch(top, dst, e));
            }
            Err(e) => return Err(e),
        };
        if self.rw_aborted {
            self.rw_abort_compound(top, proto);
        } else {
            self.reg_set(top, dst, v);
        }
        Ok(())
    }

    /// The array the open cursor's element steps start at, when they are
    /// below a variable, a plain property or a static property (or by-name
    /// variable) and no diagnostic of a key waits: `f` gets it in place and
    /// the steps. `None`: take the cursor path.
    #[inline(always)]
    fn with_cursor_array<R>(
        &mut self,
        top: usize,
        f: impl FnOnce(&mut PhpArray, &[CursorStep]) -> Option<R>,
    ) -> Option<R> {
        if self.cursor_null_key || self.deferred_undef_key.is_some() {
            return None;
        }
        match (&self.cursor_root, &self.cursor_steps[..]) {
            (CursorRoot::Cv(cv), [CursorStep::Prop(name), rest @ ..]) => {
                self.with_cached_array(top, *cv, name, |a| f(a, rest))
            }
            (CursorRoot::Cv(cv), steps) => match &mut self.stack[top].regs[*cv as usize] {
                Value::Array(a) => f(a, steps),
                Value::Ref(rc) if !self.typed_refs.has(rc) => {
                    match rc.try_borrow_mut().as_deref_mut() {
                        Ok(Value::Array(a)) => f(a, steps),
                        _ => None,
                    }
                }
                _ => None,
            },
            (CursorRoot::Cell(_), steps) => self.with_cursor_cell(|slot| match slot {
                Value::Array(a) => f(a, steps),
                _ => None,
            }),
        }
    }

    /// False when the open cursor is rooted at a static property with a set
    /// visibility.
    #[inline(always)]
    pub(crate) fn static_root_plain(&self) -> Option<bool> {
        let Some(st) = &self.cursor_static else {
            return Some(true);
        };
        let (_, sp) = self.class(st.cls).static_props.get_index(st.at as usize)?;
        let there = matches!(&self.cursor_root, CursorRoot::Cell(rc) if Rc::as_ptr(rc) == st.cell);
        Some(sp.set_visibility.is_none() && there)
    }

    /// The set value in the cell the open cursor is rooted at, unless it is
    /// a reference, or a static property with a set visibility.
    #[inline(always)]
    fn with_cursor_cell<R>(&self, f: impl FnOnce(&mut Value) -> Option<R>) -> Option<R> {
        let CursorRoot::Cell(rc) = &self.cursor_root else {
            return None;
        };
        if self.typed_refs.has(rc) {
            return None;
        }
        if !self.static_root_plain()? {
            return None;
        }
        match &mut *rc.try_borrow_mut().ok()? {
            Value::Undef | Value::Ref(_) => None,
            slot => f(slot),
        }
    }

    /// The `AssignLval` shapes with a direct path. False: take the cursor
    /// path.
    #[inline(always)]
    pub(crate) fn assign_lval_fast(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        src: Reg,
        dst: Reg,
    ) -> bool {
        if self.cursor_one_prop() {
            self.assign_lval_prop(top, proto, src, dst)
        } else {
            self.assign_lval_path(top, proto, src, dst)
        }
    }

    /// The value register `src` holds; `None` for an undefined variable,
    /// whose warning the cursor path times.
    #[inline(always)]
    fn assigned_value(&self, top: usize, src: Reg) -> Option<Value> {
        match &self.stack[top].regs[src as usize] {
            Value::Undef => None,
            Value::Ref(rc) => match &*rc.borrow() {
                Value::Undef => None,
                v => Some(v.clone()),
            },
            v => Some(v.clone()),
        }
    }

    /// `$o->p = v` (`AssignLval`) on a plain declared property, the write
    /// of a compound assignment included.
    #[inline(never)]
    fn assign_lval_prop(&mut self, top: usize, proto: &FunctionProto, src: Reg, dst: Reg) -> bool {
        let (CursorRoot::Cv(cv), [CursorStep::Prop(name)]) =
            (&self.cursor_root, &self.cursor_steps[..])
        else {
            return false;
        };
        if self.deferred_undef_key.is_some() {
            return false;
        }
        let Some(mut v) = self.assigned_value(top, src) else {
            return false;
        };
        let res = (dst != src).then(|| v.clone());
        if self.prop_swap_cached(top, *cv, name, &mut v).is_none() {
            return false;
        }
        self.assign_lval_done(top, proto, dst, res, v);
        true
    }

    /// `$a[$k] = v`, `$a[] = v`, `$a[$k][$l] = v`, the same below a plain
    /// property (`$o->p[$k] = v`) or static property, and `C::$p = v`, when
    /// every container is an array already: ZEND_ASSIGN_DIM's straight
    /// line. Whatever has a diagnostic, a conversion, a reference or an
    /// object on its way is left to the cursor path, with nothing written.
    #[inline(never)]
    fn assign_lval_path(&mut self, top: usize, proto: &FunctionProto, src: Reg, dst: Reg) -> bool {
        let Some(mut val) = self.assigned_value(top, src) else {
            return false;
        };
        let res = (dst != src).then(|| val.clone());
        let done = if self.cursor_steps.is_empty() {
            self.assign_cell(&mut val)
        } else {
            self.with_cursor_array(top, |a, steps| assign_elem(a, steps, &mut val))
        };
        if done.is_none() {
            return false;
        }
        self.assign_lval_done(top, proto, dst, res, val);
        true
    }

    /// `C::$p = v` (or a by-name variable's cell).
    #[inline(always)]
    fn assign_cell(&self, val: &mut Value) -> Option<()> {
        if let Some(st) = &self.cursor_static {
            let (_, sp) = self.class(st.cls).static_props.get_index(st.at as usize)?;
            if let Some(ty) = &sp.ty {
                if !self.exact_type(ty, val, sp.declaring_class) {
                    return None;
                }
            }
        }
        self.with_cursor_cell(|slot| {
            std::mem::swap(slot, val);
            Some(())
        })
    }

    /// The end of an `AssignLval` that replaced `old` directly: release it,
    /// close the cursor, set the result (`None`: the source is the result)
    /// and free a compound assignment's operands.
    #[inline(always)]
    fn assign_lval_done(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
        res: Option<Value>,
        old: Value,
    ) {
        self.note_drop(&old);
        rhp_values::gc::possible_root(&old);
        drop(old);
        // (One or two steps: cheaper than clear()'s call.)
        while self.cursor_steps.pop().is_some() {}
        self.cursor_release();
        if let Some(v) = res {
            self.reg_set(top, dst, v);
        }
        if let Some((a, b)) = self.compound_free.take() {
            self.free_tmp(top, proto.num_cvs, a);
            self.free_tmp(top, proto.num_cvs, b);
        }
    }

    /// `IncDecLval`: `++` / `--` of the open cursor's target.
    #[inline(never)]
    pub(crate) fn inc_dec_lval(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
        pre: bool,
        delta: i8,
    ) -> Result<(), Thrown> {
        // (An int stays an int: whatever type allowed it allows the new one.)
        let d = delta as i64;
        let old = if self.cursor_one_prop() {
            self.with_cursor_prop_slot(top, |slot, _| inc_int(slot, d))
        } else if self.cursor_steps.is_empty() {
            self.with_cursor_cell(|slot| inc_int(slot, d))
        } else {
            self.with_cursor_array(top, |a, steps| inc_elem(a, steps, d))
        };
        match old {
            Some(old) => {
                self.cursor_steps.clear();
                self.cursor_release();
                self.reg_set(top, dst, Value::Int(if pre { old + d } else { old }));
                Ok(())
            }
            None => self.inc_dec_lval_slow(top, proto, dst, pre, delta),
        }
    }

    #[inline(never)]
    fn inc_dec_lval_slow(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
        pre: bool,
        delta: i8,
    ) -> Result<(), Thrown> {
        self.cursor_settle_offsets(top)?;
        let mut steps = std::mem::take(&mut self.cursor_steps);
        if self.cursor_static.is_some() {
            if let Err(e) = self.cursor_static_check(top, &steps, StaticOp::Rw, Value::Null) {
                self.cursor_release();
                return Err(e);
            }
        }
        // `$obj[$k]++` on an ArrayAccess object: php fetches the
        // element for RW (offsetGet) and increments that; there
        // is no offsetSet.
        if let MagicSplit::Offset(i, h) = self.cursor_magic_split(top, &steps) {
            if i + 1 == steps.len() {
                let key = aa_key(&steps[i]).unwrap_or(Value::Null);
                let cell = self.aa_fetch_w(&h, &steps[i], key, DimFetch::Rw)?;
                if self.typed_refs.has(&cell) {
                    let strict = proto.strict_types;
                    let r = self.incdec_typed_ref(&cell, delta as i64, strict);
                    self.cursor_release();
                    let (old, new) = r?;
                    self.reg_set(top, dst, if pre { new } else { old });
                    return Ok(());
                }
                let old = deref(&cell.borrow());
                let new = match self.inc_dec_vm(&old, delta as i64) {
                    Ok(n) => n,
                    Err(e) => {
                        self.cursor_release();
                        return Err(e);
                    }
                };
                *cell.borrow_mut() = new.clone();
                self.cursor_release();
                self.reg_set(top, dst, if pre { new } else { old });
                return Ok(());
            }
        }
        let old = match self.cursor_read_open(top, &mut steps, true, false) {
            Ok(v) => v,
            Err(e) if std::mem::take(&mut self.rw_leaf_threw) => {
                let e = self.go_on(e, |vm| {
                    let new = vm.inc_dec_vm(&Value::Null, delta as i64)?;
                    vm.cursor_write(top, &steps, new)
                });
                self.cursor_release();
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        if self.rw_aborted {
            self.rw_aborted = false;
            self.cursor_release();
            self.reg_set(top, dst, Value::Null);
            return Ok(());
        }
        // zend_incdec_typed_ref: a typed reference in the slot
        // (an int that stays one needs no check).
        if !matches!(old, Value::Int(_)) || {
            let d = delta as i64;
            matches!(old, Value::Int(n) if n.checked_add(d).is_none())
        } {
            if let Some(rc) = self.cursor_leaf_ref(top, &steps) {
                let r = self.incdec_typed_ref(&rc, delta as i64, proto.strict_types);
                self.cursor_release();
                let (old, new) = r?;
                self.reg_set(top, dst, if pre { new } else { old });
                return Ok(());
            }
        }
        // (Numbers have no diagnostic.)
        let held = match old {
            Value::Int(_) | Value::Float(_) => None,
            _ => self.hold_target(top, &steps),
        };
        let new = self.inc_dec_vm(&old, delta as i64);
        if let Some(t) = held {
            self.follow_target(top, &mut steps, t);
        }
        let new = match new {
            Ok(n) => n,
            // php writes the property even so: a readonly one
            // throws over the operator's TypeError.
            Err(e) => {
                // zend_{pre,post}_incdec_overloaded_property: the
                // unchanged copy goes to write_property (no __set
                // runs with the exception pending).
                if let MagicSplit::Leaf(h, _) = self.cursor_magic_split(top, &steps) {
                    let cls = h.borrow().class;
                    if self.lookup_method(cls, b"__set").is_none() {
                        return Err(self.go_on(e, |vm| vm.cursor_write(top, &steps, old)));
                    }
                    return Err(e);
                }
                return Err(match self.cursor_readonly_leaf_err(top, &steps) {
                    Some(ro) => {
                        use rhp_builtins::Host;
                        self.chain_thrown(ro, e)
                    }
                    None => e,
                });
            }
        };
        if matches!((&old, &new), (Value::Int(_), Value::Float(_))) {
            self.incdec_typed_overflow(top, &steps, delta)?;
        }
        self.typed_write_result = None;
        self.incdec_write = true;
        let r = self.cursor_write(top, &steps, new.clone());
        self.incdec_write = false;
        r?;
        let new = self.typed_write_result.take().unwrap_or(new);
        self.cursor_release();
        self.reg_set(top, dst, if pre { new } else { old });
        Ok(())
    }
}

fn is_lval_step(i: &Instr) -> bool {
    matches!(
        i,
        Instr::LvalKey { .. }
            | Instr::LvalAppend
            | Instr::LvalProp { .. }
            | Instr::LvalPropDyn { .. }
    )
}

/// Add `d` to a plain int in `slot`, unless that overflows; the old value.
#[inline(always)]
fn inc_int(slot: &mut Value, d: i64) -> Option<i64> {
    let Value::Int(n) = slot else { return None };
    let old = *n;
    *n = old.checked_add(d)?;
    Some(old)
}

/// [`Vm::hold_target`] below `slot`.
fn hold_path(
    slot: &mut Value,
    steps: &[CursorStep],
    classes: &[classes::ClassEntry],
    scope: Option<ClassId>,
) -> Option<HeldTarget> {
    let (step, rest) = steps.split_first()?;
    match (slot, step) {
        (Value::Ref(rc), _) => hold_path(&mut *rc.try_borrow_mut().ok()?, steps, classes, scope),
        (Value::Array(a), CursorStep::Append) if rest.is_empty() => {
            Some(HeldTarget::Table(a.data_ptr(), None))
        }
        (Value::Array(a), CursorStep::Key(k)) => {
            let key = ArrayKey::from_value(k)?;
            if a.ref_count() != 1 && a.has_iters() {
                return None;
            }
            if !rest.is_empty() {
                return hold_path(a.get_mut(&key)?, rest, classes, scope);
            }
            let elem = match a.get_mut(&key) {
                Some(Value::Ref(rc)) => Some(Rc::downgrade(rc)),
                _ => None,
            };
            Some(HeldTarget::Table(a.data_ptr(), elem))
        }
        (Value::Object(h), CursorStep::Prop(_)) if rest.is_empty() => {
            Some(HeldTarget::Object(Rc::downgrade(h)))
        }
        (Value::Object(h), CursorStep::Prop(name)) => {
            let cls = h.borrow().class;
            let key = match classes::resolve_prop(classes, cls, scope, name) {
                PropRes::Slot(k) => k,
                PropRes::Dynamic => name.clone(),
                PropRes::Denied(_) => return None,
            };
            let mut o = h.try_borrow_mut().ok()?;
            hold_path(o.props_mut().get_mut(&key)?, rest, classes, scope)
        }
        _ => None,
    }
}

/// The element at `steps` (int or string keys) below `arr`; `None` when
/// something on the way is missing, no array or a reference.
#[inline(always)]
fn elem_at<'a>(arr: &'a PhpArray, steps: &[CursorStep]) -> Option<&'a Value> {
    let (last, path) = steps.split_last()?;
    let mut arr = arr;
    for step in path {
        arr = match arr.get(&plain_key(step)?) {
            Some(Value::Array(a)) => a,
            _ => return None,
        };
    }
    match arr.get(&plain_key(last)?)? {
        Value::Ref(_) => None,
        v => Some(v),
    }
}

/// [`inc_int`] on the element at `steps` below `arr`, separating each array
/// on the way.
#[inline(always)]
fn inc_elem(arr: &mut PhpArray, steps: &[CursorStep], d: i64) -> Option<i64> {
    let wanted = |v: &Value| matches!(v, Value::Int(n) if n.checked_add(d).is_some());
    inc_int(elem_mut(arr, steps, wanted)?, d)
}

/// [`crate::memory::append_unique`] on the element at `steps` below `arr`.
#[inline(always)]
fn append_elem(
    arr: &mut PhpArray,
    steps: &[CursorStep],
    tail: Option<&[u8]>,
) -> Option<rhp_values::PhpStr> {
    let slot = elem_mut(arr, steps, |v| matches!(v, Value::Str(_)))?;
    crate::memory::append_unique(slot, tail)
}

/// The element at `steps` below `arr`, separating each array on the way.
#[inline(always)]
fn elem_mut<'a>(
    arr: &'a mut PhpArray,
    steps: &[CursorStep],
    wanted: impl Fn(&Value) -> bool,
) -> Option<&'a mut Value> {
    // (A shared array is copied only for a write that goes through.)
    if (arr.ref_count() != 1 || steps.len() > 1) && !wanted(elem_at(arr, steps)?) {
        return None;
    }
    let (last, path) = steps.split_last()?;
    let mut arr = arr;
    for step in path {
        if arr.has_iters() {
            return None;
        }
        arr = match arr.get_mut(&plain_key(step)?) {
            Some(Value::Array(a)) => a,
            _ => return None,
        };
    }
    if arr.has_iters() {
        return None;
    }
    arr.get_mut(&plain_key(last)?)
}

fn read_path(slot: &Value, steps: &[CursorStep], cx: &PropCtx) -> Value {
    if let Value::Ref(r) = slot {
        return read_path(&r.borrow(), steps, cx);
    }
    let Some((head, rest)) = steps.split_first() else {
        return slot.clone();
    };
    match (slot, head) {
        (Value::Array(a), CursorStep::Key(k)) => match ArrayKey::from_value(k) {
            Some(key) => a
                .get(&key)
                .map(|c| read_path(c, rest, cx))
                .unwrap_or(Value::Null),
            None => Value::Null,
        },
        (Value::Object(h), CursorStep::Prop(name)) => {
            let od = h.borrow();
            match cx.key(od.class, name) {
                Ok(k) => od
                    .props()
                    .get(&k)
                    .map(|c| read_path(c, rest, cx))
                    .unwrap_or(Value::Null),
                Err(_) => Value::Null,
            }
        }
        _ => Value::Null,
    }
}

/// Make `slot` an array (autovivifying null, and false with a deprecation),
/// or error on any other scalar (strings are handled by the caller).
fn autovivify(slot: &mut Value, cx: &PropCtx) -> Result<(), Thrown> {
    match slot {
        Value::Array(_) => Ok(()),
        Value::Null => {
            *slot = Value::Array(PhpArray::new());
            Ok(())
        }
        Value::Bool(false) => {
            path_diag(builtins::E_DEPRECATED, FALSE_TO_ARRAY);
            *slot = Value::Array(PhpArray::new());
            Ok(())
        }
        Value::Object(h) => Err(Thrown::error(
            "Error",
            format!(
                "Cannot use object of type {} as array",
                h.try_borrow()
                    .map(|b| lossless(cx.classes[b.class as usize].name.as_bytes()).into_owned())
                    .unwrap_or_default()
            ),
        )),
        Value::Closure(_) => Err(Thrown::error(
            "Error",
            "Cannot use object of type Closure as array",
        )),
        _ => Err(Thrown::error(
            "Error",
            "Cannot use a scalar value as an array",
        )),
    }
}

const FALSE_TO_ARRAY: &str = "Automatic conversion of false to array is deprecated";

const NULL_OFFSET_DEPRECATION: &str =
    "Using null as an array offset is deprecated, use an empty string instead";

fn path_diag(level: i64, msg: impl Into<Vec<u8>>) {
    PATH_DIAGS.with(|d| d.borrow_mut().push((level, msg.into())));
}

/// Queue the diagnostics php's slow_index_convert raises for array key
/// `k` (null, a float that isn't a whole int, a resource); `null_dep`:
/// whether null is deprecated here (not for a final unset).
fn key_diags(k: &Value, null_dep: bool) {
    for (level, msg) in key_diag_msgs(k, null_dep) {
        path_diag(level, msg);
    }
}

fn key_diag_msgs(k: &Value, null_dep: bool) -> Vec<(i64, String)> {
    match k {
        Value::Null if null_dep => vec![(builtins::E_DEPRECATED, NULL_OFFSET_DEPRECATION.into())],
        Value::Float(f) => builtins::zend::operators::dval_to_lval_safe_msgs(*f)
            .into_iter()
            .map(|(level, msg)| (level, lossless(&msg).into_owned()))
            .collect(),
        Value::Resource(r) => vec![(
            builtins::E_WARNING,
            format!(
                "Resource ID#{} used as offset, casting to integer ({})",
                r.id, r.id
            ),
        )],
        _ => Vec::new(),
    }
}

/// A key php casts to an int, with a diagnostic when that changes it.
fn is_cast_key(step: &CursorStep) -> bool {
    matches!(step, CursorStep::Key(Value::Float(_) | Value::Resource(_)))
}

/// The int a float or resource is as an array key.
fn cast_key(k: &Value) -> Option<Value> {
    match k {
        Value::Float(_) | Value::Resource(_) => match ArrayKey::from_value(k)? {
            ArrayKey::Int(n) => Some(Value::Int(n)),
            ArrayKey::Str(_) => None,
        },
        _ => None,
    }
}

/// The array key for a write / fetch-for-write with `k`: php's key
/// diagnostics, the TypeError for an unusable key.
fn write_key_of(k: &Value, cx: &PropCtx) -> Result<ArrayKey, Thrown> {
    match k {
        Value::Int(n) => return Ok(ArrayKey::Int(*n)),
        Value::Str(s) => return Ok(ArrayKey::from_php_str(s)),
        _ => {}
    }
    let k = deref(k);
    let key = ArrayKey::from_value(&k).ok_or_else(|| illegal_offset_on_array(&k, cx))?;
    key_diags(&k, true);
    Ok(key)
}

/// php's zend_check_string_offset: the integer offset for a write / unset
/// of string offset `k` ("Illegal string offset" / "String offset cast
/// occurred" warnings; a non-integer key is a TypeError, or for unset php's
/// "Cannot unset string offsets").
fn string_offset(k: &Value, unset: bool, cx: &PropCtx) -> Result<i64, Thrown> {
    let illegal = |ty: String| {
        if unset {
            Thrown::error("Error", "Cannot unset string offsets")
        } else {
            Thrown::type_error(format!("Cannot access offset of type {ty} on string"))
        }
    };
    match deref(k) {
        Value::Int(n) => Ok(n),
        Value::Str(ks) => {
            let kb = ks.as_bytes();
            match conv::scan_number(kb) {
                Some((conv::Num::Int(n), end)) => {
                    let trailing = !kb[end..].iter().all(|b| b" \t\n\r\x0b\x0c".contains(b));
                    if trailing && !unset {
                        path_diag(
                            builtins::E_WARNING,
                            [b"Illegal string offset \"".as_slice(), kb, b"\""].concat(),
                        );
                    }
                    Ok(n)
                }
                _ => Err(illegal("string".into())),
            }
        }
        v @ (Value::Float(_) | Value::Null | Value::Bool(_)) => {
            path_diag(rhp_builtins::E_WARNING, "String offset cast occurred");
            Ok(conv::to_int(&v))
        }
        other => Err(illegal(cx.type_name(&other))),
    }
}

/// php's zend_wrong_string_offset_error for a fetch below a string offset
/// (`$str[0][…]`, `$str[0]->p`) or a reference to one.
fn string_offset_misuse(rest: &[CursorStep], make_ref: bool) -> Thrown {
    let msg = match rest.first() {
        None if make_ref => "Cannot create references to/from string offsets",
        Some(CursorStep::Prop(_)) => "Cannot use string offset as an object",
        _ => "Cannot use string offset as an array",
    };
    Thrown::error("Error", msg)
}

/// `$str[$k] = $value` (zend_assign_to_string_offset): replace one byte,
/// padding with spaces past the end.
fn assign_string_offset(
    slot: &mut Value,
    k: &Value,
    value: &Value,
    cx: &PropCtx,
) -> Result<(), Thrown> {
    let offset = string_offset(k, false, cx)?;
    let Value::Str(s) = slot else {
        unreachable!("caller checked for a string")
    };
    let len = s.as_bytes().len() as i64;
    if offset < -len {
        path_diag(
            rhp_builtins::E_WARNING,
            format!("Illegal string offset {offset}"),
        );
        set_string_offset_result(Value::Null);
        return Ok(());
    }
    let at = if offset < 0 { offset + len } else { offset } as usize;
    let bytes = match deref(value) {
        Value::Array(_) => {
            path_diag(rhp_builtins::E_WARNING, "Array to string conversion");
            b"Array".to_vec()
        }
        Value::Object(_) | Value::Closure(_) => {
            STRING_OFFSET_OBJECT.with(|f| f.set(true));
            return Ok(());
        }
        v => conv::to_string_bytes(&v),
    };
    let Some(&c) = bytes.first() else {
        return Err(Thrown::error(
            "Error",
            "Cannot assign an empty string to a string offset",
        ));
    };
    if bytes.len() != 1 {
        path_diag(
            builtins::E_WARNING,
            "Only the first byte will be assigned to the string offset",
        );
    }
    if PATH_DIAGS.with(|d| d.borrow().len()) > STRING_OFFSET_SHOWN.get() {
        STRING_OFFSET_WAITS.with(|w| *w.borrow_mut() = Some(value.clone()));
        return Ok(());
    }
    set_string_offset_result(Value::str(vec![c]));
    if at >= s.len() {
        // zend_string_extend to the new length (a realloc when unshared):
        // past php's hard limit the VM exits instead.
        let old = match s.get_mut() {
            Some(b) => rhp_values::mem::zstr_size(b.len()),
            None => 0,
        };
        if !rhp_values::mem::realloc_check(old, rhp_values::mem::zstr_size(at + 1)) {
            return Ok(());
        }
        let mut out = s.make_mut();
        out.resize(at, b' ');
        out.push(c);
    } else {
        s.make_mut()[at] = c;
    }
    Ok(())
}

thread_local! {
    /// Leaf writes [`assign_path`] could not make while the target cell was
    /// borrowed by the path itself.
    static DEFERRED_WRITE: RefCell<Vec<(Rc<RefCell<Value>>, Value)>> =
        const { RefCell::new(Vec::new()) };
}

/// Store the writes [`assign_path`] deferred.
#[inline]
fn flush_deferred_writes() {
    if DEFERRED_WRITE.with(|d| d.borrow().is_empty()) {
        return;
    }
    let pending = DEFERRED_WRITE.with(|d| std::mem::take(&mut *d.borrow_mut()));
    for (rc, v) in pending {
        replaced(std::mem::replace(&mut *rc.borrow_mut(), v));
    }
}

thread_local! {
    /// Values a cursor write replaced, released once the path's borrows
    /// are (each may become a possible root of a cycle).
    static REPLACED: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
}

/// Release `old` (overwritten by a path write) after the write.
fn replaced(old: Value) {
    if let Value::Object(_) | Value::Array(_) | Value::Ref(_) | Value::Closure(_) = old {
        REPLACED.with(|r| r.borrow_mut().push(old));
    }
}

impl Vm {
    /// The end of a path write or unset: store what it deferred, and
    /// release the values [`replaced`] kept.
    #[inline]
    fn note_replaced(&mut self) {
        flush_deferred_writes();
        if self.filtered_streams > 0 {
            self.dtor_check = true; // (a resource is not kept)
        }
        if REPLACED.with(|r| r.borrow().is_empty()) {
            return;
        }
        let old = REPLACED.with(|r| std::mem::take(&mut *r.borrow_mut()));
        if let [v] = &old[..] {
            self.note_drop(v);
        } else if self.release_pending() {
            self.note_drops(old.iter());
        }
        for v in &old {
            rhp_values::gc::possible_root(v);
        }
    }
}

/// The key an int or string step writes at; `None` for one with a
/// diagnostic or a conversion.
#[inline(always)]
pub(crate) fn plain_key(step: &CursorStep) -> Option<ArrayKey> {
    match step {
        CursorStep::Key(Value::Int(n)) => Some(ArrayKey::Int(*n)),
        CursorStep::Key(Value::Str(s)) => Some(ArrayKey::from_php_str(s)),
        _ => None,
    }
}

/// Write `val` at `steps` (one or more keys, the last maybe `[]`) below
/// `arr`: separate each array, find or add the element, and swap the old
/// value into `val`. `None`, with `val` left and no element touched, when an
/// inner container is not an array already, the element is a reference,
/// a foreach by reference walks an array on the way, or there is no next
/// element.
#[inline(always)]
fn assign_elem(arr: &mut PhpArray, steps: &[CursorStep], val: &mut Value) -> Option<()> {
    let (last, path) = steps.split_last()?;
    let mut arr = arr;
    for step in path {
        let key = plain_key(step)?;
        // (A shared array is copied only for a write that goes through.)
        if arr.has_iters()
            || (arr.ref_count() != 1 && !matches!(arr.get(&key), Some(Value::Array(_))))
        {
            return None;
        }
        arr = match arr.get_mut(&key) {
            Some(Value::Array(a)) => a,
            _ => return None,
        };
    }
    if arr.has_iters() {
        return None;
    }
    let slot = match last {
        CursorStep::Append => arr.append_mut()?,
        step => arr.get_or_insert_mut(plain_key(step)?),
    };
    if let Value::Ref(_) = slot {
        return None;
    }
    std::mem::swap(slot, val);
    Some(())
}

/// How far one part of a walk along a cursor path came. A part ends at the
/// first object or reference below where it began: the containers it went
/// through are let go of before the walk goes on in that, as it may be one
/// of them again (`$child->parent->list[] = 1` with `$parent->child`).
enum Walked<T> {
    Done(T),
    /// The object or reference, and how many steps are left.
    On(Value, usize),
}

/// Whether the walk of a path ends its part at `slot`.
#[inline(always)]
fn part_ends(slot: &Value, steps: &[CursorStep], below: bool) -> bool {
    below && !steps.is_empty() && matches!(slot, Value::Object(_) | Value::Ref(_))
}

/// Go on with a walk whose first part returned `r`, `part` by `part`.
#[inline]
fn walk_on<T>(
    mut r: Result<Walked<T>, Thrown>,
    steps: &[CursorStep],
    mut part: impl FnMut(&mut Value, &[CursorStep]) -> Result<Walked<T>, Thrown>,
) -> Result<T, Thrown> {
    loop {
        match r? {
            Walked::Done(v) => return Ok(v),
            Walked::On(mut at, left) => r = part(&mut at, &steps[steps.len() - left..]),
        }
    }
}

/// Write `value` at a cursor path, autovivifying + COW-bubbling along the way.
fn assign_path(
    slot: &mut Value,
    steps: &[CursorStep],
    mut value: Value,
    cx: &PropCtx,
) -> Result<Option<Box<TypedStop>>, Thrown> {
    let r = assign_part(slot, steps, &mut value, cx, false);
    walk_on(r, steps, |at, steps| {
        assign_part(at, steps, &mut value, cx, false)
    })
}

/// [`assign_path`] below the variable in `rc`.
fn assign_cell(
    rc: &RefCell<Value>,
    steps: &[CursorStep],
    mut value: Value,
    cx: &PropCtx,
) -> Result<Option<Box<TypedStop>>, Thrown> {
    let r = assign_part(&mut rc.borrow_mut(), steps, &mut value, cx, false);
    walk_on(r, steps, |at, steps| {
        assign_part(at, steps, &mut value, cx, false)
    })
}

/// A part of [`assign_path`]; `value` is taken when it is stored. `below`:
/// `slot` is in a container the part went through.
fn assign_part(
    slot: &mut Value,
    steps: &[CursorStep],
    value: &mut Value,
    cx: &PropCtx,
    below: bool,
) -> Result<Walked<Option<Box<TypedStop>>>, Thrown> {
    if part_ends(slot, steps, below) {
        return Ok(Walked::On(slot.clone(), steps.len()));
    }
    let stop = |s: TypedStop| Ok(Walked::Done(Some(Box::new(s))));
    let taken = |v: &mut Value| std::mem::replace(v, Value::Null);
    // An undefined variable at the root is created by the write (not by a
    // property write, which fails on it).
    if let Value::Undef = slot {
        if !matches!(steps.first(), Some(CursorStep::Prop(_))) {
            *slot = Value::Null;
        }
    }
    // `lval = &$x` (a `Ref` value at the leaf) rebinds the slot itself: it
    // does not write through a reference the slot already held.
    if steps.is_empty() && matches!(value, Value::Ref(_)) {
        replaced(std::mem::replace(slot, taken(value)));
        return Ok(Walked::Done(None));
    }
    // Descend through a reference to its underlying storage.
    if let Value::Ref(rc) = slot {
        if cx.typed.has(rc) {
            if steps.is_empty() {
                return stop(TypedStop::Leaf(rc.clone(), taken(value)));
            }
            let nested = matches!(steps[0], CursorStep::Key(_) | CursorStep::Append);
            if nested
                && rc.try_borrow().is_ok_and(|v| promotes_to_array(&v))
                && !cx.typed.accepts_array(cx.classes, rc)
            {
                return stop(TypedStop::RefInit(rc.clone()));
            }
        }
        let Ok(mut inner) = rc.try_borrow_mut() else {
            // The reference is to a container this write is inside (an array
            // holding a reference to itself): the value is stored once the
            // path is released.
            if steps.is_empty() {
                DEFERRED_WRITE.with(|d| d.borrow_mut().push((rc.clone(), taken(value))));
                return Ok(Walked::Done(None));
            }
            return Err(Thrown::error(
                "Error",
                "Cannot write into an array through a reference to itself",
            ));
        };
        let php_ref = !cx.root_cell.replace(false);
        if php_ref && steps.len() > 1 {
            ref_false_to_array(&mut inner, &steps[0]);
        }
        return assign_part(&mut inner, steps, value, cx, true);
    }
    let Some((head, rest)) = steps.split_first() else {
        replaced(std::mem::replace(slot, taken(value)));
        return Ok(Walked::Done(None));
    };
    if let CursorStep::Prop(name) = head {
        // Descend into an object property (handle semantics: no COW).
        let handle = match slot {
            Value::Object(h) => h.clone(),
            Value::Closure(_) => return Err(crate::props::closure_prop_error(name.as_bytes())),
            // zend_throw_non_object_error: the property itself is assigned;
            // a write further down the path modifies it.
            other => {
                let shown = cx.value_name(other);
                let op = if !rest.is_empty() || matches!(value, Value::Ref(_)) {
                    "modify"
                } else if cx.incdec {
                    "increment/decrement"
                } else {
                    "assign"
                };
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Attempt to {op} property \"{}\" on {shown}",
                        lossless(name.as_bytes())
                    ),
                ));
            }
        };
        let mut od = handle.borrow_mut();
        let key = cx.write_key(&od, name, "modify", rest)?;
        // zend_handle_fetch_obj_flags (ZEND_FETCH_DIM_WRITE): a typed
        // property that would become an array.
        if matches!(rest.first(), Some(CursorStep::Key(_) | CursorStep::Append)) {
            let at = od.props().get_index_of(&key);
            let promotes = at.is_none_or(|i| match &od.props()[i] {
                Value::Ref(r) => r.try_borrow().is_ok_and(|v| promotes_to_array(&v)),
                v => promotes_to_array(v),
            });
            if promotes
                && cx.classes[od.class as usize]
                    .props
                    .get(&key)
                    .and_then(|pe| pe.ty.as_ref())
                    .is_some_and(|t| !crate::refsrc::takes_array(t))
            {
                return stop(TypedStop::PropInit(od.class, key));
            }
            if let Some(i) = at {
                return assign_part(&mut od.props_mut()[i], rest, value, cx, true);
            }
        }
        let child = od.props_mut().get_or_insert_null(key);
        return assign_part(child, rest, value, cx, true);
    }
    if let Value::Str(_) = slot {
        let CursorStep::Key(k) = head else {
            return Err(Thrown::error(
                "Error",
                "[] operator not supported for strings",
            ));
        };
        if rest.is_empty() && !matches!(value, Value::Ref(_)) {
            return assign_string_offset(slot, k, value, cx).map(|_| Walked::Done(None));
        }
        string_offset(k, false, cx)?;
        // `$str[k] =& $v`
        if rest.is_empty() {
            return Err(string_offset_misuse(rest, true));
        }
        return Err(string_offset_misuse(rest, false));
    }
    if !rest.is_empty() && matches!(slot, Value::Bool(false)) {
        *slot = Value::Array(PhpArray::new());
        return stop(TypedStop::False(steps.len(), taken(value)));
    }
    autovivify(slot, cx)?;
    let Value::Array(arr) = slot else {
        unreachable!("autovivify ensures array")
    };
    let child = match head {
        CursorStep::Key(k) => arr.get_or_insert_mut(write_key_of(k, cx)?),
        CursorStep::Append => arr.append_mut().ok_or_else(cannot_add_element)?,
        CursorStep::Prop(_) => unreachable!("handled above"),
    };
    assign_part(child, rest, value, cx, true)
}

/// A false behind a reference becomes an array without the deprecation
/// when an element of it is fetched to go on from there
/// (zend_fetch_dimension_address's IS_REFERENCE branch).
fn ref_false_to_array(inner: &mut Value, step: &CursorStep) {
    if matches!(inner, Value::Bool(false)) && !matches!(step, CursorStep::Prop(_)) {
        *inner = Value::Array(PhpArray::new());
    }
}

/// zend_cannot_add_element: an append past PHP_INT_MAX.
pub(crate) fn cannot_add_element() -> Thrown {
    Thrown::error(
        "Error",
        "Cannot add element to the array as the next element is already occupied",
    )
}

/// The key value for an ArrayAccess cursor step: `Key(k)` -> k, `Append` -> null
/// (`$obj[] = v` calls offsetSet(null, v)); `Prop` is not array access.
/// The offset of an ArrayAccess step for a native dimension handler:
/// `None` for `[]`.
pub(crate) fn aa_key_opt(step: &CursorStep) -> Option<Value> {
    match step {
        CursorStep::Key(k) => Some(k.clone()),
        _ => None,
    }
}

pub(crate) fn aa_key(step: &CursorStep) -> Option<Value> {
    match step {
        CursorStep::Key(k) => Some(k.clone()),
        CursorStep::Append => Some(Value::Null),
        CursorStep::Prop(_) => None,
    }
}

/// Navigate the cursor path and promote the target slot (a property or array
/// element) to a shared `Value::Ref` cell, returning the cell — so a by-ref
/// builtin can mutate the caller's property/element in place.
fn make_ref_path(
    slot: &mut Value,
    steps: &[CursorStep],
    cx: &PropCtx,
) -> Result<Rc<RefCell<Value>>, Thrown> {
    let r = make_ref_part(slot, steps, cx, false);
    walk_on(r, steps, |at, steps| make_ref_part(at, steps, cx, false))
}

/// [`make_ref_path`] below the variable in `rc`.
fn make_ref_cell(
    rc: &RefCell<Value>,
    steps: &[CursorStep],
    cx: &PropCtx,
) -> Result<Rc<RefCell<Value>>, Thrown> {
    let r = make_ref_part(&mut rc.borrow_mut(), steps, cx, false);
    walk_on(r, steps, |at, steps| make_ref_part(at, steps, cx, false))
}

/// A part of [`make_ref_path`]; `below` as for [`assign_part`].
fn make_ref_part(
    slot: &mut Value,
    steps: &[CursorStep],
    cx: &PropCtx,
    below: bool,
) -> Result<Walked<Rc<RefCell<Value>>>, Thrown> {
    if part_ends(slot, steps, below) {
        return Ok(Walked::On(slot.clone(), steps.len()));
    }
    if let Value::Undef = slot {
        *slot = Value::Null;
    }
    // Follow an existing reference: reuse it if this is the target, else descend.
    if let Value::Ref(rc) = slot {
        if steps.is_empty() {
            return Ok(Walked::Done(rc.clone()));
        }
        let rc = rc.clone();
        if !cx.root_cell.replace(false) {
            ref_false_to_array(&mut rc.borrow_mut(), &steps[0]);
        }
        let r = make_ref_part(&mut rc.borrow_mut(), steps, cx, true);
        return r;
    }
    let Some((head, rest)) = steps.split_first() else {
        // Target slot: promote in place to a Ref cell.
        let v = std::mem::replace(slot, Value::Null);
        let rc = Rc::new(RefCell::new(v));
        *slot = Value::Ref(rc.clone());
        return Ok(Walked::Done(rc));
    };
    if let CursorStep::Prop(name) = head {
        let handle = match slot {
            Value::Object(h) => h.clone(),
            Value::Closure(_) => return Err(crate::props::closure_prop_error(name.as_bytes())),
            // zend_throw_non_object_error for a fetch for write
            other => {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Attempt to modify property \"{}\" on {}",
                        lossless(name.as_bytes()),
                        cx.value_name(other)
                    ),
                ))
            }
        };
        let mut od = handle.borrow_mut();
        let key = cx.write_key(&od, name, "indirectly modify", rest)?;
        if rest.is_empty() && !od.props().contains_key(&key) {
            // zend_handle_fetch_obj_flags (ZEND_FETCH_REF): an uninitialized
            // typed property that does not accept null.
            if let Some(pe) = cx.classes[od.class as usize].props.get(&key) {
                if let Some(t) = &pe.ty {
                    let null_ok = t.nullable
                        || t.kinds
                            .iter()
                            .any(|k| matches!(k, TypeKind::Mixed | TypeKind::Null));
                    if !null_ok {
                        return Err(Thrown::error(
                            "Error",
                            format!(
                                "Cannot access uninitialized non-nullable property {}::${} by reference",
                                lossless(
                                    cx.classes[pe.declaring_class as usize].name.as_bytes()
                                ),
                                lossless(pe.name.as_bytes())
                            ),
                        ));
                    }
                }
            }
        }
        let child = od.props_mut().get_or_insert_null(key);
        return make_ref_part(child, rest, cx, true);
    }
    if let Value::Str(_) = slot {
        let CursorStep::Key(k) = head else {
            return Err(Thrown::error(
                "Error",
                "[] operator not supported for strings",
            ));
        };
        string_offset(k, false, cx)?;
        return Err(string_offset_misuse(rest, true));
    }
    autovivify(slot, cx)?;
    let Value::Array(arr) = slot else {
        unreachable!("autovivify ensures array")
    };
    let child = match head {
        CursorStep::Key(k) => arr.get_or_insert_mut(write_key_of(k, cx)?),
        CursorStep::Append => arr.append_mut().ok_or_else(cannot_add_element)?,
        CursorStep::Prop(_) => unreachable!("handled above"),
    };
    make_ref_part(child, rest, cx, true)
}

/// Remove the leaf key of a cursor path (COW), descending to the parent first.
fn unset_path(slot: &mut Value, steps: &[CursorStep], cx: &PropCtx) -> Result<(), Thrown> {
    let r = unset_part(slot, steps, cx, false);
    walk_on(r, steps, |at, steps| unset_part(at, steps, cx, false))
}

/// [`unset_path`] below the variable in `rc`.
fn unset_cell(rc: &RefCell<Value>, steps: &[CursorStep], cx: &PropCtx) -> Result<(), Thrown> {
    let r = unset_part(&mut rc.borrow_mut(), steps, cx, false);
    walk_on(r, steps, |at, steps| unset_part(at, steps, cx, false))
}

/// A part of [`unset_path`]; `below` as for [`assign_part`].
fn unset_part(
    slot: &mut Value,
    steps: &[CursorStep],
    cx: &PropCtx,
    below: bool,
) -> Result<Walked<()>, Thrown> {
    if part_ends(slot, steps, below) {
        return Ok(Walked::On(slot.clone(), steps.len()));
    }
    const DONE: Result<Walked<()>, Thrown> = Ok(Walked::Done(()));
    if let Value::Ref(rc) = slot {
        let php_ref = !cx.root_cell.replace(false);
        if php_ref && steps.len() > 1 && matches!(&*rc.borrow(), Value::Bool(false)) {
            return DONE;
        }
        return unset_part(&mut rc.borrow_mut(), steps, cx, true);
    }
    let Some((head, rest)) = steps.split_first() else {
        return DONE;
    };
    match head {
        CursorStep::Prop(name) => {
            let Value::Object(h) = slot else {
                return DONE;
            };
            let h = h.clone();
            let mut od = h.borrow_mut();
            let Ok(key) = cx.key(od.class, name) else {
                return DONE;
            };
            if rest.is_empty() {
                if let Some(old) = od.remove_prop(&key) {
                    replaced(old);
                }
            } else if let Some(child) = od.props_mut().get_mut(&key) {
                return unset_part(child, rest, cx, true);
            }
        }
        CursorStep::Key(k) => {
            let arr = match slot {
                Value::Array(arr) => arr,
                // ZEND_UNSET_DIM / FETCH_DIM_UNSET on a string.
                Value::Str(_) if rest.is_empty() => {
                    return Err(Thrown::error("Error", "Cannot unset string offsets"))
                }
                Value::Str(_) => {
                    string_offset(k, true, cx)?;
                    return Err(string_offset_misuse(rest, false));
                }
                // ZEND_UNSET_DIM / zend_fetch_dimension_address(UNSET) on
                // anything else.
                Value::Bool(false) => {
                    path_diag(
                        builtins::E_DEPRECATED,
                        "Automatic conversion of false to array is deprecated",
                    );
                    return DONE;
                }
                Value::Bool(true) | Value::Int(_) | Value::Float(_) | Value::Resource(_) => {
                    return Err(Thrown::error(
                        "Error",
                        "Cannot unset offset in a non-array variable",
                    ))
                }
                // An object without ArrayAccess (zend_bad_array_access).
                o @ (Value::Object(_) | Value::Closure(_)) => {
                    let name = match o {
                        Value::Object(h) => cx.class_name(&Value::Object(h.clone())),
                        _ => None,
                    }
                    .unwrap_or_else(|| b"Closure".to_vec());
                    return Err(Thrown::error(
                        "Error",
                        format!("Cannot use object of type {} as array", lossless(&name)),
                    ));
                }
                _ => return DONE,
            };
            let Some(key) = ArrayKey::from_value(k) else {
                if !rest.is_empty() {
                    return Err(illegal_offset_on_array(k, cx));
                }
                return Err(Thrown::type_error(format!(
                    "Cannot unset offset of type {} on array",
                    cx.type_name(k)
                )));
            };
            key_diags(&deref(k), !rest.is_empty());
            if rest.is_empty() {
                if let Some(old) = arr.remove(&key) {
                    replaced(old);
                }
            } else if let Some(child) = arr.get_mut(&key) {
                return unset_part(child, rest, cx, true);
            }
        }
        CursorStep::Append => {}
    }
    DONE
}

/// For by-reference foreach: promote the first array element at position
/// `pos` or later to a shared cell and return `(its position, key, cell)`.
/// The element in the array becomes a `Value::Ref` to that cell, so a later
/// write through the cell is visible in the array. Returns `None` if `slot`
/// is not an array or no element is left.
pub(crate) fn foreach_promote(
    slot: &mut Value,
    pos: usize,
) -> Option<(usize, ArrayKey, Rc<RefCell<Value>>)> {
    let Value::Array(arr) = slot else { return None };
    let (at, _, _) = arr.fetch_from(pos)?;
    let (key, v) = arr.make_mut().at_mut(at)?;
    Some((at, key, promote(v)))
}

/// The cell behind element `v`, making it a reference first.
fn promote(v: &mut Value) -> Rc<RefCell<Value>> {
    match v {
        Value::Ref(rc) => rc.clone(),
        other => {
            let inner = std::mem::replace(other, Value::Null);
            let rc = Rc::new(RefCell::new(inner));
            *other = Value::Ref(rc.clone());
            rc
        }
    }
}

/// FE_FETCH_RW over the array in `slot`: the element at HashTable iterator
/// `id`'s position (the internal pointer when the array does not carry the
/// iterator: the variable was given another array), promoted to a shared
/// cell; the iterator moves past it. `None` at the end.
pub(crate) fn foreach_next_ref(
    slot: &mut Value,
    id: u32,
) -> Option<(ArrayKey, Rc<RefCell<Value>>)> {
    let Value::Array(arr) = slot else { return None };
    let (key, v) = arr.make_mut().iter_step(id)?;
    Some((key, promote(v)))
}

/// php's "Undefined array key" warning text for `k`.
fn undefined_key_msg(k: &ArrayKey) -> String {
    match k {
        ArrayKey::Int(n) => format!("Undefined array key {n}"),
        ArrayKey::Str(s) => format!("Undefined array key \"{}\"", lossless(s.as_bytes())),
    }
}

/// php's "Cannot access offset of type T on array" TypeError (an array
/// write/fetch-for-write with an unusable key).
fn illegal_offset_on_array(k: &Value, cx: &PropCtx) -> Thrown {
    Thrown::type_error(format!(
        "Cannot access offset of type {} on array",
        cx.type_name(k)
    ))
}

/// What an ArrayObject offset is used for (the wording of its TypeError).
#[derive(Clone, Copy)]
enum SplKeyUse {
    Access,
    Isset,
    Unset,
}
