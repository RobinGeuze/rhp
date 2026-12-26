//! What Reflection keeps of the classes a request reflects.
//!
//! php's `ReflectionMethod` points at the engine's own `zend_function`; ours
//! holds a descriptor array (`Vm::fn_info`), which is far more work to build
//! than the object. A class does not change once it is linked, so its
//! descriptors are built once and shared: the prelude's objects take them
//! copy-on-write. The descriptors hold names, types and flags and no object
//! or closure, so keeping one keeps nothing of the script's alive. Their
//! memory does not count as the script's: php has nothing like them.

use std::rc::Rc;

use rhp_values::{gc, mem, ArrayKey, ClassId, ObjectHandle, PhpArray, PhpStr, Thrown, Value};
use rustc_hash::FxHashMap;

use crate::classes::with_lc;
use crate::Vm;

/// How many descriptors are kept; past it the classes whose descriptors no
/// object has go, so a script that walks thousands of classes does not hold
/// all of them.
const MAX: usize = 512;

/// A method's descriptor and what `ReflectionMethod`'s own slots hold.
pub(crate) struct MethodMemo {
    pub(crate) info: Value,
    /// `[class, name]`, the locator `Vm::fn_subject` resolves.
    loc: Value,
    name: Value,
    class: Value,
    modifiers: i64,
}

#[derive(Default)]
struct ClassMemo {
    info: Option<Value>,
    /// By lowercase name.
    methods: FxHashMap<Vec<u8>, Rc<MethodMemo>>,
    /// The instance properties whose default is no longer pending.
    props: FxHashMap<PhpStr, Value>,
    /// `getMethods()`, in its order.
    list: Option<Rc<[Rc<MethodMemo>]>>,
}

/// The key of a property descriptor that holds a value of the script's.
const SCRIPT_VALUE: &str = "default";

impl ClassMemo {
    fn len(&self) -> usize {
        usize::from(self.info.is_some()) + self.methods.len() + self.props.len()
    }

    /// Whether anything but the memo has one of the descriptors.
    fn in_use(&self) -> bool {
        let shared = |v: &Value| matches!(v, Value::Array(a) if a.ref_count() > 1);
        let listed = usize::from(self.list.is_some());
        self.info.iter().chain(self.props.values()).any(shared)
            || self
                .methods
                .values()
                .any(|m| Rc::strong_count(m) > 1 + listed || shared(&m.info) || shared(&m.loc))
    }
}

impl Drop for ClassMemo {
    fn drop(&mut self) {
        for v in self.info.iter().chain(self.props.values()) {
            gc::unexempt(v, SCRIPT_VALUE);
        }
        for m in self.methods.values() {
            gc::unexempt(&m.info, SCRIPT_VALUE);
            gc::unexempt(&m.loc, SCRIPT_VALUE);
        }
    }
}

impl Drop for ReflectMemo {
    fn drop(&mut self) {
        mem::uncounted(|| self.classes.clear());
    }
}

#[derive(Default)]
pub(crate) struct ReflectMemo {
    classes: FxHashMap<ClassId, ClassMemo>,
    len: usize,
    /// How many descriptors the last clearing left ([`ReflectMemo::class`]).
    in_use: usize,
    /// The slots of the `Reflection*` classes that `Vm::object_with` fills,
    /// in the order of its values.
    method_slots: Option<(ClassId, [usize; 5])>,
    param_slots: Option<(ClassId, [usize; 4])>,
    prop_slots: Option<(ClassId, [usize; 4])>,
}

impl ReflectMemo {
    /// Forget everything (a class id may name another class now).
    pub(crate) fn flush(&mut self) {
        *self = ReflectMemo::default();
    }

    /// The memo of class `cid`, about to keep the descriptor `info`.
    fn class(&mut self, cid: ClassId, info: &Value) -> &mut ClassMemo {
        // One an object has stays: freed with the object, it would come off
        // the script's memory, which never had it.
        if self.len >= MAX.max(2 * self.in_use) {
            mem::uncounted(|| self.classes.retain(|_, c| c.in_use()));
            self.in_use = self.classes.values().map(ClassMemo::len).sum();
            self.len = self.in_use;
        }
        self.len += 1;
        gc::exempt(info, SCRIPT_VALUE);
        self.classes.entry(cid).or_default()
    }
}

fn field(info: &PhpArray, key: &str) -> Value {
    info.get(&ArrayKey::from_bytes(key.as_bytes()))
        .cloned()
        .unwrap_or(Value::Null)
}

impl Vm {
    /// [`Vm::class_info`], built once per class.
    pub(crate) fn class_info_memo(&mut self, cid: ClassId) -> Value {
        if let Some(v) = self
            .reflect_memo
            .classes
            .get(&cid)
            .and_then(|c| c.info.as_ref())
        {
            return v.clone();
        }
        mem::uncounted(|| {
            let v = self.class_info(cid);
            self.reflect_memo.class(cid, &v).info = Some(v.clone());
            v
        })
    }

    /// The class whose memo has method `name` of `cid`: the one that declares
    /// it, when `cid` has it unchanged. (What depends on the reflected class
    /// is not in the descriptor.)
    fn method_owner(&self, cid: ClassId, name: &PhpStr) -> ClassId {
        let methods = |c: ClassId| &self.classes[c as usize].methods;
        with_lc(name.as_bytes(), |k| {
            let m = methods(cid).get(k)?;
            let own = methods(m.defining_class).get(k)?;
            let same = Rc::ptr_eq(&m.proto, &own.proto)
                && m.defining_class == own.defining_class
                && (m.visibility, m.is_static, m.is_final, m.is_abstract)
                    == (own.visibility, own.is_static, own.is_final, own.is_abstract);
            same.then_some(m.defining_class)
        })
        .unwrap_or(cid)
    }

    /// Method `name` of class `cid` as Reflection sees it.
    pub(crate) fn method_memo(
        &mut self,
        cid: ClassId,
        name: &PhpStr,
    ) -> Result<Option<Rc<MethodMemo>>, Thrown> {
        let cid = self.method_owner(cid, name);
        if let Some(c) = self.reflect_memo.classes.get(&cid) {
            if let Some(m) = with_lc(name.as_bytes(), |k| c.methods.get(k).cloned()) {
                return Ok(Some(m));
            }
        }
        mem::uncounted(|| self.new_method_memo(cid, name))
    }

    fn new_method_memo(
        &mut self,
        cid: ClassId,
        name: &PhpStr,
    ) -> Result<Option<Rc<MethodMemo>>, Thrown> {
        let mut pair = PhpArray::new();
        pair.push(Value::Str(self.classes[cid as usize].name.clone()));
        pair.push(Value::Str(name.clone()));
        let Some(sub) = self.fn_subject(&Value::Array(pair))? else {
            return Ok(None);
        };
        let info = self.fn_info(&sub);
        let Value::Array(a) = &info else {
            return Ok(None);
        };
        let (name_v, class) = (field(a, "name"), field(a, "class"));
        let mut loc = PhpArray::new();
        loc.push(class.clone());
        loc.push(name_v.clone());
        let memo = Rc::new(MethodMemo {
            loc: Value::Array(loc),
            name: name_v,
            class,
            modifiers: match field(a, "modifiers") {
                Value::Int(m) => m,
                _ => 0,
            },
            info,
        });
        // A property hook's own name (`$prop::get`) finds it too, but is no
        // method's: those are not kept.
        if !name.as_bytes().starts_with(b"$") {
            gc::exempt(&memo.loc, SCRIPT_VALUE);
            self.reflect_memo
                .class(cid, &memo.info)
                .methods
                .insert(name.as_bytes().to_ascii_lowercase(), memo.clone());
        }
        Ok(Some(memo))
    }

    /// `ReflectionClass::getMethods()`: the objects, natively made.
    pub(crate) fn method_objects(
        &mut self,
        cid: ClassId,
        filter: Option<i64>,
    ) -> Result<Value, Thrown> {
        let kept = self
            .reflect_memo
            .classes
            .get(&cid)
            .and_then(|c| c.list.clone());
        let list = match kept {
            Some(l) => l,
            None => {
                let mut l = Vec::new();
                for name in self.class_method_names(cid) {
                    l.extend(self.method_memo(cid, &name)?);
                }
                let l: Rc<[Rc<MethodMemo>]> = mem::uncounted(|| l.as_slice().into());
                // (With its class still in the memo; it holds what `methods`
                // counted.)
                if let Some(c) = self.reflect_memo.classes.get_mut(&cid) {
                    c.list = Some(l.clone());
                }
                l
            }
        };
        let mut out = PhpArray::new();
        for m in list.iter() {
            if filter.is_none_or(|f| m.modifiers & f != 0) {
                out.push(self.method_object(cid, m)?);
            }
        }
        Ok(Value::Array(out))
    }

    /// [`Vm::prop_info`], built once for a property whose descriptor cannot
    /// change: a static one's holds its value, one with a constant
    /// expression's says whether that was evaluated.
    pub(crate) fn prop_info_memo(&mut self, cid: ClassId, name: &PhpStr) -> Value {
        if let Some(v) = self
            .reflect_memo
            .classes
            .get(&cid)
            .and_then(|c| c.props.get(name))
        {
            return v.clone();
        }
        mem::uncounted(|| self.new_prop_info(cid, name))
    }

    fn new_prop_info(&mut self, cid: ClassId, name: &PhpStr) -> Value {
        let v = self.prop_info(cid, name.as_bytes());
        let fixed = self
            .decl_prop_key(cid, name)
            .is_some_and(|k| self.classes[cid as usize].props[&k].init.is_none());
        if fixed && !matches!(v, Value::Null) {
            self.reflect_memo
                .class(cid, &v)
                .props
                .insert(name.clone(), v.clone());
        }
        v
    }

    /// `ReflectionClass::getProperties()` of the class's own table: the
    /// objects, natively made.
    pub(crate) fn prop_objects(
        &mut self,
        cid: ClassId,
        filter: Option<i64>,
    ) -> Result<Value, Thrown> {
        let at = match self.reflect_memo.prop_slots {
            Some(at) => at,
            None => {
                let at = self.slots_of(b"ReflectionProperty", ["name", "class", "__i", "__c"])?;
                self.reflect_memo.prop_slots = Some(at);
                at
            }
        };
        let class = Value::Str(self.classes[cid as usize].name.clone());
        let mut out = PhpArray::new();
        for (name, ..) in self.prop_order(cid) {
            let info = self.prop_info_memo(cid, &name);
            let Value::Array(a) = &info else { continue };
            let keep = match (filter, field(a, "modifiers")) {
                (Some(f), Value::Int(m)) => m & f != 0,
                _ => true,
            };
            if keep {
                let values = [field(a, "name"), field(a, "class"), info, class.clone()];
                out.push(Value::Object(self.object_with(at, values)));
            }
        }
        Ok(Value::Array(out))
    }

    /// A `ReflectionMethod` for `m`, as its constructor leaves one.
    pub(crate) fn method_object(&mut self, cid: ClassId, m: &MethodMemo) -> Result<Value, Thrown> {
        let at = match self.reflect_memo.method_slots {
            Some(at) => at,
            None => {
                let at =
                    self.slots_of(b"ReflectionMethod", ["name", "class", "__i", "__l", "__r"])?;
                self.reflect_memo.method_slots = Some(at);
                at
            }
        };
        let values = [
            m.name.clone(),
            m.class.clone(),
            m.info.clone(),
            m.loc.clone(),
            Value::Str(self.classes[cid as usize].name.clone()),
        ];
        Ok(Value::Object(self.object_with(at, values)))
    }

    /// `ReflectionFunctionAbstract::getParameters()` of the function `info`
    /// describes and `loc` locates.
    pub(crate) fn param_objects(&mut self, loc: &Value, info: &Value) -> Result<Value, Thrown> {
        let mut out = PhpArray::new();
        let Value::Array(a) = info else {
            return Ok(Value::Array(out));
        };
        let Value::Array(params) = field(a, "params") else {
            return Ok(Value::Array(out));
        };
        let at = match self.reflect_memo.param_slots {
            Some(at) => at,
            None => {
                let at = self.slots_of(b"ReflectionParameter", ["name", "__l", "__f", "__p"])?;
                self.reflect_memo.param_slots = Some(at);
                at
            }
        };
        for p in params.values() {
            let p = crate::deref(p);
            let name = match &p {
                Value::Array(p) => field(p, "name"),
                _ => Value::Null,
            };
            let obj = self.object_with(at, [name, loc.clone(), info.clone(), p]);
            out.push(Value::Object(obj));
        }
        Ok(Value::Array(out))
    }

    fn object_with<const N: usize>(
        &mut self,
        (cid, slots): (ClassId, [usize; N]),
        values: [Value; N],
    ) -> ObjectHandle {
        let obj = self.new_object(cid);
        {
            let mut o = obj.borrow_mut();
            let props = o.props_mut();
            for (i, v) in slots.into_iter().zip(values) {
                if let Some(slot) = props.slot_mut(i) {
                    *slot = v;
                }
            }
        }
        obj
    }

    fn slots_of<const N: usize>(
        &self,
        class: &[u8],
        names: [&str; N],
    ) -> Result<(ClassId, [usize; N]), Thrown> {
        let cid = self.resolve_class_by_name(class)?;
        let slot = |name: &str| {
            self.decl_prop_key(cid, &PhpStr::from(name))
                .and_then(|k| self.classes[cid as usize].props.get_index_of(&k))
                .expect("a declared property of the prelude's class")
        };
        Ok((cid, names.map(slot)))
    }
}
