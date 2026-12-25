//! sodium_crypto_xof_*: SHAKE and TurboSHAKE, in one call and with a state
//! object (libsodium 1.0.21+; php has neither the functions nor the
//! classes with an older one).

use std::cell::RefCell;
use std::ffi::{c_int, c_void};
use std::rc::Rc;

use rhp_values::{ObjectHandle, Value};

use super::{arg_err, iarg, ok, pname, sys, zarg, Aligned};
use crate::zend::object_handlers::{
    object_of, payload, payload_of, set_payload, ClassHandlers, CloneObj, ObjectHandlers,
};
use crate::zend::zpp::{int_or_null_param, zval_value_name};
use crate::{Host, Thrown};

/// One extendable-output function.
struct Xof {
    /// The functions' prefix.
    f: &'static str,
    /// Its state class.
    class: &'static str,
    one_shot: unsafe extern "C" fn(*mut u8, usize, *const u8, u64) -> c_int,
    init: unsafe extern "C" fn(*mut c_void) -> c_int,
    init_domain: unsafe extern "C" fn(*mut c_void, u8) -> c_int,
    update: unsafe extern "C" fn(*mut c_void, *const u8, u64) -> c_int,
    squeeze: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> c_int,
}

/// A state object's payload (php's `php_sodium_crypto_xof_*_state`).
struct State {
    /// Which class it belongs to.
    class: &'static str,
    state: RefCell<Box<Aligned>>,
}

/// `clone_obj`: the copy continues from the same state on its own.
fn clone_state(_: &mut dyn Host, from: &ObjectHandle, to: &ObjectHandle) -> Result<(), Thrown> {
    if let Some(s) = payload_of::<State>(from) {
        let copy = Aligned::from(&s.state.borrow().0);
        set_payload(
            to,
            Rc::new(State {
                class: s.class,
                state: RefCell::new(copy),
            }),
        );
    }
    Ok(())
}

static HANDLERS: ObjectHandlers = ObjectHandlers {
    clone_obj: CloneObj::Custom(clone_state),
    ..ObjectHandlers::STD
};

const fn handlers(class: &'static str) -> ClassHandlers {
    ClassHandlers {
        class,
        handlers: &HANDLERS,
        create_object: true,
    }
}

/// The state classes' handlers, for ext/mod.rs's `class_handlers()`.
#[allow(dead_code)]
pub(crate) static CLASSES: &[ClassHandlers] = &[
    handlers(SHAKE128.class),
    handlers(SHAKE256.class),
    handlers(TURBOSHAKE128.class),
    handlers(TURBOSHAKE256.class),
];

impl Xof {
    /// `zend_string_alloc(out_len)` filled by `run`.
    fn output(
        &self,
        f: &str,
        n: usize,
        len: i64,
        run: impl FnOnce(*mut u8, usize) -> c_int,
    ) -> Result<Value, Thrown> {
        if len <= 0 {
            return Err(arg_err(f, n, "must be greater than 0"));
        }
        let len = len as usize;
        if !super::emalloc_check(len) {
            return Ok(Value::Null);
        }
        let mut out = vec![0u8; len];
        ok(run(out.as_mut_ptr(), len))?;
        Ok(Value::str(out))
    }

    fn hash(&self, host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
        let len = iarg(host, args, 0, self.f)?;
        let msg = zarg(host, args, 1, self.f)?;
        let m = msg.as_bytes();
        self.output(self.f, 1, len, |out, n| unsafe {
            (self.one_shot)(out, n, m.as_ptr(), m.len() as u64)
        })
    }

    fn new_state(&self, host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
        let f = format!("{}_init", self.f);
        let domain = int_or_null_param(host, args, 0, &f, "domain")?;
        // The object comes first, as in php: a refused domain has used its
        // handle.
        let obj = host
            .instantiate(self.class.as_bytes(), Vec::new())
            .ok_or_else(|| Thrown::unsupported(&f, "cannot instantiate the state class"))?;
        let mut st = Aligned::from(&[]);
        match domain {
            None => ok(unsafe { (self.init)(st.ptr()) })?,
            Some(d @ 0x01..=0x7f) => ok(unsafe { (self.init_domain)(st.ptr(), d as u8) })?,
            Some(_) => return Err(arg_err(&f, 1, "must be between 0x01 and 0x7f")),
        }
        if let Some(h) = object_of(&obj) {
            set_payload(
                &h,
                Rc::new(State {
                    class: self.class,
                    state: RefCell::new(st),
                }),
            );
        }
        Ok(obj)
    }

    /// The state object that is argument 1.
    fn state(&self, host: &dyn Host, args: &[Value], f: &str) -> Result<Rc<State>, Thrown> {
        let v = args.first().map_or(Value::Null, super::deref);
        payload::<State>(&v)
            .filter(|s| s.class == self.class)
            .ok_or_else(|| {
                Thrown::type_error(format!(
                    "{f}(): Argument #1 (${}) must be of type {}, {} given",
                    pname(f, 1),
                    self.class,
                    zval_value_name(host, &v)
                ))
            })
    }

    fn absorb(&self, host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
        let f = format!("{}_update", self.f);
        let st = self.state(host, args, &f)?;
        let msg = zarg(host, args, 1, &f)?;
        let m = msg.as_bytes();
        ok(unsafe { (self.update)(st.state.borrow_mut().ptr(), m.as_ptr(), m.len() as u64) })?;
        Ok(Value::Null)
    }

    fn squeeze_out(&self, host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
        let f = format!("{}_squeeze", self.f);
        let st = self.state(host, args, &f)?;
        let len = iarg(host, args, 1, &f)?;
        self.output(&f, 2, len, |out, n| unsafe {
            (self.squeeze)(st.state.borrow_mut().ptr(), out, n)
        })
    }
}

macro_rules! xof {
    ($xof:ident $f:literal $class:literal
     $one_shot:ident $init:ident $init_domain:ident $update:ident $squeeze:ident:
     $fn_hash:ident $fn_init:ident $fn_update:ident $fn_squeeze:ident) => {
        const $xof: Xof = Xof {
            f: $f,
            class: $class,
            one_shot: sys::$one_shot,
            init: sys::$init,
            init_domain: sys::$init_domain,
            update: sys::$update,
            squeeze: sys::$squeeze,
        };
        pub(super) fn $fn_hash(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            $xof.hash(host, args)
        }
        pub(super) fn $fn_init(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            $xof.new_state(host, args)
        }
        pub(super) fn $fn_update(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            $xof.absorb(host, args)
        }
        pub(super) fn $fn_squeeze(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            $xof.squeeze_out(host, args)
        }
    };
}

xof!(SHAKE128 "sodium_crypto_xof_shake128" "SodiumCryptoXofShake128State"
    rhp_sodium_xof_shake128 rhp_sodium_xof_shake128_init
    rhp_sodium_xof_shake128_init_with_domain rhp_sodium_xof_shake128_update
    rhp_sodium_xof_shake128_squeeze:
    fn_shake128 fn_shake128_init fn_shake128_update fn_shake128_squeeze);
xof!(SHAKE256 "sodium_crypto_xof_shake256" "SodiumCryptoXofShake256State"
    rhp_sodium_xof_shake256 rhp_sodium_xof_shake256_init
    rhp_sodium_xof_shake256_init_with_domain rhp_sodium_xof_shake256_update
    rhp_sodium_xof_shake256_squeeze:
    fn_shake256 fn_shake256_init fn_shake256_update fn_shake256_squeeze);
xof!(TURBOSHAKE128 "sodium_crypto_xof_turboshake128" "SodiumCryptoXofTurboshake128State"
    rhp_sodium_xof_turboshake128 rhp_sodium_xof_turboshake128_init
    rhp_sodium_xof_turboshake128_init_with_domain rhp_sodium_xof_turboshake128_update
    rhp_sodium_xof_turboshake128_squeeze:
    fn_turboshake128 fn_turboshake128_init fn_turboshake128_update fn_turboshake128_squeeze);
xof!(TURBOSHAKE256 "sodium_crypto_xof_turboshake256" "SodiumCryptoXofTurboshake256State"
    rhp_sodium_xof_turboshake256 rhp_sodium_xof_turboshake256_init
    rhp_sodium_xof_turboshake256_init_with_domain rhp_sodium_xof_turboshake256_update
    rhp_sodium_xof_turboshake256_squeeze:
    fn_turboshake256 fn_turboshake256_init fn_turboshake256_update fn_turboshake256_squeeze);
