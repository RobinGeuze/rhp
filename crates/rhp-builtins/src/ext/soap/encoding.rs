//! ext/soap/php_encoding.c: values to XML and back.
//!
//! php finds a value it has seen by the address of its zval; here a
//! [`Data`] carries the address of the slot it was read from.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rhp_values::{conv, ArrayKey, ObjectHandle, PhpArray, PhpStr, Value};

use super::sdl::{get_encoder, get_encoder_ex, get_encoder_from_prefix};
use super::sys::*;
use super::types::*;
use super::xml::*;
use super::*;
use crate::ext::libxml::sys::*;
use crate::{Host, Thrown};

pub(crate) type R<T> = Result<T, Thrown>;

const IS_NULL: i32 = 1;
const IS_FALSE: i32 = 2;
const IS_TRUE: i32 = 3;
const IS_LONG: i32 = 4;
const IS_DOUBLE: i32 = 5;
pub(super) const IS_STRING: i32 = 6;
pub(crate) const IS_ARRAY: i32 = 7;
const IS_OBJECT: i32 = 8;
const IS_RESOURCE: i32 = 9;

pub(crate) const BOGUS: *const xmlChar = c"BOGUS".as_ptr().cast();

/// A value to encode, dereferenced, and what tells it from an equal one:
/// the address of its slot (0 when nothing else can hold the same slot).
#[derive(Clone)]
pub(crate) struct Data {
    pub(crate) v: Value,
    key: usize,
}

impl Data {
    pub(crate) fn null() -> Data {
        Data::temp(Value::Null)
    }

    /// The value in a slot that stays where it is while the message is built.
    pub(crate) fn slot(v: &Value) -> Data {
        match v {
            Value::Ref(r) => Data {
                v: r.borrow().clone(),
                key: Rc::as_ptr(r) as *const u8 as usize,
            },
            v => Data {
                key: v as *const Value as usize,
                v: v.clone(),
            },
        }
    }

    /// A value whose slot only this visit sees.
    pub(crate) fn temp(v: Value) -> Data {
        match v {
            Value::Ref(_) => Data::slot(&v),
            v => Data { v, key: 0 },
        }
    }

    fn key(&self) -> usize {
        match &self.v {
            Value::Object(h) => Rc::as_ptr(h) as *const u8 as usize,
            Value::Closure(c) => Rc::as_ptr(c) as *const u8 as usize,
            _ => self.key,
        }
    }

    fn is_null(&self) -> bool {
        matches!(self.v, Value::Null | Value::Undef)
    }
}

/// `SOAP_GLOBAL(ref_map)`: the node a value went to while encoding, the
/// value a node gave while decoding.
#[derive(Default)]
pub(crate) struct RefMap {
    nodes: HashMap<usize, Node>,
    values: HashMap<usize, Value>,
    /// Keeps what the addresses in `nodes` belong to.
    keep: Vec<Value>,
}

fn z_type(v: &Value) -> i32 {
    match v {
        Value::Undef | Value::Null => IS_NULL,
        Value::Bool(false) => IS_FALSE,
        Value::Bool(true) => IS_TRUE,
        Value::Int(_) => IS_LONG,
        Value::Float(_) => IS_DOUBLE,
        Value::Str(_) => IS_STRING,
        Value::Array(_) => IS_ARRAY,
        Value::Object(_) | Value::Closure(_) => IS_OBJECT,
        Value::Resource(_) => IS_RESOURCE,
        Value::Ref(r) => z_type(&r.borrow()),
    }
}

/// zend_array_is_list
pub(crate) fn is_list(a: &PhpArray) -> bool {
    a.keys()
        .enumerate()
        .all(|(i, k)| matches!(k, ArrayKey::Int(n) if n == i as i64))
}

/// `defaultEncoding`
fn default_encoding() -> Vec<Encode> {
    use ToXml as X;
    use ToZval as V;
    let mut t = Vec::new();
    let mut row = |ty: i32, name: &str, ns: &str, to_zval, to_xml| {
        t.push(Encode::new(
            ty,
            Some(rcs(name.as_bytes())),
            Some(rcs(ns.as_bytes())),
            to_zval,
            to_xml,
        ))
    };
    let xsd = XSD_NAMESPACE;
    let enc11 = SOAP_1_1_ENC_NAMESPACE;
    let enc12 = SOAP_1_2_ENC_NAMESPACE;
    row(IS_NULL, "nil", XSI_NAMESPACE, V::Null, X::Null);
    row(IS_STRING, "string", xsd, V::String, X::String);
    row(IS_LONG, "int", xsd, V::Long, X::Long);
    row(IS_DOUBLE, "float", xsd, V::Double, X::Double);
    row(IS_FALSE, "boolean", xsd, V::Bool, X::Bool);
    row(IS_TRUE, "boolean", xsd, V::Bool, X::Bool);
    row(IS_ARRAY, "Array", enc11, V::Array, X::ArrayMap);
    row(IS_OBJECT, "Struct", enc11, V::Object, X::Object);
    row(IS_ARRAY, "Array", enc12, V::Array, X::ArrayMap);
    row(IS_OBJECT, "Struct", enc12, V::Object, X::Object);

    row(XSD_STRING, "string", xsd, V::String, X::String);
    row(XSD_BOOLEAN, "boolean", xsd, V::Bool, X::Bool);
    row(XSD_DECIMAL, "decimal", xsd, V::StringC, X::String);
    row(XSD_FLOAT, "float", xsd, V::Double, X::Double);
    row(XSD_DOUBLE, "double", xsd, V::Double, X::Double);

    row(XSD_DATETIME, "dateTime", xsd, V::StringC, X::DateTime);
    row(XSD_TIME, "time", xsd, V::StringC, X::Time);
    row(XSD_DATE, "date", xsd, V::StringC, X::Date);
    row(XSD_GYEARMONTH, "gYearMonth", xsd, V::StringC, X::GYearMonth);
    row(XSD_GYEAR, "gYear", xsd, V::StringC, X::GYear);
    row(XSD_GMONTHDAY, "gMonthDay", xsd, V::StringC, X::GMonthDay);
    row(XSD_GDAY, "gDay", xsd, V::StringC, X::GDay);
    row(XSD_GMONTH, "gMonth", xsd, V::StringC, X::GMonth);
    // to_xml_duration() is to_xml_string()
    row(XSD_DURATION, "duration", xsd, V::StringC, X::String);

    row(XSD_HEXBINARY, "hexBinary", xsd, V::Hexbin, X::Hexbin);
    row(XSD_BASE64BINARY, "base64Binary", xsd, V::Base64, X::Base64);

    for (ty, name) in [
        (XSD_LONG, "long"),
        (XSD_INT, "int"),
        (XSD_SHORT, "short"),
        (XSD_BYTE, "byte"),
        (XSD_NONPOSITIVEINTEGER, "nonPositiveInteger"),
        (XSD_POSITIVEINTEGER, "positiveInteger"),
        (XSD_NONNEGATIVEINTEGER, "nonNegativeInteger"),
        (XSD_NEGATIVEINTEGER, "negativeInteger"),
        (XSD_UNSIGNEDBYTE, "unsignedByte"),
        (XSD_UNSIGNEDSHORT, "unsignedShort"),
        (XSD_UNSIGNEDINT, "unsignedInt"),
        (XSD_UNSIGNEDLONG, "unsignedLong"),
        (XSD_INTEGER, "integer"),
    ] {
        row(ty, name, xsd, V::Long, X::Long);
    }

    row(XSD_ANYTYPE, "anyType", xsd, V::Guess, X::Guess);
    row(XSD_UR_TYPE, "ur-type", xsd, V::Guess, X::Guess);
    row(XSD_ANYURI, "anyURI", xsd, V::StringC, X::String);
    row(XSD_QNAME, "QName", xsd, V::StringC, X::String);
    row(XSD_NOTATION, "NOTATION", xsd, V::StringC, X::String);
    row(
        XSD_NORMALIZEDSTRING,
        "normalizedString",
        xsd,
        V::StringR,
        X::String,
    );
    row(XSD_TOKEN, "token", xsd, V::StringC, X::String);
    row(XSD_LANGUAGE, "language", xsd, V::StringC, X::String);
    row(XSD_NMTOKEN, "NMTOKEN", xsd, V::StringC, X::String);
    row(XSD_NMTOKENS, "NMTOKENS", xsd, V::StringC, X::List1);
    row(XSD_NAME, "Name", xsd, V::StringC, X::String);
    row(XSD_NCNAME, "NCName", xsd, V::StringC, X::String);
    row(XSD_ID, "ID", xsd, V::StringC, X::String);
    row(XSD_IDREF, "IDREF", xsd, V::StringC, X::String);
    row(XSD_IDREFS, "IDREFS", xsd, V::StringC, X::List1);
    row(XSD_ENTITY, "ENTITY", xsd, V::StringC, X::String);
    row(XSD_ENTITIES, "ENTITIES", xsd, V::StringC, X::List1);

    row(APACHE_MAP, "Map", APACHE_NAMESPACE, V::Map, X::Map);

    row(SOAP_ENC_OBJECT, "Struct", enc11, V::Object, X::Object);
    row(SOAP_ENC_ARRAY, "Array", enc11, V::Array, X::Array);
    row(SOAP_ENC_OBJECT, "Struct", enc12, V::Object, X::Object);
    row(SOAP_ENC_ARRAY, "Array", enc12, V::Array, X::Array);

    // support some of the 1999 data types
    let old = XSD_1999_NAMESPACE;
    row(XSD_STRING, "string", old, V::String, X::String);
    row(XSD_BOOLEAN, "boolean", old, V::Bool, X::Bool);
    row(XSD_DECIMAL, "decimal", old, V::StringC, X::String);
    row(XSD_FLOAT, "float", old, V::Double, X::Double);
    row(XSD_DOUBLE, "double", old, V::Double, X::Double);

    row(XSD_LONG, "long", old, V::Long, X::Long);
    row(XSD_INT, "int", old, V::Long, X::Long);
    row(XSD_SHORT, "short", old, V::Long, X::Long);
    row(XSD_BYTE, "byte", old, V::Long, X::Long);
    row(
        XSD_1999_TIMEINSTANT,
        "timeInstant",
        old,
        V::StringC,
        X::String,
    );

    row(XSD_ANYXML, "<anyXML>", "<anyXML>", V::Any, X::Any);

    t.insert(0, Encode::new(UNKNOWN_TYPE, None, None, V::Guess, X::Guess));
    t.push(Encode::new(END_KNOWN_TYPES, None, None, V::Guess, X::Guess));
    t
}

/// The encoders every message can use, in the order of php's table (the
/// WSDL cache file numbers them), and `php_soap_defEnc` /
/// `php_soap_defEncIndex`.
pub(crate) struct Defaults {
    pub(crate) all: Vec<EncodePtr>,
    by_name: HashMap<Vec<u8>, usize>,
    by_type: HashMap<i32, usize>,
}

impl Defaults {
    fn new() -> Defaults {
        let all: Vec<EncodePtr> = default_encoding()
            .into_iter()
            .map(|mut e| {
                if let (Some(ns), Some(t)) = (e.ns(), e.type_str()) {
                    e.clark_notation = Some(rcs(&[b"{", ns, b"}", t].concat()));
                }
                Rc::new(e)
            })
            .collect();
        let mut by_name = HashMap::new();
        let mut by_type = HashMap::new();
        for (i, e) in all.iter().enumerate() {
            if e.ty == END_KNOWN_TYPES {
                break;
            }
            // hash by namespace and by type number: the first one wins
            if let Some(k) = e.nscat() {
                by_name.entry(k).or_insert(i);
            }
            by_type.entry(e.ty).or_insert(i);
        }
        Defaults {
            all,
            by_name,
            by_type,
        }
    }

    pub(crate) fn by_name(&self, nscat: &[u8]) -> Option<EncodePtr> {
        self.by_name.get(nscat).map(|&i| self.all[i].clone())
    }
}

thread_local! {
    /// Not request state: built once per thread, never changed.
    pub(crate) static DEFAULTS: Defaults = Defaults::new();
}

/// `php_soap_defEncNs`
fn default_prefix(ns: &[u8]) -> Option<&'static std::ffi::CStr> {
    Some(match std::str::from_utf8(ns).ok()? {
        XSD_1999_NAMESPACE | XSD_NAMESPACE => c"xsd",
        XSI_NAMESPACE => c"xsi",
        XML_NAMESPACE => c"xml",
        SOAP_1_1_ENC_NAMESPACE => c"SOAP-ENC",
        SOAP_1_2_ENC_NAMESPACE => c"enc",
        _ => return None,
    })
}

pub(crate) unsafe fn is_element(node: Node) -> bool {
    (*node).type_ == XML_ELEMENT_NODE
}

/// `node->properties` of an element.
pub(crate) unsafe fn props(node: Node) -> Attr {
    if is_element(node) {
        (*node).properties
    } else {
        std::ptr::null_mut()
    }
}

pub(crate) unsafe fn xsi_attr(node: Node, name: &[u8]) -> Attr {
    get_attribute_ex(props(node), name, Some(XSI_NAMESPACE.as_bytes()))
}

fn type_name(t: &Encode) -> &[u8] {
    t.type_str().unwrap_or(b"unknown")
}

/// `xmlNewDocNode(parent->doc, NULL, "BOGUS", NULL)` added to `parent`.
pub(crate) unsafe fn new_bogus(parent: Node) -> Node {
    new_child(parent, BOGUS)
}

unsafe fn new_child(parent: Node, name: *const xmlChar) -> Node {
    let ret = xmlNewDocNode((*parent).doc, std::ptr::null_mut(), name, std::ptr::null());
    xmlAddChild(parent, ret);
    ret
}

pub(crate) unsafe fn set_name(node: Node, name: &[u8]) {
    xmlNodeSetName(node, zp(&z(name)));
}

unsafe fn set_content_len(node: Node, s: &[u8]) {
    xmlNodeSetContentLen(node, mem_ptr(s).cast(), s.len() as i32);
}

unsafe fn content_bytes(p: *mut xmlChar) -> &'static mut [u8] {
    let len = cstr(p).len();
    std::slice::from_raw_parts_mut(p, len)
}

fn white_space_replace(s: &mut [u8]) {
    for b in s {
        if matches!(*b, 0x9 | 0xa | 0xd) {
            *b = b' ';
        }
    }
}

/// whiteSpace_collapse: the length left.
fn white_space_collapse(s: &mut [u8]) -> usize {
    white_space_replace(s);
    let mut pos = 0;
    let mut old = b' ';
    for i in 0..s.len() {
        let c = s[i];
        if c != b' ' || old != b' ' {
            s[pos] = c;
            pos += 1;
        }
        old = c;
    }
    if pos > 0 && old == b' ' {
        pos -= 1;
    }
    pos
}

unsafe fn collapse_content(p: *mut xmlChar) {
    let len = white_space_collapse(content_bytes(p));
    *p.add(len) = 0;
}

fn find_encoder_by_type_name(sdl: &Sdl, name: &[u8]) -> Option<EncodePtr> {
    let encoders = sdl.encoders.borrow();
    let found = encoders
        .as_ref()?
        .values()
        .find(|e| {
            if name.first() == Some(&b'{') {
                e.clark_notation
                    .as_ref()
                    .is_some_and(|c| c.to_bytes() == name)
            } else {
                e.type_str() == Some(name)
            }
        })
        .cloned();
    found
}

unsafe fn soap_check_zval_ref(data: &Data, node: Node) -> bool {
    let key = data.key();
    if key == 0 {
        return false;
    }
    let seen = REF_MAP.with(|m| {
        let mut m = m.borrow_mut();
        let m = m.as_mut()?;
        match m.nodes.get(&key) {
            Some(&n) => Some(n),
            None => {
                m.nodes.insert(key, node);
                m.keep.push(data.v.clone());
                None
            }
        }
    });
    let Some(node_ptr) = seen else { return false };
    if node_ptr == node {
        return false;
    }
    let v11 = soap_version() == SOAP_1_1;
    let enc12 = SOAP_1_2_ENC_NAMESPACE.as_bytes();
    let attr = if v11 {
        get_attribute((*node_ptr).properties, b"id")
    } else {
        get_attribute_ex((*node_ptr).properties, b"id", Some(enc12))
    };
    let id = if !attr.is_null() {
        [b"#", attr_content(attr)].concat()
    } else {
        let n = with(|g| {
            g.cur_uniq_ref.set(g.cur_uniq_ref.get() + 1);
            g.cur_uniq_ref.get()
        });
        let id = format!("#ref{n}").into_bytes();
        if v11 {
            xmlSetProp(node_ptr, c"id".as_ptr().cast(), zp(&z(&id[1..])));
        } else {
            set_ns_prop(node_ptr, enc12, c"id", &id[1..]);
        }
        id
    };
    if v11 {
        xmlSetProp(node, c"href".as_ptr().cast(), zp(&z(&id)));
    } else {
        set_ns_prop(node, enc12, c"ref", &id);
    }
    true
}

fn soap_check_xml_ref(node: Node) -> Option<Value> {
    REF_MAP.with(|m| m.borrow().as_ref()?.values.get(&(node as usize)).cloned())
}

fn soap_add_xml_ref(data: &Value, node: Node) {
    let old = REF_MAP.with(|m| {
        m.borrow_mut()
            .as_mut()
            .and_then(|m| m.values.insert(node as usize, data.clone()))
    });
    drop(old);
}

/// Attributes and list items cannot refer to others: the map is away while
/// they are encoded.
fn without_ref_map<T>(f: impl FnOnce() -> R<T>) -> R<T> {
    let old = REF_MAP.with(|m| m.borrow_mut().take());
    let r = f();
    REF_MAP.with(|m| *m.borrow_mut() = old);
    r
}

/// The declared property `name` of a SoapVar and the like, as stored.
pub(crate) fn raw_prop(h: &ObjectHandle, name: &str) -> Value {
    h.borrow()
        .props()
        .get(&PhpStr::from(name))
        .cloned()
        .unwrap_or(Value::Null)
}

pub(crate) fn raw_prop_deref(h: &ObjectHandle, name: &str) -> Value {
    crate::deref(&raw_prop(h, name))
}

pub(crate) fn is_class(host: &dyn Host, v: &Value, class: &str) -> bool {
    match v {
        Value::Object(h) => {
            let id = h.borrow().class;
            host.class_name(id).is_some_and(|n| n == class.as_bytes())
        }
        _ => false,
    }
}

fn soap_var(host: &dyn Host, v: &Value) -> Option<ObjectHandle> {
    match v {
        Value::Object(h) if is_class(host, v, "SoapVar") => Some(h.clone()),
        _ => None,
    }
}

fn prop_str(h: &ObjectHandle, name: &str) -> Option<PhpStr> {
    match raw_prop_deref(h, name) {
        Value::Str(s) => Some(s),
        _ => None,
    }
}

fn protected(key: usize) -> bool {
    PROTECTED.with(|p| p.borrow().contains(&key))
}

/// GC_TRY_PROTECT_RECURSION around `f`.
fn protect<T>(key: usize, f: impl FnOnce() -> T) -> T {
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            PROTECTED.with(|p| p.borrow_mut().pop());
        }
    }
    PROTECTED.with(|p| p.borrow_mut().push(key));
    let _pop = Pop;
    f()
}

fn recursion_key(v: &Value) -> Option<usize> {
    match v {
        Value::Array(a) => Some(a.data_ptr()),
        Value::Object(h) => Some(Rc::as_ptr(h) as *const u8 as usize),
        _ => None,
    }
}

unsafe fn master_to_xml_int(
    host: &mut dyn Host,
    encode: Option<&EncodePtr>,
    data: &Data,
    style: i32,
    parent: Node,
    check_class_map: bool,
) -> R<Node> {
    // Special handling of class SoapVar
    if let Some(var) = soap_var(host, &data.v) {
        let Value::Int(enc_type) = raw_prop_deref(&var, "enc_type") else {
            return Err(soap_error(
                host,
                b"Encoding: SoapVar has no 'enc_type' property",
            ));
        };
        let sdl = sdl();
        let mut enc = None;
        if let Some(stype) = prop_str(&var, "enc_stype") {
            let ns = prop_str(&var, "enc_ns");
            enc = match &ns {
                Some(ns) => get_encoder(sdl.as_deref(), Some(ns.as_bytes()), stype.as_bytes()),
                None => get_encoder_ex(sdl.as_deref(), stype.as_bytes()),
            };
            if enc.is_none() {
                let nscat = match &ns {
                    Some(ns) => [ns.as_bytes(), b":", stype.as_bytes()].concat(),
                    None => stype.as_bytes().to_vec(),
                };
                enc = typemap_find(&nscat);
            }
        }
        if enc.is_none() {
            enc = Some(get_conversion(host, enc_type as i32)?);
        }
        let value = {
            let v = raw_prop(&var, "enc_value");
            // The property's slot goes with the object.
            match v {
                Value::Ref(_) => Data::slot(&v),
                v => Data::temp(v),
            }
        };
        let node = master_to_xml(host, enc.as_ref(), &value, style, parent)?;

        let same = match (encode, &enc) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        };
        if style == SOAP_ENCODED || (sdl.is_some() && !same) {
            if let Some(stype) = prop_str(&var, "enc_stype") {
                let ns = prop_str(&var, "enc_ns");
                set_ns_and_type_ex(node, ns.as_ref().map(|n| n.as_bytes()), stype.as_bytes());
            }
        }
        if let Some(name) = prop_str(&var, "enc_name") {
            set_name(node, name.as_bytes());
        }
        if let Some(ns) = prop_str(&var, "enc_namens") {
            let nsp = encode_add_ns(node, Some(c_cut(ns.as_bytes())));
            xmlSetNs(node, nsp);
        }
        return Ok(node);
    }

    let mut encode = encode.cloned();
    let mut add_type = false;
    if check_class_map {
        if let (Some(map), Value::Object(h)) = (class_map(), &data.v) {
            if !protected(Rc::as_ptr(h) as *const u8 as usize) {
                let class = h.borrow().class;
                let class = host.class_name(class).unwrap_or_default();
                for (k, v) in map.iter() {
                    let (ArrayKey::Str(type_name), Value::Str(name)) = (k, crate::deref(v)) else {
                        continue;
                    };
                    if !name.as_bytes().eq_ignore_ascii_case(&class) {
                        continue;
                    }
                    // TODO: namespace isn't stored
                    let enc = sdl().and_then(|sdl| {
                        let ns = sdl.target_ns.get();
                        get_encoder(
                            Some(&sdl),
                            ns.as_ref().map(|n| n.to_bytes()),
                            c_cut(type_name.as_bytes()),
                        )
                        .or_else(|| find_encoder_by_type_name(&sdl, c_cut(type_name.as_bytes())))
                    });
                    if let Some(enc) = enc {
                        let same = encode.as_ref().is_some_and(|e| Rc::ptr_eq(e, &enc));
                        if !same && style == SOAP_LITERAL {
                            add_type = true;
                        }
                        encode = Some(enc);
                    }
                    break;
                }
            }
        }
    }

    let encode = match encode {
        Some(e) => e,
        None => get_conversion(host, UNKNOWN_TYPE)?,
    };
    let encode = typemapped(encode);
    let node = to_xml(host, &encode, data, style, parent)?;
    if add_type {
        set_ns_and_type(node, &encode);
    }
    Ok(node)
}

/// The typemap's encoder for the type of `encode`, if it has one.
fn typemapped(encode: EncodePtr) -> EncodePtr {
    if !with(|g| g.typemap.borrow().is_some()) {
        return encode;
    }
    encode
        .nscat()
        .and_then(|k| typemap_find(&k))
        .unwrap_or(encode)
}

/// `encode->to_xml(&encode->details, ...)`
unsafe fn to_xml(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    rhp_values::stack::deep(|| match e.to_xml {
        ToXml::Guess => guess_xml_convert(host, data, style, parent),
        ToXml::SdlGuess => sdl_guess_convert_xml(host, e, data, style, parent),
        ToXml::User => to_xml_user(host, e, data, style, parent),
        ToXml::Null => {
            let ret = new_bogus(parent);
            if style == SOAP_ENCODED {
                set_xsi_nil(ret);
            }
            Ok(ret)
        }
        ToXml::String => to_xml_string(host, e, data, style, parent),
        ToXml::Long => to_xml_long(host, e, data, style, parent),
        ToXml::Double => to_xml_double(host, e, data, style, parent),
        ToXml::Bool => to_xml_bool(host, e, data, style, parent),
        ToXml::ArrayMap => guess_array_map(host, data, style, parent),
        ToXml::Array => to_xml_array(host, e, data, style, parent),
        ToXml::Object => to_xml_object(host, e, data, style, parent),
        ToXml::Hexbin => to_xml_hexbin(host, e, data, style, parent),
        ToXml::Base64 => to_xml_base64(host, e, data, style, parent),
        ToXml::DateTime => {
            let f = ("%Y-%m-%dT%H:%M:%S", "Y-m-d\\TH:i:s.up");
            to_xml_datetime_ex(host, e, data, f, style, parent)
        }
        ToXml::Time => to_xml_datetime_ex(host, e, data, ("%H:%M:%S", "H:i:s.up"), style, parent),
        ToXml::Date => to_xml_datetime_ex(host, e, data, ("%Y-%m-%d", "Y-m-dp"), style, parent),
        ToXml::GYearMonth => to_xml_datetime_ex(host, e, data, ("%Y-%m", "Y-mp"), style, parent),
        ToXml::GYear => to_xml_datetime_ex(host, e, data, ("%Y", "Yp"), style, parent),
        ToXml::GMonthDay => to_xml_datetime_ex(host, e, data, ("--%m-%d", "--m-dp"), style, parent),
        ToXml::GDay => to_xml_datetime_ex(host, e, data, ("---%d", "---dp"), style, parent),
        ToXml::GMonth => to_xml_datetime_ex(host, e, data, ("--%m--", "--m--p"), style, parent),
        ToXml::List1 => to_xml_list(host, e, data, style, parent),
        ToXml::Map => to_xml_map(host, e, data, style, parent),
        ToXml::Any => to_xml_any(host, data, style, parent),
    })
}

/// `encode->to_zval(ret, &encode->details, data)`
unsafe fn to_zval(host: &mut dyn Host, e: &EncodePtr, node: Node) -> R<Value> {
    rhp_values::stack::deep(|| match e.to_zval {
        ToZval::Guess => guess_zval_convert(host, e, node),
        ToZval::SdlGuess => sdl_guess_convert_zval(host, e, node),
        ToZval::User => to_zval_user(host, e, node),
        ToZval::Null => Ok(Value::Null),
        ToZval::String => to_zval_string(host, e, node, Space::Keep),
        ToZval::StringR => to_zval_string(host, e, node, Space::Replace),
        ToZval::StringC => to_zval_string(host, e, node, Space::Collapse),
        ToZval::Long => to_zval_number(host, e, node, false),
        ToZval::Double => to_zval_number(host, e, node, true),
        ToZval::Bool => to_zval_bool(host, e, node),
        ToZval::Array => to_zval_array(host, e, node),
        ToZval::Object => to_zval_object(host, e, node, None),
        ToZval::Hexbin => to_zval_hexbin(host, e, node),
        ToZval::Base64 => to_zval_base64(host, e, node),
        ToZval::Map => to_zval_map(host, node),
        ToZval::Any => to_zval_any(host, node),
    })
}

pub(crate) unsafe fn master_to_xml(
    host: &mut dyn Host,
    encode: Option<&EncodePtr>,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    master_to_xml_int(host, encode, data, style, parent, true)
}

unsafe fn master_to_zval_int(host: &mut dyn Host, encode: &EncodePtr, node: Node) -> R<Value> {
    let mut encode = encode.clone();
    if with(|g| g.typemap.borrow().is_some()) {
        if encode.type_str.is_some() {
            encode = typemapped(encode);
        } else {
            let type_attr = xsi_attr(node, b"type");
            if !type_attr.is_null() {
                let (cptype, ns) = parse_namespace(attr_content(type_attr));
                let nsptr = search_ns(node, &ns);
                let nscat = if nsptr.is_null() {
                    cptype.to_bytes().to_vec()
                } else {
                    [cstr((*nsptr).href), b":", cptype.to_bytes()].concat()
                };
                if let Some(e) = typemap_find(&nscat) {
                    encode = e;
                }
            }
        }
    }
    let depth = with(|g| g.decode_depth.get());
    if depth >= SOAP_MAX_DECODE_DEPTH {
        return Err(soap_error(host, b"Encoding: Nesting level too deep"));
    }
    with(|g| g.decode_depth.set(depth + 1));
    let ret = to_zval(host, &encode, node);
    with(|g| g.decode_depth.set(depth));
    ret
}

/// Whether the type `enc` names leads back to itself: it cannot be used.
fn is_circular(enc: &EncodePtr) -> bool {
    let mut tmp = Some(enc.clone());
    while let Some(t) = tmp {
        let Some(st) = t.sdl_type() else { break };
        if st.kind.get() == TypeKind::Complex {
            break;
        }
        let next = st.encode.get();
        if let Some(n) = &next {
            if Rc::ptr_eq(enc, n) || Rc::ptr_eq(&t, n) {
                return true;
            }
        }
        tmp = next;
    }
    false
}

pub(crate) unsafe fn master_to_zval(
    host: &mut dyn Host,
    encode: Option<&EncodePtr>,
    node: Node,
) -> R<Value> {
    let node = check_and_resolve_href(host, node)?;
    let encode = match encode {
        None => get_conversion(host, UNKNOWN_TYPE)?,
        Some(encode) => {
            let mut encode = encode.clone();
            // Use xsi:type if it is defined
            let type_attr = xsi_attr(node, b"type");
            if !type_attr.is_null() {
                let sdl = sdl();
                let enc = get_encoder_from_prefix(sdl.as_deref(), node, attr_content(type_attr));
                if let Some(enc) = enc {
                    if !Rc::ptr_eq(&enc, &encode) && !is_circular(&enc) {
                        encode = enc;
                    }
                }
            }
            encode
        }
    };
    master_to_zval_int(host, &encode, node)
}

unsafe fn to_xml_user(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let mut ret: Node = std::ptr::null_mut();
    if let Some(cb) = e.map.as_ref().and_then(|m| m.to_xml.clone()) {
        let r = call_typemap(host, &cb, data.v.clone())?;
        if let Value::Str(s) = crate::deref(&r) {
            if let Some(doc) = soap_xml_parse_memory(host, s.as_bytes())? {
                // Skip a DOCTYPE or processing instruction before the root.
                let root = xmlDocGetRootElement(doc.0);
                if !root.is_null() {
                    ret = xmlDocCopyNode(root, (*parent).doc, 1);
                }
            }
        }
    }
    if ret.is_null() {
        ret = xmlNewDocNode((*parent).doc, std::ptr::null_mut(), BOGUS, std::ptr::null());
    }
    xmlAddChild(parent, ret);
    if style == SOAP_ENCODED {
        set_ns_and_type(ret, e);
    }
    Ok(ret)
}

/// call_user_function() with a typemap's callback.
fn call_typemap(host: &mut dyn Host, cb: &Value, arg: Value) -> R<Value> {
    if host.has_pending_throw() {
        return Ok(Value::Null);
    }
    if let Some(why) = host.check_callable(cb)? {
        let name = crate::ext::libxml::io::callable_name(host, cb);
        return Err(Thrown::error(
            "Error",
            format!(
                "Invalid callback {}, {why}",
                rhp_values::text::lossless(&name)
            ),
        ));
    }
    host.call_callable(cb, &[arg])
}

pub(crate) unsafe fn dump_node(node: Node) -> Vec<u8> {
    let buf = xmlBufferCreate();
    xmlNodeDump(buf, std::ptr::null_mut(), node, 0, 0);
    let s = cs(xmlBufferContent(buf));
    xmlBufferFree(buf);
    s
}

unsafe fn to_zval_user(host: &mut dyn Host, e: &EncodePtr, node: Node) -> R<Value> {
    let Some(cb) = e.map.as_ref().and_then(|m| m.to_zval.clone()) else {
        return Ok(Value::Null);
    };
    let copy = xmlCopyNode(node, 1);
    let s = dump_node(copy);
    xmlFreeNode(copy);
    let r = call_typemap(host, &cb, Value::str(s))?;
    Ok(crate::deref(&r))
}

#[derive(Clone, Copy, PartialEq)]
enum Space {
    Keep,
    Replace,
    Collapse,
}

/// FIND_XML_NULL
unsafe fn is_xml_null(node: Node) -> bool {
    node.is_null() || !xsi_attr(node, b"nil").is_null()
}

fn single_text_error(host: &mut dyn Host, e: &Encode) -> Thrown {
    let msg = [
        b"Encoding: Type '",
        type_name(e),
        b"' value must contain a single text or CDATA node",
    ]
    .concat();
    soap_error(host, &msg)
}

fn invalid_value(host: &mut dyn Host, e: &Encode) -> Thrown {
    let msg = [b"Encoding: Invalid value for type '", type_name(e), b"'"].concat();
    soap_error(host, &msg)
}

/// The only child of `node` when it is a text node or a CDATA section, and
/// whether it is a text node.
unsafe fn single_text(node: Node) -> Option<(*mut xmlChar, bool)> {
    let c = (*node).children;
    if !(*c).next.is_null() || (*c).content.is_null() {
        return None;
    }
    match (*c).type_ {
        XML_TEXT_NODE => Some(((*c).content, true)),
        XML_CDATA_SECTION_NODE => Some(((*c).content, false)),
        _ => None,
    }
}

/// `s` through the encoding of the client or server; `None` when the
/// conversion failed or none is set.
unsafe fn recode(
    s: &[u8],
    f: unsafe extern "C" fn(
        *mut xmlCharEncodingHandler,
        *mut xmlBuffer,
        *mut xmlBuffer,
    ) -> std::ffi::c_int,
) -> Option<Vec<u8>> {
    let handler = with(|g| g.encoding.get());
    if handler.is_null() {
        return None;
    }
    let input = xmlBufferCreate();
    xmlBufferAdd(input, mem_ptr(s).cast(), s.len() as i32);
    let out = xmlBufferCreate();
    let n = f(handler, out, input);
    let r = (n >= 0).then(|| cs(xmlBufferContent(out)));
    xmlBufferFree(out);
    xmlBufferFree(input);
    r
}

/// to_zval_string, to_zval_stringr and to_zval_stringc
unsafe fn to_zval_string(host: &mut dyn Host, e: &EncodePtr, node: Node, ws: Space) -> R<Value> {
    if is_xml_null(node) {
        return Ok(Value::Null);
    }
    if (*node).children.is_null() {
        return Ok(Value::str(""));
    }
    let Some((p, text)) = single_text(node) else {
        return Err(single_text_error(host, e));
    };
    if !text {
        return Ok(Value::str(cs(p)));
    }
    match ws {
        Space::Keep => {}
        Space::Replace => white_space_replace(content_bytes(p)),
        Space::Collapse => collapse_content(p),
    }
    Ok(Value::str(
        recode(cstr(p), xmlCharEncOutFunc).unwrap_or_else(|| cs(p)),
    ))
}

unsafe fn to_zval_base64(host: &mut dyn Host, e: &EncodePtr, node: Node) -> R<Value> {
    if is_xml_null(node) {
        return Ok(Value::Null);
    }
    if (*node).children.is_null() {
        return Ok(Value::str(""));
    }
    let Some((p, text)) = single_text(node) else {
        return Err(single_text_error(host, e));
    };
    if text {
        collapse_content(p);
    }
    match crate::ext::standard::base64::base64_decode(cstr(p), false) {
        Some(s) => Ok(Value::str(s)),
        None => Err(invalid_value(host, e)),
    }
}

unsafe fn to_zval_hexbin(host: &mut dyn Host, e: &EncodePtr, node: Node) -> R<Value> {
    if is_xml_null(node) {
        return Ok(Value::Null);
    }
    if (*node).children.is_null() {
        return Ok(Value::str(""));
    }
    let Some((p, text)) = single_text(node) else {
        return Err(single_text_error(host, e));
    };
    if text {
        collapse_content(p);
    }
    let s = cstr(p);
    if s.len() % 2 != 0 {
        let msg = [
            b"Encoding: Type '",
            type_name(e),
            b"' value must contain an even number of hexadecimal digits",
        ]
        .concat();
        return Err(soap_error(host, &msg));
    }
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let out: Option<Vec<u8>> = s
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[a, b]| Some(digit(a)? << 4 | digit(b)?))
        .collect();
    match out {
        Some(out) => Ok(Value::str(out)),
        None => Err(invalid_value(host, e)),
    }
}

/// zend_enum_fetch_case_value of an enum case; `Some(None)` for a case
/// without a value.
fn enum_value(host: &dyn Host, v: &Value) -> Option<Option<Value>> {
    let Value::Object(h) = v else { return None };
    let class = h.borrow().class;
    host.is_enum_class(class)
        .then(|| host.object_prop(v, b"value").map(|v| crate::deref(&v)))
}

/// zend_value_error: the message goes on being written, [`take_raised`]
/// throws it then.
fn raise_value_error(host: &mut dyn Host, msg: &str) {
    host.set_pending_throw(Thrown::error("ValueError", msg));
}

/// `r` of a message that was written, or what was thrown meanwhile.
pub(super) fn take_raised<T>(host: &mut dyn Host, r: R<T>) -> R<T> {
    match (host.take_pending_throw(), r) {
        (None, r) => r,
        (Some(t), Ok(_)) => Err(t),
        (Some(old), Err(t)) => Err(host.chain_thrown(t, old)),
    }
}

const NOT_BACKED: &str = "Non-backed enums have no default serialization";

/// get_serialization_string_from_zval. An object without a string is an
/// empty one here, too: the rest is encoded with the exception pending.
fn get_serialization_string(host: &mut dyn Host, v: &Value) -> R<Vec<u8>> {
    let r = match enum_value(host, v) {
        Some(None) => {
            raise_value_error(host, NOT_BACKED);
            return Ok(Vec::new());
        }
        Some(Some(v)) => crate::zend::zpp::zval_get_string(host, &v),
        None if matches!(v, Value::Object(_)) && host.has_pending_throw() => Ok(Vec::new()),
        None => crate::zend::zpp::zval_get_string(host, v),
    };
    match r {
        Err(t) if t.is_catchable() => {
            host.set_pending_throw(t);
            Ok(Vec::new())
        }
        r => r,
    }
}

fn get_serialization_long(host: &mut dyn Host, v: &Value) -> R<i64> {
    match enum_value(host, v) {
        Some(None) => raise_value_error(host, NOT_BACKED),
        Some(Some(Value::Int(n))) => return Ok(n),
        Some(Some(_)) => {
            raise_value_error(host, "String-backed enum cannot be serialized as int");
        }
        None => return crate::zend::zpp::zval_get_long(host, v),
    }
    Ok(0)
}

/// FIND_ZVAL_NULL
unsafe fn null_done(data: &Data, node: Node, style: i32) -> bool {
    if !data.is_null() {
        return false;
    }
    if style == SOAP_ENCODED {
        set_xsi_nil(node);
    }
    true
}

/// The start of a string that is not UTF-8, up to the byte at fault.
fn invalid_utf8_prefix(s: &[u8]) -> Vec<u8> {
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let cont = |i: usize| at(i) & 0xc0 == 0x80;
    let mut i = 0;
    loop {
        let c = at(i);
        i += 1;
        if c == 0 {
            return s[..i - 1].to_vec();
        }
        if c & 0x80 == 0 {
        } else if c & 0xe0 == 0xc0 && cont(i) {
            i += 1;
        } else if c & 0xf0 == 0xe0 && cont(i) && cont(i + 1) {
            i += 2;
        } else if c & 0xf8 == 0xf0 && cont(i) && cont(i + 1) && cont(i + 2) {
            i += 3;
        } else {
            let mut out = s[..i - 1].to_vec();
            out.extend_from_slice(format!("\\x{c:02x}...").as_bytes());
            return out;
        }
    }
}

unsafe fn add_text(node: Node, s: &[u8]) {
    let text = xmlNewTextLen(mem_ptr(s).cast(), s.len() as i32);
    xmlAddChild(node, text);
}

unsafe fn to_xml_string(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let ret = new_bogus(parent);
    if null_done(data, ret, style) {
        return Ok(ret);
    }
    let mut s = get_serialization_string(host, &data.v)?;
    if let Some(new) = recode(&s, xmlCharEncInFunc) {
        s = new;
    }
    let c = z(&s);
    if xmlCheckUTF8(zp(&c)) == 0 {
        let msg = [
            b"Encoding: string '",
            &invalid_utf8_prefix(&s)[..],
            b"' is not a valid utf-8 string",
        ]
        .concat();
        return Err(soap_error(host, &msg));
    }
    add_text(ret, &s);
    if style == SOAP_ENCODED {
        set_ns_and_type(ret, e);
    }
    Ok(ret)
}

unsafe fn to_xml_base64(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let ret = new_bogus(parent);
    if null_done(data, ret, style) {
        return Ok(ret);
    }
    let s = get_serialization_string(host, &data.v)?;
    add_text(ret, &crate::ext::standard::base64::base64_encode(&s));
    if style == SOAP_ENCODED {
        set_ns_and_type(ret, e);
    }
    Ok(ret)
}

unsafe fn to_xml_hexbin(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let ret = new_bogus(parent);
    if null_done(data, ret, style) {
        return Ok(ret);
    }
    let s = get_serialization_string(host, &data.v)?;
    let mut hex = Vec::with_capacity(s.len() * 2);
    for b in s {
        for d in [b >> 4, b & 15] {
            hex.push(b"0123456789ABCDEF"[d as usize]);
        }
    }
    add_text(ret, &hex);
    if style == SOAP_ENCODED {
        set_ns_and_type(ret, e);
    }
    Ok(ret)
}

/// to_zval_double and to_zval_long
unsafe fn to_zval_number(host: &mut dyn Host, e: &EncodePtr, node: Node, double: bool) -> R<Value> {
    if is_xml_null(node) || (*node).children.is_null() {
        return Ok(Value::Null);
    }
    let Some((p, true)) = single_text(node) else {
        return Err(single_text_error(host, e));
    };
    collapse_content(p);
    let s = cstr(p);
    let starts = |t: &[u8]| s.len() >= t.len() && s[..t.len()].eq_ignore_ascii_case(t);
    Ok(match conv::numeric_string(s) {
        Some(conv::Num::Int(n)) if double => Value::Float(n as f64),
        Some(conv::Num::Int(n)) => Value::Int(n),
        Some(conv::Num::Float(f)) => Value::Float(f),
        None if double && starts(b"NaN") => Value::Float(f64::NAN),
        None if double && starts(b"INF") => Value::Float(f64::INFINITY),
        None if double && starts(b"-INF") => Value::Float(f64::NEG_INFINITY),
        None => return Err(invalid_value(host, e)),
    })
}

unsafe fn to_xml_long(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let ret = new_bogus(parent);
    if null_done(data, ret, style) {
        return Ok(ret);
    }
    let s = if let Value::Float(f) = data.v {
        // "%0.0F"
        let f = f.floor();
        if f.is_nan() {
            "NAN".to_string()
        } else if f.is_infinite() {
            if f > 0.0 { "INF" } else { "-INF" }.to_string()
        } else {
            // (no "-0")
            format!("{:.0}", f + 0.0)
        }
    } else {
        get_serialization_long(host, &data.v)?.to_string()
    };
    set_content_len(ret, s.as_bytes());
    if style == SOAP_ENCODED {
        set_ns_and_type(ret, e);
    }
    Ok(ret)
}

unsafe fn to_xml_double(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let ret = new_bogus(parent);
    if null_done(data, ret, style) {
        return Ok(ret);
    }
    let f = crate::ext::standard::formatted_print::zval_get_double(host, &data.v)?;
    let precision = host.ini_get(b"precision").map_or(14, |p| crate::c_atol(&p));
    set_content_len(ret, &rhp_values::fmt::zend_gcvt(f, precision, b'E'));
    if style == SOAP_ENCODED {
        set_ns_and_type(ret, e);
    }
    Ok(ret)
}

unsafe fn to_zval_bool(host: &mut dyn Host, e: &EncodePtr, node: Node) -> R<Value> {
    if is_xml_null(node) || (*node).children.is_null() {
        return Ok(Value::Null);
    }
    let Some((p, true)) = single_text(node) else {
        return Err(single_text_error(host, e));
    };
    collapse_content(p);
    let s = cstr(p);
    let no = s.is_empty()
        || s == b"0"
        || s.eq_ignore_ascii_case(b"f")
        || s.eq_ignore_ascii_case(b"false");
    Ok(Value::Bool(!no))
}

unsafe fn to_xml_bool(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let ret = new_bogus(parent);
    if null_done(data, ret, style) {
        return Ok(ret);
    }
    let s = if crate::zend::object_handlers::is_true(host, &data.v)? {
        "true"
    } else {
        "false"
    };
    set_content_len(ret, s.as_bytes());
    if style == SOAP_ENCODED {
        set_ns_and_type(ret, e);
    }
    Ok(ret)
}

/// zend_update_property in the scope of the object's own class.
fn set_zval_property(host: &mut dyn Host, object: &Value, name: &[u8], v: Value) -> R<()> {
    let Value::Object(h) = object else {
        return Ok(());
    };
    let class = h.borrow().class;
    let class = host.class_name(class).unwrap_or_default();
    host.reflect_set_prop(object, &class, name, v)
}

/// zend_read_property, silent
fn get_zval_property(host: &mut dyn Host, object: &Value, name: &[u8]) -> R<Option<Data>> {
    match object {
        Value::Object(h) => {
            let class = h.borrow().class;
            let hooked = host.has_user_hooks(class);
            if !hooked {
                let raw = host.object_prop(object, name);
                if let Some(v) = raw.filter(|v| !matches!(v, Value::Undef)) {
                    return Ok(Some(Data::temp(v)));
                }
            }
            let v = if hooked && host.class_has_property(class, name) {
                if host.has_pending_throw() {
                    return Ok(None);
                }
                let class = host.class_name(class).unwrap_or_default();
                host.reflect_get_prop(object, &class, name)?
            } else if host.object_prop_exists_as(object, name) {
                host.object_prop(object, name)
            } else if host.has_pending_throw() {
                // (magic methods do not run then)
                None
            } else if host.class_has_method(class, b"__get") {
                let set = if host.class_has_method(class, b"__isset") {
                    let set = host.call_method(h, b"__isset", vec![Value::str(name)])?;
                    crate::zend::object_handlers::is_true(host, &set)?
                } else {
                    true
                };
                if set {
                    Some(host.call_method(h, b"__get", vec![Value::str(name)])?)
                } else {
                    None
                }
            } else {
                None
            };
            Ok(v.filter(|v| !matches!(v, Value::Undef)).map(|v| {
                let d = Data::temp(v);
                // What a getter made goes with the message.
                REF_MAP.with(|m| {
                    if let Some(m) = m.borrow_mut().as_mut() {
                        m.keep.push(d.v.clone());
                    }
                });
                d
            }))
        }
        Value::Array(a) => Ok(a
            .get(&ArrayKey::Str(PhpStr::from_bytes(name.to_vec())))
            .or_else(|| match ArrayKey::from_bytes(name) {
                // (a numeric name is not found under its number)
                ArrayKey::Int(_) => None,
                k => a.get(&k),
            })
            .map(Data::slot)),
        _ => Ok(None),
    }
}

fn unset_zval_property(host: &mut dyn Host, object: &Value, name: &[u8]) {
    if let Value::Object(h) = object {
        let key = PhpStr::from_bytes(name.to_vec());
        host.prop_store(h, &key, None);
    }
}

fn str_key(name: &[u8]) -> ArrayKey {
    ArrayKey::Str(PhpStr::from_bytes(name.to_vec()))
}

unsafe fn model_to_zval_any(host: &mut dyn Host, ret: &Value, mut node: Node) -> R<()> {
    let mut any: Option<Value> = None;
    let mut name: Option<Vec<u8>> = None;
    let anyxml = get_conversion(host, XSD_ANYXML)?;

    while !node.is_null() {
        if get_zval_property(host, ret, cstr((*node).name))?.is_none() {
            let mut val = master_to_zval(host, Some(&anyxml), node)?;

            if let Some(a) = any.take() {
                any = Some(if matches!(a, Value::Array(_)) {
                    a
                } else {
                    // Convert into array
                    let mut arr = PhpArray::new();
                    match &name {
                        Some(n) => arr.insert(str_key(n), a),
                        None => arr.push(a),
                    }
                    Value::Array(arr)
                });
            }

            if matches!(&val, Value::Str(s) if s.as_bytes().first() == Some(&b'<')) {
                name = None;
                while !(*node).next.is_null() {
                    let val2 = master_to_zval(host, Some(&anyxml), (*node).next)?;
                    let (Value::Str(a), Value::Str(b)) = (&val, &val2) else {
                        break;
                    };
                    val = Value::str([a.as_bytes(), b.as_bytes()].concat());
                    node = (*node).next;
                }
            } else {
                name = Some(cs((*node).name));
            }

            match (any.as_mut(), name.take()) {
                (None, Some(n)) => {
                    // Convert into array
                    let mut arr = PhpArray::new();
                    arr.insert(str_key(&n), val);
                    any = Some(Value::Array(arr));
                }
                (None, None) => any = Some(val),
                // Add array element
                (Some(Value::Array(a)), Some(n)) => match a.get_mut(&str_key(&n)) {
                    Some(Value::Array(el)) => el.push(val),
                    // Convert into array: php makes it where `any` itself is,
                    // so the other elements are gone.
                    Some(el) => {
                        let mut arr = PhpArray::new();
                        arr.push(std::mem::replace(el, Value::Null));
                        arr.push(val);
                        any = Some(Value::Array(arr));
                    }
                    None => a.insert(str_key(&n), val),
                },
                (Some(Value::Array(a)), None) => a.push(val),
                (Some(_), _) => {}
            }
        }
        node = (*node).next;
    }
    if let Some(any) = any {
        set_zval_property(host, ret, b"any", any)?;
    }
    Ok(())
}

fn fixed_error(host: &mut dyn Host, what: &str, name: &[u8], fixed: &[u8], value: &[u8]) -> Thrown {
    let msg = [
        b"Encoding: ",
        what.as_bytes(),
        b" '",
        name,
        b"' has fixed value '",
        fixed,
        b"' (value '",
        value,
        b"' is not allowed)",
    ]
    .concat();
    soap_error(host, &msg)
}

/// Decode `text` as if it were the content of an element of type `enc`.
unsafe fn decode_text(
    host: &mut dyn Host,
    enc: Option<&EncodePtr>,
    doc: *mut XmlDoc,
    text: &[u8],
    set: bool,
) -> R<Value> {
    let dummy = Loose(xmlNewDocNode(
        doc,
        std::ptr::null_mut(),
        BOGUS,
        std::ptr::null(),
    ));
    let text = z(text);
    if set {
        xmlNodeSetContent(dummy.0, zp(&text));
    } else {
        xmlAddChild(dummy.0, xmlNewText(zp(&text)));
    }
    master_to_zval(host, enc, dummy.0)
}

/// The value of one element of a model: `r_node`, what its href led to.
unsafe fn model_element_value(
    host: &mut dyn Host,
    el: &SdlType,
    name: &[u8],
    node: Node,
    r_node: Node,
) -> R<Value> {
    let enc = el.encode.get();
    let fixed = el.fixed.get();
    if let Some(content) = child_content(r_node) {
        if let Some(fixed) = &fixed {
            if fixed.to_bytes() != content {
                return Err(fixed_error(
                    host,
                    "Element",
                    name,
                    fixed.to_bytes(),
                    content,
                ));
            }
        }
        return master_to_zval(host, enc.as_ref(), r_node);
    }
    if let Some(fixed) = fixed {
        return decode_text(host, enc.as_ref(), (*node).doc, fixed.to_bytes(), true);
    }
    if let (Some(def), false) = (el.def.get(), el.nillable.get()) {
        return decode_text(host, enc.as_ref(), (*node).doc, def.to_bytes(), true);
    }
    master_to_zval(host, enc.as_ref(), r_node)
}

unsafe fn model_to_zval_object(
    host: &mut dyn Host,
    ret: &Value,
    model: &ContentModel,
    data: Node,
) -> R<()> {
    match model.kind.get() {
        ContentKind::Element => {
            let Some(el) = &model.element else {
                return Ok(());
            };
            let Some(name) = el.name.get() else {
                return Ok(());
            };
            let name = name.to_bytes();
            let mut node = get_node((*data).children, name);
            if node.is_null() {
                return Ok(());
            }
            let r_node = check_and_resolve_href(host, node)?;
            let mut val = model_element_value(host, el, name, node, r_node)?;
            node = get_node((*node).next, name);
            if !node.is_null() {
                let mut array = PhpArray::new();
                array.push(val);
                while !node.is_null() {
                    array.push(model_element_value(host, el, name, node, node)?);
                    node = get_node((*node).next, name);
                }
                val = Value::Array(array);
            } else if (!matches!(val, Value::Null) || !el.nillable.get())
                && features() & SOAP_SINGLE_ELEMENT_ARRAYS != 0
                && model.repeats()
            {
                let mut array = PhpArray::new();
                array.push(val);
                val = Value::Array(array);
            }
            set_zval_property(host, ret, name, val)
        }
        ContentKind::All | ContentKind::Sequence | ContentKind::Choice => {
            let mut any = false;
            let content = model.content.borrow().clone();
            for tmp in content {
                if tmp.kind.get() == ContentKind::Any {
                    any = true;
                } else {
                    rhp_values::stack::deep(|| model_to_zval_object(host, ret, &tmp, data))?;
                }
            }
            if any {
                model_to_zval_any(host, ret, (*data).children)?;
            }
            Ok(())
        }
        ContentKind::Group => match model.group_model() {
            Some(m) => rhp_values::stack::deep(|| model_to_zval_object(host, ret, &m, data)),
            None => Ok(()),
        },
        ContentKind::GroupRef | ContentKind::Any => Ok(()),
    }
}

/// object_init_ex()
fn object_init(host: &mut dyn Host, class: Option<&[u8]>) -> R<Value> {
    match class {
        None => Ok(host.make_object(Vec::new())),
        Some(c) => host.reflect_new_instance(c, Vec::new(), false),
    }
}

/// A type that is no structure: its value goes into the property `_`.
fn is_simple(t: &SdlType) -> bool {
    matches!(
        t.kind.get(),
        TypeKind::Simple | TypeKind::List | TypeKind::Union
    )
}

/// The encoder of the simple type a restriction or extension goes back to.
fn simple_base(st: &SdlType) -> Option<EncodePtr> {
    let mut enc = st.encode.get();
    // (types can be derived in a circle)
    for _ in 0..SOAP_MAX_DECODE_DEPTH {
        let e = enc.as_ref()?;
        match e.sdl_type() {
            Some(t) if !is_simple(&t) => enc = t.encode.get(),
            _ => return enc,
        }
    }
    None
}

/// Struct decode (to_zval_object_ex)
unsafe fn to_zval_object(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: Node,
    pce: Option<&[u8]>,
) -> R<Value> {
    let mut ce: Option<Vec<u8>> = pce.map(<[u8]>::to_vec);
    if ce.is_none() {
        if let (Some(map), Some(type_str)) = (class_map(), e.type_str()) {
            let find = |k: &[u8]| map.get(&str_key(k)).map(crate::deref);
            let classname = e
                .clark_notation
                .as_ref()
                .and_then(|c| find(c.to_bytes()))
                .or_else(|| find(type_str));
            if let Some(Value::Str(name)) = classname {
                match host.resolve_class_autoload(name.as_bytes())? {
                    Some(id) => ce = host.class_name(id),
                    None => {
                        let msg = format!(
                            "Class \"{}\" not found",
                            rhp_values::text::lossless(name.as_bytes())
                        );
                        return Err(Thrown::error("Error", msg));
                    }
                }
            }
        }
    }
    let ce = ce.as_deref();

    let Some(st) = e.sdl_type() else {
        if is_xml_null(data) {
            return Ok(Value::Null);
        }
        if let Some(v) = soap_check_xml_ref(data) {
            return Ok(v);
        }
        let ret = object_init(host, ce)?;
        soap_add_xml_ref(&ret, data);
        let mut trav = (*data).children;
        while !trav.is_null() {
            if is_element(trav) {
                let name = cstr((*trav).name);
                let val = master_to_zval(host, None, trav)?;
                match get_zval_property(host, &ret, name)? {
                    None => {
                        let more = !get_node((*trav).next, name).is_null();
                        let val = if more {
                            let mut arr = PhpArray::new();
                            arr.push(val);
                            Value::Array(arr)
                        } else {
                            val
                        };
                        set_zval_property(host, &ret, name, val)?;
                    }
                    // Property already exist - make array
                    Some(d) => {
                        let mut arr = match d.v {
                            Value::Array(a) => a,
                            v => {
                                let mut a = PhpArray::new();
                                a.push(v);
                                a
                            }
                        };
                        // Add array element
                        arr.push(val);
                        set_zval_property(host, &ret, name, Value::Array(arr))?;
                    }
                }
            }
            trav = (*trav).next;
        }
        return Ok(ret);
    };

    let base = st.encode.get().filter(|b| !Rc::ptr_eq(b, e));
    let mut redo_any = false;
    let ret;
    match (st.kind.get(), base) {
        (TypeKind::Restriction, Some(_)) => {
            let enc = simple_base(&st);
            if enc.is_none() && is_xml_null(data) {
                return Ok(Value::Null);
            }
            if let Some(v) = soap_check_xml_ref(data) {
                return Ok(v);
            }
            ret = object_init(host, ce)?;
            match enc {
                Some(enc) => {
                    let base = master_to_zval_int(host, &enc, data)?;
                    set_zval_property(host, &ret, b"_", base)?;
                }
                None => soap_add_xml_ref(&ret, data),
            }
        }
        (TypeKind::Extension, Some(base)) => {
            let bt = base.sdl_type();
            if let Some(bt) = bt.filter(|t| !is_simple(t)) {
                if is_xml_null(data) {
                    return Ok(Value::Null);
                }
                if let Some(v) = soap_check_xml_ref(data) {
                    return Ok(v);
                }
                let array_base = bt
                    .encode
                    .get()
                    .is_some_and(|e| e.ty == IS_ARRAY || e.ty == SOAP_ENC_ARRAY);
                let mut v = if ce.is_some() && base.to_zval == ToZval::SdlGuess && !array_base {
                    rhp_values::stack::deep(|| to_zval_object(host, &base, data, ce))?
                } else {
                    master_to_zval_int(host, &base, data)?
                };
                // `zobj->ce = ce`
                if let (Some(ce), Value::Object(h)) = (ce, &v) {
                    if is_class(host, &v, "stdClass") && !ce.eq_ignore_ascii_case(b"stdClass") {
                        let entries: Vec<(PhpStr, Value)> = h
                            .borrow()
                            .props()
                            .iter()
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect();
                        let new = object_init(host, Some(ce))?;
                        for (k, v) in entries {
                            set_zval_property(host, &new, k.as_bytes(), v)?;
                        }
                        v = new;
                    }
                }
                soap_add_xml_ref(&v, data);
                redo_any = get_zval_property(host, &v, b"any")?.is_some();
                ret = v;
            } else {
                if let Some(v) = soap_check_xml_ref(data) {
                    return Ok(v);
                }
                ret = object_init(host, ce)?;
                soap_add_xml_ref(&ret, data);
                let base = master_to_zval_int(host, &base, data)?;
                set_zval_property(host, &ret, b"_", base)?;
            }
        }
        _ => {
            if is_xml_null(data) {
                return Ok(Value::Null);
            }
            if let Some(v) = soap_check_xml_ref(data) {
                return Ok(v);
            }
            ret = object_init(host, ce)?;
            soap_add_xml_ref(&ret, data);
        }
    }
    if data.is_null() {
        return Ok(ret);
    }
    if let Some(model) = st.model.get() {
        model_to_zval_object(host, &ret, &model, data)?;
        if redo_any {
            if get_zval_property(host, &ret, b"any")?.is_none() {
                model_to_zval_any(host, &ret, (*data).children)?;
                soap_add_xml_ref(&ret, data);
            } else {
                unset_zval_property(host, &ret, b"any");
            }
        }
    }
    let attributes: Vec<Rc<SdlAttribute>> = st
        .attributes
        .borrow()
        .as_ref()
        .map_or_else(Vec::new, |t| t.values().cloned().collect());
    for attr in attributes {
        let Some(name) = attr.name.get() else {
            continue;
        };
        let name = name.to_bytes();
        let fixed = attr.fixed.get();
        let str_val = match attr_text(get_attribute_any_ns(props(data), name)) {
            Some(s) => {
                if let Some(fixed) = fixed.filter(|f| f.to_bytes() != s) {
                    return Err(fixed_error(host, "Attribute", name, fixed.to_bytes(), s));
                }
                Some(s.to_vec())
            }
            None => fixed
                .or_else(|| attr.def.get())
                .map(|s| s.to_bytes().to_vec()),
        };
        if let Some(s) = str_val {
            let enc = attr.encode.get();
            let v = decode_text(host, enc.as_ref(), std::ptr::null_mut(), &s, false)?;
            set_zval_property(host, &ret, name, v)?;
        }
    }
    Ok(ret)
}

/// The name and, for a qualified element of a literal message, the
/// namespace of what `el` was encoded to.
unsafe fn name_property(property: Node, el: &SdlType, style: i32) {
    if let Some(name) = el.name.get() {
        xmlNodeSetName(property, zp(&name));
    }
    if style == SOAP_LITERAL && el.form.get() == Form::Qualified {
        if let Some(ns) = el.namens.get() {
            let nsp = encode_add_ns(property, Some(ns.to_bytes()));
            xmlSetNs(property, nsp);
        }
    }
}

unsafe fn check_fixed(host: &mut dyn Host, el: &SdlType, property: Node) -> R<()> {
    if let (Some(content), Some(fixed)) = (child_content(property), el.fixed.get()) {
        if fixed.to_bytes() != content {
            let name = el.name.get().unwrap_or_else(|| rcs(b""));
            return Err(fixed_error(
                host,
                "Element",
                name.to_bytes(),
                fixed.to_bytes(),
                content,
            ));
        }
    }
    Ok(())
}

unsafe fn nil_child(parent: Node) -> Node {
    let property = new_bogus(parent);
    set_xsi_nil(property);
    property
}

/// 0: the object does not fit the model; 1: written; 2: nothing to write.
unsafe fn model_to_xml_object(
    host: &mut dyn Host,
    node: Node,
    model: &ContentModel,
    object: &Value,
    style: i32,
    mut strict: bool,
) -> R<i32> {
    match model.kind.get() {
        ContentKind::Element => {
            let Some(el) = &model.element else {
                return Ok(1);
            };
            let name = el.name.get().unwrap_or_else(|| rcs(b""));
            let data = get_zval_property(host, object, name.to_bytes())?;
            let min = model.min_occurs.get();
            let Some(data) = data else {
                return if strict && el.nillable.get() && min > 0 {
                    let property = nil_child(node);
                    name_property(property, el, style);
                    Ok(1)
                } else if min == 0 {
                    Ok(2)
                } else if strict {
                    let msg =
                        [b"Encoding: object has no '", name.to_bytes(), b"' property"].concat();
                    Err(soap_error(host, &msg))
                } else {
                    Ok(0)
                };
            };
            if data.is_null() && !el.nillable.get() && min > 0 && !strict {
                return Ok(0);
            }
            let enc = el.encode.get();
            match &data.v {
                Value::Array(ht) if model.repeats() && is_list(ht) => {
                    for val in ht.values() {
                        let val = Data::slot(val);
                        let property = if val.is_null() && el.nillable.get() {
                            nil_child(node)
                        } else {
                            let p = master_to_xml(host, enc.as_ref(), &val, style, node)?;
                            check_fixed(host, el, p)?;
                            p
                        };
                        name_property(property, el, style);
                    }
                }
                _ => {
                    let property = if data.is_null() && el.nillable.get() {
                        nil_child(node)
                    } else if data.is_null() && min == 0 {
                        return Ok(1);
                    } else {
                        let p = master_to_xml(host, enc.as_ref(), &data, style, node)?;
                        check_fixed(host, el, p)?;
                        p
                    };
                    name_property(property, el, style);
                }
            }
            Ok(1)
        }
        ContentKind::Any => match get_zval_property(host, object, b"any")? {
            Some(data) => {
                let enc = get_conversion(host, XSD_ANYXML)?;
                match &data.v {
                    Value::Array(ht) if model.repeats() && is_list(ht) => {
                        for val in ht.values() {
                            master_to_xml(host, Some(&enc), &Data::slot(val), style, node)?;
                        }
                    }
                    _ => {
                        master_to_xml(host, Some(&enc), &data, style, node)?;
                    }
                }
                Ok(1)
            }
            None if model.min_occurs.get() == 0 => Ok(2),
            None if strict => Err(soap_error(host, b"Encoding: object has no 'any' property")),
            None => Ok(0),
        },
        ContentKind::Sequence | ContentKind::All => {
            let content = model.content.borrow().clone();
            for tmp in content {
                let min = tmp.min_occurs.get();
                let r = rhp_values::stack::deep(|| {
                    model_to_xml_object(host, node, &tmp, object, style, strict && min > 0)
                })?;
                if r == 0 && (!strict || min > 0) {
                    return Ok(0);
                }
                strict = true;
            }
            Ok(1)
        }
        ContentKind::Choice => {
            let mut ret = 0;
            let content = model.content.borrow().clone();
            for tmp in content {
                let r = rhp_values::stack::deep(|| {
                    model_to_xml_object(host, node, &tmp, object, style, false)
                })?;
                if r == 1 {
                    return Ok(1);
                } else if r != 0 {
                    ret = 1;
                }
            }
            Ok(ret)
        }
        ContentKind::Group => match model.group_model() {
            Some(m) => {
                let strict = strict && model.min_occurs.get() > 0;
                rhp_values::stack::deep(|| {
                    model_to_xml_object(host, node, &m, object, style, strict)
                })
            }
            None => Ok(1),
        },
        ContentKind::GroupRef => Ok(1),
    }
}

fn model_array_element(model: &ContentModel) -> Option<SdlTypePtr> {
    match model.kind.get() {
        ContentKind::Element => model.element.clone().filter(|_| model.repeats()),
        ContentKind::Sequence | ContentKind::All | ContentKind::Choice => {
            match &model.content.borrow()[..] {
                [one] => model_array_element(one),
                _ => None,
            }
        }
        ContentKind::Group => model_array_element(&*model.group_model()?),
        ContentKind::GroupRef | ContentKind::Any => None,
    }
}

/// What php's `get_properties` of an object answers (a lazy one is
/// initialized): (name without its class, value).
fn object_table(host: &mut dyn Host, v: &Value) -> R<Vec<(Option<Vec<u8>>, Value)>> {
    let Value::Object(h) = v else {
        return Ok(Vec::new());
    };
    let h = &host.lazy_props_object(h)?;
    let sxe = crate::ext::simplexml::is_sxe_object(v);
    let own = if sxe || object_handlers::handlers_of(host, v).is_some_and(|t| t.foreach_properties)
    {
        let purpose = object_handlers::PropPurpose::ArrayCast;
        object_handlers::properties_for(host, h, purpose)?
    } else {
        None
    };
    // The keys of a property table are strings, also "5"; those of a
    // SimpleXMLElement's children may be integers.
    let table = own.unwrap_or_else(|| host.object_props_mangled(h));
    Ok(table
        .iter()
        .filter(|(_, v)| !matches!(v, Value::Undef))
        .map(|(k, v)| {
            let name = match k {
                ArrayKey::Int(_) if sxe => None,
                ArrayKey::Int(n) => Some(n.to_string().into_bytes()),
                ArrayKey::Str(k) => {
                    // zend_unmangle_property_name
                    let k = k.as_bytes();
                    let name = match k {
                        [0, rest @ ..] => match rest.iter().position(|&b| b == 0) {
                            Some(p) => &rest[p + 1..],
                            None => k,
                        },
                        k => k,
                    };
                    Some(name.to_vec())
                }
            };
            (name, v.clone())
        })
        .collect())
}

unsafe fn to_xml_object(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    if data.is_null() {
        let node = new_bogus(parent);
        if style == SOAP_ENCODED {
            set_xsi_nil(node);
            set_ns_and_type(node, e);
        }
        return Ok(node);
    }
    let has_props = matches!(
        data.v,
        Value::Object(_) | Value::Closure(_) | Value::Array(_)
    );

    let Some(st) = e.sdl_type() else {
        let node = new_bogus(parent);
        if soap_check_zval_ref(data, node) {
            return Ok(node);
        }
        let entries: Vec<(Option<Vec<u8>>, Data)> = match &data.v {
            Value::Array(a) => a
                .iter()
                .map(|(k, v)| {
                    let k = match k {
                        ArrayKey::Str(k) => Some(k.as_bytes().to_vec()),
                        ArrayKey::Int(_) => None,
                    };
                    (k, Data::slot(v))
                })
                .collect(),
            v => object_table(host, v)?
                .into_iter()
                .map(|(k, v)| (k, Data::temp(v)))
                .collect(),
        };
        for (name, v) in entries {
            let enc = get_conversion(host, z_type(&v.v))?;
            let property = master_to_xml(host, Some(&enc), &v, style, node)?;
            if let Some(name) = name {
                set_name(property, &name);
            }
        }
        if style == SOAP_ENCODED {
            set_ns_and_type(node, e);
        }
        return Ok(node);
    };

    let base = st.encode.get().filter(|b| !Rc::ptr_eq(b, e));
    let node = match (st.kind.get(), base) {
        (TypeKind::Restriction, Some(_)) => match simple_base(&st) {
            Some(enc) => simple_content(host, &enc, data, has_props, style, parent)?,
            None => new_bogus(parent),
        },
        (TypeKind::Extension, Some(base)) => {
            if base.sdl_type().is_some_and(|t| !is_simple(&t)) {
                match recursion_key(&data.v) {
                    Some(key) => protect(key, || {
                        master_to_xml(host, Some(&base), data, style, parent)
                    })?,
                    None => master_to_xml(host, Some(&base), data, style, parent)?,
                }
            } else {
                simple_content(host, &base, data, has_props, style, parent)?
            }
        }
        _ => new_bogus(parent),
    };

    if soap_check_zval_ref(data, node) {
        return Ok(node);
    }
    if has_props {
        let model = st.model.get();
        let array_el = match (&data.v, &model) {
            (Value::Array(a), Some(m)) if st.attributes.borrow().is_none() && is_list(a) => {
                model_array_element(m)
            }
            _ => None,
        };
        if let (Some(el), Value::Array(a)) = (array_el, &data.v) {
            let enc = el.encode.get();
            for val in a.values() {
                let val = Data::slot(val);
                let property = if val.is_null() && el.nillable.get() {
                    nil_child(node)
                } else {
                    master_to_xml(host, enc.as_ref(), &val, style, node)?
                };
                name_property(property, &el, style);
            }
        } else if let Some(m) = model {
            model_to_xml_object(host, node, &m, &data.v, style, true)?;
        }
        let attributes: Vec<Rc<SdlAttribute>> = st
            .attributes
            .borrow()
            .as_ref()
            .map_or_else(Vec::new, |t| t.values().cloned().collect());
        // Attributes can't refer to other attributes as there's nothing to
        // attach the href to.
        without_ref_map(|| {
            for attr in &attributes {
                let Some(name) = attr.name.get() else {
                    continue;
                };
                let Some(v) = get_zval_property(host, &data.v, name.to_bytes())? else {
                    continue;
                };
                let enc = attr.encode.get();
                let dummy = Loose(master_to_xml(host, enc.as_ref(), &v, SOAP_LITERAL, node)?);
                let Some(content) = child_content(dummy.0) else {
                    continue;
                };
                if let Some(fixed) = attr.fixed.get().filter(|f| f.to_bytes() != content) {
                    let fixed = fixed.to_bytes();
                    return Err(fixed_error(
                        host,
                        "Attribute",
                        name.to_bytes(),
                        fixed,
                        content,
                    ));
                }
                let content = z(content);
                // we need to handle xml: namespace specially, since it is an
                // implicit schema. Otherwise, use form.
                let ns = attr.namens.get().filter(|ns| {
                    ns.to_bytes() == XML_NAMESPACE.as_bytes() || attr.form.get() == Form::Qualified
                });
                match ns {
                    Some(ns) => {
                        let nsp = encode_add_ns(node, Some(ns.to_bytes()));
                        xmlSetNsProp(node, nsp, zp(&name), zp(&content));
                    }
                    None => {
                        xmlSetProp(node, zp(&name), zp(&content));
                    }
                }
            }
            Ok(())
        })?;
    }
    if style == SOAP_ENCODED {
        set_ns_and_type(node, e);
    }
    Ok(node)
}

/// A structure over a simple type: its content is the property `_`.
unsafe fn simple_content(
    host: &mut dyn Host,
    enc: &EncodePtr,
    data: &Data,
    has_props: bool,
    style: i32,
    parent: Node,
) -> R<Node> {
    match get_zval_property(host, &data.v, b"_")? {
        Some(v) => master_to_xml(host, Some(enc), &v, style, parent),
        None if !has_props => master_to_xml(host, Some(enc), data, style, parent),
        None => Ok(new_bogus(parent)),
    }
}

/// Array encode
unsafe fn guess_array_map(host: &mut dyn Host, data: &Data, style: i32, parent: Node) -> R<Node> {
    let ty = match &data.v {
        Value::Array(a) if !is_list(a) => APACHE_MAP,
        Value::Array(_) => SOAP_ENC_ARRAY,
        _ => IS_NULL,
    };
    let enc = get_conversion(host, ty)?;
    master_to_xml(host, Some(&enc), data, style, parent)
}

/// The first dimension digit or `*` of an arraySize.
fn dims_12(s: &[u8]) -> &[u8] {
    let start = s.iter().position(|b| b.is_ascii_digit() || *b == b'*');
    &s[start.unwrap_or(s.len())..]
}

fn star_error(host: &mut dyn Host) -> Thrown {
    soap_error(
        host,
        b"Encoding: '*' may only be first arraySize value in list",
    )
}

fn calc_dimension_12(host: &mut dyn Host, s: &[u8]) -> R<usize> {
    let mut s = dims_12(s);
    let mut i = 0;
    if s.first() == Some(&b'*') {
        i += 1;
        s = &s[1..];
    }
    let mut flag = false;
    for b in s {
        if b.is_ascii_digit() {
            if !flag {
                i += 1;
                flag = true;
            }
        } else if *b == b'*' {
            return Err(star_error(host));
        } else {
            flag = false;
        }
    }
    Ok(i.max(1))
}

fn index_error(host: &mut dyn Host) -> Thrown {
    soap_error(host, b"Encoding: array index out of range")
}

fn add_digit(host: &mut dyn Host, position: &mut i32, digit: u8) -> R<()> {
    let digit = (digit - b'0') as i32;
    if *position > (i32::MAX - digit) / 10 {
        return Err(index_error(host));
    }
    *position = *position * 10 + digit;
    Ok(())
}

fn get_position_12(host: &mut dyn Host, dimension: usize, s: &[u8]) -> R<Vec<i32>> {
    let mut pos = vec![0; dimension];
    let mut s = dims_12(s);
    // the position being read, one ahead
    let mut i = 0;
    if s.first() == Some(&b'*') {
        s = &s[1..];
        i += 1;
    }
    let mut flag = false;
    for b in s {
        if b.is_ascii_digit() {
            if !flag {
                i += 1;
                flag = true;
            }
            add_digit(host, &mut pos[i - 1], *b)?;
        } else if *b == b'*' {
            return Err(star_error(host));
        } else {
            flag = false;
        }
    }
    Ok(pos)
}

fn calc_dimension(s: &[u8]) -> usize {
    1 + s
        .iter()
        .take_while(|b| **b != b']')
        .filter(|b| **b == b',')
        .count()
}

fn get_position(host: &mut dyn Host, dimension: usize, s: &[u8]) -> R<Vec<i32>> {
    let mut pos = vec![0; dimension];
    let mut i = 0;
    for b in s.iter().take_while(|b| **b != b']') {
        if i >= dimension {
            break;
        }
        if b.is_ascii_digit() {
            add_digit(host, &mut pos[i], *b)?;
        } else if *b == b',' {
            i += 1;
        }
    }
    Ok(pos)
}

/// What names the items of an array.
struct Items<'a> {
    ty: Option<&'a SdlTypePtr>,
    enc: Option<&'a EncodePtr>,
    ns: *mut XmlNs,
    style: i32,
}

unsafe fn name_item(xparam: Node, it: &Items) {
    if let Some(t) = it.ty {
        if let Some(name) = t.name.get() {
            xmlNodeSetName(xparam, zp(&name));
        }
    } else if let (SOAP_LITERAL, Some(t)) = (it.style, it.enc.and_then(|e| e.type_str.clone())) {
        xmlNodeSetName(xparam, zp(&t));
        xmlSetNs(xparam, it.ns);
    } else {
        xmlNodeSetName(xparam, c"item".as_ptr().cast());
    }
}

unsafe fn add_xml_array_elements(
    host: &mut dyn Host,
    parent: Node,
    it: &Items,
    dims: &[i32],
    data: Option<&Value>,
) -> R<()> {
    let last = dims.len() == 1;
    let mut j = 0;
    let array = match data {
        Some(Value::Array(a)) => Some(a),
        _ => None,
    };
    if let Some(a) = array {
        if protected(a.data_ptr()) {
            raise_value_error(host, "Recursive array cannot be encoded");
            return Ok(());
        }
        protect(a.data_ptr(), || -> R<()> {
            for v in a.values() {
                if j >= dims[0] {
                    break;
                }
                let d = Data::slot(v);
                if last {
                    let own;
                    let enc = match it.enc {
                        Some(e) => e,
                        None => {
                            own = get_conversion(host, z_type(&d.v))?;
                            &own
                        }
                    };
                    let xparam = master_to_xml(host, Some(enc), &d, it.style, parent)?;
                    name_item(xparam, it);
                } else {
                    rhp_values::stack::deep(|| {
                        add_xml_array_elements(host, parent, it, &dims[1..], Some(&d.v))
                    })?;
                }
                j += 1;
            }
            Ok(())
        })?;
    }
    while j < dims[0] {
        if last {
            name_item(new_bogus(parent), it);
        } else {
            rhp_values::stack::deep(|| add_xml_array_elements(host, parent, it, &dims[1..], None))?;
        }
        j += 1;
    }
    Ok(())
}

fn enc_ns(version: i32) -> &'static [u8] {
    if version == SOAP_1_1 {
        SOAP_1_1_ENC_NAMESPACE.as_bytes()
    } else {
        SOAP_1_2_ENC_NAMESPACE.as_bytes()
    }
}

/// The WSDL attribute `name` on the attribute `attr` of an array type.
fn array_attr(st: Option<&SdlTypePtr>, attr: &str, name: &str) -> Option<ExtraAttribute> {
    st?.attribute(attr.as_bytes())?.extra(name.as_bytes())
}

const ARRAY_TYPE: (&str, &str) = (
    "http://schemas.xmlsoap.org/soap/encoding/:arrayType",
    "http://schemas.xmlsoap.org/wsdl/:arrayType",
);
const ITEM_TYPE: (&str, &str) = (
    "http://www.w3.org/2003/05/soap-encoding:itemType",
    "http://schemas.xmlsoap.org/wsdl/:itemType",
);
const ARRAY_SIZE: (&str, &str) = (
    "http://www.w3.org/2003/05/soap-encoding:arraySize",
    "http://schemas.xmlsoap.org/wsdl/:arraySize",
);

unsafe fn to_xml_array(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let st = e.sdl_type();
    let st = st.as_ref();
    let version = soap_version();
    let node = new_bogus(parent);

    if data.is_null() {
        if style == SOAP_ENCODED {
            set_xsi_nil(node);
            array_xsi_type(node, version, e);
        }
        return Ok(node);
    }

    let mut value = data.v.clone();
    if let Value::Object(h) = &data.v {
        let class = h.borrow().class;
        let class = host.class_name(class).unwrap_or_default();
        if host.reflect_is_a(&class, b"Traversable") {
            value = host.call_callable(
                &Value::str("__soap_iterator_to_array"),
                std::slice::from_ref(&data.v),
            )?;
            REF_MAP.with(|m| {
                if let Some(m) = m.borrow_mut().as_mut() {
                    m.keep.push(value.clone());
                }
            });
        }
    }

    if let Value::Array(a) = &value {
        let count = a.len() as i32;
        let mut array_type = Vec::new();
        let mut enc = None;
        let mut element_type = None;
        let dims: Vec<i32>;
        let array_size: Vec<u8>;
        let join = |dims: &[i32]| {
            let d: Vec<String> = dims.iter().map(i32::to_string).collect();
            d.join(",").into_bytes()
        };
        let only = st
            .and_then(|t| t.only_element())
            .filter(|t| t.encode.get().is_some_and(|e| e.type_str.is_some()));
        let sdl = sdl();
        let sdl = sdl.as_deref();

        if let Some(ext) = array_attr(st, ARRAY_TYPE.0, ARRAY_TYPE.1) {
            let mut value = ext.val.to_bytes();
            let mut dimension = 1;
            if let Some(p) = value.iter().rposition(|&b| b == b'[') {
                dimension = calc_dimension(&value[p + 1..]);
                value = &value[..p];
            }
            match &ext.ns {
                Some(ns) => {
                    enc = get_encoder(sdl, Some(ns.to_bytes()), value);
                    get_type_str(node, Some(ns.to_bytes()), value, &mut array_type);
                }
                None => array_type.extend_from_slice(value),
            }
            let mut d = vec![0; dimension];
            d[0] = count;
            let mut el = Value::Array(a.clone());
            for d in d.iter_mut().skip(1) {
                let first = match &el {
                    Value::Array(a) => a.values().next().map(crate::deref),
                    _ => None,
                };
                if let Some(first) = first {
                    if let Value::Array(a) = &first {
                        *d = a.len() as i32;
                    }
                    el = first;
                }
            }
            array_size = join(&d);
            dims = d;
        } else if let Some(ext) = array_attr(st, ITEM_TYPE.0, ITEM_TYPE.1) {
            let value = ext.val.to_bytes();
            match &ext.ns {
                Some(ns) => {
                    enc = get_encoder(sdl, Some(ns.to_bytes()), value);
                    get_type_str(node, Some(ns.to_bytes()), value, &mut array_type);
                }
                None => array_type.extend_from_slice(value),
            }
            if let Some(ext) = array_attr(st, ARRAY_SIZE.0, ARRAY_SIZE.1) {
                dims = array_size_dims(host, ext.val.to_bytes(), count)?;
                array_size = join(&dims);
            } else {
                dims = vec![0];
                array_size = count.to_string().into_bytes();
            }
        } else if let Some(ext) = array_attr(st, ARRAY_SIZE.0, ARRAY_SIZE.1) {
            dims = array_size_dims(host, ext.val.to_bytes(), count)?;
            array_size = join(&dims);
            match only {
                Some(t) => {
                    enc = t.encode.get();
                    element_type = Some(t);
                    if let Some(e) = &enc {
                        get_type_str(node, e.ns(), type_name(e), &mut array_type);
                    }
                }
                None => enc = get_array_type(host, node, &value, &mut array_type)?,
            }
        } else {
            match only {
                Some(t) => {
                    enc = t.encode.get();
                    element_type = Some(t);
                    if let Some(e) = &enc {
                        get_type_str(node, e.ns(), type_name(e), &mut array_type);
                    }
                }
                None => enc = get_array_type(host, node, &value, &mut array_type)?,
            }
            array_size = count.to_string().into_bytes();
            dims = vec![count];
        }

        if style == SOAP_ENCODED {
            if version == SOAP_1_1 {
                if array_type == b"xsd:anyType" {
                    array_type = b"xsd:ur-type".to_vec();
                }
                let t = [&array_type[..], b"[", &array_size, b"]"].concat();
                set_ns_prop(node, enc_ns(version), c"arrayType", &t);
            } else {
                let size: Vec<u8> = array_size
                    .iter()
                    .map(|&b| if b == b',' { b' ' } else { b })
                    .collect();
                set_ns_prop(node, enc_ns(version), c"itemType", &array_type);
                set_ns_prop(node, enc_ns(version), c"arraySize", &size);
            }
        }

        let ns = enc
            .as_ref()
            .map_or(std::ptr::null_mut(), |e| encode_add_ns(node, e.ns()));
        let items = Items {
            ty: element_type.as_ref(),
            enc: enc.as_ref(),
            ns,
            style,
        };
        add_xml_array_elements(host, node, &items, &dims, Some(&value))?;
    }
    if style == SOAP_ENCODED {
        array_xsi_type(node, version, e);
    }
    Ok(node)
}

fn array_size_dims(host: &mut dyn Host, s: &[u8], count: i32) -> R<Vec<i32>> {
    let dimension = calc_dimension_12(host, s)?;
    let mut dims = get_position_12(host, dimension, s)?;
    if dims[0] == 0 {
        dims[0] = count;
    }
    Ok(dims)
}

unsafe fn array_xsi_type(node: Node, version: i32, e: &Encode) {
    if features() & SOAP_USE_XSI_ARRAY_TYPE != 0 {
        set_ns_and_type_ex(node, Some(enc_ns(version)), b"Array");
    } else {
        set_ns_and_type(node, e);
    }
}

/// Be forgiving for BC: an attribute of either version's encoding.
unsafe fn get_soap_enc_attribute(node: Node, name: &[u8]) -> Attr {
    let p = props(node);
    let res = get_attribute_ex(p, name, Some(SOAP_1_1_ENC_NAMESPACE.as_bytes()));
    if !res.is_null() {
        return res;
    }
    get_attribute_ex(p, name, Some(SOAP_1_2_ENC_NAMESPACE.as_bytes()))
}

/// `s` after its last `[`.
fn after_bracket(s: &[u8]) -> &[u8] {
    match s.iter().rposition(|&b| b == b'[') {
        Some(p) => &s[p..],
        None => s,
    }
}

unsafe fn to_zval_array(host: &mut dyn Host, e: &EncodePtr, data: Node) -> R<Value> {
    if is_xml_null(data) {
        return Ok(Value::Null);
    }
    let sdl = sdl();
    let sdl = sdl.as_deref();
    let st = e.sdl_type();
    let st = st.as_ref();
    let mut enc = None;
    let mut dims = vec![0];

    let parse_dims_12 = |host: &mut dyn Host, s: &[u8]| -> R<Vec<i32>> {
        let n = calc_dimension_12(host, s)?;
        get_position_12(host, n, s)
    };

    if let Some(s) = attr_text(get_soap_enc_attribute(data, b"arrayType")) {
        let (ty, ns) = parse_namespace(s);
        let mut ty = ty.to_bytes();
        let nsptr = search_ns(data, &ns);
        if let Some(p) = ty.iter().rposition(|&b| b == b'[') {
            let end = &ty[p + 1..];
            dims = get_position(host, calc_dimension(end), end)?;
            ty = &ty[..p];
        }
        if !nsptr.is_null() {
            enc = get_encoder(sdl, Some(cstr((*nsptr).href)), ty);
        }
    } else if let Some(s) = attr_text(get_soap_enc_attribute(data, b"itemType")) {
        let (ty, ns) = parse_namespace(s);
        let nsptr = search_ns(data, &ns);
        if !nsptr.is_null() {
            enc = get_encoder(sdl, Some(cstr((*nsptr).href)), ty.to_bytes());
        }
        if let Some(s) = attr_text(get_soap_enc_attribute(data, b"arraySize")) {
            dims = parse_dims_12(host, s)?;
        }
    } else if let Some(s) = attr_text(get_soap_enc_attribute(data, b"arraySize")) {
        dims = parse_dims_12(host, s)?;
    } else if let Some(ext) = array_attr(st, ARRAY_TYPE.0, ARRAY_TYPE.1) {
        let mut ty = ext.val.to_bytes();
        if let Some(p) = ty.iter().rposition(|&b| b == b'[') {
            ty = &ty[..p];
        }
        if let Some(ns) = &ext.ns {
            enc = get_encoder(sdl, Some(ns.to_bytes()), ty);
        }
    } else if let Some(ext) = array_attr(st, ITEM_TYPE.0, ITEM_TYPE.1) {
        if let Some(ns) = &ext.ns {
            enc = get_encoder(sdl, Some(ns.to_bytes()), ext.val.to_bytes());
        }
        if let Some(ext) = array_attr(st, ARRAY_SIZE.0, ARRAY_SIZE.1) {
            dims = parse_dims_12(host, ext.val.to_bytes())?;
        }
    } else {
        if let Some(ext) = array_attr(st, ARRAY_SIZE.0, ARRAY_SIZE.1) {
            dims = parse_dims_12(host, ext.val.to_bytes())?;
        }
        enc = st
            .and_then(|t| t.only_element())
            .and_then(|t| t.encode.get());
    }
    let dimension = dims.len();
    let mut pos = vec![0; dimension];
    if let Some(s) = attr_text(get_soap_enc_attribute(data, b"offset")) {
        pos = get_position(host, dimension, after_bracket(s))?;
    }

    let mut ret = PhpArray::new();
    let mut trav = (*data).children;
    while !trav.is_null() {
        if is_element(trav) {
            let position = get_soap_enc_attribute(trav, b"position");
            let val = master_to_zval(host, enc.as_ref(), trav)?;
            if let Some(s) = attr_text(position) {
                pos = get_position(host, dimension, after_bracket(s))?;
            }

            // Get/Create intermediate arrays for multidimensional arrays
            let mut ar = &mut ret;
            for &p in &pos[..dimension - 1] {
                let key = ArrayKey::Int(p as i64);
                if !matches!(ar.get(&key), Some(Value::Array(_))) {
                    ar.insert(key.clone(), Value::Array(PhpArray::new()));
                }
                let Some(Value::Array(next)) = ar.get_mut(&key) else {
                    unreachable!("just put there");
                };
                ar = next;
            }
            ar.insert(ArrayKey::Int(pos[dimension - 1] as i64), val);

            // Increment position
            for i in (0..dimension).rev() {
                if pos[i] == i32::MAX {
                    return Err(index_error(host));
                }
                pos[i] += 1;
                if pos[i] < dims[i] {
                    break;
                }
                if i > 0 {
                    pos[i] = 0;
                }
            }
        }
        trav = (*trav).next;
    }
    Ok(Value::Array(ret))
}

/// Map encode/decode
unsafe fn to_xml_map(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let node = new_bogus(parent);
    if null_done(data, node, style) {
        return Ok(node);
    }
    if let Value::Array(a) = &data.v {
        if protected(a.data_ptr()) {
            raise_value_error(host, "Recursive array cannot be encoded");
            return Ok(node);
        }
        protect(a.data_ptr(), || -> R<()> {
            for (k, v) in a.iter() {
                let item = new_child(node, c"item".as_ptr().cast());
                let key = new_child(item, c"key".as_ptr().cast());
                match k {
                    ArrayKey::Str(k) => {
                        if style == SOAP_ENCODED {
                            set_xsi_type(key, b"xsd:string");
                        }
                        xmlNodeSetContent(key, zp(&z(k.as_bytes())));
                    }
                    ArrayKey::Int(n) => {
                        if style == SOAP_ENCODED {
                            set_xsi_type(key, b"xsd:int");
                        }
                        set_content_len(key, n.to_string().as_bytes());
                    }
                }
                let v = Data::slot(v);
                let enc = get_conversion(host, z_type(&v.v))?;
                let xparam = master_to_xml(host, Some(&enc), &v, style, item)?;
                xmlNodeSetName(xparam, c"value".as_ptr().cast());
            }
            Ok(())
        })?;
    }
    if style == SOAP_ENCODED {
        set_ns_and_type(node, e);
    }
    Ok(node)
}

unsafe fn to_zval_map(host: &mut dyn Host, data: Node) -> R<Value> {
    if is_xml_null(data) || (*data).children.is_null() {
        return Ok(Value::Null);
    }
    let mut ret = PhpArray::new();
    let mut item = get_node((*data).children, b"item");
    while !item.is_null() {
        let key = get_node((*item).children, b"key");
        if key.is_null() {
            return Err(soap_error(
                host,
                b"Encoding: Can't decode apache map, missing key",
            ));
        }
        let value = get_node((*item).children, b"value");
        if value.is_null() {
            return Err(soap_error(
                host,
                b"Encoding: Can't decode apache map, missing value",
            ));
        }
        let key = master_to_zval(host, None, key)?;
        let value = master_to_zval(host, None, value)?;
        let key =
            match &key {
                Value::Str(s) => ArrayKey::from_php_str(s),
                Value::Int(n) => ArrayKey::Int(*n),
                _ => return Err(soap_error(
                    host,
                    b"Encoding: Can't decode apache map, only Strings or Longs are allowed as keys",
                )),
            };
        ret.insert(key, value);
        item = get_node((*item).next, b"item");
    }
    Ok(Value::Array(ret))
}

/// Unknown encode/decode
unsafe fn guess_xml_convert(host: &mut dyn Host, data: &Data, style: i32, parent: Node) -> R<Node> {
    let enc = get_conversion(host, z_type(&data.v))?;
    master_to_xml_int(host, Some(&enc), data, style, parent, false)
}

unsafe fn guess_zval_convert(host: &mut dyn Host, e: &EncodePtr, node: Node) -> R<Value> {
    let node = check_and_resolve_href(host, node)?;
    if is_xml_null(node) {
        return Ok(Value::Null);
    }
    let sdl = sdl();
    let mut enc = None;
    let type_attr = xsi_attr(node, b"type");
    if !type_attr.is_null() {
        enc = get_encoder_from_prefix(sdl.as_deref(), node, attr_content(type_attr))
            .filter(|x| !Rc::ptr_eq(x, e) && !is_circular(x));
    }
    let enc = match enc {
        Some(e) => e,
        None => {
            // Didn't have a type, totally guess here
            // Logic: has children = IS_OBJECT else IS_STRING
            let array = [&b"arrayType"[..], b"itemType", b"arraySize"]
                .iter()
                .any(|n| !get_soap_enc_attribute(node, n).is_null());
            let mut ty = if array { SOAP_ENC_ARRAY } else { XSD_STRING };
            let mut trav = (*node).children;
            while !array && !trav.is_null() {
                if is_element(trav) {
                    ty = SOAP_ENC_OBJECT;
                    break;
                }
                trav = (*trav).next;
            }
            get_conversion(host, ty)?
        }
    };
    let ret = master_to_zval_int(host, &enc, node)?;
    if sdl.is_some() && !type_attr.is_null() && enc.sdl_type().is_some() {
        let var = host.reflect_new_instance(b"SoapVar", Vec::new(), false)?;
        let (cptype, ns) = parse_namespace(attr_content(type_attr));
        let nsptr = search_ns(node, &ns);
        let Value::Object(h) = &var else {
            return Ok(ret);
        };
        let mut set = |name: &str, v: Value| host.prop_store(h, &PhpStr::from(name), Some(v));
        set("enc_type", Value::Int(enc.ty as i64));
        set("enc_value", ret);
        set("enc_stype", Value::str(cptype.to_bytes()));
        if !nsptr.is_null() {
            set("enc_ns", Value::str(cs((*nsptr).href)));
        }
        return Ok(var);
    }
    Ok(ret)
}

/// Time encode. `formats`: strftime's for a timestamp, date()'s for an
/// object.
unsafe fn to_xml_datetime_ex(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    formats: (&str, &str),
    style: i32,
    parent: Node,
) -> R<Node> {
    let node = new_bogus(parent);
    if null_done(data, node, style) {
        return Ok(node);
    }
    match &data.v {
        Value::Int(ts) => {
            let mut tm: libc::tm = std::mem::zeroed();
            if libc::localtime_r(ts, &mut tm).is_null() {
                let msg = format!("Encoding: Invalid timestamp {ts}");
                return Err(soap_error(host, msg.as_bytes()));
            }
            let mut s = String::new();
            let mut it = formats.0.chars();
            while let Some(c) = it.next() {
                if c != '%' {
                    s.push(c);
                    continue;
                }
                match it.next() {
                    Some('Y') => s += &(tm.tm_year as i64 + 1900).to_string(),
                    Some('m') => s += &format!("{:02}", tm.tm_mon + 1),
                    Some('d') => s += &format!("{:02}", tm.tm_mday),
                    Some('H') => s += &format!("{:02}", tm.tm_hour),
                    Some('M') => s += &format!("{:02}", tm.tm_min),
                    Some('S') => s += &format!("{:02}", tm.tm_sec),
                    _ => unreachable!("the formats above"),
                }
            }
            // Time zone support
            let off = tm.tm_gmtoff;
            let tz = format!(
                "{}{:02}:{:02}",
                if off < 0 { '-' } else { '+' },
                (off / 3600).abs(),
                (off % 3600 / 60).abs()
            );
            s += if tz == "+00:00" { "Z" } else { &tz };
            set_content_len(node, s.as_bytes());
        }
        Value::Str(s) => set_content_len(node, s.as_bytes()),
        Value::Object(h) => {
            let class = h.borrow().class;
            let class = host.class_name(class).unwrap_or_default();
            if host.reflect_is_a(&class, b"DateTimeInterface") {
                match crate::ext::date::format_date_obj(formats.1.as_bytes(), h) {
                    Some(s) => set_content_len(node, &s),
                    None => {
                        return Err(soap_error(host, b"Encoding: Invalid DateTimeInterface"));
                    }
                }
            }
        }
        _ => {}
    }
    if style == SOAP_ENCODED {
        set_ns_and_type(node, e);
    }
    Ok(node)
}

fn list_item_error(host: &mut dyn Host, e: &Encode, list_enc: Option<&EncodePtr>) -> Thrown {
    let msg = if e
        .sdl_type()
        .is_some_and(|t| t.kind.get() == TypeKind::Union)
    {
        [
            &b"Encoding: Value does not match any member type of union type '"[..],
            type_name(e),
            b"'",
        ]
        .concat()
    } else {
        [
            &b"Encoding: Failed to encode list item of type '"[..],
            list_enc.map_or(&b"unknown"[..], |e| type_name(e)),
            b"' for list type '",
            type_name(e),
            b"'",
        ]
        .concat()
    };
    soap_error(host, &msg)
}

unsafe fn to_xml_list(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let list_enc = e
        .sdl_type()
        .filter(|t| t.kind.get() == TypeKind::List)
        .and_then(|t| t.elements().first().and_then(|t| t.encode.get()));
    let ret = new_bogus(parent);
    if null_done(data, ret, style) {
        return Ok(ret);
    }
    let items: Vec<Data> = match &data.v {
        Value::Array(a) => a.values().map(Data::slot).collect(),
        v => {
            let mut s = get_serialization_string(host, v)?;
            let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
            s.truncate(end);
            let len = white_space_collapse(&mut s);
            s[..len]
                .split(|&b| b == b' ')
                .filter(|s| !s.is_empty())
                .map(|s| Data::temp(Value::str(s)))
                .collect()
        }
    };
    // Literals are unique and can't refer to other references via attributes.
    let list = without_ref_map(|| {
        let mut list: Vec<u8> = Vec::new();
        for item in &items {
            let dummy = Loose(master_to_xml(
                host,
                list_enc.as_ref(),
                item,
                SOAP_LITERAL,
                ret,
            )?);
            match child_content(dummy.0) {
                Some(s) => {
                    if !list.is_empty() {
                        list.push(b' ');
                    }
                    list.extend_from_slice(s);
                }
                None => return Err(list_item_error(host, e, list_enc.as_ref())),
            }
        }
        Ok(list)
    })?;
    set_content_len(ret, &list);
    Ok(ret)
}

unsafe fn to_zval_any(host: &mut dyn Host, node: Node) -> R<Value> {
    if let Some(sdl) = sdl() {
        if sdl.elements.borrow().is_some() && !(*node).name.is_null() {
            let name = cstr((*node).name);
            let ns = (*node).ns;
            let nscat = if is_element(node) && !ns.is_null() && !(*ns).href.is_null() {
                [cstr((*ns).href), b":", name].concat()
            } else {
                name.to_vec()
            };
            if let Some(enc) = sdl.element(&nscat).and_then(|t| t.encode.get()) {
                return master_to_zval_int(host, &enc, node);
            }
        }
    }
    Ok(Value::str(dump_node(node)))
}

unsafe fn to_xml_any(host: &mut dyn Host, data: &Data, style: i32, parent: Node) -> R<Node> {
    if let Value::Array(a) = &data.v {
        let enc = get_conversion(host, XSD_ANYXML)?;
        let mut ret: Node = std::ptr::null_mut();
        for (k, v) in a.iter() {
            ret = master_to_xml(host, Some(&enc), &Data::slot(v), style, parent)?;
            if let (ArrayKey::Str(name), false) = (k, ret.is_null()) {
                if (*ret).name != text_noenc() {
                    set_name(ret, name.as_bytes());
                }
            }
        }
        if ret.is_null() {
            // (php goes on with no node)
            ret = raw_text(parent, b"");
        }
        return Ok(ret);
    }
    let s = get_serialization_string(host, &data.v)?;
    Ok(raw_text(parent, &s))
}

fn text_noenc() -> *const xmlChar {
    std::ptr::addr_of!(xmlStringTextNoenc).cast()
}

/// A text node written without escaping: XML as given.
unsafe fn raw_text(parent: Node, s: &[u8]) -> Node {
    let ret = xmlNewTextLen(mem_ptr(s).cast(), s.len() as i32);
    (*ret).name = text_noenc();
    (*ret).parent = parent;
    (*ret).doc = (*parent).doc;
    (*ret).prev = (*parent).last;
    (*ret).next = std::ptr::null_mut();
    if (*parent).last.is_null() {
        (*parent).children = ret;
    } else {
        (*(*parent).last).next = ret;
    }
    (*parent).last = ret;
    ret
}

fn is_array_type(t: &SdlType) -> bool {
    t.encode
        .get()
        .is_some_and(|e| e.ty == IS_ARRAY || e.ty == SOAP_ENC_ARRAY)
}

unsafe fn sdl_guess_convert_zval(host: &mut dyn Host, e: &EncodePtr, node: Node) -> R<Value> {
    let Some(t) = e.sdl_type() else {
        return guess_zval_convert(host, e, node);
    };
    match t.kind.get() {
        TypeKind::Simple => match t.encode.get().filter(|b| !Rc::ptr_eq(b, e)) {
            Some(b) => master_to_zval_int(host, &b, node),
            None => guess_zval_convert(host, e, node),
        },
        TypeKind::List | TypeKind::Union => to_zval_string(host, e, node, Space::Collapse),
        TypeKind::Complex | TypeKind::Restriction | TypeKind::Extension => {
            if is_array_type(&t) {
                to_zval_array(host, e, node)
            } else {
                to_zval_object(host, e, node, None)
            }
        }
    }
}

unsafe fn sdl_guess_convert_xml(
    host: &mut dyn Host,
    e: &EncodePtr,
    data: &Data,
    style: i32,
    parent: Node,
) -> R<Node> {
    let ret = match e.sdl_type() {
        None => guess_xml_convert(host, data, style, parent)?,
        Some(t) => match t.kind.get() {
            TypeKind::Simple => match t.encode.get().filter(|b| !Rc::ptr_eq(b, e)) {
                Some(b) => master_to_xml(host, Some(&b), data, style, parent)?,
                None => guess_xml_convert(host, data, style, parent)?,
            },
            TypeKind::List | TypeKind::Union => to_xml_list(host, e, data, style, parent)?,
            TypeKind::Complex | TypeKind::Restriction | TypeKind::Extension => {
                return if is_array_type(&t) {
                    to_xml_array(host, e, data, style, parent)
                } else {
                    to_xml_object(host, e, data, style, parent)
                };
            }
        },
    };
    if style == SOAP_ENCODED {
        set_ns_and_type(ret, e);
    }
    Ok(ret)
}

pub(crate) unsafe fn check_and_resolve_href(host: &mut dyn Host, data: Node) -> R<Node> {
    if data.is_null() || props(data).is_null() {
        return Ok(data);
    }
    let unresolved = |host: &mut dyn Host, s: &[u8]| {
        let msg = [b"Encoding: Unresolved reference '", s, b"'"].concat();
        soap_error(host, &msg)
    };
    let root = |n: Node| -> Node {
        if (*n).doc.is_null() {
            std::ptr::null_mut()
        } else {
            (*(*n).doc).children
        }
    };
    let href = get_attribute((*data).properties, b"href");
    if !href.is_null() {
        let s = attr_content(href);
        // Internal href try and find node
        if s.first() == Some(&b'#') {
            let ret =
                get_node_with_attribute_recursive_ex(root(data), None, None, b"id", &s[1..], None);
            if ret.is_null() {
                return Err(unresolved(host, s));
            }
            return Ok(ret);
        }
        // TODO: External href....?
        let msg = [b"Encoding: External reference '", s, b"'"].concat();
        return Err(soap_error(host, &msg));
    }
    // SOAP 1.2 enc:id enc:ref
    let enc12 = Some(SOAP_1_2_ENC_NAMESPACE.as_bytes());
    let href = get_attribute_ex((*data).properties, b"ref", enc12);
    if !href.is_null() {
        let s = attr_content(href);
        let id = s.strip_prefix(b"#").unwrap_or(s);
        let ret = get_node_with_attribute_recursive_ex(root(data), None, None, b"id", id, enc12);
        if ret.is_null() {
            return Err(unresolved(host, s));
        } else if ret == data {
            let msg = [
                b"Encoding: Violation of id and ref information items '",
                s,
                b"'",
            ]
            .concat();
            return Err(soap_error(host, &msg));
        }
        return Ok(ret);
    }
    Ok(data)
}

pub(crate) unsafe fn set_ns_and_type(node: Node, e: &Encode) {
    set_ns_and_type_ex(node, e.ns(), e.type_str().unwrap_or(b""));
}

unsafe fn set_ns_and_type_ex(node: Node, ns: Option<&[u8]>, ty: &[u8]) {
    let mut nstype = Vec::new();
    get_type_str(node, ns, c_cut(ty), &mut nstype);
    set_xsi_type(node, &nstype);
}

unsafe fn search_ns_prefix_by_href(doc: *mut XmlDoc, mut node: Node, href: &[u8]) -> *mut XmlNs {
    let orig = node;
    let usable = |cur: *mut XmlNs, node: Node| {
        !(*cur).prefix.is_null()
            && !(*cur).href.is_null()
            && cstr((*cur).href) == href
            && xmlSearchNs(doc, node, (*cur).prefix) == cur
    };
    while !node.is_null() {
        if matches!(
            (*node).type_,
            XML_ENTITY_REF_NODE | XML_ENTITY_NODE | XML_ENTITY_DECL
        ) {
            return std::ptr::null_mut();
        }
        if is_element(node) {
            let mut cur = (*node).nsDef;
            while !cur.is_null() {
                if usable(cur, node) {
                    return cur;
                }
                cur = (*cur).next;
            }
            if orig != node {
                let cur = (*node).ns;
                if !cur.is_null() && usable(cur, node) {
                    return cur;
                }
            }
        }
        node = (*node).parent;
    }
    std::ptr::null_mut()
}

pub(crate) unsafe fn encode_add_ns(node: Node, ns: Option<&[u8]>) -> *mut XmlNs {
    let Some(ns) = ns else {
        return std::ptr::null_mut();
    };
    let doc = (*node).doc;
    let c = z(ns);
    let mut xmlns = xmlSearchNsByHref(doc, node, zp(&c));
    if !xmlns.is_null() && (*xmlns).prefix.is_null() {
        xmlns = search_ns_prefix_by_href(doc, node, ns);
    }
    if !xmlns.is_null() {
        return xmlns;
    }
    let root = (*doc).children;
    if let Some(prefix) = default_prefix(ns) {
        return xmlNewNs(root, zp(&c), prefix.as_ptr().cast());
    }
    let prefix = loop {
        let num = with(|g| {
            g.cur_uniq_ns.set(g.cur_uniq_ns.get() + 1);
            g.cur_uniq_ns.get()
        });
        let prefix = z(format!("ns{num}").as_bytes());
        if xmlSearchNs(doc, node, zp(&prefix)).is_null() {
            break prefix;
        }
    };
    // Starting with libxml 2.13, we don't have to do this workaround
    // anymore, otherwise we get double-encoded entities. See libxml2 commit
    // f506ec66547ef9bac97a2bf306d368ecea8c0c9e.
    if rhp_soap_libxml_version() < 21300 {
        let enc_ns = xmlEncodeSpecialChars(doc, zp(&c));
        let xmlns = xmlNewNs(root, enc_ns, zp(&prefix));
        rhp_xml_free(enc_ns.cast());
        xmlns
    } else {
        xmlNewNs(root, zp(&c), zp(&prefix))
    }
}

pub(crate) unsafe fn set_ns_prop(node: Node, ns: &[u8], name: &std::ffi::CStr, val: &[u8]) {
    let ns = encode_add_ns(node, Some(ns));
    xmlSetNsProp(node, ns, zp(name), zp(&z(val)));
}

pub(crate) unsafe fn set_xsi_nil(node: Node) {
    set_ns_prop(node, XSI_NAMESPACE.as_bytes(), c"nil", b"true");
}

unsafe fn set_xsi_type(node: Node, ty: &[u8]) {
    set_ns_prop(node, XSI_NAMESPACE.as_bytes(), c"type", ty);
}

thread_local! {
    /// `SOAP_GLOBAL(ref_map)`; none outside of a message.
    pub(crate) static REF_MAP: RefCell<Option<RefMap>> = const { RefCell::new(None) };
    /// The arrays and objects being encoded (GC_PROTECT_RECURSION).
    pub(crate) static PROTECTED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn encode_reset_ns() {
    encode_finish();
    REF_MAP.with(|m| *m.borrow_mut() = Some(RefMap::default()));
}

pub(crate) fn encode_finish() {
    with(|g| {
        g.cur_uniq_ns.set(0);
        g.cur_uniq_ref.set(0);
        g.decode_depth.set(0);
    });
    let old = REF_MAP.with(|m| m.borrow_mut().take());
    drop(old);
}

pub(crate) fn get_conversion(host: &mut dyn Host, ty: i32) -> R<EncodePtr> {
    DEFAULTS
        .with(|d| d.by_type.get(&ty).map(|&i| d.all[i].clone()))
        .ok_or_else(|| soap_error(host, b"Encoding: Cannot find encoding"))
}

unsafe fn get_array_type(
    host: &mut dyn Host,
    node: Node,
    array: &Value,
    out: &mut Vec<u8>,
) -> R<Option<EncodePtr>> {
    let Value::Array(ht) = array else {
        out.extend_from_slice(b"xsd:anyType");
        return get_conversion(host, XSD_ANYTYPE).map(Some);
    };
    type Seen = (i32, Option<PhpStr>, Option<PhpStr>);
    let mut prev: Option<Seen> = None;
    let mut different = false;
    for v in ht.values() {
        let v = crate::deref(v);
        let cur: Seen = if let Some(var) = soap_var(host, &v) {
            let Value::Int(ty) = raw_prop_deref(&var, "enc_type") else {
                return Err(soap_error(
                    host,
                    b"Encoding: SoapVar has no 'enc_type' property",
                ));
            };
            let mut ty = ty as i32;
            if ty == UNKNOWN_TYPE {
                // Mimic guess_xml_convert() where we use the type of the data.
                ty = z_type(&raw_prop_deref(&var, "enc_value"));
            }
            (ty, prop_str(&var, "enc_stype"), prop_str(&var, "enc_ns"))
        } else if matches!(&v, Value::Array(a) if !is_list(a)) {
            (APACHE_MAP, None, None)
        } else {
            (z_type(&v), None, None)
        };
        if let Some(prev) = &prev {
            // A string that appears where there was none before does not count.
            let differs = |cur: &Option<PhpStr>, prev: &Option<PhpStr>| match (cur, prev) {
                (Some(a), Some(b)) => c_cut(a.as_bytes()) != c_cut(b.as_bytes()),
                (None, Some(_)) => true,
                _ => false,
            };
            if cur.0 != prev.0 || differs(&cur.1, &prev.1) || differs(&cur.2, &prev.2) {
                different = true;
                break;
            }
        }
        prev = Some(cur);
    }
    let (false, Some((ty, stype, ns))) = (different, prev) else {
        out.extend_from_slice(b"xsd:anyType");
        return get_conversion(host, XSD_ANYTYPE).map(Some);
    };
    let Some(stype) = stype else {
        let enc = get_conversion(host, ty)?;
        get_type_str(node, enc.ns(), enc.type_str().unwrap_or(b""), out);
        return Ok(Some(enc));
    };
    let mut array_type = Vec::new();
    if let Some(ns) = ns {
        let ns = c_cut(ns.as_bytes());
        let xmlns = encode_add_ns(node, Some(ns));
        if !xmlns.is_null() {
            out.extend_from_slice(cstr((*xmlns).prefix));
        }
        out.push(b':');
        array_type.extend_from_slice(ns);
        array_type.push(b':');
    }
    out.extend_from_slice(c_cut(stype.as_bytes()));
    array_type.extend_from_slice(c_cut(stype.as_bytes()));
    Ok(get_encoder_ex(sdl().as_deref(), &array_type))
}

unsafe fn get_type_str(node: Node, ns: Option<&[u8]>, ty: &[u8], out: &mut Vec<u8>) {
    if let Some(mut ns) = ns {
        let (v11, v12) = (enc_ns(SOAP_1_1), enc_ns(SOAP_1_2));
        if soap_version() == SOAP_1_2 && ns == v11 {
            ns = v12;
        } else if soap_version() == SOAP_1_1 && ns == v12 {
            ns = v11;
        }
        let xmlns = encode_add_ns(node, Some(ns));
        if !xmlns.is_null() {
            out.extend_from_slice(cstr((*xmlns).prefix));
        }
        out.push(b':');
    }
    out.extend_from_slice(ty);
}

/// `s` as C reads it.
pub(crate) fn c_cut(s: &[u8]) -> &[u8] {
    &s[..s.iter().position(|&b| b == 0).unwrap_or(s.len())]
}
