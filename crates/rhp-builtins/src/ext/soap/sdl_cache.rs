//! php_sdl.c's WSDL cache: documents kept in memory for later requests, and
//! files in `soap.wsdl_cache_dir` in php's own format (a php of the same
//! version reads them, and the names are the same), which are only trusted
//! as far as their bytes reach.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::rc::Rc;

use digest::Digest;

use super::encoding::{DEFAULTS, R};
use super::sdl::xsd_encoder;
use super::types::*;
use super::xml::{rcs, Str};
use super::*;
use crate::Host;

const WSDL_CACHE_VERSION: u8 = 0x11;
const WSDL_NO_STRING_MARKER: u32 = 0x7fff_ffff;

thread_local! {
    /// `SOAP_GLOBAL(mem_cache)`. Not request state: it is there for the
    /// requests that follow.
    static MEM_CACHE: RefCell<Vec<(Vec<u8>, i64, SdlPtr)>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn memory_find(uri: &[u8], oldest: i64) -> Option<SdlPtr> {
    MEM_CACHE.with(|c| {
        c.borrow()
            .iter()
            .find(|(k, t, _)| k == uri && *t >= oldest)
            .map(|(_, _, s)| s.clone())
    })
}

pub(super) fn memory_add(host: &dyn Host, uri: &[u8], t: i64, sdl: &SdlPtr) {
    let limit = ini_long(host, b"soap.wsdl_cache_limit");
    let old = MEM_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let mut dropped = None;
        if limit > 0 && limit <= c.len() as i64 {
            // in-memory cache overflow: the oldest goes
            let mut latest = t;
            let mut at = None;
            for (i, (_, time, _)) in c.iter().enumerate() {
                if *time < latest {
                    latest = *time;
                    at = Some(i);
                }
            }
            match at {
                Some(i) => dropped = Some(c.remove(i)),
                None => return None,
            }
        }
        match c.iter_mut().find(|(k, _, _)| k == uri) {
            Some(e) => {
                let _old = std::mem::replace(e, (uri.to_vec(), t, sdl.clone()));
            }
            None => c.push((uri.to_vec(), t, sdl.clone())),
        }
        dropped
    });
    drop(old);
}

/// The cache file of `uri`: one per user and machine kind.
pub(super) fn file_name(host: &mut dyn Host, uri: &[u8]) -> R<Vec<u8>> {
    let user = host.call_callable(&Value::str("get_current_user"), &[])?;
    let user = rhp_values::conv::to_str(&user);
    let mut md5 = md5::Md5::new();
    md5.update(uri);
    // System architecture identification (see bug #70951)
    md5.update([8u8, cfg!(target_endian = "big") as u8]);
    let mut name = host.ini_get(b"soap.wsdl_cache_dir").unwrap_or_default();
    name.extend_from_slice(b"/wsdl-");
    if !user.as_bytes().is_empty() {
        name.extend_from_slice(user.as_bytes());
        name.push(b'-');
    }
    // (php shifts by 8 where it means 4)
    name.extend_from_slice(b"0");
    name.push(b'0' + (WSDL_CACHE_VERSION & 0xf));
    name.extend_from_slice(&crate::ext::standard::string::to_hex(&md5.finalize()));
    Ok(name)
}

// ---- reading ----

struct Reader<'a> {
    b: &'a [u8],
}

/// Where the encoder a number stands for goes, once all are read.
enum Target {
    Type(SdlTypePtr),
    Attr(Rc<SdlAttribute>),
}

struct Tables {
    /// From 1; 0 is NULL.
    types: Vec<Option<SdlTypePtr>>,
    encoders: Vec<Option<EncodePtr>>,
}

impl Tables {
    fn ty(&self, i: usize) -> Option<Option<SdlTypePtr>> {
        self.types.get(i).cloned()
    }

    fn enc(&self, i: usize) -> Option<Option<EncodePtr>> {
        self.encoders.get(i).cloned()
    }
}

impl<'a> Reader<'a> {
    fn n(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.b.len() {
            return None;
        }
        let (a, b) = self.b.split_at(n);
        self.b = b;
        Some(a)
    }

    fn u8(&mut self) -> Option<u8> {
        self.n(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.n(4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("four bytes")))
    }

    fn i32(&mut self) -> Option<i32> {
        self.u32().map(|n| n as i32)
    }

    fn index(&mut self) -> Option<usize> {
        self.u32().map(|n| n as usize)
    }

    /// A number of entries: each takes at least a byte.
    fn count(&mut self) -> Option<usize> {
        let n = self.u32()? as usize;
        (n <= self.b.len()).then_some(n)
    }

    fn string(&mut self) -> Option<Option<Str>> {
        match self.u32()? {
            WSDL_NO_STRING_MARKER => Some(None),
            n => self.n(n as usize).map(|s| Some(rcs(s))),
        }
    }

    fn key<T: Clone>(&mut self, t: &mut Table<T>, v: T) -> Option<()> {
        match self.u32()? {
            WSDL_NO_STRING_MARKER => t.push(v),
            n => {
                let k = self.n(n as usize)?;
                t.add(k, v);
            }
        }
        Some(())
    }

    fn form(&mut self) -> Option<Form> {
        Some(match self.u8()? {
            0 => Form::Default,
            1 => Form::Qualified,
            2 => Form::Unqualified,
            _ => return None,
        })
    }

    fn attribute(&mut self, pending: &mut Vec<(Target, usize)>) -> Option<Rc<SdlAttribute>> {
        let a = SdlAttribute::default();
        a.name.set(self.string()?);
        a.namens.set(self.string()?);
        a.ref_.set(self.string()?);
        a.def.set(self.string()?);
        a.fixed.set(self.string()?);
        a.form.set(self.form()?);
        a.use_.set(match self.u8()? {
            0 => Use::Default,
            1 => Use::Optional,
            2 => Use::Prohibited,
            3 => Use::Required,
            _ => return None,
        });
        let enc = self.index()?;
        let n = self.count()?;
        if n > 0 {
            let mut t = Table::default();
            for _ in 0..n {
                let key = self.u32()?;
                let key = if key == WSDL_NO_STRING_MARKER {
                    None
                } else {
                    Some(self.n(key as usize)?)
                };
                let x = ExtraAttribute {
                    ns: self.string()?,
                    val: self.string()?.unwrap_or_else(|| rcs(b"")),
                };
                match key {
                    Some(k) => {
                        t.add(k, x);
                    }
                    None => t.push(x),
                }
            }
            *a.extra_attributes.borrow_mut() = Some(t);
        }
        let a = Rc::new(a);
        pending.push((Target::Attr(a.clone()), enc));
        Some(a)
    }

    fn restriction_int(&mut self) -> Option<Option<RestrictionInt>> {
        if self.u8()? != 1 {
            return Some(None);
        }
        Some(Some(RestrictionInt {
            value: self.i32()?,
            fixed: self.u8()? != 0,
        }))
    }

    fn restriction_char(&mut self) -> Option<Option<RestrictionChar>> {
        if self.u8()? != 1 {
            return Some(None);
        }
        Some(Some(RestrictionChar {
            value: self.string()?.unwrap_or_else(|| rcs(b"")),
            fixed: self.u8()? != 0,
        }))
    }

    fn model(
        &mut self,
        types: &[Option<SdlTypePtr>],
        elements: &[Option<SdlTypePtr>],
        depth: u32,
    ) -> Option<Rc<ContentModel>> {
        if depth > SOAP_MAX_XML_DEPTH {
            return None;
        }
        let kind = match self.u8()? {
            0 => ContentKind::Element,
            1 => ContentKind::Sequence,
            2 => ContentKind::All,
            3 => ContentKind::Choice,
            4 => ContentKind::GroupRef,
            5 => ContentKind::Group,
            6 => ContentKind::Any,
            _ => return None,
        };
        let mut m = ContentModel::new(kind);
        m.min_occurs.set(self.i32()?);
        m.max_occurs.set(self.i32()?);
        match kind {
            // (a model without its element is no model)
            ContentKind::Element => m.element = Some(elements.get(self.index()?)?.clone()?),
            ContentKind::Sequence | ContentKind::All | ContentKind::Choice => {
                for _ in 0..self.count()? {
                    let x = rhp_values::stack::deep(|| self.model(types, elements, depth + 1))?;
                    m.content.get_mut().push(x);
                }
            }
            ContentKind::GroupRef => m.group_ref.set(self.string()?),
            ContentKind::Group => {
                let g = types.get(self.index()?)?.clone()?;
                *m.group.borrow_mut() = Rc::downgrade(&g);
            }
            ContentKind::Any => {}
        }
        Some(Rc::new(m))
    }

    fn sdl_type(
        &mut self,
        t: &SdlTypePtr,
        types: &[Option<SdlTypePtr>],
        pending: &mut Vec<(Target, usize)>,
        depth: u32,
    ) -> Option<()> {
        if depth > SOAP_MAX_XML_DEPTH {
            return None;
        }
        t.kind.set(match self.u8()? {
            0 => TypeKind::Simple,
            1 => TypeKind::List,
            2 => TypeKind::Union,
            3 => TypeKind::Complex,
            4 => TypeKind::Restriction,
            5 => TypeKind::Extension,
            _ => return None,
        });
        t.name.set(self.string()?);
        t.namens.set(self.string()?);
        t.def.set(self.string()?);
        t.fixed.set(self.string()?);
        t.ref_.set(self.string()?);
        t.nillable.set(self.u8()? != 0);
        t.form.set(self.form()?);
        pending.push((Target::Type(t.clone()), self.index()?));

        if self.u8()? == 1 {
            let mut r = Restrictions {
                min_exclusive: self.restriction_int()?,
                min_inclusive: self.restriction_int()?,
                max_exclusive: self.restriction_int()?,
                max_inclusive: self.restriction_int()?,
                total_digits: self.restriction_int()?,
                fraction_digits: self.restriction_int()?,
                length: self.restriction_int()?,
                min_length: self.restriction_int()?,
                max_length: self.restriction_int()?,
                white_space: self.restriction_char()?,
                pattern: self.restriction_char()?,
                enumeration: None,
            };
            let n = self.count()?;
            if n > 0 {
                let mut e = Table::default();
                for _ in 0..n {
                    let x = self.restriction_char()?.unwrap_or(RestrictionChar {
                        value: rcs(b""),
                        fixed: false,
                    });
                    self.key(&mut e, x)?;
                }
                r.enumeration = Some(e);
            }
            *t.restrictions.borrow_mut() = Some(Box::new(r));
        }

        let n = self.count()?;
        let mut elements = vec![None; n + 1];
        if n > 0 {
            let mut table = Table::default();
            for i in (1..=n).rev() {
                let e = SdlTypePtr::default();
                self.key(&mut table, e.clone())?;
                rhp_values::stack::deep(|| self.sdl_type(&e, types, pending, depth + 1))?;
                elements[i] = Some(e);
            }
            *t.elements.borrow_mut() = Some(table);
        }
        let n = self.count()?;
        if n > 0 {
            let mut table = Table::default();
            for _ in 0..n {
                let mut one = Table::default();
                self.key(&mut one, ())?;
                let a = self.attribute(pending)?;
                match one.at(0)?.1 {
                    Key::Str(k) => {
                        table.add(&k, a);
                    }
                    Key::Index(_) => table.push(a),
                }
            }
            *t.attributes.borrow_mut() = Some(table);
        }
        if self.u8()? != 0 {
            t.model.set(Some(self.model(types, &elements, 0)?));
        }
        Some(())
    }

    fn encoder(&mut self, types: &[Option<SdlTypePtr>]) -> Option<EncodePtr> {
        let ty = self.i32()?;
        let type_str = self.string()?;
        let ns = self.string()?;
        let sdl_type = types.get(self.index()?)?.clone();
        let mut e = Encode::new(ty, type_str, ns, ToZval::SdlGuess, ToXml::SdlGuess);
        let name = e.type_str().unwrap_or(b"").to_vec();
        if let Some(ns) = e.ns() {
            e.clark_notation = Some(rcs(&[b"{", ns, b"}", &name[..]].concat()));
        }
        if sdl_type.is_none() {
            if let Some(real) = e.ns().and_then(|ns| xsd_encoder(ns, &name)) {
                e.to_zval = real.to_zval;
                e.to_xml = real.to_xml;
            }
        }
        e.set_sdl_type(sdl_type.as_ref());
        Some(Rc::new(e))
    }

    fn use_style(&mut self) -> Option<(i32, i32)> {
        let use_ = self.u8()? as i32;
        let style = if use_ == SOAP_ENCODED {
            self.u8()? as i32
        } else {
            SOAP_ENCODING_DEFAULT
        };
        Some((use_, style))
    }

    /// A header without its header faults.
    fn header(&mut self, t: &Tables) -> Option<FunctionHeader> {
        let h = FunctionHeader::default();
        let (use_, style) = self.use_style()?;
        h.use_.set(use_);
        h.encoding_style.set(style);
        h.name.set(self.string()?);
        h.ns.set(self.string()?);
        h.encode.set(t.enc(self.index()?)?);
        h.element.set(t.ty(self.index()?)?);
        Some(h)
    }

    /// Table entries whose key comes before the value.
    fn table<T: Clone>(
        &mut self,
        n: usize,
        mut f: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Table<T>> {
        let mut table = Table::default();
        for _ in 0..n {
            let key = match self.u32()? {
                WSDL_NO_STRING_MARKER => None,
                n => Some(self.n(n as usize)?),
            };
            let v = f(self)?;
            match key {
                Some(k) => {
                    table.add(k, v);
                }
                None => table.push(v),
            }
        }
        Some(table)
    }

    fn soap_body(&mut self, body: &FunctionBody, t: &Tables) -> Option<()> {
        let (use_, style) = self.use_style()?;
        body.use_.set(use_);
        body.encoding_style.set(style);
        body.ns.set(self.string()?);
        let n = self.count()?;
        if n > 0 {
            let headers = self.table(n, |r| {
                let h = r.header(t)?;
                let n = r.count()?;
                if n > 0 {
                    let faults = r.table(n, |r| r.header(t).map(Rc::new))?;
                    *h.headerfaults.borrow_mut() = Some(faults);
                }
                Some(Rc::new(h))
            })?;
            *body.headers.borrow_mut() = Some(headers);
        }
        Some(())
    }

    #[allow(clippy::type_complexity)]
    fn parameters(&mut self, t: &Tables) -> Option<Option<Table<Rc<SdlParam>>>> {
        let n = self.count()?;
        if n == 0 {
            return Some(None);
        }
        self.table(n, |r| {
            let p = SdlParam::default();
            p.name.set(r.string()?);
            p.order.set(r.i32()?);
            p.encode.set(t.enc(r.index()?)?);
            p.element.set(t.ty(r.index()?)?);
            Some(Rc::new(p))
        })
        .map(Some)
    }

    fn function(&mut self, bindings: &[BindingPtr], t: &Tables) -> Option<FunctionPtr> {
        let f = SdlFunction::default();
        f.function_name.set(self.string()?);
        f.request_name.set(self.string()?);
        f.response_name.set(self.string()?);
        f.function_name.get()?;
        let b = match self.index()? {
            0 => None,
            i => Some(bindings.get(i - 1)?.clone()),
        };
        f.binding.set(b);
        if f.is_soap() && *self.b.first()? != 0 {
            let b = SoapBindingFunction::default();
            b.style.set(self.u8()? as i32);
            b.soap_action.set(self.string()?);
            self.soap_body(&b.input, t)?;
            self.soap_body(&b.output, t)?;
            f.binding_attributes.set(Some(Rc::new(b)));
        } else {
            self.u8()?;
            if f.is_soap() {
                return None;
            }
        }
        *f.request_parameters.borrow_mut() = self.parameters(t)?;
        *f.response_parameters.borrow_mut() = self.parameters(t)?;
        let n = self.count()?;
        if n > 0 {
            let faults = self.table(n, |r| {
                let fault = SdlFault::default();
                fault.name.set(r.string()?);
                *fault.details.borrow_mut() = r.parameters(t)?;
                if *r.b.first()? != 0 {
                    let (use_, encoding_style) = r.use_style()?;
                    fault.binding_attributes.set(Some(FunctionFault {
                        ns: r.string()?,
                        use_,
                        encoding_style,
                    }));
                } else {
                    r.u8()?;
                }
                Some(Rc::new(fault))
            })?;
            *f.faults.borrow_mut() = Some(faults);
        }
        Some(Rc::new(f))
    }

    fn sdl(&mut self) -> Option<SdlPtr> {
        let sdl = Sdl::default();
        sdl.source.set(self.string()?);
        sdl.target_ns.set(self.string()?);
        let num_groups = self.count()?;
        let num_types = self.count()?;
        let num_elements = self.count()?;
        let num_encoders = self.count()?;

        let mut types: Vec<Option<SdlTypePtr>> = vec![None];
        types.extend((0..num_groups + num_types + num_elements).map(|_| Some(Rc::default())));

        let mut pending = Vec::new();
        let mut at = 1;
        for (n, which) in [(num_groups, 0), (num_types, 1), (num_elements, 2)] {
            let mut table = Table::default();
            for t in types[at..at + n].iter().flatten() {
                self.key(&mut table, t.clone())?;
                self.sdl_type(t, &types, &mut pending, 0)?;
            }
            at += n;
            if n > 0 {
                match which {
                    0 => *sdl.groups.borrow_mut() = Some(table),
                    1 => *sdl.types.borrow_mut() = table,
                    _ => *sdl.elements.borrow_mut() = Some(table),
                }
            }
        }

        let mut encoders: Vec<Option<EncodePtr>> = vec![None];
        if num_encoders > 0 {
            let table = self.table(num_encoders, |r| {
                let e = r.encoder(&types)?;
                encoders.push(Some(e.clone()));
                Some(e)
            })?;
            *sdl.encoders.borrow_mut() = Some(table);
        }
        DEFAULTS.with(|d| {
            encoders.extend(
                d.all
                    .iter()
                    .take_while(|e| e.ty != END_KNOWN_TYPES)
                    .map(|e| Some(e.clone())),
            )
        });
        let t = Tables { types, encoders };
        for (target, i) in pending {
            let e = t.enc(i)?;
            match target {
                Target::Type(t) => t.encode.set(e),
                Target::Attr(a) => a.encode.set(e),
            }
        }

        let n = self.count()?;
        let mut bindings: Vec<BindingPtr> = Vec::new();
        *sdl.bindings.borrow_mut() = self.table(n, |r| {
            let b = SdlBinding::default();
            b.name.set(r.string()?);
            b.location.set(r.string()?);
            b.location.get()?;
            b.binding_type.set(r.u8()? as i32);
            if b.binding_type.get() == BINDING_SOAP && *r.b.first()? != 0 {
                let style = r.u8()? as i32;
                let transport = r.u8()? as i32;
                *b.attributes.borrow_mut() = Some(SoapBinding { style, transport });
            } else {
                r.u8()?;
            }
            let b = Rc::new(b);
            bindings.push(b.clone());
            Some(b)
        })?;

        let n = self.count()?;
        let mut functions: Vec<FunctionPtr> = Vec::new();
        *sdl.functions.borrow_mut() = self.table(n, |r| {
            let f = r.function(&bindings, &t)?;
            functions.push(f.clone());
            Some(f)
        })?;

        let n = self.count()?;
        if n > 0 {
            let mut requests = Table::default();
            for _ in 0..n {
                let i = self.index()?.checked_sub(1)?;
                self.key(&mut requests, functions.get(i)?.clone())?;
            }
            *sdl.requests.borrow_mut() = Some(requests);
        }
        Some(Rc::new(sdl))
    }
}

/// The document in the cache file `name`, if it is one of `uri` and not
/// older than `oldest`, and its time. A file that is not is removed.
pub(super) fn get_sdl_from_cache(name: &[u8], uri: &[u8], oldest: i64) -> Option<(SdlPtr, i64)> {
    let path = Path::new(std::ffi::OsStr::from_bytes(name));
    let bytes = std::fs::read(path).ok()?;
    let mut r = Reader { b: &bytes };
    let head = (|| {
        if r.n(4)? != b"wsdl" || r.u8()? != WSDL_CACHE_VERSION || r.u8()? != 0 {
            return None;
        }
        let t = i64::from_ne_bytes(r.n(8)?.try_into().ok()?);
        let len = r.u32()? as usize;
        (t >= oldest && r.n(len)? == uri).then_some(t)
    })();
    match head.and_then(|t| Some((r.sdl()?, t))) {
        Some(found) => Some(found),
        None => {
            let _ = std::fs::remove_file(path);
            None
        }
    }
}

// ---- writing ----

struct Writer {
    b: Vec<u8>,
    types: HashMap<usize, u32>,
    encoders: HashMap<usize, u32>,
}

fn addr<T>(r: &Rc<T>) -> usize {
    Rc::as_ptr(r) as *const u8 as usize
}

impl Writer {
    fn u8(&mut self, n: u8) {
        self.b.push(n);
    }

    fn u32(&mut self, n: u32) {
        self.b.extend_from_slice(&n.to_le_bytes());
    }

    fn count(&mut self, n: usize) {
        self.u32(n as u32);
    }

    fn bytes(&mut self, s: &[u8]) {
        self.count(s.len());
        self.b.extend_from_slice(s);
    }

    fn string(&mut self, s: Option<Str>) {
        match s {
            Some(s) => self.bytes(s.to_bytes()),
            None => self.u32(WSDL_NO_STRING_MARKER),
        }
    }

    fn key(&mut self, k: &Key) {
        match k {
            Key::Str(s) => self.bytes(s),
            Key::Index(_) => self.u32(WSDL_NO_STRING_MARKER),
        }
    }

    fn encoder_ref(&mut self, e: Option<EncodePtr>) {
        let n = e
            .and_then(|e| self.encoders.get(&addr(&e)).copied())
            .unwrap_or(0);
        self.u32(n);
    }

    fn type_ref(&mut self, t: Option<&SdlTypePtr>) {
        let n = t
            .and_then(|t| self.types.get(&addr(t)).copied())
            .unwrap_or(0);
        self.u32(n);
    }

    fn attribute(&mut self, a: &SdlAttribute) {
        self.string(a.name.get());
        self.string(a.namens.get());
        self.string(a.ref_.get());
        self.string(a.def.get());
        self.string(a.fixed.get());
        self.u8(a.form.get() as u8);
        self.u8(a.use_.get() as u8);
        self.encoder_ref(a.encode.get());
        match a.extra_attributes.borrow().as_ref() {
            Some(t) => {
                self.count(t.len());
                for (k, x) in t.iter() {
                    self.key(k);
                    self.string(x.ns.clone());
                    self.string(Some(x.val.clone()));
                }
            }
            None => self.u32(0),
        }
    }

    fn model(&mut self, m: &ContentModel, elements: &HashMap<usize, u32>) {
        self.u8(m.kind.get() as u8);
        self.u32(m.min_occurs.get() as u32);
        self.u32(m.max_occurs.get() as u32);
        match m.kind.get() {
            ContentKind::Element => {
                let n = m
                    .element
                    .as_ref()
                    .and_then(|e| elements.get(&addr(e)).copied());
                self.u32(n.unwrap_or(0));
            }
            ContentKind::Sequence | ContentKind::All | ContentKind::Choice => {
                let content = m.content.borrow();
                self.count(content.len());
                for x in content.iter() {
                    rhp_values::stack::deep(|| self.model(x, elements));
                }
            }
            ContentKind::GroupRef => self.string(m.group_ref.get()),
            ContentKind::Group => {
                let g = m.group.borrow().upgrade();
                self.type_ref(g.as_ref());
            }
            ContentKind::Any => {}
        }
    }

    fn restriction_int(&mut self, x: Option<RestrictionInt>) {
        match x {
            Some(x) => {
                self.u8(1);
                self.u32(x.value as u32);
                self.u8(x.fixed as u8);
            }
            None => self.u8(0),
        }
    }

    fn restriction_char(&mut self, x: Option<&RestrictionChar>) {
        match x {
            Some(x) => {
                self.u8(1);
                self.string(Some(x.value.clone()));
                self.u8(x.fixed as u8);
            }
            None => self.u8(0),
        }
    }

    fn sdl_type(&mut self, t: &SdlType) {
        self.u8(t.kind.get() as u8);
        self.string(t.name.get());
        self.string(t.namens.get());
        self.string(t.def.get());
        self.string(t.fixed.get());
        self.string(t.ref_.get());
        self.u8(t.nillable.get() as u8);
        self.u8(t.form.get() as u8);
        self.encoder_ref(t.encode.get());
        match t.restrictions.borrow().as_ref() {
            Some(r) => {
                self.u8(1);
                for x in [
                    r.min_exclusive,
                    r.min_inclusive,
                    r.max_exclusive,
                    r.max_inclusive,
                    r.total_digits,
                    r.fraction_digits,
                    r.length,
                    r.min_length,
                    r.max_length,
                ] {
                    self.restriction_int(x);
                }
                self.restriction_char(r.white_space.as_ref());
                self.restriction_char(r.pattern.as_ref());
                match &r.enumeration {
                    Some(e) => {
                        self.count(e.len());
                        for (k, x) in e.iter() {
                            self.restriction_char(Some(x));
                            self.key(k);
                        }
                    }
                    None => self.u32(0),
                }
            }
            None => self.u8(0),
        }
        let mut numbers = HashMap::new();
        match t.elements.borrow().as_ref() {
            Some(e) => {
                let n = e.len() as u32;
                self.u32(n);
                for (i, (k, x)) in e.iter().enumerate() {
                    self.key(k);
                    rhp_values::stack::deep(|| self.sdl_type(x));
                    numbers.insert(addr(x), n - i as u32);
                }
            }
            None => self.u32(0),
        }
        match t.attributes.borrow().as_ref() {
            Some(a) => {
                self.count(a.len());
                for (k, x) in a.iter() {
                    self.key(k);
                    self.attribute(x);
                }
            }
            None => self.u32(0),
        }
        match t.model.get() {
            Some(m) => {
                self.u8(1);
                self.model(&m, &numbers);
            }
            None => self.u8(0),
        }
    }

    fn use_style(&mut self, use_: i32, style: i32) {
        self.u8(use_ as u8);
        if use_ == SOAP_ENCODED {
            self.u8(style as u8);
        }
    }

    fn header(&mut self, h: &FunctionHeader) {
        self.use_style(h.use_.get(), h.encoding_style.get());
        self.string(h.name.get());
        self.string(h.ns.get());
        self.encoder_ref(h.encode.get());
        self.type_ref(h.element.get().as_ref());
    }

    fn soap_body(&mut self, b: &FunctionBody) {
        self.use_style(b.use_.get(), b.encoding_style.get());
        self.string(b.ns.get());
        let headers = b.headers.borrow();
        let Some(headers) = headers.as_ref() else {
            return self.u32(0);
        };
        self.count(headers.len());
        for (k, h) in headers.iter() {
            self.key(k);
            self.header(h);
            match h.headerfaults.borrow().as_ref() {
                Some(f) => {
                    self.count(f.len());
                    for (k, h) in f.iter() {
                        self.key(k);
                        self.header(h);
                    }
                }
                None => self.u32(0),
            }
        }
    }

    fn parameters(&mut self, t: &RefCell<Option<Table<Rc<SdlParam>>>>) {
        let t = t.borrow();
        let Some(t) = t.as_ref() else {
            return self.u32(0);
        };
        self.count(t.len());
        for (k, p) in t.iter() {
            self.key(k);
            self.string(p.name.get());
            self.u32(p.order.get() as u32);
            self.encoder_ref(p.encode.get());
            self.type_ref(p.element.get().as_ref());
        }
    }

    fn function(&mut self, f: &SdlFunction, bindings: &HashMap<usize, u32>) {
        self.string(f.function_name.get());
        self.string(f.request_name.get());
        self.string(f.response_name.get());
        if let Some(n) = f.binding.get().and_then(|b| bindings.get(&addr(&b))) {
            self.u32(*n);
            match f.binding_attributes.get() {
                Some(b) if f.is_soap() => {
                    self.u8(b.style.get() as u8);
                    self.string(b.soap_action.get());
                    self.soap_body(&b.input);
                    self.soap_body(&b.output);
                }
                _ => self.u8(0),
            }
        }
        self.parameters(&f.request_parameters);
        self.parameters(&f.response_parameters);
        match f.faults.borrow().as_ref() {
            Some(t) => {
                self.count(t.len());
                for (k, fault) in t.iter() {
                    self.key(k);
                    self.string(fault.name.get());
                    self.parameters(&fault.details);
                    match fault.binding_attributes.get() {
                        Some(b) if f.is_soap() => {
                            self.use_style(b.use_, b.encoding_style);
                            self.string(b.ns);
                        }
                        _ => self.u8(0),
                    }
                }
            }
            None => self.u32(0),
        }
    }

    fn sdl(&mut self, sdl: &Sdl) {
        self.string(sdl.source.get());
        self.string(sdl.target_ns.get());
        let groups = sdl.groups.borrow();
        let types = sdl.types.borrow();
        let elements = sdl.elements.borrow();
        let tables = [groups.as_ref(), Some(&*types), elements.as_ref()];
        let mut n = 0;
        for t in tables {
            self.count(t.map_or(0, |t| t.len()));
            for t in t.iter().flat_map(|t| t.values()) {
                n += 1;
                self.types.insert(addr(t), n);
            }
        }
        let encoders = sdl.encoders.borrow();
        self.count(encoders.as_ref().map_or(0, |t| t.len()));
        let mut n = 0;
        for e in encoders.iter().flat_map(|t| t.values()) {
            n += 1;
            self.encoders.insert(addr(e), n);
        }
        DEFAULTS.with(|d| {
            for e in d.all.iter().take_while(|e| e.ty != END_KNOWN_TYPES) {
                n += 1;
                self.encoders.insert(addr(e), n);
            }
        });
        for (k, t) in tables.iter().flatten().flat_map(|t| t.iter()) {
            self.key(k);
            self.sdl_type(t);
        }
        for (k, e) in encoders.iter().flat_map(|t| t.iter()) {
            self.key(k);
            self.u32(e.ty as u32);
            self.string(e.type_str.clone());
            self.string(e.ns.clone());
            self.type_ref(e.sdl_type().as_ref());
        }

        let bindings = sdl.bindings.borrow();
        let mut numbers = HashMap::new();
        self.count(bindings.len());
        for (i, (k, b)) in bindings.iter().enumerate() {
            self.key(k);
            self.string(b.name.get());
            self.string(b.location.get());
            self.u8(b.binding_type.get() as u8);
            match *b.attributes.borrow() {
                Some(a) if b.binding_type.get() == BINDING_SOAP => {
                    self.u8(a.style as u8);
                    self.u8(a.transport as u8);
                }
                _ => self.u8(0),
            }
            numbers.insert(addr(b), i as u32 + 1);
        }

        let functions = sdl.functions.borrow();
        let mut fnumbers = HashMap::new();
        self.count(functions.len());
        for (i, (k, f)) in functions.iter().enumerate() {
            self.key(k);
            self.function(f, &numbers);
            fnumbers.insert(addr(f), i as u32 + 1);
        }
        let requests = sdl.requests.borrow();
        self.count(requests.as_ref().map_or(0, |t| t.len()));
        for (k, f) in requests.iter().flat_map(|t| t.iter()) {
            self.u32(fnumbers.get(&addr(f)).copied().unwrap_or(0));
            self.key(k);
        }
    }
}

pub(super) fn add_sdl_to_cache(host: &dyn Host, name: &[u8], uri: &[u8], t: i64, sdl: &Sdl) {
    // To avoid race conditions, we first create a temporary file and then
    // rename it atomically at the end of the function. (see bug #66150)
    // mkstemp() makes it: a new file, for its owner only, and no link that
    // somebody put there is followed.
    let dir = host.ini_get(b"soap.wsdl_cache_dir").unwrap_or_default();
    let Some(tmp) = crate::ext::standard::file::open_temp(&dir, b"tmp.wsdl.") else {
        return;
    };
    let mut w = Writer {
        b: b"wsdl".to_vec(),
        types: HashMap::new(),
        encoders: HashMap::new(),
    };
    w.u8(WSDL_CACHE_VERSION);
    w.u8(0);
    w.b.extend_from_slice(&t.to_ne_bytes());
    w.bytes(uri);
    w.sdl(sdl);

    let tmp = Path::new(std::ffi::OsStr::from_bytes(&tmp));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .open(tmp)
        .and_then(|mut f| f.write_all(&w.b));
    // Make sure that incomplete files (e.g. due to disk space issues, see
    // bug #66150) are not utilised. The rename may fail: another process was
    // faster.
    if written.is_err()
        || std::fs::rename(tmp, Path::new(std::ffi::OsStr::from_bytes(name))).is_err()
    {
        let _ = std::fs::remove_file(tmp);
    }
}
