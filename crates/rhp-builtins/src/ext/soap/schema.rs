//! ext/soap/php_schema.c: the XML Schema part of a WSDL document.
//!
//! The grammar each function reads is the one of
//! <https://www.w3.org/TR/xmlschema-1/>; php's source quotes it.

use std::cell::Cell;
use std::ffi::CString;
use std::rc::Rc;

use super::encoding::{is_element, R};
use super::sdl::{get_encoder, sdl_restore_uri_credentials, sdl_set_uri_credentials, SdlCtx};
use super::sys::xmlBuildURI;
use super::types::*;
use super::xml::*;
use super::*;
use crate::ext::libxml::sys::*;
use crate::{Host, Thrown};

const XSD: [&[u8]; 3] = [
    XSD_NAMESPACE.as_bytes(),
    XSD_DRAFT_2000_NAMESPACE.as_bytes(),
    XSD_1999_NAMESPACE.as_bytes(),
];

unsafe fn is_xsd(node: Node, name: &str) -> bool {
    node_is_equal_ex_one_of(node, name.as_bytes(), &XSD)
}

fn error(host: &mut dyn Host, parts: &[&[u8]]) -> Thrown {
    let mut msg = b"Parsing Schema: ".to_vec();
    for p in parts {
        msg.extend_from_slice(p);
    }
    soap_error(host, &msg)
}

unsafe fn unexpected(host: &mut dyn Host, node: Node, place: &str) -> Thrown {
    let name = shown_name(node);
    error(host, &[b"unexpected <", &name, b"> in ", place.as_bytes()])
}

/// The end of a list of children: anything left is an error.
unsafe fn at_end(host: &mut dyn Host, trav: Node, place: &str) -> R<()> {
    if trav.is_null() {
        Ok(())
    } else {
        Err(unexpected(host, trav, place))
    }
}

/// The first child after an annotation.
unsafe fn first_child(node: Node) -> Node {
    let trav = (*node).children;
    if !trav.is_null() && is_xsd(trav, "annotation") {
        return (*trav).next;
    }
    trav
}

fn schema_parse_int(host: &mut dyn Host, value: &[u8], name: &[u8], negative: bool) -> R<i32> {
    // is_numeric_string_ex() of an integer, else strtol()
    let s: &[u8] = {
        let start = value
            .iter()
            .position(|b| !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c));
        &value[start.unwrap_or(value.len())..]
    };
    let (neg, digits) = match s {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        s => (false, s),
    };
    let mut n: Option<i64> = Some(0);
    for d in digits.iter().take_while(|b| b.is_ascii_digit()) {
        n = n
            .and_then(|n| n.checked_mul(10))
            .and_then(|n| n.checked_add((d - b'0') as i64));
    }
    n.map(|n| if neg { -n } else { n })
        .and_then(|n| i32::try_from(n).ok())
        .filter(|n| negative || *n >= 0)
        .ok_or_else(|| error(host, &[name, b" value is out of range"]))
}

fn guess_encoder(cur_type: &SdlTypePtr, ns: Option<Str>, name: Option<Str>) -> EncodePtr {
    let mut e = Encode::new(0, name, ns, ToZval::SdlGuess, ToXml::SdlGuess);
    if let Some(ns) = e.ns() {
        let t = e.type_str().unwrap_or(b"");
        e.clark_notation = Some(rcs(&[b"{", ns, b"}", t].concat()));
    }
    e.set_sdl_type(Some(cur_type));
    Rc::new(e)
}

fn create_encoder(sdl: &Sdl, cur_type: &SdlTypePtr, ns: &[u8], name: &[u8]) -> EncodePtr {
    let nscat = [ns, b":", name].concat();
    if let Some(enc) = sdl.encoder(&nscat) {
        // Made when something referred to the type: the same names.
        if enc.to_xml == ToXml::SdlGuess {
            enc.set_sdl_type(Some(cur_type));
            return enc;
        }
    }
    let enc = guess_encoder(cur_type, Some(rcs(ns)), Some(rcs(name)));
    sdl.update_encoder(&nscat, enc.clone());
    enc
}

fn get_create_encoder(sdl: &Sdl, cur_type: &SdlTypePtr, ns: &[u8], name: &[u8]) -> EncodePtr {
    get_encoder(Some(sdl), Some(ns), name)
        .unwrap_or_else(|| create_encoder(sdl, cur_type, ns, name))
}

/// The encoder of the type a QName attribute of `node` names.
unsafe fn qname_encoder(
    sdl: &Sdl,
    cur_type: &SdlTypePtr,
    node: Node,
    qname: &[u8],
) -> Option<EncodePtr> {
    let (name, ns) = parse_namespace(qname);
    let nsptr = search_ns(node, &ns);
    if nsptr.is_null() {
        return None;
    }
    let href = cs((*nsptr).href);
    Some(get_create_encoder(sdl, cur_type, &href, name.to_bytes()))
}

unsafe fn schema_load_file(
    host: &mut dyn Host,
    cx: &SdlCtx,
    ns: Option<Vec<u8>>,
    location: Option<Vec<u8>>,
    tns: &[u8],
    import: bool,
) -> R<()> {
    let Some(location) = location else {
        return Ok(());
    };
    if cx.docs.borrow().iter().any(|(k, _)| *k == location) {
        return Ok(());
    }
    let uri: CString = z(&location);
    sdl_set_uri_credentials(host, cx, &location)?;
    let doc = soap_xml_parse_file(host, &uri);
    sdl_restore_uri_credentials(host, cx)?;

    let schema = doc?.map(|doc| {
        let s = get_node((*doc.0).children, b"schema");
        (doc, s)
    });
    let Some((doc, schema)) = schema.filter(|(_, s)| !s.is_null()) else {
        return Err(error(
            host,
            &[b"can't import schema from '", &location, b"'"],
        ));
    };
    let new_tns = get_attribute((*schema).properties, b"targetNamespace");
    let new_ns = (!new_tns.is_null()).then(|| attr_content(new_tns).to_vec());
    if import {
        match (&ns, &new_ns) {
            (Some(ns), None) => {
                return Err(error(
                    host,
                    &[
                        b"can't import schema from '",
                        &location,
                        b"', missing 'targetNamespace', expected '",
                        ns,
                        b"'",
                    ],
                ));
            }
            (Some(ns), Some(new)) if ns != new => {
                return Err(error(
                    host,
                    &[
                        b"can't import schema from '",
                        &location,
                        b"', unexpected 'targetNamespace'='",
                        new,
                        b"', expected '",
                        ns,
                        b"'",
                    ],
                ));
            }
            (None, Some(new)) => {
                return Err(error(
                    host,
                    &[
                        b"can't import schema from '",
                        &location,
                        b"', unexpected 'targetNamespace'='",
                        new,
                        b"', expected no 'targetNamespace'",
                    ],
                ));
            }
            _ => {}
        }
    } else {
        match &new_ns {
            None => {
                xmlSetProp(schema, c"targetNamespace".as_ptr().cast(), zp(&z(tns)));
            }
            Some(new) if new != tns => {
                return Err(error(
                    host,
                    &[
                        b"can't include schema from '",
                        &location,
                        b"', different 'targetNamespace'",
                    ],
                ));
            }
            _ => {}
        }
    }
    cx.docs.borrow_mut().push((location, doc));
    rhp_values::stack::deep(|| load_schema(host, cx, schema))
}

pub(crate) unsafe fn schema_location_construct_uri(attribute: Attr) -> Option<Vec<u8>> {
    let base = xmlNodeGetBase((*attribute).doc, (*attribute).parent);
    let location = z(attr_content(attribute));
    let uri = if base.is_null() {
        xmlBuildURI(zp(&location), (*(*attribute).doc).URL)
    } else {
        let uri = xmlBuildURI(zp(&location), base);
        rhp_xml_free(base.cast());
        uri
    };
    if uri.is_null() {
        return None;
    }
    let r = cs(uri);
    rhp_xml_free(uri.cast());
    Some(r)
}

pub(crate) unsafe fn load_schema(host: &mut dyn Host, cx: &SdlCtx, schema: Node) -> R<()> {
    let tns = get_attribute((*schema).properties, b"targetNamespace");
    let tns = if tns.is_null() {
        let empty = c"".as_ptr().cast();
        xmlSetProp(schema, c"targetNamespace".as_ptr().cast(), empty);
        xmlNewNs(schema, empty, std::ptr::null());
        Vec::new()
    } else {
        attr_content(tns).to_vec()
    };

    let mut trav = (*schema).children;
    while !trav.is_null() {
        let include = is_xsd(trav, "include");
        if include || is_xsd(trav, "redefine") {
            let location = get_attribute((*trav).properties, b"schemaLocation");
            if location.is_null() {
                let what: &[u8] = if include { b"include" } else { b"redefine" };
                return Err(error(host, &[what, b" has no 'schemaLocation' attribute"]));
            }
            // TODO: <redefine> support
            let uri = schema_location_construct_uri(location);
            schema_load_file(host, cx, None, uri, &tns, false)?;
        } else if is_xsd(trav, "import") {
            let ns = get_attribute((*trav).properties, b"namespace");
            let ns = (!ns.is_null()).then(|| attr_content(ns).to_vec());
            let location = get_attribute((*trav).properties, b"schemaLocation");
            if ns.as_ref() == Some(&tns) {
                if location.is_null() {
                    return Err(error(host, &[b"can't import schema. Namespace must not match the enclosing schema 'targetNamespace'"]));
                }
                let l = attr_content(location);
                return Err(error(
                    host,
                    &[
                        b"can't import schema from '",
                        l,
                        b"', namespace must not match the enclosing schema 'targetNamespace'",
                    ],
                ));
            }
            let uri = if location.is_null() {
                None
            } else {
                schema_location_construct_uri(location)
            };
            schema_load_file(host, cx, ns, uri, &tns, true)?;
        } else if !is_xsd(trav, "annotation") {
            break;
        }
        trav = (*trav).next;
    }

    let s = Schema { cx, tns: &tns };
    while !trav.is_null() {
        if is_xsd(trav, "simpleType") {
            s.simple_type(host, trav, None)?;
        } else if is_xsd(trav, "complexType") {
            s.complex_type(host, trav, None)?;
        } else if is_xsd(trav, "group") {
            s.group(host, trav, None, None)?;
        } else if is_xsd(trav, "attributeGroup") {
            s.attribute_group(host, trav, None)?;
        } else if is_xsd(trav, "element") {
            s.element(host, trav, None, None)?;
        } else if is_xsd(trav, "attribute") {
            s.attribute(host, trav, None)?;
        } else if !is_xsd(trav, "notation") && !is_xsd(trav, "annotation") {
            return Err(unexpected(host, trav, "schema"));
        }
        trav = (*trav).next;
    }
    Ok(())
}

/// What every reader below takes of its schema.
struct Schema<'a> {
    cx: &'a SdlCtx,
    /// The enclosing schema's targetNamespace.
    tns: &'a [u8],
}

fn new_type(name: Option<Str>, namens: Option<Str>) -> SdlTypePtr {
    let t = SdlType::default();
    t.name.set(name);
    t.namens.set(namens);
    Rc::new(t)
}

fn push_element(t: &SdlType, e: SdlTypePtr) {
    t.elements
        .borrow_mut()
        .get_or_insert_with(Table::default)
        .push(e);
}

/// The attributes of `node` named `name`, as bytes.
unsafe fn text_attr(node: Node, name: &str) -> Option<Vec<u8>> {
    let a = get_attribute((*node).properties, name.as_bytes());
    (!a.is_null()).then(|| attr_content(a).to_vec())
}

impl Schema<'_> {
    fn sdl(&self) -> &Sdl {
        &self.cx.sdl
    }

    /// The targetNamespace that holds at `node`.
    unsafe fn ns_of(&self, node: Node) -> Vec<u8> {
        text_attr(node, "targetNamespace").unwrap_or_else(|| self.tns.to_vec())
    }

    /// `anonymous<number of types>`
    fn anonymous(&self) -> SdlTypePtr {
        let n = self.sdl().types.borrow().len();
        new_type(
            Some(rcs(format!("anonymous{n}").as_bytes())),
            Some(rcs(self.tns)),
        )
    }

    /// The `ns:name` a `ref` attribute stands for, its namespace if the
    /// prefix has one, and the name.
    unsafe fn resolve_ref(&self, node: Node, r: &[u8]) -> (Vec<u8>, Option<Str>, Str) {
        let (name, prefix) = parse_namespace(r);
        let nsptr = search_ns(node, &prefix);
        let (ns, found) = if nsptr.is_null() {
            (self.ns_of(node), None)
        } else {
            let href = cs((*nsptr).href);
            let found = rcs(&href);
            (href, Some(found))
        };
        let key = [&ns[..], b":", name.to_bytes()].concat();
        (key, found, Rc::from(name))
    }

    /// A type with a name, or an anonymous one inside <element> or
    /// <restriction>.
    unsafe fn declare_type(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: Option<&SdlTypePtr>,
        kind: TypeKind,
        what: &str,
    ) -> R<SdlTypePtr> {
        let sdl = self.sdl();
        let ns = self.ns_of(node);
        let name = text_attr(node, "name");
        let t = match (cur_type, &name) {
            (_, Some(name)) => new_type(Some(rcs(name)), Some(rcs(&ns))),
            (Some(cur), None) => new_type(cur.name.get(), cur.namens.get()),
            (None, None) => {
                return Err(error(host, &[what.as_bytes(), b" has no 'name' attribute"]));
            }
        };
        t.kind.set(kind);
        sdl.types.borrow_mut().push(t.clone());
        match (cur_type, name) {
            (Some(cur), _) => {
                let enc = guess_encoder(&t, t.namens.get(), t.name.get());
                cur.encode.set(Some(enc.clone()));
                sdl.push_encoder(enc);
            }
            (None, name) => {
                create_encoder(sdl, &t, &ns, &name.unwrap_or_default());
            }
        }
        Ok(t)
    }

    unsafe fn simple_type(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: Option<&SdlTypePtr>,
    ) -> R<()> {
        let cur = self.declare_type(host, node, cur_type, TypeKind::Simple, "simpleType")?;
        let trav = first_child(node);
        if trav.is_null() {
            return Err(error(
                host,
                &[b"expected <restriction>, <list> or <union> in simpleType"],
            ));
        }
        if is_xsd(trav, "restriction") {
            self.restriction_simple_content(host, trav, &cur, true)?;
        } else if is_xsd(trav, "list") {
            cur.kind.set(TypeKind::List);
            self.list(host, trav, &cur)?;
        } else if is_xsd(trav, "union") {
            cur.kind.set(TypeKind::Union);
            self.union(host, trav, &cur)?;
        } else {
            return Err(unexpected(host, trav, "simpleType"));
        }
        at_end(host, (*trav).next, "simpleType")
    }

    /// The type a QName names, as an element of a list or union.
    unsafe fn member_type(&self, node: Node, qname: &[u8], cur_type: &SdlType) {
        let (name, ns) = parse_namespace(qname);
        let nsptr = search_ns(node, &ns);
        if nsptr.is_null() {
            return;
        }
        let href = cs((*nsptr).href);
        let t = new_type(Some(rcs(name.to_bytes())), Some(rcs(&href)));
        t.encode.set(Some(get_create_encoder(
            self.sdl(),
            &t,
            &href,
            name.to_bytes(),
        )));
        push_element(cur_type, t);
    }

    unsafe fn inner_simple_type(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: &SdlType,
    ) -> R<()> {
        let t = self.anonymous();
        push_element(cur_type, t.clone());
        rhp_values::stack::deep(|| self.simple_type(host, node, Some(&t)))
    }

    unsafe fn list(&self, host: &mut dyn Host, node: Node, cur_type: &SdlTypePtr) -> R<()> {
        let item_type = text_attr(node, "itemType");
        if let Some(t) = &item_type {
            self.member_type(node, t, cur_type);
        }
        let mut trav = first_child(node);
        if !trav.is_null() && is_xsd(trav, "simpleType") {
            if item_type.is_some() {
                return Err(error(
                    host,
                    &[b"element has both 'itemType' attribute and subtype"],
                ));
            }
            self.inner_simple_type(host, trav, cur_type)?;
            trav = (*trav).next;
        }
        at_end(host, trav, "list")
    }

    unsafe fn union(&self, host: &mut dyn Host, node: Node, cur_type: &SdlTypePtr) -> R<()> {
        if let Some(types) = text_attr(node, "memberTypes") {
            for t in types.split(|b| matches!(b, b' ' | 0x9 | 0xa | 0xd)) {
                if !t.is_empty() {
                    self.member_type(node, t, cur_type);
                }
            }
        }
        let mut trav = first_child(node);
        while !trav.is_null() {
            if !is_xsd(trav, "simpleType") {
                return Err(unexpected(host, trav, "union"));
            }
            self.inner_simple_type(host, trav, cur_type)?;
            trav = (*trav).next;
        }
        Ok(())
    }

    unsafe fn simple_content(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: &SdlTypePtr,
    ) -> R<()> {
        let trav = first_child(node);
        if trav.is_null() {
            return Err(error(
                host,
                &[b"expected <restriction> or <extension> in simpleContent"],
            ));
        }
        if is_xsd(trav, "restriction") {
            cur_type.kind.set(TypeKind::Restriction);
            self.restriction_simple_content(host, trav, cur_type, false)?;
        } else if is_xsd(trav, "extension") {
            cur_type.kind.set(TypeKind::Extension);
            self.base(host, trav, cur_type, Some("extension"))?;
            self.attributes(host, first_child(trav), cur_type, "extension")?;
        } else {
            return Err(unexpected(host, trav, "simpleContent"));
        }
        at_end(host, (*trav).next, "simpleContent")
    }

    /// The `base` attribute; `need`: what cannot be without one.
    unsafe fn base(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: &SdlTypePtr,
        need: Option<&str>,
    ) -> R<()> {
        match (text_attr(node, "base"), need) {
            (Some(base), _) => {
                if let Some(e) = qname_encoder(self.sdl(), cur_type, node, &base) {
                    cur_type.encode.set(Some(e));
                }
                Ok(())
            }
            (None, None) => Ok(()),
            (None, Some(what)) => Err(error(host, &[what.as_bytes(), b" has no 'base' attribute"])),
        }
    }

    unsafe fn restriction_simple_content(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: &SdlTypePtr,
        simple_type: bool,
    ) -> R<()> {
        self.base(
            host,
            node,
            cur_type,
            (!simple_type).then_some("restriction"),
        )?;
        cur_type
            .restrictions
            .borrow_mut()
            .get_or_insert_with(Box::default);

        let mut trav = first_child(node);
        if !trav.is_null() && is_xsd(trav, "simpleType") {
            rhp_values::stack::deep(|| self.simple_type(host, trav, Some(cur_type)))?;
            trav = (*trav).next;
        }
        while !trav.is_null() {
            let int = [
                "minExclusive",
                "minInclusive",
                "maxExclusive",
                "maxInclusive",
                "totalDigits",
                "fractionDigits",
                "length",
                "minLength",
                "maxLength",
            ]
            .into_iter()
            .position(|n| is_xsd(trav, n));
            let text = ["whiteSpace", "pattern", "enumeration"]
                .into_iter()
                .position(|n| is_xsd(trav, n));
            if let Some(i) = int {
                let v = Some(restriction_var_int(host, trav)?);
                let mut r = cur_type.restrictions.borrow_mut();
                let r = r.as_mut().expect("made above");
                let slot = match i {
                    0 => &mut r.min_exclusive,
                    1 => &mut r.min_inclusive,
                    2 => &mut r.max_exclusive,
                    3 => &mut r.max_inclusive,
                    4 => &mut r.total_digits,
                    5 => &mut r.fraction_digits,
                    6 => &mut r.length,
                    7 => &mut r.min_length,
                    _ => &mut r.max_length,
                };
                *slot = v;
            } else if let Some(i) = text {
                let v = restriction_var_char(host, trav)?;
                let mut r = cur_type.restrictions.borrow_mut();
                let r = r.as_mut().expect("made above");
                match i {
                    0 => r.white_space = Some(v),
                    1 => r.pattern = Some(v),
                    _ => {
                        let key = v.value.to_bytes().to_vec();
                        r.enumeration
                            .get_or_insert_with(Table::default)
                            .add(&key, v);
                    }
                }
            } else {
                break;
            }
            trav = (*trav).next;
        }
        if simple_type {
            at_end(host, trav, "restriction")
        } else {
            self.attributes(host, trav, cur_type, "restriction")
        }
    }

    /// (attribute | attributeGroup)*, anyAttribute?
    unsafe fn attributes(
        &self,
        host: &mut dyn Host,
        mut trav: Node,
        cur_type: &SdlTypePtr,
        place: &str,
    ) -> R<()> {
        while !trav.is_null() {
            if is_xsd(trav, "attribute") {
                self.attribute(host, trav, Some(cur_type))?;
            } else if is_xsd(trav, "attributeGroup") {
                self.attribute_group(host, trav, Some(cur_type))?;
            } else if is_xsd(trav, "anyAttribute") {
                // TODO: <anyAttribute> support
                return at_end(host, (*trav).next, place);
            } else {
                return Err(unexpected(host, trav, place));
            }
            trav = (*trav).next;
        }
        Ok(())
    }

    /// (group | all | choice | sequence)?, and the attributes
    unsafe fn structure(
        &self,
        host: &mut dyn Host,
        mut trav: Node,
        cur_type: &SdlTypePtr,
        place: &str,
    ) -> R<()> {
        if !trav.is_null() && self.particle(host, trav, Some(cur_type), None, true)? {
            trav = (*trav).next;
        }
        self.attributes(host, trav, cur_type, place)
    }

    /// Reads `node` when it is a group, choice, sequence or (with `all`) an
    /// all.
    unsafe fn particle(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: Option<&SdlTypePtr>,
        model: Option<&Rc<ContentModel>>,
        all: bool,
    ) -> R<bool> {
        rhp_values::stack::deep(|| {
            if is_xsd(node, "group") {
                self.group(host, node, cur_type, model)?;
            } else if all && is_xsd(node, "all") {
                self.content(host, node, cur_type, model, ContentKind::All)?;
            } else if is_xsd(node, "choice") {
                self.content(host, node, cur_type, model, ContentKind::Choice)?;
            } else if is_xsd(node, "sequence") {
                self.content(host, node, cur_type, model, ContentKind::Sequence)?;
            } else {
                return Ok(false);
            }
            Ok(true)
        })
    }

    /// schema_all, schema_choice and schema_sequence
    unsafe fn content(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: Option<&SdlTypePtr>,
        model: Option<&Rc<ContentModel>>,
        kind: ContentKind,
    ) -> R<()> {
        let new = Rc::new(ContentModel::new(kind));
        put_model(cur_type, model, &new);
        min_max(host, node, &new)?;
        let mut trav = first_child(node);
        while !trav.is_null() {
            if is_xsd(trav, "element") {
                self.element(host, trav, cur_type, Some(&new))?;
            } else if kind == ContentKind::All {
                return Err(unexpected(host, trav, "all"));
            } else if is_xsd(trav, "any") {
                let any = Rc::new(ContentModel::new(ContentKind::Any));
                min_max(host, trav, &any)?;
                new.content.borrow_mut().push(any);
            } else if !self.particle(host, trav, cur_type, Some(&new), false)? {
                let place = if kind == ContentKind::Choice {
                    "choice"
                } else {
                    "sequence"
                };
                return Err(unexpected(host, trav, place));
            }
            trav = (*trav).next;
        }
        Ok(())
    }

    unsafe fn group(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: Option<&SdlTypePtr>,
        model: Option<&Rc<ContentModel>>,
    ) -> R<()> {
        let ns = self.ns_of(node);
        let name = text_attr(node, "name");
        let ref_ = if name.is_none() {
            text_attr(node, "ref")
        } else {
            None
        };
        let (key, new) = match (&name, &ref_) {
            (_, Some(r)) => {
                let (key, _, _) = self.resolve_ref(node, r);
                let m = ContentModel::new(ContentKind::GroupRef);
                m.group_ref.set(Some(rcs(&key)));
                (key, m)
            }
            (Some(name), None) => {
                let key = [&ns[..], b":", name].concat();
                // will be redefined
                (key, ContentModel::new(ContentKind::Sequence))
            }
            (None, None) => {
                return Err(error(host, &[b"group has no 'name' nor 'ref' attributes"]));
            }
        };
        let new = Rc::new(new);

        let own;
        let cur_type = match cur_type {
            Some(t) => t,
            None => {
                own = Rc::new(SdlType::default());
                let added = self
                    .sdl()
                    .groups
                    .borrow_mut()
                    .get_or_insert_with(Table::default)
                    .add(&key, own.clone());
                if !added {
                    return Err(error(host, &[b"group '", &key, b"' already defined"]));
                }
                &own
            }
        };
        put_model(Some(cur_type), model, &new);
        min_max(host, node, &new)?;

        let mut trav = first_child(node);
        if !trav.is_null() {
            let kind = if is_xsd(trav, "choice") {
                ContentKind::Choice
            } else if is_xsd(trav, "sequence") {
                ContentKind::Sequence
            } else if is_xsd(trav, "all") {
                ContentKind::All
            } else {
                return Err(unexpected(host, trav, "group"));
            };
            if ref_.is_some() {
                return Err(error(
                    host,
                    &[b"group has both 'ref' attribute and subcontent"],
                ));
            }
            new.kind.set(kind);
            rhp_values::stack::deep(|| self.content(host, trav, Some(cur_type), Some(&new), kind))?;
            trav = (*trav).next;
        }
        at_end(host, trav, "group")
    }

    unsafe fn complex_content(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: &SdlTypePtr,
    ) -> R<()> {
        let trav = first_child(node);
        if trav.is_null() {
            return Err(error(
                host,
                &[b"<restriction> or <extension> expected in complexContent"],
            ));
        }
        let (kind, what) = if is_xsd(trav, "restriction") {
            (TypeKind::Restriction, "restriction")
        } else if is_xsd(trav, "extension") {
            (TypeKind::Extension, "extension")
        } else {
            return Err(unexpected(host, trav, "complexContent"));
        };
        cur_type.kind.set(kind);
        self.base(host, trav, cur_type, Some(what))?;
        self.structure(host, first_child(trav), cur_type, what)?;
        at_end(host, (*trav).next, "complexContent")
    }

    unsafe fn complex_type(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: Option<&SdlTypePtr>,
    ) -> R<()> {
        let cur = self.declare_type(host, node, cur_type, TypeKind::Complex, "complexType")?;
        let trav = first_child(node);
        if trav.is_null() {
            return Ok(());
        }
        if is_xsd(trav, "simpleContent") {
            self.simple_content(host, trav, &cur)?;
        } else if is_xsd(trav, "complexContent") {
            self.complex_content(host, trav, &cur)?;
        } else {
            return self.structure(host, trav, &cur, "complexType");
        }
        at_end(host, (*trav).next, "complexType")
    }

    unsafe fn element(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: Option<&SdlTypePtr>,
        model: Option<&Rc<ContentModel>>,
    ) -> R<()> {
        let ns = self.ns_of(node);
        let name = text_attr(node, "name");
        let ref_ = if name.is_none() {
            text_attr(node, "ref")
        } else {
            None
        };
        let new = match (&name, &ref_) {
            (_, Some(r)) => {
                let (key, ns, name) = self.resolve_ref(node, r);
                let t = new_type(Some(name), ns);
                t.ref_.set(Some(rcs(&key)));
                t
            }
            (Some(name), None) => new_type(Some(rcs(name)), Some(rcs(&ns))),
            (None, None) => {
                return Err(error(
                    host,
                    &[b"element has no 'name' nor 'ref' attributes"],
                ));
            }
        };
        let name = new.name.get().unwrap_or_else(|| rcs(b""));
        match cur_type {
            None => {
                let namens = new.namens.get();
                let namens = namens.as_ref().map_or(&b""[..], |n| n.to_bytes());
                let key = [namens, b":", name.to_bytes()].concat();
                let added = self
                    .sdl()
                    .elements
                    .borrow_mut()
                    .get_or_insert_with(Table::default)
                    .add(&key, new.clone());
                if !added {
                    return Err(error(host, &[b"element '", &key, b"' already defined"]));
                }
            }
            Some(cur) => {
                let mut els = cur.elements.borrow_mut();
                let els = els.get_or_insert_with(Table::default);
                if !els.add(name.to_bytes(), new.clone()) {
                    els.push(new.clone());
                }
            }
        }
        if let Some(model) = model {
            let mut m = ContentModel::new(ContentKind::Element);
            m.element = Some(new.clone());
            min_max(host, node, &m)?;
            model.content.borrow_mut().push(Rc::new(m));
        }
        let cur = new;

        let both = |host: &mut dyn Host, what: &str| {
            Err(error(
                host,
                &[b"element has both ", what.as_bytes(), b" attributes"],
            ))
        };
        // nillable = boolean : false
        if let Some(v) = text_attr(node, "nillable") {
            if ref_.is_some() {
                return both(host, "'ref' and 'nillable'");
            }
            cur.nillable
                .set(v.eq_ignore_ascii_case(b"true") || v == b"1");
        }
        if let Some(v) = text_attr(node, "fixed") {
            if ref_.is_some() {
                return both(host, "'ref' and 'fixed'");
            }
            cur.fixed.set(Some(rcs(&v)));
        }
        if let Some(v) = text_attr(node, "default") {
            if ref_.is_some() {
                return both(host, "'default' and 'fixed'");
            }
            cur.def.set(Some(rcs(&v)));
        }
        // form
        cur.form.set(form_of(node, "form", "elementFormDefault"));

        // type = QName
        let ty = text_attr(node, "type");
        if let Some(t) = &ty {
            if ref_.is_some() {
                return both(host, "'ref' and 'type'");
            }
            if let Some(e) = qname_encoder(self.sdl(), &cur, node, t) {
                cur.encode.set(Some(e));
            }
        }

        let mut trav = first_child(node);
        if !trav.is_null() {
            let simple = is_xsd(trav, "simpleType");
            if simple || is_xsd(trav, "complexType") {
                self.no_subtype(host, "element", ref_.is_some(), ty.is_some())?;
                rhp_values::stack::deep(|| {
                    if simple {
                        self.simple_type(host, trav, Some(&cur))
                    } else {
                        self.complex_type(host, trav, Some(&cur))
                    }
                })?;
                trav = (*trav).next;
            }
        }
        while !trav.is_null() {
            // TODO: <unique>, <key> and <keyref> support
            if !["unique", "key", "keyref"]
                .into_iter()
                .any(|n| is_xsd(trav, n))
            {
                return Err(unexpected(host, trav, "element"));
            }
            trav = (*trav).next;
        }
        Ok(())
    }

    fn no_subtype(&self, host: &mut dyn Host, what: &str, ref_: bool, ty: bool) -> R<()> {
        let has: &[u8] = match (ref_, ty) {
            (true, _) => b"ref",
            (_, true) => b"type",
            _ => return Ok(()),
        };
        Err(error(
            host,
            &[
                what.as_bytes(),
                b" has both '",
                has,
                b"' attribute and subtype",
            ],
        ))
    }

    unsafe fn attribute(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: Option<&SdlTypePtr>,
    ) -> R<()> {
        let name = text_attr(node, "name");
        let ref_ = if name.is_none() {
            text_attr(node, "ref")
        } else {
            None
        };
        let new = SdlAttribute::default();
        let key = match (&name, &ref_) {
            (_, Some(r)) => {
                let (key, ns, _) = self.resolve_ref(node, r);
                new.namens.set(ns);
                new.ref_.set(Some(rcs(&key)));
                key
            }
            (Some(name), None) => {
                let ns = self.ns_of(node);
                new.namens.set(Some(rcs(&ns)));
                [&ns[..], b":", name].concat()
            }
            (None, None) => {
                return Err(error(
                    host,
                    &[b"attribute has no 'name' nor 'ref' attributes"],
                ));
            }
        };
        let new = Rc::new(new);
        let added = match cur_type {
            None => self.cx.attributes.borrow_mut().add(&key, new.clone()),
            Some(t) => t
                .attributes
                .borrow_mut()
                .get_or_insert_with(Table::default)
                .add(&key, new.clone()),
        };
        if !added {
            return Err(error(host, &[b"attribute '", &key, b"' already defined"]));
        }

        // type = QName
        let ty = text_attr(node, "type");
        if let Some(t) = &ty {
            if ref_.is_some() {
                return Err(error(
                    host,
                    &[b"attribute has both 'ref' and 'type' attributes"],
                ));
            }
            // (php gives a type it does not know yet the type the attribute
            // is in, until its own definition is read)
            let none;
            let owner = match cur_type {
                Some(t) => t,
                None => {
                    none = Rc::new(SdlType::default());
                    &none
                }
            };
            new.encode.set(qname_encoder(self.sdl(), owner, node, t));
        }

        let mut attr = (*node).properties;
        while !attr.is_null() {
            let v = attr_content(attr);
            let text = || Some(rcs(v));
            if attr_is_equal(attr, b"default") {
                new.def.set(text());
            } else if attr_is_equal(attr, b"fixed") {
                new.fixed.set(text());
            } else if attr_is_equal(attr, b"name") {
                new.name.set(text());
            } else if attr_is_equal(attr, b"use") {
                new.use_.set(match v {
                    b"prohibited" => Use::Prohibited,
                    b"required" => Use::Required,
                    b"optional" => Use::Optional,
                    _ => Use::Default,
                });
            } else if !["form", "id", "ref", "type"]
                .iter()
                .any(|n| attr_is_equal(attr, n.as_bytes()))
            {
                let ns = (*attr).ns;
                if !ns.is_null() && cstr((*ns).href) != XSD_NAMESPACE.as_bytes() {
                    let (value, prefix) = parse_namespace(v);
                    let nsptr = xmlSearchNs((*attr).doc, (*attr).parent, opt_zp(&prefix));
                    let ext = if nsptr.is_null() {
                        ExtraAttribute {
                            ns: None,
                            val: rcs(v),
                        }
                    } else {
                        ExtraAttribute {
                            ns: Some(rcs(cstr((*nsptr).href))),
                            val: Rc::from(value),
                        }
                    };
                    let key = [cstr((*ns).href), b":", cstr((*attr).name)].concat();
                    new.extra_attributes
                        .borrow_mut()
                        .get_or_insert_with(Table::default)
                        .add(&key, ext);
                }
            }
            attr = (*attr).next;
        }
        new.form.set(form_of(node, "form", "attributeFormDefault"));

        let mut trav = first_child(node);
        if !trav.is_null() && is_xsd(trav, "simpleType") {
            self.no_subtype(host, "attribute", ref_.is_some(), ty.is_some())?;
            let dummy = self.anonymous();
            self.simple_type(host, trav, Some(&dummy))?;
            new.encode.set(dummy.encode.get());
            trav = (*trav).next;
        }
        at_end(host, trav, "attribute")
    }

    unsafe fn attribute_group(
        &self,
        host: &mut dyn Host,
        node: Node,
        cur_type: Option<&SdlTypePtr>,
    ) -> R<()> {
        let name = text_attr(node, "name");
        let ref_ = if name.is_none() {
            text_attr(node, "ref")
        } else {
            None
        };
        let Some(any_name) = name.as_ref().or(ref_.as_ref()) else {
            return Err(error(
                host,
                &[b"attributeGroup has no 'name' nor 'ref' attributes"],
            ));
        };
        let group = match (cur_type, &ref_) {
            (None, _) => {
                let ns = self.ns_of(node);
                let t = new_type(Some(rcs(any_name)), Some(rcs(&ns)));
                let key = [&ns[..], b":", any_name].concat();
                if !self.cx.attribute_groups.borrow_mut().add(&key, t.clone()) {
                    return Err(error(
                        host,
                        &[b"attributeGroup '", &key, b"' already defined"],
                    ));
                }
                t
            }
            (Some(t), Some(r)) => {
                let (name, prefix) = parse_namespace(r);
                let nsptr = search_ns(node, &prefix);
                let mut key = if nsptr.is_null() {
                    Vec::new()
                } else {
                    cs((*nsptr).href)
                };
                key.push(b':');
                key.extend_from_slice(name.to_bytes());
                let new = SdlAttribute::default();
                new.ref_.set(Some(rcs(&key)));
                t.attributes
                    .borrow_mut()
                    .get_or_insert_with(Table::default)
                    .push(Rc::new(new));
                t.clone()
            }
            (Some(t), None) => t.clone(),
        };

        let mut trav = first_child(node);
        while !trav.is_null() {
            let attribute = is_xsd(trav, "attribute");
            let sub = is_xsd(trav, "attributeGroup");
            let any = is_xsd(trav, "anyAttribute");
            if !attribute && !sub && !any {
                return Err(unexpected(host, trav, "attributeGroup"));
            }
            if ref_.is_some() {
                return Err(error(
                    host,
                    &[b"attributeGroup has both 'ref' attribute and subattribute"],
                ));
            }
            if attribute {
                self.attribute(host, trav, Some(&group))?;
            } else if sub {
                rhp_values::stack::deep(|| self.attribute_group(host, trav, Some(&group)))?;
            } else {
                // TODO: <anyAttribute> support
                return at_end(host, (*trav).next, "attributeGroup");
            }
            trav = (*trav).next;
        }
        Ok(())
    }
}

fn put_model(
    cur_type: Option<&SdlTypePtr>,
    model: Option<&Rc<ContentModel>>,
    new: &Rc<ContentModel>,
) {
    match (model, cur_type) {
        (Some(m), _) => m.content.borrow_mut().push(new.clone()),
        (None, Some(t)) => t.model.set(Some(new.clone())),
        (None, None) => {}
    }
}

/// An attribute's `form`, or the schema's default for it.
unsafe fn form_of(node: Node, attr: &str, default: &str) -> Form {
    match text_attr(node, attr).as_deref() {
        Some(b"qualified") => return Form::Qualified,
        Some(b"unqualified") => return Form::Unqualified,
        _ => {}
    }
    let mut parent = (*node).parent;
    while !parent.is_null() && is_element(parent) {
        if is_xsd(parent, "schema") {
            if text_attr(parent, default).as_deref() == Some(b"qualified") {
                return Form::Qualified;
            }
            break;
        }
        parent = (*parent).parent;
    }
    Form::Unqualified
}

unsafe fn min_max(host: &mut dyn Host, node: Node, model: &ContentModel) -> R<()> {
    model.min_occurs.set(match text_attr(node, "minOccurs") {
        Some(v) => schema_parse_int(host, &v, b"minOccurs", false)?,
        None => 1,
    });
    model.max_occurs.set(match text_attr(node, "maxOccurs") {
        Some(v) if v == b"unbounded" => -1,
        Some(v) => schema_parse_int(host, &v, b"maxOccurs", false)?,
        None => 1,
    });
    Ok(())
}

/// The `fixed` and the `value` of a restriction.
unsafe fn restriction(host: &mut dyn Host, node: Node) -> R<(bool, Vec<u8>)> {
    let fixed = matches!(text_attr(node, "fixed").as_deref(), Some(b"true" | b"1"));
    match text_attr(node, "value") {
        Some(v) => Ok((fixed, v)),
        None => Err(error(host, &[b"missing restriction value"])),
    }
}

unsafe fn restriction_var_int(host: &mut dyn Host, node: Node) -> R<RestrictionInt> {
    let (fixed, v) = restriction(host, node)?;
    let name = cs((*node).name);
    let value = schema_parse_int(host, &v, &name, true)?;
    Ok(RestrictionInt { value, fixed })
}

unsafe fn restriction_var_char(host: &mut dyn Host, node: Node) -> R<RestrictionChar> {
    let (fixed, v) = restriction(host, node)?;
    Ok(RestrictionChar {
        value: rcs(&v),
        fixed,
    })
}

fn find_by_ref<T: Clone>(t: &Table<T>, r: &[u8]) -> Option<T> {
    t.find(r).or_else(|| {
        let p = r.iter().rposition(|&b| b == b':')?;
        t.find(&r[p..])
    })
}

fn addr<T>(r: &Rc<T>) -> usize {
    Rc::as_ptr(r) as *const u8 as usize
}

/// The second pass: what the names stand for.
struct Fixup<'a> {
    cx: &'a SdlCtx,
    in_progress: std::cell::RefCell<std::collections::HashSet<usize>>,
    /// model depth by type, a resolved group is not walked again
    type_depths: std::cell::RefCell<std::collections::HashMap<usize, u32>>,
    depth: Cell<u32>,
}

fn check_depth(host: &mut dyn Host, depth: u32) -> R<()> {
    if depth > SOAP_MAX_XML_DEPTH {
        return Err(error(host, &[b"nesting level too deep"]));
    }
    Ok(())
}

impl Fixup<'_> {
    fn deeper(&self, host: &mut dyn Host) -> R<()> {
        self.depth.set(self.depth.get() + 1);
        check_depth(host, self.depth.get())
    }

    fn enter<T>(&self, host: &mut dyn Host, t: &Rc<T>, what: &str, r: &[u8]) -> R<()> {
        if !self.in_progress.borrow_mut().insert(addr(t)) {
            return Err(error(
                host,
                &[
                    b"recursive ",
                    what.as_bytes(),
                    b" 'ref' attribute '",
                    r,
                    b"'",
                ],
            ));
        }
        Ok(())
    }

    fn leave<T>(&self, t: &Rc<T>) {
        self.in_progress.borrow_mut().remove(&addr(t));
    }

    fn attribute(&self, host: &mut dyn Host, attr: &SdlAttribute) -> R<()> {
        let Some(r) = attr.ref_.get() else {
            return Ok(());
        };
        let r = r.to_bytes();
        let tmp = find_by_ref(&self.cx.attributes.borrow(), r);
        if let Some(tmp) = tmp {
            self.enter(host, &tmp, "attribute", r)?;
            rhp_values::stack::deep(|| self.attribute(host, &tmp))?;
            self.leave(&tmp);
            for (to, from) in [
                (&attr.name, &tmp.name),
                (&attr.namens, &tmp.namens),
                (&attr.def, &tmp.def),
                (&attr.fixed, &tmp.fixed),
            ] {
                if to.get().is_none() {
                    to.set(from.get());
                }
            }
            if attr.form.get() == Form::Default {
                attr.form.set(tmp.form.get());
            }
            if attr.use_.get() == Use::Default {
                attr.use_.set(tmp.use_.get());
            }
            let extra = copy_extra(&tmp);
            if extra.is_some() {
                *attr.extra_attributes.borrow_mut() = extra;
            }
            attr.encode.set(tmp.encode.get());
        }
        if attr.name.get().is_none() {
            let p = r.iter().rposition(|&b| b == b':').map_or(0, |p| p + 1);
            attr.name.set(Some(rcs(&r[p..])));
        }
        attr.ref_.set(None);
        Ok(())
    }

    fn attribute_group(&self, host: &mut dyn Host, attr: &SdlAttribute, to: &SdlType) -> R<()> {
        self.deeper(host)?;
        if let Some(r) = attr.ref_.get() {
            let r = r.to_bytes();
            let tmp = find_by_ref(&self.cx.attribute_groups.borrow(), r);
            if let Some(tmp) = tmp {
                self.enter(host, &tmp, "attributeGroup", r)?;
                let mut pos = 0;
                loop {
                    let next = tmp.attributes.borrow().as_ref().and_then(|t| t.at(pos));
                    let Some((at, key, a)) = next else { break };
                    pos = at + 1;
                    match key {
                        Key::Str(key) => {
                            self.attribute(host, &a)?;
                            let new = SdlAttribute::default();
                            new.name.set(a.name.get());
                            new.namens.set(a.namens.get());
                            new.def.set(a.def.get());
                            new.fixed.set(a.fixed.get());
                            new.form.set(a.form.get());
                            new.use_.set(a.use_.get());
                            new.encode.set(a.encode.get());
                            *new.extra_attributes.borrow_mut() = copy_extra(&a);
                            if let Some(t) = to.attributes.borrow_mut().as_mut() {
                                t.add(&key, Rc::new(new));
                            }
                        }
                        Key::Index(_) => {
                            rhp_values::stack::deep(|| self.attribute_group(host, &a, to))?;
                            if let Some(t) = tmp.attributes.borrow_mut().as_mut() {
                                t.remove_at(at);
                            }
                        }
                    }
                }
                self.leave(&tmp);
            }
            attr.ref_.set(None);
        }
        self.depth.set(self.depth.get() - 1);
        Ok(())
    }

    fn content_model(&self, host: &mut dyn Host, model: &ContentModel) -> R<u32> {
        let mut depth = 0;
        self.deeper(host)?;
        match model.kind.get() {
            ContentKind::GroupRef => {
                let r = model.group_ref.get().unwrap_or_else(|| rcs(b""));
                let r = r.to_bytes();
                let tmp = self.cx.sdl.groups.borrow().as_ref().and_then(|g| g.find(r));
                let Some(tmp) = tmp else {
                    return Err(error(
                        host,
                        &[b"unresolved group 'ref' attribute '", r, b"'"],
                    ));
                };
                if self.in_progress.borrow().contains(&addr(&tmp)) {
                    return Err(error(
                        host,
                        &[b"recursive group 'ref' attribute '", r, b"'"],
                    ));
                }
                rhp_values::stack::deep(|| self.sdl_type(host, &tmp))?;
                model.kind.set(ContentKind::Group);
                model.group_ref.set(None);
                *model.group.borrow_mut() = Rc::downgrade(&tmp);
                depth = self.type_depth(&tmp);
            }
            ContentKind::Group => {
                if let Some(g) = model.group.borrow().upgrade() {
                    depth = self.type_depth(&g);
                }
            }
            ContentKind::Choice | ContentKind::Sequence | ContentKind::All => {
                let content = model.content.borrow().clone();
                if model.kind.get() == ContentKind::Choice && model.max_occurs.get() != 1 {
                    for tmp in &content {
                        tmp.min_occurs.set(0);
                        tmp.max_occurs.set(model.max_occurs.get());
                    }
                    model.kind.set(ContentKind::All);
                    model.min_occurs.set(1);
                    model.max_occurs.set(1);
                }
                for tmp in &content {
                    let d = rhp_values::stack::deep(|| self.content_model(host, tmp))?;
                    depth = depth.max(d);
                }
            }
            ContentKind::Element | ContentKind::Any => {}
        }
        self.depth.set(self.depth.get() - 1);
        depth += 1;
        check_depth(host, depth)?;
        Ok(depth)
    }

    fn type_depth(&self, t: &SdlTypePtr) -> u32 {
        self.type_depths
            .borrow()
            .get(&addr(t))
            .copied()
            .unwrap_or(0)
    }

    fn sdl_type(&self, host: &mut dyn Host, t: &SdlTypePtr) -> R<()> {
        self.deeper(host)?;
        self.in_progress.borrow_mut().insert(addr(t));

        if let Some(r) = t.ref_.get() {
            let r = r.to_bytes();
            let elements = self.cx.sdl.elements.borrow();
            if let Some(elements) = elements.as_ref() {
                if let Some(tmp) = find_by_ref(elements, r) {
                    t.kind.set(tmp.kind.get());
                    t.encode.set(tmp.encode.get());
                    if tmp.nillable.get() {
                        t.nillable.set(true);
                    }
                    if let Some(v) = tmp.fixed.get() {
                        t.fixed.set(Some(v));
                    }
                    if let Some(v) = tmp.def.get() {
                        t.def.set(Some(v));
                    }
                    t.form.set(tmp.form.get());
                } else if r == [XSD_NAMESPACE.as_bytes(), b":schema"].concat() {
                    t.encode
                        .set(Some(super::encoding::get_conversion(host, XSD_ANYXML)?));
                } else {
                    return Err(error(
                        host,
                        &[b"unresolved element 'ref' attribute '", r, b"'"],
                    ));
                }
            }
            drop(elements);
            t.ref_.set(None);
        }
        for e in t.elements() {
            rhp_values::stack::deep(|| self.sdl_type(host, &e))?;
        }
        if let Some(m) = t.model.get() {
            let depth = self.content_model(host, &m)?;
            self.type_depths.borrow_mut().insert(addr(t), depth);
        }
        let mut pos = 0;
        loop {
            let next = t.attributes.borrow().as_ref().and_then(|a| a.at(pos));
            let Some((at, key, attr)) = next else { break };
            pos = at + 1;
            match key {
                Key::Str(_) => self.attribute(host, &attr)?,
                Key::Index(_) => {
                    self.attribute_group(host, &attr, t)?;
                    if let Some(a) = t.attributes.borrow_mut().as_mut() {
                        a.remove_at(at);
                    }
                }
            }
        }
        self.leave(t);
        self.depth.set(self.depth.get() - 1);
        Ok(())
    }
}

fn copy_extra(a: &SdlAttribute) -> Option<Table<ExtraAttribute>> {
    let from = a.extra_attributes.borrow();
    let from = from.as_ref()?;
    let mut to = Table::default();
    for (k, v) in from.iter() {
        if let Some(k) = k.str() {
            to.add(k, v.clone());
        }
    }
    Some(to)
}

fn all(t: &std::cell::RefCell<Option<Table<SdlTypePtr>>>) -> Vec<SdlTypePtr> {
    t.borrow()
        .as_ref()
        .map_or_else(Vec::new, |t| t.values().cloned().collect())
}

pub(crate) fn schema_pass2(host: &mut dyn Host, cx: &SdlCtx) -> R<()> {
    let f = Fixup {
        cx,
        in_progress: Default::default(),
        type_depths: Default::default(),
        depth: Cell::new(0),
    };
    let attributes: Vec<_> = cx.attributes.borrow().values().cloned().collect();
    for a in attributes {
        f.attribute(host, &a)?;
    }
    let groups: Vec<_> = cx.attribute_groups.borrow().values().cloned().collect();
    let types: Vec<_> = cx.sdl.types.borrow().values().cloned().collect();
    for t in groups
        .into_iter()
        .chain(all(&cx.sdl.elements))
        .chain(all(&cx.sdl.groups))
        .chain(types)
    {
        f.sdl_type(host, &t)?;
    }
    Ok(())
}
