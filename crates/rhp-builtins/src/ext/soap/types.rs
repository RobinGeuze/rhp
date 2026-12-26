//! ext/soap/php_sdl.h: what a WSDL document describes. Types and encoders
//! refer to each other; the links that lead back (an encoder's type, a
//! group's reference) are weak, the [`Sdl`] owns the rest.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use rhp_values::Value;

use super::xml::Str;

/// An insertion-ordered hash table (php's HashTable as this extension uses
/// it): entries under a string, or under the next free number.
pub(crate) struct Table<T> {
    items: Vec<Option<(Key, T)>>,
    map: HashMap<Vec<u8>, usize>,
    next: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Str(Vec<u8>),
    Index(u64),
}

impl Key {
    pub(crate) fn str(&self) -> Option<&[u8]> {
        match self {
            Key::Str(s) => Some(s),
            Key::Index(_) => None,
        }
    }
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Table {
            items: Vec::new(),
            map: HashMap::new(),
            next: 0,
        }
    }
}

impl<T: Clone> Table<T> {
    pub(crate) fn len(&self) -> usize {
        self.items.iter().flatten().count()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.items.iter().flatten().next().is_none()
    }

    pub(crate) fn find(&self, key: &[u8]) -> Option<T> {
        let at = *self.map.get(key)?;
        self.items[at].as_ref().map(|(_, v)| v.clone())
    }

    /// zend_hash_add: false when the key is taken.
    pub(crate) fn add(&mut self, key: &[u8], v: T) -> bool {
        if self.map.contains_key(key) {
            return false;
        }
        self.map.insert(key.to_vec(), self.items.len());
        self.items.push(Some((Key::Str(key.to_vec()), v)));
        true
    }

    /// zend_hash_update
    pub(crate) fn update(&mut self, key: &[u8], v: T) {
        match self.map.get(key) {
            Some(&at) => self.items[at] = Some((Key::Str(key.to_vec()), v)),
            None => {
                self.add(key, v);
            }
        }
    }

    /// zend_hash_next_index_insert
    pub(crate) fn push(&mut self, v: T) {
        self.items.push(Some((Key::Index(self.next), v)));
        self.next += 1;
    }

    /// The values in order.
    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.items.iter().flatten().map(|(_, v)| v)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&Key, &T)> {
        self.items.iter().flatten().map(|(k, v)| (k, v))
    }

    pub(crate) fn first(&self) -> Option<T> {
        self.values().next().cloned()
    }

    /// The entry at `pos` or after it, and its position: a walk that goes
    /// on while entries are added or removed.
    pub(crate) fn at(&self, pos: usize) -> Option<(usize, Key, T)> {
        self.items[pos.min(self.items.len())..]
            .iter()
            .enumerate()
            .find_map(|(i, e)| e.as_ref().map(|(k, v)| (pos + i, k.clone(), v.clone())))
    }

    /// Remove the entry at the position `pos`.
    pub(crate) fn remove_at(&mut self, pos: usize) {
        if let Some((Key::Str(k), _)) = self.items[pos].take() {
            self.map.remove(&k);
        }
    }
}

/// A field that is replaced as a whole.
pub(crate) struct Slot<T>(RefCell<T>);

impl<T: Clone> Slot<T> {
    pub(crate) fn get(&self) -> T {
        self.0.borrow().clone()
    }

    pub(crate) fn set(&self, v: T) {
        let old = self.0.replace(v);
        drop(old);
    }
}

impl<T: Default> Default for Slot<T> {
    fn default() -> Self {
        Slot(RefCell::default())
    }
}

pub(crate) type OptStr = Slot<Option<Str>>;
pub(crate) type EncodePtr = Rc<Encode>;
pub(crate) type SdlTypePtr = Rc<SdlType>;
pub(crate) type SdlPtr = Rc<Sdl>;
pub(crate) type FunctionPtr = Rc<SdlFunction>;
pub(crate) type BindingPtr = Rc<SdlBinding>;

/// `encode.to_zval`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ToZval {
    Guess,
    SdlGuess,
    User,
    Null,
    String,
    StringR,
    StringC,
    Long,
    Double,
    Bool,
    Array,
    Object,
    Hexbin,
    Base64,
    Map,
    Any,
}

/// `encode.to_xml`
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ToXml {
    Guess,
    SdlGuess,
    User,
    Null,
    String,
    Long,
    Double,
    Bool,
    ArrayMap,
    Array,
    Object,
    Hexbin,
    Base64,
    DateTime,
    Time,
    Date,
    GYearMonth,
    GYear,
    GMonthDay,
    GDay,
    GMonth,
    List1,
    Map,
    Any,
}

/// `soapMapping`: a typemap entry's callbacks.
pub(crate) struct Mapping {
    pub(crate) to_xml: Option<Value>,
    pub(crate) to_zval: Option<Value>,
}

/// `encode` with its `encodeType`
pub(crate) struct Encode {
    pub(crate) ty: i32,
    pub(crate) type_str: Option<Str>,
    pub(crate) ns: Option<Str>,
    pub(crate) clark_notation: Option<Str>,
    sdl_type: RefCell<Weak<SdlType>>,
    pub(crate) map: Option<Mapping>,
    pub(crate) to_zval: ToZval,
    pub(crate) to_xml: ToXml,
}

impl Encode {
    pub(crate) fn new(
        ty: i32,
        type_str: Option<Str>,
        ns: Option<Str>,
        to_zval: ToZval,
        to_xml: ToXml,
    ) -> Encode {
        Encode {
            ty,
            type_str,
            ns,
            clark_notation: None,
            sdl_type: RefCell::default(),
            map: None,
            to_zval,
            to_xml,
        }
    }

    pub(crate) fn sdl_type(&self) -> Option<SdlTypePtr> {
        self.sdl_type.borrow().upgrade()
    }

    pub(crate) fn set_sdl_type(&self, t: Option<&SdlTypePtr>) {
        *self.sdl_type.borrow_mut() = t.map_or_else(Weak::new, Rc::downgrade);
    }

    pub(crate) fn type_str(&self) -> Option<&[u8]> {
        self.type_str.as_deref().map(|s| s.to_bytes())
    }

    pub(crate) fn ns(&self) -> Option<&[u8]> {
        self.ns.as_deref().map(|s| s.to_bytes())
    }

    /// The key of the type tables: `ns:type`.
    pub(crate) fn nscat(&self) -> Option<Vec<u8>> {
        let t = self.type_str()?;
        Some(match self.ns() {
            Some(ns) => [ns, b":", t].concat(),
            None => t.to_vec(),
        })
    }
}

/// `sdl`
#[derive(Default)]
pub(crate) struct Sdl {
    pub(crate) functions: RefCell<Table<FunctionPtr>>,
    pub(crate) types: RefCell<Table<SdlTypePtr>>,
    pub(crate) elements: RefCell<Option<Table<SdlTypePtr>>>,
    pub(crate) encoders: RefCell<Option<Table<EncodePtr>>>,
    pub(crate) bindings: RefCell<Table<BindingPtr>>,
    pub(crate) requests: RefCell<Option<Table<FunctionPtr>>>,
    pub(crate) groups: RefCell<Option<Table<SdlTypePtr>>>,
    pub(crate) target_ns: OptStr,
    pub(crate) source: OptStr,
}

impl Sdl {
    /// zend_hash_next_index_insert_ptr(sdl->encoders, enc)
    pub(crate) fn push_encoder(&self, e: EncodePtr) {
        self.encoders
            .borrow_mut()
            .get_or_insert_with(Table::default)
            .push(e);
    }

    /// zend_hash_update_ptr(sdl->encoders, key, enc)
    pub(crate) fn update_encoder(&self, key: &[u8], e: EncodePtr) {
        self.encoders
            .borrow_mut()
            .get_or_insert_with(Table::default)
            .update(key, e);
    }

    pub(crate) fn encoder(&self, key: &[u8]) -> Option<EncodePtr> {
        self.encoders.borrow().as_ref()?.find(key)
    }

    pub(crate) fn element(&self, key: &[u8]) -> Option<SdlTypePtr> {
        self.elements.borrow().as_ref()?.find(key)
    }
}

pub(crate) const BINDING_SOAP: i32 = 1;
pub(crate) const BINDING_HTTP: i32 = 2;

pub(crate) const SOAP_RPC: i32 = 1;
pub(crate) const SOAP_DOCUMENT: i32 = 2;

pub(crate) const SOAP_ENCODING_DEFAULT: i32 = 0;
pub(crate) const SOAP_ENCODING_1_1: i32 = 1;
pub(crate) const SOAP_ENCODING_1_2: i32 = 2;

pub(crate) const SOAP_ENCODED: i32 = 1;
pub(crate) const SOAP_LITERAL: i32 = 2;

pub(crate) const SOAP_TRANSPORT_HTTP: i32 = 1;

/// `sdlBinding`; `style` and `transport` are the `sdlSoapBinding`.
#[derive(Default)]
pub(crate) struct SdlBinding {
    pub(crate) name: OptStr,
    pub(crate) location: OptStr,
    pub(crate) binding_type: Cell<i32>,
    pub(crate) attributes: RefCell<Option<SoapBinding>>,
}

#[derive(Clone, Copy)]
pub(crate) struct SoapBinding {
    pub(crate) style: i32,
    pub(crate) transport: i32,
}

/// `sdlSoapBindingFunctionHeader`
#[derive(Default)]
pub(crate) struct FunctionHeader {
    pub(crate) name: OptStr,
    pub(crate) ns: OptStr,
    pub(crate) use_: Cell<i32>,
    pub(crate) encoding_style: Cell<i32>,
    pub(crate) element: Slot<Option<SdlTypePtr>>,
    pub(crate) encode: Slot<Option<EncodePtr>>,
    pub(crate) headerfaults: RefCell<Option<Table<Rc<FunctionHeader>>>>,
}

/// `sdlSoapBindingFunctionFault`
#[derive(Default, Clone)]
pub(crate) struct FunctionFault {
    pub(crate) ns: Option<Str>,
    pub(crate) use_: i32,
    pub(crate) encoding_style: i32,
}

/// `sdlSoapBindingFunctionBody`
#[derive(Default)]
pub(crate) struct FunctionBody {
    pub(crate) ns: OptStr,
    pub(crate) use_: Cell<i32>,
    pub(crate) encoding_style: Cell<i32>,
    pub(crate) headers: RefCell<Option<Table<Rc<FunctionHeader>>>>,
}

/// `sdlSoapBindingFunction`
#[derive(Default)]
pub(crate) struct SoapBindingFunction {
    pub(crate) soap_action: OptStr,
    pub(crate) style: Cell<i32>,
    pub(crate) input: FunctionBody,
    pub(crate) output: FunctionBody,
}

#[derive(Clone, Copy)]
pub(crate) struct RestrictionInt {
    pub(crate) value: i32,
    pub(crate) fixed: bool,
}

#[derive(Clone)]
pub(crate) struct RestrictionChar {
    pub(crate) value: Str,
    pub(crate) fixed: bool,
}

/// `sdlRestrictions`
#[derive(Default)]
pub(crate) struct Restrictions {
    pub(crate) enumeration: Option<Table<RestrictionChar>>,
    pub(crate) min_exclusive: Option<RestrictionInt>,
    pub(crate) min_inclusive: Option<RestrictionInt>,
    pub(crate) max_exclusive: Option<RestrictionInt>,
    pub(crate) max_inclusive: Option<RestrictionInt>,
    pub(crate) total_digits: Option<RestrictionInt>,
    pub(crate) fraction_digits: Option<RestrictionInt>,
    pub(crate) length: Option<RestrictionInt>,
    pub(crate) min_length: Option<RestrictionInt>,
    pub(crate) max_length: Option<RestrictionInt>,
    pub(crate) white_space: Option<RestrictionChar>,
    pub(crate) pattern: Option<RestrictionChar>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ContentKind {
    Element,
    Sequence,
    All,
    Choice,
    GroupRef,
    Group,
    Any,
}

/// `sdlContentModel`; which of the last four fields is used, `kind` says.
pub(crate) struct ContentModel {
    pub(crate) kind: Cell<ContentKind>,
    pub(crate) min_occurs: Cell<i32>,
    pub(crate) max_occurs: Cell<i32>,
    pub(crate) element: Option<SdlTypePtr>,
    pub(crate) group: RefCell<Weak<SdlType>>,
    pub(crate) content: RefCell<Vec<Rc<ContentModel>>>,
    pub(crate) group_ref: OptStr,
}

impl ContentModel {
    pub(crate) fn new(kind: ContentKind) -> ContentModel {
        ContentModel {
            kind: Cell::new(kind),
            min_occurs: Cell::new(1),
            max_occurs: Cell::new(1),
            element: None,
            group: RefCell::default(),
            content: RefCell::default(),
            group_ref: OptStr::default(),
        }
    }

    /// The model of the group this one names.
    pub(crate) fn group_model(&self) -> Option<Rc<ContentModel>> {
        self.group.borrow().upgrade()?.model.get()
    }

    pub(crate) fn repeats(&self) -> bool {
        self.max_occurs.get() == -1 || self.max_occurs.get() > 1
    }
}

impl Drop for ContentModel {
    /// Models nest as deep as the document they come from.
    fn drop(&mut self) {
        let mut todo = std::mem::take(self.content.get_mut());
        while let Some(m) = todo.pop() {
            if let Ok(mut m) = Rc::try_unwrap(m) {
                todo.append(m.content.get_mut());
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum TypeKind {
    #[default]
    Simple,
    List,
    Union,
    Complex,
    Restriction,
    Extension,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Use {
    #[default]
    Default,
    Optional,
    Prohibited,
    Required,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Form {
    #[default]
    Default,
    Qualified,
    Unqualified,
}

/// `sdlType`
#[derive(Default)]
pub(crate) struct SdlType {
    pub(crate) kind: Cell<TypeKind>,
    pub(crate) nillable: Cell<bool>,
    pub(crate) name: OptStr,
    pub(crate) namens: OptStr,
    pub(crate) elements: RefCell<Option<Table<SdlTypePtr>>>,
    pub(crate) attributes: RefCell<Option<Table<Rc<SdlAttribute>>>>,
    pub(crate) restrictions: RefCell<Option<Box<Restrictions>>>,
    pub(crate) encode: Slot<Option<EncodePtr>>,
    pub(crate) model: Slot<Option<Rc<ContentModel>>>,
    pub(crate) def: OptStr,
    pub(crate) fixed: OptStr,
    pub(crate) ref_: OptStr,
    pub(crate) form: Cell<Form>,
}

impl SdlType {
    pub(crate) fn elements(&self) -> Vec<SdlTypePtr> {
        self.elements
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |t| t.values().cloned().collect())
    }

    pub(crate) fn attribute(&self, key: &[u8]) -> Option<Rc<SdlAttribute>> {
        self.attributes.borrow().as_ref()?.find(key)
    }

    /// The one entry of `elements`, if there is just one.
    pub(crate) fn only_element(&self) -> Option<SdlTypePtr> {
        let e = self.elements.borrow();
        let e = e.as_ref()?;
        if e.len() == 1 {
            e.first()
        } else {
            None
        }
    }
}

/// `sdlParam`
#[derive(Default)]
pub(crate) struct SdlParam {
    pub(crate) order: Cell<i32>,
    pub(crate) element: Slot<Option<SdlTypePtr>>,
    pub(crate) encode: Slot<Option<EncodePtr>>,
    pub(crate) name: OptStr,
}

/// `sdlFault`
#[derive(Default)]
pub(crate) struct SdlFault {
    pub(crate) name: OptStr,
    pub(crate) details: RefCell<Option<Table<Rc<SdlParam>>>>,
    pub(crate) binding_attributes: Slot<Option<FunctionFault>>,
}

/// `sdlFunction`
#[derive(Default)]
pub(crate) struct SdlFunction {
    pub(crate) function_name: OptStr,
    pub(crate) request_name: OptStr,
    pub(crate) response_name: OptStr,
    pub(crate) request_parameters: RefCell<Option<Table<Rc<SdlParam>>>>,
    pub(crate) response_parameters: RefCell<Option<Table<Rc<SdlParam>>>>,
    pub(crate) binding: Slot<Option<BindingPtr>>,
    pub(crate) binding_attributes: Slot<Option<Rc<SoapBindingFunction>>>,
    pub(crate) faults: RefCell<Option<Table<Rc<SdlFault>>>>,
}

impl SdlFunction {
    pub(crate) fn params(&self, response: bool) -> Vec<Rc<SdlParam>> {
        let t = if response {
            &self.response_parameters
        } else {
            &self.request_parameters
        };
        t.borrow()
            .as_ref()
            .map_or_else(Vec::new, |t| t.values().cloned().collect())
    }

    /// The binding's style, for a SOAP binding.
    pub(crate) fn is_soap(&self) -> bool {
        self.binding
            .get()
            .is_some_and(|b| b.binding_type.get() == BINDING_SOAP)
    }
}

/// `sdlExtraAttribute`
#[derive(Clone)]
pub(crate) struct ExtraAttribute {
    pub(crate) ns: Option<Str>,
    pub(crate) val: Str,
}

/// `sdlAttribute`
#[derive(Default)]
pub(crate) struct SdlAttribute {
    pub(crate) name: OptStr,
    pub(crate) namens: OptStr,
    pub(crate) ref_: OptStr,
    pub(crate) def: OptStr,
    pub(crate) fixed: OptStr,
    pub(crate) form: Cell<Form>,
    pub(crate) use_: Cell<Use>,
    pub(crate) extra_attributes: RefCell<Option<Table<ExtraAttribute>>>,
    pub(crate) encode: Slot<Option<EncodePtr>>,
}

impl SdlAttribute {
    pub(crate) fn extra(&self, key: &[u8]) -> Option<ExtraAttribute> {
        self.extra_attributes.borrow().as_ref()?.find(key)
    }
}
