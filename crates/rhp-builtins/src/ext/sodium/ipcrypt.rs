//! sodium_crypto_ipcrypt_*, sodium_bin2ip and sodium_ip2bin
//! (libsodium 1.0.21+; php has none of them with an older one).

use std::ffi::{c_char, CStr};
use std::ptr::{null, null_mut};

use rhp_values::Value;

use super::{arg_err, c, need, ok, secret, sys, zarg};
use crate::{Host, Thrown};

type Enc = unsafe extern "C" fn(*mut u8, *const u8, *const u8) -> i32;
type EncTweak = unsafe extern "C" fn(*mut u8, *const u8, *const u8, *const u8) -> i32;

/// The size of a binary address (`crypto_ipcrypt_BYTES` and the ND, NDX and
/// PFX variants' input).
const IP: usize = 16;

/// `sodium_ip2bin`, or the SodiumException for argument 1.
fn ip2bin(f: &str, ip: &[u8]) -> Result<[u8; IP], Thrown> {
    let mut bin = [0u8; IP];
    if unsafe { sys::rhp_sodium_ip2bin(bin.as_mut_ptr(), ip.as_ptr().cast(), ip.len()) } != 0 {
        return Err(arg_err(f, 1, "must be a valid IP address"));
    }
    Ok(bin)
}

/// `sodium_bin2ip` into php's `char ip_out[46]`.
fn bin2ip(bin: &[u8; IP]) -> Result<Value, Thrown> {
    let mut out = [0 as c_char; 46];
    if unsafe { sys::rhp_sodium_bin2ip(out.as_mut_ptr(), out.len(), bin.as_ptr()) }.is_null() {
        return Err(super::internal_error());
    }
    // SAFETY: libsodium terminates what it returns.
    Ok(Value::str(
        unsafe { CStr::from_ptr(out.as_ptr()) }.to_bytes(),
    ))
}

/// The deterministic and the prefix-preserving variants: address to address.
fn ip_to_ip(
    host: &mut dyn Host,
    args: &[Value],
    f: &str,
    key_name: &str,
    run: Enc,
) -> Result<Value, Thrown> {
    let ip = zarg(host, args, 0, f)?;
    let key = zarg(host, args, 1, f)?;
    need(f, 2, key.as_bytes(), key_name)?;
    let bin = ip2bin(f, ip.as_bytes())?;
    let mut out = [0u8; IP];
    ok(unsafe { run(out.as_mut_ptr(), bin.as_ptr(), key.as_bytes().as_ptr()) })?;
    bin2ip(&out)
}

/// The non-deterministic variants: address to the hex of tweak and
/// ciphertext.
fn ip_to_hex(
    host: &mut dyn Host,
    args: &[Value],
    f: &str,
    variant: &str,
    run: EncTweak,
) -> Result<Value, Thrown> {
    let name = |what: &str| format!("SODIUM_CRYPTO_IPCRYPT_{variant}_{what}");
    let ip = zarg(host, args, 0, f)?;
    let key = zarg(host, args, 1, f)?;
    need(f, 2, key.as_bytes(), &name("KEYBYTES"))?;
    let bin = ip2bin(f, ip.as_bytes())?;
    let tweak = super::random(c(&name("TWEAKBYTES")));
    let mut out = vec![0u8; c(&name("OUTPUTBYTES"))];
    ok(unsafe {
        run(
            out.as_mut_ptr(),
            bin.as_ptr(),
            tweak.as_ptr(),
            key.as_bytes().as_ptr(),
        )
    })?;
    Ok(Value::str(super::bin2hex(&out)))
}

/// The hex of tweak and ciphertext back to the address.
fn hex_to_ip(
    host: &mut dyn Host,
    args: &[Value],
    f: &str,
    variant: &str,
    run: Enc,
) -> Result<Value, Thrown> {
    let name = |what: &str| format!("SODIUM_CRYPTO_IPCRYPT_{variant}_{what}");
    let hex = zarg(host, args, 0, f)?;
    let key = zarg(host, args, 1, f)?;
    need(f, 2, key.as_bytes(), &name("KEYBYTES"))?;
    let mut bin = vec![0u8; c(&name("OUTPUTBYTES"))];
    let hex = hex.as_bytes();
    let bad = || arg_err(f, 1, "must be a valid hex-encoded ciphertext");
    if hex.len() != bin.len() * 2 {
        return Err(bad());
    }
    let r = unsafe {
        sys::sodium_hex2bin(
            bin.as_mut_ptr(),
            bin.len(),
            hex.as_ptr().cast(),
            hex.len(),
            null(),
            null_mut(),
            null_mut(),
        )
    };
    if r != 0 {
        return Err(bad());
    }
    let mut out = [0u8; IP];
    ok(unsafe { run(out.as_mut_ptr(), bin.as_ptr(), key.as_bytes().as_ptr()) })?;
    bin2ip(&out)
}

pub(super) fn fn_keygen(_: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    secret(c("SODIUM_CRYPTO_IPCRYPT_KEYBYTES"), |k| unsafe {
        sys::rhp_sodium_ipcrypt_keygen(k)
    })
}

pub(super) fn fn_encrypt(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    ip_to_ip(
        host,
        args,
        "sodium_crypto_ipcrypt_encrypt",
        "SODIUM_CRYPTO_IPCRYPT_KEYBYTES",
        sys::rhp_sodium_ipcrypt_encrypt,
    )
}

pub(super) fn fn_decrypt(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    ip_to_ip(
        host,
        args,
        "sodium_crypto_ipcrypt_decrypt",
        "SODIUM_CRYPTO_IPCRYPT_KEYBYTES",
        sys::rhp_sodium_ipcrypt_decrypt,
    )
}

pub(super) fn fn_nd_keygen(_: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    super::keygen("SODIUM_CRYPTO_IPCRYPT_ND_KEYBYTES")
}

pub(super) fn fn_nd_encrypt(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    ip_to_hex(
        host,
        args,
        "sodium_crypto_ipcrypt_nd_encrypt",
        "ND",
        sys::rhp_sodium_ipcrypt_nd_encrypt,
    )
}

pub(super) fn fn_nd_decrypt(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    hex_to_ip(
        host,
        args,
        "sodium_crypto_ipcrypt_nd_decrypt",
        "ND",
        sys::rhp_sodium_ipcrypt_nd_decrypt,
    )
}

pub(super) fn fn_ndx_keygen(_: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    secret(c("SODIUM_CRYPTO_IPCRYPT_NDX_KEYBYTES"), |k| unsafe {
        sys::rhp_sodium_ipcrypt_ndx_keygen(k)
    })
}

pub(super) fn fn_ndx_encrypt(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    ip_to_hex(
        host,
        args,
        "sodium_crypto_ipcrypt_ndx_encrypt",
        "NDX",
        sys::rhp_sodium_ipcrypt_ndx_encrypt,
    )
}

pub(super) fn fn_ndx_decrypt(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    hex_to_ip(
        host,
        args,
        "sodium_crypto_ipcrypt_ndx_decrypt",
        "NDX",
        sys::rhp_sodium_ipcrypt_ndx_decrypt,
    )
}

pub(super) fn fn_pfx_keygen(_: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    secret(c("SODIUM_CRYPTO_IPCRYPT_PFX_KEYBYTES"), |k| unsafe {
        sys::rhp_sodium_ipcrypt_pfx_keygen(k)
    })
}

pub(super) fn fn_pfx_encrypt(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    ip_to_ip(
        host,
        args,
        "sodium_crypto_ipcrypt_pfx_encrypt",
        "SODIUM_CRYPTO_IPCRYPT_PFX_KEYBYTES",
        sys::rhp_sodium_ipcrypt_pfx_encrypt,
    )
}

pub(super) fn fn_pfx_decrypt(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    ip_to_ip(
        host,
        args,
        "sodium_crypto_ipcrypt_pfx_decrypt",
        "SODIUM_CRYPTO_IPCRYPT_PFX_KEYBYTES",
        sys::rhp_sodium_ipcrypt_pfx_decrypt,
    )
}

pub(super) fn fn_bin2ip(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "sodium_bin2ip";
    let bin = zarg(host, args, 0, f)?;
    let Ok(bin) = <&[u8; IP]>::try_from(bin.as_bytes()) else {
        return Err(arg_err(f, 1, "must be 16 bytes long"));
    };
    bin2ip(bin)
}

pub(super) fn fn_ip2bin(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "sodium_ip2bin";
    let ip = zarg(host, args, 0, f)?;
    Ok(Value::str(&ip2bin(f, ip.as_bytes())?[..]))
}
