//! ext/tidy: the port of tidy.c, on libtidy (statically linked).

mod constants;
pub(crate) mod output;
mod sys;

use std::cell::Cell;
use std::ffi::{c_char, c_uint, CStr, CString};
use std::rc::Rc;

use rhp_values::conv::{self, Num};
use rhp_values::ops::deref;
use rhp_values::{ArrayKey, ObjectHandle, PhpArray, PhpStr, Value};

use crate::ext::mysqlnd::structs::Cx;
use crate::zend::object_handlers::{self, CastTarget, ClassHandlers, ObjectHandlers};
use crate::zend::zpp;
use crate::{Host, Thrown};

pub(crate) const PRELUDE_PHP: &str = include_str!("prelude.php");

static DOC_HANDLERS: ObjectHandlers = ObjectHandlers {
    cast_object: Some(doc_cast),
    ..ObjectHandlers::UNCLONEABLE
};
static NODE_HANDLERS: ObjectHandlers = ObjectHandlers {
    cast_object: Some(node_cast),
    ..ObjectHandlers::UNCLONEABLE
};

pub(crate) static CLASSES: &[ClassHandlers] = &[
    ClassHandlers {
        class: "tidy",
        handlers: &DOC_HANDLERS,
        create_object: true,
    },
    ClassHandlers {
        class: "tidyNode",
        handlers: &NODE_HANDLERS,
        create_object: true,
    },
];

type R = Result<Value, Thrown>;

const FALSE: Value = Value::Bool(false);

/// A `TidyBuffer` that is freed.
struct Buf(sys::TidyBuffer);

impl Buf {
    fn new() -> Buf {
        let mut buf = std::mem::MaybeUninit::zeroed();
        // SAFETY: tidyBufInit fills it.
        unsafe {
            sys::tidyBufInit(buf.as_mut_ptr());
            Buf(buf.assume_init())
        }
    }

    /// What was written to it.
    fn bytes(&self) -> &[u8] {
        if self.0.bp.is_null() {
            return &[];
        }
        // SAFETY: tidy wrote `size` bytes.
        unsafe { std::slice::from_raw_parts(self.0.bp, self.0.size as usize) }
    }

    /// The text without its last byte, which php takes for the NUL.
    fn text(&self) -> &[u8] {
        self.bytes().split_last().map_or(&[], |(_, text)| text)
    }

    /// `%s` of the buffer.
    fn c_str(&self) -> &[u8] {
        let b = self.bytes();
        &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
    }
}

impl Drop for Buf {
    fn drop(&mut self) {
        unsafe { sys::tidyBufFree(&mut self.0) };
    }
}

/// A diagnostic to raise: its level and text.
type Diag = (i64, Vec<u8>);

/// A document with its error buffer (`PHPTidyDoc`, whose count is the
/// `Rc`'s).
struct Doc {
    doc: sys::TidyDoc,
    /// (where it is must not change: the document writes to it)
    errbuf: Box<std::cell::UnsafeCell<Buf>>,
    /// What libtidy needs of the stack for a document this deep.
    room: Cell<usize>,
    parse_generation: Cell<u32>,
    initialized: Cell<bool>,
}

impl Drop for Doc {
    fn drop(&mut self) {
        self.deep(|doc| unsafe { sys::tidyRelease(doc) });
    }
}

impl Doc {
    /// A document as php sets one up, with `tidy.default_config`.
    fn new(cx: &mut Cx) -> Doc {
        let (doc, diag) = Doc::create(cx.host);
        if let Some((level, msg)) = diag {
            if cx.fname.contains("::") {
                // (php creates the document with the object)
                let msg = [maker(cx.host), b": ".to_vec(), msg].concat();
                cx.error(level, msg);
            } else {
                cx.docref(level, msg);
            }
        }
        doc
    }

    /// [`Doc::new`] with what php says about the configuration file.
    fn create(host: &dyn Host) -> (Doc, Option<Diag>) {
        let errbuf = Box::new(std::cell::UnsafeCell::new(Buf::new()));
        // SAFETY: the document is released before its buffer.
        let doc = unsafe {
            let doc = sys::tidyCreate();
            sys::tidySetErrorBuffer(doc, &mut (*errbuf.get()).0);
            for (name, on) in [(c"force-output", 1), (c"tidy-mark", 0)] {
                sys::tidyOptSetBool(doc, sys::tidyOptGetIdForName(name.as_ptr()), on);
            }
            doc
        };
        let doc = Doc {
            doc,
            errbuf,
            room: Cell::new(0),
            parse_generation: Cell::new(0),
            initialized: Cell::new(false),
        };
        // TIDY_SET_DEFAULT_CONFIG
        let path = host.ini_get(b"tidy.default_config").unwrap_or_default();
        let diag = (!path.is_empty()).then(|| doc.load_config(&path)).flatten();
        (doc, diag)
    }

    /// `f` with the document. libtidy recurses as deep as the elements are
    /// nested, which on a small stack (a server's threads) would end the
    /// process.
    fn deep<T>(&self, f: impl FnOnce(sys::TidyDoc) -> T) -> T {
        rhp_values::stack::with_room(self.room.get(), || f(self.doc))
    }

    /// The error buffer.
    fn errors(&self) -> &Buf {
        // SAFETY: only libtidy writes to it, in calls that hold no
        // reference; what is read of it is copied before the next one.
        unsafe { &*self.errbuf.get() }
    }

    /// `php_tidy_load_config`: what php says about the file.
    fn load_config(&self, path: &[u8]) -> Option<Diag> {
        let path = c_string(path);
        let ret = unsafe { sys::tidyLoadConfig(self.doc, path.as_ptr()) };
        let (level, msg): (_, &[u8]) = match ret {
            0 => return None,
            ..0 => (
                crate::E_WARNING,
                b"Could not load the Tidy configuration file \"",
            ),
            _ => (
                crate::E_NOTICE,
                b"There were errors while parsing the Tidy configuration file \"",
            ),
        };
        Some((level, [msg, path.as_bytes(), b"\""].concat()))
    }

    /// `php_tidy_apply_config`: whether it succeeded.
    fn apply_config(&self, cx: &mut Cx, config: &Value) -> bool {
        match config {
            Value::Array(options) => self.apply_config_array(cx, options),
            Value::Null => true,
            path => {
                let path = c_string(&conv::to_string_bytes(path));
                let fname = cx.fname;
                let check =
                    crate::main::fopen_wrappers::check(cx.host, fname, path.as_bytes(), true);
                if cx.hold(check) != Some(true) {
                    return false;
                }
                if let Some((level, msg)) = self.load_config(path.as_bytes()) {
                    cx.docref(level, msg);
                }
                true
            }
        }
    }

    /// `_php_tidy_apply_config_array`
    fn apply_config_array(&self, cx: &mut Cx, options: &PhpArray) -> bool {
        // (what converts the values may be a script's)
        let options = options.clone();
        let mut ok = true;
        for (name, value) in options.iter() {
            let ArrayKey::Str(name) = name else {
                let e = format!(
                    "{}(): Argument #2 ($config) must be of type array with keys as string",
                    cx.fname
                );
                cx.host.set_pending_throw(Thrown::type_error(e));
                return false;
            };
            ok = ok && self.set_option(cx, name.as_bytes(), &deref(value));
        }
        ok
    }

    /// `php_tidy_set_tidy_opt`
    fn set_option(&self, cx: &mut Cx, name: &[u8], value: &Value) -> bool {
        let name = c_string(name);
        let error = |cx: &mut Cx, class, msg: &[&[u8]]| {
            let msg = [
                cx.fname.as_bytes(),
                b"(): Argument #2 ($config) ",
                &msg.concat(),
            ]
            .concat();
            let e = zpp::error_bytes(cx.host, class, &msg);
            cx.host.set_pending_throw(e);
            false
        };
        let shown = name.as_bytes();
        let opt = unsafe { sys::tidyGetOptionByName(self.doc, name.as_ptr()) };
        if opt.is_null() {
            let msg = b"Unknown Tidy configuration option \"";
            return error(cx, "ValueError", &[msg, shown, b"\""]);
        }
        if unsafe { sys::tidyOptGetCategory(opt) } == sys::TIDY_INTERNAL_CATEGORY {
            let msg = b"Attempting to set read-only option \"";
            return error(cx, "ValueError", &[msg, shown, b"\""]);
        }
        let (id, ty) = unsafe { (sys::tidyOptGetId(opt), sys::tidyOptGetType(opt)) };
        let set_text = |cx: &mut Cx, text: &[u8]| {
            let v = c_string(text);
            if unsafe { sys::tidyOptSetValue(self.doc, id, v.as_ptr()) } != 0 {
                return true;
            }
            let does_not = b"\" does not accept \"";
            let msg: &[&[u8]] = &[b"option \"", shown, does_not, text, b"\" as a value"];
            error(cx, "TypeError", msg)
        };
        let set_int = |n: i64| unsafe { sys::tidyOptSetInt(self.doc, id, n as _) != 0 };
        match ty {
            sys::TIDY_STRING => {
                // (zval_get_tmp_string: after an exception the text is "")
                let text = zpp::zval_get_string(cx.host, value);
                let text = cx.hold(text).unwrap_or_default();
                set_text(cx, &text)
            }
            // integer or enum
            sys::TIDY_INTEGER => {
                // Enum will correspond to a non-numeric string or object
                if !matches!(value, Value::Str(_) | Value::Object(_) | Value::Closure(_)) {
                    let n = zpp::zval_get_long(cx.host, value);
                    return cx.hold(n).is_some_and(set_int);
                }
                let text = zpp::zval_get_string(cx.host, value);
                let Some(text) = cx.hold(text) else {
                    return false;
                };
                match conv::scan_number(&text) {
                    Some((Num::Int(n), _)) => set_int(n),
                    Some((Num::Float(f), _)) => set_int(conv::float_to_int_cap(f)),
                    None => set_text(cx, &text),
                }
            }
            _ => {
                let n = zpp::zval_get_long(cx.host, value);
                let n = cx.hold(n).unwrap_or(1);
                unsafe { sys::tidyOptSetBool(self.doc, id, n as sys::Bool) != 0 }
            }
        }
    }

    /// `tidySetCharEncoding`, with php's warning.
    fn set_encoding(&self, cx: &mut Cx, enc: &[u8]) -> bool {
        let enc = c_string(enc);
        let ok = unsafe { sys::tidySetCharEncoding(self.doc, enc.as_ptr()) } >= 0;
        if !ok {
            let msg = b"Could not set encoding \"";
            cx.warn([msg, enc.as_bytes(), b"\""].concat());
        }
        ok
    }

    /// `tidyParseBuffer` of `text`, with php's warning.
    fn parse_buffer(&self, cx: &mut Cx, text: &[u8]) -> bool {
        let ok = self.parse_quietly(text);
        if !ok {
            let msg = self.errors().c_str().to_vec();
            cx.warn(msg);
        }
        ok
    }

    fn parse_quietly(&self, text: &[u8]) -> bool {
        // At most 43 bytes of stack for a byte of nested tags were seen, on
        // arm64.
        let room = text.len().saturating_mul(128).min(1 << 30);
        self.room.set(self.room.get().max(room));
        // (It ends with the call and is only read.)
        let mut buf = std::mem::ManuallyDrop::new(Buf::new());
        unsafe {
            sys::tidyBufAttach(&mut buf.0, text.as_ptr().cast_mut(), text.len() as c_uint);
            self.deep(|doc| sys::tidyParseBuffer(doc, &mut buf.0)) >= 0
        }
    }

    /// `tidySaveBuffer` to a new buffer.
    fn save(&self) -> Buf {
        let mut out = Buf::new();
        self.deep(|doc| unsafe { sys::tidySaveBuffer(doc, &mut out.0) });
        out
    }

    fn clean_and_repair(&self) -> bool {
        self.deep(|doc| unsafe { sys::tidyCleanAndRepair(doc) }) >= 0
    }

    /// `php_tidy_parse_string`
    fn parse_string(&self, cx: &mut Cx, obj: &Value, text: &[u8], enc: Option<&[u8]>) -> bool {
        if enc.is_some_and(|enc| !self.set_encoding(cx, enc)) {
            return false;
        }
        self.initialized.set(true);
        self.parse_generation
            .set(self.parse_generation.get().wrapping_add(1));
        if !self.parse_buffer(cx, text) {
            return false;
        }
        self.update_properties(cx, obj);
        true
    }

    /// `tidy_doc_update_properties`
    fn update_properties(&self, cx: &mut Cx, obj: &Value) {
        let mut update = |name: &[u8], buf: &Buf| {
            if buf.0.size != 0 {
                let v = Value::str(buf.text());
                let r = cx.host.reflect_set_prop(obj, b"tidy", name, v);
                cx.hold(r);
            }
        };
        update(b"value", &self.save());
        update(b"errorBuffer", self.errors());
    }

    /// The value of an option (`php_tidy_get_opt_val`).
    fn option_value(&self, opt: sys::TidyOption) -> Value {
        unsafe {
            let id = sys::tidyOptGetId(opt);
            match sys::tidyOptGetType(opt) {
                sys::TIDY_STRING => c_value(sys::tidyOptGetValue(self.doc, id)),
                sys::TIDY_INTEGER => Value::Int(sys::tidyOptGetInt(self.doc, id) as i64),
                _ => Value::Bool(sys::tidyOptGetBool(self.doc, id) != 0),
            }
        }
    }
}

/// A node of a document (`PHPTidyObj` of type `is_node`).
struct Node {
    node: sys::TidyNode,
    generation: u32,
    doc: Rc<Doc>,
}

/// `text` up to its first NUL.
fn c_string(text: &[u8]) -> CString {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    CString::new(&text[..end]).expect("no NUL is left")
}

/// The string at `p`, "" for NULL.
///
/// # Safety
/// `p` is NULL or a C string.
unsafe fn c_bytes<'a>(p: *const c_char) -> &'a [u8] {
    if p.is_null() {
        return &[];
    }
    CStr::from_ptr(p).to_bytes()
}

/// # Safety
/// As [`c_bytes`].
unsafe fn c_value(p: *const c_char) -> Value {
    Value::str(c_bytes(p))
}

/// The document of `obj` (`tidy_object_new` creates it with the object;
/// here the first use does).
fn doc_of(cx: &mut Cx, obj: &ObjectHandle) -> Rc<Doc> {
    if let Some(doc) = object_handlers::payload_of::<Doc>(obj) {
        return doc;
    }
    let doc = Rc::new(Doc::new(cx));
    object_handlers::set_payload(obj, doc.clone());
    doc
}

/// The document of argument 1, whose class zpp has checked.
fn doc_arg(cx: &mut Cx, args: &[Value]) -> Rc<Doc> {
    let obj = object_handlers::object_of(&args[0]).expect("a tidy object");
    doc_of(cx, &obj)
}

/// Who creates an object, as docref messages name it: the function that
/// called the running method.
fn maker(host: &mut dyn Host) -> Vec<u8> {
    let Some(Value::Array(trace)) = host.backtrace(false, true, 2) else {
        return b"main()".to_vec();
    };
    let Some(Value::Array(frame)) = trace.iter().nth(1).map(|(_, f)| deref(f)) else {
        return b"main()".to_vec();
    };
    let part = |name: &[u8]| {
        frame
            .get(&ArrayKey::from_bytes(name))
            .map(conv::to_string_bytes)
            .unwrap_or_default()
    };
    let function = part(b"function");
    match &function[..] {
        b"eval" | b"include" | b"include_once" | b"require" | b"require_once" => {
            b"Unknown".to_vec()
        }
        _ => {
            let class = part(b"class");
            let sep: &[u8] = if class.is_empty() { b"" } else { b"::" };
            [&class[..], sep, &function, b"()"].concat()
        }
    }
}

/// `tidy_node_validate`
fn validate(obj: &ObjectHandle) -> Result<Rc<Node>, Thrown> {
    let Some(node) = object_handlers::payload_of::<Node>(obj) else {
        return Err(Thrown::error("Error", "tidyNode object is not initialized"));
    };
    if node.generation != node.doc.parse_generation.get() {
        let msg = "tidyNode object is no longer valid after its document was reparsed";
        return Err(Thrown::error("Error", msg));
    }
    Ok(node)
}

/// `tidy_create_node_object`; NULL for no node.
fn node_object(cx: &mut Cx, doc: &Rc<Doc>, node: sys::TidyNode) -> Value {
    if node.is_null() {
        return Value::Null;
    }
    // (as deep as the document)
    rhp_values::stack::deep(|| {
        let Some(v) = cx.host.instantiate(b"tidyNode", Vec::new()) else {
            return Value::Null;
        };
        let h = object_handlers::object_of(&v).expect("an object");
        let payload = Node {
            node,
            generation: doc.parse_generation.get(),
            doc: doc.clone(),
        };
        object_handlers::set_payload(&h, Rc::new(payload));
        add_node_properties(cx, &h, doc, node);
        v
    })
}

/// The text of a node.
fn node_text(doc: &Doc, node: sys::TidyNode) -> Buf {
    let mut buf = Buf::new();
    doc.deep(|doc| unsafe { sys::tidyNodeGetText(doc, node, &mut buf.0) });
    buf
}

/// `tidy_add_node_default_properties`
fn add_node_properties(cx: &mut Cx, h: &ObjectHandle, doc: &Rc<Doc>, node: sys::TidyNode) {
    let add = |cx: &mut Cx, name: &str, v| {
        cx.host.prop_store(h, &PhpStr::from(name), Some(v));
    };
    // SAFETY: the node is one of the document, which is not parsed again
    // before this returns.
    unsafe {
        let ty = sys::tidyNodeGetType(node);
        add(cx, "value", Value::str(node_text(doc, node).text()));
        add(cx, "name", c_value(sys::tidyNodeGetName(node)));
        add(cx, "type", Value::Int(ty.into()));
        add(cx, "line", Value::Int(sys::tidyNodeLine(node).into()));
        add(cx, "column", Value::Int(sys::tidyNodeColumn(node).into()));
        let proprietary = sys::tidyNodeIsProp(doc.doc, node) != 0;
        add(cx, "proprietary", Value::Bool(proprietary));
        let id = match ty {
            sys::NODE_ROOT | sys::NODE_DOCTYPE | sys::NODE_TEXT | sys::NODE_COMMENT => Value::Null,
            _ => Value::Int(sys::tidyNodeGetId(node).into()),
        };
        add(cx, "id", id);

        let mut attr = sys::tidyAttrFirst(node);
        let mut attributes = Value::Null;
        if !attr.is_null() {
            let mut a = PhpArray::new();
            while !attr.is_null() {
                let name = sys::tidyAttrName(attr);
                if !name.is_null() {
                    // (zend_hash_str_add_new: a name that is a number stays
                    // a string)
                    let key = ArrayKey::Str(PhpStr::from_bytes(c_bytes(name)));
                    a.insert(key, c_value(sys::tidyAttrValue(attr)));
                }
                attr = sys::tidyAttrNext(attr);
            }
            attributes = Value::Array(a);
        }
        add(cx, "attribute", attributes);

        let mut child = sys::tidyGetChild(node);
        let mut children = Value::Null;
        if !child.is_null() {
            let mut a = PhpArray::new();
            while !child.is_null() && !rhp_values::mem::has_oom() {
                a.push(node_object(cx, doc, child));
                child = sys::tidyGetNext(child);
            }
            children = Value::Array(a);
        }
        add(cx, "child", children);
    }
}

/// `tidy_doc_cast_handler`
fn doc_cast(
    host: &mut dyn Host,
    h: &ObjectHandle,
    target: CastTarget,
) -> Result<Option<Value>, Thrown> {
    if target != CastTarget::Str {
        return Ok(cast_scalar(target));
    }
    let mut cx = Cx::new(host, "tidy::__toString");
    let doc = doc_of(&mut cx, h);
    let v = Value::str(doc.save().text());
    cx.finish(v).map(Some)
}

/// `tidy_node_cast_handler`
fn node_cast(
    _: &mut dyn Host,
    h: &ObjectHandle,
    target: CastTarget,
) -> Result<Option<Value>, Thrown> {
    if target != CastTarget::Str {
        return Ok(cast_scalar(target));
    }
    let node = validate(h)?;
    Ok(Some(Value::str(node_text(&node.doc, node.node).text())))
}

fn cast_scalar(target: CastTarget) -> Option<Value> {
    match target {
        CastTarget::Int | CastTarget::Number => Some(Value::Int(0)),
        CastTarget::Float => Some(Value::Float(0.0)),
        CastTarget::Bool => Some(Value::Bool(true)),
        _ => None,
    }
}

// --- arguments ---------------------------------------------------------------

/// Argument `i`, NULL when it was not given.
fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).map_or(Value::Null, deref)
}

/// A `?string` argument zpp has checked.
fn opt_bytes(args: &[Value], i: usize) -> Option<Vec<u8>> {
    match arg(args, i) {
        Value::Null => None,
        v => Some(conv::to_string_bytes(&v)),
    }
}

/// The text of a document, argument 1, which has fewer than 4 GiB.
fn text_arg(cx: &Cx, args: &[Value]) -> Result<Vec<u8>, Thrown> {
    let text = opt_bytes(args, 0).unwrap_or_default();
    if c_uint::try_from(text.len()).is_err() {
        return Err(zpp::value_error(cx.fname, 1, "string", "is too long"));
    }
    Ok(text)
}

/// `php_tidy_file_to_mem`: the contents of a file, or `None` when it does
/// not open (without a warning).
fn file_to_mem(cx: &mut Cx, path: &[u8], use_include_path: bool) -> Option<Vec<u8>> {
    use crate::ext::standard::file::include_path_target;
    // _php_stream_open_wrapper_ex
    if path.is_empty() {
        let e = Thrown::error("ValueError", "Path must not be empty");
        cx.host.set_pending_throw(e);
        return None;
    }
    let path = if use_include_path {
        include_path_target(cx.host, path)
    } else {
        path.to_vec()
    };
    let fname = cx.fname;
    let open = crate::ext::zlib::gz_stream::open_quietly;
    let stream = open(cx.host, fname, &path, b"rb", &crate::host::NO_CONTEXT);
    let stream = cx.hold(stream).flatten()?;
    let mut data = Vec::new();
    loop {
        match cx.host.stream_read(&stream, 8192) {
            Some(d) if !d.is_empty() && !rhp_values::mem::has_oom() => data.extend_from_slice(&d),
            _ => break,
        }
    }
    cx.host.stream_close(&stream);
    Some(data)
}

/// `Cannot load "%pS" into memory%s`
fn cannot_load(path: &[u8], use_include_path: bool) -> Vec<u8> {
    let using: &[u8] = if use_include_path {
        b" (using include path)"
    } else {
        b""
    };
    [b"Cannot load \"", path, b"\" into memory", using].concat()
}

fn too_long(text: &[u8]) -> Result<(), Thrown> {
    if c_uint::try_from(text.len()).is_err() {
        return Err(Thrown::error("ValueError", "File content is too long"));
    }
    Ok(())
}

// --- functions ---------------------------------------------------------------

/// An object of the class tidy.
fn new_tidy(cx: &mut Cx) -> Option<(Value, Rc<Doc>)> {
    let v = cx.host.instantiate(b"tidy", Vec::new())?;
    let h = object_handlers::object_of(&v)?;
    let doc = doc_of(cx, &h);
    Some((v, doc))
}

/// What tidy_parse_string and tidy_parse_file do with their text.
fn parse_new(cx: &mut Cx, args: &[Value], text: &[u8]) -> R {
    let Some((v, doc)) = new_tidy(cx) else {
        return Ok(FALSE);
    };
    let ok = parse_into(cx, &v, &doc, args, text);
    Ok(if ok { v } else { FALSE })
}

fn parse_into(cx: &mut Cx, obj: &Value, doc: &Doc, args: &[Value], text: &[u8]) -> bool {
    doc.apply_config(cx, &arg(args, 1))
        && doc.parse_string(cx, obj, text, opt_bytes(args, 2).as_deref())
}

fn tidy_parse_string(cx: &mut Cx, args: &[Value]) -> R {
    let text = text_arg(cx, args)?;
    parse_new(cx, args, &text)
}

/// The file of argument 1, or `None` after the warning.
fn file_arg(cx: &mut Cx, args: &[Value]) -> Result<Option<Vec<u8>>, Thrown> {
    let path = zpp::path_param(cx.host, args, 0, cx.fname, "filename")?;
    let use_include_path = conv::to_bool(&arg(args, 3));
    let Some(text) = file_to_mem(cx, &path, use_include_path) else {
        cx.warn(cannot_load(&path, use_include_path));
        return Ok(None);
    };
    too_long(&text)?;
    Ok(Some(text))
}

fn tidy_parse_file(cx: &mut Cx, args: &[Value]) -> R {
    match file_arg(cx, args)? {
        Some(text) => parse_new(cx, args, &text),
        None => Ok(FALSE),
    }
}

fn parse_string(cx: &mut Cx, args: &[Value]) -> R {
    let text = text_arg(cx, &args[1..])?;
    let doc = doc_arg(cx, args);
    let ok = parse_into(cx, &args[0], &doc, &args[1..], &text);
    Ok(Value::Bool(ok))
}

fn parse_file(cx: &mut Cx, args: &[Value]) -> R {
    let Some(text) = file_arg(cx, &args[1..])? else {
        return Ok(FALSE);
    };
    let doc = doc_arg(cx, args);
    let ok = parse_into(cx, &args[0], &doc, &args[1..], &text);
    Ok(Value::Bool(ok))
}

fn construct(cx: &mut Cx, args: &[Value]) -> R {
    let doc = doc_arg(cx, args);
    let (obj, args) = (&args[0], &args[1..]);
    if matches!(arg(args, 0), Value::Null) {
        return Ok(Value::Null);
    }
    let path = zpp::path_param(cx.host, args, 0, cx.fname, "filename")?;
    let use_include_path = conv::to_bool(&arg(args, 3));
    let Some(text) = file_to_mem(cx, &path, use_include_path) else {
        let msg = cannot_load(&path, use_include_path);
        return Err(zpp::error_bytes(cx.host, "Exception", &msg));
    };
    too_long(&text)?;
    {
        let _throw = crate::diag::replace_error_handling_throw("Exception");
        if !doc.apply_config(cx, &arg(args, 1)) {
            return Ok(Value::Null);
        }
    }
    doc.parse_string(cx, obj, &text, opt_bytes(args, 2).as_deref());
    Ok(Value::Null)
}

/// `php_tidy_quick_repair`. What fails does not keep the text from being
/// parsed, and then the text is the result.
fn quick_repair(cx: &mut Cx, args: &[Value], is_file: bool) -> R {
    let text = if is_file {
        let path = zpp::path_param(cx.host, args, 0, cx.fname, "filename")?;
        let Some(text) = file_to_mem(cx, &path, conv::to_bool(&arg(args, 3))) else {
            return Ok(FALSE);
        };
        if c_uint::try_from(text.len()).is_err() {
            let msg = "File content is too long";
            return Err(zpp::value_error(cx.fname, 1, "filename", msg));
        }
        text
    } else {
        text_arg(cx, args)?
    };
    let doc = Doc::new(cx);
    if doc.apply_config(cx, &arg(args, 1)) {
        if let Some(enc) = opt_bytes(args, 2).filter(|enc| !enc.is_empty()) {
            doc.set_encoding(cx, &enc);
        }
    }
    if !doc.parse_buffer(cx, &text) || !doc.clean_and_repair() {
        return Ok(FALSE);
    }
    Ok(Value::str(doc.save().text()))
}

fn tidy_repair_string(cx: &mut Cx, args: &[Value]) -> R {
    quick_repair(cx, args, false)
}

fn tidy_repair_file(cx: &mut Cx, args: &[Value]) -> R {
    quick_repair(cx, args, true)
}

fn tidy_get_error_buffer(cx: &mut Cx, args: &[Value]) -> R {
    let doc = doc_arg(cx, args);
    let errors = doc.errors();
    Ok(if errors.0.bp.is_null() {
        FALSE
    } else {
        Value::str(errors.text())
    })
}

fn tidy_get_output(cx: &mut Cx, args: &[Value]) -> R {
    let doc = doc_arg(cx, args);
    Ok(Value::str(doc.save().text()))
}

fn tidy_clean_repair(cx: &mut Cx, args: &[Value]) -> R {
    let doc = doc_arg(cx, args);
    if !doc.clean_and_repair() {
        return Ok(FALSE);
    }
    doc.update_properties(cx, &args[0]);
    Ok(Value::Bool(true))
}

fn tidy_diagnose(cx: &mut Cx, args: &[Value]) -> R {
    let doc = doc_arg(cx, args);
    let run = || doc.deep(|doc| unsafe { sys::tidyRunDiagnostics(doc) }) >= 0;
    if !doc.initialized.get() || !run() {
        return Ok(FALSE);
    }
    doc.update_properties(cx, &args[0]);
    Ok(Value::Bool(true))
}

fn tidy_get_release(_: &mut Cx, _: &[Value]) -> R {
    Ok(Value::str(release_date()))
}

/// The option argument 2 names, which is the first of a method.
fn option_arg(cx: &mut Cx, doc: &Doc, args: &[Value]) -> Result<sys::TidyOption, Thrown> {
    let name = c_string(&opt_bytes(args, 1).unwrap_or_default());
    let opt = unsafe { sys::tidyGetOptionByName(doc.doc, name.as_ptr()) };
    if opt.is_null() {
        let n = if cx.fname.contains("::") { "1" } else { "2" };
        let msg = [
            cx.fname.as_bytes(),
            b"(): Argument #",
            n.as_bytes(),
            b" ($option) is an invalid configuration option, \"",
            name.as_bytes(),
            b"\" given",
        ]
        .concat();
        return Err(zpp::error_bytes(cx.host, "ValueError", &msg));
    }
    Ok(opt)
}

fn tidy_get_opt_doc(cx: &mut Cx, args: &[Value]) -> R {
    let doc = doc_arg(cx, args);
    let opt = option_arg(cx, &doc, args)?;
    Ok(unsafe {
        let text = sys::tidyOptGetDoc(doc.doc, opt);
        if text.is_null() {
            FALSE
        } else {
            c_value(text)
        }
    })
}

fn tidy_getopt(cx: &mut Cx, args: &[Value]) -> R {
    let doc = doc_arg(cx, args);
    let opt = option_arg(cx, &doc, args)?;
    Ok(doc.option_value(opt))
}

fn tidy_get_config(cx: &mut Cx, args: &[Value]) -> R {
    let doc = doc_arg(cx, args);
    let mut config = PhpArray::new();
    unsafe {
        let mut it = sys::tidyGetOptionList(doc.doc);
        while !it.is_null() {
            let opt = sys::tidyGetNextOption(doc.doc, &mut it);
            let name = c_bytes(sys::tidyOptGetName(opt));
            config.insert(ArrayKey::from_bytes(name), doc.option_value(opt));
        }
    }
    Ok(Value::Array(config))
}

/// The functions that return a number of the document.
macro_rules! numbers {
    ($($name:ident: $call:ident;)*) => {$(
        fn $name(cx: &mut Cx, args: &[Value]) -> R {
            let doc = doc_arg(cx, args);
            Ok(Value::Int(unsafe { sys::$call(doc.doc) }.into()))
        }
    )*};
}

numbers! {
    tidy_get_status: tidyStatus;
    tidy_error_count: tidyErrorCount;
    tidy_warning_count: tidyWarningCount;
    tidy_access_count: tidyAccessWarningCount;
    tidy_config_count: tidyConfigErrorCount;
}

/// `TIDY_FETCH_INITIALIZED_OBJECT`
fn initialized(cx: &mut Cx, args: &[Value]) -> Result<Rc<Doc>, Thrown> {
    let doc = doc_arg(cx, args);
    if !doc.initialized.get() {
        return Err(Thrown::error("Error", "tidy object is not initialized"));
    }
    Ok(doc)
}

fn tidy_get_html_ver(cx: &mut Cx, args: &[Value]) -> R {
    let doc = initialized(cx, args)?;
    let version = unsafe { sys::tidyDetectedHtmlVersion(doc.doc) };
    Ok(Value::Int(version.into()))
}

fn tidy_is_xhtml(cx: &mut Cx, args: &[Value]) -> R {
    let doc = initialized(cx, args)?;
    Ok(Value::Bool(unsafe { sys::tidyDetectedXhtml(doc.doc) } != 0))
}

fn tidy_is_xml(cx: &mut Cx, args: &[Value]) -> R {
    let doc = initialized(cx, args)?;
    let xml = unsafe { sys::tidyDetectedGenericXml(doc.doc) };
    Ok(Value::Bool(xml != 0))
}

/// `php_tidy_create_node`
macro_rules! nodes {
    ($($name:ident: $call:ident;)*) => {$(
        fn $name(cx: &mut Cx, args: &[Value]) -> R {
            let doc = doc_arg(cx, args);
            let node = unsafe { sys::$call(doc.doc) };
            Ok(node_object(cx, &doc, node))
        }
    )*};
}

nodes! {
    tidy_get_root: tidyGetRoot;
    tidy_get_html: tidyGetHtml;
    tidy_get_head: tidyGetHead;
    tidy_get_body: tidyGetBody;
}

// --- tidyNode ----------------------------------------------------------------

/// `TIDY_FETCH_VALID_NODE`
fn node_arg(args: &[Value]) -> Result<Rc<Node>, Thrown> {
    validate(&object_handlers::object_of(&args[0]).expect("a tidyNode"))
}

fn has_children(_: &mut Cx, args: &[Value]) -> R {
    let node = node_arg(args)?;
    let child = unsafe { sys::tidyGetChild(node.node) };
    Ok(Value::Bool(!child.is_null()))
}

fn has_siblings(_: &mut Cx, args: &[Value]) -> R {
    let node = node_arg(args)?;
    let next = unsafe { sys::tidyGetNext(node.node) };
    Ok(Value::Bool(!next.is_null()))
}

/// The methods that ask for a type.
macro_rules! types {
    ($($name:ident: $($ty:ident)|*;)*) => {$(
        fn $name(_: &mut Cx, args: &[Value]) -> R {
            let ty = unsafe { sys::tidyNodeGetType(node_arg(args)?.node) };
            Ok(Value::Bool(matches!(ty, $(sys::$ty)|*)))
        }
    )*};
}

types! {
    is_comment: NODE_COMMENT;
    is_html: NODE_START | NODE_END | NODE_START_END;
    is_text: NODE_TEXT;
    is_jste: NODE_JSTE;
    is_asp: NODE_ASP;
    is_php: NODE_PHP;
}

/// The methods that return another node.
macro_rules! relatives {
    ($($name:ident: $call:ident;)*) => {$(
        fn $name(cx: &mut Cx, args: &[Value]) -> R {
            let node = node_arg(args)?;
            let other = unsafe { sys::$call(node.node) };
            Ok(node_object(cx, &node.doc, other))
        }
    )*};
}

relatives! {
    get_parent: tidyGetParent;
    get_previous_sibling: tidyGetPrev;
    get_next_sibling: tidyGetNext;
}

// --- registration ------------------------------------------------------------

type Func = fn(&mut Cx, &[Value]) -> R;

fn call(host: &mut dyn Host, name: &str, f: Func, args: &[Value]) -> R {
    let mut cx = Cx::new(host, name);
    let r = f(&mut cx, args);
    let v = cx.hold(r).unwrap_or(Value::Null);
    cx.finish(v)
}

macro_rules! functions {
    ($m:expr; $($f:ident)*) => {
        crate::register($m, &[$((stringify!($f), {
            fn f(host: &mut dyn Host, args: &[Value]) -> R {
                call(host, stringify!($f), $f, args)
            }
            f
        })),*]);
    };
}

/// The helpers the methods of the prelude call.
macro_rules! methods {
    ($m:expr; $($helper:literal $name:literal => $func:path,)*) => {
        crate::register_helpers($m, &[$(($helper, {
            fn f(host: &mut dyn Host, args: &[Value]) -> R {
                call(host, $name, $func, args)
            }
            f
        }, 1, None)),*]);
    };
}

pub(crate) fn register(m: &mut crate::Registry) {
    functions! { m;
        tidy_parse_string tidy_get_error_buffer tidy_get_output tidy_parse_file
        tidy_clean_repair tidy_repair_string tidy_repair_file tidy_diagnose
        tidy_get_release tidy_get_opt_doc tidy_get_config tidy_get_status
        tidy_get_html_ver tidy_is_xhtml tidy_is_xml tidy_error_count
        tidy_warning_count tidy_access_count tidy_config_count tidy_getopt
        tidy_get_root tidy_get_html tidy_get_head tidy_get_body
    }
    methods! { m;
        "__tidy____construct" "tidy::__construct" => construct,
        "__tidy__getopt" "tidy::getOpt" => tidy_getopt,
        "__tidy__cleanrepair" "tidy::cleanRepair" => tidy_clean_repair,
        "__tidy__parsefile" "tidy::parseFile" => parse_file,
        "__tidy__parsestring" "tidy::parseString" => parse_string,
        "__tidy__repairstring" "tidy::repairString" => tidy_repair_string,
        "__tidy__repairfile" "tidy::repairFile" => tidy_repair_file,
        "__tidy__diagnose" "tidy::diagnose" => tidy_diagnose,
        "__tidy__getrelease" "tidy::getRelease" => tidy_get_release,
        "__tidy__getconfig" "tidy::getConfig" => tidy_get_config,
        "__tidy__getstatus" "tidy::getStatus" => tidy_get_status,
        "__tidy__gethtmlver" "tidy::getHtmlVer" => tidy_get_html_ver,
        "__tidy__getoptdoc" "tidy::getOptDoc" => tidy_get_opt_doc,
        "__tidy__isxhtml" "tidy::isXhtml" => tidy_is_xhtml,
        "__tidy__isxml" "tidy::isXml" => tidy_is_xml,
        "__tidy__root" "tidy::root" => tidy_get_root,
        "__tidy__head" "tidy::head" => tidy_get_head,
        "__tidy__html" "tidy::html" => tidy_get_html,
        "__tidy__body" "tidy::body" => tidy_get_body,
        "__tidynode__haschildren" "tidyNode::hasChildren" => has_children,
        "__tidynode__hassiblings" "tidyNode::hasSiblings" => has_siblings,
        "__tidynode__iscomment" "tidyNode::isComment" => is_comment,
        "__tidynode__ishtml" "tidyNode::isHtml" => is_html,
        "__tidynode__istext" "tidyNode::isText" => is_text,
        "__tidynode__isjste" "tidyNode::isJste" => is_jste,
        "__tidynode__isasp" "tidyNode::isAsp" => is_asp,
        "__tidynode__isphp" "tidyNode::isPhp" => is_php,
        "__tidynode__getparent" "tidyNode::getParent" => get_parent,
        "__tidynode__getprevioussibling" "tidyNode::getPreviousSibling" => get_previous_sibling,
        "__tidynode__getnextsibling" "tidyNode::getNextSibling" => get_next_sibling,
    }
}

pub(crate) fn constants() -> Vec<(&'static str, Value)> {
    constants::CONSTANTS
        .iter()
        .map(|&(name, n)| (name, Value::Int(n)))
        .collect()
}

/// `tidyLibraryVersion()`
pub(crate) fn library_version() -> String {
    unsafe { String::from_utf8_lossy(c_bytes(sys::tidyLibraryVersion())).into_owned() }
}

/// `tidyReleaseDate()`
pub(crate) fn release_date() -> String {
    unsafe { String::from_utf8_lossy(c_bytes(sys::tidyReleaseDate())).into_owned() }
}
