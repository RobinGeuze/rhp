//! The instruction loop (one `match` over `Instr`), register access and the
//! operator helpers it calls.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use rhp_builtins as builtins;
use rhp_builtins::zend::object_handlers::{CastTarget, DimType, Op};
use rhp_bytecode::{
    CallFlags, ClassRef, CmpKind, FunctionProto, Instr, NIdx, Pc, Quiet, Reg, NO_PC,
};
use rhp_values::ops::{self, cast_to_array, inc_dec_value};
use rhp_values::text::lossless;
use rhp_values::{
    array::KeyAt, conv, ArrayKey, ClassId, ObjectData, ObjectHandle, PhpArray, PhpStr, Thrown,
    Value,
};

use crate::calls::{dyn_method_name, Args};
use crate::closures::LambdaCache;
use crate::direct::{CallRegs, This};
use crate::errors::{FinallyCont, UnwindResult};
use crate::lvalue::{
    foreach_next_ref, foreach_promote, CursorRoot, CursorStep, DimFetch, DimMode, HeldSrc,
    MagicSplit, UndefSrc,
};
use crate::lvalue::{PathOp, StaticOp};
use crate::sites::{BuiltinTarget, CallTarget, Site};
use crate::{classes, deref, Frame, StaticKey, UnitBase, Vm};

/// What the dispatch loop polls while a check other than the interrupt
/// flag's is due.
static CHECKS_DUE: AtomicBool = AtomicBool::new(true);

/// What [`Vm::fe_fetch_direct`] did.
enum FeStep {
    /// The variables have the next element.
    Element,
    /// The value variable has it, and what it replaced has a destructor to
    /// run before the key is assigned.
    Value,
    /// There is none.
    End,
    /// Nothing: it is not that simple.
    Other,
}

/// What the callee of `f(...)` or `f(?)` resolved to.
struct FccTarget {
    /// The callable to keep.
    keep: Value,
    /// The same with the class and object it means.
    checked: Value,
    /// The class and object of a method only a get_method handler finds.
    hidden: Option<(ClassId, ObjectHandle)>,
}

impl Vm {
    /// zend_match_unhandled_error's text for the subject: the value as
    /// smart_str_append_zval prints it, else `of type T`.
    #[cold]
    fn match_case_desc(&self, v: &Value) -> String {
        use rhp_builtins::zend::exceptions as ex;
        let mut out = Vec::new();
        if ex::ignore_args()
            || (matches!(deref(v), Value::Str(_)) && ex::string_param_max_len() == 0)
            || !ex::append_zval(self, v, &mut out)
        {
            return format!("of type {}", rhp_builtins::zval_type_name(self, v));
        }
        lossless(&out).into_owned()
    }

    /// Key of a function-static slot: the proto plus, for a method, the class
    /// it runs as. A method declared in a class always runs with that class,
    /// but a trait method is copied into every using class and each copy has
    /// its own statics (php duplicates the op_array per using class).
    /// An include's or eval's `{main}` starts its statics fresh every time
    /// it runs, as php does: they are keyed by its stack index (see
    /// [`Vm::static_table`]).
    fn static_key(&self, top: usize, proto: &FunctionProto, sname: Vec<u8>) -> StaticKey {
        let f = &self.stack[top];
        if f.include_kind().is_some() {
            return (top, 0, None, sname);
        }
        let cls = if proto.name.as_bytes().starts_with(b"{closure") {
            None
        } else {
            f.defining_class
        };
        (std::ptr::from_ref(proto) as usize, f.unit, cls, sname)
    }

    /// The table frame `top`'s statics live in: an include's or eval's
    /// `{main}` keeps them in [`Vm::include_statics`], dropped when it
    /// returns (see [`Vm::run_included`]).
    #[inline]
    fn static_table(
        &mut self,
        top: usize,
    ) -> &mut rustc_hash::FxHashMap<StaticKey, Rc<RefCell<Value>>> {
        if self.stack[top].include_kind().is_some() {
            &mut self.include_statics
        } else {
            &mut self.statics
        }
    }

    /// Where the file-local indices of frame `top`'s unit start.
    fn unit_base(&self, top: usize) -> UnitBase {
        self.units[self.stack[top].unit as usize]
    }

    pub(crate) fn reg_get(&self, top: usize, r: Reg) -> Value {
        match &self.stack[top].regs[r as usize] {
            Value::Ref(rc) => rc.borrow().clone(),
            v => v.clone(),
        }
    }

    /// A read of register `r` as an operand (php's BP_VAR_R fetch): an
    /// undefined CV raises "Undefined variable $x" and reads as null.
    #[inline(always)]
    pub(crate) fn reg_r(&mut self, top: usize, r: Reg) -> Result<Value, Thrown> {
        match &self.stack[top].regs[r as usize] {
            Value::Undef => self.undef_cv(top, r),
            Value::Ref(rc) => {
                let v = rc.borrow().copy_slot();
                if let Value::Undef = v {
                    return self.undef_cv(top, r);
                }
                Ok(v)
            }
            v => Ok(v.clone()),
        }
    }

    /// Define CV `cv` as null when it is undefined (php's BP_VAR_W fetch),
    /// writing through the symbol-table cell of a global-scope variable.
    #[inline]
    pub(crate) fn cv_define(&mut self, top: usize, cv: Reg) {
        match &mut self.stack[top].regs[cv as usize] {
            slot @ Value::Undef => *slot = Value::Null,
            Value::Ref(rc) => cell_define(rc),
            _ => {}
        }
    }

    /// [`Vm::reg_r`], inline for a scalar.
    #[inline(always)]
    fn reg_r_fast(&mut self, top: usize, r: Reg) -> Result<Value, Thrown> {
        let slot = &self.stack[top].regs[r as usize];
        if let Value::Ref(rc) = slot {
            if let Ok(v) = rc.try_borrow() {
                if let Some(s) = scalar_copy(&v) {
                    return Ok(s);
                }
            }
        } else if let Some(s) = scalar_copy(slot) {
            return Ok(s);
        }
        self.reg_r(top, r)
    }

    /// php's zval_undefined_cv: the warning for a read of undefined CV `r`
    /// (null after it).
    #[cold]
    #[inline(never)]
    pub(crate) fn undef_cv(&mut self, top: usize, r: Reg) -> Result<Value, Thrown> {
        let proto = &self.stack[top].proto;
        // A temporary holding a copied undefined slot reads as null.
        if r >= proto.num_cvs {
            return Ok(Value::Null);
        }
        let name = proto
            .cv_var_names
            .get(r as usize)
            .map(|n| n.as_bytes().to_vec())
            .unwrap_or_default();
        // A superglobal is a global fetch in php ("Undefined global variable").
        let what: &[u8] = if proto.superglobals.iter().any(|(cv, _)| *cv == r) {
            b"Undefined global variable $"
        } else {
            b"Undefined variable $"
        };
        let msg = [what, &name].concat();
        if let Some(CursorStep::Prop(_)) = self.cursor_steps.last() {
            // ZEND_ASSIGN_OBJ_OP reads its value before the object: the
            // write goes to what the variable holds afterwards.
            let steps = std::mem::take(&mut self.cursor_steps);
            let r = self.diag(builtins::E_WARNING, &msg);
            self.cursor_steps = steps;
            r?;
            return Ok(Value::Null);
        }
        self.diag(builtins::E_WARNING, &msg)?;
        Ok(Value::Null)
    }

    /// The name of a variable-variable (`$$n`, `${expr}`, `global $$n`):
    /// php's zval_try_get_tmp_string, so an array warns and an object
    /// needs `__toString`. `quiet`: an undefined `$n` reads as null
    /// without the warning (an isset fetch).
    pub(crate) fn var_name(
        &mut self,
        top: usize,
        name: Reg,
        quiet: bool,
    ) -> Result<Vec<u8>, Thrown> {
        let v = if quiet {
            self.reg_get(top, name)
        } else {
            self.reg_r(top, name)?
        };
        match v {
            Value::Str(s) => Ok(s.as_bytes().to_vec()),
            Value::Array(_) | Value::Object(_) | Value::Closure(_) | Value::Float(_) => {
                self.to_string_vm(&v)
            }
            v => Ok(conv::to_string_bytes(&v)),
        }
    }

    /// `IncDec` other than an int that does not overflow: out of the
    /// dispatch loop.
    #[inline(never)]
    fn inc_dec_slow(
        &mut self,
        top: usize,
        dst: Reg,
        cv: Reg,
        pre: bool,
        delta: i8,
    ) -> Result<(), Thrown> {
        // An undefined variable warns, then counts as null even when the
        // handler threw (zend_pre_inc_helper).
        let undef = if self.stack[top].regs[cv as usize].is_undef() {
            let r = self.undef_cv(top, cv).err();
            self.cv_assign_raw(top, cv, Value::Null);
            if let Some(e) = r {
                return Err(self.go_on(e, |vm| {
                    let v = vm.inc_dec_vm(&Value::Null, delta as i64)?;
                    vm.cv_assign_raw(top, cv, v);
                    Ok(())
                }));
            }
            None
        } else {
            None
        };
        if let Value::Ref(rc) = &self.stack[top].regs[cv as usize] {
            if self.typed_refs.has(rc) {
                let rc = rc.clone();
                let strict = self.stack[top].proto.strict_types;
                let (old, new) = self.incdec_typed_ref(&rc, delta as i64, strict)?;
                self.reg_set(top, dst, if pre { new } else { old });
                return match undef {
                    Some(e) => Err(e),
                    None => Ok(()),
                };
            }
        }
        let cur = self.reg_get(top, cv);
        let new = self.inc_dec_vm(&cur, delta as i64)?;
        self.cv_assign_raw(top, cv, new.clone());
        self.reg_set(top, dst, if pre { new } else { cur });
        match undef {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// `LvalVarVar` / `LvalVarVarRw`: a cursor rooted at the variable named
    /// by `name` (created; a read-modify-write warns first when undefined).
    #[cold]
    #[inline(never)]
    fn lval_var_var(&mut self, top: usize, name: Reg, rw: bool) -> Result<(), Thrown> {
        let vname = self.var_name(top, name, false)?;
        if vname == b"this" {
            return Err(Thrown::error("Error", "Cannot re-assign $this"));
        }
        if rw {
            let undef = match self.var_var_lookup(top, &vname) {
                Some(Ok(cv)) => self.stack[top].regs[cv as usize].is_undef(),
                Some(Err(cell)) => cell.borrow().is_undef(),
                None => true,
            };
            if undef {
                let msg = [b"Undefined variable $".as_slice(), &vname].concat();
                self.diag(builtins::E_WARNING, &msg)?;
            }
        }
        self.cursor_root = match self.var_var_slot(top, &vname) {
            Ok(cv) => {
                self.cv_define(top, cv);
                CursorRoot::Cv(cv)
            }
            Err(cell) => {
                cell_define(&cell);
                CursorRoot::Cell(cell)
            }
        };
        self.cursor_static = None;
        self.cursor_global = None;
        self.cursor_steps.clear();
        self.rw_null_keys = 0;
        self.cursor_null_key = false;
        self.cursor_ref_null = 0;
        Ok(())
    }

    /// The null in `src` that passed ZEND_VERIFY_RETURN_TYPE: of an
    /// undefined variable, ZEND_RETURN warns once more.
    #[cold]
    #[inline(never)]
    fn return_undef_again(
        &mut self,
        proto: &FunctionProto,
        top: usize,
        src: Reg,
    ) -> Result<Value, Thrown> {
        use rhp_bytecode::TypeKind;
        let undef = match &self.stack[top].regs[src as usize] {
            Value::Undef => true,
            Value::Ref(rc) => rc.borrow().is_undef(),
            _ => false,
        };
        let verified = proto
            .return_type
            .as_ref()
            .is_some_and(|t| !t.kinds.contains(&TypeKind::Mixed));
        // (php fetches a superglobal into a temporary)
        let global = proto.superglobals.iter().any(|(cv, _)| *cv == src);
        if undef && verified && !global {
            return self.reg_r(top, src);
        }
        Ok(Value::Null)
    }

    /// `LvalVarVarUnset` / `LvalGlobalUnset`.
    #[cold]
    #[inline(never)]
    fn lval_unset(&mut self, top: usize, name: Reg, global: bool) -> Result<(), Thrown> {
        let vname = if global {
            conv::to_string_bytes(&self.reg_r(top, name)?)
        } else {
            self.var_name(top, name, false)?
        };
        let absent = if global {
            self.globals
                .get(&vname[..])
                .is_none_or(|c| c.borrow().is_undef())
        } else {
            match self.var_var_lookup(top, &vname) {
                Some(Ok(cv)) => match &self.stack[top].regs[cv as usize] {
                    Value::Ref(rc) => rc.borrow().is_undef(),
                    v => v.is_undef(),
                },
                Some(Err(cell)) => cell.borrow().is_undef(),
                None if vname == b"this" => {
                    return Err(Thrown::error("Error", "Cannot unset $this"));
                }
                None => true,
            }
        };
        if absent {
            self.cursor_at(CursorRoot::Cell(Rc::new(RefCell::new(Value::Null))));
            Ok(())
        } else if global {
            self.lval_global(top, name, false)
        } else {
            self.lval_var_var(top, name, false)
        }
    }

    /// Start a cursor at `root`.
    fn cursor_at(&mut self, root: CursorRoot) {
        self.cursor_root = root;
        self.cursor_static = None;
        self.cursor_global = None;
        self.cursor_steps.clear();
        self.rw_null_keys = 0;
        self.cursor_null_key = false;
        self.cursor_ref_null = 0;
    }

    /// `LvalGlobal` / `LvalGlobalRw`: a cursor rooted at global `name`
    /// (`$GLOBALS[...]` as an lvalue; a read-modify-write warns first when
    /// it is undefined).
    #[cold]
    #[inline(never)]
    fn lval_global(&mut self, top: usize, name: Reg, rw: bool) -> Result<(), Thrown> {
        let n = self.name_str(top, name)?;
        if rw
            && self
                .globals
                .get(&n[..])
                .is_none_or(|c| c.borrow().is_undef())
        {
            let msg = [b"Undefined global variable $".as_slice(), &n].concat();
            self.diag(builtins::E_WARNING, &msg)?;
        }
        let cell = self.global_cell(&n);
        cell_define(&cell);
        self.cursor_root = CursorRoot::Cell(cell);
        self.cursor_static = None;
        self.cursor_global = Some(n.as_bytes().to_vec());
        self.cursor_steps.clear();
        self.rw_null_keys = 0;
        self.cursor_null_key = false;
        self.cursor_ref_null = 0;
        Ok(())
    }

    /// `LvalKey` with undefined `key`: the last key of an assignment is
    /// read when the write has checked the container (`None`: the step is
    /// pushed, see `assign_undef_key`); any other warns now.
    #[cold]
    #[inline(never)]
    fn lval_undef_key_step(&mut self, top: usize, key: Reg) -> Result<Option<Value>, Thrown> {
        self.settle_path_so_far(top)?;
        let f = &self.stack[top];
        if key < f.proto.num_cvs
            && self.deferred_undef_key.is_none()
            && matches!(f.proto.code.get(f.pc()), Some(Instr::AssignLval { .. }))
        {
            self.deferred_undef_key = Some(key);
            self.cursor_steps.push(CursorStep::Key(Value::Null));
            return Ok(None);
        }
        self.lval_undef_key(top, key).map(Some)
    }

    /// An undefined variable as a key of the open cursor: the warning may
    /// run an error handler, which must not disturb the cursor. php has
    /// fetched the container already (a null one made an array): when the
    /// handler replaces the variable, the write still goes to that
    /// container (an object's offsetSet) and is lost for the variable.
    #[cold]
    pub(crate) fn lval_undef_key(&mut self, top: usize, key: Reg) -> Result<Value, Thrown> {
        let target = match self.cursor_root {
            CursorRoot::Cv(cv) => match self.reg_get(top, cv) {
                Value::Null if self.path_op(top) != PathOp::Unset => {
                    let a = Value::Array(PhpArray::new());
                    self.cv_assign_raw(top, cv, a.clone());
                    Some((cv, a))
                }
                v @ (Value::Array(_) | Value::Object(_)) => Some((cv, v)),
                _ => None,
            },
            CursorRoot::Cell(_) => None,
        };
        let r = self.undef_cv(top, key);
        if let Some((cv, t)) = target {
            let same = match (&t, &self.reg_get(top, cv)) {
                (Value::Array(a), Value::Array(b)) => a.data_ptr() == b.data_ptr(),
                (Value::Object(a), Value::Object(b)) => Rc::ptr_eq(a, b),
                _ => false,
            };
            if !same {
                self.cursor_root = CursorRoot::Cell(Rc::new(RefCell::new(t)));
            }
        }
        r
    }

    /// Run `f` (which may call user code) with the open cursor set aside.
    /// Within a compound assignment (between its FetchLvalRw and its
    /// AssignLval) php points to the element or property already: the write
    /// goes there whatever `f` does to the variable.
    #[inline(never)] // (it would grow `run_frames`'s native frame)
    pub(crate) fn with_saved_cursor<T>(&mut self, f: impl FnOnce(&mut Vm) -> T) -> T {
        let mut held = None;
        if !self.cursor_steps.is_empty() {
            let top = self.stack.len() - 1;
            let fr = &self.stack[top];
            let op = |at: usize| fr.proto.code.get(at);
            if fr.pc() >= 2
                && matches!(op(fr.pc()), Some(Instr::AssignLval { .. }))
                && matches!(op(fr.pc() - 2), Some(Instr::FetchLvalRw { .. }))
            {
                let steps = std::mem::take(&mut self.cursor_steps);
                held = self.hold_target(top, &steps).map(|t| (top, t));
                self.cursor_steps = steps;
            }
        }
        let root = self.cursor_root.clone();
        let steps = std::mem::take(&mut self.cursor_steps);
        let global = self.cursor_global.take();
        let nulls = self.rw_null_keys;
        let null_key = self.cursor_null_key;
        let ref_null = self.cursor_ref_null;
        let st = self.cursor_static.take();
        let undef_src = self.deferred_undef_src.take();
        let undef_key = self.deferred_undef_key.take();
        let false_dep = std::mem::take(&mut self.skip_false_dep);
        let free = self.compound_free.take();
        let r = f(self);
        self.deferred_undef_src = undef_src;
        self.deferred_undef_key = undef_key;
        self.skip_false_dep = false_dep;
        self.compound_free = free;
        self.cursor_static = st;
        self.cursor_root = root;
        self.cursor_steps = steps;
        self.cursor_global = global;
        self.rw_null_keys = nulls;
        self.cursor_null_key = null_key;
        self.cursor_ref_null = ref_null;
        if let Some((top, t)) = held {
            let mut steps = std::mem::take(&mut self.cursor_steps);
            self.follow_target(top, &mut steps, t);
            self.cursor_steps = steps;
        }
        r
    }

    /// An exception left the instruction before the running frame's pc: when
    /// that was part of a write through the cursor, what the cursor holds
    /// (an object as a key) goes with the failed write.
    fn drop_failed_cursor(&mut self) {
        let in_write = |i: Option<&Instr>| {
            matches!(
                i,
                Some(
                    Instr::LvalKey { .. }
                        | Instr::LvalAppend
                        | Instr::LvalProp { .. }
                        | Instr::LvalPropDyn { .. }
                        | Instr::FetchLvalRw { .. }
                        | Instr::IncDecLval { .. }
                        | Instr::AssignLval { .. }
                        | Instr::AssignLvalRef { .. }
                        | Instr::MakeRefLval { .. }
                        | Instr::UnsetLval
                )
            )
        };
        let Some(f) = self.stack.last() else {
            return;
        };
        let code = &f.proto.code;
        if in_write(code.get(f.pc())) || in_write(f.pc().checked_sub(1).and_then(|i| code.get(i))) {
            self.cursor_steps.clear();
            self.deferred_undef_key = None;
            self.compound_free = None;
            self.cursor_release();
        }
    }

    /// `unset($x)`: CV `cv` of frame `top` becomes undefined. In the global
    /// scope the symbol-table entry is dropped (a reference to it keeps the
    /// old cell).
    pub(crate) fn unset_cv(&mut self, top: usize, cv: Reg) {
        let f = &self.stack[top];
        if !f.proto.superglobals.is_empty() {
            // A superglobal is a global fetch: unset() drops the global.
            let sg = f.proto.superglobals.iter().find(|(r, _)| *r == cv);
            if let Some((_, name)) = sg.filter(|(_, n)| n.as_bytes() != b"GLOBALS") {
                let name = name.as_bytes().to_vec();
                self.unset_superglobal(&name);
                return;
            }
        }
        // An include's variables are its caller's, which hold the cell too.
        if (f.global_scope || f.include_kind().is_some())
            && (cv as usize) < f.proto.cv_var_names.len()
            && matches!(f.regs[cv as usize], Value::Ref(_))
        {
            rhp_values::gc::possible_root(&self.stack[top].regs[cv as usize]);
            let old = std::mem::replace(&mut self.stack[top].regs[cv as usize], Value::Undef);
            self.sync_global_cv(top, cv);
            self.note_drop(&old);
        } else {
            self.reg_set(top, cv, Value::Undef);
        }
    }

    /// Plain register write (temporaries / instruction destinations): overwrites
    /// the slot. Never writes through a stale `Ref` left in a reused temp.
    #[inline]
    pub(crate) fn reg_set(&mut self, top: usize, r: Reg, v: Value) {
        let slot = &mut self.stack[top].regs[r as usize];
        if is_scalar(slot) {
            std::mem::forget(std::mem::replace(slot, v));
        } else {
            self.reg_set_slow(top, r, v);
        }
    }

    /// `StoreProp` that its site can't answer.
    #[inline(never)]
    fn store_prop(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        obj: Reg,
        name: NIdx,
        src: Reg,
        site: &std::cell::Cell<Site>,
    ) -> Result<(), Thrown> {
        let val = match self.reg_r(top, src) {
            Ok(v) => v,
            // php stores null all the same.
            Err(e) => {
                let pname = proto.names[name as usize].clone();
                if self.release_pending() {
                    self.note_prop_store(top, obj, &pname);
                }
                let o = self.reg_get(top, obj);
                return Err(self.go_on(e, |vm| vm.prop_store(top, o, pname, Value::Null)));
            }
        };
        let val = match self.prop_store_cached(top, obj, &proto.names[name as usize], site, val) {
            Ok(()) => return Ok(()),
            Err(val) => val,
        };
        if self.release_pending() {
            self.note_prop_store(top, obj, &proto.names[name as usize]);
        }
        let o = self.reg_get(top, obj);
        let pname = proto.names[name as usize].clone();
        self.want_typed_result = true;
        self.prop_store(top, o, pname, val)?;
        // A typed property coerced the value: a temporary
        // source is the assignment's result.
        if let Some(v) = self.typed_write_result.take() {
            if src as usize >= proto.num_cvs as usize {
                self.reg_set(top, src, v);
            }
        }
        Ok(())
    }

    /// `FetchStaticProp` that its site can't answer.
    #[inline(never)]
    fn fetch_static_prop(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
        (class, name): (ClassRef, NIdx),
        write: bool,
        site: &std::cell::Cell<Site>,
    ) -> Result<(), Thrown> {
        let cls = self.resolve_class_autoload(top, class)?;
        let key = &proto.names[name as usize];
        if let Some(c) = self.static_prop_plain(top, cls, key) {
            self.remember_static_prop(top, site, class, &c.cell);
            let c = c.cell.borrow();
            if !c.is_undef() {
                let v = c.clone();
                drop(c);
                self.reg_set(top, dst, v);
                return Ok(());
            }
        }
        let pname = key.as_bytes();
        self.check_static_prop_access(top, cls, pname)?;
        let cell = self.static_prop_cell(cls, pname)?;
        if !write && cell.borrow().is_undef() {
            return Err(self.uninit_static_err(cls, pname));
        }
        // (A clone of an unset value is null.)
        let v = cell.borrow().clone();
        self.reg_set(top, dst, v);
        Ok(())
    }

    /// `InstanceOf` that its site can't answer.
    #[inline(never)]
    fn exec_instance_of(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
        val: Reg,
        class: ClassRef,
        site: &std::cell::Cell<Site>,
    ) -> Result<(), Thrown> {
        let scope = self.stack[top].defining_class;
        // ZEND_FETCH_CLASS comes first.
        if let ClassRef::Dynamic(r) = class {
            if !matches!(
                self.reg_r(top, r)?,
                Value::Str(_) | Value::Object(_) | Value::Closure(_)
            ) {
                return Err(Thrown::error(
                    "Error",
                    "Class name must be a valid object or a string",
                ));
            }
        }
        let v = self.reg_r(top, val)?;
        // Closures / arrow fns / first-class callables are
        // objects of the built-in `Closure` class.
        let vcls = self.value_class(&v);
        let result = match vcls {
            // ZEND_INSTANCEOF never autoloads.
            Some(vc) => match self.resolve_class(top, class) {
                Ok(cid) => match class {
                    ClassRef::StaticClass | ClassRef::Dynamic(_) => {
                        self.class(vc).ancestors.contains(&cid)
                    }
                    _ => self.remember_instance(site, scope, vc, cid),
                },
                // self/parent/static without a scope throw
                // (zend_fetch_class).
                Err(e)
                    if matches!(
                        class,
                        ClassRef::SelfClass | ClassRef::ParentClass | ClassRef::StaticClass
                    ) =>
                {
                    return Err(e)
                }
                Err(_) => false,
            },
            None => false,
        };
        drop(v);
        self.free_tmp(top, proto.num_cvs, val);
        self.reg_set(top, dst, Value::Bool(result));
        Ok(())
    }

    /// `unset(C::$p)`.
    #[inline(never)]
    fn unset_static_prop(&mut self, top: usize, class: ClassRef, name: Reg) -> Result<(), Thrown> {
        let cls = self.resolve_class_autoload(top, class)?;
        let pname = self.name_str(top, name)?;
        Err(Thrown::error(
            "Error",
            format!(
                "Attempt to unset static property {}::${}",
                lossless(self.class(cls).name.as_bytes()),
                lossless(&pname)
            ),
        ))
    }

    /// `C::$$p`.
    #[inline(never)]
    fn fetch_static_prop_dyn(
        &mut self,
        top: usize,
        dst: Reg,
        class: ClassRef,
        name: Reg,
        write: bool,
    ) -> Result<(), Thrown> {
        let cls = self.resolve_class_autoload(top, class)?;
        let pname = self.name_str(top, name)?;
        self.check_static_prop_access(top, cls, &pname)?;
        let cell = self.static_prop_cell(cls, &pname)?;
        if !write && cell.borrow().is_undef() {
            return Err(self.uninit_static_err(cls, &pname));
        }
        // (A clone of an unset value is null.)
        let v = cell.borrow().clone();
        self.reg_set(top, dst, v);
        Ok(())
    }

    /// `C::$$p ?? ...`.
    #[inline(never)]
    fn fetch_static_prop_dyn_is(
        &mut self,
        top: usize,
        dst: Reg,
        class: ClassRef,
        name: Reg,
        want: Quiet,
    ) -> Result<(), Thrown> {
        let cls = self.resolve_class_autoload(top, class)?;
        let pname = self.name_str(top, name)?;
        let v = match self.class(cls).static_props.get(&pname[..]) {
            Some(sp) if self.static_prop_accessible(self.stack[top].defining_class, sp) => {
                match deref(&sp.cell.borrow()) {
                    Value::Undef => Value::Null,
                    v => v,
                }
            }
            _ => Value::Null,
        };
        self.set_quiet(top, dst, v, want)
    }

    /// The result of a quiet read that found `v`.
    #[inline]
    pub(crate) fn set_quiet(
        &mut self,
        top: usize,
        dst: Reg,
        v: Value,
        want: Quiet,
    ) -> Result<(), Thrown> {
        let v = match want {
            Quiet::Value => v,
            Quiet::Isset => Value::Bool(!is_null(&v)),
            Quiet::Empty => Value::Bool(!self.truthy(&v)?),
        };
        self.reg_set(top, dst, v);
        Ok(())
    }

    /// The operands of `a > b`, which php compiles as `b < a`: it reads `b`
    /// first.
    #[inline(never)]
    fn greater_operands(&mut self, top: usize, a: Reg, b: Reg) -> Result<(Value, Value), Thrown> {
        let y = self.reg_r(top, b)?;
        Ok((self.reg_r(top, a)?, y))
    }

    /// The name of a variable that is looked up at run time, in `r`
    /// (zval_try_get_tmp_string).
    fn name_str(&mut self, top: usize, r: Reg) -> Result<PhpStr, Thrown> {
        Ok(match self.reg_r(top, r)? {
            Value::Str(s) => s,
            v => PhpStr::from_vec(self.to_string_vm(&v)?),
        })
    }

    /// `$GLOBALS[name]`.
    #[inline(never)]
    fn fetch_global(&mut self, top: usize, dst: Reg, name: Reg, write: bool) -> Result<(), Thrown> {
        let n = self.name_str(top, name)?;
        if write {
            cell_define(&self.global_cell(&n));
        }
        let v = match self.globals.get(&n[..]) {
            Some(c) if !c.borrow().is_undef() => deref(&c.borrow()),
            _ => {
                let msg = format!("Undefined global variable ${}", lossless(&n));
                self.diag(builtins::E_WARNING, &msg)?;
                Value::Null
            }
        };
        self.reg_set(top, dst, v);
        Ok(())
    }

    #[inline(never)]
    fn fetch_global_is(
        &mut self,
        top: usize,
        dst: Reg,
        name: Reg,
        want: Quiet,
    ) -> Result<(), Thrown> {
        // (ZEND_ISSET_ISEMPTY_VAR reads the name quietly too, ZEND_FETCH_IS
        // does not.)
        let undef = want != Quiet::Value && self.stack[top].regs[name as usize].is_undef();
        let n = if undef {
            PhpStr::default()
        } else {
            self.name_str(top, name)?
        };
        let v = match self.globals.get(n.as_bytes()).map(|c| deref(&c.borrow())) {
            None | Some(Value::Undef) => Value::Null,
            Some(v) => v,
        };
        self.free_tmp(top, self.stack[top].proto.num_cvs, name);
        self.set_quiet(top, dst, v, want)
    }

    /// `$o->$m(...)`.
    #[inline(never)]
    fn call_method_dyn(
        &mut self,
        top: usize,
        dst: Reg,
        obj: Reg,
        name: Reg,
        base: Reg,
        argc: u16,
    ) -> Result<(), Thrown> {
        let o = self.reg_r(top, obj)?;
        let mname = dyn_method_name(&self.reg_r(top, name)?)?;
        if let Value::Closure(_) = o {
            self.call_closure_method(top, &o, &mname, dst, base, argc)?;
            return Ok(());
        }
        let Value::Object(h) = o else {
            return Err(Thrown::error(
                "Error",
                format!(
                    "Call to a member function {}() on {}",
                    lossless(&mname),
                    rhp_builtins::zval_value_name(self, &o)
                ),
            ));
        };
        let cls = h.borrow().class;
        self.invoke_method(top, h, cls, &mname, None, dst, base, argc)?;
        Ok(())
    }

    /// `$o->$p = src`.
    #[inline(never)]
    fn store_prop_dyn(&mut self, top: usize, obj: Reg, name: Reg, src: Reg) -> Result<(), Thrown> {
        // ZEND_ASSIGN_OBJ reads the value before the name.
        let o = self.reg_get(top, obj);
        let val = match self.reg_r(top, src) {
            Ok(v) => v,
            Err(e) => {
                return Err(self.go_on(e, |vm| {
                    let pname = vm.dyn_prop_name(top, name)?;
                    vm.prop_store(top, o, pname, Value::Null)
                }))
            }
        };
        let pname = self.dyn_prop_name(top, name)?;
        self.prop_store(top, o, pname, val)?;
        if self.release_pending() {
            self.dtor_check = true; // the old value may be released
        }
        Ok(())
    }

    /// A function declared where the program reaches it.
    #[inline(never)]
    fn declare_func(&mut self, top: usize, idx: u32) -> Result<(), Thrown> {
        // The proto is stored in the closures table (file-local index).
        let f = self.closures[(self.unit_base(top).closures + idx) as usize].clone();
        let lc = f.proto.name.as_bytes().to_ascii_lowercase();
        if self.function_declared(&lc) {
            // A preloaded file's declaration of a preloaded function
            // was removed by preloading.
            if self.preloaded.as_ref().is_some_and(|p| p.has_function(&lc)) {
                return Ok(());
            }
            // do_bind_function_error at run time: E_ERROR.
            let msg = self.redeclare_function_msg(&lc, &f.proto.name);
            return Err(self.fatal_error_here(1, &rhp_values::text::bytes(&msg)));
        }
        let i = self.functions.len();
        self.functions.push(f);
        self.add_fn_name(lc, i);
        Ok(())
    }

    /// `DimFetch` of anything but a plain element of a variable.
    #[inline(never)]
    fn dim_fetch(&mut self, top: usize, dst: Reg, arr: Reg, key: Reg) -> Result<(), Thrown> {
        let n = self.stack[top].proto.num_cvs;
        let regs = &self.stack[top].regs;
        if let Some(Some(v)) = elem_plain(&regs[arr as usize], &regs[key as usize]) {
            self.free_tmp(top, n, arr);
            self.reg_set(top, dst, v);
            return Ok(());
        }
        let a = self.reg_r(top, arr)?;
        let k = match self.reg_r(top, key) {
            Ok(k) => k,
            Err(e) => {
                return Err(self.go_on(e, |vm| {
                    vm.dim_read(&a, &Value::Null, DimMode::Read).map(|_| ())
                }))
            }
        };
        let r = self.dim_read(&a, &k, DimMode::Read)?;
        drop((a, k));
        self.free_dim_temps(top, n, key, arr);
        self.reg_set(top, dst, r);
        Ok(())
    }

    /// `DimFetchK` of anything but a plain element of a variable.
    #[inline(never)]
    fn dim_fetch_const(
        &mut self,
        top: usize,
        (dst, arr, key): (Reg, Reg, Reg),
        k: &Value,
    ) -> Result<(), Thrown> {
        let n = self.stack[top].proto.num_cvs;
        let regs = &self.stack[top].regs;
        if !holds(&regs[key as usize]) {
            if let Some(Some(v)) = elem_plain(&regs[arr as usize], k) {
                self.free_tmp(top, n, arr);
                self.reg_set(top, dst, v);
                return Ok(());
            }
        }
        self.reg_set(top, key, k.clone());
        self.dim_fetch(top, dst, arr, key)
    }

    /// `DimFetchIs`, likewise.
    #[inline(never)]
    fn dim_fetch_is(&mut self, top: usize, dst: Reg, arr: Reg, key: Reg) -> Result<(), Thrown> {
        let n = self.stack[top].proto.num_cvs;
        let regs = &self.stack[top].regs;
        if let Some(v) = elem_plain(&regs[arr as usize], &regs[key as usize]) {
            self.free_tmp(top, n, arr);
            self.reg_set(top, dst, v.unwrap_or(Value::Null));
            return Ok(());
        }
        let a = self.reg_get(top, arr);
        let k = self.reg_r(top, key)?;
        let r = self.dim_read(&a, &k, DimMode::Is)?;
        drop((a, k));
        self.free_dim_temps(top, n, key, arr);
        self.reg_set(top, dst, r);
        Ok(())
    }

    #[inline(never)]
    fn empty_dim(&mut self, top: usize, dst: Reg, arr: Reg, key: Reg) -> Result<(), Thrown> {
        let n = self.stack[top].proto.num_cvs;

        let a = self.reg_get(top, arr);
        let k = self.reg_r(top, key)?;
        let v = match &a {
            // zend_std_has_dimension(check_empty = 1).
            Value::Object(h) if self.handlers_of(h).is_some_and(|t| t.dimension.is_some()) => {
                let d = self.handlers_of(h).and_then(|t| t.dimension).unwrap();
                let r = (d.has)(self, h, &k, true)?;
                drop(a);
                self.free_dim_temps(top, n, key, arr);
                self.reg_set(top, dst, Value::Bool(!r));
                return Ok(());
            }
            Value::Object(h) if self.class_implements(h.borrow().class, b"ArrayAccess") => {
                self.pending_magic_fetch = builtins::MagicFetch::Empty;
                if self.aa_offset_exists(h, k.clone())? {
                    self.aa_offset_get(h, k)?
                } else {
                    Value::Null
                }
            }
            _ => {
                let r = self.isset_isempty_dim(&a, &k, true)?;
                drop(a);
                self.free_dim_temps(top, n, key, arr);
                self.reg_set(top, dst, Value::Bool(r));
                return Ok(());
            }
        };
        let b = self.truthy(&v)?;
        // (The element goes before its container.)
        self.note_drop(&v);
        drop((v, a));
        self.free_dim_temps(top, n, key, arr);
        self.reg_set(top, dst, Value::Bool(!b));
        Ok(())
    }

    /// `isset($c[$k])` on what is no array, or with an unusual key.
    #[inline(never)]
    fn isset_dim(&mut self, top: usize, dst: Reg, arr: Reg, key: Reg) -> Result<(), Thrown> {
        let regs = &self.stack[top].regs;
        let r = match elem_plain(&regs[arr as usize], &regs[key as usize]) {
            Some(v) => !matches!(v, None | Some(Value::Null)),
            None => self.isset_dim_value(top, arr, key)?,
        };
        let n = self.stack[top].proto.num_cvs;
        self.free_dim_temps(top, n, key, arr);
        self.reg_set(top, dst, Value::Bool(r));
        Ok(())
    }

    fn isset_dim_value(&mut self, top: usize, arr: Reg, key: Reg) -> Result<bool, Thrown> {
        let a = self.reg_get(top, arr);
        let k = self.reg_r(top, key)?;
        if let Value::Object(h) = &a {
            if self.offset_object(h) {
                return self.aa_offset_exists(h, k);
            }
            // Native dimension handlers (PDORow).
            if let Some(d) = self.handlers_of(h).and_then(|t| t.dimension) {
                return (d.has)(self, h, &k, false);
            }
        }
        // zend_std_has_dimension: an object without ArrayAccess
        // throws (like empty() and `??` already do).
        let cls_name = match deref(&a) {
            Value::Object(h) => Some(self.class(h.borrow().class).name.clone()),
            Value::Closure(_) => Some(PhpStr::from("Closure")),
            _ => None,
        };
        if let Some(n) = cls_name {
            return Err(Thrown::error(
                "Error",
                format!(
                    "Cannot use object of type {} as array",
                    lossless(n.as_bytes())
                ),
            ));
        }
        self.isset_isempty_dim(&a, &k, false)
    }

    /// Drop `old`, which a property held.
    #[inline(never)]
    fn release_prop(&mut self, old: Value) {
        self.note_drop(&old);
        rhp_values::gc::possible_root_in(self.gc, &old);
    }

    /// Drop `old`, which a register of the running frame (`cv`: a variable's)
    /// held: what [`Vm::reg_set`] does with it.
    #[inline(never)]
    fn release_reg(&mut self, old: Value, cv: bool, proto: &FunctionProto) {
        if cv {
            if !proto.is_internal() {
                rhp_values::gc::possible_root_in(self.gc, &old);
            }
            self.note_drop(&old);
        } else if let Value::Object(_) | Value::Array(_) | Value::Ref(_) | Value::Closure(_) = old {
            self.note_drop(&old);
        }
    }

    #[inline(never)]
    fn reg_set_slow(&mut self, top: usize, r: Reg, v: Value) {
        let f = &mut self.stack[top];
        let slot = &mut f.regs[r as usize];
        if let Value::Object(_) | Value::Array(_) | Value::Ref(_) | Value::Closure(_) = slot {
            // A variable's old value (a temporary's goes without, as php's
            // zval_ptr_dtor_nogc).
            if r < f.proto.num_cvs && !f.proto.is_internal() {
                rhp_values::gc::possible_root(slot);
            }
            let old = std::mem::replace(slot, v);
            self.note_drop(&old);
            return;
        }
        *slot = v;
    }

    /// `Assign` to a reference while typed references exist: through a
    /// typed one, the value is checked, and a temporary source becomes the
    /// coerced result.
    #[inline(never)]
    fn assign_maybe_typed(
        &mut self,
        top: usize,
        cv: Reg,
        src: Reg,
        v: Value,
    ) -> Result<(), Thrown> {
        let typed = match &self.stack[top].regs[cv as usize] {
            Value::Ref(rc) => self.typed_refs.has(rc),
            _ => false,
        };
        if !typed {
            self.cv_assign_fast(top, cv, v);
            return Ok(());
        }
        let v = self.cv_assign_typed(top, cv, v)?;
        if src >= self.stack[top].proto.num_cvs {
            self.reg_set(top, src, v);
        }
        Ok(())
    }

    /// Write `v` to CV `cv` as [`Vm::cv_assign_raw`] does (no typed
    /// reference check), inline when the old value (behind a reference
    /// too) is a scalar.
    #[inline(always)]
    fn cv_assign_fast(&mut self, top: usize, cv: Reg, v: Value) {
        let slot = &mut self.stack[top].regs[cv as usize];
        if let Value::Ref(rc) = slot {
            if let Ok(mut cell) = rc.try_borrow_mut() {
                if is_scalar(&cell) {
                    std::mem::forget(std::mem::replace(&mut *cell, v));
                    return;
                }
            }
        } else if is_scalar(slot) {
            std::mem::forget(std::mem::replace(slot, v));
            return;
        }
        self.cv_assign_raw(top, cv, v);
    }

    /// Assign to a PHP *variable* (a CV): if the slot is a reference, write
    /// through it (so by-ref aliases see the change, checked against the
    /// typed properties it is bound to); otherwise overwrite.
    #[inline(always)]
    pub(crate) fn cv_assign(&mut self, top: usize, cv: Reg, v: Value) -> Result<(), Thrown> {
        if !self.typed_refs.is_empty() && matches!(self.stack[top].regs[cv as usize], Value::Ref(_))
        {
            return self.cv_assign_typed(top, cv, v).map(|_| ());
        }
        self.cv_assign_raw(top, cv, v);
        Ok(())
    }

    /// [`Vm::cv_assign`], giving the stored value (a typed reference
    /// coerces it).
    #[inline(never)]
    pub(crate) fn cv_assign_typed(
        &mut self,
        top: usize,
        cv: Reg,
        v: Value,
    ) -> Result<Value, Thrown> {
        let strict = self.stack[top].proto.strict_types;
        self.cv_assign_as(top, cv, v, strict)
    }

    /// [`Vm::cv_assign_typed`] in strict (`catch`) or coercive mode.
    pub(crate) fn cv_assign_as(
        &mut self,
        top: usize,
        cv: Reg,
        v: Value,
        strict: bool,
    ) -> Result<Value, Thrown> {
        if let Value::Ref(rc) = &self.stack[top].regs[cv as usize] {
            if self.typed_refs.has(rc) {
                let rc = rc.clone();
                let (v, old) = self.assign_to_ref(&rc, v, strict)?;
                self.note_drop(&old);
                return Ok(v);
            }
        }
        self.cv_assign_raw(top, cv, v.clone());
        Ok(v)
    }

    /// [`Vm::cv_assign`] without the typed reference check (internal
    /// writes php does not check either).
    #[inline]
    pub(crate) fn cv_assign_raw(&mut self, top: usize, cv: Reg, v: Value) {
        let slot = &mut self.stack[top].regs[cv as usize];
        let old = if let Value::Ref(rc) = slot {
            std::mem::replace(&mut *rc.borrow_mut(), v)
        } else {
            std::mem::replace(slot, v)
        };
        if !self.stack[top].proto.is_internal() {
            rhp_values::gc::possible_root(&old);
        }
        self.note_drop(&old);
    }

    /// Something released now may need its destructor (or a filtered
    /// stream its close) run.
    #[inline(always)]
    pub(crate) fn release_pending(&self) -> bool {
        self.destructibles.len() | self.filtered_streams as usize != 0
    }

    /// Drive execution, catching thrown exceptions and routing them through the
    /// exception table (per-frame handlers / finally), unwinding frames until a
    /// handler is found or the program's top frame is reached.
    pub(crate) fn run_loop(&mut self) -> Result<Value, Thrown> {
        loop {
            match self.run_frames() {
                Ok(v) => return Ok(v),
                Err(thrown) => {
                    self.drop_failed_cursor();
                    // An `exit` in a destructor run while unwinding ends the
                    // request like any other exit.
                    let mut r = if thrown.is_catchable() {
                        self.unwind(thrown, 0)
                    } else {
                        Err(thrown)
                    };
                    if let Err(t @ Thrown::Exit(_)) = r {
                        r = self.unwind_exit(t, 0, true);
                    }
                    let thrown = match r {
                        Ok(UnwindResult::Caught) => {
                            // Unwinding may have released objects (a builtin's
                            // temporaries): their destructors run before the handler.
                            if !self.destructibles.is_empty() {
                                self.dtor_check = true;
                            }
                            continue; // handler installed; re-enter
                        }
                        Ok(UnwindResult::Escaped(t)) => return Err(t), // uncaught
                        Err(t) if t.is_catchable() => return Err(t),
                        Err(t) => t,
                    };
                    // Exit / Unsupported: straight to the SAPI (keeping
                    // {main}'s globals for the shutdown sequence). A
                    // refusal raised by a builtin is located first.
                    let thrown = self.locate_unsupported(thrown);
                    self.forget_unmade(0);
                    self.stack.truncate(1);
                    if let Some(main) = self.stack.pop() {
                        self.finished_main = Some(main);
                    }
                    return Err(thrown);
                }
            }
        }
    }

    /// The interrupt flag was set before the instruction at `pc`: a
    /// max_execution_time timeout (raised where a jump lands or a user
    /// function starts) or queued async signals. True when the instruction
    /// is to be fetched again. Out of line to keep the dispatch loop small.
    #[cold]
    #[inline(never)]
    fn vm_interrupt(
        &mut self,
        top: usize,
        pc: usize,
        proto: &FunctionProto,
    ) -> Result<bool, Thrown> {
        // max_execution_time ran out (zend_timeout): the fatal error comes
        // where a jump lands or a user function starts.
        if builtins::zend::timeout::timed_out() {
            if !proto.is_internal() {
                let landed = match self.timeout_prev {
                    Some((d, p)) if d == top => pc != p + 1,
                    Some((d, _)) => d < top && pc == 0,
                    None => false,
                };
                let mut at_check = self.timeout_wait == Some((top, pc));
                if landed && !at_check {
                    match loop_body_start(&proto.code, pc) {
                        Some(body) if body != pc => {
                            self.timeout_wait = Some((top, body));
                        }
                        _ => at_check = true,
                    }
                }
                if at_check {
                    self.timeout_wait = None;
                    if let Some(msg) = builtins::zend::timeout::take_timed_out() {
                        self.timeout_prev = None;
                        // Located at this instruction (pc + 1, as when it
                        // runs).
                        self.stack[top].set_pc(pc + 1);
                        return Err(self.fatal_error_here(1, &rhp_values::text::bytes(&msg)));
                    }
                }
                self.timeout_prev = Some((top, pc));
            }
            return Ok(false);
        }
        // pcntl async signals (php's `EG(vm_interrupt)` check): a throwing
        // handler raises at this (not yet run) instruction; otherwise the
        // instruction then runs as usual.
        // A method that is C in php checks once, when it is done.
        if self.leaves_prelude(top, pc) == Some(false)
            || proto.is_internal() && !self.called_by_program(top)
        {
            return Ok(false);
        }
        // (It may come between the instructions of a compound assignment.)
        self.with_saved_cursor(Vm::dispatch_interrupt)?;
        self.stack[top].set_pc(pc);
        Ok(true)
    }

    /// The checks due before the instruction at `pc` of frame `top` runs,
    /// in php's order: a memory limit crossing or a due cycle collection,
    /// what the last instruction released, and the interrupt flag. True:
    /// fetch the instruction again (a check ran PHP code or moved the
    /// frame's pc).
    #[inline(never)]
    fn run_checks(&mut self, top: usize, pc: usize, proto: &FunctionProto) -> Result<bool, Thrown> {
        // The frame's pc is still `pc` here (oom_tick reports at it).
        if self.mem.tick() {
            self.with_saved_cursor(|vm| vm.oom_tick(top, pc))?;
        }
        if pc >= proto.code.len() {
            return Ok(false);
        }
        self.stack[top].set_pc(pc + 1);

        // Run destructors of objects the program has just released.
        if self.dtor_check | self.releases.any {
            // A filter that runs as its stream closes may release more, also
            // another filtered stream: that asks for a check of its own.
            let check = std::mem::take(&mut self.dtor_check);
            let mut again = false;
            if check && self.filtered_streams > 0 {
                // A filtered stream's last reference went away: its
                // filters run as it closes.
                if pc > 0 {
                    self.stack[top].set_pc(pc);
                }
                let r = self.with_saved_cursor(Vm::close_streams_or_destruct);
                again = self.dtor_check;
                self.dtor_check |= check;
                if r? {
                    // The filters are next.
                    self.stack[top].set_pc(pc);
                    return Ok(true);
                }
                self.stack[top].set_pc(pc + 1);
            }
            self.dtor_check |= check;
            if !self.destructibles.is_empty() {
                // Destructors belong to the releasing instruction: they
                // report its line and its try catches their exceptions.
                if pc > 0 {
                    self.stack[top].set_pc(pc);
                }
                let r = self.with_saved_cursor(Vm::collect_due);
                self.dtor_check |= again;
                r?;
                self.stack[top].set_pc(pc);
                return Ok(true);
            }
            self.dtor_check = again;
            // (Nothing to destruct: handles go back.)
            self.collect_put_off()?;
            self.releases.owed = false;
            if again {
                self.stack[top].set_pc(pc);
                return Ok(true);
            }
        }

        // pcntl async signals (php's `EG(vm_interrupt)` check): run queued
        // PHP signal handlers before the next instruction.
        if self.interrupt.load(Ordering::Relaxed) && self.vm_interrupt(top, pc, proto)? {
            return Ok(true);
        }
        self.stack[top].set_pc(pc);
        Ok(false)
    }

    pub(crate) fn run_frames(&mut self) -> Result<Value, Thrown> {
        // One turn of the outer loop per instruction that did more than
        // move scalars; the inner loop runs the others.
        //
        // THE RULE for the cached pointers `fp` (the running frame) and
        // `regs` (its register file): they are good from `load_frame!` until
        // the first use of `self` that can push or pop a frame, grow a
        // register file or run PHP code, which any `&mut self` method may.
        // So an arm uses them (`reg!`, `set!`, `jump!`) before it calls into
        // `self`, and after such a call only leaves by `continue 'frame` or
        // the end of the match, which load them again. Methods that only
        // store and release values do none of it (`call_target`,
        // `plain_answer`, `release_reg`, `free_tmp`, `note_drop`, `reg_set`):
        // after them an arm may go on with `stay!`. `continue 'next` is for
        // an arm that released nothing but scalars and strings; a plain
        // `continue` would mean the same, so every one names its loop. A
        // debug build compares the pointers with the real frame before every
        // instruction.
        //
        // A callback run by a builtin is a nested call of this function, so
        // the size of its native frame decides how deep those go (php's
        // stream_errors_operation_depth_limit.phpt needs 1010 levels in
        // 8 MB): what an arm does off its fast path belongs in a method of
        // its own that is not inlined.
        let mut top = self.stack.len() - 1;
        let mut fp: *mut Frame;
        let mut regs: *mut Value;
        macro_rules! load_frame {
            () => {{
                let f = &mut self.stack[top];
                regs = f.regs.as_mut_ptr();
                fp = f;
            }};
        }
        // What the frame runs, taken again only when an instruction pushed
        // or popped a frame (a call, a return). Within one instruction the
        // top frame changes only that way, since nested runs leave the stack
        // as they found it; an arm that pops a frame and pushes another
        // would leave the depth as it was, so none may do both.
        //
        // SAFETY: the frame holds its proto as long as it is on the stack,
        // and an arm that pops it (`do_return`) uses the proto no more. (The
        // frame may move, the proto doesn't.)
        let mut proto: &FunctionProto;
        let mut sites: *const std::cell::Cell<Site>;
        macro_rules! load_body {
            () => {
                load_frame!();
                proto = unsafe { &*Rc::as_ptr(&(*fp).proto) };
                sites = unsafe { (*fp).sites };
                if sites.is_null() {
                    sites = self.frame_sites(top);
                }
            };
        }
        #[allow(unused_assignments)] // (`regs`: the loop starts by loading it)
        {
            load_body!();
        }
        // What the inner loop polls: the interrupt flag, or a flag that is
        // always set while a memory limit crossing, a collection or a
        // release waits (see `run_checks`). An arm that may have made one of
        // those due looks again before the next instruction.
        // (Kept in memory: in a register, every instruction would spill it.)
        let poll = std::cell::Cell::new(self.interrupt);
        std::hint::black_box(&poll);
        // (Also what an instruction before a new turn asked for is worked out
        // again: the memory limit answers once.)
        macro_rules! load_poll {
            () => {
                poll.set(if self.mem.tick() | self.dtor_check | self.releases.any {
                    &CHECKS_DUE
                } else {
                    self.interrupt
                })
            };
        }
        macro_rules! poll_again {
            () => {
                #[cfg(debug_assertions)]
                self.debug_check_released();
                if self.mem.tick() | self.dtor_check | self.releases.any {
                    poll.set(&CHECKS_DUE);
                }
            };
        }
        // SAFETY (all of them): see THE RULE. The compiler numbers registers
        // below `num_registers`, the register file's length.
        macro_rules! reg {
            ($r:expr) => {{
                let r = $r as usize;
                debug_assert!(r < unsafe { (&(*fp).regs).len() });
                unsafe { &mut *regs.add(r) }
            }};
        }
        macro_rules! jump {
            ($t:expr) => {{
                let t = $t as usize;
                debug_assert!(t < proto.code.len());
                unsafe { (*fp).ip = proto.code.as_ptr().add(t) }
            }};
        }
        'frame: loop {
            if self.stack.len() != top + 1 {
                top = self.stack.len() - 1;
                load_body!();
            } else {
                load_frame!();
            }
            debug_assert!(
                std::ptr::eq(proto, Rc::as_ptr(&self.stack[top].proto))
                    && sites == self.stack[top].sites
            );
            // SAFETY: the compiler numbers a body's sites below `num_sites`.
            macro_rules! site {
                ($n:expr) => {{
                    debug_assert!($n < proto.num_sites);
                    unsafe { &*sites.add($n as usize) }
                }};
            }
            load_poll!();
            #[cfg(debug_assertions)]
            self.debug_check_released();
            'next: loop {
                debug_assert!(
                    std::ptr::eq(fp, &self.stack[self.stack.len() - 1])
                        && std::ptr::eq(regs, self.stack[top].regs.as_ptr())
                );
                // SAFETY: see `Frame::set_pc`.
                let ip = unsafe { (*fp).ip };
                if poll.get().load(Ordering::Relaxed) {
                    let pc = unsafe { (*fp).pc() };
                    if self.run_checks(top, pc, proto)? {
                        continue 'frame;
                    }
                    load_frame!();
                    load_poll!();
                }
                debug_assert!(proto.code.as_ptr_range().contains(&ip));
                unsafe { (*fp).ip = ip.add(1) };
                let instr = unsafe { &*ip };

                // The index of the instruction.
                macro_rules! at {
                    () => {
                        unsafe { ip.offset_from_unsigned(proto.code.as_ptr()) }
                    };
                }
                // Go on after an arm that released values and did nothing
                // else THE RULE is about.
                macro_rules! stay {
                    () => {{
                        poll_again!();
                        continue 'next;
                    }};
                }
                // Write a register and go on.
                macro_rules! set {
                    ($r:expr, $v:expr) => {{
                        let v = $v;
                        let slot = reg!($r);
                        if is_scalar(slot) {
                            // SAFETY: a scalar needs no drop.
                            unsafe { std::ptr::write(slot, v) };
                            continue 'next;
                        }
                        if let Value::Str(_) = slot {
                            *slot = v;
                            continue 'next;
                        }
                        self.release_reg(std::mem::replace(slot, v), $r < proto.num_cvs, proto);
                        stay!();
                    }};
                }
                // The instruction after the one at `$ip`, this one if not said.
                // (A body ends with a return.)
                macro_rules! next_instr {
                    () => {
                        next_instr!(ip)
                    };
                    ($ip:expr) => {{
                        debug_assert!(unsafe { $ip.add(1) } < proto.code.as_ptr_range().end);
                        unsafe { *$ip.add(1) }
                    }};
                }
                // Write the bool `$b` to a temporary and go on: through the
                // jump on it when that is next.
                macro_rules! test {
                    ($r:expr, $b:expr) => {
                        test_at!(ip, $r, $b)
                    };
                }
                // The same for the instruction at `$ip`.
                macro_rules! test_at {
                    ($ip:expr, $r:expr, $b:expr) => {{
                        let ip: *const Instr = $ip;
                        let b: bool = $b;
                        let slot = reg!($r);
                        if !is_scalar(slot) {
                            set!($r, Value::Bool(b));
                        }
                        // SAFETY: a scalar needs no drop.
                        unsafe { std::ptr::write(slot, Value::Bool(b)) };
                        let (on, target) = match next_instr!(ip) {
                            Instr::JmpFalse { cond, target } if cond == $r => (false, target),
                            Instr::JmpTrue { cond, target } if cond == $r => (true, target),
                            _ => continue 'next,
                        };
                        if b == on {
                            jump!(target);
                        } else {
                            // SAFETY: a jump is not the last instruction.
                            unsafe { (*fp).ip = ip.add(2) };
                        }
                        continue 'next;
                    }};
                }
                // `… === literal`, whose literal `$k` this instruction would load
                // into `$r`: both in one step. The literal's temporary is read
                // by the comparison alone, and so stays as it is.
                macro_rules! identical {
                    ($r:expr, $k:expr) => {
                        if let Instr::Cmp {
                            dst,
                            a,
                            b,
                            kind: kind @ (CmpKind::Identical | CmpKind::NotIdentical),
                            free,
                        } = next_instr!()
                        {
                            if b == $r && a != $r && self.pending_throw.is_none() {
                                if let Some(same) = identical_plain(free, reg!(a), $k) {
                                    // SAFETY: a body ends with a return.
                                    unsafe { (*fp).ip = ip.add(2) };
                                    let is = matches!(kind, CmpKind::Identical);
                                    test_at!(unsafe { ip.add(1) }, dst, same == is);
                                }
                            }
                        }
                    };
                }
                // A set declared property without hooks.
                macro_rules! fetch_prop {
                    ($dst:expr, $obj:expr, $name:expr, $site:expr) => {
                        let site = site!($site);
                        let scope = unsafe { (*fp).defining_class };
                        if let Some(v) = Self::fetch_at_site(reg!($obj), site, scope) {
                            if $obj < proto.num_cvs {
                                set_read!($dst, v);
                            }
                            let v = v.clone();
                            // (The object goes before the old value.)
                            self.free_tmp(top, proto.num_cvs, $obj);
                            self.reg_set(top, $dst, v);
                            stay!();
                        }
                        let name = &proto.names[$name as usize];
                        if let Some(v) = self.prop_fetch_cached(top, $obj, name, site) {
                            if $obj < proto.num_cvs {
                                set!($dst, v);
                            }
                            // (The object goes before the old value.)
                            self.free_tmp(top, proto.num_cvs, $obj);
                            self.reg_set(top, $dst, v);
                            stay!();
                        }
                    };
                }
                // Write `$v`, read in place, to `$dst`. When it is an array
                // that the next instructions only read an element of, that
                // one, and no copy of the array.
                macro_rules! set_read {
                    ($dst:expr, $v:expr) => {{
                        let (v, dst): (&Value, Reg) = ($v, $dst);
                        if let Value::Array(_) = v {
                            // SAFETY: the running frame's.
                            let read = unsafe { dims_in_place(v, dst, ip, regs, proto) };
                            if let Some((v, dst, at)) = read {
                                if let Some(set) =
                                    unsafe { isset_in_place(v, dst, at, regs, proto) }
                                {
                                    let test = unsafe { at.add(1) };
                                    unsafe { (*fp).ip = test.add(1) };
                                    test_at!(test, set.0, set.1);
                                }
                                unsafe { (*fp).ip = at.add(1) };
                                set!(dst, v.clone());
                            }
                        }
                        set!(dst, v.clone());
                    }};
                }
                // Two ints (behind references too) for which `$f` gives a result.
                macro_rules! ints {
                    ($dst:expr, $a:expr, $b:expr, $f:expr) => {
                        if let (Some(x), Some(y)) = (int_of(reg!($a)), int_of(reg!($b))) {
                            let f: fn(i64, i64) -> Option<i64> = $f;
                            if let Some(n) = f(x, y) {
                                set!($dst, Value::Int(n));
                            }
                        }
                    };
                }
                macro_rules! floats {
            ($dst:expr, $a:expr, $b:expr, $op:tt) => {
                if let (Value::Float(x), Value::Float(y)) = (&*reg!($a), &*reg!($b)) {
                    set!($dst, Value::Float(x $op y));
                }
            };
        }

                match *instr {
                    // -- the fast paths: scalars, and what needs no `self` --
                    Instr::Mov { dst, src } => {
                        let s = reg!(src);
                        if let Some(v) = plain_copy(s) {
                            set!(dst, v);
                        }
                        let v = self.reg_r(top, src)?;
                        self.reg_set(top, dst, v);
                    }
                    Instr::SendVar { dst, cv } => {
                        let v = match &*reg!(cv) {
                            Value::Ref(rc) => plain_copy(&rc.borrow()),
                            v => plain_copy(v),
                        };
                        if let Some(v) = v {
                            set!(dst, v);
                        }
                        self.send_undef_var(top, dst, cv)?;
                    }
                    Instr::MovTake { dst, src } => {
                        let s = reg!(src);
                        if !matches!(s, Value::Ref(_) | Value::Undef) {
                            // SAFETY: the value moves.
                            let v = unsafe { std::ptr::replace(s, Value::Null) };
                            set!(dst, v);
                        }
                        let v = self.take_temp(top, src);
                        self.reg_set(top, dst, v);
                    }
                    Instr::LoadConst { dst, k } => {
                        let k = &proto.consts[k as usize];
                        identical!(dst, k);
                        set!(dst, k.clone());
                    }
                    Instr::LoadNull { dst } => {
                        identical!(dst, &Value::Null);
                        set!(dst, Value::Null);
                    }
                    Instr::LoadBool { dst, b } => {
                        identical!(dst, &Value::Bool(b));
                        set!(dst, Value::Bool(b));
                    }
                    Instr::LoadInt { dst, n } => set!(dst, Value::Int(n)),
                    Instr::CheckCv { cv } => {
                        if !reg!(cv).is_undef() {
                            continue 'next;
                        }
                        self.undef_cv(top, cv)?;
                    }
                    Instr::MovIs { dst, src } => {
                        if let Some(v) = plain_copy(reg!(src)) {
                            set!(dst, v);
                        }
                        let v = match &self.stack[top].regs[src as usize] {
                            Value::Ref(rc) => rc.borrow().copy_slot(),
                            v => v.copy_slot(),
                        };
                        self.reg_set(top, dst, v);
                    }
                    Instr::Assign { cv, src } | Instr::AssignOp { cv, src } => {
                        if !matches!(reg!(cv), Value::Ref(_)) {
                            if let Instr::ClearTemps { from, to } = next_instr!() {
                                // The end of a statement: the temporary moves.
                                let s = reg!(src);
                                if (from..to).contains(&src)
                                    && !matches!(s, Value::Ref(_) | Value::Undef)
                                {
                                    // SAFETY: the value moves.
                                    let v = unsafe { std::ptr::replace(s, Value::Null) };
                                    let slot = reg!(cv);
                                    if to - from == 1 && !holds(slot) {
                                        // (Nothing is left to clear.)
                                        unsafe { (*fp).ip = ip.add(2) };
                                        if let Value::Str(_) = slot {
                                            *slot = v;
                                        } else {
                                            // SAFETY: a scalar needs no drop.
                                            unsafe { std::ptr::write(slot, v) };
                                        }
                                        continue 'next;
                                    }
                                    set!(cv, v);
                                }
                            }
                            if let Some(v) = plain_copy(reg!(src)) {
                                set!(cv, v);
                            }
                        }
                        let v = match self.reg_r_fast(top, src) {
                            Ok(v) => v,
                            Err(e) => return Err(self.assign_after_throw(top, cv, src, e)),
                        };
                        if self.typed_refs.is_empty()
                            || !matches!(self.stack[top].regs[cv as usize], Value::Ref(_))
                        {
                            if self.release_pending() {
                                // (The old value's destructor must find the
                                // new one held by the variable alone.)
                                self.clear_moved(top, proto, src);
                            }
                            self.cv_assign_fast(top, cv, v);
                        } else {
                            self.assign_maybe_typed(top, cv, src, v)?;
                        }
                    }

                    // Int operands that don't overflow: what ops::add/sub/mul
                    // return for them.
                    Instr::Add { dst, a, b } => {
                        ints!(dst, a, b, |x, y| x.checked_add(y));
                        floats!(dst, a, b, +);
                        self.bin(top, dst, a, b, Op::Add, ops::add)?
                    }
                    Instr::Sub { dst, a, b } => {
                        ints!(dst, a, b, |x, y| x.checked_sub(y));
                        floats!(dst, a, b, -);
                        self.bin(top, dst, a, b, Op::Sub, ops::sub)?
                    }
                    Instr::Mul { dst, a, b } => {
                        ints!(dst, a, b, |x, y| x.checked_mul(y));
                        floats!(dst, a, b, *);
                        self.bin(top, dst, a, b, Op::Mul, ops::mul)?
                    }
                    Instr::Mod { dst, a, b } => {
                        ints!(dst, a, b, |x, y| (y != 0 && y != -1).then(|| x % y));
                        self.bin_inf(top, dst, a, b, Op::Mod)?
                    }
                    // Int operands (shift counts 0..63): what ops::bitwise
                    // returns for them.
                    Instr::BitAnd { dst, a, b } => {
                        ints!(dst, a, b, |x, y| Some(x & y));
                        self.bin_inf(top, dst, a, b, Op::BitAnd)?
                    }
                    Instr::BitOr { dst, a, b } => {
                        ints!(dst, a, b, |x, y| Some(x | y));
                        self.bin_inf(top, dst, a, b, Op::BitOr)?
                    }
                    Instr::BitXor { dst, a, b } => {
                        ints!(dst, a, b, |x, y| Some(x ^ y));
                        self.bin_inf(top, dst, a, b, Op::BitXor)?
                    }
                    Instr::Shl { dst, a, b } => {
                        ints!(dst, a, b, |x, y| (0..64)
                            .contains(&y)
                            .then(|| x.wrapping_shl(y as u32)));
                        self.bin_inf(top, dst, a, b, Op::Shl)?
                    }
                    Instr::Shr { dst, a, b } => {
                        ints!(dst, a, b, |x, y| (0..64).contains(&y).then(|| x >> y));
                        self.bin_inf(top, dst, a, b, Op::Shr)?
                    }
                    Instr::IncDec {
                        dst,
                        cv,
                        pre,
                        delta,
                    } => {
                        // An int that doesn't overflow: inc_dec_value's result,
                        // written in place (through a reference too).
                        if let Some(old) = int_in_place(reg!(cv), delta as i64) {
                            set!(dst, Value::Int(old + if pre { delta as i64 } else { 0 }));
                        }
                        self.inc_dec_slow(top, dst, cv, pre, delta)?;
                    }
                    Instr::Cmp {
                        dst,
                        a,
                        b,
                        kind,
                        free,
                    } => {
                        // (compare_values raises a waiting pending_throw.)
                        if self.pending_throw.is_none() {
                            let (x, y) = (&*reg!(a), &*reg!(b));
                            if let (Value::Int(x), Value::Int(y)) = (x, y) {
                                if !matches!(kind, CmpKind::Spaceship) {
                                    // (`holds`, in as few steps as it takes.)
                                    let ord = match x == y {
                                        true => 2,
                                        false if x < y => 1,
                                        false => 4,
                                    };
                                    debug_assert!(kind.holds(x.cmp(y)) == (kind as u8 & ord != 0));
                                    test!(dst, kind as u8 & ord != 0);
                                }
                            }
                            if let (Some(x), Some(y)) = (int_of(x), int_of(y)) {
                                if let CmpKind::Spaceship = kind {
                                    set!(dst, Value::Int(x.cmp(&y) as i64));
                                }
                                test!(dst, kind.holds(x.cmp(&y)));
                            }
                            if let CmpKind::Identical | CmpKind::NotIdentical = kind {
                                if let Some(same) = identical_plain(free, x, y) {
                                    test!(dst, same == matches!(kind, CmpKind::Identical));
                                }
                            } else if let Some(b) = cmp_plain(kind, x, y) {
                                test!(dst, b);
                            }
                        }
                        let greater = matches!(kind, CmpKind::Gt | CmpKind::Ge);
                        let (x, y) = if greater {
                            self.greater_operands(top, a, b)?
                        } else {
                            (self.reg_r(top, a)?, self.reg_r(top, b)?)
                        };
                        let r = self.eval_cmp(kind, &x, &y)?;
                        if free {
                            drop((x, y));
                            // (`b` first there, too.)
                            let (first, second) = if greater { (b, a) } else { (a, b) };
                            self.free_tmp(top, proto.num_cvs, first);
                            self.free_tmp(top, proto.num_cvs, second);
                        }
                        self.reg_set(top, dst, r);
                    }
                    Instr::Jmp { target } => {
                        jump!(target);
                        continue 'next;
                    }
                    Instr::JmpTrue { cond, target } => {
                        if let Some(c) = plain_truth(reg!(cond)) {
                            if c {
                                jump!(target);
                            }
                            continue 'next;
                        }
                        let c = self.reg_r(top, cond)?;
                        if self.truthy(&c)? {
                            self.stack[top].set_pc(target as usize);
                        }
                        drop(c);
                        self.free_tmp(top, proto.num_cvs, cond);
                    }
                    Instr::JmpFalse { cond, target } => {
                        if let Some(c) = plain_truth(reg!(cond)) {
                            if !c {
                                jump!(target);
                            }
                            continue 'next;
                        }
                        let c = self.reg_r(top, cond)?;
                        if !self.truthy(&c)? {
                            self.stack[top].set_pc(target as usize);
                        }
                        drop(c);
                        self.free_tmp(top, proto.num_cvs, cond);
                    }
                    Instr::JmpNull { src, target } => {
                        if is_null(reg!(src)) {
                            jump!(target);
                        }
                        continue 'next;
                    }
                    Instr::JmpNotNull { src, target } => {
                        if !is_null(reg!(src)) {
                            jump!(target);
                        }
                        continue 'next;
                    }
                    Instr::ClearTemps { from, to } => {
                        for r in from..to {
                            let slot = reg!(r);
                            if !is_scalar(slot) {
                                if let Value::Str(_) = slot {
                                    *slot = Value::Null;
                                    continue;
                                }
                                self.clear_temps_slow(top, r, to);
                                stay!();
                            }
                            // SAFETY: a scalar needs no drop.
                            unsafe { std::ptr::write(slot, Value::Null) };
                        }
                        continue 'next;
                    }
                    Instr::PassArg { dst, src } => {
                        // the temporary moves into the window
                        let s = reg!(src);
                        let v = if src >= proto.num_cvs {
                            std::mem::replace(s, Value::Null)
                        } else {
                            s.clone()
                        };
                        set!(dst, v);
                    }
                    Instr::Nop => {}
                    Instr::Ticks { n } => {
                        self.ticks_count += 1;
                        if self.ticks_count >= n {
                            self.ticks_count = 0;
                            builtins::run_tick_functions(self)?;
                        }
                    }
                    Instr::UnsetCv { cv } => self.unset_cv(top, cv),

                    Instr::Div { dst, a, b } => self.bin(top, dst, a, b, Op::Div, ops::div)?,
                    Instr::Pow { dst, a, b } => {
                        let (x, y) = self.bin_operands(top, dst, a, b)?;
                        let v = match self.pow_op(&x, &y) {
                            Ok(v) => v,
                            Err(e) => return Err(self.compound_failed(top, dst, a, e)),
                        };
                        drop((x, y));
                        self.free_bin_operands(top, dst, a, b, v)?;
                    }
                    Instr::Concat { dst, a, b } => {
                        // SAFETY: the running frame's.
                        if unsafe { self.append_direct(regs, ip, [dst, a, b]) } {
                            unsafe { (*fp).ip = ip.add(2) };
                            stay!();
                        }
                        if let Some(n) =
                            unsafe { self.concat_direct(top, proto, regs, ip, [dst, a, b]) }
                        {
                            unsafe { (*fp).ip = ip.add(n) };
                            stay!();
                        }
                        if self.concat_in_place(top, &proto.code, at!(), proto.num_cvs, dst, a, b) {
                            continue 'frame;
                        }
                        if let (Value::Str(_) | Value::Int(_), Value::Str(_) | Value::Int(_)) =
                            (&*reg!(a), &*reg!(b))
                        {
                            let v = ops::concat(reg!(a), reg!(b));
                            if matches!((&*reg!(a), &*reg!(b)), (Value::Str(_), Value::Str(_))) {
                                crate::memory::note_own_char(proto, at!(), [dst, a, b], &v);
                            }
                            self.reg_set(top, dst, v);
                            continue 'frame;
                        }
                        let (mut x, y) = self.bin_operands(top, dst, a, b)?;
                        let slow = |v: &Value| match v {
                            Value::Object(_) | Value::Array(_) | Value::Closure(_) => true,
                            Value::Float(f) => f.is_nan(),
                            _ => false,
                        };
                        if slow(&x) || slow(&y) {
                            let v = match self.concat_or_append(top, (dst, a), &mut x, &y) {
                                Ok(v) => v,
                                Err(e) => return Err(self.compound_failed(top, dst, a, e)),
                            };
                            drop((x, y));
                            self.free_bin_operands(top, dst, a, b, v)?;
                        } else {
                            let v = ops::concat(&x, &y);
                            if matches!((&x, &y), (Value::Str(_), Value::Str(_))) {
                                crate::memory::note_own_char(proto, at!(), [dst, a, b], &v);
                            }
                            self.reg_set(top, dst, v);
                        }
                    }

                    Instr::Neg { dst, a } => {
                        let v = self.reg_r(top, a)?;
                        let r = match v {
                            Value::Int(n) if n != i64::MIN => Value::Int(-n),
                            Value::Float(f) => Value::Float(-f),
                            // php compiles `-$x` to `$x * -1`.
                            _ => {
                                let r = self.bin_slow(Op::Mul, ops::mul, &v, &Value::Int(-1))?;
                                drop(v);
                                self.free_tmp(top, proto.num_cvs, a);
                                r
                            }
                        };
                        self.reg_set(top, dst, r);
                    }
                    Instr::BitNot { dst, a } => {
                        let v = self.reg_r(top, a)?;
                        let r = match v {
                            Value::Int(n) => Value::Int(!n),
                            _ => {
                                let r = self.bitwise_not_slow(&v)?;
                                drop(v);
                                self.free_tmp(top, proto.num_cvs, a);
                                r
                            }
                        };
                        self.reg_set(top, dst, r);
                    }
                    Instr::Not { dst, a } => {
                        if let Some(b) = plain_truth(reg!(a)) {
                            test!(dst, !b);
                        }
                        let v = self.reg_r(top, a)?;
                        let b = self.truthy(&v)?;
                        drop(v);
                        self.free_tmp(top, proto.num_cvs, a);
                        self.reg_set(top, dst, Value::Bool(!b));
                    }

                    Instr::CastInt { dst, a } => {
                        let v = self.reg_r(top, a)?;
                        // zval_get_long: an object's cast_object (curl handles:
                        // the id), else a warning.
                        let n = match v {
                            Value::Object(_) | Value::Closure(_) => {
                                match builtins::zend::object_handlers::object_to_number(
                                    self,
                                    &v,
                                    CastTarget::Int,
                                )? {
                                    Some(n) => conv::to_int(&n),
                                    None => conv::to_int(&v),
                                }
                            }
                            Value::Float(f) => self.dval_to_lval(f)?,
                            _ => conv::to_int(&v),
                        };
                        drop(v);
                        self.free_tmp(top, proto.num_cvs, a);
                        self.reg_set(top, dst, Value::Int(n));
                    }
                    Instr::CastFloat { dst, a } => {
                        let v = self.reg_r(top, a)?;
                        let f = match v {
                            Value::Object(_) | Value::Closure(_) => {
                                match builtins::zend::object_handlers::object_to_number(
                                    self,
                                    &v,
                                    CastTarget::Float,
                                )? {
                                    Some(f) => conv::to_float(&f),
                                    None => conv::to_float(&v),
                                }
                            }
                            _ => conv::to_float(&v),
                        };
                        drop(v);
                        self.free_tmp(top, proto.num_cvs, a);
                        self.reg_set(top, dst, Value::Float(f));
                    }
                    Instr::CastString { dst, a } => {
                        let v = self.reg_r(top, a)?;
                        let s = match &v {
                            // The string itself, as php's zval_get_string copies it.
                            Value::Str(s) => Value::Str(s.clone()),
                            Value::Int(n) => Value::Str(conv::int_str(*n)),
                            v => Value::str(self.to_string_vm(v)?),
                        };
                        drop(v);
                        self.free_tmp(top, proto.num_cvs, a);
                        self.reg_set(top, dst, s);
                    }
                    Instr::CastBool { dst, a } => {
                        let v = self.reg_r(top, a)?;
                        let b = self.truthy(&v)?;
                        drop(v);
                        self.free_tmp(top, proto.num_cvs, a);
                        self.reg_set(top, dst, Value::Bool(b));
                    }
                    Instr::CastArray { dst, a } => {
                        let v = self.reg_r(top, a)?;
                        let out = match v {
                            // get_properties_for(ARRAY_CAST): an internal class's
                            // view (an ArrayObject's storage).
                            Value::Object(h) => {
                                let purpose =
                                    builtins::zend::object_handlers::PropPurpose::ArrayCast;
                                match builtins::zend::object_handlers::properties_for(
                                    self, &h, purpose,
                                )? {
                                    Some(a) => Value::Array(a),
                                    None => self.object_cast_array(&h),
                                }
                            }
                            Value::Float(f) if f.is_nan() => {
                                self.nan_warning("array")?;
                                cast_to_array(v)
                            }
                            _ => cast_to_array(v),
                        };
                        self.free_tmp(top, proto.num_cvs, a);
                        self.reg_set(top, dst, out);
                    }
                    Instr::CastObject { dst, a } => {
                        let v = self.reg_r(top, a)?;
                        if let Value::Float(f) = v {
                            if f.is_nan() {
                                self.nan_warning("object")?;
                            }
                        }
                        let obj = self.cast_to_object(v);
                        self.free_tmp(top, proto.num_cvs, a);
                        self.reg_set(top, dst, obj);
                    }

                    Instr::BeginSilence => self.begin_silence(),
                    Instr::EndSilence => self.end_silence(),

                    Instr::Echo { src } => {
                        let v = self.reg_r(top, src)?;
                        self.echo_value(&v)?;
                        drop(v);
                        self.free_tmp(top, proto.num_cvs, src);
                    }
                    Instr::EchoConst { k } => {
                        self.echo_value(&proto.consts[k as usize])?;
                    }
                    Instr::Print { dst, src } => {
                        let v = self.reg_r(top, src)?;
                        self.echo_value(&v)?;
                        drop(v);
                        self.free_tmp(top, proto.num_cvs, src);
                        self.reg_set(top, dst, Value::Int(1));
                    }

                    Instr::JmpIfArg { index, target } => {
                        let f = &self.stack[top];
                        if f.passed(index as usize) {
                            self.stack[top].set_pc(target as usize);
                        }
                        continue 'next;
                    }
                    Instr::RecvInitCheck { index } => self.recv_init_check(top, index)?,
                    Instr::RecvInitCached { index, target } => {
                        self.recv_init_cached(top, index, target)
                    }
                    Instr::RecvInitStore { index, strings } => {
                        self.recv_init_store(top, index, strings)
                    }
                    Instr::AssertCheck { dst, target } => {
                        if builtins::zend::assertions() <= 0 {
                            self.reg_set(top, dst, Value::Bool(true));
                            self.stack[top].set_pc(target as usize);
                        }
                    }

                    Instr::NewArray { dst, cap } => {
                        // ZEND_INIT_ARRAY: sized for the literal's elements.
                        let a = rhp_values::PhpArray::with_capacity(cap as usize);
                        self.reg_set(top, dst, Value::Array(a));
                    }
                    Instr::ArrMake {
                        dst,
                        base,
                        n,
                        shape,
                    } => {
                        debug_assert!((base + n) as usize <= self.stack[top].regs.len());
                        // SAFETY: registers of the running frame.
                        let vals = unsafe {
                            std::slice::from_raw_parts_mut(regs.add(base as usize), n as usize)
                        };
                        debug_assert!(!vals
                            .iter()
                            .any(|v| matches!(v, Value::Ref(_) | Value::Undef)));
                        let a = if shape == rhp_bytecode::NO_SHAPE {
                            rhp_values::PhpArray::list_of_moved(vals)
                        } else if let Value::Array(keys) = &proto.consts[shape as usize] {
                            keys.with_moved(vals)
                        } else {
                            unreachable!("a shape is an array")
                        };
                        let slot = reg!(dst);
                        if is_scalar(slot) {
                            // SAFETY: a scalar needs no drop.
                            unsafe { std::ptr::write(slot, Value::Array(a)) };
                            // (It may have crossed the memory limit.)
                            stay!();
                        }
                        self.reg_set(top, dst, Value::Array(a));
                    }
                    Instr::ArrPush { arr, val } => {
                        if let v @ (Value::Int(_) | Value::Str(_)) = &*reg!(val) {
                            let v = v.clone();
                            if let Value::Array(a) = reg!(arr) {
                                if !a.try_push(v) {
                                    return Err(crate::lvalue::cannot_add_element());
                                }
                            }
                            continue 'next;
                        }
                        let v = self.elem_operand(top, proto, val)?;
                        if let Value::Array(a) = &mut self.stack[top].regs[arr as usize] {
                            if !a.try_push(v) {
                                return Err(crate::lvalue::cannot_add_element());
                            }
                        }
                    }
                    // ZEND_ADD_ARRAY_ELEMENT reads the value, then the key (an
                    // undefined variable is "" without the null deprecation).
                    Instr::ArrSet { arr, key, val } => {
                        let k = match &*reg!(key) {
                            Value::Int(n) => Some(ArrayKey::Int(*n)),
                            Value::Str(s) => Some(ArrayKey::from_php_str(s)),
                            _ => None,
                        };
                        let v = match reg!(val) {
                            Value::Undef | Value::Ref(_) => None,
                            v @ (Value::Object(_) | Value::Array(_) | Value::Closure(_))
                                if val >= proto.num_cvs =>
                            {
                                // (As `elem_operand`.)
                                k.is_some().then(|| std::mem::replace(v, Value::Null))
                            }
                            v => Some(v.clone()),
                        };
                        if let (Some(k), Some(v), Value::Array(a)) = (k, v, reg!(arr)) {
                            // (A key the literal repeats.)
                            let old = std::mem::replace(a.make_mut().get_or_insert_mut(k), v);
                            if !is_scalar(&old) {
                                self.note_drop(&old);
                            }
                            stay!();
                        }
                        let v = self.elem_operand(top, proto, val)?;
                        let key = if self.stack[top].regs[key as usize].is_undef() {
                            self.reg_r(top, key)?;
                            ArrayKey::from_bytes(b"")
                        } else {
                            let k = self.reg_get(top, key);
                            match self.init_array_key(&k) {
                                Ok(k) => k,
                                Err(t) => {
                                    self.note_drop(&v);
                                    return Err(t);
                                }
                            }
                        };
                        if let Value::Array(a) = &mut self.stack[top].regs[arr as usize] {
                            // (A key the literal repeats.)
                            if let Some(old) = a.make_mut().insert(key, v) {
                                self.note_drop(&old);
                            }
                        }
                    }
                    Instr::ArrPushRef { arr, val } => {
                        let v = self.ref_operand(top, proto, val);
                        if let Value::Array(a) = &mut self.stack[top].regs[arr as usize] {
                            if !a.try_push(v) {
                                return Err(crate::lvalue::cannot_add_element());
                            }
                        }
                    }
                    Instr::ArrSetRef { arr, key, val } => {
                        let k = self.reg_r(top, key)?;
                        let v = self.ref_operand(top, proto, val);
                        let key = self.init_array_key(&k)?;
                        if let Value::Array(a) = &mut self.stack[top].regs[arr as usize] {
                            // (A key the literal repeats.)
                            if let Some(old) = a.make_mut().insert(key, v) {
                                self.note_drop(&old);
                            }
                        }
                    }
                    Instr::ArrSpread { arr, src } => {
                        let undef = match &*reg!(src) {
                            Value::Undef => true,
                            Value::Ref(rc) => rc.borrow().is_undef(),
                            _ => false,
                        };
                        if undef && src < proto.num_cvs {
                            let e = Thrown::error(
                                "Error",
                                "Only arrays and Traversables can be unpacked, null given",
                            );
                            return Err(match self.undef_cv(top, src) {
                                Ok(_) => e,
                                Err(first) => self.go_on(first, |_| Err(e)),
                            });
                        }
                        let entries = self.unpack_entries(top, src, false, &mut |_, _| Ok(()))?;
                        let noted = self.release_pending();
                        let mut replaced = Vec::new();
                        if let Value::Array(a) = &mut self.stack[top].regs[arr as usize] {
                            for (k, iv) in entries {
                                match k {
                                    ArrayKey::Int(_) => {
                                        if !a.try_push(iv) {
                                            return Err(crate::lvalue::cannot_add_element());
                                        }
                                    }
                                    ArrayKey::Str(_) => {
                                        let old = a.make_mut().insert(k, iv);
                                        if noted {
                                            replaced.extend(old);
                                        }
                                    }
                                }
                            }
                        }
                        if !replaced.is_empty() {
                            self.note_drops(replaced.iter());
                        }
                        self.free_tmp(top, proto.num_cvs, src);
                    }
                    Instr::ArgSpreadRef { arr, src, sig } => {
                        self.arg_spread_ref(top, proto, arr, src, sig)?;
                        self.free_tmp(top, proto.num_cvs, src);
                    }
                    Instr::ArgSpreadRefDyn { arr, src, callee } => {
                        self.arg_spread_ref_dyn(top, arr, src, callee)?;
                        self.free_tmp(top, proto.num_cvs, src);
                    }
                    Instr::ArgSpread { arr, src } => {
                        let entries = self.unpack_entries(top, src, true, &mut |_, _| Ok(()))?;
                        let Value::Array(mut a) =
                            std::mem::replace(&mut self.stack[top].regs[arr as usize], Value::Null)
                        else {
                            unreachable!("ArgSpread target is the argument array")
                        };
                        for (k, iv) in entries {
                            match k {
                                ArrayKey::Int(_) => a.push(iv),
                                ArrayKey::Str(s) => {
                                    let key = ArrayKey::Str(s.clone());
                                    if a.get(&key).is_some() {
                                        return Err(Thrown::error(
                                            "Error",
                                            format!(
                                                "Named parameter ${} overwrites previous argument",
                                                lossless(s.as_bytes())
                                            ),
                                        ));
                                    }
                                    a.insert(key, iv);
                                }
                            }
                        }
                        self.stack[top].regs[arr as usize] = Value::Array(a);
                        self.free_tmp(top, proto.num_cvs, src);
                    }

                    Instr::Call {
                        dst,
                        name,
                        base,
                        argc,
                        fallback,
                        flags,
                        site,
                    } => match self.call_target(top, site!(site), proto, name, fallback)? {
                        CallTarget::User(t, discard) => {
                            let call = CallRegs { dst, base, argc };
                            // SAFETY: `fp` is the running frame: finding the
                            // target pushed none.
                            if unsafe { self.enter_direct(fp, t, This::None, None, call, discard) }
                            {
                                continue 'frame;
                            }
                            // User function: push a frame (args bound to its CVs).
                            self.enter_known(top, t, call)?;
                        }
                        CallTarget::Builtin(t) => {
                            // (A window below the temporaries would hold
                            // variables.)
                            if let Some(d) = t.on_window.as_ref().filter(|_| base >= proto.num_cvs)
                            {
                                // SAFETY: finding the target ran nothing.
                                // The compiler numbers `argc` registers from
                                // `base`.
                                let w = unsafe { regs.add(base as usize) };
                                if let Some(v) = unsafe { self.plain_answer(d, w) } {
                                    // (Nor did that.)
                                    set!(dst, v);
                                }
                                if d.is_key_exists() {
                                    if let Some(v) = unsafe { self.key_exists_answer(w) } {
                                        set!(dst, v);
                                    }
                                }
                                if let Some(r) = unsafe { self.call_on_window(top, d, w) } {
                                    self.reg_set(top, dst, r?);
                                    continue 'frame;
                                }
                            }
                            let &BuiltinTarget {
                                b: builtin, sig, ..
                            } = t;
                            if flags.contains(CallFlags::USER_CALL)
                                && flags.contains(CallFlags::INLINE)
                                && self.enter_user_call(
                                    top,
                                    argc == 2 && builtin.name == "call_user_func_array",
                                    CallRegs { dst, base, argc },
                                    flags,
                                )?
                            {
                                continue 'frame;
                            }
                            let inline = flags.contains(CallFlags::INLINE);
                            let icall = flags.contains(CallFlags::ICALL);
                            self.cuf_caller = flags
                                .contains(CallFlags::USER_CALL)
                                .then(|| self.caller_strict());
                            self.cuf_direct = flags.contains(CallFlags::CT_BOUND);
                            self.cuf_checked = flags.contains(CallFlags::CHECKED);
                            if flags.contains(CallFlags::RESULT_UNUSED) {
                                self.unused_call_depth = self.stack.len();
                            }
                            let out =
                                self.call_builtin(top, builtin, sig, base, argc, inline, icall);
                            self.cuf_caller = None;
                            self.cuf_direct = false;
                            self.cuf_checked = false;
                            self.cuf_args = None;
                            self.unused_call_depth = usize::MAX;
                            let out = out?;
                            self.reg_set(top, dst, out);
                        }
                    },

                    Instr::MakeClosure {
                        dst,
                        fnidx,
                        base,
                        ncaptures,
                    } => {
                        self.make_closure(top, dst, fnidx, base, ncaptures)?;
                    }
                    Instr::BindGlobal { cv, name } => {
                        let gname = proto.names[name as usize].clone();
                        let cell = self.global_cell(gname.as_bytes());
                        cell_define(&cell);
                        if !self.ref_globals.contains(gname.as_bytes()) {
                            self.ref_globals.insert(gname.as_bytes().to_vec());
                        }
                        self.rebind_cv(top, cv, Value::Ref(cell));
                    }
                    Instr::BindGlobalDyn { name } => self.bind_global_dyn(top, name)?,
                    Instr::BindStatic { cv, name, init } => {
                        self.bind_static(top, proto, cv, name, init);
                    }
                    Instr::BindStaticOrJmp { cv, name, target } => {
                        if self.stack[top].closure.is_some() {
                            if self.bind_closure_static(top, cv, &proto.names[name as usize], None)
                            {
                                self.stack[top].set_pc(target as usize);
                            }
                            continue 'frame;
                        }
                        let sname = proto.names[name as usize].as_bytes().to_vec();
                        let key = self.static_key(top, proto, sname);
                        if let Some(c) = self.static_table(top).get(&key) {
                            let cell = c.clone();
                            self.rebind_cv(top, cv, Value::Ref(cell));
                            self.sync_global_cv(top, cv);
                            self.stack[top].set_pc(target as usize);
                        }
                    }
                    Instr::BindStaticInit { cv, name, src } => {
                        let v = self.reg_r(top, src)?;
                        if self.stack[top].closure.is_some() {
                            self.bind_closure_static(top, cv, &proto.names[name as usize], Some(v));
                            continue 'frame;
                        }
                        let sname = proto.names[name as usize].as_bytes().to_vec();
                        let key = self.static_key(top, proto, sname);
                        let cell = self
                            .static_table(top)
                            .entry(key)
                            .or_insert_with(|| Rc::new(RefCell::new(v)))
                            .clone();
                        self.rebind_cv(top, cv, Value::Ref(cell));
                        self.sync_global_cv(top, cv);
                    }
                    Instr::DeclareConst { name, src } => {
                        let cname = proto.names[name as usize].as_bytes();
                        let key = builtins::zend::builtin_functions::const_key(cname);
                        let v = self.reg_get(top, src);
                        self.const_name_deprecation(&key);
                        if self.const_taken(&key) {
                            let msg =
                                builtins::zend::builtin_functions::const_redefined_message(cname);
                            self.diag(builtins::E_WARNING, &msg)?;
                        } else {
                            self.const_insert(key.into_owned(), v);
                            self.note_user_const(cname);
                        }
                        if let Some(t) = self.pending_throw.take() {
                            return Err(t);
                        }
                    }
                    Instr::DeclareAttrConst { name, src, attrs } => {
                        let cname = proto.names[name as usize].as_bytes();
                        let key = builtins::zend::builtin_functions::const_key(cname);
                        let v = self.reg_get(top, src);
                        self.const_name_deprecation(&key);
                        if self.const_taken(&key) {
                            let msg =
                                builtins::zend::builtin_functions::const_redefined_message(cname);
                            self.diag(builtins::E_WARNING, &msg)?;
                        } else {
                            let unit = self.stack[top].unit;
                            self.const_attrs.insert(
                                key.to_vec(),
                                crate::attributes::ConstAttrs {
                                    name: proto.names[name as usize].clone(),
                                    attrs: proto.const_attrs[attrs as usize].clone(),
                                    unit,
                                },
                            );
                            self.const_insert(key.into_owned(), v);
                            self.note_user_const(cname);
                        }
                        if let Some(t) = self.pending_throw.take() {
                            return Err(t);
                        }
                    }
                    Instr::MakeFcc {
                        dst,
                        callee,
                        ns_name,
                        const_expr,
                        static_call,
                        by_name,
                    } => {
                        self.make_fcc(
                            top,
                            proto,
                            dst,
                            callee,
                            ns_name,
                            const_expr,
                            static_call,
                            by_name,
                        )?;
                    }
                    Instr::InitPartial {
                        dst,
                        callee,
                        ns_name,
                        const_expr,
                        static_call,
                    } => {
                        self.init_partial(
                            top,
                            proto,
                            dst,
                            callee,
                            ns_name,
                            const_expr,
                            static_call,
                        )?;
                    }
                    Instr::MakePartial {
                        dst,
                        func,
                        args,
                        desc,
                    } => {
                        let keep = self.stack[top].proto.clone();
                        self.make_partial(top, &keep, dst, func, args, desc)?;
                    }
                    Instr::SendPartial {
                        func,
                        args,
                        desc,
                        idx,
                    } => {
                        self.send_partial(top, proto, (func, args), desc, idx)?;
                    }
                    Instr::InitMethodPair { obj, name } => {
                        self.init_method_pair(top, obj, name)?;
                    }
                    Instr::InitUserCall { callee, name } => {
                        let c = self.reg_get(top, callee);
                        self.init_user_call(&c, &proto.names[name as usize])?;
                    }
                    Instr::FreeCallee { callee } => {
                        if self.release_pending() {
                            self.free_callee(top, callee);
                            continue 'frame;
                        }
                    }
                    Instr::SliceArgs {
                        callee,
                        dst,
                        arr,
                        len,
                        skip,
                    } => {
                        self.slice_args(top, dst, (arr, len), skip, callee)?;
                    }
                    Instr::PartialDefault { dst, idx } => {
                        let v = self.partial_default(top, idx)?;
                        self.reg_set(top, dst, v);
                    }
                    Instr::CallDyn {
                        dst,
                        callee,
                        base,
                        argc,
                    } => {
                        self.call_dyn(top, dst, callee, base, argc)?;
                    }
                    Instr::InitCall {
                        name,
                        fallback,
                        site,
                    } => {
                        if site!(site).get().is_empty() {
                            self.callee_exists(proto, name, fallback, name)?;
                            site!(site).set(Site::checked());
                        }
                    }
                    Instr::InitMethod { obj, name, site } => {
                        let site = site!(site);
                        let known = match &*reg!(obj) {
                            Value::Object(h) => {
                                let cls = h.borrow().class;
                                Self::method_target(site, unsafe { &*fp }, cls).is_some()
                            }
                            _ => false,
                        };
                        if known {
                            stay!();
                        }
                        self.init_method(top, obj, name, site)?;
                    }
                    Instr::InitMethodDyn { obj, name } => {
                        self.init_method_dyn(top, obj, name)?;
                    }
                    Instr::InitStatic { class, name, site } => {
                        if Self::static_target(site!(site), unsafe { &*fp }, class).is_some() {
                            stay!();
                        }
                        let key = &proto.names[name as usize];
                        let ctor = key.as_bytes().eq_ignore_ascii_case(b"__construct");
                        self.init_static(top, class, key, ctor)?;
                    }
                    Instr::InitStaticDyn { class, name } => {
                        self.check_class_operand(top, class)?;
                        let mname = PhpStr::from_bytes(dyn_method_name(&self.reg_r(top, name)?)?);
                        self.init_static(top, class, &mname, false)?;
                    }
                    Instr::InitDynCall { callee } => {
                        let closure = match &self.stack[top].regs[callee as usize] {
                            Value::Closure(_) => true,
                            Value::Ref(r) => matches!(*r.borrow(), Value::Closure(_)),
                            _ => false,
                        };
                        if !closure {
                            self.init_dyn_call(top, callee)?;
                        }
                    }
                    Instr::CallDynV { dst, callee, args } => {
                        let c = self.reg_r(top, callee)?;
                        let arr = self.take_args(top, args);
                        let (argvec, named) = self.split_call_args(arr)?;
                        let strict = self.caller_strict();
                        self.dyn_call = true;
                        let out =
                            rhp_values::stack::deep_ahead(crate::calls::USER_CALL_SHARE, || {
                                self.call_named(&c, argvec, named, Some(strict))
                            });
                        self.dyn_call = false;
                        let out = out?;
                        self.reg_set(top, dst, out);
                    }

                    // -- array element read --
                    Instr::DimFetch { dst, arr, key } => {
                        if arr < proto.num_cvs {
                            if let Some(Some(v)) = elem_ref(reg!(arr), reg!(key)) {
                                set_read!(dst, v);
                            }
                        }
                        self.dim_fetch(top, dst, arr, key)?;
                    }
                    Instr::DimFetchK { dst, arr, key, k } => {
                        let k = &proto.consts[k as usize];
                        if arr < proto.num_cvs && !holds(reg!(key)) {
                            if let Some(Some(v)) = elem_ref(reg!(arr), k) {
                                set_read!(dst, v);
                            }
                        }
                        self.dim_fetch_const(top, (dst, arr, key), k)?;
                    }
                    Instr::DimFetchIsK { dst, arr, key, k } => {
                        let k = &proto.consts[k as usize];
                        if arr < proto.num_cvs && !holds(reg!(key)) {
                            if let Some(v) = elem_ref(reg!(arr), k) {
                                set_read!(dst, v.unwrap_or(&Value::Null));
                            }
                        }
                        self.reg_set(top, key, k.clone());
                        self.dim_fetch_is(top, dst, arr, key)?;
                    }
                    Instr::DimFetchW { dst, arr, key } => {
                        let a = self.reg_get(top, arr);
                        let k = self.reg_r(top, key)?;
                        let r = match deref(&a) {
                            Value::Object(h) if self.offset_object(&h) => {
                                let step = CursorStep::Key(k.clone());
                                let cell = self.aa_fetch_w(&h, &step, k, DimFetch::W)?;
                                let v = cell.borrow().clone();
                                v
                            }
                            // The object of a property write (FETCH_DIM_W then
                            // ASSIGN_OBJ & co.): zend_wrong_string_offset_error.
                            Value::Str(_) => return Err(self.string_offset_as_object(top, &k, dst)),
                            a => self.dim_fetch_w(top, arr, &a, &k)?,
                        };
                        self.reg_set(top, dst, r);
                    }
                    Instr::DimAppendW { dst, arr } => {
                        let r = self.dim_append_w(top, arr)?;
                        self.reg_set(top, dst, r);
                    }
                    Instr::DimFetchUnset { dst, arr, key } => {
                        self.unset_undef_cv(top, arr)?;
                        let a = self.reg_get(top, arr);
                        let k = self.reg_r(top, key)?;
                        let r = match deref(&a) {
                            Value::Array(_) => self.dim_read(&a, &k, DimMode::Is)?,
                            Value::Str(_) => return Err(self.string_offset_as_object(top, &k, dst)),
                            Value::Null => Value::Null,
                            Value::Bool(false) => {
                                self.diag(
                                    builtins::E_DEPRECATED,
                                    "Automatic conversion of false to array is deprecated",
                                )?;
                                Value::Null
                            }
                            Value::Object(_) | Value::Closure(_) => {
                                self.dim_read(&a, &k, DimMode::Read)?
                            }
                            _ => {
                                return Err(Thrown::error(
                                    "Error",
                                    "Cannot unset offset in a non-array variable",
                                ))
                            }
                        };
                        self.reg_set(top, dst, r);
                    }
                    Instr::DimFetchIs { dst, arr, key } => {
                        if arr < proto.num_cvs {
                            if let Some(v) = elem_ref(reg!(arr), reg!(key)) {
                                set_read!(dst, v.unwrap_or(&Value::Null));
                            }
                        }
                        self.dim_fetch_is(top, dst, arr, key)?;
                    }
                    Instr::DimFetchList { dst, arr, key } => {
                        let a = self.reg_get(top, arr);
                        let k = self.reg_r(top, key)?;
                        let r = self.dim_read(&a, &k, DimMode::List)?;
                        self.reg_set(top, dst, r);
                    }

                    // -- lvalue cursor --
                    Instr::LvalCvRw { cv } => {
                        // SAFETY: the running frame's.
                        if let Some(n) = unsafe { self.compound_direct(top, proto, regs, ip, cv) } {
                            unsafe { (*fp).ip = ip.add(n) };
                            stay!();
                        }
                        if self.stack[top].regs[cv as usize].is_undef() {
                            if let Err(e) = self.undef_cv(top, cv) {
                                return Err(self.undef_rw_root_threw(top, cv, e));
                            }
                        }
                        self.cv_define(top, cv);
                        self.cursor_root = CursorRoot::Cv(cv);
                        self.cursor_global = None;
                        self.cursor_steps.clear();
                        self.rw_null_keys = 0;
                        self.cursor_null_key = false;
                        self.cursor_ref_null = 0;
                    }
                    Instr::LvalCvUnset { cv } => {
                        // SAFETY: the running frame's.
                        let n = unsafe { self.unset_direct(top, proto, regs, ip, cv) };
                        if let Some(n) = n {
                            unsafe { (*fp).ip = ip.add(n) };
                            stay!();
                        }
                        // Unsetting below an undefined variable leaves it so.
                        // (Of a superglobal, without a warning.)
                        let global = proto.superglobals.iter().any(|(r, _)| *r == cv);
                        let undef = match reg!(cv) {
                            Value::Undef => true,
                            Value::Ref(rc) => rc.borrow().is_undef(),
                            _ => false,
                        };
                        if undef && !global {
                            self.undef_cv(top, cv)?;
                        }
                        self.cursor_at(if undef {
                            CursorRoot::Cell(Rc::new(RefCell::new(Value::Null)))
                        } else {
                            CursorRoot::Cv(cv)
                        });
                    }
                    // The variable is created when the write lands (after its
                    // value was read: `$a[0] = $a` reads an undefined `$a`):
                    // `assign_path` / `make_ref_path` see `Undef` as null.
                    Instr::LvalCv { cv } => {
                        // Not for a write to a property itself (`$o->p = v`
                        // has a way of its own) or by an object's handler.
                        // SAFETY: the running frame's; a write is three
                        // instructions at least when the second is a property.
                        let other = if let Instr::LvalProp { .. } = next_instr!() {
                            matches!(unsafe { *ip.add(2) }, Instr::AssignLval { .. })
                        } else {
                            matches!(reg!(cv), Value::Object(_))
                        };
                        if !other {
                            // SAFETY: the running frame's.
                            let n = unsafe { self.assign_direct(top, proto, regs, ip, cv) };
                            if let Some(n) = n {
                                unsafe { (*fp).ip = ip.add(n) };
                                stay!();
                            }
                        }
                        self.cursor_root = CursorRoot::Cv(cv);
                        self.cursor_global = None;
                        self.cursor_steps.clear();
                        self.rw_null_keys = 0;
                        self.cursor_null_key = false;
                        self.cursor_ref_null = 0;
                    }
                    Instr::LvalKey { key } => {
                        let k = if self.stack[top].regs[key as usize].is_undef() {
                            match self.lval_undef_key_step(top, key)? {
                                Some(v) => v,
                                None => continue 'frame,
                            }
                        } else {
                            self.reg_get(top, key)
                        };
                        if let Value::Null = k {
                            self.cursor_null_key = true;
                            // A reference to null: ArrayObject's write_dimension
                            // sees a reference, not null, so it does not append.
                            let n = self.cursor_steps.len();
                            if n < 64 && self.reg_is_php_ref(top, key) {
                                self.cursor_ref_null |= 1 << n;
                            }
                        }
                        self.cursor_steps.push(CursorStep::Key(k));
                    }
                    Instr::LvalAppend => self.cursor_steps.push(CursorStep::Append),
                    Instr::LvalProp { name } => {
                        let p = proto.names[name as usize].clone();
                        self.cursor_steps.push(CursorStep::Prop(p));
                    }
                    Instr::LvalPropDyn { name } => {
                        if self.stack[top].regs[name as usize].is_undef()
                            && !self.cursor_steps.is_empty()
                        {
                            self.settle_before_prop(top)?;
                        }
                        let p = self.dyn_prop_name(top, name)?;
                        self.cursor_steps.push(CursorStep::Prop(p));
                    }
                    Instr::LvalStaticProp { class, name, rw } => {
                        let cls = self.resolve_class_autoload(top, class)?;
                        let key = &proto.names[name as usize];
                        if !rw {
                            // (An autoloader may have run.)
                            load_frame!();
                            // SAFETY: the running frame's.
                            let n = unsafe { self.assign_static_direct(top, regs, ip, cls, key) };
                            if let Some(n) = n {
                                unsafe { (*fp).ip = ip.add(n) };
                                stay!();
                            }
                        }
                        let pname = key.as_bytes();
                        let cell = match self.static_prop_plain(top, cls, key) {
                            Some(sp) => sp.cell.clone(),
                            None => {
                                self.check_static_prop_access(top, cls, pname)?;
                                self.static_prop_cell(cls, pname)?
                            }
                        };
                        if rw && cell.borrow().is_undef() {
                            return Err(self.uninit_static_err(cls, pname));
                        }
                        self.note_cursor_static(&cell, cls, pname);
                        self.cursor_root = CursorRoot::Cell(cell);
                        self.cursor_global = None;
                        self.cursor_steps.clear();
                        self.rw_null_keys = 0;
                        self.cursor_null_key = false;
                        self.cursor_ref_null = 0;
                    }
                    Instr::LvalStaticPropDyn { class, name, rw } => {
                        let cls = self.resolve_class_autoload(top, class)?;
                        let pname = self.name_str(top, name)?;
                        self.check_static_prop_access(top, cls, &pname)?;
                        let cell = self.static_prop_cell(cls, &pname)?;
                        if rw && cell.borrow().is_undef() {
                            return Err(self.uninit_static_err(cls, &pname));
                        }
                        self.note_cursor_static(&cell, cls, &pname);
                        self.cursor_root = CursorRoot::Cell(cell);
                        self.cursor_global = None;
                        self.cursor_steps.clear();
                        self.rw_null_keys = 0;
                        self.cursor_null_key = false;
                        self.cursor_ref_null = 0;
                    }
                    Instr::LvalVarVar { name } => self.lval_var_var(top, name, false)?,
                    Instr::LvalVarVarRw { name } => self.lval_var_var(top, name, true)?,
                    Instr::BindVarVarRef { name, src } => self.bind_var_var_ref(top, name, src)?,
                    Instr::UnsetVarVar { name } => self.unset_var_var(top, name)?,
                    Instr::FetchVarVar { dst, name, mode } => {
                        self.fetch_var_var(top, dst, name, mode)?
                    }
                    Instr::FetchStaticPropDyn {
                        dst,
                        class,
                        name,
                        write,
                    } => {
                        self.fetch_static_prop_dyn(top, dst, class, name, write)?;
                    }
                    Instr::UnsetStaticProp { class, name } => {
                        self.unset_static_prop(top, class, name)?;
                    }
                    Instr::FetchStaticPropDynIs {
                        dst,
                        class,
                        name,
                        want,
                    } => {
                        self.fetch_static_prop_dyn_is(top, dst, class, name, want)?;
                    }
                    Instr::LvalVarVarUnset { name } => self.lval_unset(top, name, false)?,
                    Instr::LvalGlobalUnset { name } => self.lval_unset(top, name, true)?,
                    Instr::LvalGlobal { name } => self.lval_global(top, name, false)?,
                    Instr::LvalGlobalRw { name } => self.lval_global(top, name, true)?,
                    Instr::FetchGlobal { dst, name, write } => {
                        self.fetch_global(top, dst, name, write)?;
                    }
                    Instr::FetchGlobalIs { dst, name, want } => {
                        self.fetch_global_is(top, dst, name, want)?
                    }
                    Instr::FetchGlobals { dst } => {
                        let v = self.globals_array();
                        self.reg_set(top, dst, v);
                    }
                    Instr::UnsetGlobal { name } => {
                        let n = self.name_str(top, name)?;
                        self.unset_global(&n);
                    }
                    // (Each one call: see `lvalue.rs`.)
                    Instr::FetchLvalRw { dst } => self.fetch_lval_rw(top, proto, dst)?,
                    Instr::AssignLval { src, dst } => {
                        if self.assign_lval_fast(top, proto, src, dst) {
                            continue 'frame;
                        }
                        let operands = self.compound_free.take();
                        if self.deferred_undef_key.is_some() && self.assign_undef_key(top, dst)? {
                            if let Some((a, b)) = operands {
                                self.free_tmp(top, proto.num_cvs, a);
                                self.free_tmp(top, proto.num_cvs, b);
                            }
                            continue 'frame;
                        }
                        // (After a compound assignment's FetchLvalRw raised them
                        // already, `rw_null_keys` counts them.)
                        if self.has_diag_key() && self.w_key_diags(top)? {
                            self.cursor_steps.clear();
                            self.cursor_release();
                            self.reg_set(top, dst, Value::Null);
                            continue 'frame;
                        }
                        if src < proto.num_cvs
                            && operands.is_none()
                            && self.assign_itself(top, proto, src, dst)
                        {
                            continue 'frame;
                        }
                        let mut steps = std::mem::take(&mut self.cursor_steps);
                        let undef_src =
                            self.stack[top].regs[src as usize].is_undef() && src < proto.num_cvs;
                        let undef_at = if undef_src {
                            self.undef_src_order(top, &steps)
                        } else {
                            UndefSrc::Read
                        };
                        let late_undef = matches!(undef_at, UndefSrc::Late);
                        // The error of a warning php raises between the fetch
                        // of the element and the write.
                        let mut held_err = None;
                        let v = match undef_at {
                            UndefSrc::Late => Value::Null,
                            UndefSrc::Fetched => {
                                self.deferred_undef_src = Some(src);
                                Value::Null
                            }
                            UndefSrc::Held => {
                                match self.undef_src_held(top, &mut steps, src) {
                                    Ok(HeldSrc::Write(e)) => held_err = e,
                                    Ok(HeldSrc::Gone) => {
                                        self.cursor_release();
                                        if let Some((a, b)) = operands {
                                            self.free_tmp(top, proto.num_cvs, a);
                                            self.free_tmp(top, proto.num_cvs, b);
                                        }
                                        self.reg_set(top, dst, Value::Null);
                                        continue 'frame;
                                    }
                                    Err(e) => {
                                        self.cursor_release();
                                        return Err(e);
                                    }
                                }
                                Value::Null
                            }
                            UndefSrc::Read => match self.reg_r(top, src) {
                                Ok(v) => v,
                                // php writes null all the same.
                                Err(e) => {
                                    let e = self.go_on(e, |vm| {
                                        let v = if vm.cursor_static.is_some() {
                                            let op = StaticOp::Assign;
                                            vm.cursor_static_check(top, &steps, op, Value::Null)?
                                        } else {
                                            Value::Null
                                        };
                                        vm.cursor_write(top, &steps, v)
                                    });
                                    self.cursor_release();
                                    return Err(e);
                                }
                            },
                        };
                        let v = if self.cursor_static.is_some() {
                            match self.cursor_static_check(top, &steps, StaticOp::Assign, v) {
                                Ok(v) => v,
                                Err(e) => {
                                    self.cursor_release();
                                    return Err(e);
                                }
                            }
                        } else {
                            v
                        };
                        let r = if dst == src {
                            let r = self.cursor_write(top, &steps, v);
                            // A typed property coerced the value: a temporary
                            // source is the assignment's result.
                            if let Some(c) = self.typed_write_result.take() {
                                if src as usize >= proto.num_cvs as usize {
                                    self.reg_set(top, src, c);
                                }
                            }
                            r
                        } else {
                            crate::lvalue::take_string_offset_result();
                            self.typed_write_result = None;
                            let r = self.cursor_write(top, &steps, v.clone());
                            let res = crate::lvalue::take_string_offset_result()
                                .or_else(|| self.typed_write_result.take())
                                .unwrap_or(v);
                            self.reg_set(top, dst, res);
                            r
                        };
                        self.cursor_release();
                        if let Some((a, b)) = operands {
                            self.free_tmp(top, proto.num_cvs, a);
                            self.free_tmp(top, proto.num_cvs, b);
                        }
                        if let Some(first) = held_err {
                            use rhp_builtins::Host;
                            return Err(match r {
                                Err(e) => self.chain_thrown(e, first),
                                Ok(()) => first,
                            });
                        }
                        r?;
                        if dst == src && self.release_pending() {
                            self.clear_moved(top, proto, src);
                        }
                        if late_undef {
                            self.undef_cv(top, src)?;
                        }
                    }
                    Instr::AssignLvalRef { src } => {
                        // Raw (non-deref) value: `src` holds a `Ref`, so the cursor
                        // target becomes a reference to the same cell.
                        let v = self.stack[top].regs[src as usize].clone();
                        let steps = std::mem::take(&mut self.cursor_steps);
                        // `$GLOBALS['x'] = &$v`: the symbol-table entry itself
                        // becomes the reference (like `$x = &$v` in global scope).
                        if let (true, Some(n), Value::Ref(rc)) =
                            (steps.is_empty(), self.cursor_global.take(), &v)
                        {
                            self.cursor_release();
                            self.ref_globals.insert(n.clone());
                            self.rebind_global(&n, rc.clone());
                            continue 'frame;
                        }
                        // A by-value source (a call result) binds a fresh reference.
                        let v = match v {
                            Value::Ref(_) => v,
                            other => Value::Ref(Rc::new(RefCell::new(other))),
                        };
                        if let Err(e) =
                            self.cursor_static_check(top, &steps, StaticOp::Ref, Value::Null)
                        {
                            self.cursor_release();
                            return Err(e);
                        }
                        // `$obj[k] =& $v` on a user ArrayAccess: php fetches the
                        // offset for writing (offsetGet), which yields no slot.
                        if let MagicSplit::Offset(i, h) = self.cursor_magic_split(top, &steps) {
                            // A native read_dimension hands out the stored slot
                            // (WeakMap), which the reference replaces.
                            if let (true, Some(d)) = (
                                i + 1 == steps.len(),
                                self.handlers_of(&h)
                                    .and_then(|t| t.dimension)
                                    // (what an overriding offsetGet() returns
                                    // is no slot)
                                    .filter(|_| !self.spl_array_user_get(&h)),
                            ) {
                                self.cursor_release();
                                let key = crate::lvalue::aa_key_opt(&steps[i]);
                                let slot = (d.read)(self, &h, key.as_ref(), DimType::W)?;
                                if !matches!(slot, Some(Value::Ref(_))) {
                                    if !matches!(slot, Some(Value::Object(_))) {
                                        self.indirect_overloaded_notice(&h)?;
                                    }
                                    return Err(crate::lvalue::no_slot_error(&steps[i]));
                                }
                                (d.write)(self, &h, key.as_ref(), v)?;
                                if !self.destructibles.is_empty() {
                                    self.dtor_check = true;
                                }
                                continue 'frame;
                            }
                            if i + 1 == steps.len() {
                                let key = crate::lvalue::aa_key(&steps[i]).unwrap_or(Value::Null);
                                let r = self.aa_fetch_w(&h, &steps[i], key, DimFetch::W);
                                self.cursor_release();
                                r?;
                                return Err(crate::lvalue::no_slot_error(&steps[i]));
                            }
                        }
                        let r = self.cursor_write(top, &steps, v);
                        self.cursor_release();
                        r?;
                    }
                    Instr::MakeRefLval { dst } => {
                        let steps = std::mem::take(&mut self.cursor_steps);
                        if let Err(e) =
                            self.cursor_static_check(top, &steps, StaticOp::Fetch, Value::Null)
                        {
                            self.cursor_release();
                            return Err(e);
                        }
                        let cell = self.cursor_make_ref(top, &steps);
                        self.cursor_release();
                        self.reg_set(top, dst, Value::Ref(cell?));
                    }
                    Instr::UnsetLval => {
                        let steps = std::mem::take(&mut self.cursor_steps);
                        if self.cursor_static.is_some() {
                            if let Err(e) =
                                self.cursor_static_check(top, &steps, StaticOp::Unset, Value::Null)
                            {
                                self.cursor_release();
                                return Err(e);
                            }
                        }
                        let r = self.cursor_unset(top, &steps);
                        self.cursor_release();
                        r?;
                    }
                    Instr::IncDecLval { dst, pre, delta } => {
                        self.inc_dec_lval(top, proto, dst, pre, delta)?
                    }

                    // -- foreach --
                    Instr::FeReset {
                        arr_reg,
                        pos_reg,
                        src,
                        end,
                        delegate,
                    } => self.fe_reset(top, arr_reg, pos_reg, src, end, delegate)?,
                    Instr::FeFetch {
                        arr_reg,
                        pos_reg,
                        key_cv,
                        val_cv,
                        end,
                    } => {
                        let at = [arr_reg, pos_reg, key_cv, val_cv];
                        // SAFETY: the running frame's.
                        match unsafe { self.fe_fetch_direct(proto, regs, at) } {
                            FeStep::Element => stay!(),
                            FeStep::Value => {
                                self.fe_late_key(top, arr_reg, pos_reg, key_cv)?;
                                continue 'frame;
                            }
                            FeStep::End => {
                                jump!(end);
                                continue 'next;
                            }
                            FeStep::Other => {}
                        }
                        self.fe_fetch(top, arr_reg, pos_reg, key_cv, val_cv, end)?
                    }

                    Instr::FeResetRef {
                        arr_cv,
                        pos_reg,
                        end,
                    } => self.fe_reset_ref(top, arr_cv, pos_reg, end)?,
                    Instr::FeFetchRef {
                        arr_cv,
                        pos_reg,
                        key_cv,
                        val_cv,
                        end,
                    } => self.fe_fetch_ref(top, arr_cv, pos_reg, key_cv, val_cv, end)?,
                    Instr::FeFree {
                        arr,
                        pos_reg,
                        by_ref,
                        clear_arr,
                        end,
                    } => self.fe_free(top, arr, pos_reg, by_ref, clear_arr, end)?,

                    Instr::ThrowMatchError { subject } => {
                        let v = self.reg_r(top, subject)?;
                        return Err(Thrown::error(
                            "UnhandledMatchError",
                            format!("Unhandled match case {}", self.match_case_desc(&v)),
                        ));
                    }
                    Instr::CheckThis { cv } => {
                        let ok = match &self.stack[top].regs[cv as usize] {
                            Value::Object(_) => true,
                            Value::Ref(rc) => matches!(*rc.borrow(), Value::Object(_)),
                            _ => false,
                        };
                        if !ok {
                            return Err(Thrown::error(
                                "Error",
                                "Using $this when not in object context",
                            ));
                        }
                    }
                    Instr::ConstExprProp { obj, name } => {
                        if name != Reg::MAX {
                            let n = self.reg_get(top, name);
                            let s = self.to_string_vm(&n)?;
                            self.reg_set(top, name, Value::str(s));
                        }
                        if let Value::Object(h) = self.reg_get(top, obj) {
                            let cls = h.borrow().class;
                            if self.class(cls).kind != rhp_values::ClassKind::Enum {
                                return Err(Thrown::error(
                                "Error",
                                "Fetching properties on non-enums in constant expressions is not allowed",
                            ));
                            }
                        }
                    }
                    Instr::ConstExprDim { arr } => {
                        if let Value::Object(_) = self.reg_get(top, arr) {
                            return Err(Thrown::error(
                                "Error",
                                "Cannot use [] on objects in constant expression",
                            ));
                        }
                    }
                    Instr::ThrowError { k } => {
                        let msg = match &proto.consts[k as usize] {
                            Value::Str(m) => lossless(m.as_bytes()).into_owned(),
                            _ => String::new(),
                        };
                        return Err(Thrown::error("Error", msg));
                    }
                    Instr::SendNoRef { dst, src } => {
                        if let Value::Ref(rc) = &self.stack[top].regs[src as usize] {
                            let v = Value::Ref(rc.clone());
                            self.reg_set(top, dst, v);
                            continue 'frame;
                        }
                        let v = self.reg_r(top, src)?;
                        self.diag(
                            builtins::E_NOTICE,
                            "Only variables should be passed by reference",
                        )?;
                        // The callee works on a private copy.
                        self.reg_set(top, dst, Value::Ref(Rc::new(RefCell::new(v))));
                    }
                    Instr::Eval { dst, src } => {
                        let v = self.do_eval(top, src)?;
                        self.reg_set(top, dst, v);
                    }
                    Instr::Throw { src } => {
                        let v = self.reg_r(top, src)?;
                        match v {
                            Value::Object(h) => {
                                let cls = h.borrow().class;
                                let is_throwable = self
                                    .resolve_class_by_name(b"Throwable")
                                    .map(|t| self.class(cls).ancestors.contains(&t))
                                    .unwrap_or(false);
                                if is_throwable {
                                    return Err(Thrown::Object(h));
                                }
                                // zend_throw_exception_internal.
                                return Err(Thrown::error(
                                    "Error",
                                    "Cannot throw objects that do not implement Throwable",
                                ));
                            }
                            Value::Closure(_) => {
                                return Err(Thrown::error(
                                    "Error",
                                    "Cannot throw objects that do not implement Throwable",
                                ))
                            }
                            _ => return Err(Thrown::error("Error", "Can only throw objects")),
                        }
                    }
                    Instr::FinallyEnd => {
                        let pc = self.stack[top].pc() as u32 - 1;
                        let fin = proto
                            .exception_table
                            .iter()
                            .find(|r| r.finally.is_some() && r.finally_end == pc)
                            .and_then(|r| r.finally);
                        let cont = fin.and_then(|f| self.stack[top].take_pending(f));
                        match cont {
                            Some(FinallyCont::Rethrow(t)) => return Err(t),
                            Some(FinallyCont::Return(v)) => {
                                // An outer finally still has to run first.
                                if let Some(f2) = self.leave_finallies(top, proto, pc, None) {
                                    self.push_pending(top, f2, FinallyCont::Return(v));
                                    self.stack[top].set_pc(f2 as usize);
                                } else if let Some(done) = self.do_return(v) {
                                    return Ok(done);
                                }
                            }
                            Some(FinallyCont::ReturnRef(v, ret_pc, kind)) => {
                                if let Some(f2) = self.leave_finallies(top, proto, pc, None) {
                                    self.push_pending(
                                        top,
                                        f2,
                                        FinallyCont::ReturnRef(v, ret_pc, kind),
                                    );
                                    self.stack[top].set_pc(f2 as usize);
                                } else {
                                    // php checks the type again at the return,
                                    // whose finally runs again when it fails.
                                    self.stack[top].set_pc(ret_pc as usize + 1);
                                    let v = if kind == rhp_bytecode::RET_REF_IMPLICIT {
                                        v
                                    } else {
                                        self.recheck_ref_return(top, proto, &v)?
                                    };
                                    let v = self.ret_ref_wrap(v, kind)?;
                                    if let Some(done) = self.do_return(v) {
                                        return Ok(done);
                                    }
                                }
                            }
                            Some(FinallyCont::Jump(target)) => {
                                self.jump_through_finally(top, proto, pc, target)
                            }
                            Some(FinallyCont::ForcedClose) => {
                                if let Some(done) = self.finally_forced_close(top, proto, pc)? {
                                    return Ok(done);
                                }
                            }
                            None => {}
                        }
                    }
                    Instr::SetPendingRet { src } => {
                        let mut v = self.reg_r(top, src)?;
                        if let (Some(ty), false) = (&proto.return_type, proto.is_generator) {
                            let ctx = self.stack[top].defining_class;
                            v = self.coerce_stringable(v, ty, proto.strict_types, ctx)?;
                            v = self.check_return_type(proto, top, v)?;
                        }
                        let pc = self.stack[top].pc() as u32 - 1;
                        if let Some(f) = self.leave_finallies(top, proto, pc, None) {
                            self.push_pending(top, f, FinallyCont::Return(v));
                        }
                    }
                    Instr::SetPendingRetRef { src, kind } => {
                        // the notice comes with the return, after the finally
                        let v = self.ret_ref_checked(top, proto, src, kind)?;
                        let pc = self.stack[top].pc() as u32 - 1;
                        if let Some(f) = self.leave_finallies(top, proto, pc, None) {
                            self.push_pending(top, f, FinallyCont::ReturnRef(v, pc, kind));
                        }
                    }
                    Instr::JmpFinally { target } => {
                        let pc = self.stack[top].pc() as u32 - 1;
                        self.jump_through_finally(top, proto, pc, target);
                    }

                    // -- OOP --
                    Instr::New {
                        dst,
                        class,
                        base,
                        argc,
                        site,
                    } => self.exec_new(top, class, CallRegs { dst, base, argc }, site!(site))?,
                    Instr::FetchProp {
                        dst,
                        obj,
                        name,
                        site,
                    } => {
                        fetch_prop!(dst, obj, name, site);
                        let o = self.reg_r(top, obj)?;
                        let pname = proto.names[name as usize].clone();
                        let v = self.prop_fetch(top, o, pname)?;
                        self.free_tmp(top, proto.num_cvs, obj);
                        self.reg_set(top, dst, v);
                    }
                    Instr::FetchPropDyn { dst, obj, name } => {
                        let o = self.reg_r(top, obj)?;
                        let pname = self.dyn_prop_name(top, name)?;
                        let v = self.prop_fetch(top, o, pname)?;
                        self.free_tmp(top, proto.num_cvs, obj);
                        self.reg_set(top, dst, v);
                    }
                    Instr::FetchPropW { dst, obj, name } => {
                        let o = self.reg_get(top, obj);
                        let pname = proto.names[name as usize].clone();
                        let v = self.prop_fetch_w(top, o, pname, false)?;
                        self.reg_set(top, dst, v);
                    }
                    Instr::FetchPropDynW { dst, obj, name } => {
                        let o = self.reg_get(top, obj);
                        let pname = self.dyn_prop_name(top, name)?;
                        let v = self.prop_fetch_w(top, o, pname, false)?;
                        self.reg_set(top, dst, v);
                    }
                    Instr::FetchPropUnset { dst, obj, name } => {
                        self.unset_undef_cv(top, obj)?;
                        let o = self.reg_get(top, obj);
                        let pname = proto.names[name as usize].clone();
                        let v = self.prop_fetch_w(top, o, pname, true)?;
                        self.reg_set(top, dst, v);
                    }
                    Instr::FetchPropDynUnset { dst, obj, name } => {
                        self.unset_undef_cv(top, obj)?;
                        let o = self.reg_get(top, obj);
                        let pname = self.dyn_prop_name(top, name)?;
                        let v = self.prop_fetch_w(top, o, pname, true)?;
                        self.reg_set(top, dst, v);
                    }
                    Instr::FetchPropIs {
                        dst,
                        obj,
                        name,
                        site,
                    } => {
                        fetch_prop!(dst, obj, name, site);
                        let o = self.reg_get(top, obj);
                        let pname = proto.names[name as usize].clone();
                        let v = self.prop_fetch_is(top, o, pname)?;
                        self.free_tmp(top, proto.num_cvs, obj);
                        self.reg_set(top, dst, v);
                    }
                    Instr::FetchPropDynIs { dst, obj, name } => {
                        let o = self.reg_get(top, obj);
                        // A non-object container: the name is read (an undefined
                        // variable warns) but not converted.
                        if !matches!(deref(&o), Value::Object(_) | Value::Closure(_)) {
                            self.reg_r(top, name)?;
                            self.reg_set(top, dst, Value::Null);
                            continue 'frame;
                        }
                        let pname = self.dyn_prop_name(top, name)?;
                        let v = self.prop_fetch_is(top, o, pname)?;
                        self.free_tmp(top, proto.num_cvs, obj);
                        self.reg_set(top, dst, v);
                    }
                    Instr::FetchStaticPropIs {
                        dst,
                        class,
                        name,
                        want,
                    } => {
                        let cls = self.resolve_class_autoload(top, class)?;
                        let key = &proto.names[name as usize];
                        // (An autoloader may have run.)
                        load_frame!();
                        if let Some(sp) = self.static_prop_plain(top, cls, key) {
                            let c = &sp.cell;
                            if let Quiet::Isset = want {
                                let set = !is_null(&c.borrow());
                                test!(dst, set);
                            }
                            let v = match deref(&c.borrow()) {
                                Value::Undef => Value::Null,
                                v => v,
                            };
                            self.set_quiet(top, dst, v, want)?;
                            continue 'frame;
                        }
                        let pname = key.as_bytes();
                        let accessible = match self.class(cls).static_props.get(pname) {
                            Some(sp) => {
                                self.static_prop_accessible(self.stack[top].defining_class, sp)
                            }
                            None => false,
                        };
                        // The cell via static_prop_cell: runs the class's
                        // deferred (non-literal) initializers first.
                        let v = if accessible {
                            match deref(&self.static_prop_cell(cls, pname)?.borrow()) {
                                Value::Undef => Value::Null,
                                v => v,
                            }
                        } else {
                            Value::Null
                        };
                        self.set_quiet(top, dst, v, want)?;
                    }
                    Instr::StorePropDyn { obj, name, src } => {
                        self.store_prop_dyn(top, obj, name, src)?;
                    }
                    Instr::CallMethodDyn {
                        dst,
                        obj,
                        name,
                        base,
                        argc,
                    } => {
                        self.call_method_dyn(top, dst, obj, name, base, argc)?;
                    }
                    Instr::StoreProp {
                        obj,
                        name,
                        src,
                        site,
                    } => {
                        let site = site!(site);
                        let scope = unsafe { (*fp).defining_class };
                        if let Some(old) = self.store_at_site(reg!(obj), site, scope, reg!(src)) {
                            if is_scalar(&old) {
                                std::mem::forget(old);
                                continue 'next;
                            }
                            self.release_prop(old);
                            stay!();
                        }
                        self.store_prop(top, proto, obj, name, src, site)?;
                    }
                    Instr::IssetDim { dst, arr, key } => {
                        if let Some(v) = elem_ref(reg!(arr), reg!(key)) {
                            let set = !matches!(v, None | Some(Value::Null | Value::Undef));
                            if arr >= proto.num_cvs {
                                self.free_tmp(top, proto.num_cvs, arr);
                                self.reg_set(top, dst, Value::Bool(set));
                                stay!();
                            }
                            test!(dst, set);
                        }
                        self.isset_dim(top, dst, arr, key)?;
                    }
                    Instr::IssetDimK { dst, arr, key, k } => {
                        let k = &proto.consts[k as usize];
                        if arr < proto.num_cvs && !holds(reg!(key)) {
                            if let Some(v) = elem_ref(reg!(arr), k) {
                                let set = !matches!(v, None | Some(Value::Null | Value::Undef));
                                test!(dst, set);
                            }
                        }
                        self.reg_set(top, key, k.clone());
                        self.isset_dim(top, dst, arr, key)?;
                    }
                    Instr::EmptyDim { dst, arr, key } => {
                        self.empty_dim(top, dst, arr, key)?;
                    }
                    Instr::IssetProp { dst, obj, name } => {
                        if let Some(r) =
                            self.prop_isset_cached(top, obj, &proto.names[name as usize])
                        {
                            if obj < proto.num_cvs {
                                test!(dst, r);
                            }
                            self.free_tmp(top, proto.num_cvs, obj);
                            self.reg_set(top, dst, Value::Bool(r));
                            continue 'frame;
                        }
                        let o = self.reg_get(top, obj);
                        let pname = proto.names[name as usize].clone();
                        let r = self.prop_isset(top, o, pname)?;
                        self.free_tmp(top, proto.num_cvs, obj);
                        self.reg_set(top, dst, Value::Bool(r));
                    }
                    Instr::EmptyProp { dst, obj, name } => {
                        let o = self.reg_get(top, obj);
                        let pname = proto.names[name as usize].clone();
                        let r = self.prop_empty(top, o, pname)?;
                        self.free_tmp(top, proto.num_cvs, obj);
                        self.reg_set(top, dst, Value::Bool(r));
                    }
                    Instr::EmptyPropDyn { dst, obj, name } => {
                        let o = self.reg_get(top, obj);
                        // A non-object container: the name is read (an undefined
                        // variable warns) but not converted.
                        if !matches!(deref(&o), Value::Object(_) | Value::Closure(_)) {
                            self.reg_r(top, name)?;
                            self.reg_set(top, dst, Value::Bool(true));
                            continue 'frame;
                        }
                        let pname = self.dyn_prop_name(top, name)?;
                        let r = self.prop_empty(top, o, pname)?;
                        self.free_tmp(top, proto.num_cvs, obj);
                        self.reg_set(top, dst, Value::Bool(r));
                    }
                    Instr::IssetPropDyn { dst, obj, name } => {
                        let o = self.reg_get(top, obj);
                        // A non-object container: the name is read (an undefined
                        // variable warns) but not converted.
                        if !matches!(deref(&o), Value::Object(_) | Value::Closure(_)) {
                            self.reg_r(top, name)?;
                            self.reg_set(top, dst, Value::Bool(false));
                            continue 'frame;
                        }
                        let pname = self.dyn_prop_name(top, name)?;
                        let r = self.prop_isset(top, o, pname)?;
                        self.free_tmp(top, proto.num_cvs, obj);
                        self.reg_set(top, dst, Value::Bool(r));
                    }
                    Instr::UnsetProp { obj, name } => {
                        let o = self.reg_get(top, obj);
                        let pname = proto.names[name as usize].clone();
                        self.prop_unset(top, o, pname)?;
                    }
                    Instr::UnsetPropDyn { obj, name } => {
                        let o = self.reg_get(top, obj);
                        let pname = self.dyn_prop_name(top, name)?;
                        self.prop_unset(top, o, pname)?;
                    }
                    Instr::FetchStaticProp {
                        dst,
                        class,
                        name,
                        write,
                        site,
                    } => {
                        let site = site!(site);
                        if let Some(c) = Self::static_at_site(site, unsafe { &*fp }, class) {
                            let c = c.borrow();
                            if !c.is_undef() {
                                let v = c.clone();
                                drop(c);
                                set!(dst, v);
                            }
                        }
                        self.fetch_static_prop(top, proto, dst, (class, name), write, site)?;
                    }
                    Instr::FetchClassConst {
                        dst,
                        class,
                        name,
                        site,
                    } => {
                        let site = site!(site);
                        if let Some(v) = self.const_at_site(site, unsafe { &*fp }, class) {
                            let v = v.clone();
                            set!(dst, v);
                        }
                        let n = Value::Str(proto.names[name as usize].clone());
                        self.fetch_class_const(top, proto, dst, class, n, Some(site))?
                    }
                    Instr::FetchClassConstDyn { dst, class, name } => {
                        let n = match self.reg_r(top, name) {
                            Ok(n) => n,
                            Err(e) => {
                                return Err(self.go_on(e, |vm| {
                                    vm.fetch_class_const(top, proto, dst, class, Value::Null, None)
                                }))
                            }
                        };
                        self.fetch_class_const(top, proto, dst, class, n, None)?
                    }
                    Instr::FetchClassName {
                        dst,
                        class,
                        const_expr,
                    } => {
                        let name = self.fetch_class_name(top, class, const_expr)?;
                        self.reg_set(top, dst, Value::Str(name));
                    }
                    Instr::CallMethod {
                        dst,
                        obj,
                        name,
                        base,
                        argc,
                        site,
                    } => {
                        let site = site!(site);
                        let o: *const Value = match &*reg!(obj) {
                            // SAFETY: the variable keeps the cell; nothing
                            // writes to it before the callee runs.
                            Value::Ref(rc) => rc.as_ptr(),
                            v => v,
                        };
                        if let Value::Object(h) = unsafe { &*o } {
                            let cls = h.borrow().class;
                            let known = Self::method_target(site, unsafe { &*fp }, cls)
                                .or_else(|| self.find_method(top, site, (h, cls), name));
                            if let Some((t, discard)) = known {
                                let call = CallRegs { dst, base, argc };
                                let taken = obj >= proto.num_cvs;
                                let this = if taken {
                                    let r = reg!(obj);
                                    if let Value::Ref(_) = r {
                                        // (A function returned it by reference.)
                                        *r = Value::Object(h.clone());
                                    }
                                    This::Take(r)
                                } else {
                                    This::Copy(o)
                                };
                                // SAFETY: `fp` is the running frame, `o` an
                                // object it holds.
                                if unsafe {
                                    self.enter_direct(fp, t, this, Some(cls), call, discard)
                                } {
                                    continue 'frame;
                                }
                                let Value::Object(h) = self.reg_r(top, obj)? else {
                                    unreachable!("the receiver is an object");
                                };
                                if taken {
                                    self.take_temp(top, obj);
                                }
                                self.enter_target(top, t, Some(h), cls, call)?;
                                continue 'frame;
                            }
                        }
                        // An object in a temporary (`(new A)->m()`) is released
                        // by the call (php frees it when the call returns).
                        let o = if obj >= proto.num_cvs {
                            self.take_temp(top, obj)
                        } else {
                            self.reg_r(top, obj)?
                        };
                        let mname = proto.names[name as usize].as_bytes();
                        if let Value::Closure(_) = o {
                            self.call_closure_method(top, &o, mname, dst, base, argc)?;
                            if self.frame_at_discarded_call(top) {
                                self.release_unused_of(top, CallRegs { dst, base, argc }, o);
                            } else {
                                self.note_drop(&o);
                            }
                            continue 'frame;
                        }
                        let Value::Object(h) = o else {
                            self.note_drop(&o);
                            return Err(Thrown::error(
                                "Error",
                                format!(
                                    "Call to a member function {}() on {}",
                                    lossless(mname),
                                    rhp_builtins::zval_value_name(self, &o)
                                ),
                            ));
                        };
                        let cls = h.borrow().class;
                        let key = Some(&proto.names[name as usize]);
                        self.invoke_method(top, h, cls, mname, key, dst, base, argc)?;
                    }
                    Instr::MethodArgIsRef {
                        dst,
                        obj,
                        name,
                        idx,
                    } => {
                        let r = match self.reg_get(top, obj) {
                            Value::Object(h) => {
                                let cls = h.borrow().class;
                                let m = self.lookup_method_str(cls, &proto.names[name as usize]);
                                // A method the scope cannot call goes to `__call`
                                // (zend_std_get_method's trampoline): by value.
                                let scope = self.stack[top].defining_class;
                                match m {
                                    Some(m) if self.method_accessible(&m, scope) => {
                                        self.arg_is_ref(top, &m.proto, idx)?
                                    }
                                    _ if self.lookup_method(cls, b"__call").is_some() => false,
                                    m => self.failing_arg_is_ref(top, m, idx),
                                }
                            }
                            // zend_closure_get_method: `__invoke` has the
                            // closure's own parameters.
                            c @ Value::Closure(_) => {
                                let m = proto.names[name as usize].as_bytes();
                                m.eq_ignore_ascii_case(b"__invoke")
                                    && self.value_arg_is_ref(top, &c, idx)?
                            }
                            _ => false,
                        };
                        self.reg_set(top, dst, Value::Bool(r));
                    }
                    Instr::ResolveFunc {
                        dst,
                        name,
                        fallback,
                        shown,
                    } => {
                        let f = self
                            .fn_names
                            .get(proto.names[name as usize].as_bytes())
                            .or_else(|| {
                                (fallback != rhp_bytecode::NO_NAME)
                                    .then(|| {
                                        self.fn_names.get(proto.names[fallback as usize].as_bytes())
                                    })
                                    .flatten()
                            })
                            .map_or(-1, |&i| i as i64);
                        if f < 0 {
                            self.callee_exists(proto, name, fallback, shown)?;
                        }
                        self.reg_set(top, dst, Value::Int(f));
                    }
                    Instr::ValueArgIsRef { dst, callee, idx } => {
                        let c = self.reg_get(top, callee);
                        let r = self.value_arg_is_ref(top, &c, idx)?;
                        self.reg_set(top, dst, Value::Bool(r));
                    }
                    Instr::FuncArgIsRef { dst, func, idx } => {
                        let r = self.resolved_param_is_ref(top, func, idx)?;
                        self.reg_set(top, dst, Value::Bool(r));
                    }
                    Instr::SendVarEx { dst, cv, func, idx } => {
                        let v = if self.resolved_param_is_ref(top, func, idx)? {
                            Value::Ref(self.promote(top, cv))
                        } else {
                            self.reg_r(top, cv)?
                        };
                        self.reg_set(top, dst, v);
                    }
                    Instr::StaticArgIsRef {
                        dst,
                        class,
                        name,
                        idx,
                    } => {
                        let cls = self.resolve_class_autoload(top, class)?;
                        let m = self.lookup_method_str(cls, &proto.names[name as usize]);
                        let r = self.static_arg_is_ref(top, m, idx)?;
                        self.reg_set(top, dst, Value::Bool(r));
                    }
                    Instr::StaticDynArgIsRef {
                        dst,
                        class,
                        name,
                        idx,
                    } => {
                        // As CallStaticDyn: the class, then the method's name.
                        self.check_class_operand(top, class)?;
                        let mname = dyn_method_name(&self.reg_r(top, name)?)?;
                        let cls = self.resolve_class_autoload(top, class)?;
                        let m = self.lookup_method(cls, &mname);
                        let r = self.static_arg_is_ref(top, m, idx)?;
                        self.reg_set(top, dst, Value::Bool(r));
                    }
                    Instr::ArgName { .. } => {}
                    Instr::CheckSends { at, site } => {
                        // SAFETY: the running frame's.
                        if site != rhp_bytecode::NO_SITE
                            && Self::sends_values(site!(site), unsafe { &*fp }, at)
                        {
                            stay!();
                        }
                        self.check_sent(top, at)?;
                    }
                    Instr::ClassOfTemp { reg } => {
                        if let Value::Object(h) = self.reg_get(top, reg) {
                            let name = self.class(h.borrow().class).name.clone();
                            drop(h);
                            self.reg_set(top, reg, Value::Str(name));
                        }
                    }
                    Instr::CallStatic {
                        dst,
                        class,
                        name,
                        base,
                        argc,
                        site,
                    } => {
                        let site = site!(site);
                        let known = Self::static_target(site, unsafe { &*fp }, class);
                        if let Some((t, discard, this, called)) = known {
                            let call = CallRegs { dst, base, argc };
                            // SAFETY: `fp` is the running frame, and `this`
                            // its `$this`.
                            if unsafe {
                                self.enter_direct(fp, t, this, Some(called), call, discard)
                            } {
                                continue 'frame;
                            }
                            let this = match this {
                                This::None => None,
                                _ => self.current_this(top),
                            };
                            self.enter_target(top, t, this, called, call)?;
                            continue 'frame;
                        }
                        let key = &proto.names[name as usize];
                        let mname = key.as_bytes();
                        let ctor = mname.eq_ignore_ascii_case(b"__construct");
                        self.do_call_static(
                            top,
                            class,
                            mname,
                            Some(key),
                            Some(site),
                            dst,
                            base,
                            argc,
                            ctor,
                        )?;
                    }
                    Instr::CallParentHook {
                        dst,
                        name,
                        kind,
                        base,
                        argc,
                    } => {
                        let pname = proto.names[name as usize].clone();
                        let args = if argc == rhp_bytecode::PACKED_ARGS {
                            crate::hooks::HookArgs::Array(base)
                        } else {
                            crate::hooks::HookArgs::Window { base, argc }
                        };
                        self.exec_parent_hook(top, dst, pname, kind, args)?;
                    }
                    Instr::CallStaticDyn {
                        dst,
                        class,
                        name,
                        base,
                        argc,
                    } => {
                        self.check_class_operand(top, class)?;
                        let mname = dyn_method_name(&self.reg_r(top, name)?)?;
                        self.do_call_static(
                            top, class, &mname, None, None, dst, base, argc, false,
                        )?;
                    }
                    Instr::InstanceOf {
                        dst,
                        val,
                        class,
                        site,
                    } => {
                        let site = site!(site);
                        let scope = unsafe { (*fp).defining_class };
                        if let Some(is) = self.instance_at_site(site, scope, reg!(val)) {
                            if val >= proto.num_cvs {
                                self.free_tmp(top, proto.num_cvs, val);
                                self.reg_set(top, dst, Value::Bool(is));
                                stay!();
                            }
                            test!(dst, is);
                        }
                        self.exec_instance_of(top, proto, dst, val, class, site)?;
                    }
                    Instr::CloneObj { dst, src } => self.exec_clone(top, dst, src)?,
                    Instr::DeclareClass { class_idx } => {
                        self.declare_class_at((self.unit_base(top).classes + class_idx) as usize)?;
                    }
                    Instr::DeclareFunc { idx } => {
                        self.declare_func(top, idx)?;
                    }

                    Instr::BindRef { dst_cv, src_cv } => {
                        let rc = self.promote(top, src_cv);
                        self.rebind_cv(top, dst_cv, Value::Ref(rc));
                        self.sync_global_cv(top, dst_cv);
                    }
                    Instr::RefAssign { dst_cv, src } => {
                        // `src` holds a `Ref` (MakeRefLval): alias it raw. A
                        // by-value call result is assigned (after its notice).
                        let v = self.stack[top].regs[src as usize].clone();
                        if !matches!(v, Value::Ref(_)) {
                            self.cv_assign(top, dst_cv, v)?;
                            continue 'frame;
                        }
                        self.rebind_cv(top, dst_cv, v);
                        self.sync_global_cv(top, dst_cv);
                    }
                    Instr::FetchListW { dst, src, key } => {
                        let k = self.reg_r(top, key)?;
                        let v = match self.stack[top].regs[src as usize].clone() {
                            Value::Ref(rc) => {
                                self.cursor_root = CursorRoot::Cell(rc);
                                self.cursor_global = None;
                                self.cursor_steps.clear();
                                self.rw_null_keys = 0;
                                self.cursor_null_key = matches!(k, Value::Null);
                                let cell = self.cursor_make_ref(top, &[CursorStep::Key(k)]);
                                self.cursor_release();
                                Value::Ref(cell?)
                            }
                            v => {
                                self.diag(
                                    builtins::E_NOTICE,
                                    "Attempting to set reference to non referenceable value",
                                )?;
                                let r = self.dim_read(&deref(&v), &k, DimMode::List)?;
                                Value::Ref(Rc::new(RefCell::new(r)))
                            }
                        };
                        self.reg_set(top, dst, v);
                    }
                    Instr::RefFuncResult { src } => {
                        if !matches!(self.stack[top].regs[src as usize], Value::Ref(_)) {
                            self.diag(
                                builtins::E_NOTICE,
                                "Only variables should be assigned by reference",
                            )?;
                        }
                    }
                    Instr::MakeRef { dst, cv } => {
                        let rc = self.promote(top, cv);
                        self.stack[top].regs[dst as usize] = Value::Ref(rc);
                    }
                    Instr::MakeRefVal { dst, src } => {
                        let v = self.reg_get(top, src);
                        self.reg_set(top, dst, Value::Ref(Rc::new(RefCell::new(v))));
                    }

                    Instr::CallV {
                        dst,
                        name,
                        args,
                        fallback,
                        site,
                    } => {
                        let target = self.call_target(top, site!(site), proto, name, fallback)?;
                        self.call_v(top, dst, args, target)?;
                    }
                    Instr::NewV { dst, class, args } => self.exec_new_v(top, dst, class, args)?,
                    Instr::NewObj { dst, class, site } => {
                        // The temporaries from `dst` up are dead: what they held
                        // is released first, as the arguments' window would
                        // (php has freed it by now), so the new object can
                        // take a freed id.
                        let n = proto.num_registers as usize;
                        for r in dst as usize..n {
                            if matches!(self.stack[top].regs[r], Value::Object(_) | Value::Array(_))
                            {
                                self.reg_set(top, r as Reg, Value::Null);
                            }
                        }
                        let obj = self.new_alloc(top, class, Some(site!(site)))?;
                        self.reg_set(top, dst, Value::Object(obj));
                    }
                    Instr::NewCall { dst, base, argc } => {
                        self.exec_new_call(top, CallRegs { dst, base, argc })?
                    }
                    Instr::NewCallV { dst, args } => self.exec_new_call_v(top, dst, args)?,
                    Instr::CallMethodV {
                        dst,
                        obj,
                        name,
                        args,
                    } => {
                        let mname = proto.names[name as usize].as_bytes().to_vec();
                        self.call_method_args(top, obj, mname, args, dst)?;
                    }
                    Instr::CallMethodDynV {
                        dst,
                        obj,
                        name,
                        args,
                    } => {
                        let mname = dyn_method_name(&self.reg_r(top, name)?)?;
                        self.call_method_args(top, obj, mname, args, dst)?;
                    }
                    Instr::CallStaticV {
                        dst,
                        class,
                        name,
                        args,
                    } => {
                        let mname = proto.names[name as usize].as_bytes().to_vec();
                        let ctor = mname.eq_ignore_ascii_case(b"__construct");
                        self.call_static_args(top, class, mname, args, dst, ctor)?;
                    }
                    Instr::CallStaticDynV {
                        dst,
                        class,
                        name,
                        args,
                    } => {
                        // ZEND_INIT_STATIC_METHOD_CALL checks the class first.
                        if let ClassRef::Dynamic(r) = class {
                            if !matches!(
                                self.reg_r(top, r)?,
                                Value::Str(_) | Value::Object(_) | Value::Closure(_)
                            ) {
                                return Err(Thrown::error(
                                    "Error",
                                    "Class name must be a valid object or a string",
                                ));
                            }
                        }
                        let mname = dyn_method_name(&self.reg_r(top, name)?)?;
                        self.call_static_args(top, class, mname, args, dst, false)?;
                    }

                    Instr::FetchConst {
                        dst,
                        name,
                        fallback,
                        site,
                    } => {
                        let site = site!(site);
                        let replaced = self.constants.replaced();
                        if let Some(at) = site.get().found_const(replaced) {
                            // SAFETY: the site was filled at this `replaced`.
                            set!(dst, unsafe { self.constants.at(at) }.clone());
                        }
                        self.fetch_const(top, proto, dst, (name, fallback), site)?
                    }

                    Instr::Ret { src } => {
                        // SAFETY: `fp` is the running frame.
                        if unsafe { self.return_direct(fp, src) } {
                            continue 'frame;
                        }
                        if unsafe { (*fp).capture } {
                            if let Some(v) = unsafe { self.return_captured(fp, src) } {
                                return Ok(v);
                            }
                        }
                        let mut v = self.reg_r(top, src)?;
                        // Enforce a declared return type (the callee's own file decides
                        // strict vs coercive).
                        if let (Some(ty), false) = (&proto.return_type, proto.is_generator) {
                            let ctx = self.stack[top].defining_class;
                            v = self.coerce_stringable(v, ty, proto.strict_types, ctx)?;
                            v = self.check_return_type(proto, top, v)?;
                            if let Value::Null = v {
                                v = self.return_undef_again(proto, top, src)?;
                            }
                        }
                        if let Some(done) = self.do_return(v) {
                            return Ok(done);
                        }
                    }
                    Instr::RetRef { src, kind } => {
                        let v = self.ret_ref_value(top, proto, src, kind)?;
                        if let Some(done) = self.do_return(v) {
                            return Ok(done);
                        }
                    }
                    Instr::RetNull | Instr::Halt => {
                        // SAFETY: `fp` is the running frame.
                        if unsafe { self.return_direct(fp, Reg::MAX) } {
                            continue 'frame;
                        }
                        if unsafe { (*fp).capture } {
                            if let Some(v) = unsafe { self.return_captured(fp, Reg::MAX) } {
                                return Ok(v);
                            }
                        }
                        if proto.return_type.is_some() && !proto.is_generator {
                            self.check_implicit_return(proto, top)?;
                        }
                        if let Some(done) = self.do_return(Value::Null) {
                            return Ok(done);
                        }
                    }
                    Instr::CreateGenerator => {
                        if let Some(done) = self.create_generator() {
                            return Ok(done);
                        }
                    }
                    Instr::Include { dst, path, kind } => {
                        let pv = self.reg_r(top, path)?;
                        let raw = match &pv {
                            Value::Object(_) | Value::Array(_) => self.to_string_vm(&pv)?,
                            v => conv::to_string_bytes(v),
                        };
                        let v = self.do_include(top, raw, kind)?;
                        self.reg_set(top, dst, v);
                    }
                    Instr::Exit { arg } => {
                        // php 8.4's exit(): no argument is status 0; otherwise
                        // Z_PARAM_STR_OR_LONG (a string is printed, status 0).
                        let code = if arg == Reg::MAX {
                            0
                        } else {
                            let v = deref(&self.reg_r(top, arg)?);
                            let strict = proto.strict_types;
                            match self.zpp_exit_status(&v, strict)? {
                                Value::Int(n) => n as i32,
                                v => {
                                    let s = conv::to_string_bytes(&v);
                                    if !s.is_empty() {
                                        // An output handler that throws makes
                                        // exit() throw instead (catchable).
                                        self.echo_out(&s)?;
                                    }
                                    0
                                }
                            }
                        };
                        return Err(Thrown::Exit(code));
                    }
                    Instr::Yield { dst, key, value } => {
                        self.exec_yield(top, proto, dst, key, value)?;
                        return Ok(Value::Null);
                    }
                    Instr::YieldFrom { dst, src, end } => {
                        if self.exec_yield_from(top, dst, src, end)? {
                            return Ok(Value::Null);
                        }
                    }
                    Instr::YieldValues { key, value } => {
                        self.exec_yield_values(top, key, value)?;
                        return Ok(Value::Null);
                    }
                }
                // Most arms leave the frame alone: go on with it. (Its
                // address and registers may still be others.)
                if self.stack.len() == top + 1 {
                    load_frame!();
                    poll_again!();
                    continue 'next;
                }
                continue 'frame;
            }
        }
    }

    fn eval_cmp(&mut self, kind: CmpKind, a: &Value, b: &Value) -> Result<Value, Thrown> {
        use std::cmp::Ordering;
        Ok(match kind {
            CmpKind::Eq => Value::Bool(self.compare_values(a, b)? == Ordering::Equal),
            CmpKind::Ne => Value::Bool(self.compare_values(a, b)? != Ordering::Equal),
            CmpKind::Identical => Value::Bool(ops::identical(a, b)?),
            CmpKind::NotIdentical => Value::Bool(!ops::identical(a, b)?),
            CmpKind::Lt => Value::Bool(self.compare_values(a, b)?.is_lt()),
            CmpKind::Le => Value::Bool(self.compare_values(a, b)?.is_le()),
            // php evaluates `a > b` as `b < a` (ZEND_IS_SMALLER with swapped
            // operands), so uncomparable pairs are false in both directions.
            CmpKind::Gt => Value::Bool(self.compare_values(b, a)?.is_lt()),
            CmpKind::Ge => Value::Bool(self.compare_values(b, a)?.is_le()),
            CmpKind::Spaceship => Value::Int(match self.compare_values(a, b)? {
                Ordering::Less => -1,
                Ordering::Equal => 0,
                Ordering::Greater => 1,
            }),
        })
    }

    /// Call a zero-argument method on an object (for the iterator protocol).
    fn call_iter_method(&mut self, h: &ObjectHandle, name: &[u8]) -> Result<Value, Thrown> {
        let cls = h.borrow().class;
        let m = self
            .lookup_method(cls, name)
            .ok_or_else(|| Thrown::error("Error", "Iterator method not found"))?;
        self.call_sync(&m, Some(h.clone()), cls, Vec::new())
    }

    /// `++` / `--` (`delta` +1 / -1): php's increment_function /
    /// decrement_function, diagnostics and Perl-style string increment
    /// included.
    pub(crate) fn inc_dec_vm(&mut self, v: &Value, delta: i64) -> Result<Value, Thrown> {
        let inc = delta > 0;
        let what = if inc { "Increment" } else { "Decrement" };
        match deref(v) {
            Value::Null if !inc => {
                self.diag(
                    builtins::E_WARNING,
                    "Decrement on type null has no effect, this will change in the next major version of PHP",
                )?;
                Ok(Value::Null)
            }
            Value::Bool(b) => {
                self.diag(
                    builtins::E_WARNING,
                    &format!(
                        "{what} on type bool has no effect, this will change in the next major version of PHP"
                    ),
                )?;
                Ok(Value::Bool(b))
            }
            Value::Str(s) if conv::numeric_string(s.as_bytes()).is_none() => {
                let b = s.as_bytes();
                if !inc {
                    if b.is_empty() {
                        self.diag(
                            builtins::E_DEPRECATED,
                            "Decrement on empty string is deprecated as non-numeric",
                        )?;
                        return Ok(Value::Int(-1));
                    }
                    self.diag(
                        builtins::E_DEPRECATED,
                        "Decrement on non-numeric string has no effect and is deprecated",
                    )?;
                    return Ok(Value::Str(s));
                }
                self.diag(
                    builtins::E_DEPRECATED,
                    "Increment on non-numeric string is deprecated, use str_increment() instead",
                )?;
                Ok(Value::str(perl_increment(b)))
            }
            arr @ (Value::Array(_) | Value::Resource(_) | Value::Closure(_)) => {
                Err(Thrown::type_error(format!(
                    "Cannot {} {}",
                    what.to_ascii_lowercase(),
                    rhp_builtins::zval_value_name(self, &arr)
                )))
            }
            // increment_function: `do_operation(ADD, 1)`, else the object
            // as a number (`cast_object(_IS_NUMBER)`), else a TypeError.
            obj @ Value::Object(_) => {
                let Value::Object(h) = &obj else {
                    unreachable!()
                };
                if let Some(f) = self.handlers_of(h).and_then(|t| t.do_operation) {
                    let op = if inc { Op::Add } else { Op::Sub };
                    if let Some(r) = f(self, op, &obj, Some(&Value::Int(1)))? {
                        return Ok(r);
                    }
                }
                match self.cast_object_vm(h, CastTarget::Number)? {
                    Some(n) => self.inc_dec_vm(&n, delta),
                    None => Err(Thrown::type_error(format!(
                        "Cannot {} {}",
                        what.to_ascii_lowercase(),
                        rhp_builtins::zval_value_name(self, &obj)
                    ))),
                }
            }
            other => Ok(inc_dec_value(&other, delta)),
        }
    }

    /// The entries `...$src` unpacks (ZEND_SEND_UNPACK when `args`, else
    /// ZEND_ADD_ARRAY_UNPACK): an array's elements as they are, or what a
    /// Traversable yields (numeric-string keys count as positional).
    /// ZEND_SEND_UNPACK's by-reference parameters (see
    /// [`Instr::ArgSpreadRef`]); the rest is [`Instr::ArgSpread`]'s.
    fn arg_spread_ref(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        arr: Reg,
        src: Reg,
        sig: u32,
    ) -> Result<(), Thrown> {
        let Value::Array(sig) = &proto.consts[sig as usize] else {
            return Ok(());
        };
        let sig: Vec<Value> = sig.values().cloned().collect();
        let fname = conv::to_string_bytes(&sig[0]);
        let variadic = matches!(sig[1], Value::Bool(true));
        let list = |v: &Value| match v {
            Value::Array(a) => a.values().cloned().collect(),
            _ => Vec::new(),
        };
        let flags: Vec<bool> = list(&sig[2])
            .iter()
            .map(|b| matches!(b, Value::Bool(true)))
            .collect();
        let names: Vec<Vec<u8>> = list(&sig[3]).iter().map(conv::to_string_bytes).collect();
        self.spread_by_ref(top, arr, src, &fname, variadic, &flags, &names)
    }

    /// ZEND_INIT_STATIC_METHOD_CALL checks the class operand first.
    fn check_class_operand(&mut self, top: usize, class: ClassRef) -> Result<(), Thrown> {
        if let ClassRef::Dynamic(r) = class {
            if !matches!(
                self.reg_r(top, r)?,
                Value::Str(_) | Value::Object(_) | Value::Closure(_)
            ) {
                return Err(Thrown::error(
                    "Error",
                    "Class name must be a valid object or a string",
                ));
            }
        }
        Ok(())
    }

    /// [`Instr::ArgSpreadRefDyn`]: the callee's parameters, asked now.
    #[cold]
    fn arg_spread_ref_dyn(
        &mut self,
        top: usize,
        arr: Reg,
        src: Reg,
        callee: Reg,
    ) -> Result<(), Thrown> {
        let c = self.reg_get(top, callee);
        let c = builtins::zend::closures::closure_invoke_of(&c).unwrap_or(c);
        let (fname, variadic, flags, names) = match self.callable_proto(&c) {
            Some((p, scope)) if p.params.iter().any(|q| q.by_ref) => (
                rhp_values::text::bytes(&self.func_display_name(&p, scope)).into_owned(),
                p.params.last().is_some_and(|q| q.variadic),
                p.params.iter().map(|q| q.by_ref).collect::<Vec<_>>(),
                p.params
                    .iter()
                    .map(|q| p.names[q.name as usize].as_bytes().to_vec())
                    .collect::<Vec<_>>(),
            ),
            Some(_) => (Vec::new(), false, Vec::new(), Vec::new()),
            None => match self.callable_builtin(&c) {
                Some((_, sig)) => (
                    sig.name.as_bytes().to_vec(),
                    sig.params.last().is_some_and(|q| q.variadic()),
                    sig.params.iter().map(|q| q.by_ref()).collect(),
                    sig.params
                        .iter()
                        .map(|q| q.name.as_bytes().to_vec())
                        .collect(),
                ),
                None => (Vec::new(), false, Vec::new(), Vec::new()),
            },
        };
        self.spread_by_ref(top, arr, src, &fname, variadic, &flags, &names)
    }

    #[allow(clippy::too_many_arguments)]
    fn spread_by_ref(
        &mut self,
        top: usize,
        arr: Reg,
        src: Reg,
        fname: &[u8],
        variadic: bool,
        flags: &[bool],
        names: &[Vec<u8>],
    ) -> Result<(), Thrown> {
        let by_ref = |p: usize| match flags.get(p) {
            Some(b) => *b,
            None => variadic && flags.last() == Some(&true),
        };
        // a named element's position
        let named_pos = |s: &[u8]| names.iter().position(|n| n.as_slice() == s);
        let source = match &self.stack[top].regs[src as usize] {
            Value::Ref(rc) if matches!(*rc.borrow(), Value::Array(_)) => Some(rc.clone()),
            _ => None,
        };
        // A traversable's elements warn as they are fetched.
        let mut at = match &self.stack[top].regs[arr as usize] {
            Value::Array(a) => a
                .iter()
                .filter(|(k, _)| matches!(k, ArrayKey::Int(_)))
                .count(),
            _ => 0,
        };
        let entries = self.unpack_entries(top, src, true, &mut |vm, k| {
            let p = match k {
                ArrayKey::Int(_) => {
                    at += 1;
                    at - 1
                }
                ArrayKey::Str(s) => match named_pos(s.as_bytes()) {
                    Some(p) => p,
                    None if variadic => flags.len().saturating_sub(1),
                    None => return Ok(()),
                },
            };
            // (Not for a parameter that prefers a reference.)
            use rhp_bytecode::signatures::Signature;
            let sig = rhp_bytecode::signatures::function(fname);
            if !by_ref(p) || sig.and_then(|s| s.param(p)).is_some_and(|q| q.prefer_ref()) {
                return Ok(());
            }
            let msg = format!(
                "Cannot pass by-reference argument {} of {}() by unpacking a Traversable, passing by-value instead",
                p + 1,
                lossless(fname)
            );
            vm.diag(builtins::E_WARNING, &msg)
        })?;
        let Value::Array(mut a) =
            std::mem::replace(&mut self.stack[top].regs[arr as usize], Value::Null)
        else {
            unreachable!("ArgSpreadRef target is the argument array")
        };
        let mut pos = a
            .iter()
            .filter(|(k, _)| matches!(k, ArrayKey::Int(_)))
            .count();
        for (k, iv) in entries {
            let at = match &k {
                ArrayKey::Int(_) => Some(pos),
                ArrayKey::Str(s) => {
                    if a.get(&k).is_some() {
                        return Err(Thrown::error(
                            "Error",
                            format!(
                                "Named parameter ${} overwrites previous argument",
                                lossless(s.as_bytes())
                            ),
                        ));
                    }
                    // an unknown name lands in a variadic parameter
                    named_pos(s.as_bytes())
                        .or_else(|| variadic.then(|| flags.len().saturating_sub(1)))
                }
            };
            let mut v = iv;
            if at.is_some_and(by_ref) {
                if let Some(rc) = &source {
                    // separated from other holders of the array
                    if let Value::Array(sa) = &mut *rc.borrow_mut() {
                        if let Some(slot) = sa.get_mut(&k) {
                            let cell = match slot {
                                Value::Ref(c) => c.clone(),
                                other => {
                                    let c = Rc::new(RefCell::new(std::mem::replace(
                                        other,
                                        Value::Null,
                                    )));
                                    *other = Value::Ref(c.clone());
                                    c
                                }
                            };
                            v = Value::Ref(cell);
                        }
                    }
                } else if !matches!(v, Value::Ref(_)) {
                    // (A traversable's element: a reference to a copy.)
                    v = Value::Ref(Rc::new(RefCell::new(v)));
                }
            }
            if let ArrayKey::Int(_) = k {
                a.push(v);
                pos += 1;
            } else {
                a.insert(k, v);
            }
        }
        self.stack[top].regs[arr as usize] = Value::Array(a);
        Ok(())
    }

    /// The elements ZEND_SEND_UNPACK (`args`) / ZEND_ADD_ARRAY_UNPACK take
    /// from `src`. `fetched` sees each key of a traversable before it moves
    /// on.
    fn unpack_entries(
        &mut self,
        top: usize,
        src: Reg,
        args: bool,
        fetched: &mut dyn FnMut(&mut Vm, &ArrayKey) -> Result<(), Thrown>,
    ) -> Result<Vec<(ArrayKey, Value)>, Thrown> {
        let v = self.reg_r(top, src)?;
        let h = match v {
            // ZEND_ADD_ARRAY_UNPACK copies a reference only the source
            // holds as its value.
            Value::Array(a) if !args => {
                return Ok(a
                    .iter()
                    .map(|(k, v)| (k.clone(), rhp_values::ops::copy_elem(v)))
                    .collect())
            }
            Value::Array(a) => return Ok(a.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
            Value::Object(h) if self.class_implements(h.borrow().class, b"Traversable") => h,
            other => {
                let msg = format!(
                    "Only arrays and Traversables can be unpacked, {} given",
                    rhp_builtins::zval_value_name(self, &other)
                );
                return Err(
                    if args || matches!(other, Value::Object(_) | Value::Closure(_)) {
                        Thrown::type_error(msg)
                    } else {
                        Thrown::error("Error", msg)
                    },
                );
            }
        };
        let it = self.unwrap_aggregate(h)?;
        let id = it.borrow().id;
        let is_gen = self.generators.contains_key(&id);
        let mut out = Vec::new();
        let mut have_named = false;
        if is_gen {
            self.gen_check_open(id)?;
            self.gen_rewind(id)?;
        } else {
            self.call_iter_method(&it, b"rewind")?;
        }
        loop {
            let (k, v) = if is_gen {
                match self.gen_fetch(id)? {
                    Some(kv) => kv,
                    None => break,
                }
            } else {
                if !conv::to_bool(&self.call_iter_method(&it, b"valid")?) {
                    break;
                }
                let v = self.call_iter_method(&it, b"current")?;
                let k = self.call_iter_method(&it, b"key")?;
                (k, v)
            };
            let key = match deref(&k) {
                Value::Int(n) => ArrayKey::Int(n),
                Value::Str(s) => ArrayKey::from_php_str(&s),
                _ => {
                    return Err(Thrown::error(
                        "Error",
                        if args {
                            "Keys must be of type int|string during argument unpacking"
                        } else {
                            "Keys must be of type int|string during array unpacking"
                        },
                    ))
                }
            };
            if args {
                match key {
                    ArrayKey::Str(_) => have_named = true,
                    ArrayKey::Int(_) if have_named => {
                        return Err(Thrown::error(
                            "Error",
                            "Cannot use positional argument after named argument during unpacking",
                        ))
                    }
                    ArrayKey::Int(_) => {}
                }
            }
            fetched(self, &key)?;
            out.push((key, deref(&v)));
            if is_gen {
                self.advance_gen(id)?;
            } else {
                self.call_iter_method(&it, b"next")?;
            }
        }
        Ok(out)
    }

    /// Binary op that may throw (arithmetic). Two numbers take the operator
    /// directly; anything else goes through [`Vm::bin_slow`].
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn bin(
        &mut self,
        top: usize,
        dst: Reg,
        a: Reg,
        b: Reg,
        op: Op,
        f: fn(&Value, &Value) -> Result<Value, Thrown>,
    ) -> Result<(), Thrown> {
        let (x, y) = self.bin_operands(top, dst, a, b)?;
        if matches!(x, Value::Int(_) | Value::Float(_))
            && matches!(y, Value::Int(_) | Value::Float(_))
        {
            let v = match f(&x, &y) {
                Ok(v) => v,
                Err(e) => return Err(self.compound_failed(top, dst, a, e)),
            };
            self.reg_set(top, dst, v);
            Ok(())
        } else {
            let v = match self.bin_slow(op, f, &x, &y) {
                Ok(v) => v,
                Err(e) => return Err(self.compound_failed(top, dst, a, e)),
            };
            drop((x, y));
            self.free_bin_operands(top, dst, a, b, v)
        }
    }

    /// The operands of binary op `dst = a <op> b`. `$a <op>= $b` compiles to
    /// the op followed by `Assign` back to `$a`; php's ZEND_ASSIGN_OP reads
    /// op2 first, so with both undefined `$b` warns first (and reads as
    /// null whatever the handler did).
    fn bin_operands(
        &mut self,
        top: usize,
        dst: Reg,
        a: Reg,
        b: Reg,
    ) -> Result<(Value, Value), Thrown> {
        if self.stack[top].regs[a as usize].is_undef() {
            return self.bin_operands_undef(top, dst, a, b);
        }
        let x = match self.reg_r(top, a) {
            Ok(x) => x,
            Err(e) => return Err(self.compound_undef(top, dst, a, b, e)),
        };
        match self.reg_r(top, b) {
            Ok(y) => Ok((x, y)),
            Err(e) => Err(self.compound_undef(top, dst, a, b, e)),
        }
    }

    #[cold]
    #[inline(never)]
    fn bin_operands_undef(
        &mut self,
        top: usize,
        dst: Reg,
        a: Reg,
        b: Reg,
    ) -> Result<(Value, Value), Thrown> {
        let f = &self.stack[top];
        let compound = matches!(f.proto.code.get(f.pc()),
            Some(Instr::AssignOp { cv, src }) if *cv == a && *src == dst);
        let first = if compound && a != b { b } else { a };
        let mut read = |r: Reg| match self.reg_r(top, r) {
            Ok(v) => Ok(v),
            Err(e) => Err(self.compound_undef(top, dst, a, b, e)),
        };
        let x = read(first)?;
        let y = read(if first == a { b } else { a })?;
        Ok(if first == a { (x, y) } else { (y, x) })
    }

    /// The error handler threw `e` on an undefined operand of `a <op> b`:
    /// in a compound assignment php computes with null and assigns the
    /// result all the same.
    #[cold]
    #[inline(never)]
    fn compound_undef(&mut self, top: usize, dst: Reg, a: Reg, b: Reg, e: Thrown) -> Thrown {
        let (pc, proto) = (self.stack[top].pc(), self.stack[top].proto.clone());
        let cv = match proto.code.get(pc) {
            Some(Instr::AssignOp { cv, src }) if *cv == a && *src == dst => Some(*cv),
            Some(Instr::AssignLval { src, dst: d }) if *src == dst && *d == dst => None,
            _ => return e,
        };
        self.go_on(e, |vm| {
            let (x, y) = (vm.reg_r(top, a)?, vm.reg_r(top, b)?);
            vm.compound_compute(top, pc, (dst, a), cv, x, y)
        })
    }

    /// `$o->p <op>= $undef`, with the open cursor at `$o->p`: the operand's
    /// warning, the read (into `cur`), the operator and the write, up to
    /// and with its `AssignLval`.
    #[cold]
    #[inline(never)]
    pub(crate) fn compound_undef_operand(
        &mut self,
        top: usize,
        cur: Reg,
        res: Reg,
        operand: Reg,
    ) -> Result<(), Thrown> {
        let pc = self.stack[top].pc() + 1;
        let run = |vm: &mut Self| {
            let x = vm.cursor_read(top)?;
            vm.reg_set(top, cur, x.clone());
            vm.compound_compute(top, pc, (res, cur), None, x, Value::Null)
        };
        let steps = self.cursor_steps.clone();
        if let Err(e) = self.undef_cv(top, operand) {
            self.cursor_steps = steps;
            return Err(self.go_on(e, run));
        }
        self.cursor_steps = steps;
        run(self)?;
        self.stack[top].set_pc(pc + 1);
        Ok(())
    }

    /// The operator before `pc` on `x` and `y`, and its compound
    /// assignment's write: to the variable `cv`, or where the open cursor
    /// is. The registers are the operator's result and first operand.
    fn compound_compute(
        &mut self,
        top: usize,
        pc: usize,
        (dst, a): (Reg, Reg),
        cv: Option<Reg>,
        x: Value,
        y: Value,
    ) -> Result<(), Thrown> {
        let vm = self;
        let proto = vm.stack[top].proto.clone();
        let v = match proto.code[pc - 1] {
            Instr::Add { .. } => vm.bin_slow(Op::Add, ops::add, &x, &y),
            Instr::Sub { .. } => vm.bin_slow(Op::Sub, ops::sub, &x, &y),
            Instr::Mul { .. } => vm.bin_slow(Op::Mul, ops::mul, &x, &y),
            Instr::Div { .. } => vm.bin_slow(Op::Div, ops::div, &x, &y),
            Instr::Mod { .. } => vm.long_op(Op::Mod, &x, &y),
            Instr::BitAnd { .. } => vm.long_op(Op::BitAnd, &x, &y),
            Instr::BitOr { .. } => vm.long_op(Op::BitOr, &x, &y),
            Instr::BitXor { .. } => vm.long_op(Op::BitXor, &x, &y),
            Instr::Shl { .. } => vm.long_op(Op::Shl, &x, &y),
            Instr::Shr { .. } => vm.long_op(Op::Shr, &x, &y),
            Instr::Pow { .. } => vm.pow_op(&x, &y),
            _ => vm.concat_object(&x, &y),
        };
        let v = match v {
            Ok(v) => v,
            Err(n) => return Err(vm.compound_failed(top, dst, a, n)),
        };
        if let Some(cv) = cv {
            return vm.cv_assign(top, cv, v);
        }
        let steps = std::mem::take(&mut vm.cursor_steps);
        let v = if vm.cursor_static.is_some() {
            vm.cursor_static_check(top, &steps, StaticOp::Assign, v)?
        } else {
            v
        };
        vm.typed_write_result = None;
        let r = vm.cursor_write(top, &steps, v.clone());
        let v = vm.typed_write_result.take().unwrap_or(v);
        vm.cursor_release();
        vm.reg_set(top, dst, v);
        r
    }

    /// The fetch of a compound assignment's property threw `e` from the
    /// error handler: the operator and the write still run, on null.
    #[cold]
    #[inline(never)]
    pub(crate) fn compound_after_fetch(&mut self, top: usize, cur: Reg, e: Thrown) -> Thrown {
        let pc = self.stack[top].pc();
        let Some((dst, a, b)) = self.stack[top].proto.code.get(pc).and_then(bin_regs) else {
            return e;
        };
        self.reg_set(top, cur, Value::Null);
        self.stack[top].set_pc(pc + 1);
        let e = self.compound_undef(top, dst, a, b, e);
        self.stack[top].set_pc(pc);
        e
    }

    /// The operator of `dst = a <op> b` threw `e`: a compound assignment to
    /// a typed property or reference stores "no value" all the same
    /// ([`Vm::store_failed_op`]).
    #[cold]
    #[inline(never)]
    fn compound_failed(&mut self, top: usize, dst: Reg, a: Reg, e: Thrown) -> Thrown {
        let f = &self.stack[top];
        let cv = match f.proto.code.get(f.pc()) {
            Some(Instr::AssignOp { cv, src }) if *cv == a && *src == dst => Some(*cv),
            Some(Instr::AssignLval { src, dst: d }) if *src == dst && *d == dst => None,
            _ => return e,
        };
        // (`.=` on a string works in place, which leaves it as it is.)
        if matches!(f.proto.code[f.pc() - 1], Instr::Concat { .. })
            && matches!(deref(&f.regs[a as usize]), Value::Str(_))
        {
            return e;
        }
        match self.failed_op_target(top, cv) {
            Some(t) => self.go_on(e, |vm| vm.store_failed_op(top, t)),
            None => e,
        }
    }

    /// `$cv = $src` where the error handler threw `e` on the undefined
    /// source: php assigns null all the same.
    #[cold]
    #[inline(never)]
    fn assign_after_throw(&mut self, top: usize, cv: Reg, src: Reg, e: Thrown) -> Thrown {
        self.go_on(e, |vm| vm.assign_maybe_typed(top, cv, src, Value::Null))
    }

    /// Finish an instruction whose diagnostic made the error handler throw
    /// `e`, as php does with `EG(exception)` set: `f` does the rest, its
    /// diagnostics reach no handler, no PHP code runs, and an error of its
    /// own gets `e` as its previous one.
    #[cold]
    #[inline(never)]
    pub(crate) fn go_on(
        &mut self,
        e: Thrown,
        f: impl FnOnce(&mut Self) -> Result<(), Thrown>,
    ) -> Thrown {
        if !matches!(e, Thrown::Error { .. } | Thrown::Object(_)) {
            return e;
        }
        let e = self.materialize(e, None);
        let outer = self.pending_throw.replace(e.clone());
        let held = std::mem::replace(&mut self.hold_throw, true);
        let r = f(self);
        self.hold_throw = held;
        let left = std::mem::replace(&mut self.pending_throw, outer);
        // What the store released goes before the exception unwinds.
        if !held && (self.dtor_check || self.releases.any) && !self.destructibles.is_empty() {
            if let Err(n) = self.collect_due() {
                return rhp_builtins::Host::chain_thrown(self, n, e);
            }
        }
        match (r, left) {
            (Ok(()), _) => e,
            (Err(n), Some(_)) => rhp_builtins::Host::chain_thrown(self, n, e),
            (Err(n), None) => n,
        }
    }

    /// `% << >> | & ^` past the int fast path: `long_op` (compare.rs).
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn bin_inf(&mut self, top: usize, dst: Reg, a: Reg, b: Reg, op: Op) -> Result<(), Thrown> {
        let (x, y) = self.bin_operands(top, dst, a, b)?;
        let v = match self.long_op(op, &x, &y) {
            Ok(v) => v,
            Err(e) => return Err(self.compound_failed(top, dst, a, e)),
        };
        drop((x, y));
        self.free_bin_operands(top, dst, a, b, v)
    }

    /// Store a binary operator's result `v` and free the temporaries it
    /// consumed (FREE_OP). A compound assignment's operands go only after
    /// its store, as php frees OP_DATA last: an `AssignLval` frees them
    /// (`compound_free`), and a variable's `Assign` runs here first (the
    /// compiler puts its result register before the operand's).
    #[inline(never)]
    fn free_bin_operands(
        &mut self,
        top: usize,
        dst: Reg,
        a: Reg,
        b: Reg,
        v: Value,
    ) -> Result<(), Thrown> {
        let n = self.stack[top].proto.num_cvs;
        let held = |vm: &Self, r: Reg| {
            r >= n
                && matches!(
                    vm.stack[top].regs[r as usize],
                    Value::Object(_) | Value::Array(_) | Value::Closure(_)
                )
        };
        if held(self, a) || held(self, b) {
            let pc = self.stack[top].pc();
            match self.stack[top].proto.code.get(pc).copied() {
                Some(Instr::AssignLval { src, dst: d }) if src == dst && d == dst => {
                    self.reg_set(top, dst, v);
                    self.compound_free = Some((a, b));
                    return Ok(());
                }
                Some(Instr::AssignOp { cv, src }) if src == dst && cv == a => {
                    self.reg_set(top, dst, v.clone());
                    self.stack[top].set_pc(pc + 1);
                    if self.typed_refs.is_empty()
                        || !matches!(self.stack[top].regs[cv as usize], Value::Ref(_))
                    {
                        self.cv_assign_fast(top, cv, v);
                    } else {
                        self.assign_maybe_typed(top, cv, dst, v)?;
                    }
                    self.free_tmp(top, n, b);
                    return Ok(());
                }
                _ => {}
            }
        }
        self.free_tmp(top, n, a);
        self.free_tmp(top, n, b);
        self.reg_set(top, dst, v);
        Ok(())
    }

    /// `echo` / `print` / inline HTML: write through the output layer; an
    /// exception an output handler threw, or one from the
    /// `header_register_callback` callback the first output byte ran,
    /// surfaces at the statement.
    fn echo_out(&mut self, bytes: &[u8]) -> Result<(), Thrown> {
        self.output_write(bytes);
        match self.pending_throw.take() {
            Some(t) => Err(t),
            None => Ok(()),
        }
    }

    /// Print `v`, a string as it is.
    fn echo_value(&mut self, v: &Value) -> Result<(), Thrown> {
        if let Value::Str(s) = v {
            return self.echo_out(s.as_bytes());
        }
        let bytes = self.to_string_vm(v)?;
        self.echo_out(&bytes)
    }

    /// zend_register_constant's refusal: the name is a defined constant,
    /// `true` / `false` / `null` (any case) or `__COMPILER_HALT_OFFSET__`.
    pub(crate) fn const_taken(&self, name: &[u8]) -> bool {
        self.const_exists(name)
            || name == b"__COMPILER_HALT_OFFSET__"
            || [&b"true"[..], b"false", b"null"]
                .iter()
                .any(|s| name.eq_ignore_ascii_case(s))
    }

    /// A compound assignment whose read-modify-write fetch was dropped
    /// (see `rw_aborted`): skip the operator and its `AssignLval`; the
    /// expression is null.
    #[cold]
    pub(crate) fn rw_abort_compound(&mut self, top: usize, proto: &FunctionProto) {
        self.rw_aborted = false;
        self.cursor_steps.clear();
        self.cursor_release();
        let mut pc = self.stack[top].pc();
        while let Some(i) = proto.code.get(pc) {
            pc += 1;
            if let Instr::AssignLval { dst, .. } = *i {
                self.reg_set(top, dst, Value::Null);
                break;
            }
        }
        self.stack[top].set_pc(pc);
    }

    /// The class's native `ce->get_iterator`, unless a user class overrode
    /// `getIterator()` (zend_implement_aggregate then switches to
    /// zend_user_it_get_new_iterator), or, for an Iterator, one of its
    /// methods (zend_implement_iterator: zend_user_it_get_iterator).
    pub(crate) fn native_get_iterator(
        &self,
        h: &ObjectHandle,
    ) -> Option<rhp_builtins::zend::object_handlers::GetIteratorFn> {
        let f = self.handlers_of(h).and_then(|t| t.get_iterator)?;
        let cls = h.borrow().class;
        let user = |name: &[u8]| {
            self.lookup_method(cls, name)
                .is_some_and(|m| !self.is_internal_class(m.defining_class))
        };
        if user(b"getiterator") {
            return None;
        }
        if self.class_implements(cls, b"Iterator")
            && [&b"rewind"[..], b"valid", b"key", b"current", b"next"]
                .into_iter()
                .any(user)
        {
            return None;
        }
        Some(f)
    }

    /// zend_user_it_get_new_iterator: follow `getIterator()` until an object
    /// that is not an IteratorAggregate; a result that is not Traversable
    /// (or the aggregate itself) throws.
    fn unwrap_aggregate(&mut self, h: ObjectHandle) -> Result<ObjectHandle, Thrown> {
        if let Some(f) = self.native_get_iterator(&h) {
            // ce->get_iterator: an InternalIterator.
            return f(self, &h, false);
        }
        let mut it = h;
        while self.class_implements(it.borrow().class, b"IteratorAggregate") {
            match self.call_iter_method(&it, b"getiterator")? {
                Value::Object(next)
                    if self.class_implements(next.borrow().class, b"Traversable")
                        && !Rc::ptr_eq(&next, &it) =>
                {
                    it = next
                }
                _ => {
                    let cls = it.borrow().class;
                    return Err(Thrown::error(
                        "Exception",
                        format!(
                            "Objects returned by {}::getIterator() must be traversable or implement interface Iterator",
                            lossless(self.class(cls).name.as_bytes())
                        ),
                    ));
                }
            }
        }
        Ok(it)
    }

    /// `FeReset`: start a by-value foreach over `src`.
    fn fe_reset(
        &mut self,
        top: usize,
        arr_reg: Reg,
        pos_reg: Reg,
        src: Reg,
        end: Pc,
        delegate: bool,
    ) -> Result<(), Thrown> {
        match self.reg_r(top, src)? {
            Value::Array(a) if !a.is_empty() => {
                self.reg_set(top, arr_reg, Value::Array(a));
                self.reg_set(top, pos_reg, Value::Int(0));
            }
            Value::Object(h) => {
                // Resolve the thing we actually iterate: IteratorAggregate
                // delegates to getIterator(); Generators / Iterators drive
                // the protocol in FeFetch; a plain object iterates its
                // accessible properties (snapshotted to an array).
                // A get_iterator iterator object already holds the handle.
                let internal = self.native_get_iterator(&h).is_some();
                let id = h.borrow().id;
                let obj = self.unwrap_aggregate(h)?;
                let oid = obj.borrow().id;
                // (a get_iterator that only checks answers the object: its
                // methods are the funcs)
                let internal = internal && oid != id;
                let (obj, internal) = match self.native_get_iterator(&obj) {
                    Some(f) if oid != id && !internal => {
                        let it = f(self, &obj, false)?;
                        let made = !Rc::ptr_eq(&it, &obj);
                        (it, made)
                    }
                    _ => (obj, internal),
                };
                let oid = obj.borrow().id;
                let ocls = obj.borrow().class;
                if self.generators.contains_key(&oid) {
                    // (`yield from` an aggregate's Generator iterates it
                    // like foreach.)
                    let _ = delegate;
                    self.gen_check_open(oid)?;
                    self.fe_iter_handle(top, pos_reg, ocls);
                    // (Held by the register alone, as in fe_fetch_slow.)
                    self.reg_set(top, arr_reg, Value::Object(obj));
                    if let Err(t) = self.gen_rewind(oid) {
                        let slot = &mut self.stack[top].regs[arr_reg as usize];
                        // (`src` keeps its own.)
                        let held = match src == arr_reg {
                            true => slot.clone(),
                            false => std::mem::replace(slot, Value::Null),
                        };
                        if let Value::Object(obj) = held {
                            self.fe_reset_failed(top, pos_reg, obj);
                        }
                        return Err(t);
                    }
                    self.reg_set(top, pos_reg, Value::Int(0));
                } else if internal {
                    // ce->get_iterator's iterator, which no PHP code can
                    // reach: FE_FETCH runs its funcs directly. `pos_reg`
                    // is the fetched-once flag.
                    use builtins::zend::internal_iterator::{step, Step};
                    step(self, &obj, Step::Rewind)?;
                    self.reg_set(top, arr_reg, Value::Object(obj));
                    self.reg_set(top, pos_reg, Value::Bool(false));
                } else if self.class_implements(ocls, b"Iterator") {
                    self.fe_iter_handle(top, pos_reg, ocls);
                    if let Some(made) = self.handlers_of(&obj).and_then(|t| t.iterator_made) {
                        if self.native_get_iterator(&obj).is_some() {
                            self.fe_iter_dtor(top, pos_reg, &obj, made)?;
                        }
                    }
                    let valid = self
                        .call_iter_method(&obj, b"rewind")
                        .and_then(|_| self.call_iter_method(&obj, b"valid"));
                    let valid = match valid {
                        Ok(v) => conv::to_bool(&v),
                        Err(t) => {
                            self.fe_reset_failed(top, pos_reg, obj);
                            return Err(t);
                        }
                    };
                    self.reg_set(top, arr_reg, Value::Object(obj));
                    self.reg_set(top, pos_reg, Value::Int(0));
                    if !valid {
                        self.stack[top].set_pc(end as usize);
                    }
                } else if self.iterates_hooked(ocls) {
                    let obj = self.lazy_props_object(&obj)?;
                    self.fe_iter_handle(top, pos_reg, ocls);
                    let scope = self.stack[top].defining_class;
                    let st = self.hooked_iter_state(&obj, scope);
                    self.reg_set(top, arr_reg, Value::Object(obj));
                    self.reg_set(top, pos_reg, st);
                } else if let Some(t) = match self.live_properties(&obj) {
                    true => None,
                    false => self.foreach_table(&obj)?,
                } {
                    self.reg_set(top, arr_reg, Value::Array(t));
                    self.reg_set(top, pos_reg, Value::Int(0));
                } else {
                    // A plain object iterates its live property table
                    // through a HashTable iterator (FE_RESET_R).
                    let obj = self.lazy_props_object(&obj)?;
                    if obj.borrow().props().is_empty() {
                        self.reg_set(top, pos_reg, Value::Null);
                        self.stack[top].set_pc(end as usize);
                    } else {
                        let id = rhp_values::next_ht_iter_id();
                        obj.borrow_mut().prop_iter_set(id, 0);
                        self.reg_set(top, arr_reg, Value::Object(obj));
                        self.reg_set(top, pos_reg, Value::Int(id as i64));
                        self.fe_track(top, pos_reg, arr_reg, false, id);
                    }
                }
            }
            // An empty array skips the loop; anything else warns too.
            v => {
                self.reg_set(top, pos_reg, Value::Null);
                // (A Closure is an object without properties.)
                if !matches!(v, Value::Array(_) | Value::Closure(_)) {
                    self.foreach_type_warning(&v)?;
                }
                self.stack[top].set_pc(end as usize);
            }
        }
        Ok(())
    }

    /// Whether foreach walks `obj`'s property table itself, although its
    /// class has a `get_properties` (which runs now).
    fn live_properties(&self, obj: &ObjectHandle) -> bool {
        let handlers = self.class(obj.borrow().class).handlers;
        handlers
            .and_then(|t| t.property)
            .is_some_and(|p| (p.get_properties)(obj))
    }

    /// The table foreach walks for an object whose `get_properties` handler
    /// makes one ([`ObjectHandlers::foreach_properties`]).
    ///
    /// [`ObjectHandlers::foreach_properties`]: builtins::zend::object_handlers::ObjectHandlers::foreach_properties
    fn foreach_table(
        &mut self,
        obj: &rhp_values::ObjectHandle,
    ) -> Result<Option<PhpArray>, Thrown> {
        use builtins::zend::object_handlers::PropPurpose;
        let handlers = self.class(obj.borrow().class).handlers;
        match handlers
            .filter(|h| h.foreach_properties)
            .and_then(|h| h.get_properties_for)
        {
            Some(f) => f(self, obj, PropPurpose::GetObjectVars),
            None => Ok(None),
        }
    }

    /// ZEND_FE_RESET_R/RW on something that is neither an array nor an object.
    #[cold]
    fn foreach_type_warning(&mut self, v: &Value) -> Result<(), Thrown> {
        let msg = format!(
            "foreach() argument must be of type array|object, {} given",
            builtins::zval_value_name(self, v)
        );
        self.diag(builtins::E_WARNING, &msg)
    }

    /// `FeFetch` over an array into variables, those that hold a reference no
    /// typed property is bound to included: ZEND_FE_FETCH_R's straight line,
    /// and with a key.
    ///
    /// # Safety
    /// `regs` is the register file of the running frame, whose body is
    /// `proto`, and `at` are its registers for the array, the position, the
    /// key (or `Reg::MAX`) and the value.
    #[inline(always)]
    unsafe fn fe_fetch_direct(
        &mut self,
        proto: &FunctionProto,
        regs: *mut Value,
        [arr, pos, key, val]: [Reg; 4],
    ) -> FeStep {
        let (Value::Array(a), Value::Int(at)) =
            (&*regs.add(arr as usize), &mut *regs.add(pos as usize))
        else {
            return FeStep::Other;
        };
        let Some((p, k, v)) = a.data().element_from(*at as usize) else {
            return FeStep::End;
        };
        let checked = |r: Reg| matches!(*regs.add(r as usize), Value::Ref(_));
        if !self.typed_refs.is_empty() && (checked(val) || (key != Reg::MAX && checked(key))) {
            return FeStep::Other;
        }
        *at = p as i64 + 1;
        let v = match v {
            Value::Ref(rc) => rc.borrow().clone(),
            v => v.clone(),
        };
        let k = (key != Reg::MAX).then(|| match k {
            KeyAt::Int(n) => Value::Int(n),
            KeyAt::Str(s) => Value::Str(s.clone()),
        });
        if self.put_cv(proto, regs.add(val as usize), v) && k.is_some() && self.releases.any {
            return FeStep::Value;
        }
        if let Some(k) = k {
            self.put_cv(proto, regs.add(key as usize), k);
        }
        FeStep::Element
    }

    /// The key of the element [`Vm::fe_fetch_direct`] gave the value of.
    #[cold]
    #[inline(never)]
    fn fe_late_key(&mut self, top: usize, arr: Reg, pos: Reg, key: Reg) -> Result<(), Thrown> {
        let regs = &self.stack[top].regs;
        let (Value::Array(a), Value::Int(next)) = (&regs[arr as usize], &regs[pos as usize]) else {
            return Ok(());
        };
        let Some((_, k, _)) = a.fetch_from(*next as usize - 1) else {
            return Ok(());
        };
        let k = k.to_value();
        self.fe_assign_key(top, key, k)
    }

    /// Assign a foreach's key: in php an instruction of its own (ZEND_ASSIGN)
    /// after the fetch, which has fetched the key, assigned the value and run
    /// the destructor of what that replaced.
    #[inline]
    fn fe_assign_key(&mut self, top: usize, key: Reg, k: Value) -> Result<(), Thrown> {
        self.collect_yielded()?;
        self.cv_assign(top, key, k)
    }

    /// Put `v` in the variable at `slot`, or what it refers to. Whether that
    /// let go of more than a scalar or a string.
    ///
    /// # Safety
    /// It is a variable of the running frame, whose body is `proto`.
    #[inline(always)]
    unsafe fn put_cv(&mut self, proto: &FunctionProto, slot: *mut Value, v: Value) -> bool {
        let old = match &*slot {
            Value::Ref(rc) => rc.replace(v),
            _ => std::ptr::replace(slot, v),
        };
        match old {
            Value::Str(s) => drop(s),
            old if is_scalar(&old) => std::mem::forget(old),
            old => {
                self.release_reg(old, true, proto);
                return true;
            }
        }
        false
    }

    /// `FeFetch`: bind the next key/value of a by-value foreach, or jump to `end`.
    #[inline]
    fn fe_fetch(
        &mut self,
        top: usize,
        arr_reg: Reg,
        pos_reg: Reg,
        key_cv: Reg,
        val_cv: Reg,
        end: Pc,
    ) -> Result<(), Thrown> {
        // The hot case: an array snapshot, by position.
        let regs = &self.stack[top].regs;
        if let (Value::Array(a), Value::Int(pos)) =
            (&regs[arr_reg as usize], &regs[pos_reg as usize])
        {
            match a.fetch_from(*pos as usize) {
                Some((pos, k, v)) => {
                    let v = deref(v);
                    // Bind as a PHP variable: if the loop var is still a
                    // reference (e.g. left over from a prior by-ref loop),
                    // write through it — matching PHP's foreach gotcha.
                    let k = (key_cv != Reg::MAX).then(|| k.to_value());
                    self.stack[top].regs[pos_reg as usize] = Value::Int((pos + 1) as i64);
                    self.cv_assign(top, val_cv, v)?;
                    if let Some(k) = k {
                        self.fe_assign_key(top, key_cv, k)?;
                    }
                }
                None => self.stack[top].set_pc(end as usize),
            }
            return Ok(());
        }
        self.fe_fetch_slow(top, arr_reg, pos_reg, key_cv, val_cv, end)
    }

    /// `FeFetch` over an object (or a register left empty).
    #[inline(never)]
    fn fe_fetch_slow(
        &mut self,
        top: usize,
        arr_reg: Reg,
        pos_reg: Reg,
        key_cv: Reg,
        val_cv: Reg,
        end: Pc,
    ) -> Result<(), Thrown> {
        // Generator mode. The advance happens at the TOP of each
        // iteration except the first, so the generator's post-yield
        // code runs *after* the loop body (unlike an array's pos++).
        // `pos_reg` is 0 on the first fetch, 1 thereafter.
        if let Value::Object(h) = self.reg_get(top, arr_reg) {
            let id = h.borrow().id;
            if self.generators.contains_key(&id) {
                // (The loop's register holds it: the collector sees that one
                // when a fiber suspends in the generator.)
                drop(h);
                let first = matches!(self.reg_get(top, pos_reg), Value::Int(0));
                if !first {
                    self.advance_gen(id)?;
                }
                if let Some((k, v)) = self.gen_fetch(id)? {
                    let v = deref(&v);
                    self.cv_assign(top, val_cv, v)?;
                    if key_cv != Reg::MAX {
                        self.fe_assign_key(top, key_cv, k)?;
                    }
                    self.reg_set(top, pos_reg, Value::Int(1));
                } else {
                    self.stack[top].set_pc(end as usize);
                }
                return Ok(());
            }
            // A hooked plain object (see FeReset).
            let st = &self.stack[top].regs[pos_reg as usize];
            if let Value::Array(_) = st {
                let st = st.clone();
                match self.hooked_iter_next(&h, &st, false)? {
                    Some((st, k, v)) => {
                        self.cv_assign(top, val_cv, v)?;
                        if key_cv != Reg::MAX {
                            self.fe_assign_key(top, key_cv, k)?;
                        }
                        self.reg_set(top, pos_reg, st);
                    }
                    None => self.stack[top].set_pc(end as usize),
                }
                return Ok(());
            }
            // A get_iterator iterator (see FeReset).
            if let Value::Bool(fetched) = self.reg_get(top, pos_reg) {
                let regs = (arr_reg, pos_reg);
                return self.fe_fetch_internal(top, regs, key_cv, val_cv, end, &h, fetched);
            }
            // User Iterator object: rewind()/valid()/current()/key()/next().
            if self.class_implements(h.borrow().class, b"Iterator") {
                let first = matches!(self.stack[top].regs[pos_reg as usize], Value::Int(0));
                // (The first valid() is FeReset's.)
                let valid = first || {
                    self.fe_free_current(top, arr_reg)?;
                    self.call_iter_method(&h, b"next")?;
                    conv::to_bool(&self.call_iter_method(&h, b"valid")?)
                };
                if !valid {
                    self.stack[top].set_pc(end as usize);
                } else {
                    let v = self.call_iter_method(&h, b"current")?;
                    // (php_sxe_iterator's data is that object's own hold.)
                    if !builtins::is_sxe_object(&Value::Object(h.clone())) {
                        self.fe_keep_current(top, arr_reg, &v);
                    }
                    self.reg_set(top, pos_reg, Value::Int(1));
                    // (The variables are set once the key is there too.)
                    let k = match key_cv {
                        Reg::MAX => None,
                        _ => Some(self.call_iter_method(&h, b"key")?),
                    };
                    self.cv_assign(top, val_cv, deref(&v))?;
                    if let Some(k) = k {
                        self.fe_assign_key(top, key_cv, deref(&k))?;
                    }
                }
                return Ok(());
            }
            // A plain object: the next accessible property (see FeReset).
            let Value::Int(id) = self.reg_get(top, pos_reg) else {
                self.stack[top].set_pc(end as usize);
                return Ok(());
            };
            match self.prop_iter_next(top, &h, id as u32, false)? {
                Some((k, v)) => {
                    self.cv_assign(top, val_cv, v)?;
                    if key_cv != Reg::MAX {
                        self.fe_assign_key(top, key_cv, k)?;
                    }
                }
                None => self.stack[top].set_pc(end as usize),
            }
            return Ok(());
        }
        self.stack[top].set_pc(end as usize);
        Ok(())
    }

    /// zend_user_it_get_current_data: the iterator keeps what `current()`
    /// gave until it moves, in the register before `arr_reg` (see
    /// `FeReset`).
    #[inline]
    fn fe_keep_current(&mut self, top: usize, arr_reg: Reg, v: &Value) {
        let kept = match v {
            Value::Object(_) | Value::Array(_) | Value::Closure(_) | Value::Ref(_) => v.clone(),
            _ => Value::Null,
        };
        self.stack[top].regs[arr_reg as usize - 1] = kept;
    }

    /// zend_user_it_invalidate_current.
    fn fe_free_current(&mut self, top: usize, arr_reg: Reg) -> Result<(), Thrown> {
        self.fe_drop_current(top, arr_reg);
        if self.dtor_check | self.releases.any {
            self.collect_due()?;
        }
        Ok(())
    }

    #[inline]
    fn fe_drop_current(&mut self, top: usize, arr_reg: Reg) {
        let slot = &mut self.stack[top].regs[arr_reg as usize - 1];
        if is_scalar(slot) {
            return;
        }
        let old = std::mem::replace(slot, Value::Null);
        self.note_drop(&old);
        rhp_values::gc::possible_root(&old);
    }

    /// `FeResetRef`: start a by-reference foreach over CV `arr_cv`.
    fn fe_reset_ref(
        &mut self,
        top: usize,
        arr_cv: Reg,
        pos_reg: Reg,
        end: Pc,
    ) -> Result<(), Thrown> {
        if self.stack[top].regs[arr_cv as usize].is_undef() {
            self.undef_cv(top, arr_cv)?;
        }
        // A Traversable object by reference: only a by-reference
        // generator (directly or from getIterator()) can do it;
        // `pos_reg` then holds [generator, fetched-once flag].
        if let Value::Object(h) = deref(&self.stack[top].regs[arr_cv as usize]) {
            // ce->get_iterator by reference: `pos_reg` holds [iterator,
            // fetched-once flag], as for a generator.
            if let Some(f) = self.native_get_iterator(&h) {
                let it = f(self, &h, true)?;
                return self.fe_reset_ref_internal(top, pos_reg, it);
            }
            let mut obj = h;
            let mut traversable = false;
            while self.class_implements(obj.borrow().class, b"IteratorAggregate") {
                if self.native_get_iterator(&obj).is_some() {
                    break;
                }
                traversable = true;
                match self.call_iter_method(&obj, b"getiterator")? {
                    Value::Object(it)
                        if self.class_implements(it.borrow().class, b"Traversable")
                            && !Rc::ptr_eq(&it, &obj) =>
                    {
                        obj = it
                    }
                    _ => {
                        let cls = obj.borrow().class;
                        return Err(Thrown::error(
                            "Exception",
                            format!(
                                "Objects returned by {}::getIterator() must be traversable or implement interface Iterator",
                                lossless(self.class(cls).name.as_bytes())
                            ),
                        ));
                    }
                }
            }
            let oid = obj.borrow().id;
            if let Some(g) = self.generators.get(&oid) {
                let by_value_gen = g
                    .borrow()
                    .frame
                    .as_ref()
                    .is_some_and(|f| !f.proto.returns_ref);
                self.gen_check_open(oid)?;
                if by_value_gen {
                    return Err(Thrown::error(
                        "Exception",
                        "You can only iterate a generator by-reference if it declared that it yields by-reference",
                    ));
                }
                let cls = obj.borrow().class;
                self.fe_iter_handle(top, pos_reg, cls);
                self.gen_rewind(oid)?;
                let mut st = PhpArray::new();
                st.push(Value::Object(obj));
                st.push(Value::Bool(false));
                self.reg_set(top, pos_reg, Value::Array(st));
                return Ok(());
            }
            // An aggregate's iterator with a get_iterator of its own.
            if let Some(f) = self.native_get_iterator(&obj) {
                let it = f(self, &obj, true)?;
                return self.fe_reset_ref_internal(top, pos_reg, it);
            }
            if traversable || self.class_implements(obj.borrow().class, b"Iterator") {
                return Err(Thrown::error(
                    "Error",
                    "An iterator cannot be used with foreach by reference",
                ));
            }
        }
        let id = rhp_values::next_ht_iter_id();
        // (An array is matched as `None`: no clone of it may be alive
        // while it is separated.)
        let src = match deref(&self.stack[top].regs[arr_cv as usize]) {
            Value::Array(a) if !a.is_empty() => None,
            v => Some(v),
        };
        match src {
            None => {
                // FE_RESET_RW makes the variable a reference, separates
                // the array and puts a HashTable iterator on it. Its result
                // holds the reference while the loop runs (php's live loop
                // variable): FeFetchRef follows it even when the variable
                // is rebound (`foreach ($v as &$v)`).
                let rc = match &self.stack[top].regs[arr_cv as usize] {
                    Value::Ref(rc) => rc.clone(),
                    _ => {
                        let slot = &mut self.stack[top].regs[arr_cv as usize];
                        let rc = Rc::new(RefCell::new(std::mem::replace(slot, Value::Null)));
                        *slot = Value::Ref(rc.clone());
                        self.sync_global_cv(top, arr_cv);
                        rc
                    }
                };
                if let Value::Array(a) = &mut *rc.borrow_mut() {
                    a.make_mut().iter_add(id, 0);
                }
                self.stack[top].regs[pos_reg as usize + 1] = Value::Ref(rc);
                self.reg_set(top, pos_reg, Value::Int(id as i64));
                self.fe_track(top, pos_reg, arr_cv, true, id);
            }
            Some(Value::Object(h)) => {
                // get_properties initializes a lazy object (a proxy iterates
                // its instance, see FeFetchRef).
                let h = self.lazy_props_object(&h)?;
                let cls = h.borrow().class;
                if self.iterates_hooked(cls) {
                    self.fe_iter_handle(top, pos_reg, cls);
                    let scope = self.stack[top].defining_class;
                    let st = self.hooked_iter_state(&h, scope);
                    self.reg_set(top, pos_reg, st);
                    return Ok(());
                }
                if self
                    .class(cls)
                    .handlers
                    .is_some_and(|t| t.property.is_some())
                    && !self.live_properties(&h)
                {
                    if let Some(t) = self.foreach_table(&h)? {
                        let mut st = PhpArray::new();
                        st.push(Value::Ref(Rc::new(RefCell::new(Value::Array(t)))));
                        st.push(Value::Int(0));
                        self.reg_set(top, pos_reg, Value::Array(st));
                        return Ok(());
                    }
                }
                if h.borrow().props().is_empty() {
                    self.reg_set(top, pos_reg, Value::Null);
                    self.stack[top].set_pc(end as usize);
                } else {
                    h.borrow_mut().prop_iter_set(id, 0);
                    // The loop holds a reference to a variable, as for an
                    // array. (Not to `$this`, or to a temporary.)
                    let f = &mut self.stack[top];
                    let this = Some(arr_cv) == f.proto.this_cv;
                    if arr_cv < f.proto.num_cvs && !this {
                        let slot = &mut f.regs[arr_cv as usize];
                        let made = !matches!(slot, Value::Ref(_));
                        if made {
                            let v = std::mem::replace(slot, Value::Null);
                            *slot = Value::Ref(Rc::new(RefCell::new(v)));
                        }
                        let held = slot.clone();
                        if made {
                            self.sync_global_cv(top, arr_cv);
                        }
                        self.stack[top].regs[pos_reg as usize + 1] = held;
                    }
                    self.reg_set(top, pos_reg, Value::Int(id as i64));
                    self.fe_track(top, pos_reg, arr_cv, true, id);
                }
            }
            Some(v) => {
                if !matches!(v, Value::Array(_) | Value::Closure(_)) {
                    self.foreach_type_warning(&v)?;
                }
                self.reg_set(top, pos_reg, Value::Null);
                self.stack[top].set_pc(end as usize);
            }
        }
        Ok(())
    }

    /// The start of [`Self::fe_reset_ref`] over a get_iterator iterator.
    fn fe_reset_ref_internal(
        &mut self,
        top: usize,
        pos_reg: Reg,
        it: ObjectHandle,
    ) -> Result<(), Thrown> {
        use builtins::zend::internal_iterator::{step, Step};
        step(self, &it, Step::Rewind)?;
        let mut st = PhpArray::new();
        st.push(Value::Object(it));
        st.push(Value::Bool(false));
        self.reg_set(top, pos_reg, Value::Array(st));
        Ok(())
    }

    /// `FeFetch` over a class's get_iterator iterator (see FeReset): its
    /// funcs, with no InternalIterator method frames.
    #[allow(clippy::too_many_arguments)]
    fn fe_fetch_internal(
        &mut self,
        top: usize,
        (arr_reg, pos_reg): (Reg, Reg),
        key_cv: Reg,
        val_cv: Reg,
        end: Pc,
        it: &ObjectHandle,
        fetched: bool,
    ) -> Result<(), Thrown> {
        use builtins::zend::internal_iterator::{current, fetch_plain, holds_current, step, Step};
        let holds = holds_current(it);
        // (A destructor of the variables' values may move the iterator.)
        if !self.release_pending() {
            if let Some(next) = fetch_plain(it, fetched) {
                let Some((k, v)) = next else {
                    self.stack[top].set_pc(end as usize);
                    return Ok(());
                };
                if holds {
                    self.fe_keep_current(top, arr_reg, &v);
                }
                self.cv_assign(top, val_cv, v)?;
                if key_cv != Reg::MAX {
                    self.cv_assign(top, key_cv, k.to_value())?;
                }
                self.reg_set(top, pos_reg, Value::Bool(true));
                return Ok(());
            }
        }
        if fetched && holds {
            self.fe_free_current(top, arr_reg)?;
            step(self, it, Step::Next)?;
        } else if fetched {
            step(self, it, Step::Next)?;
            self.collect_stepped()?;
        }
        if !conv::to_bool(&step(self, it, Step::Valid)?) {
            self.stack[top].set_pc(end as usize);
            return Ok(());
        }
        let v = current(self, it)?;
        if holds {
            self.fe_keep_current(top, arr_reg, &v);
        }
        let k = match key_cv {
            Reg::MAX => None,
            _ => Some(step(self, it, Step::Key)?),
        };
        self.cv_assign(top, val_cv, deref(&v))?;
        if let Some(k) = k {
            self.fe_assign_key(top, key_cv, deref(&k))?;
        }
        self.reg_set(top, pos_reg, Value::Bool(true));
        Ok(())
    }

    /// `FeFetchRef` over an InternalIterator (a class's get_iterator, see
    /// FeResetRef).
    #[allow(clippy::too_many_arguments)]
    fn fe_fetch_ref_internal(
        &mut self,
        top: usize,
        pos_reg: Reg,
        key_cv: Reg,
        val_cv: Reg,
        end: Pc,
        it: ObjectHandle,
        fetched: bool,
    ) -> Result<(), Thrown> {
        use builtins::zend::internal_iterator::{step, Step};
        if fetched {
            step(self, &it, Step::Next)?;
            self.collect_stepped()?;
        }
        if !conv::to_bool(&step(self, &it, Step::Valid)?) {
            self.stack[top].set_pc(end as usize);
            return Ok(());
        }
        let rc = match step(self, &it, Step::CurrentRef)? {
            Value::Ref(rc) => rc,
            other => Rc::new(RefCell::new(other)),
        };
        let k = match key_cv {
            Reg::MAX => None,
            _ => Some(step(self, &it, Step::Key)?),
        };
        self.bind_ref_cv(top, val_cv, rc);
        if let Some(k) = k {
            self.fe_assign_key(top, key_cv, k)?;
        }
        let mut st = PhpArray::new();
        st.push(Value::Object(it));
        st.push(Value::Bool(true));
        self.reg_set(top, pos_reg, Value::Array(st));
        Ok(())
    }

    /// The next accessible property of plain object `h` for property-table
    /// iterator `id` (zend_fe_fetch_object_helper / FE_FETCH_RW): its
    /// unmangled name and value, the slot promoted to a reference when
    /// `by_ref`. `None` at the end.
    fn prop_iter_next(
        &mut self,
        top: usize,
        h: &ObjectHandle,
        id: u32,
        by_ref: bool,
    ) -> Result<Option<(Value, Value)>, Thrown> {
        self.prop_iter_next_in(self.stack[top].defining_class, h, id, by_ref)
    }

    /// [`Self::prop_iter_next`] with the properties `caller` may see.
    fn prop_iter_next_in(
        &mut self,
        caller: Option<ClassId>,
        h: &ObjectHandle,
        id: u32,
        by_ref: bool,
    ) -> Result<Option<(Value, Value)>, Thrown> {
        let mut b = h.borrow_mut();
        let cls = b.class;
        // A table the iterator is not on starts over (php restarts at the
        // internal pointer of a table it lost track of).
        let mut idx = b.prop_iter_pos(id).unwrap_or(0);
        let n = b.props().pos_len();
        let mut found = None;
        while idx < n {
            let (key, val) = b.props().get_index(idx).unwrap();
            idx += 1;
            if val.is_undef() || self.internal_slot(cls, key) {
                continue;
            }
            if let Some(name) = classes::slot_accessible(&self.classes, cls, caller, key) {
                found = Some((idx - 1, name));
                break;
            }
        }
        b.prop_iter_set(id, idx);
        let Some((i, name)) = found else {
            return Ok(None);
        };
        let key = Value::Str(classes::unmangle(&name));
        if !by_ref {
            return Ok(Some((key, deref(&b.props()[i]))));
        }
        let skey = b.props().get_index(i).unwrap().0.clone();
        if !matches!(b.props()[i], Value::Ref(_)) {
            if let Some(pe) = self.class(cls).props.get(&skey).filter(|pe| pe.readonly) {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "Cannot acquire reference to readonly property {}::${}",
                        lossless(self.class(pe.declaring_class).name.as_bytes()),
                        lossless(pe.name.as_bytes())
                    ),
                ));
            }
        }
        if self
            .class(cls)
            .handlers
            .is_some_and(|t| t.property.is_some())
        {
            let v = b.props()[i].clone();
            drop(b);
            if self.owned_prop(h, &skey).is_some() {
                // The reference is to php's copy of the native state, which
                // no read shows.
                return Ok(Some((key, Value::Ref(Rc::new(RefCell::new(v))))));
            }
            b = h.borrow_mut();
        }
        let slot = &mut b.props_mut()[i];
        let rc = match slot {
            Value::Ref(rc) => rc.clone(),
            other => {
                let inner = std::mem::replace(other, Value::Null);
                let rc = Rc::new(RefCell::new(inner));
                *other = Value::Ref(rc.clone());
                rc
            }
        };
        drop(b);
        // FE_FETCH_RW: the typed property is a source.
        self.add_prop_ref_source(&rc, h, &skey);
        Ok(Some((key, Value::Ref(rc))))
    }

    /// Record iterator `id` of the loop with `pos_reg` as live in the frame.
    /// A record left for the same loop (by a jump through a finally) is an
    /// earlier run of it: its iterator goes now.
    fn fe_track(&mut self, top: usize, pos_reg: Reg, arr: Reg, by_ref: bool, id: u32) {
        let f = &mut self.stack[top];
        let live = &mut f.rare.make().fe_live;
        if let Some(i) = live.iter().position(|l| l.0 == pos_reg) {
            let (_, arr, by_ref, old) = live.swap_remove(i);
            // `pos_reg + 1` already holds the new loop's reference.
            release_fe_iter(&mut f.regs, Reg::MAX, arr, by_ref, old);
        }
        live.push((pos_reg, arr, by_ref, id));
    }

    /// The zend_object_iterator foreach over a Traversable (or a hooked
    /// object) creates takes an object handle while the loop runs: a
    /// placeholder object in `pos_reg + 1`, freed by FeFree.
    fn fe_iter_handle(&mut self, top: usize, pos_reg: Reg, cls: ClassId) {
        let id = self.alloc_object_id();
        let o = ObjectData::new(cls, id, Default::default());
        self.stack[top].regs[pos_reg as usize + 1] = Value::Object(Rc::new(RefCell::new(o)));
    }

    /// Make the loop's iterator object one that `made` gave the `dtor` of
    /// `obj`'s iterator to (`ObjectHandlers::iterator_made`).
    #[cold]
    fn fe_iter_dtor(
        &mut self,
        top: usize,
        pos_reg: Reg,
        obj: &ObjectHandle,
        made: fn(&ObjectHandle, &ObjectHandle),
    ) -> Result<(), Thrown> {
        let cls = self.resolve_class_by_name(b"InternalIterator")?;
        let slot = &mut self.stack[top].regs[pos_reg as usize + 1];
        let Value::Object(it) = slot else {
            return Ok(());
        };
        it.borrow_mut().class = cls;
        made(obj, it);
        if self.gen_resumes.last().is_some_and(|g| g.0 == top) {
            // A generator's frame goes with it only when objects released
            // are looked for: this one is.
            rhp_values::gc::set_flag(it.borrow().id, rhp_values::gc::TRACKED, true);
            self.destructibles.push_back(it.clone());
        }
        Ok(())
    }

    /// zend_fe_reset_iterator after an exception: the iterator goes, with
    /// what it iterates, before the operand.
    #[cold]
    fn fe_reset_failed(&mut self, top: usize, pos_reg: Reg, of: ObjectHandle) {
        let of = Value::Object(of);
        self.note_drop(&of);
        drop(of);
        self.stack[top].regs[pos_reg as usize + 1] = Value::Null;
    }

    /// `FeFree` (ZEND_FE_FREE): see the instruction.
    fn fe_free(
        &mut self,
        top: usize,
        arr: Reg,
        pos_reg: Reg,
        by_ref: bool,
        clear_arr: bool,
        end: Pc,
    ) -> Result<(), Thrown> {
        // Iterators exist on by-reference loops and plain objects only.
        let iter = by_ref || matches!(self.stack[top].regs[arr as usize], Value::Object(_));
        if let (true, Value::Int(id)) = (iter, &self.stack[top].regs[pos_reg as usize]) {
            let id = *id;
            let id = id as u32;
            // A by-reference loop's array: the reference FeResetRef holds.
            let regs = &self.stack[top].regs;
            let cell = match (&regs[pos_reg as usize + 1], &regs[arr as usize]) {
                (Value::Ref(rc), _) | (_, Value::Ref(rc)) if by_ref => Some(rc.clone()),
                _ => None,
            };
            match cell {
                Some(rc) => self.fe_free_iter(&mut rc.borrow_mut(), id, by_ref),
                None => {
                    let slot = &mut self.stack[top].regs[arr as usize];
                    let mut v = std::mem::replace(slot, Value::Null);
                    self.fe_free_iter(&mut v, id, by_ref);
                    self.stack[top].regs[arr as usize] = v;
                }
            }
        }
        if let Some(r) = self.stack[top].rare.get_mut() {
            r.fe_live.retain(|l| l.0 != pos_reg);
        }
        if iter && !by_ref {
            // (zend_user_it_dtor: the current value first.)
            self.fe_drop_current(top, arr);
        }
        let regs = &mut self.stack[top].regs;
        regs[pos_reg as usize] = Value::Null;
        // The iterated object goes before the iterator's own handle
        // (zend_user_it_dtor runs inside the iterator's free_obj).
        let handle = std::mem::replace(&mut regs[pos_reg as usize + 1], Value::Null);
        // The reference a by-reference loop held: releasing it may leave
        // a cycle (the variable rebound in the loop).
        if by_ref {
            rhp_values::gc::possible_root(&handle);
        }
        let old = if clear_arr {
            std::mem::replace(&mut regs[arr as usize], Value::Null)
        } else {
            Value::Null
        };
        // zend_generator_iterator_dtor's zval_ptr_dtor.
        if let (false, Value::Object(h)) = (self.generators.is_empty(), &old) {
            let id = h.borrow().id;
            if self.generators.contains_key(&id) {
                rhp_values::gc::possible_root(&old);
            }
        }
        // Its array may have no other holder left (`$o = null` in a loop
        // over `$o->a`, `$a = &$b` in one over `$a`).
        let last = matches!(&handle, Value::Ref(_));
        if clear_arr || last {
            if self.release_pending() {
                self.note_drops([&old, &handle].into_iter());
            }
            // A prelude loop's array: php runs that code in C, with no
            // array whose release could buffer the elements.
            if self.stack[top].proto.is_internal() {
                rhp_values::gc::drop_quietly(old);
            } else {
                drop(old);
            }
            drop(handle);
            if end != NO_PC && self.dtor_check | self.releases.any {
                if let Err(t) = self.collect_due() {
                    // Thrown by a free on a jump out of the loop: handled
                    // as if thrown at the loop's end.
                    self.stack[top].set_pc(end as usize + 1);
                    return Err(t);
                }
            }
        }
        Ok(())
    }

    /// zend_hash_iterator_del for a foreach iterator on `v`.
    fn fe_free_iter(&self, v: &mut Value, id: u32, by_ref: bool) {
        match v {
            // A by-value loop over an array iterates a snapshot by position.
            Value::Array(a) if by_ref => {
                if a.has_iters() && a.ref_count() == 1 {
                    a.make_mut().iter_del(id);
                }
            }
            Value::Object(h) => {
                let h = rhp_values::lazy_target(h);
                let cls = h.borrow().class;
                if !self.class_implements(cls, b"Traversable") {
                    h.borrow_mut().prop_iter_del(id);
                }
            }
            _ => {}
        }
    }

    /// `FeFetchRef`: alias the loop variable to the next element of a by-reference
    /// foreach, or jump to `end`.
    fn fe_fetch_ref(
        &mut self,
        top: usize,
        arr_cv: Reg,
        pos_reg: Reg,
        key_cv: Reg,
        val_cv: Reg,
        end: Pc,
    ) -> Result<(), Thrown> {
        // By-reference generator (see FeResetRef): advance at the
        // top of each iteration but the first, then alias the loop
        // variable to the yielded reference.
        if let Value::Array(st) = self.reg_get(top, pos_reg) {
            // A hooked plain object: `[position, plan]` (see FeResetRef).
            if let Some(Value::Int(_)) = st.nth(0).map(|e| e.1.clone()) {
                let Value::Object(h) = deref(&self.stack[top].regs[arr_cv as usize]) else {
                    self.stack[top].set_pc(end as usize);
                    return Ok(());
                };
                let h = self.lazy_target(&h);
                match self.hooked_iter_next(&h, &Value::Array(st), true)? {
                    Some((st, k, Value::Ref(rc))) => {
                        self.bind_ref_cv(top, val_cv, rc);
                        if key_cv != Reg::MAX {
                            self.fe_assign_key(top, key_cv, k)?;
                        }
                        self.reg_set(top, pos_reg, st);
                    }
                    _ => self.stack[top].set_pc(end as usize),
                }
                return Ok(());
            }
            // ArrayObject / ArrayIterator storage (see FeResetRef).
            if let (Some(Value::Ref(cell)), Some(Value::Int(pos))) = (
                st.nth(0).map(|e| e.1.clone()),
                st.nth(1).map(|e| e.1.clone()),
            ) {
                let fetched = foreach_promote(&mut cell.borrow_mut(), pos as usize);
                match fetched {
                    Some((at, k, elem_rc)) => {
                        self.bind_ref_cv(top, val_cv, elem_rc);
                        if key_cv != Reg::MAX {
                            self.fe_assign_key(top, key_cv, k.to_value())?;
                        }
                        let mut st = PhpArray::new();
                        st.push(Value::Ref(cell));
                        st.push(Value::Int(at as i64 + 1));
                        self.reg_set(top, pos_reg, Value::Array(st));
                    }
                    None => self.stack[top].set_pc(end as usize),
                }
                return Ok(());
            }
            // An object-backed ArrayIterator (see FeResetRef): public
            // properties only (spl_array_skip_protected).
            if let (Some(Value::Object(o)), Some(Value::Int(id))) = (
                st.nth(0).map(|e| e.1.clone()),
                st.nth(1).map(|e| e.1.clone()),
            ) {
                let id = id as u32;
                match self.prop_iter_next_in(None, &o, id, true)? {
                    Some((k, Value::Ref(rc))) => {
                        self.bind_ref_cv(top, val_cv, rc);
                        if key_cv != Reg::MAX {
                            self.fe_assign_key(top, key_cv, k)?;
                        }
                    }
                    _ => {
                        o.borrow_mut().prop_iter_del(id);
                        self.stack[top].set_pc(end as usize);
                    }
                }
                return Ok(());
            }
            let (Some(Value::Object(g)), Some(Value::Bool(fetched))) = (
                st.nth(0).map(|e| e.1.clone()),
                st.nth(1).map(|e| e.1.clone()),
            ) else {
                self.stack[top].set_pc(end as usize);
                return Ok(());
            };
            let id = g.borrow().id;
            if !self.generators.contains_key(&id) {
                return self.fe_fetch_ref_internal(top, pos_reg, key_cv, val_cv, end, g, fetched);
            }
            if fetched {
                self.advance_gen(id)?;
            }
            let Some((k, v)) = self.gen_fetch(id)? else {
                self.stack[top].set_pc(end as usize);
                return Ok(());
            };
            let rc = match v {
                Value::Ref(rc) => rc,
                other => Rc::new(RefCell::new(other)),
            };
            self.bind_ref_cv(top, val_cv, rc);
            if key_cv != Reg::MAX {
                self.fe_assign_key(top, key_cv, k)?;
            }
            let mut st = PhpArray::new();
            st.push(Value::Object(g));
            st.push(Value::Bool(true));
            self.reg_set(top, pos_reg, Value::Array(st));
            return Ok(());
        }
        let Value::Int(id) = self.reg_get(top, pos_reg) else {
            self.stack[top].set_pc(end as usize);
            return Ok(());
        };
        let id = id as u32;
        // An array: through the reference FeResetRef holds.
        if let Value::Ref(rc) = &self.stack[top].regs[pos_reg as usize + 1] {
            let rc = rc.clone();
            let fetched = match &mut *rc.borrow_mut() {
                v @ Value::Array(_) => Some(foreach_next_ref(v, id)),
                _ => None,
            };
            if let Some(fetched) = fetched {
                match fetched {
                    Some((k, elem_rc)) => {
                        self.bind_ref_cv(top, val_cv, elem_rc);
                        if key_cv != Reg::MAX {
                            self.fe_assign_key(top, key_cv, k.to_value())?;
                        }
                    }
                    None => self.stack[top].set_pc(end as usize),
                }
                return Ok(());
            }
        }
        // By-reference foreach over a plain object: alias each
        // accessible property slot so writes through the loop var are
        // visible on the object (matches PHP). What the reference holds by
        // now counts, wherever the variable points.
        let held = match &self.stack[top].regs[pos_reg as usize + 1] {
            v @ Value::Ref(_) => deref(v),
            _ => deref(&self.stack[top].regs[arr_cv as usize]),
        };
        match held {
            Value::Object(h) => {
                let h = self.lazy_props_object(&h)?;
                match self.prop_iter_next(top, &h, id, true)? {
                    Some((k, Value::Ref(rc))) => {
                        self.bind_ref_cv(top, val_cv, rc);
                        if key_cv != Reg::MAX {
                            self.fe_assign_key(top, key_cv, k)?;
                        }
                    }
                    _ => self.stack[top].set_pc(end as usize),
                }
                return Ok(());
            }
            Value::Array(_) => {}
            v => {
                // The variable no longer holds an array or object.
                self.foreach_type_warning(&v)?;
                self.stack[top].set_pc(end as usize);
                return Ok(());
            }
        }
        // The element at the iterator's position, promoted to a shared
        // cell (through a Ref if the source variable itself is one).
        let rc_opt = match &self.stack[top].regs[arr_cv as usize] {
            Value::Ref(rc) => Some(rc.clone()),
            _ => None,
        };
        let fetched = match rc_opt {
            Some(rc) => foreach_next_ref(&mut rc.borrow_mut(), id),
            None => foreach_next_ref(&mut self.stack[top].regs[arr_cv as usize], id),
        };
        match fetched {
            Some((k, elem_rc)) => {
                self.bind_ref_cv(top, val_cv, elem_rc);
                if key_cv != Reg::MAX {
                    self.fe_assign_key(top, key_cv, k.to_value())?;
                }
            }
            None => self.stack[top].set_pc(end as usize),
        }
        Ok(())
    }

    /// `FetchClassConst`: `Class::NAME` (and `Class::class`) into `dst`.
    /// ZEND_FETCH_CLASS_NAME / ZEND_AST_CLASS_NAME.
    fn fetch_class_name(
        &mut self,
        top: usize,
        class: ClassRef,
        const_expr: bool,
    ) -> Result<PhpStr, Thrown> {
        let frame = &self.stack[top];
        let partial = frame
            .proto
            .flags
            .contains(rhp_bytecode::ProtoFlags::PARTIAL);
        // (`static::m()` in the body of `C::m(?)` made outside a class.)
        let scope = frame
            .defining_class
            .or(if partial { frame.called_class } else { None });
        let kind = match class {
            ClassRef::Dynamic(reg) => {
                let v = self.reg_r(top, reg)?;
                return match v {
                    Value::Object(h) => {
                        let cls = h.borrow().class;
                        Ok(self.class(cls).name.clone())
                    }
                    Value::Closure(_) => Ok(PhpStr::from("Closure")),
                    other => Err(Thrown::type_error(format!(
                        "Cannot use \"::class\" on {}",
                        rhp_builtins::zval_value_name(self, &other)
                    ))),
                };
            }
            ClassRef::Name(n) => {
                return Ok(self.stack[top].proto.names[n as usize].clone());
            }
            ClassRef::SelfClass => "self",
            ClassRef::ParentClass => "parent",
            ClassRef::StaticClass => "static",
        };
        let Some(scope) = scope else {
            return Err(Thrown::error(
                "Error",
                if const_expr {
                    "Cannot use \"self\" when no class scope is active".to_string()
                } else {
                    format!("Cannot use \"{kind}\" in the global scope")
                },
            ));
        };
        let cls = match class {
            ClassRef::SelfClass => scope,
            ClassRef::ParentClass => self.class(scope).parent.ok_or_else(|| {
                Thrown::error(
                    "Error",
                    "Cannot use \"parent\" when current class scope has no parent",
                )
            })?,
            _ => self.stack[top].called_class.unwrap_or(scope),
        };
        Ok(self.class(cls).name.clone())
    }

    /// The common class constant fetch: an evaluated, accessible,
    /// undeprecated constant of a user class or interface, other than an
    /// enum case (what [`Vm::fetch_class_const`] then does with nothing
    /// to check). `None`: take the full path.
    #[inline]
    fn class_const_plain(&self, top: usize, cls: ClassId, name: &[u8]) -> Option<Value> {
        let ce = self.class(cls);
        if ce.kind == rhp_values::ClassKind::Trait || (ce.enum_backing.is_some() && !ce.updated) {
            return None;
        }
        let c = ce.constants.get(name)?;
        if c.init.is_some()
            || c.deprecated.is_some()
            || self.is_internal_class(c.declaring_class)
            || matches!(c.value, Value::Object(_))
            || !self.check_access(
                self.stack[top].defining_class,
                c.declaring_class,
                c.visibility,
            )
        {
            return None;
        }
        Some(c.value.clone())
    }

    fn fetch_class_const(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
        class: ClassRef,
        name: Value,
        site: Option<&std::cell::Cell<Site>>,
    ) -> Result<(), Thrown> {
        let cls = self.resolve_class_autoload(top, class)?;
        if let Value::Str(n) = &name {
            if let Some(v) = self.class_const_plain(top, cls, n.as_bytes()) {
                if let Some(site) = site {
                    self.remember_const(top, site, class, cls, n.as_bytes());
                }
                self.reg_set(top, dst, v);
                return Ok(());
            }
        }
        let name_b = match name {
            Value::Str(s) => s.as_bytes().to_vec(),
            // zend_invalid_class_constant_type_error.
            other => {
                return Err(Thrown::type_error(format!(
                    "Cannot use value of type {} as class constant name",
                    match other {
                        Value::Null => "null",
                        Value::Bool(_) => "bool",
                        Value::Int(_) => "int",
                        Value::Float(_) => "float",
                        Value::Array(_) => "array",
                        _ => "object",
                    }
                )))
            }
        };
        if name_b == b"class" {
            let v = Value::str(self.class(cls).name.as_bytes());
            self.reg_set(top, dst, v);
        } else {
            // php loads every constant of a backed enum on first
            // fetch (it builds the value -> case table).
            // (Not from inside a constant expression, which goes
            // through zend_get_class_constant_ex in php.)
            let in_const_expr = proto.flags.contains(rhp_bytecode::ProtoFlags::CONST_EXPR);
            // (Only a user enum: an internal one creates each case alone.)
            if self.class(cls).enum_backing.is_some()
                && !self.class(cls).updated
                && !in_const_expr
                && !self.is_internal_class(cls)
            {
                self.update_class_constants(cls)?;
            }
            // Inside a constant expression php names the class as
            // written (`self::X`); the opcode path uses its name.
            let display: Vec<u8> = match class {
                ClassRef::Name(n) if in_const_expr => proto.names[n as usize].as_bytes().to_vec(),
                ClassRef::SelfClass if in_const_expr => b"self".to_vec(),
                ClassRef::ParentClass if in_const_expr => b"parent".to_vec(),
                ClassRef::StaticClass if in_const_expr => b"static".to_vec(),
                _ => self.class(cls).name.as_bytes().to_vec(),
            };
            match self.class(cls).constants.get(&name_b) {
                Some(c) => {
                    let (vis, decl) = (c.visibility, c.declaring_class);
                    let deprecated = c.deprecated.clone();
                    let ready = c.init.is_none().then(|| c.value.clone());
                    if !self.check_access(self.stack[top].defining_class, decl, vis) {
                        return Err(self.access_err("constant", decl, &name_b, vis));
                    }
                    if self.class(cls).kind == rhp_values::ClassKind::Trait {
                        return Err(Thrown::error(
                            "Error",
                            format!(
                                "Cannot access trait constant {}::{} directly",
                                lossless(&display),
                                lossless(&name_b)
                            ),
                        ));
                    }
                    if let Some(d) = deprecated {
                        self.class_const_deprecation(decl, &name_b, &d)?;
                    }
                    let v = if let Some(v) = ready {
                        v
                    } else {
                        self.class_const_value(cls, &name_b, &display, in_const_expr)?
                            .unwrap_or(Value::Null)
                    };
                    if let Value::Object(h) = &v {
                        self.touch_enum_case(h);
                    }
                    // A built-in class's `#[\Deprecated]` constant.
                    if self.is_internal_class(decl) {
                        let dname = self.class(decl).name.as_bytes();
                        if let Some(msg) = builtins::class_constant_deprecation(dname, &name_b) {
                            self.diag(builtins::E_DEPRECATED, &msg)?;
                        }
                    }
                    self.reg_set(top, dst, v);
                }
                None => {
                    return Err(Thrown::error(
                        "Error",
                        format!(
                            "Undefined constant {}::{}",
                            lossless(&display),
                            lossless(&name_b)
                        ),
                    ))
                }
            }
        }
        Ok(())
    }

    /// The E_DEPRECATED fetching built-in constant `bare` raises (its
    /// CONST_DEPRECATED flag).
    pub(crate) fn internal_const_deprecation(&self, bare: &[u8]) -> Option<String> {
        let msg = builtins::builtin_constant_deprecation(bare)?;
        (self.const_exists(bare) && !self.user_const_order.iter().any(|n| n == bare)).then_some(msg)
    }

    /// `FetchConst`: the global constant `name` (or `fallback`) into `dst`.
    /// `site` keeps it unless it is deprecated, also when `name` is defined
    /// later.
    #[inline(never)]
    fn fetch_const(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
        (name, fallback): (NIdx, NIdx),
        site: &std::cell::Cell<Site>,
    ) -> Result<(), Thrown> {
        let cname = proto.names[name as usize].as_bytes();
        let mut buf = [0; 64];
        let key = crate::host::const_key_in(cname, &mut buf);
        // The constant found: `name`, else the global `fallback`.
        let (at, hit): (_, &[u8]) = match self.constants.find(&key) {
            None if fallback != rhp_bytecode::NO_NAME => {
                let f = proto.names[fallback as usize].as_bytes();
                (self.constants.find(f), f)
            }
            at => (at, &key),
        };
        let Some(at) = at else {
            return Err(Thrown::error(
                "Error",
                format!("Undefined constant \"{}\"", lossless(cname)),
            ));
        };
        // SAFETY: just found.
        let v = unsafe { self.constants.at(at) }.clone();
        let internal = self.internal_const_deprecation(hit);
        if internal.is_none() && !self.const_attrs.contains_key(hit) {
            site.set(Site::constant(at, self.constants.replaced()));
        }
        if let Some(msg) = internal {
            self.diag(builtins::E_DEPRECATED, &msg)?;
        }
        if !self.const_attrs.is_empty() {
            let hit = hit.to_vec();
            self.deprecated_user_constant(&hit)?;
        }
        self.reg_set(top, dst, v);
        Ok(())
    }
}

/// The int in `v`, also behind a reference (not while it is borrowed:
/// the slow path then fails as it always did).
#[inline(always)]
pub(crate) fn int_of(v: &Value) -> Option<i64> {
    match v {
        Value::Int(n) => Some(*n),
        Value::Ref(rc) => match *rc.try_borrow().ok()? {
            Value::Int(n) => Some(n),
            _ => None,
        },
        _ => None,
    }
}

/// Add `delta` to the int in `slot` (behind a reference too) unless that
/// overflows; the old value. Not while the reference is borrowed (the
/// slow path then fails as it always did).
#[inline(always)]
fn int_in_place(slot: &mut Value, delta: i64) -> Option<i64> {
    match slot {
        Value::Int(n) => {
            let old = *n;
            *n = old.checked_add(delta)?;
            Some(old)
        }
        Value::Ref(rc) => match &mut *rc.try_borrow_mut().ok()? {
            Value::Int(n) => {
                let old = *n;
                *n = old.checked_add(delta)?;
                Some(old)
            }
            _ => None,
        },
        _ => None,
    }
}

/// A copy of a scalar, without the out-of-line clone.
#[inline(always)]
fn scalar_copy(v: &Value) -> Option<Value> {
    match *v {
        Value::Null => Some(Value::Null),
        Value::Bool(b) => Some(Value::Bool(b)),
        Value::Int(n) => Some(Value::Int(n)),
        Value::Float(f) => Some(Value::Float(f)),
        _ => None,
    }
}

/// A copy of what an operand read of `v` gives, unless it is a reference
/// or an undefined variable.
#[inline(always)]
fn plain_copy(v: &Value) -> Option<Value> {
    if let Some(s) = scalar_copy(v) {
        return Some(s);
    }
    match v {
        Value::Ref(_) | Value::Undef => None,
        v => Some(v.clone()),
    }
}

/// The element an array holds at an int or string key (`Some(None)`: it has
/// none), or the byte of a string at an offset it has, read without a copy
/// of the container. `None`: not such an operation.
#[inline(never)]
fn elem_plain(arr: &Value, key: &Value) -> Option<Option<Value>> {
    if let Some(v) = elem_ref(arr, key) {
        return Some(v.cloned());
    }
    match arr {
        Value::Str(s) => byte_of(s, key),
        // (A global variable.)
        Value::Ref(rc) => match &*rc.borrow() {
            Value::Str(s) => byte_of(s, key),
            _ => None,
        },
        _ => None,
    }
}

/// The element that an array, `arr` or the one behind it, has at an int or
/// string key, itself or what is behind it, in place. `Some(None)`: it has
/// none. `None`: not such an operation.
///
/// Good until the next write to anything: for the instruction that reads it.
#[inline(never)]
pub(crate) fn elem_ref<'a>(arr: &'a Value, key: &Value) -> Option<Option<&'a Value>> {
    let a = match arr {
        Value::Array(a) => a,
        // SAFETY (both): the caller writes nothing while it has the element.
        Value::Ref(rc) => match unsafe { &*rc.as_ptr() } {
            Value::Array(a) => a,
            _ => return None,
        },
        _ => return None,
    };
    let v = match key {
        Value::Int(n) => a.data().get(&ArrayKey::Int(*n)),
        Value::Str(s) => a.data().get_sym(s),
        _ => return None,
    };
    match v {
        Some(Value::Ref(rc)) => Some(Some(unsafe { &*rc.as_ptr() })),
        v => Some(v),
    }
}

/// The element that the instructions after `ip` read of the array `v`, which
/// the one at `ip` would write to the temporary `r`: in place, with the
/// register it goes to and the last of those instructions. `None`: they do
/// something else first, or have a diagnostic to give, or `r` has something
/// to release. (No temporary is read twice, so nothing misses the array.)
///
/// # Safety
/// `ip` is an instruction of `proto`, whose running frame has the registers
/// `regs`. The element is good until the next write to anything.
#[inline(never)]
unsafe fn dims_in_place<'a>(
    v: &'a Value,
    r: Reg,
    ip: *const Instr,
    regs: *const Value,
    proto: &FunctionProto,
) -> Option<(&'a Value, Reg, *const Instr)> {
    let (mut v, mut r, mut at) = (v, r, ip);
    while matches!(v, Value::Array(_)) && r >= proto.num_cvs && !holds(&*regs.add(r as usize)) {
        let next = at.add(1);
        let (dst, arr, key, quiet) = match &*next {
            Instr::DimFetch { dst, arr, key } => (dst, arr, &*regs.add(*key as usize), false),
            Instr::DimFetchIs { dst, arr, key } => (dst, arr, &*regs.add(*key as usize), true),
            Instr::DimFetchK { dst, arr, key, k } if !holds(&*regs.add(*key as usize)) => {
                (dst, arr, &proto.consts[*k as usize], false)
            }
            Instr::DimFetchIsK { dst, arr, key, k } if !holds(&*regs.add(*key as usize)) => {
                (dst, arr, &proto.consts[*k as usize], true)
            }
            Instr::IssetDim { arr, .. } | Instr::IssetDimK { arr, .. } if *arr == r => {
                return Some((v, r, at));
            }
            _ => break,
        };
        if *arr != r {
            break;
        }
        v = match elem_ref(v, key) {
            Some(Some(v)) => v,
            Some(None) if quiet => &Value::Null,
            _ => break,
        };
        (r, at) = (*dst, next);
    }
    (at != ip).then_some((v, r, at))
}

/// What the `isset()` after `at` says of an element of the array `v`, which
/// [`dims_in_place`] found for the register `r`, and the register it writes.
///
/// # Safety
/// The same.
#[inline(always)]
unsafe fn isset_in_place(
    v: &Value,
    r: Reg,
    at: *const Instr,
    regs: *const Value,
    proto: &FunctionProto,
) -> Option<(Reg, bool)> {
    let (dst, key) = match &*at.add(1) {
        Instr::IssetDim { dst, arr, key } if *arr == r => (*dst, &*regs.add(*key as usize)),
        Instr::IssetDimK { dst, arr, key, k } if *arr == r && !holds(&*regs.add(*key as usize)) => {
            (*dst, &proto.consts[*k as usize])
        }
        _ => return None,
    };
    if r < proto.num_cvs || holds(&*regs.add(r as usize)) {
        return None;
    }
    let found = elem_ref(v, key)?;
    Some((
        dst,
        !matches!(found, None | Some(Value::Null | Value::Undef)),
    ))
}

#[inline(always)]
fn byte_of(s: &PhpStr, key: &Value) -> Option<Option<Value>> {
    let Value::Int(n) = key else {
        return None;
    };
    let b = s.as_bytes().get(usize::try_from(*n).ok()?)?;
    Some(Some(Value::str(&[*b][..])))
}

/// Whether a register's old value has to go now, where a literal key would
/// have been loaded over it: what it holds may have a destructor.
#[inline(always)]
fn holds(v: &Value) -> bool {
    !matches!(
        v,
        Value::Null
            | Value::Undef
            | Value::Bool(_)
            | Value::Int(_)
            | Value::Float(_)
            | Value::Str(_)
    )
}

/// Whether `v` reads as null.
#[inline(always)]
fn is_null(v: &Value) -> bool {
    match v {
        Value::Null | Value::Undef => true,
        Value::Ref(rc) => matches!(*rc.borrow(), Value::Null | Value::Undef),
        _ => false,
    }
}

/// `conv::to_bool` of a value whose conversion raises nothing.
#[inline(always)]
fn plain_truth(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Null => Some(false),
        Value::Int(n) => Some(*n != 0),
        Value::Str(s) => Some(!matches!(s.as_bytes(), b"" | b"0")),
        _ => None,
    }
}

/// The comparisons beside two ints and `===` that need no conversion and
/// raise nothing: floats, bools and `==` of words. `None`: ask eval_cmp.
#[inline(never)]
fn cmp_plain(kind: CmpKind, x: &Value, y: &Value) -> Option<bool> {
    use Value::*;
    if let CmpKind::Spaceship = kind {
        return None;
    }
    match (x, y) {
        (Float(x), Float(y)) => x.partial_cmp(y).map(|o| kind.holds(o)),
        (Bool(x), Bool(y)) => Some(kind.holds(x.cmp(y))),
        (Null, Null) => Some(kind.holds(std::cmp::Ordering::Equal)),
        // Neither is a number: `==` looks at the bytes.
        (Str(x), Str(y))
            if matches!(kind, CmpKind::Eq | CmpKind::Ne)
                && (ops::plainly_text(x) || ops::plainly_text(y)) =>
        {
            Some((x == y) == matches!(kind, CmpKind::Eq))
        }
        _ => None,
    }
}

/// `x === y` of anything but arrays (and, with `free`, of what a temporary
/// releases). `None`: ask eval_cmp.
#[inline(always)]
fn identical_plain(free: bool, x: &Value, y: &Value) -> Option<bool> {
    use Value::*;
    if free && (holds_handle(x) || holds_handle(y)) {
        return None;
    }
    if matches!(x, Ref(_) | Undef) || matches!(y, Ref(_) | Undef) {
        return None;
    }
    if std::mem::discriminant(x) != std::mem::discriminant(y) {
        return Some(false);
    }
    match (x, y) {
        (Null, Null) => Some(true),
        (Bool(x), Bool(y)) => Some(x == y),
        (Int(x), Int(y)) => Some(x == y),
        (Float(x), Float(y)) => Some(x == y),
        (Str(x), Str(y)) => Some(x == y),
        (Object(x), Object(y)) => Some(Rc::ptr_eq(x, y)),
        _ => None,
    }
}

/// Whether dropping `v` may release an object ([`Vm::free_tmp`] acts).
#[inline(always)]
fn holds_handle(v: &Value) -> bool {
    matches!(v, Value::Object(_) | Value::Array(_) | Value::Closure(_))
}

/// Define an undefined variable cell as null (a write through it).
pub(crate) fn cell_define(cell: &RefCell<Value>) {
    if let Ok(mut c) = cell.try_borrow_mut() {
        if matches!(*c, Value::Undef) {
            *c = Value::Null;
        }
    }
}

/// A value with nothing to drop: overwriting it needs no drop glue and
/// never releases an object or array.
#[inline(always)]
pub(crate) fn is_scalar(v: &Value) -> bool {
    matches!(
        v,
        Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_) | Value::Undef
    )
}

/// php's increment_string: `"a"++` is `"b"`, `"Az"++` is `"Ba"`, `"zz"++` is
/// `"aaa"`; the carry stops at the first non-alphanumeric byte; `""` is `"1"`.
fn perl_increment(s: &[u8]) -> Vec<u8> {
    if s.is_empty() {
        return b"1".to_vec();
    }
    let mut v = s.to_vec();
    let mut pos = v.len();
    let mut carry = false;
    let mut last = 0u8;
    while pos > 0 {
        pos -= 1;
        let (lo, hi) = match v[pos] {
            b'a'..=b'z' => (b'a', b'z'),
            b'A'..=b'Z' => (b'A', b'Z'),
            b'0'..=b'9' => (b'0', b'9'),
            _ => {
                carry = false;
                break;
            }
        };
        last = lo;
        if v[pos] == hi {
            v[pos] = lo;
            carry = true;
        } else {
            v[pos] += 1;
            carry = false;
            break;
        }
    }
    if carry {
        v.insert(0, if last == b'0' { b'1' } else { last });
    }
    v
}

impl Vm {
    /// `MakeClosure`: a new Closure object over the captured window.
    #[inline(never)]
    fn make_closure(
        &mut self,
        top: usize,
        dst: Reg,
        fnidx: u32,
        base: Reg,
        ncaptures: u16,
    ) -> Result<(), Thrown> {
        // Raw (non-deref) read: a by-reference capture arrives as a
        // `Value::Ref` (from MakeRef) and must stay a Ref so writes
        // inside the closure reach the outer variable; by-value
        // captures were already deref'd into the window by Mov.
        // They move out of the window: what the closure held is free when
        // the closure is.
        let window = base as usize..(base + ncaptures) as usize;
        let captures: Vec<Value> = self.stack[top].regs[window]
            .iter_mut()
            .map(|slot| std::mem::replace(slot, Value::Null))
            .collect();
        // Bind the defining/static class scope so the closure body can
        // reach private members and resolve `self::`/`static::`.
        // `fnidx` is file-local; resolve into the flat table.
        let fnidx = self.unit_base(top).closures + fnidx;
        // A non-static closure binds the creating frame's `$this`
        // (zend_create_closure), whether or not it uses it.
        let is_static = self.closures[fnidx as usize].proto.is_static;
        let bound_this = if is_static {
            None
        } else {
            self.current_this(top)
        };
        let slot = if is_static && ncaptures == 0 {
            match self.lambda_cached(top, fnidx) {
                LambdaCache::Hit(cd) => {
                    self.reg_set(top, dst, Value::Closure(cd));
                    return Ok(());
                }
                LambdaCache::Fill(key) => Some(key),
                LambdaCache::Off => None,
            }
        } else {
            None
        };
        let scope = self.stack[top].defining_class;
        let statics = rhp_values::ClosureStatics::default();
        statics.own_cache.set(self.closure_own_cache(fnidx, scope));
        let cd = Rc::new(rhp_values::ClosureData {
            fnidx,
            captures,
            bound_this,
            bound_class: scope,
            bound_static: self.stack[top].called_class,
            wrapped: None,
            id: rhp_values::alloc_object_id(),
            statics,
            weakly_referenced: Default::default(),
            gc_buffered: Default::default(),
        });
        if let Some(key) = slot {
            self.lambda_fill(key, &cd);
        }
        self.reg_set(top, dst, Value::Closure(cd));
        Ok(())
    }

    /// `MakeFcc`: a first-class callable Closure over `callee`.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn make_fcc(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
        callee: Reg,
        ns_name: NIdx,
        const_expr: bool,
        static_call: bool,
        by_name: bool,
    ) -> Result<(), Thrown> {
        let c = self.fcc_callee(top, proto, callee)?;
        // `$closure->__invoke(...)` is that Closure.
        if let Some(cl) = builtins::zend::closures::closure_invoke_of(&c) {
            self.reg_set(top, dst, cl);
            return Ok(());
        }
        // zend_closure_from_frame: a Closure is its own first-class callable.
        if let Value::Closure(_) = &c {
            self.reg_set(top, dst, c);
            return Ok(());
        }
        let FccTarget {
            keep: c, hidden, ..
        } = self.fcc_resolve(top, proto, c, ns_name, const_expr, static_call)?;
        // A function called by name: one Closure per function
        // (EG(callable_convert_cache)), which has no scope.
        if let (true, Value::Str(name)) = (by_name, &c) {
            if !name.as_bytes().contains(&b':') {
                let cd = self.fcc_shared(name.clone());
                self.reg_set(top, dst, Value::Closure(cd));
                return Ok(());
            }
        }
        // ZEND_CALLABLE_CONVERT keeps the call's object.
        let mut scope = (self.stack[top].defining_class, self.stack[top].called_class);
        let this = if let Some((class, h)) = hidden {
            scope = (Some(class), Some(h.borrow().class));
            Some(h)
        } else {
            match self.resolve_callable(&c) {
                Ok(
                    crate::calls::Callee::Method(_, this, _)
                    | crate::calls::Callee::Magic(_, this, ..),
                ) => this,
                _ => None,
            }
        };
        let cd = Rc::new(rhp_values::ClosureData {
            fnidx: u32::MAX,
            captures: Vec::new(),
            bound_this: this,
            bound_class: scope.0,
            bound_static: scope.1,
            wrapped: Some(Box::new(c)),
            id: rhp_values::alloc_object_id(),
            statics: Default::default(),
            weakly_referenced: Default::default(),
            gc_buffered: Default::default(),
        });
        self.reg_set(top, dst, Value::Closure(cd));
        Ok(())
    }

    /// The callable `MakeFcc` and `InitPartial` get, moved out of a
    /// temporary (`[$o, 'm']`), which is dead then.
    fn fcc_callee(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        callee: Reg,
    ) -> Result<Value, Thrown> {
        if callee < proto.num_cvs {
            return self.reg_r(top, callee);
        }
        let r = &mut self.stack[top].regs[callee as usize];
        Ok(match std::mem::replace(r, Value::Null) {
            Value::Ref(rc) => rc.borrow().clone(),
            Value::Undef => Value::Null,
            v => v,
        })
    }

    /// The INIT_*_CALL opcode before ZEND_CALLABLE_CONVERT resolves the
    /// callee `c` (no Closure): its errors are raised now.
    fn fcc_resolve(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        mut c: Value,
        ns_name: NIdx,
        const_expr: bool,
        static_call: bool,
    ) -> Result<FccTarget, Thrown> {
        if let Value::Str(name) = &c {
            if let Some(n) = self.check_fcc_name(top, name, ns_name)? {
                c = Value::Str(n);
            }
        }
        match &c {
            Value::Str(name) if !name.as_bytes().windows(2).any(|w| w == b"::") => {
                let ns = (ns_name != rhp_bytecode::NO_NAME)
                    .then(|| proto.names[ns_name as usize].clone());
                let known = |vm: &Self, n: &[u8]| {
                    let n = n.strip_prefix(b"\\").unwrap_or(n);
                    vm.fn_names.contains_key(&n.to_ascii_lowercase())
                        || crate::calls::user_visible_builtin(n)
                };
                // (Like php's per-site cache, a later namespaced function
                // does not replace the global one found.)
                match ns {
                    _ if known(self, name.as_bytes()) => {}
                    Some(ns) if known(self, ns.as_bytes()) => c = Value::Str(ns),
                    ns => {
                        return Err(crate::calls::undefined_function(
                            ns.as_ref().unwrap_or(name),
                        ))
                    }
                }
            }
            _ => {
                // ZEND_INIT_STATIC_METHOD_CALL for static-call syntax;
                // an array callable (INIT_DYNAMIC_CALL) has no scope or $this.
                let named = static_call.then(|| self.fcc_class_named(top, &c)).flatten();
                let named = named.as_ref().unwrap_or(&c);
                let on_this = static_call.then(|| self.fcc_on_this(top, named)).flatten();
                let checked = on_this.as_ref().unwrap_or(named).clone();
                let callee = self.resolve_dynamic_call(&checked)?;
                // zend_ast_evaluate's ZEND_AST_CALLABLE_CONVERT.
                if const_expr && matches!(callee, crate::calls::Callee::Magic(_, None, ..)) {
                    return Err(Thrown::error(
                        "Error",
                        "Creating a callable for the magic __callStatic() method is not supported in constant expressions",
                    ));
                }
                // The method a get_method handler gave (XMLReader::open()
                // of an instance): is_callable() finds the static one. The
                // Closure has the class's scope, which sees it.
                if let crate::calls::Callee::Method(m, Some(h), _) = &callee {
                    let name = m.proto.name.as_bytes();
                    if self.public_method_name(m.defining_class, name) != name {
                        let mut pair = PhpArray::new();
                        pair.push(Value::Object(h.clone()));
                        pair.push(Value::Str(m.proto.name.clone()));
                        let c = Value::Array(pair);
                        return Ok(FccTarget {
                            keep: c.clone(),
                            checked: c,
                            hidden: Some((m.defining_class, h.clone())),
                        });
                    }
                }
                return Ok(FccTarget {
                    keep: c,
                    checked,
                    hidden: None,
                });
            }
        }
        Ok(FccTarget {
            keep: c.clone(),
            checked: c,
            hidden: None,
        })
    }

    /// `InitPartial`: the function a partial application calls.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn init_partial(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        dst: Reg,
        callee: Reg,
        ns_name: NIdx,
        const_expr: bool,
        static_call: bool,
    ) -> Result<(), Thrown> {
        let c = self.fcc_callee(top, proto, callee)?;
        // `self::m()` and `parent::m()` keep the called class.
        let forwards = static_call && self.fcc_class_named(top, &c).is_some();
        let func = if matches!(c, Value::Closure(_)) {
            c
        } else {
            let mut scope = self.stack[top].defining_class;
            let c = if builtins::zend::closures::closure_invoke_of(&c).is_some() {
                c
            } else {
                let t = self.fcc_resolve(top, proto, c, ns_name, const_expr, static_call)?;
                if let Some((class, _)) = t.hidden {
                    scope = Some(class);
                }
                t.checked
            };
            // (No object handle: id 0.)
            Value::Closure(Rc::new(rhp_values::ClosureData {
                fnidx: u32::MAX,
                captures: Vec::new(),
                bound_this: None,
                bound_class: scope,
                bound_static: self.stack[top].called_class.filter(|_| forwards),
                wrapped: Some(Box::new(c)),
                id: 0,
                statics: Default::default(),
                weakly_referenced: Default::default(),
                gc_buffered: Default::default(),
            }))
        };
        self.reg_set(top, dst, func);
        Ok(())
    }

    /// `[self|parent|static, m]` of a first-class callable with the class
    /// it means in frame `top` (None for any other callable).
    fn fcc_class_named(&self, top: usize, c: &Value) -> Option<Value> {
        let Value::Array(a) = c else { return None };
        let Some(Value::Str(cn)) = a.get(&rhp_values::ArrayKey::Int(0)) else {
            return None;
        };
        let f = &self.stack[top];
        let cls = match cn.as_bytes().to_ascii_lowercase().as_slice() {
            b"self" => f.defining_class?,
            b"static" => f.called_class.or(f.defining_class)?,
            b"parent" => self.class(f.defining_class?).parent?,
            _ => return None,
        };
        let mut a = a.clone();
        a.insert(
            rhp_values::ArrayKey::Int(0),
            Value::Str(self.class(cls).name.clone()),
        );
        Some(Value::Array(a))
    }

    /// ZEND_INIT_STATIC_METHOD_CALL calls a non-static method on `$this`
    /// when it is an instance of the class: `[C, m]` checked as
    /// `[$this, m]` then.
    fn fcc_on_this(&self, top: usize, c: &Value) -> Option<Value> {
        let (cn, m) = match c {
            Value::Array(a) => match (
                a.get(&rhp_values::ArrayKey::Int(0)),
                a.get(&rhp_values::ArrayKey::Int(1)),
            ) {
                (Some(Value::Str(cn)), Some(m)) => (cn.as_bytes().to_vec(), m.clone()),
                _ => return None,
            },
            // `'C::m'(...)`.
            Value::Str(s) => {
                let b = s.as_bytes();
                let at = b.windows(2).position(|w| w == b"::")?;
                (
                    b[..at].to_vec(),
                    Value::Str(PhpStr::from_bytes(&b[at + 2..])),
                )
            }
            _ => return None,
        };
        let this = self.current_this(top)?;
        let cls = self.resolve_class_by_name(&cn).ok()?;
        if !self.instance_of(this.borrow().class, cls) {
            return None;
        }
        // zend_std_get_static_method: a method the class lacks is the
        // object's only through `__call`.
        let name = conv::to_string_bytes(&m);
        let scope = self.stack[top].defining_class;
        let found = self
            .lookup_method(cls, &name)
            .filter(|m| self.method_accessible(m, scope));
        // (A static method is called without the object.)
        if found.as_ref().is_some_and(|m| m.is_static)
            || (found.is_none() && self.lookup_method(cls, b"__call").is_none())
        {
            return None;
        }
        let mut a = PhpArray::new();
        a.push(Value::Object(this));
        a.push(m);
        Some(Value::Array(a))
    }

    /// `InitDynCall`: resolve the callable (autoloading its class) as the
    /// call will, keeping only the Error it throws.
    #[inline(never)]
    fn init_dyn_call(&mut self, top: usize, callee: Reg) -> Result<(), Thrown> {
        // A function's name, as most often: found without a copy.
        let found = |v: &Value| matches!(v, Value::Str(s) if self.fn_index(s.as_bytes()).is_some());
        if match &self.stack[top].regs[callee as usize] {
            Value::Ref(r) => found(&r.borrow()),
            v => found(v),
        } {
            return Ok(());
        }
        let c = deref(&self.reg_r(top, callee)?);
        if !matches!(c, Value::Closure(_)) {
            self.resolve_dynamic_call(&c)?;
        }
        Ok(())
    }

    /// Enter the user function `i`, which frame `top` calls through a value.
    /// False: it is one of the prelude's.
    fn enter_function(&mut self, top: usize, i: usize, call: CallRegs) -> Result<bool, Thrown> {
        let f = self.functions[i].clone();
        if f.proto.is_internal() {
            return Ok(false);
        }
        let t = self.target(&f, None);
        let discard = self.frame_at_discarded_call(top);
        let fp: *mut Frame = &mut self.stack[top];
        // SAFETY: `fp` is the running frame.
        if !unsafe { self.enter_direct(fp, t, This::None, None, call, discard) } {
            self.enter_known(top, t, call)?;
        }
        Ok(true)
    }

    /// `CallDyn`: `$f(...)` with the arguments in a window.
    #[inline(never)]
    fn call_dyn(
        &mut self,
        top: usize,
        dst: Reg,
        callee: Reg,
        base: Reg,
        argc: u16,
    ) -> Result<(), Thrown> {
        let c = self.reg_r(top, callee)?;
        // A user closure binds by-reference parameters to the
        // variables passed (the window holds them as `Ref`s); anything
        // else gets plain values.
        if let Value::Closure(cd) = &c {
            if cd.wrapped.is_none() {
                self.fcc_scope.set(None);
                return self.enter_closure_call(top, cd, CallRegs { dst, base, argc });
            }
            // A user function's first-class callable: a direct
            // call (by-reference parameters and return).
            if let Some(Value::Str(n)) = cd.wrapped.as_deref() {
                if let Some(i) = self.fn_index(n.as_bytes()) {
                    if self.enter_function(top, i, CallRegs { dst, base, argc })? {
                        return Ok(());
                    }
                }
            }
        }
        // A user function's name: a direct call (by-reference parameters
        // and return).
        if let Value::Str(s) = &c {
            let n = s.as_bytes();
            let n = n.strip_prefix(b"\\").unwrap_or(n);
            if !n.contains(&b':') {
                if let Some(i) = self.fn_index(s.as_bytes()) {
                    if self.enter_function(top, i, CallRegs { dst, base, argc })? {
                        return Ok(());
                    }
                }
            }
        }
        // An invokable object: a call of its __invoke method, with
        // by-reference parameters and return.
        if let Value::Object(h) = &c {
            let cls = h.borrow().class;
            if self
                .lookup_method(cls, b"__invoke")
                .is_some_and(|m| !m.is_static && m.visibility == rhp_values::Visibility::Public)
            {
                self.invoke_method(top, h.clone(), cls, b"__invoke", None, dst, base, argc)?;
                return Ok(());
            }
        }
        if !self.stack[top].proto.send_kinds.is_empty() {
            self.check_dyn_sends(top, &c, base, argc)?;
        }
        if matches!(c, Value::Array(_) | Value::Closure(_))
            && self.enter_pair(top, callee, &c, CallRegs { dst, base, argc })
        {
            return Ok(());
        }
        // A Generator's method: a direct call, which holds nothing the
        // cycle collector does not see when a fiber suspends in it.
        if let Some((h, lc)) = self.generator_callable(&c) {
            drop(c);
            let args = self.builtin_window(top, None, base, argc);
            let r = self.generator_method_call(top, h, lc.as_bytes(), &args)?;
            self.reg_set(top, dst, r);
            return Ok(());
        }
        // Passed raw (the window's references kept): the callee's
        // by-reference parameters bind them, by-value ones dereference.
        // Moved out of the window, so a temporary is freed when the call
        // returns (zend_vm_stack_free_args), not at the next statement.
        let args: Vec<Value> = (0..argc)
            .map(|i| std::mem::replace(&mut self.stack[top].regs[(base + i) as usize], Value::Null))
            .collect();
        if self.release_pending() {
            self.note_builtin_args(top, &args);
        }
        let strict = self.caller_strict();
        self.dyn_call = true;
        // (No native stack in php.)
        let out = rhp_values::stack::deep_ahead(crate::calls::USER_CALL_SHARE, || {
            self.call_callable_value_mode(&c, args, Some(strict))
        });
        self.dyn_call = false;
        let mut out = out?;
        // (A result nobody uses goes as the callee returns, before the
        // closure.)
        if self.release_pending() && self.frame_at_discarded_call(top) {
            self.note_drop(&out);
            out = Value::Null;
        }
        self.reg_set(top, dst, out);
        Ok(())
    }
}

impl Vm {
    /// `BindStatic`: bind CV `cv` to static variable `name` (the running
    /// closure's own, else the function's), created with constant `init`.
    #[inline(never)]
    fn bind_static(&mut self, top: usize, proto: &FunctionProto, cv: Reg, name: NIdx, init: u32) {
        if self.stack[top].closure.is_some() {
            let initv = if init == u32::MAX {
                Value::Null
            } else {
                proto.consts[init as usize].clone()
            };
            let n = &proto.names[name as usize];
            self.bind_closure_static(top, cv, n, Some(initv));
            return;
        }
        let sname = proto.names[name as usize].as_bytes().to_vec();
        let key = self.static_key(top, proto, sname);
        let statics = self.static_table(top);
        let cell = match statics.get(&key) {
            Some(c) => c.clone(),
            None => {
                let initv = if init == u32::MAX {
                    Value::Null
                } else {
                    proto.consts[init as usize].clone()
                };
                let c = Rc::new(RefCell::new(initv));
                statics.insert(key, c.clone());
                c
            }
        };
        self.rebind_cv(top, cv, Value::Ref(cell));
        self.sync_global_cv(top, cv);
    }

    /// Point CV `cv` at a new value without writing through a reference it
    /// holds (`=&`, `static`, `global`). The old value is released as php's
    /// i_zval_ptr_dtor does: its destructor runs before the next instruction,
    /// reported at this one.
    #[inline]
    pub(crate) fn rebind_cv(&mut self, top: usize, cv: Reg, v: Value) {
        let slot = &mut self.stack[top].regs[cv as usize];
        if is_scalar(slot) {
            std::mem::forget(std::mem::replace(slot, v));
            return;
        }
        self.rebind_cv_slow(top, cv, v);
    }

    #[inline(never)]
    fn rebind_cv_slow(&mut self, top: usize, cv: Reg, v: Value) {
        let old = std::mem::replace(&mut self.stack[top].regs[cv as usize], v);
        rhp_values::gc::possible_root(&old);
        self.note_drop(&old);
        let f = &self.stack[top];
        if (f.global_scope || f.include_kind().is_some())
            && matches!(old, Value::Ref(_))
            && self.release_pending()
        {
            // The symbol table (or the including scope) still holds the old
            // cell: it goes with that entry (`sync_global_cv`).
            self.dtor_check = true;
        }
    }

    /// `ClearTemps` from the first register that holds something to drop.
    #[inline(never)]
    fn clear_temps_slow(&mut self, top: usize, from: Reg, to: Reg) {
        let noted = self.release_pending();
        for r in from as usize..to as usize {
            let slot = &mut self.stack[top].regs[r];
            if is_scalar(slot) {
                *slot = Value::Null;
                continue;
            }
            let old = std::mem::replace(slot, Value::Null);
            if noted {
                self.note_drop(&old);
            }
        }
    }
}

impl Vm {
    /// An array literal's element: a handle in a temporary moves into the
    /// array (the temporary is dead, and php frees it there).
    #[inline]
    fn elem_operand(&mut self, top: usize, proto: &FunctionProto, r: Reg) -> Result<Value, Thrown> {
        if r >= proto.num_cvs
            && matches!(
                self.stack[top].regs[r as usize],
                Value::Object(_) | Value::Array(_) | Value::Closure(_)
            )
        {
            return Ok(std::mem::replace(
                &mut self.stack[top].regs[r as usize],
                Value::Null,
            ));
        }
        self.reg_r(top, r)
    }
}

impl Vm {
    /// The value of the temporary `r` has been copied, and the next
    /// instruction clears it: let go of this handle now, before a destructor
    /// that this instruction makes due.
    #[inline(never)]
    pub(crate) fn clear_moved(&mut self, top: usize, proto: &FunctionProto, r: Reg) {
        let f = &mut self.stack[top];
        if let Some(Instr::ClearTemps { from, to }) = proto.code.get(f.pc()) {
            if (*from..*to).contains(&r) {
                f.regs[r as usize] = Value::Null;
            }
        }
    }

    /// The reference (or value) in `r` for an array element: a temporary's
    /// moves, so the element alone holds it.
    #[inline]
    fn ref_operand(&mut self, top: usize, proto: &FunctionProto, r: Reg) -> Value {
        let slot = &mut self.stack[top].regs[r as usize];
        if r >= proto.num_cvs {
            std::mem::replace(slot, Value::Null)
        } else {
            slot.clone()
        }
    }

    /// php's FREE_OP of a TMP operand: the consuming instruction releases a
    /// temporary holding an object or array, so its destructor runs before
    /// the next instruction, reported at this one (and caught by the try
    /// around it). Scalars stay: dropping them changes nothing.
    #[inline(always)]
    pub(crate) fn free_tmp(&mut self, top: usize, num_cvs: Reg, r: Reg) {
        if r >= num_cvs {
            self.free_tmp_slot(top, r);
        }
    }

    /// FREE_OP2 and FREE_OP1 of a dimension read: the key goes before the
    /// container.
    #[inline(always)]
    fn free_dim_temps(&mut self, top: usize, num_cvs: Reg, key: Reg, arr: Reg) {
        if key.max(arr) >= num_cvs {
            self.free_dim_slots(top, num_cvs, key, arr);
        }
    }

    #[inline(never)]
    fn free_dim_slots(&mut self, top: usize, num_cvs: Reg, key: Reg, arr: Reg) {
        self.free_tmp(top, num_cvs, key);
        self.free_tmp(top, num_cvs, arr);
    }

    #[inline]
    fn free_tmp_slot(&mut self, top: usize, r: Reg) {
        let slot = &mut self.stack[top].regs[r as usize];
        if matches!(slot, Value::Object(_) | Value::Array(_) | Value::Closure(_)) {
            let old = std::mem::replace(slot, Value::Null);
            self.note_drop(&old);
            drop(old);
        }
    }

    /// Move a temporary's value out (dereferenced), leaving null.
    #[inline(never)]
    fn take_temp(&mut self, top: usize, r: Reg) -> Value {
        match std::mem::replace(&mut self.stack[top].regs[r as usize], Value::Null) {
            Value::Ref(rc) => rc.borrow().clone(),
            Value::Undef => Value::Null,
            v => v,
        }
    }

    /// `$closure->m(...)`: `__invoke` runs the closure (by-reference
    /// parameters; Closure::__invoke is internal, so it runs as called from
    /// internal code), anything else is one of Closure's methods.
    #[inline(never)]
    fn call_closure_method(
        &mut self,
        top: usize,
        o: &Value,
        mname: &[u8],
        dst: Reg,
        base: Reg,
        argc: u16,
    ) -> Result<(), Thrown> {
        if let Value::Closure(cd) = o {
            if mname.eq_ignore_ascii_case(b"__invoke")
                && !self.stack[top].proto.send_kinds.is_empty()
            {
                self.check_closure_sends(top, o, Some("Closure::__invoke"), base, argc)?;
            }
            if cd.wrapped.is_none() && mname.eq_ignore_ascii_case(b"__invoke") {
                self.fcc_scope.set(None);
                let shown: Vec<Value> =
                    self.stack[top].regs[base as usize..][..argc as usize].to_vec();
                let out = self.in_closure_call("__invoke", o, &shown, &[], |vm| {
                    vm.run_closure_sync(cd, Args::Window { top, base, argc }, None)
                })?;
                self.reg_set(top, dst, out);
                return Ok(());
            }
        }
        // The call consumes its argument registers: php frees the
        // arguments before the closure it was called on.
        let ncv = self.stack[top].proto.num_cvs;
        let invoke = mname.eq_ignore_ascii_case(b"__invoke");
        if invoke {
            let refs = self.by_ref_args(o, argc as usize);
            self.refer_sent_vars(top, base, |i| refs[i as usize]);
        }
        let args: Vec<Value> = (0..argc)
            .map(|i| match base + i {
                // A by-reference parameter of what the closure was made from.
                r if invoke && matches!(self.value_arg_is_ref(top, o, i), Ok(true)) => {
                    std::mem::replace(&mut self.stack[top].regs[r as usize], Value::Null)
                }
                r if r >= ncv => self.take_temp(top, r),
                r => self.reg_get(top, r),
            })
            .collect();
        let r = self.closure_method(o, mname, args)?;
        self.reg_set(top, dst, r);
        Ok(())
    }
}

impl Vm {
    /// FETCH_*_UNSET of an undefined variable: "Undefined variable $x".
    #[inline]
    fn unset_undef_cv(&mut self, top: usize, r: Reg) -> Result<(), Thrown> {
        let undef = match &self.stack[top].regs[r as usize] {
            Value::Undef => true,
            Value::Ref(rc) => rc.borrow().is_undef(),
            _ => false,
        };
        if undef && r < self.stack[top].proto.num_cvs {
            self.undef_cv(top, r)?;
        }
        Ok(())
    }

    /// Bind CV `cv` to the running closure's own static variable `name`,
    /// creating it with `init` (`None`: only if it exists). Whether it is
    /// bound.
    #[inline(never)]
    fn bind_closure_static(
        &mut self,
        top: usize,
        cv: Reg,
        name: &PhpStr,
        init: Option<Value>,
    ) -> bool {
        let Some(cd) = self.stack[top].closure.clone() else {
            return false;
        };
        let mut st = cd.statics.borrow_mut();
        let cell = match st.iter().find(|(k, _)| k == name) {
            Some((_, c)) => c.clone(),
            None => {
                let Some(v) = init else { return false };
                let c = Rc::new(RefCell::new(v));
                st.push((name.clone(), c.clone()));
                c
            }
        };
        drop(st);
        self.rebind_cv(top, cv, Value::Ref(cell));
        true
    }
}

/// Where php's code for the loop whose head (condition) is at `pc` starts
/// its body: rhp tests a while/for condition at the top, behind a
/// `Jmp` to the next instruction, and leaves through conditional jumps to
/// just past the back edge, the last one before the body; php tests it at
/// the bottom. `None`: not a loop head.
fn loop_body_start(code: &[Instr], pc: usize) -> Option<usize> {
    let back_edge = |i: &Instr| matches!(i, Instr::Jmp { target } if *target as usize == pc);
    if pc == 0 || !back_edge(&code[pc - 1]) {
        return None;
    }
    let mut body = pc;
    for (k, i) in code.iter().enumerate().skip(pc) {
        match i {
            Instr::JmpFalse { target, .. }
            | Instr::JmpTrue { target, .. }
            | Instr::JmpNull { target, .. }
            | Instr::JmpNotNull { target, .. }
                if (*target as usize) > 0
                    && code.get(*target as usize - 1).is_some_and(back_edge) =>
            {
                body = k + 1;
            }
            i if back_edge(i) => return Some(body),
            _ => {}
        }
    }
    None
}

/// Drop HashTable iterator `id` of a foreach left without its `FeFree` (an
/// exception, or a jump through a finally) from the array or object in
/// `arr` (a by-reference loop: the reference held in `pos + 1`): php's
/// live range cleanup. See `Rare::fe_live`.
pub(crate) fn release_fe_iter(regs: &mut [Value], pos: Reg, arr: Reg, by_ref: bool, id: u32) {
    let release = |v: &mut Value| match v {
        Value::Array(a) if by_ref => {
            if a.has_iters() && a.ref_count() == 1 {
                a.make_mut().iter_del(id);
            }
        }
        Value::Object(h) => {
            if let Ok(mut o) = rhp_values::lazy_target(h).try_borrow_mut() {
                o.prop_iter_del(id);
            }
        }
        _ => {}
    };
    let held = match regs.get(pos as usize + 1) {
        Some(Value::Ref(rc)) if by_ref => Some(rc.clone()),
        _ => None,
    };
    if let Some(rc) = held {
        if let Ok(mut v) = rc.try_borrow_mut() {
            release(&mut v);
        }
        return;
    }
    match regs.get_mut(arr as usize) {
        Some(Value::Ref(rc)) if by_ref => {
            if let Ok(mut v) = rc.try_borrow_mut() {
                release(&mut v);
            }
        }
        Some(v) => release(v),
        None => {}
    }
}

/// The registers of a binary operator that a compound assignment runs.
pub(crate) fn bin_regs(i: &Instr) -> Option<(Reg, Reg, Reg)> {
    match *i {
        Instr::Add { dst, a, b }
        | Instr::Sub { dst, a, b }
        | Instr::Mul { dst, a, b }
        | Instr::Div { dst, a, b }
        | Instr::Mod { dst, a, b }
        | Instr::Pow { dst, a, b }
        | Instr::Concat { dst, a, b }
        | Instr::BitAnd { dst, a, b }
        | Instr::BitOr { dst, a, b }
        | Instr::BitXor { dst, a, b }
        | Instr::Shl { dst, a, b }
        | Instr::Shr { dst, a, b } => Some((dst, a, b)),
        _ => None,
    }
}
