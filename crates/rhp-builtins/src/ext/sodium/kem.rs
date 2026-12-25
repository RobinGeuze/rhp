//! sodium_crypto_kem_* (X-Wing) and sodium_crypto_kem_mlkem768_*
//! (libsodium 1.0.22+; php has none of them with an older one).

use std::ffi::c_int;

use rhp_values::{PhpArray, PhpStr, Value};

use super::{need, ok, secret, sys, zarg, Secret};
use crate::{Host, Thrown};

/// One key encapsulation mechanism.
struct Kem {
    /// The functions' prefix.
    f: &'static str,
    /// The constants' prefix.
    k: &'static str,
    keypair: unsafe extern "C" fn(*mut u8, *mut u8) -> c_int,
    seed_keypair: unsafe extern "C" fn(*mut u8, *mut u8, *const u8) -> c_int,
    enc: unsafe extern "C" fn(*mut u8, *mut u8, *const u8) -> c_int,
    dec: unsafe extern "C" fn(*mut u8, *const u8, *const u8) -> c_int,
}

const XWING: Kem = Kem {
    f: "sodium_crypto_kem_",
    k: "SODIUM_CRYPTO_KEM_",
    keypair: sys::rhp_sodium_kem_keypair,
    seed_keypair: sys::rhp_sodium_kem_seed_keypair,
    enc: sys::rhp_sodium_kem_enc,
    dec: sys::rhp_sodium_kem_dec,
};

const MLKEM768: Kem = Kem {
    f: "sodium_crypto_kem_mlkem768_",
    k: "SODIUM_CRYPTO_KEM_MLKEM768_",
    keypair: sys::rhp_sodium_mlkem768_keypair,
    seed_keypair: sys::rhp_sodium_mlkem768_seed_keypair,
    enc: sys::rhp_sodium_mlkem768_enc,
    dec: sys::rhp_sodium_mlkem768_dec,
};

impl Kem {
    fn name(&self, what: &str) -> String {
        format!("{}{what}", self.k)
    }

    fn c(&self, what: &str) -> usize {
        super::c(&self.name(what))
    }

    /// Argument `i`, which has to be the constant `what` bytes long.
    fn arg(
        &self,
        host: &mut dyn Host,
        args: &[Value],
        i: usize,
        f: &str,
        what: &str,
    ) -> Result<PhpStr, Thrown> {
        let v = zarg(host, args, i, f)?;
        need(f, i + 1, v.as_bytes(), &self.name(what))?;
        Ok(v)
    }

    /// A key pair: the secret key, then the public key.
    fn new_keypair(&self, seed: Option<&PhpStr>) -> Result<Value, Thrown> {
        let sk_len = self.c("SECRETKEYBYTES");
        secret(sk_len + self.c("PUBLICKEYBYTES"), |sk| unsafe {
            let pk = sk.add(sk_len);
            match seed {
                None => (self.keypair)(pk, sk),
                Some(s) => (self.seed_keypair)(pk, sk, s.as_bytes().as_ptr()),
            }
        })
    }

    fn seed(&self, host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
        let f = format!("{}seed_keypair", self.f);
        let seed = self.arg(host, args, 0, &f, "SEEDBYTES")?;
        self.new_keypair(Some(&seed))
    }

    /// The secret (`secret`) or public half of a key pair.
    fn half(&self, host: &mut dyn Host, args: &[Value], secret: bool) -> Result<Value, Thrown> {
        let f = format!("{}{}key", self.f, if secret { "secret" } else { "public" });
        let pair = self.arg(host, args, 0, &f, "KEYPAIRBYTES")?;
        let (sk, pk) = pair.as_bytes().split_at(self.c("SECRETKEYBYTES"));
        Ok(Value::str(if secret { sk } else { pk }))
    }

    fn encapsulate(&self, host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
        let f = format!("{}enc", self.f);
        let pk = self.arg(host, args, 0, &f, "PUBLICKEYBYTES")?;
        let mut ct = vec![0u8; self.c("CIPHERTEXTBYTES")];
        let mut ss = Secret::new(self.c("SHAREDSECRETBYTES"));
        ok(unsafe { (self.enc)(ct.as_mut_ptr(), ss.0.as_mut_ptr(), pk.as_bytes().as_ptr()) })?;
        let mut out = PhpArray::new();
        out.push(Value::str(ct));
        out.push(Value::str(&ss.0[..]));
        Ok(Value::Array(out))
    }

    fn decapsulate(&self, host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
        let f = format!("{}dec", self.f);
        // Both are parsed before the lengths are looked at.
        let ct = zarg(host, args, 0, &f)?;
        let sk = zarg(host, args, 1, &f)?;
        need(&f, 1, ct.as_bytes(), &self.name("CIPHERTEXTBYTES"))?;
        need(&f, 2, sk.as_bytes(), &self.name("SECRETKEYBYTES"))?;
        secret(self.c("SHAREDSECRETBYTES"), |ss| unsafe {
            (self.dec)(ss, ct.as_bytes().as_ptr(), sk.as_bytes().as_ptr())
        })
    }
}

macro_rules! kem {
    ($kem:ident: $keypair:ident $seed:ident $sk:ident $pk:ident $enc:ident $dec:ident) => {
        pub(super) fn $keypair(_: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
            $kem.new_keypair(None)
        }
        pub(super) fn $seed(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            $kem.seed(host, args)
        }
        pub(super) fn $sk(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            $kem.half(host, args, true)
        }
        pub(super) fn $pk(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            $kem.half(host, args, false)
        }
        pub(super) fn $enc(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            $kem.encapsulate(host, args)
        }
        pub(super) fn $dec(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
            $kem.decapsulate(host, args)
        }
    };
}

kem!(XWING: fn_keypair fn_seed_keypair fn_secretkey fn_publickey fn_enc fn_dec);
kem!(MLKEM768: fn_mlkem_keypair fn_mlkem_seed_keypair fn_mlkem_secretkey
    fn_mlkem_publickey fn_mlkem_enc fn_mlkem_dec);
