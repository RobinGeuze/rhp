//! ext/standard/user_filters.c: `php_user_filter`, `StreamBucket`, the
//! `stream_bucket_*` functions, `stream_filter_register` and
//! `stream_get_filters`.

use std::cell::RefCell;
use std::rc::Rc;

use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, Thrown, Value};

use crate::main::streams::filter::{
    self, bucket_linked, bucket_new, bucket_unlink, Brigade, BucketRef, Filter, FilterOps,
    Seekable, Status, PSFS_FLAG_FLUSH_CLOSE,
};
use crate::zend::zpp;
use crate::Host;

const BRIGADE_RES: &str = "userfilter.bucket brigade";
const BUCKET_RES: &str = "userfilter.bucket";

/// The classes, in PHP.
pub(crate) const PRELUDE_PHP: &str = r#"
class php_user_filter {
    public string $filtername = "";
    public mixed $params = "";
    public $stream = null;
    public function filter($in, $out, &$consumed, bool $closing): int {
        __zpp_arg("php_user_filter::filter", 1, "in", "resource", $in);
        __zpp_arg("php_user_filter::filter", 2, "out", "resource", $out);
        return PSFS_ERR_FATAL;
    }
    public function seek(int $offset, int $whence, int $chain): bool {
        if (func_num_args() > 3) throw new ArgumentCountError('php_user_filter::seek() expects exactly 3 arguments, ' . func_num_args() . ' given');
        return true;
    }
    public function onCreate(): bool {
        if (func_num_args()) throw new ArgumentCountError('php_user_filter::onCreate() expects exactly 0 arguments, ' . func_num_args() . ' given');
        return true;
    }
    public function onClose(): void {
        if (func_num_args()) throw new ArgumentCountError('php_user_filter::onClose() expects exactly 0 arguments, ' . func_num_args() . ' given');
    }
}
final class StreamBucket {
    public $bucket;
    public string $data;
    public int $datalen;
    public int $dataLength;
}
"#;

thread_local! {
    /// BG(user_filter_map): filter pattern -> class, in order.
    static USER_FILTERS: RefCell<Vec<(Vec<u8>, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
}

/// PHP_RSHUTDOWN(user_filters): the streams closed after it make no new
/// filters.
pub(crate) fn rshutdown() {
    USER_FILTERS.with(|m| m.borrow_mut().clear());
}

pub(crate) fn reset_state() {
    USER_FILTERS.with(|m| m.borrow_mut().clear());
    filter::reset_state();
}

/// A user filter: the object of the registered class.
#[derive(Clone)]
struct UserFilter {
    obj: Value,
    /// `thisfilter->buffer`: input a PSFS_FEED_ME call left, for the next.
    kept: Brigade,
}

fn call_if_exists(host: &mut dyn Host, obj: &Value, method: &str) -> Option<Result<Value, Thrown>> {
    let Value::Object(h) = obj else { return None };
    let cid = h.borrow().class;
    if !host.class_has_method(cid, method.as_bytes()) {
        return None;
    }
    let mut pair = PhpArray::new();
    pair.push(obj.clone());
    pair.push(Value::str(method));
    Some(host.call_callable(&Value::Array(pair), &[]))
}

impl FilterOps for UserFilter {
    fn filter(
        &mut self,
        host: &mut dyn Host,
        stream: &Value,
        inb: &Brigade,
        outb: &Brigade,
        consumed: Option<&mut usize>,
        flags: i32,
    ) -> Status {
        // userfilter_filter: the script must not close the stream meanwhile
        // (it may from an error handler a built-in filter's warning runs).
        let was = host.stream_no_fclose(stream, true);
        let status = self.run(host, stream, inb, outb, consumed, flags);
        host.stream_no_fclose(stream, was);
        status
    }

    fn label(&self) -> &'static str {
        "user-filter"
    }

    /// userfilter_seek.
    fn seek(
        &mut self,
        host: &mut dyn Host,
        stream: &Value,
        offset: i64,
        whence: i32,
        chain: i64,
    ) -> bool {
        let Value::Object(h) = self.obj.clone() else {
            return false;
        };
        // A class without the method (it need not extend php_user_filter)
        // follows anywhere.
        let cid = h.borrow().class;
        if !host.class_has_method(cid, b"seek") {
            return true;
        }
        let was = host.stream_no_fclose(stream, true);
        let ok = match self.assign_stream(host, stream) {
            Err(t) => {
                host.set_pending_throw(t);
                false
            }
            Ok(assigned) => {
                let args = vec![
                    Value::Int(offset),
                    Value::Int(whence.into()),
                    Value::Int(chain),
                ];
                // zend_call_function does nothing while an exception is pending.
                let ok = !host.has_pending_throw()
                    && match host.call_method(&h, b"seek", args) {
                        Ok(v) => conv::to_bool(&deref(&v)),
                        Err(t) => {
                            host.set_pending_throw(t);
                            false
                        }
                    };
                if assigned {
                    self.unassign_stream(host);
                }
                ok
            }
        };
        host.stream_no_fclose(stream, was);
        ok
    }

    fn shared(&self) -> Option<Box<dyn FilterOps>> {
        Some(Box::new(self.clone()))
    }

    fn dtor(&mut self, host: &mut dyn Host) {
        self.kept.clear();
        let obj = std::mem::replace(&mut self.obj, Value::Null);
        if host.has_pending_throw() {
            return;
        }
        if let Some(Err(t)) = call_if_exists(host, &obj, "onclose") {
            host.set_pending_throw(t);
        }
    }
}

/// `zval_get_long`, an exception staying pending.
fn get_long(host: &mut dyn Host, v: &Value) -> i64 {
    zpp::zval_get_long(host, v).unwrap_or_else(|t| {
        host.set_pending_throw(t);
        0
    })
}

/// `call_user_function(NULL, obj, "filter", ...)`: a class need not have the
/// method, nor let everybody call it. With no code running (the stream closes
/// at the end of the request) the error is a fatal one.
fn call_filter(host: &mut dyn Host, callable: &Value, args: &[Value]) -> Result<Value, Thrown> {
    if let Some(why) = host.check_callable(callable)? {
        let class = match callable {
            Value::Array(a) => a
                .get(&rhp_values::ArrayKey::Int(0))
                .and_then(|o| host.object_class_name(o))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let msg = format!(
            "Invalid callback {}::filter, {why}",
            String::from_utf8_lossy(&class)
        );
        return Err(match host.executing_line() {
            0 => host.fatal_error(msg.as_bytes()),
            _ => Thrown::error("Error", msg),
        });
    }
    host.call_callable(callable, args)
}

impl UserFilter {
    /// userfilter_assign_stream: give the object a hook back to the stream.
    /// Whether it has the property to unset again afterwards.
    fn assign_stream(&self, host: &mut dyn Host, stream: &Value) -> Result<bool, Thrown> {
        if !host.object_prop_exists_as(&self.obj, b"stream") {
            return Ok(false);
        }
        let class = host.object_class_name(&self.obj).unwrap_or_default();
        host.reflect_set_prop(&self.obj, &class, b"stream", stream.clone())?;
        Ok(true)
    }

    /// Don't keep the stream alive through the object.
    fn unassign_stream(&self, host: &mut dyn Host) {
        let class = host.object_class_name(&self.obj).unwrap_or_default();
        let pending = host.has_pending_throw();
        if let Err(t) = host.reflect_set_prop(&self.obj, &class, b"stream", Value::Null) {
            if !pending {
                host.set_pending_throw(t);
            }
        }
    }

    fn run(
        &mut self,
        host: &mut dyn Host,
        stream: &Value,
        inb: &Brigade,
        outb: &Brigade,
        consumed: Option<&mut usize>,
        flags: i32,
    ) -> Status {
        let fname_warn = |host: &mut dyn Host, msg: &str| {
            filter::filter_warning(host, crate::E_WARNING, msg);
        };
        // zend_call_function does nothing while an exception is pending.
        if host.unclean_shutdown() || host.has_pending_throw() {
            return Status::ErrFatal;
        }
        if !matches!(self.obj, Value::Object(_)) {
            return Status::ErrFatal;
        }
        let has_stream = match self.assign_stream(host, stream) {
            Ok(b) => b,
            Err(t) => {
                host.set_pending_throw(t);
                if !inb.is_empty() {
                    fname_warn(
                        host,
                        "Unprocessed filter buckets remaining on input brigade",
                    );
                    inb.clear();
                }
                return Status::ErrFatal;
            }
        };
        // Re-present input kept back by a previous PSFS_FEED_ME.
        for b in self.kept.take_all().iter().rev() {
            inb.prepend(b);
        }
        let in_res = host.resource_insert(BRIGADE_RES, Box::new(inb.clone()));
        let out_res = host.resource_insert(BRIGADE_RES, Box::new(outb.clone()));
        let consumed_ref = Rc::new(RefCell::new(match &consumed {
            Some(c) => Value::Int(**c as i64),
            None => Value::Null,
        }));
        let mut pair = PhpArray::new();
        pair.push(self.obj.clone());
        pair.push(Value::str("filter"));
        let args = [
            in_res.clone(),
            out_res.clone(),
            Value::Ref(consumed_ref.clone()),
            Value::Bool(flags & PSFS_FLAG_FLUSH_CLOSE != 0),
        ];
        let mut ret = Status::ErrFatal;
        match call_filter(host, &Value::Array(pair), &args) {
            Ok(v) => {
                ret = Status::from_long(get_long(host, &v));
            }
            Err(t) if !t.is_catchable() => {
                // zend_error_noreturn: nothing more runs.
                host.set_pending_throw(t);
                inb.clear();
                return ret;
            }
            Err(t) => host.set_pending_throw(t),
        }
        if let Some(c) = consumed {
            let v = consumed_ref.borrow().clone();
            *c = get_long(host, &v) as usize;
        }
        if !inb.is_empty() {
            if ret == Status::FeedMe && flags & PSFS_FLAG_FLUSH_CLOSE == 0 {
                // Keep the input for the next call.
                for b in inb.take_all() {
                    self.kept.append(&b);
                }
            } else {
                fname_warn(
                    host,
                    "Unprocessed filter buckets remaining on input brigade",
                );
                inb.clear();
            }
        }
        // The filter could have broken the contract and added buckets anyway.
        if ret != Status::PassOn {
            outb.clear();
        }
        if has_stream {
            self.unassign_stream(host);
        }
        host.resource_remove(&in_res);
        host.resource_remove(&out_res);
        ret
    }
}

/// `user_filter_factory_create`.
pub(crate) fn create(host: &mut dyn Host, name: &[u8], params: Option<&Value>) -> Option<Filter> {
    let class = USER_FILTERS.with(|m| {
        let m = m.borrow();
        let find = |p: &[u8]| m.iter().find(|(n, _)| n == p).map(|(_, c)| c.clone());
        find(name).or_else(|| filter::wildcards(name).iter().find_map(|w| find(w)))
    })?;
    let obj = match host.reflect_new_instance(&class, Vec::new(), false) {
        Ok(o) => o,
        Err(t) => {
            host.set_pending_throw(t);
            return None;
        }
    };
    let scope = host
        .caller_scope()
        .and_then(|c| host.class_name(c))
        .unwrap_or_default();
    let params = params.map(deref).unwrap_or(Value::Null);
    for (prop, val) in [(&b"filtername"[..], Value::str(name)), (b"params", params)] {
        // add_property_*: written from the calling scope.
        // An exception of the first must not stop the second.
        let held = host.take_pending_throw();
        let written = host.reflect_set_prop(&obj, &scope, prop, val);
        if let Some(t) = held {
            host.set_pending_throw(t);
        }
        if let Err(t) = written {
            host.set_pending_throw(t);
        }
    }
    match call_if_exists(host, &obj, "oncreate") {
        Some(Ok(Value::Bool(false))) => return None,
        Some(Err(t)) => host.set_pending_throw(t),
        _ => {}
    }
    let ops = UserFilter {
        obj,
        kept: Brigade::new(),
    };
    Some(Filter::new(ops, Seekable::Check, Seekable::Check))
}

fn brigade_arg(host: &mut dyn Host, args: &[Value], fname: &str) -> Result<Brigade, Thrown> {
    let v = args.first().map(deref).unwrap_or(Value::Null);
    let bad = || {
        Thrown::type_error(format!(
            "{fname}(): supplied resource is not a valid {BRIGADE_RES} resource"
        ))
    };
    let Value::Resource(r) = &v else {
        return Err(Thrown::type_error(format!(
            "{fname}(): Argument #1 ($brigade) must be of type resource, {} given",
            crate::zend::zpp::zval_value_name(host, &v)
        )));
    };
    if r.type_name != BRIGADE_RES {
        return Err(bad());
    }
    host.resource_get(&v)
        .and_then(|b| b.downcast_ref::<Brigade>())
        .cloned()
        .ok_or_else(bad)
}

/// A `StreamBucket` object for `bucket` (a new bucket resource).
fn bucket_object(host: &mut dyn Host, bucket: BucketRef) -> Value {
    let data = bucket.borrow().buf.clone();
    let len = data.len() as i64;
    let res = host.resource_insert(BUCKET_RES, Box::new(bucket));
    host.instantiate(
        b"StreamBucket",
        vec![
            (b"bucket".to_vec(), res),
            (b"data".to_vec(), Value::str(data)),
            (b"datalen".to_vec(), Value::Int(len)),
            (b"dataLength".to_vec(), Value::Int(len)),
        ],
    )
    .unwrap_or(Value::Null)
}

/// `stream_bucket_make_writeable(resource $brigade): ?StreamBucket`.
fn fn_stream_bucket_make_writeable(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let brigade = brigade_arg(host, args, "stream_bucket_make_writeable")?;
    match brigade.pop() {
        Some(b) => Ok(bucket_object(host, b)),
        None => Ok(Value::Null),
    }
}

/// `php_stream_bucket_attach`.
fn bucket_attach(
    host: &mut dyn Host,
    args: &[Value],
    fname: &str,
    append: bool,
) -> Result<Value, Thrown> {
    let brigade = brigade_arg(host, args, fname)?;
    let obj = args.get(1).map(deref).unwrap_or(Value::Null);
    let res = host
        .reflect_get_prop(&obj, b"StreamBucket", b"bucket")?
        .map(|v| deref(&v))
        .unwrap_or(Value::Null);
    let bad = || {
        Thrown::type_error(format!(
            "{fname}(): supplied resource is not a valid {BUCKET_RES} resource"
        ))
    };
    let bucket = match &res {
        Value::Resource(r) if r.type_name == BUCKET_RES => host
            .resource_get(&res)
            .and_then(|b| b.downcast_ref::<BucketRef>())
            .cloned()
            .ok_or_else(bad)?,
        Value::Resource(_) => return Err(bad()),
        _ => {
            return Err(Thrown::type_error(format!(
                "{fname}(): supplied argument is not a valid {BUCKET_RES} resource"
            )))
        }
    };
    if let Some(data) = host.reflect_get_prop(&obj, b"StreamBucket", b"data")? {
        bucket.borrow_mut().buf = conv::to_string_bytes(&deref(&data));
    }
    if bucket_linked(&bucket) {
        bucket_unlink(&bucket);
    }
    if append {
        brigade.append(&bucket);
    } else {
        brigade.prepend(&bucket);
    }
    Ok(Value::Null)
}

fn fn_stream_bucket_append(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    bucket_attach(host, args, "stream_bucket_append", true)
}

fn fn_stream_bucket_prepend(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    bucket_attach(host, args, "stream_bucket_prepend", false)
}

/// `stream_bucket_new(resource $stream, string $buffer): StreamBucket`.
fn fn_stream_bucket_new(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    crate::ext::standard::file::stream_param(host, args, 0, "stream_bucket_new", "stream")?;
    let data = conv::to_string_bytes(&args.get(1).map(deref).unwrap_or(Value::Null));
    Ok(bucket_object(host, bucket_new(data)))
}

/// `stream_get_filters(): array`.
fn fn_stream_get_filters(_host: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    let mut a = PhpArray::new();
    for n in filter::filter_names() {
        a.push(Value::str(n));
    }
    Ok(Value::Array(a))
}

/// `stream_filter_register(string $filter_name, string $class): bool`.
fn fn_stream_filter_register(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const FNAME: &str = "stream_filter_register";
    let name = zpp::str_arg(host, args, 0, FNAME, "filter_name")?;
    let class = args.get(1).unwrap_or(&Value::Null);
    let class =
        zpp::class_param(host, class, (FNAME, 2, "class"), None, false)?.unwrap_or_default();
    if name.is_empty() {
        return Err(zpp::value_error(
            FNAME,
            1,
            "filter_name",
            "must be a non-empty string",
        ));
    }
    if uninstantiable(host, &class)? {
        return Err(zpp::value_error(
            FNAME,
            2,
            "class",
            "must be a concrete class",
        ));
    }
    if !filter::register_volatile(&name) {
        return Ok(Value::Bool(false));
    }
    USER_FILTERS.with(|m| m.borrow_mut().push((name, class)));
    Ok(Value::Bool(true))
}

/// ZEND_ACC_UNINSTANTIABLE: an interface, trait, enum or abstract class.
fn uninstantiable(host: &mut dyn Host, class: &[u8]) -> Result<bool, Thrown> {
    let kind = host
        .resolve_class_autoload(class)?
        .and_then(|id| host.class_kind(id));
    if kind != Some(rhp_values::ClassKind::Class) {
        return Ok(true);
    }
    Ok(match host.reflect_op(b"class", &[Value::str(class)])? {
        Value::Array(info) => info
            .get(&ArrayKey::from_bytes(b"abstract"))
            .is_some_and(conv::to_bool),
        _ => false,
    })
}

pub fn constants() -> Vec<(&'static str, Value)> {
    let i = Value::Int;
    vec![
        ("PSFS_PASS_ON", i(2)),
        ("PSFS_FEED_ME", i(1)),
        ("PSFS_ERR_FATAL", i(0)),
        ("PSFS_FLAG_NORMAL", i(0)),
        ("PSFS_FLAG_FLUSH_INC", i(1)),
        ("PSFS_FLAG_FLUSH_CLOSE", i(2)),
    ]
}

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            (
                "stream_bucket_make_writeable",
                fn_stream_bucket_make_writeable,
            ),
            ("stream_bucket_append", fn_stream_bucket_append),
            ("stream_bucket_prepend", fn_stream_bucket_prepend),
            ("stream_bucket_new", fn_stream_bucket_new),
            ("stream_get_filters", fn_stream_get_filters),
            ("stream_filter_register", fn_stream_filter_register),
        ],
    );
}
