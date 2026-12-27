//! The VM's side of the `Host` interface that builtins call back through.

use std::rc::Rc;

use rhp_builtins::main::streams::stream_errors::{Code, StreamError, NO_WRAPPER, OF_STREAM};
use rhp_builtins::zend::object_handlers::CastTarget;
use rhp_builtins::{self as builtins, Host};
use rhp_values::text::lossless;
use rhp_values::{
    ArrayKey, ClassId, ClassKind, ObjectHandle, PhpArray, PhpStr, Thrown, Value, Visibility,
};

use crate::calls::{is_engine_helper_name, user_visible_builtin};
use crate::classes::PropRes;
use crate::errors::is_docref_message;
use crate::streams::{res_id, MemMode, StreamState};
use crate::{classes, deref, Vm};

/// The global constants of one request (`EG(zend_constants)`): the
/// built-in ones in a table every request of the thread shares, and what
/// this request defined, replaced or removed, which is asked first.
pub(crate) struct Constants {
    builtin: Rc<builtins::ConstantTable>,
    /// Where in `values` its value is. `None`: a built-in constant this SAPI
    /// does not have.
    own: rustc_hash::FxHashMap<Vec<u8>, Option<u32>>,
    values: Vec<Value>,
    /// Goes up when the request takes the place of a built-in one, which a
    /// site may know ([`FoundConst`]).
    replaced: u32,
}

/// Where a fetch found its constant, which is never undefined again.
#[derive(Clone, Copy)]
pub(crate) enum FoundConst {
    /// Good while [`Constants::replaced`] is the same.
    Builtin(*const Value),
    Own(u32),
}

impl Constants {
    /// The running SAPI's built-in constants.
    pub(crate) fn new() -> Constants {
        Constants {
            builtin: builtins::constant_table(),
            own: Default::default(),
            values: Vec::new(),
            replaced: 0,
        }
    }

    /// (Out of line: two table lookups inlined into the instruction loop
    /// cost every other instruction 1-2%.)
    #[inline(never)]
    pub(crate) fn get(&self, key: &[u8]) -> Option<&Value> {
        match self.own.get(key) {
            Some(v) => v.map(|i| &self.values[i as usize]),
            None => self.builtin.get(key),
        }
    }

    #[inline(never)]
    pub(crate) fn find(&self, key: &[u8]) -> Option<FoundConst> {
        match self.own.get(key) {
            Some(v) => v.map(FoundConst::Own),
            None => self.builtin.get(key).map(|v| FoundConst::Builtin(v)),
        }
    }

    /// # Safety
    /// `at` is from [`Constants::find`], and nothing was `replaced` since.
    #[inline(always)]
    pub(crate) unsafe fn at(&self, at: FoundConst) -> &Value {
        match at {
            // SAFETY: the table is never written, and held.
            FoundConst::Builtin(v) => &*v,
            FoundConst::Own(i) => &self.values[i as usize],
        }
    }

    #[inline(always)]
    pub(crate) fn replaced(&self) -> u32 {
        self.replaced
    }

    #[inline]
    pub(crate) fn contains_key(&self, key: &[u8]) -> bool {
        self.get(key).is_some()
    }

    #[inline(never)]
    pub(crate) fn insert(&mut self, key: Vec<u8>, value: Value) {
        if let Some(Some(i)) = self.own.get(&key) {
            self.values[*i as usize] = value;
            return;
        }
        self.replaced += u32::from(self.builtin.contains_key(&key[..]));
        self.own.insert(key, Some(self.values.len() as u32));
        self.values.push(value);
    }

    pub(crate) fn remove(&mut self, key: &[u8]) {
        self.replaced += 1;
        if let Some(Some(i)) = self.own.insert(key.to_vec(), None) {
            self.values[i as usize] = Value::Null;
        }
    }
}

/// [`const_key`](builtins::zend::builtin_functions::const_key) without an
/// allocation for a short name: a constant fetch in a namespace asks for
/// the namespaced name first.
pub(crate) fn const_key_in<'a>(
    name: &'a [u8],
    buf: &'a mut [u8; 64],
) -> std::borrow::Cow<'a, [u8]> {
    let Some(ns) = name.iter().rposition(|&b| b == b'\\') else {
        return name.into();
    };
    if name.len() > buf.len() || name.contains(&0) {
        return builtins::zend::builtin_functions::const_key(name);
    }
    let key = &mut buf[..name.len()];
    key.copy_from_slice(name);
    key[..ns].make_ascii_lowercase();
    (&*key).into()
}

impl Vm {
    /// Whether a global constant is stored under `key`.
    #[inline]
    pub(crate) fn const_exists(&self, key: &[u8]) -> bool {
        self.constants.contains_key(key)
    }

    /// Store a global constant under `key`; the caller checked
    /// [`Vm::const_taken`].
    #[inline]
    pub(crate) fn const_insert(&mut self, key: Vec<u8>, value: Value) {
        self.constants.insert(key, value);
    }

    /// Whether a compiled property default satisfies `hit` (debug_zval_dump's
    /// interned / shadow-holder checks; a scan).
    fn is_prop_default(&self, hit: impl Fn(&Value) -> bool) -> bool {
        use rhp_bytecode::PropDefaultProto;
        self.decl_classes.iter().any(|d| {
            d.proto
                .props
                .iter()
                .any(|p| matches!(&p.default, PropDefaultProto::Const(v) if hit(v)))
        })
    }
}

impl Host for Vm {
    fn raise_diagnostic(&mut self, level: i64, msg: &[u8]) {
        // A builtin's `php_error_docref` ("func(): …") goes through
        // php_verror; engine and sapi errors do not, nor do the E_USER_*
        // messages trigger_error passes through as given.
        use builtins::{E_USER_DEPRECATED, E_USER_ERROR, E_USER_NOTICE, E_USER_WARNING};
        let user = E_USER_ERROR | E_USER_WARNING | E_USER_NOTICE | E_USER_DEPRECATED;
        if level & user != 0 || !is_docref_message(msg) {
            return self.raise_error(level, msg);
        }
        // php_verror: none while an out-of-memory error is pending.
        if self.mem.attention() {
            return;
        }
        let msg = self.docref_message(msg);
        self.raise_error(level, &msg);
    }

    fn fatal_error(&mut self, msg: &[u8]) -> Thrown {
        self.fatal_error_here(builtins::E_ERROR, msg)
    }

    fn fatal_error_after(&mut self, pending: Thrown, msg: &[u8]) -> Thrown {
        self.pending_throw = Some(pending);
        self.fatal_error(msg)
    }

    fn shadow_holders(&self, v: &Value) -> usize {
        match v {
            // The symbol table holds each global; a global-scope frame's slot
            // is the same variable.
            Value::Ref(r) => self
                .stack
                .iter()
                .chain(&self.finished_main)
                .filter(|f| f.global_scope)
                .flat_map(|f| f.regs.iter().take(f.proto.num_cvs as usize))
                .filter(|v| matches!(v, Value::Ref(c) if Rc::ptr_eq(c, r)))
                .count(),
            Value::Object(h) => {
                let cls = h.borrow().class;
                self.classes[cls as usize]
                    .enum_cases
                    .iter()
                    .any(|c| Rc::ptr_eq(c, h)) as usize
                    + usize::from(self.listed(h))
            }
            // A property default: the compiled class and the linked one.
            Value::Array(a) => self
                .is_prop_default(|d| matches!(d, Value::Array(d) if d.data_ptr() == a.data_ptr()))
                as usize,
            Value::Str(s) => {
                self.is_prop_default(|d| matches!(d, Value::Str(d) if d.ptr_eq(s))) as usize
            }
            _ => 0,
        }
    }

    fn is_interned_str(&self, s: &PhpStr) -> bool {
        // A literal is a string constant of a compiled function (php's
        // compiler interns the literal table). Rare (debug_zval_dump), so
        // a scan.
        let lit = |p: &rhp_bytecode::FunctionProto| {
            p.consts
                .iter()
                .any(|c| matches!(c, Value::Str(c) if c.ptr_eq(s)))
        };
        self.stack.iter().any(|f| lit(&f.proto))
            || self.functions.iter().any(|f| lit(&f.proto))
            || self.closures.iter().any(|f| lit(&f.proto))
            || self.decl_classes.iter().any(|d| {
                d.proto.methods.iter().any(|m| lit(&m.proto))
                    || d.proto.enum_cases.iter().any(|c| c.name.ptr_eq(s))
            })
            || self.is_prop_default(|d| matches!(d, Value::Str(d) if d.ptr_eq(s)))
    }

    fn take_pending_throw(&mut self) -> Option<Thrown> {
        self.pending_throw.take()
    }

    fn result_unused(&self) -> bool {
        // A prelude method that only returns what this builtin gives it.
        let forwarded = || {
            let top = self.stack.len() - 1;
            let f = &self.stack[top];
            matches!(
                f.proto.code.get(f.pc()),
                Some(rhp_bytecode::Instr::Ret { .. })
            ) && self.frame_at_discarded_call(top - 1)
                && !self.native_active_from(top - 1)
        };
        self.unused_call_depth == self.stack.len()
            || self.stack.len() > 1 && self.is_internal_frame(self.stack.len() - 1) && forwarded()
    }

    fn stream_error_context(&mut self) -> Option<Value> {
        self.error_context()
    }

    fn stream_error_wrapper(&mut self) -> Option<&'static str> {
        self.error_source(true).1
    }

    fn runs_stream_operation(&self, fname: &str) -> bool {
        self.runs_operation(fname)
    }

    fn defers_stream_errors(&self, fname: &str) -> bool {
        self.defers_errors(fname)
    }

    fn add_stream_error(&mut self, fname: &str, e: StreamError) -> Option<Result<(), Thrown>> {
        Some(rhp_builtins::main::streams::stream_errors::add(
            self, fname, e,
        ))
    }

    fn release_object(&mut self, obj: Value) {
        self.release_wrapper_object(obj);
    }

    fn docref_text(&mut self, msg: &[u8]) -> Vec<u8> {
        self.docref_message(msg).into_owned()
    }

    fn undefined_operand(&self, name: &[u8], idx: usize) -> bool {
        use rhp_bytecode::{CallFlags, Instr};
        let Some(top) = self.stack.len().checked_sub(1) else {
            return false;
        };
        let f = &self.stack[top];
        let call = f.pc().checked_sub(1).and_then(|at| f.proto.code.get(at));
        matches!(call, Some(Instr::Call { name: n, flags, .. })
            if flags.contains(CallFlags::INLINE)
                && f.proto.names[*n as usize].as_bytes().eq_ignore_ascii_case(name))
            && !self.native_active_from(top)
            && self.undefined_operand(top, idx)
    }

    fn is_stream_context(&self, v: &Value) -> bool {
        res_id(v).is_some_and(|id| self.stream_contexts.contains_key(&id))
    }

    fn docref_diagnostic(&mut self, level: i64, msg: &[u8]) -> Result<(), Thrown> {
        self.ob_diag(level, msg);
        match self.pending_throw.take() {
            Some(t) => Err(t),
            None => Ok(()),
        }
    }

    fn swap_include_docref(&mut self, name: Option<&'static str>) -> Option<&'static str> {
        std::mem::replace(&mut self.include_docref, name)
    }

    fn set_error_handler(&mut self, handler: Value, mask: i64) -> Value {
        let prev = match self.error_handlers.last() {
            Some((Value::Bool(false), _)) | None => Value::Null,
            Some((h, _)) => h.clone(),
        };
        self.error_handlers.push((handler, mask));
        prev
    }

    fn release_value(&mut self, v: Value) -> Result<(), Thrown> {
        if crate::dispatch::is_scalar(&v) || !self.release_pending() {
            return Ok(());
        }
        self.note_drop(&v);
        drop(v);
        if self.releases.any {
            self.collect_due()
        } else {
            Ok(())
        }
    }

    fn values_released(&mut self) {
        self.dtor_check |= self.release_pending();
    }

    fn restore_error_handler(&mut self) {
        if let Some((h, _)) = self.error_handlers.pop() {
            self.note_drop(&h);
        }
    }

    fn user_error_handler_mask(&self) -> i64 {
        match self.error_handlers.last() {
            Some((Value::Null | Value::Bool(false), _)) | None => 0,
            Some((_, mask)) => *mask,
        }
    }

    fn assign_ref(&mut self, r: &rhp_values::PhpRef, v: Value) -> Result<(), Thrown> {
        let strict = self.caller_strict_types();
        self.assign_to_ref(r, v, strict).map(|_| ())
    }

    fn ref_is_typed(&self, r: &rhp_values::PhpRef) -> bool {
        self.typed_refs.has(r)
    }

    fn add_ref_type_source(
        &mut self,
        r: &rhp_values::PhpRef,
        obj: &ObjectHandle,
        key: &rhp_values::PhpStr,
    ) {
        self.add_prop_ref_source(r, obj, key);
    }

    fn caller_strict_types(&self) -> bool {
        // The user code calling the builtin: a prelude wrapper is internal.
        self.stack
            .iter()
            .rev()
            .find(|f| !f.proto.is_internal())
            .is_some_and(|f| f.proto.strict_types)
    }

    fn gc_collect_cycles(&mut self) -> Result<i64, Thrown> {
        Vm::gc_collect_cycles(self)
    }

    fn chain_thrown(&mut self, thrown: Thrown, previous: Thrown) -> Thrown {
        match previous {
            Thrown::Error { .. } | Thrown::Object(_) => {
                // (php made the object of the one pending first)
                let previous = self.materialize(previous, None);
                let thrown = self.materialize(thrown, None);
                self.chain_previous(&thrown, previous);
                thrown
            }
            other => other,
        }
    }

    fn trace_replace_array(&mut self, thrown: &Thrown, data_ptr: usize, with: &Value) {
        let Thrown::Object(first) = thrown else {
            return;
        };
        let mut cur = Some(first.clone());
        let mut seen = 0;
        while let Some(h) = cur.take() {
            seen += 1;
            if seen > 64 {
                break;
            }
            let tkey = self.declared_prop_key(&h, b"trace");
            let pkey = self.declared_prop_key(&h, b"previous");
            let mut o = h.borrow_mut();
            if let Some(Value::Array(trace)) = o.props_mut().get_mut(&tkey) {
                let is_it = |v: &Value| matches!(v, Value::Array(a) if a.data_ptr() == data_ptr);
                let args_key = ArrayKey::Str("args".into());
                let frames: Vec<ArrayKey> = trace.iter().map(|(k, _)| k.clone()).collect();
                for fk in frames {
                    let hits: Vec<ArrayKey> = match trace.get(&fk) {
                        Some(Value::Array(f)) => match f.get(&args_key) {
                            Some(Value::Array(args)) => args
                                .iter()
                                .filter(|(_, v)| is_it(v))
                                .map(|(k, _)| k.clone())
                                .collect(),
                            _ => continue,
                        },
                        _ => continue,
                    };
                    for ak in hits {
                        if let Some(Value::Array(f)) = trace.get_mut(&fk) {
                            if let Some(Value::Array(args)) = f.get_mut(&args_key) {
                                if let Some(v) = args.get_mut(&ak) {
                                    *v = with.clone();
                                }
                            }
                        }
                    }
                }
            }
            cur = match o.props().get(&pkey) {
                Some(Value::Object(p)) => Some(p.clone()),
                _ => None,
            };
        }
    }

    fn magic_fetch(&self) -> builtins::MagicFetch {
        let (frame, mode) = self.magic_fetch;
        if frame + 1 == self.stack.len() {
            mode
        } else {
            builtins::MagicFetch::Read
        }
    }

    fn arg_uses_strict_types(&self) -> bool {
        let Some(top) = self.stack.len().checked_sub(1) else {
            return false;
        };
        let strict = |i: usize| !self.is_internal_frame(i) && self.stack[i].proto.strict_types;
        // The builtins frame `i` is running that php gives a frame.
        let builtins_from = |i: usize| {
            self.native_calls
                .iter()
                .rev()
                .filter(move |n| n.caller == i)
                .take_while(|n| !n.frameless_icall)
        };
        let builtin_from = |i: usize| builtins_from(i).next().is_some();
        // A running builtin is php's current frame: its caller is `top`, or
        // the builtin it is a callback of.
        if builtin_from(top) {
            return builtins_from(top).nth(1).is_none() && strict(top);
        }
        // Else `top` runs the handler and php asks its caller, which is weak
        // when it is a builtin (a callback) or there is none.
        top.checked_sub(1)
            .is_some_and(|below| !builtin_from(below) && strict(below))
    }

    fn last_error(&self) -> Option<(i64, Vec<u8>, Vec<u8>, i64)> {
        self.last_error.clone()
    }

    fn last_error_trace(&self) -> Option<Value> {
        self.last_fatal_trace.clone().map(Value::Array)
    }

    fn clear_last_error(&mut self) {
        self.last_fatal_trace = None;
        self.last_error = None;
    }

    fn compare_cx(&mut self) -> Option<&mut dyn rhp_values::ops::CompareCx> {
        Some(self)
    }

    fn write_out(&mut self, bytes: &[u8]) {
        self.output_write(bytes);
    }

    fn output_control(&mut self, call: builtins::ObCall) -> Result<Value, Thrown> {
        self.output_control_call(call)
    }

    fn class_name(&self, class_id: u32) -> Option<Vec<u8>> {
        self.classes
            .get(class_id as usize)
            .map(|c| c.name.as_bytes().to_vec())
    }

    fn class_parent_name(&self, class_id: u32) -> Option<Vec<u8>> {
        let parent = self.classes.get(class_id as usize)?.parent?;
        Some(self.classes[parent as usize].name.as_bytes().to_vec())
    }

    fn is_enum_class(&self, class_id: u32) -> bool {
        self.classes
            .get(class_id as usize)
            .is_some_and(|c| c.kind == ClassKind::Enum)
    }

    fn not_serializable(&self, class_id: u32) -> bool {
        self.classes
            .get(class_id as usize)
            .is_some_and(|c| c.flags.not_serializable)
    }

    fn object_handlers(
        &self,
        class_id: u32,
    ) -> Option<&'static builtins::zend::object_handlers::ObjectHandlers> {
        self.classes.get(class_id as usize)?.handlers
    }

    fn has_user_hooks(&self, class_id: u32) -> bool {
        self.user_hooks(class_id)
    }

    fn hooked_properties_for(
        &mut self,
        obj: &ObjectHandle,
        purpose: builtins::zend::object_handlers::PropPurpose,
    ) -> Result<Option<PhpArray>, Thrown> {
        use builtins::zend::object_handlers::PropPurpose as P;
        if purpose == P::Debug {
            let id = obj.borrow().id;
            if self.generators.contains_key(&id) {
                return Ok(Some(self.generator_debug_info(id)));
            }
        } else if obj.borrow().is_lazy() {
            return self.lazy_properties_for(obj, purpose);
        }
        self.hooked_view(obj, purpose)
    }

    fn lazy_props_object(&mut self, obj: &ObjectHandle) -> Result<ObjectHandle, Thrown> {
        Vm::lazy_props_object(self, obj)
    }

    fn std_cast_object(
        &mut self,
        obj: &ObjectHandle,
        target: CastTarget,
    ) -> Result<Option<Value>, Thrown> {
        self.std_cast(obj, target)
    }

    fn define_const(&mut self, name: &[u8], value: Value) -> bool {
        let key = builtins::zend::builtin_functions::const_key(name);
        if self.const_taken(&key) {
            return false;
        }
        self.constants.insert(key.into_owned(), value);
        self.note_user_const(name);
        true
    }

    fn user_constants(&self) -> Vec<(Vec<u8>, Value)> {
        self.user_const_order
            .iter()
            .filter_map(|n| {
                let v = self
                    .constants
                    .get(&builtins::zend::builtin_functions::const_key(n))?;
                Some((n.clone(), v.clone()))
            })
            .collect()
    }

    fn response(&mut self) -> Option<&mut builtins::main::sapi::Response> {
        Some(&mut self.sapi.response)
    }

    fn finish_response(&mut self) -> bool {
        Vm::finish_response(self)
    }

    fn worker_handle_request(&mut self, handler: &Value) -> Result<bool, Thrown> {
        Vm::worker_handle_request(self, handler)
    }

    fn log_message(&mut self, msg: &[u8]) {
        self.sapi.sapi.log_message(msg);
    }

    fn request_headers(&self) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.sapi
            .request
            .as_ref()
            .map(|r| r.headers.clone())
            .unwrap_or_default()
    }

    fn request_info(&self) -> Option<&builtins::main::sapi::RequestInfo> {
        self.sapi.request.as_ref()
    }

    fn body_state(&mut self) -> Option<&mut builtins::main::rfc1867::BodyState> {
        Some(&mut self.sapi.body)
    }

    fn get_const(&self, name: &[u8]) -> Option<Value> {
        self.constants
            .get(&builtins::zend::builtin_functions::const_key(name))
            .cloned()
            // zend_get_special_const: true/false/null in any case.
            .or_else(|| match name.to_ascii_lowercase().as_slice() {
                b"true" => Some(Value::Bool(true)),
                b"false" => Some(Value::Bool(false)),
                b"null" => Some(Value::Null),
                _ => None,
            })
    }

    fn const_fetch_deprecation(&mut self, name: &[u8]) -> Result<(), Thrown> {
        let key = builtins::zend::builtin_functions::const_key(name).into_owned();
        if let Some(msg) = self.internal_const_deprecation(&key) {
            self.diag(builtins::E_DEPRECATED, &msg)?;
        }
        if !self.const_attrs.is_empty() {
            self.deprecated_user_constant(&key)?;
        }
        Ok(())
    }

    fn register_autoloader(&mut self, callback: &Value, prepend: bool) -> Result<(), Thrown> {
        self.register_autoloader_value(callback, prepend)
    }

    fn unregister_autoloader(&mut self, callback: &Value) -> Result<bool, Thrown> {
        self.unregister_autoloader_value(callback)
    }

    fn autoload_functions(&self) -> Vec<Value> {
        self.autoload_function_values()
    }

    fn autoload_call(&mut self, name: &[u8]) -> Result<(), Thrown> {
        self.try_autoload(name).map(|_| ())
    }

    // --- stream layer: dispatch to the per-run wrapper registry ---------------

    fn stream_get_contents(&self, url: &[u8]) -> Option<Vec<u8>> {
        if builtins::main::streams::is_data_url(url) {
            return match builtins::main::streams::parse_data_url(url) {
                Ok((data, _)) => Some(data),
                Err(e) => {
                    if !e.is_empty() {
                        builtins::main::streams::note_wrapper_error(e);
                    }
                    None
                }
            };
        }
        if url.eq_ignore_ascii_case(b"php://input") {
            return Some(self.request_body());
        }
        if url.eq_ignore_ascii_case(b"php://stdin") {
            // A fresh php://stdin stream (a dup of fd 0) read to EOF.
            let fd = builtins::main::streams::plain_wrapper::dup_raw(0)?;
            return Some(builtins::main::streams::plain_wrapper::FdStream::new(fd).read_all(-1));
        }
        self.wrapper_for(url)?.get_contents(url)
    }

    fn stream_exists(&self, url: &[u8]) -> bool {
        self.wrapper_for(url)
            .map(|w| w.exists(url))
            .unwrap_or(false)
    }

    fn stream_include_contents(&self, url: &[u8]) -> Option<Vec<u8>> {
        Some(self.wrapper_for(url)?.include_contents(url)?.1)
    }

    fn stream_stat(&self, url: &[u8]) -> Option<builtins::StatInfo> {
        self.wrapper_for(url)?.stat(url)
    }

    fn stream_put_contents(&mut self, url: &[u8], data: &[u8]) -> Option<usize> {
        self.wrapper_for(url)?.put_contents(url, data)
    }

    fn stream_lstat(&self, url: &[u8]) -> Option<builtins::StatInfo> {
        self.wrapper_for(url)?.lstat(url)
    }

    fn stream_opendir(&self, url: &[u8]) -> Option<Vec<Vec<u8>>> {
        self.wrapper_for(url)?.opendir(url)
    }

    fn stream_wrapper(&self, scheme: &[u8]) -> Option<Rc<dyn builtins::StreamWrapper>> {
        self.wrappers.get(scheme).cloned()
    }

    fn stream_wrapper_schemes(&self) -> Vec<Vec<u8>> {
        // php's registration order (openssl's, zlib's, bz2's, standard's,
        // phar's, zip's MINIT); `php://`, data: and http(s):// are handled
        // outside the map.
        const ORDER: &[&[u8]] = &[
            b"https",
            b"ftps",
            b"compress.zlib",
            b"compress.bzip2",
            b"php",
            b"file",
            b"glob",
            b"data",
            b"http",
            b"ftp",
            b"phar",
            b"zip",
        ];
        let builtin = |s: &[u8]| outside_map_wrapper(s) && !self.wrappers_off.contains_key(s);
        let user = |s: &[u8]| self.user_wrappers.iter().any(|(u, _)| u == s);
        let mut v: Vec<Vec<u8>> = ORDER
            .iter()
            .filter(|s| builtin(s) || (self.wrappers.contains_key(**s) && !user(s)))
            .map(|s| s.to_vec())
            .collect();
        let mut rest: Vec<Vec<u8>> = self
            .wrappers
            .keys()
            .filter(|k| !ORDER.contains(&k.as_slice()) && !user(k))
            .cloned()
            .collect();
        rest.sort();
        v.extend(rest);
        // user wrappers last, in registration order (php's hash order)
        v.extend(self.user_wrappers.iter().map(|(u, _)| u.clone()));
        v
    }

    fn has_user_wrappers(&self) -> bool {
        !self.user_wrappers.is_empty()
    }

    fn user_wrapper(
        &self,
        protocol: &[u8],
    ) -> Option<Rc<builtins::main::streams::userspace::UserWrapper>> {
        self.host_user_wrapper(protocol)
    }

    fn register_stream_wrapper(
        &mut self,
        protocol: &[u8],
        w: Rc<builtins::main::streams::userspace::UserWrapper>,
    ) -> bool {
        self.host_register_wrapper(protocol, w)
    }

    fn user_stream_insert(
        &mut self,
        s: Box<builtins::main::streams::userspace::UserStream>,
        ctx: Option<Value>,
    ) -> Value {
        self.host_user_stream_insert(s, ctx)
    }

    fn user_stream_take(
        &mut self,
        res: &Value,
    ) -> Option<Box<builtins::main::streams::userspace::UserStream>> {
        self.host_user_stream_take(res)
    }

    fn stream_must_not_close(&self, res: &Value) -> bool {
        res_id(res)
            .and_then(|id| self.streams.record(id))
            .is_some_and(|r| r.no_fclose)
    }

    fn stream_no_fclose(&mut self, res: &Value, on: bool) -> bool {
        match res_id(res).and_then(|id| self.streams.record_mut(id)) {
            Some(r) => std::mem::replace(&mut r.no_fclose, on),
            None => false,
        }
    }

    fn user_stream_put(
        &mut self,
        res: &Value,
        s: Box<builtins::main::streams::userspace::UserStream>,
    ) {
        self.host_user_stream_put(res, s)
    }

    fn stream_wrapper_unregister(&mut self, scheme: &[u8]) -> bool {
        if let Some(w) = self.wrappers.remove(scheme) {
            if let Some(i) = self.user_wrappers.iter().position(|(u, _)| u == scheme) {
                self.user_wrappers.remove(i);
                return true;
            }
            // the original stays the one restore brings back
            self.wrappers_off.entry(scheme.to_vec()).or_insert(Some(w));
            return true;
        }
        if outside_map_wrapper(scheme) && !self.wrappers_off.contains_key(scheme) {
            self.wrappers_off.insert(scheme.to_vec(), None);
            return true;
        }
        false
    }

    fn stream_wrapper_restore(&mut self, scheme: &[u8]) -> builtins::WrapperRestore {
        match self.wrappers_off.remove(scheme) {
            Some(w) => {
                if let Some(i) = self.user_wrappers.iter().position(|(u, _)| u == scheme) {
                    self.user_wrappers.remove(i);
                    self.wrappers.remove(scheme);
                }
                if let Some(w) = w {
                    self.wrappers.insert(scheme.to_vec(), w);
                }
                builtins::WrapperRestore::Restored
            }
            None if self.wrappers.contains_key(scheme) || outside_map_wrapper(scheme) => {
                builtins::WrapperRestore::Unchanged
            }
            None => builtins::WrapperRestore::NeverExisted,
        }
    }

    #[allow(clippy::type_complexity)]
    fn call_stack(&self) -> Vec<(Vec<u8>, Option<Vec<u8>>, Vec<u8>, u32, Option<Value>)> {
        // Innermost frame first. Each entry pairs the frame's function with the
        // CALL site (the caller frame's current file/line), matching php.
        let mut out = Vec::new();
        for i in (1..self.stack.len()).rev() {
            let f = &self.stack[i];
            let func = f.proto.name.as_bytes().to_vec();
            let class = f
                .defining_class
                .map(|c| self.class(c).name.as_bytes().to_vec());
            let this = self.current_this(i).map(Value::Object);
            let caller = i - 1;
            let file = self.stack[caller].proto.debug.file.as_bytes().to_vec();
            let line = self.current_line(caller);
            out.push((func, class, file, line, this));
        }
        out
    }

    fn create_stream_context(&mut self, options: Value) -> Value {
        let id = self.next_resource_id;
        self.next_resource_id += 1;
        self.stream_contexts.insert(id, options);
        self.watch_context(id);
        self.listed_resource(id, "stream-context")
    }

    fn stream_context_options(&self, ctx: &Value) -> Value {
        if let Value::Resource(r) = ctx {
            // A stream stands for its context.
            let id = self.streams.context_of(r.id);
            if let Some(opts) = self.stream_contexts.get(&id) {
                return opts.clone();
            }
        }
        Value::Null
    }

    fn stream_context_set_option(
        &mut self,
        ctx: &Value,
        wrapper: &[u8],
        option: &[u8],
        value: Value,
    ) {
        let Value::Resource(r) = ctx else { return };
        self.values_released();
        let id = self.streams.context_of(r.id);
        let entry = self
            .stream_contexts
            .entry(id)
            .or_insert_with(|| Value::Array(PhpArray::new()));
        if !matches!(entry, Value::Array(_)) {
            *entry = Value::Array(PhpArray::new());
        }
        if let Value::Array(outer) = entry {
            let wk = ArrayKey::from_bytes(wrapper);
            let mut inner = match outer.get(&wk) {
                Some(Value::Array(a)) => a.clone(),
                _ => PhpArray::new(),
            };
            inner.insert(ArrayKey::from_bytes(option), value);
            outer.insert(wk, Value::Array(inner));
        }
        self.watch_context(id);
    }

    fn current_arg_count(&self) -> Option<i64> {
        self.caller_function_frame().map(|f| f.argc as i64)
    }
    fn current_args(&self) -> Option<Vec<Value>> {
        let f = self.caller_function_frame()?;
        let mut out = Vec::with_capacity(f.argc as usize);
        for p in &f.proto.params {
            if out.len() == f.argc as usize {
                break;
            }
            if !p.variadic {
                out.push(deref(&f.regs[p.cv as usize]));
            } else if let Some(a) = f.collected(p.cv) {
                // The variadic array's positional entries (named extras
                // are not counted).
                for (k, v) in a.iter() {
                    if matches!(k, rhp_values::ArrayKey::Int(_)) {
                        out.push(deref(v));
                    }
                }
            }
        }
        out.extend(f.extra_args().iter().cloned());
        Some(out)
    }

    fn running_main_path(&self) -> Option<Vec<u8>> {
        self.main_script_path.clone()
    }

    fn cli_argv(&self) -> Option<Vec<Vec<u8>>> {
        Some(self.argv.clone())
    }

    fn executing_file(&self) -> Option<Vec<u8>> {
        // The innermost user-code frame.
        (0..self.stack.len())
            .rev()
            .find(|&i| !self.is_internal_frame(i))
            .map(|i| self.stack[i].proto.debug.file.as_bytes().to_vec())
            .or_else(|| self.main_script_path.clone())
    }

    fn shell_eval(&mut self, code: &[u8], name: &str) {
        self.shell_eval_code(code, name);
    }

    fn exit_status(&self) -> i32 {
        self.sapi.exit_status
    }

    fn set_exit_status(&mut self, status: i32) {
        self.sapi.exit_status = status;
    }

    fn global_var(&mut self, name: &[u8]) -> Option<Value> {
        let v = match self.globals.get(name) {
            Some(c) => crate::deref(&c.borrow()),
            None => self.jit_globals.get(name).cloned()?,
        };
        (!matches!(v, Value::Null)).then_some(v)
    }

    fn exception_error(&mut self, thrown: Thrown, level: i64) -> Option<Thrown> {
        let label = if level == builtins::E_WARNING {
            "Warning"
        } else {
            "Fatal error"
        };
        self.report_uncaught_as(thrown, level, label)
    }

    fn executing_line(&self) -> u32 {
        (0..self.stack.len())
            .rev()
            .find(|&i| !self.is_internal_frame(i))
            .map_or(0, |i| self.current_line(i))
    }

    fn stream_open(&mut self, path: &[u8], mode: &[u8]) -> Option<Value> {
        self.stream_open_ctx(path, mode, &Value::Null)
    }

    fn stream_open_tmpfile(&mut self) -> Option<Value> {
        self.open_tmpfile_stream()
    }

    fn stream_attach_context(&mut self, stream: &Value, ctx: &Value) {
        self.attach_context(stream, ctx);
    }

    fn stream_set_open_options(&mut self, options: i64) -> i64 {
        std::mem::replace(&mut self.open_options, options)
    }

    fn stream_open_wrapper(&mut self, path: &[u8], mode: &[u8], ctx: &Value) -> Option<Value> {
        let options = std::mem::take(&mut self.open_options);
        if !self.user_wrappers.is_empty() {
            if let Some((w, p)) = builtins::main::streams::userspace::locate(self, path) {
                return self.open_user_stream(&w, path, &p, mode, options, ctx);
            }
        }
        let writable = mode
            .iter()
            .any(|&b| matches!(b, b'w' | b'a' | b'x' | b'c' | b'+'));
        let append = mode.first() == Some(&b'a');
        if path.eq_ignore_ascii_case(b"php://output") {
            let s = builtins::output_stream(path);
            let v = self.make_stream(StreamState::Ops(Box::new(s)), "stream");
            if let Some(s) = res_id(&v).and_then(|id| self.streams.record_mut(id)) {
                s.output = true;
            }
            return Some(v);
        }
        // (php_stream_url_wrap_php compares without case)
        let php = if builtins::main::streams::is_php_url(path) {
            path.to_ascii_lowercase()
        } else {
            Vec::new()
        };
        let std_fd = match &php[..] {
            b"php://stdin" => Some(0),
            // Where descriptors 1 and 2 belong to a host, writes to them
            // go through its SAPI.
            b"php://stdout" if self.sapi.sapi.owns_std_fds() => Some(1),
            b"php://stderr" if self.sapi.sapi.owns_std_fds() => Some(2),
            _ => None,
        };
        if let Some(fd) = std_fd {
            // php opens it on a dup(): its own buffer, and open for as long
            // as the stream is, whatever becomes of the descriptor.
            let fd = builtins::main::streams::plain_wrapper::dup_raw(fd)?;
            return Some(self.php_fd_stream(fd, path, mode));
        }
        let state = if php == b"php://stdout" {
            StreamState::Stdout
        } else if php == b"php://stderr" {
            StreamState::Stderr
        } else if php == b"php://input" {
            // php-cli has no request body stream until the first open
            // creates an empty php://temp (a temp and a memory stream).
            if !std::mem::replace(&mut self.input_body, true)
                && builtins::main::sapi::sapi_name() == "cli"
            {
                self.next_resource_id += 2;
            }
            // The request body: a read-only buffer, re-readable per open.
            let v = self.make_stream(
                StreamState::Mem {
                    buf: self.request_body(),
                    pos: 0,
                    skew: 0,
                    eof: false,
                    temp: None,
                    mode: MemMode::ReadOnly,
                },
                "stream",
            );
            if let Some(s) = res_id(&v).and_then(|id| self.streams.record_mut(id)) {
                s.input = Some(path.to_vec());
            }
            return Some(v);
        } else if php == b"php://memory" || php.starts_with(b"php://temp") {
            let temp = php.starts_with(b"php://temp").then(|| path.to_vec());
            let is_temp = temp.is_some();
            if is_temp && crate::streams::temp_max_memory(path) < 0 {
                // zend_argument_value_error(2)
                let func = match self.include_docref {
                    Some(_) => "main",
                    None => self.native_calls.last().map_or("fopen", |n| n.name),
                };
                let param = rhp_bytecode::signatures::function(func.as_bytes())
                    .and_then(|s| s.params.get(1))
                    .map_or(String::new(), |p| format!(" (${})", p.name));
                self.set_pending_throw(Thrown::error(
                    "ValueError",
                    format!("{func}(): Argument #2{param} must be greater than or equal to 0"),
                ));
                return None;
            }
            // php_stream_mode_from_str: any "a" appends, else any "w" / "+"
            // is read/write, else read-only.
            let mem_mode = if mode.contains(&b'a') {
                MemMode::Append
            } else if mode.iter().any(|&c| c == b'w' || c == b'+') {
                MemMode::ReadWrite
            } else {
                MemMode::ReadOnly
            };
            let v = self.make_stream(
                StreamState::Mem {
                    buf: Vec::new(),
                    pos: 0,
                    skew: 0,
                    eof: false,
                    temp,
                    mode: mem_mode,
                },
                "stream",
            );
            if is_temp {
                // A temp stream wraps an inner memory stream, allocated right
                // after it (a second resource id).
                self.next_resource_id += 1;
            }
            return Some(v);
        } else if php.starts_with(b"php://fd/") {
            // php_stream_url_wrap_php's fd/: a dup() of the descriptor
            let fd = builtins::main::streams::plain_wrapper::open_php_fd(&path[9..])?;
            return Some(self.php_fd_stream(fd, path, mode));
        } else if php.starts_with(b"php://filter/") {
            return self.open_php_filter(&path[6..], mode, options, ctx);
        } else if !php.is_empty() {
            return None; // other php:// streams unsupported
        } else if builtins::main::streams::is_data_url(path) {
            // php_stream_url_wrap_rfc2397: a TEMP stream over a MEMORY one
            let (data, meta) = match builtins::main::streams::parse_data_url(path) {
                Ok(v) => v,
                Err(e) => {
                    if !e.is_empty() {
                        builtins::main::streams::note_wrapper_error(e);
                    }
                    return None;
                }
            };
            let readonly = mode.first() == Some(&b'r') && mode.get(1) != Some(&b'+');
            let v = self.make_stream(
                StreamState::Mem {
                    buf: data,
                    pos: 0,
                    skew: 0,
                    eof: false,
                    temp: Some(path.to_vec()),
                    mode: if readonly {
                        MemMode::ReadOnly
                    } else {
                        MemMode::ReadWrite
                    },
                },
                "stream",
            );
            self.next_resource_id += 1;
            if let Some(s) = res_id(&v).and_then(|id| self.streams.record_mut(id)) {
                s.data_url = Some((Value::Array(meta), mode.to_vec(), path.to_vec()));
            }
            return Some(v);
        } else if builtins::main::streams::split_scheme(path).0 == b"file" {
            // Plain local file: a real descriptor (seek/tell/flock/ftruncate).
            StreamState::File(Box::new(builtins::main::streams::LocalFile::open(
                path, mode,
            )?))
        } else if let Some(opened) = {
            self.open_options = options;
            let opened = self.open_wrapper_stream(path, mode, ctx);
            self.open_options = 0;
            opened
        } {
            return opened;
        } else if writable {
            let origin = (path.to_vec(), mode.to_vec());
            let buf = if append {
                self.wrapper_for(path)
                    .and_then(|w| w.get_contents(path))
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let v = self.make_stream(
                StreamState::FileWrite {
                    buf,
                    url: path.to_vec(),
                },
                "stream",
            );
            if let Some(s) = res_id(&v).and_then(|id| self.streams.record_mut(id)) {
                s.origin = Some(origin);
            }
            return Some(v);
        } else {
            let data = self.wrapper_for(path).and_then(|w| w.get_contents(path))?;
            let v = self.make_stream(
                StreamState::Mem {
                    buf: data,
                    pos: 0,
                    skew: 0,
                    eof: false,
                    temp: None,
                    mode: MemMode::ReadWrite,
                },
                "stream",
            );
            if let Some(s) = res_id(&v).and_then(|id| self.streams.record_mut(id)) {
                s.origin = Some((path.to_vec(), mode.to_vec()));
            }
            return Some(v);
        };
        let res = self.make_stream(state, "stream");
        if let Some(s) = res_id(&res).and_then(|id| self.streams.record_mut(id)) {
            s.mode = Some(mode.to_vec());
        }
        Some(res)
    }

    fn stream_is_open(&self, res: &Value) -> bool {
        res_id(res).is_some_and(|id| self.streams.contains_key(&id))
    }

    fn stream_from_ops(&mut self, s: builtins::main::streams::ops::OpsStream) -> Option<Value> {
        Some(self.make_stream(StreamState::Ops(Box::new(s)), "stream"))
    }

    fn stream_ops_error(&self, res: &Value) -> Option<i64> {
        match self.streams.get(&res_id(res)?)? {
            StreamState::Ops(s) => s.error(),
            _ => None,
        }
    }

    fn stream_filtered(&self, res: &Value, write: bool) -> bool {
        res_id(res).is_some_and(|id| self.has_filters_on(id, write))
    }

    fn stream_seek_refused(&self) -> bool {
        self.streams.seek_refused
    }

    fn stream_locked(&self, res: &Value) -> Value {
        match res_id(res).and_then(|id| self.streams.get(&id)) {
            Some(StreamState::Ops(s)) => match s.inner() {
                Some(inner) => self.stream_locked(inner),
                None => res.clone(),
            },
            _ => res.clone(),
        }
    }

    fn stream_filter_add(
        &mut self,
        res: &Value,
        filter: builtins::main::streams::filter::Filter,
        write: bool,
        append: bool,
        register: bool,
    ) -> Option<Value> {
        self.host_stream_filter_add(res, filter, write, append, register)
    }

    fn stream_filter_remove(&mut self, filter: &Value) -> Result<bool, Thrown> {
        self.host_stream_filter_remove(filter)
    }

    fn stream_note_line_read(&mut self, res: &Value, done: bool) {
        let Some(rec) = res_id(res).and_then(|id| self.streams.record_mut(id)) else {
            return;
        };
        if done {
            rec.extend_mem_line_read();
        } else {
            rec.note_mem_line_read();
        }
    }

    fn stream_get_record(
        &mut self,
        res: &Value,
        maxlen: usize,
        delim: &[u8],
    ) -> Option<Option<Vec<u8>>> {
        if let Some(r) = self.with_user_plain(res, |s, vm| s.get_record(vm, maxlen, delim)) {
            return Some(r);
        }
        let id = res_id(res)?;
        if self.user_layered(res) && !self.layer_reads(id) {
            return self.with_user(res, |s, vm| s.get_record(vm, maxlen, delim));
        }
        if !self.layer_reads(id) {
            return None;
        }
        Some(self.get_record_layered(id, maxlen, delim))
    }

    fn global_slots(&self, cell: &Rc<std::cell::RefCell<Value>>) -> usize {
        self.stack
            .iter()
            .filter(|f| f.global_scope)
            .flat_map(|f| &f.regs[..f.proto.num_cvs as usize])
            .filter(|v| matches!(v, Value::Ref(c) if Rc::ptr_eq(c, cell)))
            .count()
    }

    fn active_function_name(&self) -> String {
        self.docref_function()
    }

    fn set_pending_throw(&mut self, t: Thrown) {
        // an Error a builtin raised gets its object (and trace) now
        let t = match t {
            e @ Thrown::Error { .. } => self.materialize(e, None),
            t => t,
        };
        match self.pending_throw.take() {
            Some(prev) => {
                let t = self.chain_thrown(t, prev);
                self.pending_throw = Some(t);
            }
            None => self.pending_throw = Some(t),
        }
    }

    fn unclean_shutdown(&self) -> bool {
        self.unclean_shutdown
    }

    fn has_pending_throw(&self) -> bool {
        self.pending_throw.is_some()
    }

    fn object_prop_exists_as(&self, obj: &Value, name: &[u8]) -> bool {
        let Value::Object(h) = deref(obj) else {
            return false;
        };
        let b = h.borrow();
        let name = PhpStr::from_bytes(name);
        match classes::resolve_prop(&self.classes, b.class, Some(b.class), &name) {
            PropRes::Slot(k) => b
                .props()
                .get(&k)
                .is_some_and(|v| !matches!(v, Value::Undef)),
            PropRes::Dynamic => b.props().contains_key(&name),
            PropRes::Denied(_) => false,
        }
    }

    fn stream_mode(&self, res: &Value) -> Option<Vec<u8>> {
        let id = res_id(res)?;
        let rec = self.streams.record(id)?;
        if let Some(m) = rec.mode.as_ref().or(rec.origin.as_ref().map(|(_, m)| m)) {
            return Some(m.clone());
        }
        // Memory / temp streams (returned before the mode is recorded).
        match self.streams.get(&id)? {
            StreamState::Ops(s) => Some(s.mode.clone()),
            StreamState::User(Some(s)) => Some(s.mode.clone()),
            StreamState::Mem { mode, .. } => Some(
                match mode {
                    MemMode::ReadOnly => &b"rb"[..],
                    MemMode::Append => b"a+b",
                    MemMode::ReadWrite => b"w+b",
                }
                .to_vec(),
            ),
            _ => None,
        }
    }

    fn stream_write(&mut self, res: &Value, data: &[u8]) -> Option<usize> {
        if let Some(n) = self.with_user_plain(res, |s, vm| s.write(vm, data)) {
            return (n >= 0).then_some(n as usize);
        }
        self.stream_write_filtered(res, data)
    }

    fn stream_read(&mut self, res: &Value, len: i64) -> Option<Vec<u8>> {
        if let Some(r) = self.with_user_plain(res, |s, vm| {
            if len < 0 {
                Some(s.copy_to_mem(vm, None).unwrap_or_default())
            } else {
                s.read(vm, len as usize)
            }
        }) {
            return r;
        }
        self.stream_read_filtered(res, len)
    }

    fn stream_gets(&mut self, res: &Value) -> Option<Vec<u8>> {
        if let Some(r) = self.with_user_plain(res, |s, vm| s.get_line(vm, None)) {
            return r;
        }
        let r = self.stream_gets_impl(res, None);
        self.deliver_stream_events(res);
        r
    }

    fn stream_gets_max(&mut self, res: &Value, max: usize) -> Option<Vec<u8>> {
        if let Some(r) = self.with_user_plain(res, |s, vm| s.get_line(vm, Some(max + 1))) {
            return r;
        }
        let r = self.stream_gets_impl(res, Some(max));
        self.deliver_stream_events(res);
        r
    }

    fn stream_eof(&mut self, res: &Value) -> bool {
        match self.user_layered(res).then(|| self.layer_eof(res)) {
            Some(Some(eof)) => return eof,
            _ => {
                if let Some(r) = self.with_user_free(res, |s, vm| s.stream_eof(vm)) {
                    return r;
                }
            }
        }
        self.stream_eof_filtered(res)
    }

    fn backtrace(
        &mut self,
        provide_object: bool,
        ignore_args: bool,
        limit: usize,
    ) -> Option<Value> {
        // Leave out the running debug_backtrace()/debug_print_backtrace().
        let skip = self
            .native_calls
            .last()
            .is_some_and(|n| n.caller + 1 == self.stack.len());
        Some(Value::Array(self.build_trace_skip(
            provide_object,
            ignore_args,
            skip,
            limit,
        )))
    }

    fn set_exception_handler(&mut self, handler: Value) -> Value {
        let prev = self
            .exception_handlers
            .last()
            .cloned()
            .unwrap_or(Value::Null);
        self.exception_handlers.push(handler);
        prev
    }

    fn restore_exception_handler(&mut self) {
        if let Some(h) = self.exception_handlers.pop() {
            self.note_drop(&h);
        }
    }

    fn register_shutdown_function(
        &mut self,
        callback: Value,
        args: Vec<Value>,
    ) -> Result<(), Thrown> {
        // php keeps the checked callable's fcc: a method keeps the `$this` and
        // the class (`self::m`, a private one) it has in the registering frame.
        let callback = match (&callback, self.resolve_callable(&callback)) {
            (Value::Str(_) | Value::Array(_), Ok(crate::calls::Callee::Method(_, this, _))) => {
                let (scope, called, _) = self.callable_scope();
                Value::Closure(Rc::new(rhp_values::ClosureData {
                    fnidx: u32::MAX,
                    captures: Vec::new(),
                    bound_this: this,
                    bound_class: scope,
                    bound_static: called,
                    wrapped: Some(Box::new(callback.clone())),
                    // Not an object php makes: no handle.
                    id: 0,
                    statics: Default::default(),
                    weakly_referenced: Default::default(),
                    gc_buffered: Default::default(),
                }))
            }
            _ => callback,
        };
        self.shutdown_functions.push((callback, args));
        Ok(())
    }

    fn register_named_shutdown(&mut self, name: &[u8], callback: Value) -> bool {
        match self.shutdown_names.iter().find(|(n, _)| n == name) {
            Some(&(_, i)) => self.shutdown_functions[i] = (callback, Vec::new()),
            None => {
                self.shutdown_names
                    .push((name.to_vec(), self.shutdown_functions.len()));
                self.shutdown_functions.push((callback, Vec::new()));
            }
        }
        true
    }

    fn remove_named_shutdown(&mut self, name: &[u8]) {
        let Some(pos) = self.shutdown_names.iter().position(|(n, _)| n == name) else {
            return;
        };
        let (_, i) = self.shutdown_names.remove(pos);
        self.shutdown_functions.remove(i);
        for (_, j) in &mut self.shutdown_names {
            if *j > i {
                *j -= 1;
            }
        }
    }

    fn set_global_ref(&mut self, name: &[u8], cell: rhp_values::PhpRef, delete: bool) {
        if delete {
            self.globals.shift_remove(name);
        }
        self.jit_globals.remove(name);
        self.rebind_global(name, cell.clone());
        for f in self.stack.iter_mut() {
            let sg = f
                .proto
                .superglobals
                .iter()
                .find(|(_, n)| n.as_bytes() == name);
            if let Some(&(cv, _)) = sg {
                f.regs[cv as usize] = Value::Ref(cell.clone());
            }
        }
        self.ref_globals.insert(name.to_vec());
        self.dtor_check = true;
    }

    fn delete_global(&mut self, name: &[u8]) {
        if self.globals.contains_key(name) {
            self.unset_superglobal(name);
        }
    }

    fn set_module_const(&mut self, name: &[u8], value: Value) {
        self.constants.insert(name.to_vec(), value);
    }

    fn stream_from_fd(&mut self, fd: std::os::fd::OwnedFd) -> Option<Value> {
        let st = StreamState::Fd(builtins::main::streams::plain_wrapper::FdStream::new(fd));
        Some(self.make_stream(st, "stream"))
    }

    fn stream_push_back(&mut self, res: &Value, data: &[u8]) -> bool {
        self.stream_push_back_filtered(res, data)
    }

    fn stream_set_mode(&mut self, res: &Value, mode: &[u8]) {
        if let Some(s) = res_id(res).and_then(|id| self.streams.record_mut(id)) {
            s.mode = Some(mode.to_vec());
        }
    }

    fn stream_from_socket(
        &mut self,
        fd: std::os::fd::OwnedFd,
        info: builtins::main::streams::plain_wrapper::SockInfo,
    ) -> Option<Value> {
        let blocked = info.blocked;
        let ty = if info.persistent {
            "persistent stream"
        } else {
            "stream"
        };
        let st =
            StreamState::Fd(builtins::main::streams::plain_wrapper::FdStream::new_socket(fd, info));
        let v = self.make_stream(st, ty);
        if !blocked {
            if let Some(s) = res_id(&v).and_then(|id| self.streams.record_mut(id)) {
                s.nonblocking = true;
            }
        }
        Some(v)
    }

    fn stream_sock_info(
        &self,
        res: &Value,
    ) -> Option<builtins::main::streams::plain_wrapper::SockInfo> {
        match self.streams.get(&res_id(res)?)? {
            StreamState::Fd(f) => f.sock().cloned(),
            _ => None,
        }
    }

    fn stream_fd_mut(
        &mut self,
        res: &Value,
    ) -> Option<&mut builtins::main::streams::plain_wrapper::FdStream> {
        let id = res_id(res)?;
        if let StreamState::Stdin = self.streams.get(&id)? {
            return self.stdin_stream();
        }
        match self.streams.get_mut(&id)? {
            StreamState::Fd(f) => Some(f),
            _ => None,
        }
    }

    fn stream_insert_fd(
        &mut self,
        mut stream: builtins::main::streams::plain_wrapper::FdStream,
        ctx: Option<Value>,
    ) -> Option<Value> {
        let (blocked, persistent) = stream
            .sock()
            .map_or((true, false), |s| (s.blocked, s.persistent));
        // A callback of its TLS handshake was given this stream's resource.
        if let Some(res) = stream.take_tls_resource() {
            if let Some(slot) = self.stream_fd_mut(&res) {
                *slot = stream;
                if let Some(s) = res_id(&res).and_then(|id| self.streams.record_mut(id)) {
                    s.nonblocking = !blocked;
                }
                return Some(res);
            }
        }
        let ty = if persistent {
            "persistent stream"
        } else {
            "stream"
        };
        let v = self.make_stream(StreamState::Fd(stream), ty);
        if let Some(id) = res_id(&v) {
            if let Some(s) = self.streams.record_mut(id) {
                s.nonblocking = !blocked;
            }
            if let Some(ctx) = ctx {
                if let Some(c) = res_id(&ctx) {
                    self.streams.set_context(id, c, Some(ctx));
                }
            }
        }
        Some(v)
    }

    fn stream_context_notifier(&self, ctx: &Value) -> Option<Value> {
        let id = res_id(ctx)?;
        let id = self.streams.context_of(id);
        self.stream_notifiers.get(&id).cloned()
    }

    fn set_stream_context_notifier(&mut self, ctx: &Value, cb: Option<Value>) {
        let Some(id) = res_id(ctx) else { return };
        self.values_released();
        let id = self.streams.context_of(id);
        match cb {
            Some(cb) => {
                self.stream_notifiers.insert(id, cb);
                self.watch_context(id);
            }
            None => {
                self.stream_notifiers.remove(&id);
            }
        }
    }

    fn resolve_stream_context(&mut self, res: &Value) -> Option<Value> {
        let id = res_id(res)?;
        if self.stream_contexts.contains_key(&id) {
            return Some(self.listed_resource(id, "stream-context"));
        }
        if !self.streams.contains_key(&id) {
            return None;
        }
        if let Some(c) = self.streams.record(id).and_then(|s| s.ctx) {
            return Some(self.listed_resource(c, "stream-context"));
        }
        // php_stream_context_alloc, attached to the stream
        let c = self.create_stream_context(Value::Array(PhpArray::new()));
        self.streams.set_context(id, res_id(&c)?, None);
        Some(c)
    }

    fn stream_context_of(&self, res: &Value) -> Option<Value> {
        // (A stream's context is listed by get_resources() while the stream
        // is open.)
        let id = self.streams.record(res_id(res)?)?.ctx?;
        Some(Value::Resource(Rc::new(rhp_values::ResourceData {
            id,
            type_name: "stream-context",
        })))
    }

    fn set_local_var(&mut self, name: &[u8], value: Value) -> bool {
        // zend_set_local_var_str: the innermost user code frame.
        let Some(top) = (0..self.stack.len())
            .rev()
            .find(|&i| !self.is_internal_frame(i))
        else {
            return false;
        };
        if self.stack[top].global_scope || self.stack[top].include_caller().is_some() {
            match self.var_var_slot(top, name) {
                Ok(cv) => self.stack[top].regs[cv as usize] = value,
                Err(cell) => *cell.borrow_mut() = value,
            }
            return true;
        }
        match self.var_var_lookup(top, name) {
            Some(Ok(cv)) => {
                self.stack[top].regs[cv as usize] = value;
                true
            }
            Some(Err(cell)) => {
                *cell.borrow_mut() = value;
                true
            }
            None => false,
        }
    }

    fn call_is_dynamic(&self) -> bool {
        self.builtin_dynamic
    }

    fn call_is_frameless(&self) -> bool {
        self.builtin_frameless
    }

    fn called_back_by_builtin(&self) -> bool {
        let n = self.native_calls.len();
        if n >= 2 && self.native_calls[n - 2].caller == self.native_calls[n - 1].caller {
            return true;
        }
        self.stack
            .len()
            .checked_sub(1)
            .is_none_or(|t| self.is_internal_frame(t))
    }

    fn scope_vars(&mut self) -> PhpArray {
        Vm::scope_vars(self)
    }

    fn scope_var(&mut self, name: &[u8]) -> builtins::ScopeVar {
        Vm::scope_var(self, name)
    }

    fn scope_assign(&mut self, name: &[u8], value: Value) -> Result<(), Thrown> {
        Vm::scope_assign(self, name, value)
    }

    fn scope_bind(&mut self, name: &[u8], cell: Rc<std::cell::RefCell<Value>>) {
        Vm::scope_bind(self, name, cell)
    }

    fn scope_this(&self) -> Option<Value> {
        Vm::scope_this(self)
    }

    fn stream_set_timeout(&mut self, res: &Value, timeout: Option<(i64, i64)>) -> bool {
        let Some(id) = res_id(res) else { return false };
        match self.streams.get_mut(&id) {
            Some(StreamState::Fd(f)) => f.set_timeout(timeout),
            _ => false,
        }
    }

    fn prepare_fork(&mut self) {
        use std::io::Write;
        let _ = std::io::stderr().flush();
    }

    fn stream_dup_fd(&mut self, res: &Value) -> Result<std::os::fd::OwnedFd, &'static str> {
        use builtins::main::streams::plain_wrapper::dup_raw;
        let id = res_id(res).ok_or("Unknown")?;
        let fail = |o: Option<std::os::fd::OwnedFd>| o.ok_or("STDIO");
        let has_origin = self.streams.record(id).is_some_and(|s| s.origin.is_some());
        // _php_stream_cast: a filtered stream fails before its cast op runs
        if self.has_filters(id) {
            let msg = "Cannot cast a filtered stream on this system";
            self.stream_error(StreamError::warning(Code::CastNotSupported, OF_STREAM, msg));
            return Err("FILTERED");
        }
        if matches!(
            self.streams.get(&id),
            Some(StreamState::Mem { temp: Some(_), .. })
        ) && !has_origin
            && !self.temp_stream_to_file(id)
        {
            let msg = "Unable to create temporary file.";
            self.stream_error(StreamError::warning(
                Code::PermissionDenied,
                NO_WRAPPER,
                msg,
            ));
            return Err("TEMP");
        }
        match self.streams.get_mut(&id).ok_or("Unknown")? {
            StreamState::Ops(s) => match s.fd().and_then(dup_raw) {
                Some(fd) => Ok(fd),
                None => Err(s.label()),
            },
            StreamState::Stdin => fail(dup_raw(0)),
            StreamState::Stdout => fail(dup_raw(1)),
            StreamState::Stderr => fail(dup_raw(2)),
            StreamState::Fd(f) => {
                f.sync_for_cast();
                fail(f.dup_fd())
            }
            StreamState::File(f) => {
                f.sync_for_cast();
                fail(builtins::main::streams::plain_wrapper::dup_raw(f.fd()))
            }
            _ if has_origin => Err("Unknown"),
            StreamState::Mem { .. } => Err("MEMORY"),
            _ => Err("Unknown"),
        }
    }

    fn stream_select_fd(&self, res: &Value) -> Option<(std::os::fd::RawFd, bool)> {
        let id = res_id(res)?;
        match self.streams.get(&id)? {
            StreamState::Stdin => Some((
                0,
                self.stdin_reader.as_ref().is_some_and(|f| f.has_buffered()),
            )),
            StreamState::Stdout => Some((1, false)),
            StreamState::Stderr => Some((2, false)),
            StreamState::Fd(f) => Some((f.raw_fd()?, f.has_buffered())),
            StreamState::File(f) => Some((f.fd(), f.unread() > 0)),
            StreamState::Ops(s) => Some((s.fd()?, s.unread() > 0)),
            _ => None,
        }
    }

    fn stream_set_blocking(&mut self, res: &Value, blocking: bool) -> bool {
        let Some(id) = res_id(res) else { return false };
        // A memory stream has no blocking option (php answers NOTIMPL, which
        // stream_set_blocking reports as success): `blocked` stays true.
        if let Some(s) = self.streams.record_mut(id) {
            if !matches!(s.state, StreamState::Mem { .. }) {
                s.nonblocking = !blocking;
            }
        }
        match self.streams.get_mut(&id) {
            Some(StreamState::Fd(f)) => f.set_blocking(blocking),
            Some(StreamState::Ops(s)) if s.fd().is_some() => {
                s.set_blocking(blocking).unwrap_or(true)
            }
            Some(StreamState::Stdin) => {
                builtins::main::streams::plain_wrapper::set_fd_blocking(0, blocking)
            }
            Some(StreamState::Stdout) => {
                builtins::main::streams::plain_wrapper::set_fd_blocking(1, blocking)
            }
            Some(StreamState::Stderr) => {
                builtins::main::streams::plain_wrapper::set_fd_blocking(2, blocking)
            }
            Some(StreamState::File(f)) => {
                builtins::main::streams::plain_wrapper::set_fd_blocking(f.fd(), blocking)
            }
            Some(_) => true,
            None => false,
        }
    }

    fn resource_insert(&mut self, type_name: &'static str, data: Box<dyn std::any::Any>) -> Value {
        let id = self.next_resource_id;
        self.next_resource_id += 1;
        self.native_resources.insert(id, data);
        self.listed_resource(id, type_name)
    }

    fn resource_get(&mut self, res: &Value) -> Option<&mut dyn std::any::Any> {
        let id = res_id(res)?;
        self.native_resources.get_mut(&id).map(|b| b.as_mut())
    }

    fn resource_remove(&mut self, res: &Value) -> Option<Box<dyn std::any::Any>> {
        self.native_resources.remove(&res_id(res)?)
    }

    fn module_state(
        &mut self,
        key: &'static str,
        init: fn() -> Box<dyn std::any::Any>,
    ) -> Option<&mut dyn std::any::Any> {
        Some(self.module_states.entry(key).or_insert_with(init).as_mut())
    }

    fn resource_closed(&self, res: &Value) -> bool {
        // A resource is live while some table still holds its id.
        matches!(res, Value::Resource(r) if !(self.streams.contains_key(&r.id)
            || self.native_resources.contains_key(&r.id)
            || self.stream_contexts.contains_key(&r.id)))
    }

    fn stream_close(&mut self, res: &Value) -> bool {
        let Some(id) = res_id(res) else { return false };
        if self.streams.record(id).is_some_and(|r| r.no_fclose) {
            let func = self.native_calls.last().map_or("fclose", |n| n.name);
            let msg = format!(
                "{func}(): cannot close the provided stream, as it must not be manually closed"
            );
            self.raise_diagnostic(builtins::E_WARNING, &rhp_values::text::bytes(&msg));
            return false;
        }
        if self.last_dir.as_ref().and_then(res_id) == Some(id) {
            self.last_dir = None;
        }
        let std_fd = match self.streams.get(&id) {
            Some(StreamState::Stdin) => Some(0),
            Some(StreamState::Stdout) => Some(1),
            Some(StreamState::Stderr) => Some(2),
            // (Vm::std_stream's sockets: the request's first resources)
            Some(StreamState::Fd(_)) if id <= 3 && self.sapi.sapi.owns_std_fds() => {
                Some(id as i32 - 1)
            }
            _ => None,
        };
        let closed = match self.free_stream(id) {
            Ok(closed) => closed,
            // php's EG(exception): thrown once the builtin returns.
            Err(t) => {
                self.pending_throw.get_or_insert(t);
                true
            }
        };
        if let Some(fd) = std_fd {
            self.close_std_fd(fd);
        }
        closed
    }

    fn stream_flush(&mut self, res: &Value) -> bool {
        if let Some(r) = self.with_user_plain(res, |s, vm| s.flush(vm)) {
            return r == 0;
        }
        self.stream_flush_filtered(res)
    }

    fn stream_rewind(&mut self, res: &Value) -> bool {
        if let Some(r) = self.with_user_plain(res, |s, vm| s.seek(vm, 0, 0)) {
            return r == 0;
        }
        self.stream_rewind_filtered(res)
    }

    fn stream_kind(&self, res: &Value) -> Option<builtins::StreamKind> {
        use builtins::StreamKind as K;
        Some(match self.streams.get(&res_id(res)?)? {
            StreamState::File(_) => K::File,
            StreamState::Fd(_) => K::Pipe,
            StreamState::Dir { .. } => K::Dir,
            StreamState::Mem { .. } | StreamState::FileWrite { .. } | StreamState::Ops(_) => {
                K::Memory
            }
            StreamState::Stdout | StreamState::Stderr | StreamState::Stdin => K::Stdio,
            StreamState::User(Some(s)) if s.dir => K::Dir,
            StreamState::User(_) => K::Memory,
        })
    }

    fn stream_seek(&mut self, res: &Value, offset: i64, whence: i32) -> bool {
        if let Some(r) = self.with_user_plain(res, |s, vm| s.seek(vm, offset, whence)) {
            return r == 0;
        }
        self.stream_seek_filtered(res, offset, whence)
    }

    fn stream_tell(&mut self, res: &Value) -> Option<i64> {
        if let Some(r) = self.with_user_plain(res, |s, _| s.tell()) {
            return Some(r);
        }
        self.stream_tell_filtered(res)
    }

    fn stream_truncate(&mut self, res: &Value, size: i64) -> Option<bool> {
        use builtins::main::streams::userspace as us;
        if let Some(r) = self.with_user_free(res, |s, vm| {
            if s.set_option(vm, us::OPTION_TRUNCATE_API, us::TRUNCATE_SUPPORTED, None)
                != us::OPTION_RETURN_OK
            {
                return None;
            }
            Some(
                s.set_option(
                    vm,
                    us::OPTION_TRUNCATE_API,
                    us::TRUNCATE_SET_SIZE,
                    Some(size),
                ) == us::OPTION_RETURN_OK,
            )
        }) {
            return r;
        }
        let id = res_id(res)?;
        // (the memory stream of a data: URL is not read-only)
        let is_data = self.streams.record(id)?.data_url.is_some();
        match self.streams.get_mut(&id)? {
            StreamState::File(f) => Some(f.truncate(size)),
            // A read-only memory stream refuses (TEMP_STREAM_READONLY).
            StreamState::Mem {
                mode: MemMode::ReadOnly,
                ..
            } if !is_data => Some(false),
            StreamState::Mem { buf, pos, skew, .. } => {
                // php_stream_memory_set_option(TRUNCATE_SET_SIZE): shrinking
                // pulls the buffer offset back to the new end; php's stream
                // position (what ftell reports) is left alone.
                let size = size as usize;
                // zend_string_frealloc(…, fallible): refused past the limit.
                if size > buf.len()
                    && !rhp_values::mem::reserve_realloc(
                        rhp_values::mem::zstr_size(buf.len()),
                        rhp_values::mem::zstr_size(size),
                    )
                {
                    return Some(false);
                }
                buf.resize(size, 0);
                if size < *pos {
                    *skew += (*pos - size) as i64;
                    *pos = size;
                }
                Some(true)
            }
            _ => None,
        }
    }

    fn stream_fstat(&mut self, res: &Value) -> Option<builtins::StatInfo> {
        if let Some(r) = self.with_user_free(res, |s, vm| s.stat(vm)) {
            return r;
        }
        let id = res_id(res)?;
        if self.streams.record(id)?.input.is_some() {
            // php_stream_input_ops has no stat
            return None;
        }
        if let Some((uri, _)) = self.streams.record(id).and_then(|s| s.origin.as_ref()) {
            let uri = uri.clone();
            return self.wrapper_for(&uri)?.stat(&uri);
        }
        if let Some(StreamState::Ops(s)) = self.streams.get_mut(&id) {
            return s.stat();
        }
        let is_data = self.streams.record(id)?.data_url.is_some();
        match self.streams.get(&id)? {
            StreamState::File(f) => f.stat(),
            // php_stream_http_stream_stat fails rather than stat the socket
            StreamState::Fd(f) if f.sock().is_some_and(|s| s.wrapper == Some("http")) => None,
            StreamState::Fd(f) => builtins::main::streams::sys_fstat(f.raw_fd()?),
            StreamState::Stdin => builtins::main::streams::sys_fstat(0),
            StreamState::Stdout => builtins::main::streams::sys_fstat(1),
            StreamState::Stderr => builtins::main::streams::sys_fstat(2),
            StreamState::Mem { buf, mode, .. } => Some(builtins::StatInfo {
                // php's memory-stream stat.
                is_regular: true,
                size: buf.len() as u64,
                mode: match mode {
                    MemMode::ReadOnly if !is_data => 0o100444,
                    _ => 0o100666,
                },
                nlink: 1,
                rdev: -1,
                dev: 0xc,
                blksize: -1,
                blocks: -1,
                ..Default::default()
            }),
            _ => None,
        }
    }

    fn stream_fd(&self, res: &Value) -> Option<i32> {
        match self.streams.get(&res_id(res)?)? {
            StreamState::File(f) => Some(f.fd()),
            StreamState::Fd(f) => f.raw_fd(),
            StreamState::Stdin => Some(0),
            StreamState::Stdout => Some(1),
            StreamState::Stderr => Some(2),
            StreamState::Ops(s) => s.fd(),
            _ => None,
        }
    }

    fn stream_meta(&self, res: &Value) -> Option<builtins::StreamMeta> {
        use builtins::StreamMeta as M;
        let id = res_id(res)?;
        let meta = || -> Option<M> {
            if let Some((rfc, mode, uri)) =
                self.streams.record(id).and_then(|s| s.data_url.as_ref())
            {
                let eof = matches!(self.streams.get(&id)?, StreamState::Mem { eof: true, .. });
                return Some(M {
                    wrapper_type: "RFC2397",
                    stream_type: "RFC2397",
                    mode: mode.clone(),
                    uri: uri.clone(),
                    unread_bytes: 0,
                    seekable: true,
                    eof,
                    blocked: true,
                    timed_out: false,
                    crypto: None,
                    wrapper_data: None,
                    rfc2397: Some(rfc.clone()),
                });
            }
            if let Some((uri, mode)) = self.streams.record(id).and_then(|s| s.origin.as_ref()) {
                let (scheme, _) = builtins::main::streams::split_scheme(uri);
                let (wrapper_type, stream_type) = match scheme {
                    b"phar" => ("phar", "phar stream"),
                    _ => ("user-space", "user-space"),
                };
                let (unread, eof) = match self.streams.get(&id)? {
                    StreamState::Mem { buf, pos, .. } => (0, *pos >= buf.len() && !buf.is_empty()),
                    _ => (0, false),
                };
                return Some(M {
                    wrapper_type,
                    stream_type,
                    mode: mode.clone(),
                    uri: uri.clone(),
                    unread_bytes: unread,
                    seekable: true,
                    eof,
                    blocked: true,
                    timed_out: false,
                    crypto: None,
                    wrapper_data: None,
                    rfc2397: None,
                });
            }
            if let Some(m) = self.user_stream_meta(id) {
                return Some(m);
            }
            Some(match self.streams.get(&id)? {
                StreamState::User(_) => return None,
                StreamState::Ops(s) => M {
                    wrapper_type: s.wrapper_label.unwrap_or(""),
                    stream_type: s.label(),
                    mode: s.mode.clone(),
                    uri: s.uri.clone(),
                    unread_bytes: s.unread() as i64,
                    seekable: s.seekable(),
                    eof: s.eof(),
                    blocked: true,
                    timed_out: false,
                    crypto: None,
                    wrapper_data: None,
                    rfc2397: None,
                },
                // a php://temp stream moved to a file is still TEMP
                StreamState::File(f) if self.streams.record(id)?.temp_file.is_some() => {
                    let (uri, mode) = self.streams.record(id)?.temp_file.clone()?;
                    M {
                        wrapper_type: "PHP",
                        stream_type: "TEMP",
                        mode: match mode {
                            MemMode::ReadOnly => b"rb".to_vec(),
                            MemMode::Append => b"a+b".to_vec(),
                            MemMode::ReadWrite => b"w+b".to_vec(),
                        },
                        uri,
                        // (unbuffered itself: the file under it reads ahead)
                        unread_bytes: 0,
                        seekable: true,
                        eof: f.eof(),
                        blocked: true,
                        timed_out: false,
                        crypto: None,
                        wrapper_data: None,
                        rfc2397: None,
                    }
                }
                StreamState::File(f) => M {
                    wrapper_type: "plainfile",
                    stream_type: "STDIO",
                    mode: f.mode.clone(),
                    uri: f.uri.clone(),
                    unread_bytes: f.unread() as i64,
                    seekable: f.is_seekable(),
                    eof: f.eof(),
                    blocked: true,
                    timed_out: false,
                    crypto: None,
                    wrapper_data: None,
                    rfc2397: None,
                },
                // A socket: php's META_DATA_API answer (timed_out, blocked,
                // eof from the socket layer), no wrapper / uri.
                StreamState::Fd(f) if f.sock().is_some() => {
                    let s = f.sock()?;
                    M {
                        wrapper_type: s.wrapper.unwrap_or(""),
                        stream_type: s.stream_type,
                        mode: s.mode.clone().unwrap_or_else(|| b"r+".to_vec()),
                        uri: s.uri.clone().unwrap_or_default(),
                        unread_bytes: f.unread() as i64,
                        seekable: false,
                        eof: f.eof_flag(),
                        blocked: s.blocked,
                        timed_out: s.timed_out,
                        crypto: f.crypto_meta(),
                        wrapper_data: s.wrapper_data.clone(),
                        rfc2397: None,
                    }
                }
                StreamState::Fd(f) => {
                    match self.streams.record(id).and_then(|s| s.fd_name.as_ref()) {
                        Some((uri, mode)) => M {
                            wrapper_type: "PHP",
                            stream_type: "STDIO",
                            mode: mode.clone(),
                            uri: uri.clone(),
                            unread_bytes: f.unread() as i64,
                            seekable: f.is_seekable(),
                            eof: f.eof(),
                            blocked: true,
                            timed_out: false,
                            crypto: None,
                            wrapper_data: None,
                            rfc2397: None,
                        },
                        // A pipe (proc_open, popen): no wrapper, no uri; the mode is
                        // popen's, else the descriptor's direction.
                        None => M {
                            wrapper_type: "",
                            stream_type: "STDIO",
                            mode: match self.streams.record(id).and_then(|s| s.mode.clone()) {
                                Some(m) => m,
                                None => match f
                                    .raw_fd()
                                    .map(builtins::main::streams::plain_wrapper::fd_access_mode)
                                {
                                    Some(Some(true)) => b"w".to_vec(),
                                    _ => b"r".to_vec(),
                                },
                            },
                            uri: Vec::new(),
                            unread_bytes: f.unread() as i64,
                            seekable: f.is_seekable(),
                            eof: f.eof(),
                            blocked: true,
                            timed_out: false,
                            crypto: None,
                            wrapper_data: None,
                            rfc2397: None,
                        },
                    }
                }
                StreamState::Dir { .. } => M {
                    wrapper_type: "plainfile",
                    stream_type: "dir",
                    mode: b"r".to_vec(),
                    uri: Vec::new(),
                    unread_bytes: 0,
                    seekable: true,
                    eof: false,
                    blocked: true,
                    timed_out: false,
                    crypto: None,
                    wrapper_data: None,
                    rfc2397: None,
                },
                StreamState::Mem {
                    eof, temp, mode, ..
                } => M {
                    wrapper_type: "PHP",
                    stream_type: if self.streams.record(id)?.input.is_some() {
                        "Input"
                    } else if temp.is_some() {
                        "TEMP"
                    } else {
                        "MEMORY"
                    },
                    mode: match mode {
                        MemMode::ReadOnly => b"rb".to_vec(),
                        MemMode::Append => b"a+b".to_vec(),
                        MemMode::ReadWrite => b"w+b".to_vec(),
                    },
                    uri: match (&self.streams.record(id)?.input, temp) {
                        (Some(uri), _) | (None, Some(uri)) => uri.clone(),
                        (None, None) => b"php://memory".to_vec(),
                    },
                    unread_bytes: 0,
                    seekable: true,
                    eof: *eof,
                    blocked: true,
                    timed_out: false,
                    crypto: None,
                    wrapper_data: None,
                    rfc2397: None,
                },
                StreamState::FileWrite { url, .. } => M {
                    wrapper_type: "plainfile",
                    stream_type: "STDIO",
                    mode: b"w".to_vec(),
                    uri: url.clone(),
                    unread_bytes: 0,
                    seekable: true,
                    eof: false,
                    blocked: true,
                    timed_out: false,
                    crypto: None,
                    wrapper_data: None,
                    rfc2397: None,
                },
                st @ (StreamState::Stdin | StreamState::Stdout | StreamState::Stderr) => {
                    let (fd, mode, uri): (i32, &[u8], &[u8]) = match st {
                        StreamState::Stdin => (0, b"rb", b"php://stdin"),
                        StreamState::Stdout => (1, b"wb", b"php://stdout"),
                        _ => (2, b"wb", b"php://stderr"),
                    };
                    // php: seekable unless a fifo or character device. A
                    // socket is a socket stream.
                    let fmt =
                        builtins::main::streams::sys_fstat(fd).map_or(0, |s| s.mode & 0o170000);
                    let socket = fmt == 0o140000;
                    let seekable = !matches!(fmt, 0 | 0o010000 | 0o020000 | 0o140000);
                    let mode = if socket { b"r+" } else { mode };
                    let read = self.stdin_reader.as_ref().filter(|_| fd == 0);
                    M {
                        wrapper_type: "PHP",
                        stream_type: if socket { "tcp_socket" } else { "STDIO" },
                        mode: mode.to_vec(),
                        uri: uri.to_vec(),
                        unread_bytes: read.map_or(0, |f| f.unread() as i64),
                        seekable,
                        eof: read.is_some_and(|f| f.eof()),
                        blocked: true,
                        timed_out: false,
                        crypto: None,
                        wrapper_data: None,
                        rfc2397: None,
                    }
                }
            })
        };
        let mut m = meta()?;
        if self.streams.record(id).is_some_and(|s| s.nonblocking) {
            m.blocked = false;
        }
        // Behind filters, the layer's read buffer and eof are the stream's.
        if let Some(eof) = self.layer_eof(res) {
            m.eof = eof;
        }
        if let Some(n) = self.layer_unread(id) {
            m.unread_bytes = n;
        }
        if let Some(url) = self.streams.record(id).and_then(|s| s.filter_url.as_ref()) {
            m.wrapper_type = "PHP";
            m.uri = url.clone();
        }
        Some(m)
    }

    fn dir_open(&mut self, url: &[u8], entries: Vec<Vec<u8>>) -> Option<Value> {
        let v = self.make_stream(
            StreamState::Dir {
                entries,
                pos: 0,
                at: 0,
                url: url.to_vec(),
            },
            "stream",
        );
        self.last_dir = Some(v.clone());
        Some(v)
    }

    fn dir_read(&mut self, res: &Value) -> Option<Vec<u8>> {
        if let Some(r) = self.with_user_free(res, |s, vm| s.readdir(vm)) {
            return r;
        }
        match self.streams.get_mut(&res_id(res)?)? {
            StreamState::Dir {
                entries, pos, at, ..
            } => crate::streams::next_entry(entries, pos, at),
            _ => None,
        }
    }

    fn dir_rewind(&mut self, res: &Value) {
        if self.with_user_free(res, |s, vm| s.rewinddir(vm)).is_some() {
            return;
        }
        let Some(id) = res_id(res) else { return };
        // php re-reads the directory on rewind (rewinddir(3)).
        let url = match self.streams.get(&id) {
            Some(StreamState::Dir { url, .. }) => url.clone(),
            _ => return,
        };
        let fresh = self.wrapper_for(&url).and_then(|w| w.opendir(&url));
        if let Some(StreamState::Dir {
            entries, pos, at, ..
        }) = self.streams.get_mut(&id)
        {
            if let Some(f) = fresh {
                *entries = f;
            }
            crate::streams::seek_dir(entries.len(), (pos, at), url.starts_with(b"phar:"), 0, 0);
        }
    }

    fn consume_resource_ids(&mut self, n: u32) {
        self.next_resource_id += n;
    }

    fn default_stream_context(&mut self) -> Value {
        let id = match self.default_context {
            Some(id) => id,
            None => {
                let id = self.next_resource_id;
                self.next_resource_id += 1;
                self.stream_contexts
                    .insert(id, Value::Array(PhpArray::new()));
                self.default_context = Some(id);
                id
            }
        };
        self.listed_resource(id, "stream-context")
    }

    fn last_dir(&self) -> Option<Value> {
        let v = self.last_dir.as_ref()?;
        self.streams.get(&res_id(v)?)?;
        Some(v.clone())
    }

    // --- reflection -----------------------------------------------------------

    fn class_constant(&self, class: &[u8], name: &[u8]) -> Option<Value> {
        let cid = self.resolve_class_by_name(class).ok()?;
        self.classes[cid as usize]
            .constants
            .get(name)
            .map(|c| c.value.clone())
    }

    fn enum_case_eval(&mut self, class_id: u32, name: &[u8]) -> Result<(), Thrown> {
        let display = self.classes[class_id as usize].name.clone();
        self.class_const_value(class_id, name, display.as_bytes(), false)
            .map(|_| ())
    }

    fn class_constant_eval(
        &mut self,
        class: &[u8],
        name: &[u8],
        silent: bool,
    ) -> Result<Option<Value>, Thrown> {
        let fail = |msg: String| -> Result<Option<Value>, Thrown> {
            if silent {
                Ok(None)
            } else {
                Err(Thrown::error("Error", msg))
            }
        };
        let s = lossless;
        // A builtin runs on its caller's frame.
        let (scope, called) = self
            .stack
            .last()
            .map_or((None, None), |f| (f.defining_class, f.called_class));
        let cid = if class.eq_ignore_ascii_case(b"self") {
            match scope {
                Some(c) => c,
                None => return fail("Cannot access \"self\" when no class scope is active".into()),
            }
        } else if class.eq_ignore_ascii_case(b"parent") {
            match scope.map(|c| self.classes[c as usize].parent) {
                None => {
                    return fail("Cannot access \"parent\" when no class scope is active".into())
                }
                Some(None) => {
                    return fail(
                        "Cannot access \"parent\" when current class scope has no parent".into(),
                    )
                }
                Some(Some(p)) => p,
            }
        } else if class.eq_ignore_ascii_case(b"static") {
            match called {
                Some(c) => c,
                None => {
                    return fail("Cannot access \"static\" when no class scope is active".into())
                }
            }
        } else {
            match Host::resolve_class_autoload(self, class)? {
                Some(c) => c,
                None => {
                    // (A C string: a NUL ends the message.)
                    let msg = [b"Class \"", class, b"\" not found"].concat();
                    return fail(s(crate::errors::c_name(&msg)).into_owned());
                }
            }
        };
        let Some(c) = self.classes[cid as usize].constants.get(name) else {
            return fail(format!("Undefined constant {}::{}", s(class), s(name)));
        };
        let (vis, decl) = (c.visibility, c.declaring_class);
        let deprecated = c.deprecated.clone();
        if !self.check_access(scope, decl, vis) {
            let v = match vis {
                rhp_values::Visibility::Private => "private",
                rhp_values::Visibility::Protected => "protected",
                rhp_values::Visibility::Public => "public",
            };
            return fail(format!(
                "Cannot access {v} constant {}::{}",
                s(class),
                s(name)
            ));
        }
        if self.classes[cid as usize].kind == ClassKind::Trait {
            return fail(format!(
                "Cannot access trait constant {}::{} directly",
                s(class),
                s(name)
            ));
        }
        if let (Some(d), false) = (deprecated, silent) {
            self.class_const_deprecation(decl, name, &d)?;
        }
        // A built-in class's `#[\Deprecated]` constant, as the opcode raises.
        if !silent && self.is_internal_class(decl) {
            let dname = self.classes[decl as usize].name.as_bytes();
            if let Some(msg) = builtins::class_constant_deprecation(dname, name) {
                self.diag(builtins::E_DEPRECATED, &msg)?;
            }
        }
        if self.classes[cid as usize].enum_backing.is_some() {
            self.update_class_constants(cid)?;
        }
        self.class_const_value(cid, name, class, false)
    }

    fn update_class_constants(&mut self, class: &[u8]) -> Result<(), Thrown> {
        let cid = self.resolve_class_by_name(class)?;
        self.update_class_constants(cid)
    }

    fn reflect_is_a(&self, name: &[u8], other: &[u8]) -> bool {
        match (
            self.resolve_class_by_name(name),
            self.resolve_class_by_name(other),
        ) {
            (Ok(a), Ok(b)) => self.classes[a as usize].ancestors.contains(&b),
            _ => false,
        }
    }

    fn reflect_new_instance(
        &mut self,
        name: &[u8],
        args: Vec<Value>,
        run_ctor: bool,
    ) -> Result<Value, Thrown> {
        let cid = self.resolve_class_by_name(name)?;
        let entry = &self.classes[cid as usize];
        if entry.kind != ClassKind::Class || entry.flags.is_abstract {
            return Err(Thrown::error(
                "Error",
                format!(
                    "Cannot instantiate {} {}",
                    kind_word(entry.kind),
                    lossless(entry.name.as_bytes())
                ),
            ));
        }
        self.update_class_constants(cid)?;
        let obj = self.new_object(cid);
        let objval = Value::Object(obj);
        if run_ctor && self.lookup_method(cid, b"__construct").is_some() {
            let mut pair = PhpArray::new();
            pair.push(objval.clone());
            pair.push(Value::str("__construct"));
            self.call_callable_value(&Value::Array(pair), args)?;
        }
        Ok(objval)
    }

    fn reflect_set_prop(
        &mut self,
        obj: &Value,
        class: &[u8],
        name: &[u8],
        val: Value,
    ) -> Result<(), Thrown> {
        // ReflectionProperty::setValue: write_property under
        // EG(fake_scope) = the reflected class; an internal call, so
        // coercive typing.
        let scope = self.resolve_class_by_name(class).ok();
        let top = self.reflecting_frame();
        let pname = PhpStr::from_bytes(name);
        let o = deref(obj);
        // A set hook is called from setValue(), an internal function: its
        // parameter coerces whatever mode the script is in.
        if let Value::Object(h) = &o {
            let cls = h.borrow().class;
            if self.classes[cls as usize].hooked {
                if let PropRes::Slot(k) = classes::resolve_prop(&self.classes, cls, scope, &pname) {
                    if self.hooked_entry(cls, &k).is_some() {
                        if let crate::hooks::HookRoute::Call(set) =
                            self.hook_write_route(h, cls, &k, scope, scope)
                        {
                            return self
                                .call_sync_mode(&set, Some(h.clone()), cls, vec![val], Some(false))
                                .map(|_| ());
                        }
                    }
                }
            }
        }
        self.prop_store_as(top, o, pname, val, scope, scope, false)
    }

    fn reflect_get_prop(
        &mut self,
        obj: &Value,
        class: &[u8],
        name: &[u8],
    ) -> Result<Option<Value>, Thrown> {
        // read_property under EG(fake_scope) = the reflected class.
        let o = deref(obj);
        if !matches!(o, Value::Object(_)) {
            return Ok(None);
        }
        let scope = self.resolve_class_by_name(class).ok();
        let pname = PhpStr::from_bytes(name);
        self.prop_fetch_as(o, pname, scope).map(Some)
    }

    fn is_internal_slot(&self, class_id: u32, key: &PhpStr) -> bool {
        self.internal_slot(class_id, key)
    }

    fn uninit_props(&self, obj: &ObjectHandle) -> Vec<(PhpStr, String, usize)> {
        let o = obj.borrow();
        let entry = self.class(o.class);
        let mut out = Vec::new();
        let mut before = 0usize;
        for (key, pe) in entry.props.iter() {
            // A virtual property has no slot to dump.
            if self.internal_slot(o.class, key) || pe.virt {
                continue;
            }
            if o.props().contains_key(key) {
                before += 1;
            } else if let Some(ty) = &pe.ty {
                out.push((
                    classes::mangled_prop_key(entry, key),
                    self.prop_type_string(ty, pe.declaring_class, Some(o.class)),
                    before,
                ));
            }
        }
        out
    }

    fn mangled_prop_name(&self, class_id: u32, key: &PhpStr) -> PhpStr {
        match self.classes.get(class_id as usize) {
            Some(entry) => classes::mangled_prop_key(entry, key),
            None => key.clone(),
        }
    }

    fn object_prop_exists(&self, obj: &Value, name: &[u8]) -> bool {
        let Value::Object(h) = deref(obj) else {
            return false;
        };
        let scope = self.stack.last().and_then(|f| f.defining_class);
        let b = h.borrow();
        let name = PhpStr::from_bytes(name);
        match classes::resolve_prop(&self.classes, b.class, scope, &name) {
            PropRes::Slot(k) => b.props().contains_key(&k),
            PropRes::Dynamic => b.props().contains_key(&name),
            PropRes::Denied(_) => false,
        }
    }

    fn object_prop_hooked(&mut self, obj: &Value, name: &[u8]) -> Option<Result<Value, Thrown>> {
        let Value::Object(h) = deref(obj) else {
            return None;
        };
        let cls = h.borrow().class;
        if !self.classes[cls as usize].hooked {
            return None;
        }
        let scope = self.stack.last().and_then(|f| f.defining_class);
        match classes::resolve_prop(&self.classes, cls, scope, &PhpStr::from_bytes(name)) {
            PropRes::Slot(k) => self.hooked_read(&h, cls, &k),
            _ => None,
        }
    }

    fn object_vars(&self, obj: &Value) -> Option<Value> {
        let Value::Object(h) = deref(obj) else {
            return None;
        };
        let scope = self.stack.last().and_then(|f| f.defining_class);
        let b = h.borrow();
        let mut arr = PhpArray::new();
        for (key, val) in b.props() {
            if self.internal_slot(b.class, key) {
                continue;
            }
            if let Some(name) = classes::slot_accessible(&self.classes, b.class, scope, key) {
                // A reference held only by this slot reads as its value.
                let v = match val {
                    Value::Ref(rc) if Rc::strong_count(rc) == 1 => rc.borrow().clone(),
                    v => v.clone(),
                };
                arr.insert(ArrayKey::from_php_str(&name), v);
            }
        }
        Some(Value::Array(arr))
    }

    fn pow_op(&mut self, a: &Value, b: &Value) -> Result<Value, Thrown> {
        let (a, b) = (rhp_values::ops::deref(a), rhp_values::ops::deref(b));
        Vm::pow_op(self, &a, &b)
    }

    fn reflect_op(&mut self, op: &[u8], args: &[Value]) -> Result<Value, Thrown> {
        Vm::reflect_op(self, op, args)
    }

    fn opcache_op(&mut self, op: &str, args: &[Value]) -> Option<Result<Value, Thrown>> {
        Vm::opcache_op(self, op, args)
    }

    fn closure_name(&self, closure: &Value) -> Option<Vec<u8>> {
        match deref(closure) {
            Value::Closure(cd) if cd.wrapped.is_none() => self
                .closures
                .get(cd.fnidx as usize)
                .map(|f| f.proto.name.as_bytes().to_vec()),
            _ => None,
        }
    }

    fn closure_debug_info(&self, closure: &Value) -> Option<PhpArray> {
        match deref(closure) {
            Value::Closure(cd) => Some(Vm::closure_debug_info(self, &cd)),
            _ => None,
        }
    }

    fn fiber(
        &mut self,
        op: builtins::zend::fibers::FiberOp,
        this: Option<&ObjectHandle>,
        args: &[Value],
    ) -> Result<Value, Thrown> {
        self.fiber_op(op, this, args)
    }

    fn generator_method(
        &mut self,
        this: &ObjectHandle,
        name: &[u8],
        args: &[Value],
    ) -> Result<Value, Thrown> {
        // The prelude method's frame is the call's.
        let id = this.borrow().id;
        let lc = name.to_ascii_lowercase();
        self.generator_method(id, &lc, args)
            .unwrap_or_else(|| Err(Thrown::error("Error", "Not a Generator method")))
    }

    fn current_closure(&self) -> Option<Value> {
        let f = self.stack.iter().rev().find(|f| !f.proto.is_internal())?;
        let cd = f.closure.as_ref()?;
        Some(Value::Closure(cd.clone()))
    }

    fn call_method(
        &mut self,
        obj: &ObjectHandle,
        name: &[u8],
        args: Vec<Value>,
    ) -> Result<Value, Thrown> {
        let cls = obj.borrow().class;
        match self.lookup_method(cls, name) {
            Some(m) => {
                // var_destroy: a readonly property with a default may be
                // written once by `__unserialize()`.
                if name == b"__unserialize" {
                    self.open_reinit(obj, self.stack.len());
                }
                self.call_sync(&m, Some(obj.clone()), cls, args)
            }
            None => Ok(Value::Null),
        }
    }

    fn track_object(&mut self, obj: &ObjectHandle) {
        self.track(obj);
    }

    fn run_released_destructors(&mut self) -> Result<(), Thrown> {
        self.collect_released_now()
    }

    fn destruct_now(&mut self, obj: &ObjectHandle) -> Result<(), Thrown> {
        let id = obj.borrow().id;
        if rhp_values::gc::flags(id) & rhp_values::gc::CALLED != 0 {
            return Ok(());
        }
        let r = self.call_destructor(obj.clone());
        rhp_values::gc::set_flag(id, rhp_values::gc::CALLED, true);
        r
    }

    fn call_callable(&mut self, callable: &Value, args: &[Value]) -> Result<Value, Thrown> {
        self.call_callable_consumed(callable, args.to_vec())
    }

    fn call_callable_consumed(
        &mut self,
        callable: &Value,
        args: Vec<Value>,
    ) -> Result<Value, Thrown> {
        // `call_user_func[_array]` compiled as a user call (see `cuf_caller`).
        let caller = self.cuf_caller.take();
        self.call_direct = std::mem::take(&mut self.cuf_direct);
        let own = caller.and_then(|_| self.cuf_args.take());
        // (A builtin's own arguments go unseen.)
        self.dtor_check |= own.is_some() && self.release_pending();
        let r = match own {
            Some((args, named)) if !named.is_empty() => {
                self.call_named(callable, args, named, caller)
            }
            Some((args, _)) => self.call_callable_value_mode(callable, args, caller),
            None => self.call_callable_value_mode(callable, args, caller),
        };
        self.call_direct = false;
        r
    }

    fn call_callable_owned(&mut self, callable: &Value, args: Vec<Value>) -> Result<Value, Thrown> {
        self.call_callable_value_mode(callable, args, None)
    }

    fn call_callable_forward(&mut self, callable: &Value, args: &[Value]) -> Result<Value, Thrown> {
        self.cuf_caller.take();
        self.cuf_direct = false;
        Vm::call_callable_forward(self, callable, args.to_vec())
    }

    fn call_callable_named(
        &mut self,
        callable: &Value,
        args: &[Value],
        named: Vec<(PhpStr, Value)>,
    ) -> Result<Value, Thrown> {
        let caller = self.cuf_caller.take();
        self.call_direct = std::mem::take(&mut self.cuf_direct);
        let r = self.call_named(callable, args.to_vec(), named, caller);
        self.call_direct = false;
        r
    }

    fn resolve_class(&self, name: &[u8]) -> Option<u32> {
        self.resolve_class_by_name(name).ok()
    }

    fn resolve_class_autoload(&mut self, name: &[u8]) -> Result<Option<u32>, Thrown> {
        if let Ok(id) = self.resolve_class_by_name(name) {
            return Ok(Some(id));
        }
        // Run registered autoloaders; an exception one throws propagates.
        Ok(if self.try_autoload(name)? {
            self.resolve_class_by_name(name).ok()
        } else {
            None
        })
    }

    fn function_exists(&self, name: &[u8]) -> bool {
        crate::classes::with_lc(name, |n| self.fn_names.contains_key(n))
            || user_visible_builtin(name)
    }

    fn internal_function_exists(&self, name: &[u8]) -> bool {
        user_visible_builtin(name)
            || self
                .fn_names
                .get(&name.to_ascii_lowercase())
                .is_some_and(|&i| self.functions[i].proto.is_internal())
    }

    fn closure_bind(
        &mut self,
        closure: &Value,
        new_this: &Value,
        scope: Option<&Value>,
    ) -> Result<Value, Thrown> {
        let scope = scope.cloned().unwrap_or_else(|| Value::str("static"));
        self.bind_closure(
            "Closure::bind",
            2,
            closure,
            new_this,
            Some(&scope),
            crate::closures::BindMode::Bind,
        )
    }

    fn class_alias(&mut self, class_id: u32, alias: &[u8]) -> Result<bool, Thrown> {
        let key = alias
            .strip_prefix(b"\\")
            .unwrap_or(alias)
            .to_ascii_lowercase();
        // zend_assert_valid_class_name(lcname, "a class alias")
        let tail = key.rsplit(|&b| b == b'\\').next().unwrap_or(&key);
        if crate::link_checks::is_reserved_class_name(tail) {
            let msg = format!(
                "Cannot use \"{}\" as a class alias as it is reserved",
                lossless(&key)
            );
            return Err(self.fatal_compile_error(&rhp_values::text::bytes(&msg)));
        }
        if let Some((name, since)) = builtins::zend::builtin_functions::deprecated_identifier(&key)
        {
            let msg = format!("Using \"{name}\" as a class alias is deprecated since {since}");
            self.raise_error(rhp_values::E_DEPRECATED, &msg);
        }
        if self.class_ids.contains_key(&key) {
            // zend_class_redeclaration_error_ex(E_WARNING, alias, ce)
            let ce = &self.classes[class_id as usize];
            let kind = crate::link_checks::kind_uc(ce.kind).to_ascii_lowercase();
            let alias = lossless(alias);
            let msg = if ce.decl_file.is_empty() {
                format!("Cannot redeclare {kind} {alias}")
            } else {
                format!(
                    "Cannot redeclare {kind} {alias} (previously declared in {}:{})",
                    lossless(ce.decl_file.as_bytes()),
                    ce.decl_line
                )
            };
            self.diag(rhp_values::E_WARNING, &msg)?;
            return Ok(false);
        }
        self.class_aliases
            .push((key.clone(), class_id, self.decl_classes.len()));
        self.class_ids.insert(key, class_id);
        Ok(true)
    }

    fn class_relations(&self, class_id: u32) -> Option<(Vec<Vec<u8>>, Vec<Vec<u8>>, Vec<Vec<u8>>)> {
        let entry = self.classes.get(class_id as usize)?;
        let name = |id: ClassId| self.classes[id as usize].name.as_bytes().to_vec();
        let mut parents = Vec::new();
        let mut p = entry.parent;
        while let Some(pid) = p {
            parents.push(name(pid));
            p = self.classes[pid as usize].parent;
        }
        let ifaces = entry.interfaces.iter().map(|&i| name(i)).collect();
        let traits = entry.traits.iter().map(|&t| name(t)).collect();
        Some((parents, ifaces, traits))
    }

    fn clone_object(&mut self, obj: &Value, with: &rhp_values::PhpArray) -> Result<Value, Thrown> {
        self.clone_with(obj, with)
    }

    fn caller_scope(&self) -> Option<u32> {
        // A builtin runs on its caller's frame.
        self.stack.last().and_then(|f| f.defining_class)
    }

    fn live_resources(&mut self) -> Vec<Value> {
        Vm::live_resources(self)
    }

    fn caller_called_scope(&self) -> Option<u32> {
        self.stack.last().and_then(|f| f.called_class)
    }

    fn object_scoped_props(&self, obj: &Value) -> Vec<(PhpStr, Value)> {
        let Value::Object(h) = deref(obj) else {
            return Vec::new();
        };
        // A builtin runs on its caller's frame: that frame's class is the scope.
        let scope = self.stack.last().and_then(|f| f.defining_class);
        let o = h.borrow();
        // Storage keys are mangled for privates: keep the slots `$obj->name`
        // reaches from the scope, under their plain names.
        o.props()
            .iter()
            .filter(|(k, _)| !self.internal_slot(o.class, k))
            .filter_map(|(k, v)| {
                classes::slot_accessible(&self.classes, o.class, scope, k).map(|n| (n, v.clone()))
            })
            .collect()
    }

    fn class_kind(&self, class_id: u32) -> Option<ClassKind> {
        self.classes.get(class_id as usize).map(|c| c.kind)
    }

    fn class_has_method(&self, class_id: u32, method: &[u8]) -> bool {
        match self.lookup_method(class_id, method) {
            // `__`-prefixed helpers of built-in (prelude) classes are engine
            // plumbing, invisible to php code; real magic methods stay.
            Some(m) => !(m.proto.is_internal() && is_engine_helper_name(method)),
            None => false,
        }
    }

    fn class_method_hidden(&self, class_id: u32, method: &[u8]) -> bool {
        self.lookup_method(class_id, method)
            .is_some_and(|m| self.hidden_method(m.defining_class, m.proto.name.as_bytes()))
    }

    fn class_method_private_inherited(&self, class_id: u32, method: &[u8]) -> bool {
        self.lookup_method(class_id, method).is_some_and(|m| {
            m.visibility == rhp_values::Visibility::Private && m.defining_class != class_id
        })
    }

    fn class_has_property(&self, class_id: u32, prop: &[u8]) -> bool {
        // php's property_exists(): a declaration visible on the class, where a
        // parent's private does not count.
        match self.classes.get(class_id as usize) {
            Some(entry) => {
                let name = PhpStr::from_bytes(prop);
                let inst = entry.prop_visible.get(&name).is_some_and(|k| {
                    let pe = &entry.props[k];
                    (pe.visibility != rhp_values::Visibility::Private
                        || pe.declaring_class == class_id)
                        && !self.internal_slot(class_id, k)
                });
                inst || entry.static_props.get(prop).is_some_and(|sp| {
                    sp.visibility != rhp_values::Visibility::Private
                        || sp.declaring_class == class_id
                })
            }
            None => false,
        }
    }

    fn make_object(&mut self, props: Vec<(Vec<u8>, Value)>) -> Value {
        let Ok(cls) = self.resolve_class_by_name(b"stdClass") else {
            // No stdClass (shouldn't happen) — fall back to an array.
            let mut a = PhpArray::new();
            for (k, v) in props {
                a.insert(ArrayKey::from_bytes(&k), v);
            }
            return Value::Array(a);
        };
        let obj = self.new_object(cls);
        {
            let mut b = obj.borrow_mut();
            for (k, v) in props {
                b.props_mut().insert(rhp_values::PhpStr::from_bytes(k), v);
            }
        }
        Value::Object(obj)
    }

    fn instantiate(&mut self, class_name: &[u8], props: Vec<(Vec<u8>, Value)>) -> Option<Value> {
        let cls = self.resolve_class_by_name(class_name).ok()?;
        // php's internal classes always have their defaults evaluated. A
        // user class only gets here as a SimpleXMLElement subclass, whose
        // constants simplexml_load_*() and simplexml_import_dom() evaluated.
        let internal = self.is_internal_class(cls);
        if internal {
            if let Err(t) = self.update_class_constants(cls) {
                // php's EG(exception): thrown once the builtin returns.
                self.pending_throw.get_or_insert(t);
                return None;
            }
        }
        let obj = self.new_object(cls);
        if !internal {
            // sxe's property handlers never look at declared properties:
            // leave the subclass's slots out (as if unset) so every access
            // reaches the magic accessors, i.e. the XML.
            let declared: Vec<PhpStr> = self.classes[cls as usize]
                .props
                .iter()
                .filter(|(_, pe)| !self.is_internal_class(pe.declaring_class))
                .map(|(k, _)| k.clone())
                .collect();
            for k in declared {
                obj.borrow_mut().remove_prop(&k);
                self.mark_typed_unset(&obj, &k);
            }
        }
        {
            let mut b = obj.borrow_mut();
            for (k, v) in props {
                b.props_mut().insert(rhp_values::PhpStr::from_bytes(k), v);
            }
        }
        Some(Value::Object(obj))
    }

    fn unserialize_prop(
        &mut self,
        obj: &ObjectHandle,
        key: &[u8],
    ) -> Result<builtins::UnserProp, Thrown> {
        use builtins::UnserProp;
        let cls = obj.borrow().class;
        let entry = &self.classes[cls as usize];
        // The declared slot php's property table has under `key`.
        let declared = |storage: &PhpStr| {
            let pe = &entry.props[storage];
            UnserProp::Declared {
                storage: storage.clone(),
                typed: pe.ty.is_some(),
            }
        };
        // Storage keys are php's names, but for protected properties.
        let k = PhpStr::from_bytes(key);
        if let Some(pe) = entry.props.get(&k) {
            if !pe.virt && pe.visibility != Visibility::Protected && !self.internal_slot(cls, &k) {
                return Ok(declared(&k));
            }
        }
        // is_property_visibility_changed
        let mut k = k;
        let mut is_static = false;
        if !entry.props.is_empty() || !entry.static_props.is_empty() {
            let name: &[u8] = if key.first() == Some(&0) {
                let bad = if key.len() < 3 || key[1] == 0 {
                    Some("Illegal member variable name")
                } else {
                    match key[1..key.len() - 1].iter().position(|&b| b == 0) {
                        Some(_) => None,
                        None => Some("Corrupt member variable name"),
                    }
                };
                if let Some(msg) = bad {
                    self.diag(builtins::E_NOTICE, msg)?;
                    return Ok(UnserProp::Fail);
                }
                let end = 1 + key[1..].iter().position(|&b| b == 0).unwrap_or(0);
                let owner = &key[1..end];
                if owner == b"*" || owner.eq_ignore_ascii_case(entry.name.as_bytes()) {
                    &key[end + 1..]
                } else {
                    b""
                }
            } else {
                key
            };
            let found = (!name.is_empty() || key.first() != Some(&0))
                .then(|| entry.prop_visible.get(&PhpStr::from_bytes(name)))
                .flatten()
                .filter(|k| !self.internal_slot(cls, k));
            if let Some(k) = found {
                let pe = &entry.props[k];
                if !pe.virt {
                    return Ok(declared(&k.clone()));
                }
                let mut msg =
                    b"unserialize(): Cannot unserialize value for virtual property ".to_vec();
                msg.extend_from_slice(self.classes[pe.declaring_class as usize].name.as_bytes());
                msg.extend_from_slice(b"::$");
                msg.extend_from_slice(key);
                // object_properties_load (an internal class's __unserialize)
                // throws.
                let loading = self.stack.last().is_some_and(|f| {
                    let name = f.proto.name.as_bytes();
                    f.proto.is_internal() && matches!(name, b"__unserialize" | b"__loadMembers")
                });
                if loading {
                    let msg = lossless(&msg["unserialize(): ".len()..]).into_owned();
                    return Err(Thrown::error("Error", msg));
                }
                self.emit_diagnostic(builtins::E_WARNING, &msg)?;
                return Ok(UnserProp::Fail);
            }
            // properties_info has the static properties too: the value is
            // added under the property's mangled name, with no check.
            if let Some(sp) = (!name.is_empty())
                .then(|| entry.static_props.get(name))
                .flatten()
            {
                is_static = true;
                k = match sp.visibility {
                    Visibility::Public => PhpStr::from_bytes(name),
                    Visibility::Protected => PhpStr::from_bytes([b"\0*\0", name].concat()),
                    Visibility::Private => {
                        let owner = self.classes[sp.declaring_class as usize].name.as_bytes();
                        PhpStr::from_bytes([b"\0", owner, b"\0", name].concat())
                    }
                };
            }
        }
        if is_static || obj.borrow().props().contains_key(&k) {
            return Ok(UnserProp::Dynamic(k));
        }
        // A new dynamic property.
        let entry = &self.classes[cls as usize];
        let shown = if key.first() == Some(&0) {
            match key[1..].iter().position(|&b| b == 0) {
                Some(e) => &key[e + 2..],
                None => key,
            }
        } else {
            key
        };
        let cname = lossless(entry.name.as_bytes()).into_owned();
        let p = lossless(shown).into_owned();
        if entry.kind == ClassKind::Enum || entry.flags.is_readonly || entry.flags.no_dynamic {
            return Err(Thrown::error(
                "Error",
                format!("Cannot create dynamic property {cname}::${p}"),
            ));
        }
        if !entry.flags.allow_dynamic {
            self.diag(
                builtins::E_DEPRECATED,
                &format!("Creation of dynamic property {cname}::${p} is deprecated"),
            )?;
        }
        Ok(UnserProp::Dynamic(k))
    }

    fn unserialize_prop_type(
        &mut self,
        obj: &ObjectHandle,
        storage: &PhpStr,
        val: &Value,
        source: Option<(&ObjectHandle, &PhpStr)>,
    ) -> Result<Option<Value>, Thrown> {
        let cls = obj.borrow().class;
        let v = deref(val);
        let out = self.verify_prop_type(cls, storage, v.clone(), true)?;
        let converted = matches!((&v, &out), (Value::Int(_), Value::Float(_)));
        if !converted {
            return Ok(None);
        }
        let Some((src, skey)) = source else {
            return Ok(Some(out));
        };
        // zend_throw_ref_type_error_type: a typed reference cannot coerce.
        let pinfo = |vm: &Vm, c: ClassId, k: &PhpStr| {
            let pe = &vm.classes[c as usize].props[k];
            let ty = pe
                .ty
                .as_ref()
                .map(|t| vm.type_string_resolved(t, Some(pe.declaring_class), Some(c)))
                .unwrap_or_default();
            (
                lossless(vm.classes[pe.declaring_class as usize].name.as_bytes()).into_owned(),
                lossless(pe.name.as_bytes()).into_owned(),
                ty,
            )
        };
        let scls = src.borrow().class;
        let (sc, sp, st) = pinfo(self, scls, skey);
        let (c, p, t) = pinfo(self, cls, storage);
        Err(Thrown::type_error(format!(
            "Reference with value of type {} held by property {sc}::${sp} of type {st} is not compatible with property {c}::${p} of type {t}",
            builtins::zval_value_name(self, &v)
        )))
    }

    fn prop_store(&mut self, obj: &ObjectHandle, storage: &PhpStr, val: Option<Value>) {
        let mut od = obj.borrow_mut();
        match val {
            Some(v) => *od.props_mut().get_or_insert_null(storage.clone()) = v,
            None => {
                od.remove_prop(storage);
            }
        }
    }

    fn mark_destructor_called(&mut self, obj: &ObjectHandle) {
        let ptr = Rc::as_ptr(obj) as usize;
        self.destructibles.retain(|d| Rc::as_ptr(d) as usize != ptr);
        rhp_values::gc::set_flag(obj.borrow().id, rhp_values::gc::CALLED, true);
    }

    fn object_prop(&self, obj: &Value, name: &[u8]) -> Option<Value> {
        let h = match deref(obj) {
            Value::Object(h) => h,
            _ => return None,
        };
        let key = self.declared_prop_key(&h, name);
        let v = h.borrow().props().get(&key).cloned();
        v
    }

    fn object_props_mangled(&self, obj: &ObjectHandle) -> PhpArray {
        match self.object_to_array_mangled(obj) {
            Value::Array(a) => a,
            _ => PhpArray::new(),
        }
    }

    fn object_props_dup(&self, obj: &ObjectHandle) -> PhpArray {
        match self.object_cast_array(obj) {
            Value::Array(a) => a,
            _ => PhpArray::new(),
        }
    }

    fn reflect_invoke(
        &mut self,
        obj: &Value,
        class: &[u8],
        method: &[u8],
        args: Value,
    ) -> Result<Value, Thrown> {
        let cls = self.resolve_class_by_name(class)?;
        let shown = || format!("{}::{}", lossless(class), lossless(method));
        let found = self.lookup_method(cls, method);
        let Some(m) = found.or_else(|| self.hook_method(cls, method).map(|(m, _)| m)) else {
            if let Some(callee) = self.enum_static(cls, method) {
                let (argv, named) = self.split_call_args(args.clone())?;
                let lc = method.to_ascii_lowercase();
                let argv = self.enum_builtin_args(cls, &lc, argv, named)?;
                return self.run_callee(callee, argv, None, false);
            }
            return Err(Thrown::error(
                "ReflectionException",
                format!("Method {}() does not exist", shown()),
            ));
        };
        let place = |vm: &mut Self| -> Result<Vec<Value>, Thrown> {
            // zend_call_function's own wording (no unpacking here).
            let (argv, named) = vm.split_call_args(args.clone()).map_err(|_| {
                Thrown::error(
                    "Error",
                    "Cannot use positional argument after named argument",
                )
            })?;
            let this = match deref(obj) {
                Value::Object(h) if !m.is_static => Some(h),
                _ => None,
            };
            let of = (Some(m.defining_class), this.as_ref());
            let argv = vm.place_named_args(&m.proto, of, argv, named)?;
            // zend_call_function: a value for a by-reference parameter.
            let name = format!(
                "{}::{}",
                lossless(vm.class(m.defining_class).name.as_bytes()),
                lossless(m.proto.name.as_bytes())
            );
            vm.wrap_by_ref_args(&m.proto, &name, argv)
        };
        if m.is_static {
            // ReflectionMethod passes the class it reflects (php's
            // intern->ce) for a static method: the called scope.
            let scope = match deref(obj) {
                Value::Str(n) => self
                    .resolve_class_by_name(n.as_bytes())
                    .ok()
                    .filter(|&c| c == cls || self.class(c).ancestors.contains(&cls))
                    .unwrap_or(cls),
                _ => cls,
            };
            let args = place(self)?;
            return self.call_sync(&m, None, scope, args);
        }
        match deref(obj) {
            Value::Object(h) => {
                let oc = h.borrow().class;
                if oc != m.defining_class && !self.class(oc).ancestors.contains(&m.defining_class) {
                    return Err(Thrown::error(
                        "ReflectionException",
                        "Given object is not an instance of the class this method was declared in",
                    ));
                }
                let args = place(self)?;
                self.call_sync(&m, Some(h), oc, args)
            }
            // A closure is a Closure object: bindTo()/call() run on it.
            Value::Closure(cd) if Some(cls) == self.closure_class() => {
                let (argv, named) = self.split_call_args(args.clone())?;
                self.closure_method_named(&Value::Closure(cd), method, argv, named)
            }
            _ => Err(Thrown::error(
                "ReflectionException",
                format!(
                    "Trying to invoke non static method {}() without an object",
                    shown()
                ),
            )),
        }
    }

    fn object_class_name(&self, obj: &Value) -> Option<Vec<u8>> {
        let h = match obj {
            Value::Object(h) => h,
            Value::Ref(r) => match &*r.borrow() {
                Value::Object(h) => return self.class_name(h.borrow().class),
                _ => return None,
            },
            _ => return None,
        };
        self.class_name(h.borrow().class)
    }

    fn is_callable_value(&self, callable: &Value) -> bool {
        self.resolve_callable(callable).is_ok()
    }

    fn callable_error(&self, callable: &Value) -> Option<builtins::NotCallable> {
        let e = self.resolve_callable(callable).err()?;
        Some(builtins::NotCallable(e))
    }

    fn check_callable(
        &mut self,
        callable: &Value,
    ) -> Result<Option<builtins::NotCallable>, Thrown> {
        Ok(self.check_callable_ex(callable, false)?.err())
    }

    fn check_callable_noted(
        &mut self,
        callable: &Value,
    ) -> (
        Result<Option<builtins::NotCallable>, Thrown>,
        Option<Option<builtins::NotCallable>>,
    ) {
        self.callable_refused = None;
        let r = rhp_builtins::Host::check_callable(self, callable);
        (r, self.callable_refused.take())
    }

    fn wrap_callable(&self, callable: Value) -> Value {
        self.closure_over(callable, rhp_values::alloc_object_id())
    }

    fn keep_callable(&self, callable: Value) -> Value {
        self.closure_over(callable, 0)
    }
}

impl Vm {
    /// A Closure with handle `id` (0: none) that calls `callable` in the
    /// calling scope.
    fn closure_over(&self, callable: Value, id: u32) -> Value {
        let (scope, called, _) = self.callable_scope();
        // zend_create_closure_from_callable binds the fcc's object.
        let this = match self.resolve_callable(&callable) {
            Ok(
                crate::calls::Callee::Method(_, this, _) | crate::calls::Callee::Magic(_, this, ..),
            ) => this,
            _ => None,
        };
        Value::Closure(Rc::new(rhp_values::ClosureData {
            fnidx: u32::MAX,
            captures: Vec::new(),
            bound_this: this,
            bound_class: scope,
            bound_static: called,
            wrapped: Some(Box::new(callable)),
            id,
            statics: Default::default(),
            weakly_referenced: Default::default(),
            gc_buffered: Default::default(),
        }))
    }
}

/// The word php uses in "Cannot instantiate {abstract class|interface|enum} X".
fn kind_word(kind: ClassKind) -> &'static str {
    match kind {
        ClassKind::Interface => "interface",
        ClassKind::Trait => "trait",
        ClassKind::Enum => "enum",
        ClassKind::Class => "abstract class",
    }
}

/// Built-in wrappers served outside the `wrappers` table (`php://`, `data:`,
/// `http(s)://`).
fn outside_map_wrapper(scheme: &[u8]) -> bool {
    matches!(
        scheme,
        b"php" | b"data" | b"http" | b"https" | b"ftp" | b"ftps"
    )
}

/// The stream operations without the filter layer.
impl Vm {
    pub(crate) fn stream_write_unfiltered(&mut self, res: &Value, data: &[u8]) -> Option<usize> {
        if let Some(n) = self.with_user(res, |s, vm| s.write(vm, data)) {
            return (n >= 0).then_some(n as usize);
        }
        let id = res_id(res)?;
        // php_stream_rfc2397_ops and the directory ops have no write
        // (phar's has one, which fails)
        if self.streams.record(id).is_some_and(|s| {
            s.data_url.is_some()
                || matches!(&s.state, StreamState::Dir { url, .. } if !url.starts_with(b"phar:"))
        }) {
            if data.is_empty() {
                return Some(0);
            }
            let msg = "Stream is not writable";
            self.stream_error(StreamError::notice(Code::NotWritable, OF_STREAM, msg));
            return None;
        }
        if !self.spill_temp_stream(id, data.len()) {
            return Some(0);
        }
        if self.streams.record(id).is_some_and(|s| s.output) {
            // php_stream_output_write
            self.write_out(data);
        }
        enum Act {
            Out,
            Err,
            Buf,
            No,
        }
        let act = match self.streams.get_mut(&id)? {
            StreamState::Stdout => Act::Out,
            StreamState::Stderr => Act::Err,
            StreamState::Mem { .. } | StreamState::FileWrite { .. } => Act::Buf,
            StreamState::File(f) => return f.write(data),
            StreamState::Ops(s) => return s.write(data),
            StreamState::Fd(f) => {
                let r = f.write(data);
                let send_error = f.take_send_error();
                self.deliver_stream_events(res);
                if let Some(e) = send_error {
                    let msg = format!(
                        "Send of {} bytes failed with errno={} {}",
                        e.count,
                        e.errno,
                        builtins::main::streams::strerror(e.errno)
                    );
                    let e = StreamError::warning(Code::NetworkSendFailed, OF_STREAM, msg);
                    self.stream_error(e);
                }
                return r;
            }
            StreamState::Stdin => {
                // (opened for reading: php_stdiop_write's error)
                if !data.is_empty() {
                    builtins::main::streams::plain_wrapper::write_refused(data.len());
                }
                return data.is_empty().then_some(0);
            }
            StreamState::Dir { .. } | StreamState::User(_) => Act::No,
        };
        match act {
            Act::Out | Act::Err => {
                let n = match act {
                    Act::Out => self.emit_raw_stdout(data),
                    _ => self.sapi.sapi.write_stderr_stream(data),
                };
                // (a failed write queued its notice; EAGAIN is 0 bytes)
                let failed = n < data.len() && builtins::main::streams::plain_wrapper::has_diags();
                return (n > 0 || !failed).then_some(n);
            }
            Act::Buf => match self.streams.get_mut(&id)? {
                StreamState::Mem {
                    mode: MemMode::ReadOnly,
                    ..
                } => return None,
                StreamState::Mem {
                    buf,
                    pos,
                    skew,
                    mode: MemMode::Append,
                    ..
                } => {
                    // Append mode writes at the end; php's position still
                    // just advances by the bytes written.
                    let tell = *pos as i64 + *skew + data.len() as i64;
                    buf.extend_from_slice(data);
                    *pos = buf.len();
                    *skew = tell - *pos as i64;
                }
                StreamState::Mem { buf, pos, .. } => {
                    // php://memory writes at the current position.
                    let end = pos.saturating_add(data.len());
                    if end > buf.len() {
                        // zend_string_frealloc(…, fallible)
                        if !rhp_values::mem::reserve_realloc(
                            rhp_values::mem::zstr_size(buf.len()),
                            rhp_values::mem::zstr_size(end),
                        ) {
                            return None;
                        }
                        buf.resize(end, 0);
                    }
                    buf[*pos..end].copy_from_slice(data);
                    *pos = end;
                }
                StreamState::FileWrite { buf, .. } => buf.extend_from_slice(data),
                _ => {}
            },
            Act::No => return None,
        }
        Some(data.len())
    }

    pub(crate) fn stream_read_unfiltered(&mut self, res: &Value, len: i64) -> Option<Vec<u8>> {
        if let Some(r) = self.with_user(res, |s, vm| {
            if len < 0 {
                Some(s.copy_to_mem(vm, None).unwrap_or_default())
            } else {
                s.read(vm, len as usize)
            }
        }) {
            return r;
        }
        let id = res_id(res)?;
        if let Some(StreamState::Ops(s)) = self.streams.get_mut(&id) {
            let r = if len < 0 {
                Some(s.read_all())
            } else {
                s.read(len as usize)
            };
            self.raise_ops_stream_diags(id);
            return r;
        }
        let filled = self.streams.record(id).and_then(|r| r.mem_buffered);
        match self.streams.get_mut(&id)? {
            StreamState::Mem {
                buf,
                pos,
                eof,
                temp,
                ..
            } => {
                let avail = buf.len().saturating_sub(*pos);
                let take = if len < 0 {
                    avail
                } else {
                    (len as usize).min(avail)
                };
                // _php_stream_read keeps reading memory streams until the
                // request is met, so a short read hits the end and sets eof.
                if len < 0 || take < len as usize {
                    *eof = true;
                }
                // A position past the end (fseek beyond EOF) reads nothing.
                let out = buf.get(*pos..*pos + take).unwrap_or_default().to_vec();
                *pos += take;
                // php://temp reads on from its inner stream when a line read
                // fills the buffer: that one met the end already.
                if temp.is_some() && *pos >= buf.len() && filled >= Some(buf.len()) {
                    *eof = true;
                }
                Some(out)
            }
            StreamState::File(f) => {
                if len < 0 {
                    f.read_all()
                } else {
                    f.read(len as usize)
                }
            }
            StreamState::Fd(f) => {
                let r = if len < 0 {
                    Some(f.read_all(-1))
                } else {
                    f.read(len as usize)
                };
                self.deliver_stream_events(res);
                r
            }
            StreamState::Stdin => {
                let f = self.stdin_stream()?;
                if len < 0 {
                    Some(f.read_all(-1))
                } else {
                    f.read(len as usize)
                }
            }
            StreamState::Stdout | StreamState::Stderr => {
                builtins::main::streams::plain_wrapper::read_refused(8192);
                None
            }
            // (only a whole entry can be read)
            StreamState::Dir { .. } if len >= 0 => None,
            _ => Some(Vec::new()),
        }
    }

    pub(crate) fn stream_eof_unfiltered(&self, res: &Value) -> bool {
        match res_id(res).and_then(|id| self.streams.get(&id)) {
            // Wrapper-backed buffers (phar://) are buffered streams in php: eof once everything has been consumed.
            Some(StreamState::Mem { buf, pos, .. })
                if res_id(res)
                    .and_then(|id| self.streams.record(id))
                    .is_some_and(|s| s.origin.is_some()) =>
            {
                *pos >= buf.len()
            }
            // php://memory and php://temp are unbuffered: eof is the flag a
            // read sets when it runs out of data.
            Some(StreamState::Mem { eof, .. }) => *eof,
            Some(StreamState::File(f)) => f.eof(),
            Some(StreamState::Fd(f)) => f.eof(),
            Some(StreamState::Ops(s)) => s.eof(),
            Some(StreamState::Stdin) => self.stdin_reader.as_ref().is_some_and(|f| f.eof()),
            Some(StreamState::Dir { .. }) => false,
            Some(StreamState::Stdout | StreamState::Stderr | StreamState::FileWrite { .. }) => {
                false
            }
            _ => true,
        }
    }

    pub(crate) fn stream_seek_unfiltered(&mut self, res: &Value, offset: i64, whence: i32) -> bool {
        if let Some(r) = self.with_user(res, |s, vm| s.seek(vm, offset, whence)) {
            return r == 0;
        }
        let Some(id) = res_id(res) else { return false };
        match self.streams.get_mut(&id) {
            Some(StreamState::File(f)) => f.seek(offset, whence),
            Some(StreamState::Fd(f)) => f.seek(offset, whence),
            Some(StreamState::Ops(s)) => {
                let ok = s.seek(offset, whence) == 0;
                self.raise_ops_stream_diags(id);
                ok
            }
            Some(StreamState::Stdin) => match self.stdin_stream() {
                Some(f) => f.seek(offset, whence),
                None => false,
            },
            Some(StreamState::Dir {
                entries,
                pos,
                at,
                url,
            }) => {
                let phar = url.starts_with(b"phar:");
                crate::streams::seek_dir(entries.len(), (pos, at), phar, offset, whence)
            }
            Some(StreamState::Mem {
                buf,
                pos,
                skew,
                eof,
                temp,
                ..
            }) => {
                // _php_stream_seek + php_stream_memory_seek: a negative
                // SEEK_SET fails without touching the stream; SEEK_CUR is
                // turned into a SEEK_SET past that check, so a negative
                // target reaches the memory stream, which resets its offset
                // to 0 and php's position to -1 (as any other failure does).
                // A temp stream (php://temp, data:) seeks its inner memory
                // stream with SEEK_SET, so there it fails untouched. Seeking
                // past the end is allowed (the next write zero-fills).
                let target = match whence {
                    0 if offset < 0 => return false,
                    0 => offset,
                    1 => {
                        let t = (*pos as i64 + *skew).saturating_add(offset);
                        if t < 0 && temp.is_some() {
                            return false;
                        }
                        t
                    }
                    // (past PTRDIFF_MAX the position is negative)
                    2 if offset > 0 => {
                        *pos = (buf.len() as i64).wrapping_add(offset) as usize;
                        *skew = 0;
                        *eof = false;
                        return true;
                    }
                    2 => (buf.len() as i64).saturating_add(offset),
                    _ => {
                        *skew = 0;
                        return false;
                    }
                };
                if target < 0 {
                    *pos = 0;
                    *skew = -1;
                    return false;
                }
                *pos = target as usize;
                *skew = 0;
                *eof = false;
                true
            }
            _ => false,
        }
    }

    pub(crate) fn stream_tell_unfiltered(&mut self, res: &Value) -> Option<i64> {
        if let Some(r) = self.with_user_free(res, |s, _| s.tell()) {
            return Some(r);
        }
        match self.streams.get(&res_id(res)?)? {
            StreamState::File(f) => Some(f.tell()).filter(|&p| p != -1),
            // php's ftell(): false while the stream position is -1.
            StreamState::Fd(f) => Some(f.tell()).filter(|&p| p != -1),
            StreamState::Ops(s) => Some(s.tell()).filter(|&p| p != -1),
            // php's position starts at -1 on a pipe or a terminal (ftell
            // false), where the lseek at open failed; reads still add to it.
            StreamState::Stdin => Some(self.stdin_reader.as_ref().map_or_else(
                || builtins::main::streams::plain_wrapper::fd_initial_position(0),
                |f| f.tell(),
            ))
            .filter(|&p| p != -1),
            StreamState::Stdout => Some(
                builtins::main::streams::plain_wrapper::fd_initial_position(1),
            )
            .filter(|&p| p != -1),
            StreamState::Stderr => Some(
                builtins::main::streams::plain_wrapper::fd_initial_position(2),
            )
            .filter(|&p| p != -1),
            StreamState::Mem { pos, skew, .. } => {
                // ftell() is false while php's position is -1 (failed seek).
                let t = *pos as i64 + *skew;
                (t != -1).then_some(t)
            }
            StreamState::FileWrite { buf, .. } => Some(buf.len() as i64),
            StreamState::Dir { at, .. } => Some(*at),
            _ => Some(0),
        }
    }

    pub(crate) fn stream_rewind_unfiltered(&mut self, res: &Value) -> bool {
        match res_id(res).and_then(|id| self.streams.get_mut(&id)) {
            Some(StreamState::Mem { pos, skew, eof, .. }) => {
                *pos = 0;
                *skew = 0;
                *eof = false;
                true
            }
            Some(StreamState::Dir {
                entries,
                pos,
                at,
                url,
            }) => {
                let phar = url.starts_with(b"phar:");
                crate::streams::seek_dir(entries.len(), (pos, at), phar, 0, 0)
            }
            Some(StreamState::File(f)) => f.rewind(),
            Some(StreamState::Fd(f)) => f.seek(0, 0),
            Some(StreamState::Ops(s)) => s.seek(0, 0) == 0,
            Some(StreamState::Stdin) => match self.stdin_stream() {
                Some(f) => f.seek(0, 0),
                None => false,
            },
            Some(StreamState::Stdout | StreamState::Stderr) => false,
            _ => true,
        }
    }

    pub(crate) fn stream_flush_unfiltered(&mut self, res: &Value) -> bool {
        if let Some(r) = self.with_user(res, |s, vm| s.flush(vm)) {
            return r == 0;
        }
        let Some(id) = res_id(res) else { return false };
        if let Some(StreamState::FileWrite { buf, url }) = self.streams.get(&id) {
            let (buf, url) = (buf.clone(), url.clone());
            return self
                .wrapper_for(&url)
                .and_then(|w| w.put_contents(&url, &buf))
                .is_some();
        }
        if let Some(StreamState::Ops(s)) = self.streams.get_mut(&id) {
            return s.flush();
        }
        true
    }

    pub(crate) fn stream_push_back_unfiltered(&mut self, res: &Value, data: &[u8]) -> bool {
        let Some(id) = res_id(res) else { return false };
        match self.streams.get_mut(&id) {
            Some(StreamState::Fd(f)) => f.push_back(data),
            Some(StreamState::File(f)) => f.push_back(data),
            Some(StreamState::Mem { pos, .. }) if *pos >= data.len() => *pos -= data.len(),
            _ => return false,
        }
        true
    }
}
