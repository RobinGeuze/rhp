//! The `hash` extension: the generic `hash()` / `hash_hmac()` / `hash_pbkdf2()`
//! surface over the full PHP 8.5 algorithm set.
//!
//! This is rhp's first *extension reimplemented in Rust* under the
//! differential-test framework (`tools/rhp-difftest`): every algorithm here
//! is proven byte-identical to the C `ext/hash` by sweeping it against the real
//! `php` binary over a broad generated corpus.
//!
//! Where a faithful pure-Rust crate exists we use it (RustCrypto's `md2`, `md4`,
//! `md-5`, `sha1`, `sha2`, `sha3`, `ripemd`, `whirlpool`, `gost94`;
//! `xxhash-rust`); crc32b and adler32 go through the linked zlib. The oddballs
//! with no 1:1 implementation are hand-rolled: the crc32/crc32c, FNV and joaat
//! variants below, `murmur`, and the table-heavy `snefru`, `haval` and `tiger`
//! (3- and 4-pass, one N-pass implementation) in their own files. `context`
//! holds the incremental contexts and their serialized form.

use std::rc::Rc;

use digest::Digest;
use rhp_values::ops::deref;
use rhp_values::{conv, ArrayKey, PhpArray, PhpStr, Value};

mod context;
mod haval;
mod murmur;
mod snefru;
mod tiger;
mod xxhash;

use crate::ext::standard::file::path_param;
use crate::ext::standard::string::to_hex;
use crate::ext::zlib::zraw as zlib;
use crate::zend::object_handlers::{object_of, set_payload};
use crate::{Host, Thrown};

// ---------------------------------------------------------------------------
// value helpers
// ---------------------------------------------------------------------------

pub(crate) fn as_bool(v: Option<&Value>) -> bool {
    v.map(|v| conv::to_bool(&deref(v))).unwrap_or(false)
}

fn as_int(v: &Value) -> i64 {
    conv::to_int(&deref(v))
}

/// A string argument without a copy of its bytes.
fn str_arg(v: &Value) -> PhpStr {
    match deref(v) {
        Value::Str(s) => s,
        v => PhpStr::from_slice(&conv::to_string_bytes(&v)),
    }
}

// ---------------------------------------------------------------------------
// the algorithm dispatch — raw (binary) digest for a lowercased algo name
// ---------------------------------------------------------------------------

/// `$e` with `$d` the RustCrypto type of `$algo`, `$other` for an algorithm
/// that has none.
macro_rules! with_digest {
    ($algo:expr, $d:ident => $e:expr, _ => $other:expr) => {
        match $algo {
            b"md2" => {
                type $d = md2::Md2;
                $e
            }
            b"md4" => {
                type $d = md4::Md4;
                $e
            }
            b"md5" => {
                type $d = ::md5::Md5;
                $e
            }
            b"sha1" => {
                type $d = ::sha1::Sha1;
                $e
            }
            b"sha224" => {
                type $d = sha2::Sha224;
                $e
            }
            b"sha256" => {
                type $d = sha2::Sha256;
                $e
            }
            b"sha384" => {
                type $d = sha2::Sha384;
                $e
            }
            b"sha512/224" => {
                type $d = sha2::Sha512_224;
                $e
            }
            b"sha512/256" => {
                type $d = sha2::Sha512_256;
                $e
            }
            b"sha512" => {
                type $d = sha2::Sha512;
                $e
            }
            b"sha3-224" => {
                type $d = sha3::Sha3_224;
                $e
            }
            b"sha3-256" => {
                type $d = sha3::Sha3_256;
                $e
            }
            b"sha3-384" => {
                type $d = sha3::Sha3_384;
                $e
            }
            b"sha3-512" => {
                type $d = sha3::Sha3_512;
                $e
            }
            b"ripemd128" => {
                type $d = ripemd::Ripemd128;
                $e
            }
            b"ripemd160" => {
                type $d = ripemd::Ripemd160;
                $e
            }
            b"ripemd256" => {
                type $d = ripemd::Ripemd256;
                $e
            }
            b"ripemd320" => {
                type $d = ripemd::Ripemd320;
                $e
            }
            b"whirlpool" => {
                type $d = whirlpool::Whirlpool;
                $e
            }
            b"gost" => {
                type $d = gost94::Gost94Test;
                $e
            }
            b"gost-crypto" => {
                type $d = gost94::Gost94CryptoPro;
                $e
            }
            _ => $other,
        }
    };
}

/// Compute the raw binary digest of `data` under `algo` (already lowercased).
/// Returns `None` for an unknown algorithm name.
pub(crate) fn digest(algo: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    with_digest!(algo, D => Some(D::digest(data).to_vec()), _ => other_digest(algo, data))
}

/// The digest of `head` and `tail` one after the other, without a copy of
/// either.
fn digest2(algo: &[u8], head: &[u8], tail: &[u8]) -> Option<Vec<u8>> {
    with_digest!(
        algo,
        D => {
            let mut c = D::new();
            c.update(head);
            c.update(tail);
            Some(c.finalize().to_vec())
        },
        _ => {
            let mut c = context::new(algo, 0)?;
            c.update(head);
            c.update(tail);
            Some(c.finish())
        }
    )
}

fn other_digest(algo: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    Some(match algo {
        b"tiger128,3" => tiger::tiger(data, 3, 16),
        b"tiger160,3" => tiger::tiger(data, 3, 20),
        b"tiger192,3" => tiger::tiger(data, 3, 24),
        b"tiger128,4" => tiger::tiger(data, 4, 16),
        b"tiger160,4" => tiger::tiger(data, 4, 20),
        b"tiger192,4" => tiger::tiger(data, 4, 24),
        b"snefru" | b"snefru256" => snefru::snefru256(data),
        b"adler32" => zlib::adler32(data).to_be_bytes().to_vec(),
        b"crc32b" => zlib::crc32(data).to_be_bytes().to_vec(),
        b"crc32" | b"crc32c" | b"fnv132" | b"fnv1a32" | b"fnv164" | b"fnv1a64" | b"joaat" => {
            return stream(algo, data, 0)
        }
        b"murmur3a" | b"murmur3c" | b"murmur3f" | b"xxh32" | b"xxh64" | b"xxh3" | b"xxh128" => {
            return seeded(algo, data, &Init::Seed(0))
        }
        _ => {
            if let Some((bits, passes)) = parse_haval(algo) {
                haval::haval(data, bits, passes)
            } else {
                return None;
            }
        }
    })
}

/// How a seeded algorithm (murmur3*, xxh*) starts: what its `hash_init`
/// takes from `$options`.
#[derive(Clone)]
enum Init {
    Seed(i64),
    Secret(Vec<u8>),
}

/// The digest of a seeded algorithm.
fn seeded(algo: &[u8], data: &[u8], init: &Init) -> Option<Vec<u8>> {
    use xxhash_rust::{xxh3, xxh32, xxh64};
    let seed = match init {
        Init::Seed(n) => *n,
        Init::Secret(_) => 0,
    };
    Some(match (algo, init) {
        (b"xxh3", Init::Secret(k)) => xxh3::xxh3_64_with_secret(data, k).to_be_bytes().to_vec(),
        (b"xxh128", Init::Secret(k)) => xxh3::xxh3_128_with_secret(data, k).to_be_bytes().to_vec(),
        (b"murmur3a" | b"murmur3c" | b"murmur3f", _) => return stream(algo, data, seed),
        (b"xxh32", _) => xxh32::xxh32(data, seed as u32).to_be_bytes().to_vec(),
        (b"xxh64", _) => xxh64::xxh64(data, seed as u64).to_be_bytes().to_vec(),
        (b"xxh3", _) => xxh3::xxh3_64_with_seed(data, seed as u64)
            .to_be_bytes()
            .to_vec(),
        (b"xxh128", _) => xxh3::xxh3_128_with_seed(data, seed as u64)
            .to_be_bytes()
            .to_vec(),
        _ => return None,
    })
}

/// The `$options` php's hash_init reads (PHP_MURMUR3AInit, PHP_XXH32Init,
/// _PHP_XXH3_Init, …), with their diagnostics from `fname`. `None`: the
/// default start. Other algorithms ignore the options.
fn hash_options(
    host: &mut dyn Host,
    fname: &str,
    algo: &[u8],
    opts: Option<&Value>,
) -> Result<Option<Init>, Thrown> {
    let Some(Value::Array(o)) = opts.map(crate::deref) else {
        return Ok(None);
    };
    let get = |k: &[u8]| o.get(&ArrayKey::from_bytes(k)).map(crate::deref);
    let seed = get(b"seed");
    const SEED_ZERO: &str =
        "Passing a seed of a type other than int is deprecated because it is the same as setting the seed to 0";
    Ok(match algo {
        b"murmur3a" | b"murmur3c" | b"murmur3f" | b"xxh32" | b"xxh64" => match seed {
            Some(Value::Int(n)) => Some(Init::Seed(n)),
            Some(_) => {
                crate::deprecated(host, fname, SEED_ZERO)?;
                None
            }
            None => None,
        },
        b"xxh3" | b"xxh128" => {
            let name = String::from_utf8_lossy(algo);
            let secret = get(b"secret");
            if seed.is_some() && secret.is_some() {
                return Err(Thrown::error(
                    "Error",
                    format!(
                        "{name}: Only one of seed or secret is to be passed for initialization"
                    ),
                ));
            }
            match (seed, secret) {
                (Some(Value::Int(n)), _) => Some(Init::Seed(n)),
                (Some(_), _) => {
                    crate::deprecated(
                        host,
                        fname,
                        "Passing a seed of a type other than int is deprecated because it is ignored",
                    )?;
                    None
                }
                (None, Some(k)) => {
                    if !matches!(k, Value::Str(_)) {
                        crate::deprecated(
                            host,
                            fname,
                            "Passing a secret of a type other than string is deprecated because it implicitly converts to a string, potentially hiding bugs",
                        )?;
                    }
                    let mut k = crate::zend::zpp::zval_get_string(host, &k)?;
                    // XXH3_SECRET_SIZE_MIN; php keeps a 256-byte buffer.
                    if k.len() < 136 {
                        return Err(Thrown::error(
                            "Error",
                            format!(
                                "{name}: Secret length must be >= 136 bytes, {} bytes passed",
                                k.len()
                            ),
                        ));
                    }
                    if k.len() > 256 {
                        k.truncate(256);
                        crate::warn(
                            host,
                            fname,
                            &format!("{name}: Secret content exceeding 256 bytes discarded"),
                        )?;
                    }
                    Some(Init::Secret(k))
                }
                (None, None) => None,
            }
        }
        _ => None,
    })
}

/// [`digest`] started from `init`.
/// The digest of `data` through `algo`'s incremental context.
fn stream(algo: &[u8], data: &[u8], seed: i64) -> Option<Vec<u8>> {
    let mut c = context::new(algo, seed)?;
    c.update(data);
    Some(c.finish())
}

/// `php_hashcontext_handlers`.
pub(crate) static CONTEXT_HANDLERS: crate::zend::object_handlers::ObjectHandlers =
    crate::zend::object_handlers::ObjectHandlers {
        clone_obj: crate::zend::object_handlers::CloneObj::Custom(clone_context),
        ..crate::zend::object_handlers::ObjectHandlers::STD
    };

/// `php_hashcontext_clone`: the state is in the properties, copied already.
fn clone_context(
    _: &mut dyn Host,
    src: &rhp_values::ObjectHandle,
    _: &rhp_values::ObjectHandle,
) -> Result<(), Thrown> {
    let src = src.borrow();
    let gone = |name: &[u8]| {
        src.props()
            .iter()
            .all(|(k, v)| !k.as_bytes().ends_with(name) || matches!(v, Value::Null))
    };
    if gone(b"\0__c") && gone(b"\0__d") {
        return Err(Thrown::error(
            "ValueError",
            "Cannot clone a finalized HashContext",
        ));
    }
    Ok(())
}

fn digest_init(algo: &[u8], data: &[u8], init: Option<&Init>) -> Option<Vec<u8>> {
    match init {
        Some(i) => seeded(algo, data, i),
        None => digest(algo, data),
    }
}

/// The internal block size (bytes) used by `hash_hmac` for a crypto algorithm,
/// or `None` for algorithms PHP does not allow in HMAC (crc/adler/fnv/…).
fn hmac_block_size(algo: &[u8]) -> Option<usize> {
    Some(match algo {
        b"md2" => 16,
        b"md4" | b"md5" => 64,
        b"sha1" | b"sha224" | b"sha256" => 64,
        b"sha384" | b"sha512" | b"sha512/224" | b"sha512/256" => 128,
        b"sha3-224" => 144,
        b"sha3-256" => 136,
        b"sha3-384" => 104,
        b"sha3-512" => 72,
        b"ripemd128" | b"ripemd160" | b"ripemd256" | b"ripemd320" => 64,
        b"whirlpool" => 64,
        b"tiger128,3" | b"tiger160,3" | b"tiger192,3" | b"tiger128,4" | b"tiger160,4"
        | b"tiger192,4" => 64,
        b"snefru" | b"snefru256" => 32,
        b"gost" | b"gost-crypto" => 32,
        _ => {
            if parse_haval(algo).is_some() {
                128
            } else {
                return None;
            }
        }
    })
}

/// Parse a `haval<bits>,<passes>` algorithm name into `(bits, passes)`.
fn parse_haval(algo: &[u8]) -> Option<(usize, usize)> {
    let rest = algo.strip_prefix(b"haval")?;
    let comma = rest.iter().position(|&b| b == b',')?;
    let bits: usize = std::str::from_utf8(&rest[..comma]).ok()?.parse().ok()?;
    let passes: usize = std::str::from_utf8(&rest[comma + 1..]).ok()?.parse().ok()?;
    if matches!(bits, 128 | 160 | 192 | 224 | 256) && matches!(passes, 3..=5) {
        Some((bits, passes))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// The checksums whose state is one word, from a state over more data.
//   crc32  = MSB-first, poly 0x04C11DB7 (PHP's "crc32", non-reflected)
//   crc32c = reflected Castagnoli, poly 0x82F63B78
// (crc32b and adler32 go through zlib)
// ---------------------------------------------------------------------------

fn crc32_msb(state: u64, data: &[u8]) -> u64 {
    let mut crc = state as u32;
    for &byte in data {
        crc ^= (byte as u32) << 24;
        for _ in 0..8 {
            if crc & 0x8000_0000 != 0 {
                crc = (crc << 1) ^ 0x04C1_1DB7;
            } else {
                crc <<= 1;
            }
        }
    }
    crc.into()
}

fn crc32c(state: u64, data: &[u8]) -> u64 {
    let mut crc = state as u32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0x82F6_3B78 & mask);
        }
    }
    crc.into()
}

/// The FNV-1 / FNV-1a offset bases.
const FNV32: u64 = 0x811c_9dc5;
const FNV64: u64 = 0xcbf2_9ce4_8422_2325;

fn fnv1_32(state: u64, data: &[u8]) -> u64 {
    let step = |h: u32, &b| h.wrapping_mul(0x0100_0193) ^ u32::from(b);
    data.iter().fold(state as u32, step).into()
}

fn fnv1a_32(state: u64, data: &[u8]) -> u64 {
    let step = |h: u32, &b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    data.iter().fold(state as u32, step).into()
}

fn fnv1_64(state: u64, data: &[u8]) -> u64 {
    let step = |h: u64, &b| h.wrapping_mul(0x0000_0100_0000_01b3) ^ u64::from(b);
    data.iter().fold(state, step)
}

fn fnv1a_64(state: u64, data: &[u8]) -> u64 {
    let step = |h: u64, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
    data.iter().fold(state, step)
}

/// Jenkins one-at-a-time.
fn joaat(state: u64, data: &[u8]) -> u64 {
    let mut h = state as u32;
    for &b in data {
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h.into()
}

fn joaat_final(state: u64) -> u64 {
    let mut h = state as u32;
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15).into()
}

// ---------------------------------------------------------------------------
// HMAC (generic, over any block-based crypto algorithm)
// ---------------------------------------------------------------------------

/// Key material, wiped when it goes (ZEND_SECURE_ZERO).
struct Wiped(Vec<u8>);

impl Drop for Wiped {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn wipe(bytes: &mut [u8]) {
    for b in bytes {
        // Volatile, or the compiler drops the writes to freed memory.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// A context's HMAC key block (`$__k`), as the object's payload: the last
/// owner of the string wipes it (php_hashcontext_dtor). A copy shares the
/// string; one made by `clone` instead of hash_copy() has no guard, so its key
/// is wiped by hash_final only.
struct ContextKey(PhpStr);

impl Drop for ContextKey {
    fn drop(&mut self) {
        if let Some(mut k) = self.0.get_mut() {
            wipe(&mut k);
        }
    }
}

impl Wiped {
    /// The key as one block (php_hash_hmac_prep_key): one longer than that
    /// is hashed first.
    fn key(
        block: usize,
        key: &[u8],
        digest: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
    ) -> Option<Self> {
        let mut k = Wiped(vec![0; block]);
        if key.len() > block {
            let d = Wiped(digest(key)?);
            k.0[..d.0.len()].copy_from_slice(&d.0);
        } else {
            k.0[..key.len()].copy_from_slice(key);
        }
        Some(k)
    }

    /// The key over a pad, with room for `more` bytes (a buffer that grew
    /// would leave the key in the old one).
    fn pad(&self, pad: u8, more: usize) -> Self {
        let mut v = Vec::with_capacity(self.0.len() + more);
        v.extend(self.0.iter().map(|b| b ^ pad));
        Wiped(v)
    }
}

fn hmac(algo: &[u8], key: &[u8], msg: &[u8]) -> Option<Vec<u8>> {
    let k = Wiped::key(hmac_block_size(algo)?, key, |key| digest(algo, key))?;
    let inner = digest2(algo, &k.pad(0x36, 0).0, msg)?;
    digest2(algo, &k.pad(0x5c, 0).0, &inner)
}

// ---------------------------------------------------------------------------
// PBKDF2 (RFC 2898) over HMAC
// ---------------------------------------------------------------------------

/// PBKDF2 over a RustCrypto digest, the way php's `hash_pbkdf2` runs it: the
/// HMAC key's ipad/opad blocks are hashed once and each HMAC resumes from a
/// copy of those two states. Same bytes as the generic path below, at half the
/// compressions and without per-block allocations (a 32 MiB key took 6x php's
/// time before).
fn pbkdf2_with<D: Digest + Clone>(
    block: usize,
    pass: &[u8],
    salt: &[u8],
    iterations: i64,
    out_len: usize,
) -> Vec<u8> {
    let mut inner = D::new();
    let mut outer = D::new();
    if let Some(k) = Wiped::key(block, pass, |p| Some(D::digest(p).to_vec())) {
        inner.update(&k.pad(0x36, 0).0);
        outer.update(&k.pad(0x5c, 0).0);
    }
    let prf = |parts: &[&[u8]]| {
        let mut c = inner.clone();
        for p in parts {
            c.update(p);
        }
        let ih = c.finalize();
        let mut c = outer.clone();
        c.update(&ih);
        c.finalize()
    };
    let h_len = <D as Digest>::output_size();
    let blocks = out_len.div_ceil(h_len);
    let mut out = Vec::with_capacity(blocks * h_len);
    for i in 1..=blocks as u32 {
        let mut u = prf(&[salt, &i.to_be_bytes()]);
        let mut t = u.clone();
        for _ in 1..iterations {
            u = prf(&[&u]);
            for (ti, ui) in t.iter_mut().zip(u.iter()) {
                *ti ^= *ui;
            }
        }
        out.extend_from_slice(&t);
    }
    out.truncate(out_len);
    out
}

fn pbkdf2(
    algo: &[u8],
    pass: &[u8],
    salt: &[u8],
    iterations: i64,
    out_len: usize,
) -> Option<Vec<u8>> {
    let block = hmac_block_size(algo)?;
    with_digest!(
        algo,
        D => Some(pbkdf2_with::<D>(block, pass, salt, iterations, out_len)),
        _ => pbkdf2_generic(algo, pass, salt, iterations, out_len)
    )
}

/// PBKDF2 for the digests without a RustCrypto implementation, the HMAC key
/// padded once: H((K ^ opad) || H((K ^ ipad) || m)).
fn pbkdf2_generic(
    algo: &[u8],
    pass: &[u8],
    salt: &[u8],
    iterations: i64,
    out_len: usize,
) -> Option<Vec<u8>> {
    let h_len = digest(algo, b"")?.len();
    let block = hmac_block_size(algo)?;
    let k = Wiped::key(block, pass, |p| digest(algo, p))?;
    let mut inner = k.pad(0x36, h_len.max(salt.len() + 4));
    let mut outer = k.pad(0x5c, h_len);
    let mut mac = |msg: &[u8]| -> Option<Vec<u8>> {
        inner.0.truncate(block);
        inner.0.extend_from_slice(msg);
        let d = digest(algo, &inner.0)?;
        outer.0.truncate(block);
        outer.0.extend_from_slice(&d);
        digest(algo, &outer.0)
    };
    let blocks = out_len.div_ceil(h_len);
    let mut out = Vec::with_capacity(blocks * h_len);
    let mut salt_block = salt.to_vec();
    for i in 1..=blocks as u32 {
        salt_block.truncate(salt.len());
        salt_block.extend_from_slice(&i.to_be_bytes());
        let mut u = mac(&salt_block)?;
        let mut t = u.clone();
        for _ in 1..iterations {
            u = mac(&u)?;
            for (ti, ui) in t.iter_mut().zip(u.iter()) {
                *ti ^= *ui;
            }
        }
        out.extend_from_slice(&t);
    }
    out.truncate(out_len);
    Some(out)
}

// ---------------------------------------------------------------------------
// builtin wrappers
// ---------------------------------------------------------------------------

fn invalid_algo(func: &str) -> Thrown {
    Thrown::error(
        "ValueError",
        format!("{func}(): Argument #1 ($algo) must be a valid hashing algorithm"),
    )
}

fn fn_hash(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let algo = conv::to_string_bytes(&args[0]).to_ascii_lowercase();
    let data = str_arg(&args[1]);
    let binary = as_bool(args.get(2));
    if digest(&algo, b"").is_none() {
        return Err(invalid_algo("hash"));
    }
    let init = hash_options(host, "hash", &algo, args.get(3))?;
    let raw = digest_init(&algo, data.as_bytes(), init.as_ref()).unwrap_or_default();
    Ok(Value::str(if binary { raw } else { to_hex(&raw) }))
}

fn fn_hash_file(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let algo = conv::to_string_bytes(&args[0]).to_ascii_lowercase();
    let binary = as_bool(args.get(2));
    if digest(&algo, b"").is_none() {
        return Err(invalid_algo("hash_file"));
    }
    let path = path_param(args, 1, "hash_file", "filename")?;
    if is_directory(host, "hash_file", &path)? {
        return Ok(Value::Bool(false));
    }
    let Some(stream) = open_file(host, "hash_file", &path)? else {
        return Ok(Value::Bool(false));
    };
    let init = match hash_options(host, "hash_file", &algo, args.get(3)) {
        Ok(init) => init,
        Err(t) => {
            host.stream_close(&stream);
            return Err(t);
        }
    };
    let mut state = FileHash::new(&algo, init);
    if !hash_stream(host, "hash_file", &stream, &mut state)? {
        return Ok(Value::Bool(false));
    }
    let raw = state.finish(&algo);
    Ok(Value::str(if binary { raw } else { to_hex(&raw) }))
}

/// A hash over a file's chunks.
enum FileHash {
    Context(Box<dyn context::Context>),
    Xxh3(Box<xxhash_rust::xxh3::Xxh3>),
    /// xxh3 with a secret: the crate's stream takes one of a fixed length
    /// only, so the data is kept.
    Kept(Vec<u8>, Option<Init>),
}

impl FileHash {
    fn new(algo: &[u8], init: Option<Init>) -> FileHash {
        let seed = match &init {
            Some(Init::Secret(_)) => return FileHash::Kept(Vec::new(), init),
            Some(Init::Seed(n)) => *n,
            None => 0,
        };
        match context::new(algo, seed) {
            Some(c) => FileHash::Context(c),
            None => FileHash::Xxh3(Box::new(xxhash_rust::xxh3::Xxh3::with_seed(seed as u64))),
        }
    }

    fn update(&mut self, b: &[u8]) {
        match self {
            FileHash::Context(c) => c.update(b),
            FileHash::Xxh3(x) => x.update(b),
            FileHash::Kept(data, _) => {
                if rhp_values::mem::grow_buffer(data, b.len()) {
                    data.extend_from_slice(b);
                }
            }
        }
    }

    fn finish(self, algo: &[u8]) -> Vec<u8> {
        match self {
            FileHash::Context(mut c) => c.finish(),
            FileHash::Xxh3(x) if algo == b"xxh3" => x.digest().to_be_bytes().to_vec(),
            FileHash::Xxh3(x) => x.digest128().to_be_bytes().to_vec(),
            FileHash::Kept(data, init) => {
                digest_init(algo, &data, init.as_ref()).unwrap_or_default()
            }
        }
    }
}

/// `php_stream_open_wrapper_ex(path, "rb", REPORT_ERRORS, NULL,
/// FG(default_context))`: the default context if there is one already.
fn open_file(host: &mut dyn Host, fname: &str, path: &[u8]) -> Result<Option<Value>, Thrown> {
    if path.is_empty() {
        return Err(Thrown::error("ValueError", "Path must not be empty"));
    }
    crate::ext::standard::file::open_stream(host, fname, path, b"rb", &Value::Null, false)
}

/// Feed `stream` to `state` and close it: whether no read failed.
fn hash_stream(
    host: &mut dyn Host,
    fname: &str,
    stream: &Value,
    state: &mut FileHash,
) -> Result<bool, Thrown> {
    let ok = crate::ext::standard::md5::read_chunks(host, stream, &mut |b| state.update(b));
    crate::flush_stream_diags(host, fname)?;
    host.stream_close(stream);
    Ok(ok)
}

/// `__hash_init_options($algo, $options)`: hash_init's reading of
/// `$options`, as `[seed]`, `['secret' => k]` or null.
fn fn_hash_init_options(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let algo = conv::to_string_bytes(&args[0]).to_ascii_lowercase();
    Ok(match hash_options(host, "hash_init", &algo, args.get(1))? {
        Some(Init::Seed(n)) => Value::Int(n),
        Some(Init::Secret(k)) => Value::str(k),
        None => Value::Null,
    })
}

/// `__hash_digest($algo, $data, $init)`: the digest of an xxh3 or xxh128
/// context, which keeps its data; `$init` from `__hash_init_options`.
fn fn_hash_digest(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let init = match args.get(2).map(crate::deref) {
        Some(Value::Int(n)) => Some(Init::Seed(n)),
        Some(Value::Str(k)) => Some(Init::Secret(k.as_bytes().to_vec())),
        _ => None,
    };
    let (algo, data) = (bytes(args, 0), bytes(args, 1));
    let raw = digest_init(&algo, &data, init.as_ref()).ok_or_else(|| invalid_algo("hash_final"))?;
    Ok(Value::str(raw))
}

fn bytes(args: &[Value], i: usize) -> Vec<u8> {
    args.get(i).map(conv::to_string_bytes).unwrap_or_default()
}

/// `__hash_context_new($algo, $seed)`: the context struct after hash_init.
fn fn_hash_context_new(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let seed = args.get(1).map_or(0, as_int);
    let c = context::new(&bytes(args, 0), seed).ok_or_else(|| invalid_algo("hash_init"))?;
    Ok(Value::str(c.image()))
}

/// `__hash_context_update($algo, $context, $data)`: the context after `$data`.
fn fn_hash_context_update(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let mut c = context::from_image(&bytes(args, 0), &bytes(args, 1))
        .ok_or_else(|| invalid_algo("hash_update"))?;
    match args.get(2).map(crate::deref) {
        Some(Value::Str(s)) => c.update(s.as_bytes()),
        _ => c.update(&bytes(args, 2)),
    }
    Ok(Value::str(c.image()))
}

/// `__hash_context_final($algo, $context, $key)`: the raw digest; `$key` is
/// HMAC's key block over the inner pad, or null.
fn fn_hash_context_final(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let algo = bytes(args, 0);
    let fail = || invalid_algo("hash_final");
    let mut c = context::from_image(&algo, &bytes(args, 1)).ok_or_else(fail)?;
    let mut raw = c.finish();
    if let Some(Value::Str(key)) = args.get(2).map(crate::deref) {
        // K to opad: 0x6A = 0x36 ^ 0x5C
        let opad = Wiped(key.as_bytes().iter().map(|b| b ^ 0x6a).collect());
        let mut outer = context::new(&algo, 0).ok_or_else(fail)?;
        outer.update(&opad.0);
        outer.update(&raw);
        raw = outer.finish();
    }
    Ok(Value::str(raw))
}

/// `__hash_hmac_key($algo, $key)`: the key as one block over HMAC's inner pad.
fn fn_hash_hmac_key(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (algo, key) = (bytes(args, 0), Wiped(bytes(args, 1)));
    let fail = || invalid_algo("hash_init");
    let block = hmac_block_size(&algo).ok_or_else(fail)?;
    let k = Wiped::key(block, &key.0, |k| digest(&algo, k)).ok_or_else(fail)?;
    Ok(Value::Str(PhpStr::from_slice(&k.pad(0x36, 0).0)))
}

/// `__hash_key_guard($context)`: see that the context's key block is wiped
/// with the object.
fn fn_hash_key_guard(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    if let Some(h) = object_of(&args[0]) {
        if let Value::Str(k) = ContextObject(h.clone()).get(KEY) {
            set_payload(&h, Rc::new(ContextKey(k)));
        }
    }
    Ok(Value::Null)
}

/// `__hash_key_free($context)`: "Zero the key" of hash_final, unless a copy
/// of the context still needs it.
fn fn_hash_key_free(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    if let Some(h) = object_of(&args[0]) {
        let k = ContextObject(h.clone()).get(KEY);
        let guard = {
            let mut o = h.borrow_mut();
            o.props_mut().insert(PhpStr::from_bytes(KEY), Value::Null);
            o.take_payload()
        };
        drop(guard);
        if let Value::Str(k) = k {
            drop(ContextKey(k));
        }
    }
    Ok(Value::Null)
}

/// `__hash_context_serialize($algo, $context, $object)`: `[state, magic,
/// members]`, or null for an algorithm (or a finalized context) php does not
/// serialize.
fn fn_hash_context_serialize(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some(Value::Str(image)) = args.get(1).map(crate::deref) else {
        return Ok(Value::Null);
    };
    let Some((state, magic)) = context::serialize(&bytes(args, 0), image.as_bytes()) else {
        return Ok(Value::Null);
    };
    let mut out = PhpArray::new();
    out.push(Value::Array(state));
    out.push(Value::Int(magic));
    out.push(Value::Array(members(args.get(2))));
    Ok(Value::Array(out))
}

/// HMAC's key block of a context.
const KEY: &[u8] = b"\0HashContext\0__k";

/// The private properties a context keeps its state in. php has none: they
/// are no members, and no member may overwrite them.
const INTERNAL: [&[u8]; 6] = [
    b"\0HashContext\0__algo",
    b"\0HashContext\0__c",
    b"\0HashContext\0__d",
    KEY,
    b"\0HashContext\0__o",
    b"\0HashContext\0__init",
];

/// `zend_std_get_properties` of a context, as the property table keys them:
/// a numeric name is a string there.
fn members(object: Option<&Value>) -> PhpArray {
    let mut out = PhpArray::new();
    let Some(Value::Object(h)) = object.map(crate::deref) else {
        return out;
    };
    for (k, v) in h.borrow().props().iter() {
        if !INTERNAL.contains(&k.as_bytes()) && !matches!(v, Value::Undef) {
            out.insert(ArrayKey::Str(k.clone()), rhp_values::ops::copy_elem(v));
        }
    }
    out
}

/// `__hash_context_load($object, $members)`: object_properties_load() of a
/// class without declared properties, so every member becomes a dynamic one.
fn fn_hash_context_load(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let (Value::Object(h), Value::Array(m)) = (crate::deref(&args[0]), crate::deref(&args[1]))
    else {
        return Ok(Value::Null);
    };
    for (k, v) in m.iter() {
        let key = match k {
            ArrayKey::Int(n) => PhpStr::from(n.to_string().as_str()),
            ArrayKey::Str(s) => s.clone(),
        };
        // zend_unmangle_property_name_ex
        let name = match key.as_bytes() {
            [0, rest @ ..] => match rest.iter().position(|&c| c == 0) {
                Some(end) if end > 0 => &rest[end + 1..],
                _ => {
                    host.emit_diagnostic(crate::E_NOTICE, b"Illegal member variable name")?;
                    b""
                }
            },
            name => name,
        };
        let name = name.split(|&c| c == 0).next().unwrap_or_default();
        let msg = [
            b"Creation of dynamic property HashContext::$",
            name,
            b" is deprecated",
        ]
        .concat();
        host.emit_diagnostic(crate::E_DEPRECATED, &msg)?;
        if !INTERNAL.contains(&key.as_bytes()) {
            host.prop_store(&h, &key, Some(rhp_values::ops::copy_elem(v)));
        }
    }
    Ok(Value::Null)
}

/// A context's properties, for the functions that change its state.
struct ContextObject(rhp_values::ObjectHandle);

impl ContextObject {
    /// The `$context` argument of `fname` (Z_PARAM_OBJ_OF_CLASS).
    fn arg(host: &dyn Host, args: &[Value], fname: &str) -> Result<ContextObject, Thrown> {
        let v = args.first().map_or(Value::Null, crate::deref);
        match v {
            Value::Object(h)
                if host.object_class_name(&args[0]).as_deref() == Some(b"HashContext") =>
            {
                Ok(ContextObject(h))
            }
            v => Err(Thrown::type_error(format!(
                "{fname}(): Argument #1 ($context) must be of type HashContext, {} given",
                crate::zend::zpp::zval_value_name(host, &v)
            ))),
        }
    }

    fn finalized(fname: &str) -> Thrown {
        Thrown::type_error(format!(
            "{fname}(): Argument #1 ($context) must be a valid, non-finalized HashContext"
        ))
    }

    fn verify(&self, fname: &str) -> Result<(), Thrown> {
        match (self.get(INTERNAL[1]), self.get(INTERNAL[2])) {
            (Value::Str(_), _) | (_, Value::Str(_)) => Ok(()),
            _ => Err(ContextObject::finalized(fname)),
        }
    }

    fn get(&self, key: &[u8]) -> Value {
        let o = self.0.borrow();
        let v = o.props().get(&PhpStr::from_bytes(key)).map(crate::deref);
        v.unwrap_or(Value::Null)
    }

    /// `hash->ops->hash_update`. A context that a stream's code finalized
    /// meanwhile stays as it is.
    fn update(&self, data: &[u8]) {
        let state = self.get(INTERNAL[1]);
        let mut o = self.0.borrow_mut();
        let props = o.props_mut();
        if let Value::Str(image) = state {
            let algo = props.get(&PhpStr::from_bytes(INTERNAL[0]));
            let algo = algo.map(conv::to_string_bytes).unwrap_or_default();
            if let Some(mut c) = context::from_image(&algo, image.as_bytes()) {
                c.update(data);
                props.insert(PhpStr::from_bytes(INTERNAL[1]), Value::str(c.image()));
            }
        } else if let Some(Value::Str(kept)) = props.get_mut(&PhpStr::from_bytes(INTERNAL[2])) {
            kept.make_mut().extend_from_slice(data);
        }
    }
}

/// `hash_update(HashContext $context, string $data): true`.
fn fn_hash_update(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let c = ContextObject::arg(host, args, "hash_update")?;
    c.verify("hash_update")?;
    match args.get(1).map(crate::deref) {
        Some(Value::Str(s)) => c.update(s.as_bytes()),
        _ => c.update(&bytes(args, 1)),
    }
    Ok(Value::Bool(true))
}

/// `hash_update_stream(HashContext $context, $stream, int $length = -1): int`.
fn fn_hash_update_stream(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const FNAME: &str = "hash_update_stream";
    let c = ContextObject::arg(host, args, FNAME)?;
    let (stream, _) = crate::ext::standard::file::stream_param(host, args, 1, FNAME, "stream")?;
    c.verify(FNAME)?;
    let mut length = args.get(2).map_or(-1, as_int);
    let mut didread = 0;
    while length != 0 {
        let toread = if length > 0 { length.min(1024) } else { 1024 };
        match host.stream_read(&stream, toread) {
            Some(data) if !data.is_empty() => {
                c.update(&data);
                length = length.wrapping_sub(data.len() as i64);
                didread += data.len() as i64;
            }
            _ => break,
        }
    }
    Ok(Value::Int(didread))
}

/// `hash_update_file(HashContext $context, string $filename, $stream_context
/// = null): bool`.
fn fn_hash_update_file(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    const FNAME: &str = "hash_update_file";
    let c = ContextObject::arg(host, args, FNAME)?;
    let path = path_param(args, 1, FNAME, "filename")?;
    let ctx = args.get(2).map_or(Value::Null, crate::deref);
    if !matches!(ctx, Value::Null | Value::Resource(_)) {
        return Err(Thrown::type_error(format!(
            "{FNAME}(): Argument #3 ($stream_context) must be of type resource or null, {} given",
            crate::zend::zpp::zval_value_name(host, &ctx)
        )));
    }
    c.verify(FNAME)?;
    if matches!(ctx, Value::Resource(_)) && !host.is_stream_context(&ctx) {
        return Err(Thrown::type_error(format!(
            "{FNAME}(): supplied resource is not a valid Stream-Context resource"
        )));
    }
    let open = [Value::str(path), Value::str("rb"), Value::Bool(false), ctx];
    let stream = crate::ext::standard::file::fopen_as(host, FNAME, &open)?;
    if !matches!(stream, Value::Resource(_)) {
        return Ok(Value::Bool(false));
    }
    let ok = loop {
        match host.stream_read(&stream, 1024) {
            Some(data) if !data.is_empty() => c.update(&data),
            data => break data.is_some(),
        }
    };
    host.stream_close(&stream);
    Ok(Value::Bool(ok))
}

/// A directory opens, and the first read fails: the notice php gives then.
fn is_directory(host: &mut dyn Host, fname: &str, path: &[u8]) -> Result<bool, Thrown> {
    use std::os::unix::ffi::OsStrExt;
    if path.is_empty()
        || crate::main::streams::split_scheme(path).0 != b"file"
        || crate::main::fopen_wrappers::active()
        || crate::main::streams::userspace::locate(host, path).is_some()
    {
        return Ok(false);
    }
    let local = std::ffi::OsStr::from_bytes(crate::main::streams::file_path(path));
    let dir = std::fs::File::open(local).and_then(|f| f.metadata());
    if !dir.is_ok_and(|m| m.is_dir()) {
        return Ok(false);
    }
    host.consume_resource_ids(1);
    let msg = "Read of 8192 bytes failed with errno=21 Is a directory";
    crate::notice(host, fname, msg)?;
    Ok(true)
}

/// `__hash_context_unserialize($algo, $magic, $state)`: the context, or
/// php's `hash_spec_result` when the state is not one.
fn fn_hash_context_unserialize(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let state = args.get(2).map(crate::deref).unwrap_or(Value::Null);
    let magic = args.get(1).map_or(0, as_int);
    Ok(match context::unserialize(&bytes(args, 0), magic, &state) {
        Ok(image) => Value::str(image),
        Err(code) => Value::Int(code),
    })
}

fn fn_hash_hmac(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let algo = conv::to_string_bytes(&args[0]).to_ascii_lowercase();
    let (data, key) = (str_arg(&args[1]), str_arg(&args[2]));
    let binary = as_bool(args.get(3));
    // hash_hmac rejects non-crypto algorithms (crc32/adler/fnv/…)
    match hmac(&algo, key.as_bytes(), data.as_bytes()) {
        Some(raw) => Ok(Value::str(if binary { raw } else { to_hex(&raw) })),
        None => Err(Thrown::error(
            "ValueError",
            "hash_hmac(): Argument #1 ($algo) must be a valid cryptographic hashing algorithm",
        )),
    }
}

/// `hash_hmac_file($algo, $filename, $key, $binary)`: the algorithm and the
/// file name are checked before the file is opened.
fn fn_hash_hmac_file(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let algo = conv::to_string_bytes(&args[0]).to_ascii_lowercase();
    let key = conv::to_string_bytes(&args[2]);
    if hmac_block_size(&algo).is_none() {
        return Err(Thrown::error(
            "ValueError",
            "hash_hmac_file(): Argument #1 ($algo) must be a valid cryptographic hashing algorithm",
        ));
    }
    let path = path_param(args, 1, "hash_hmac_file", "filename")?;
    if is_directory(host, "hash_hmac_file", &path)? {
        return Ok(Value::Bool(false));
    }
    let Some(stream) = open_file(host, "hash_hmac_file", &path)? else {
        return Ok(Value::Bool(false));
    };
    let block = hmac_block_size(&algo).unwrap_or(64);
    let Some(k) = Wiped::key(block, &key, |k| digest(&algo, k)) else {
        return Ok(Value::Bool(false));
    };
    let mut inner = FileHash::new(&algo, None);
    inner.update(&k.pad(0x36, 0).0);
    if !hash_stream(host, "hash_hmac_file", &stream, &mut inner)? {
        return Ok(Value::Bool(false));
    }
    let mut outer = FileHash::new(&algo, None);
    outer.update(&k.pad(0x5c, 0).0);
    outer.update(&inner.finish(&algo));
    let raw = outer.finish(&algo);
    Ok(Value::str(if as_bool(args.get(3)) {
        raw
    } else {
        to_hex(&raw)
    }))
}

/// `$options` (arg 6) goes to the hash's init, and only the seeded
/// non-cryptographic algorithms read it, which pbkdf2 refuses.
fn fn_hash_pbkdf2(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let algo = conv::to_string_bytes(&args[0]).to_ascii_lowercase();
    let pass = conv::to_string_bytes(&args[1]);
    let salt = conv::to_string_bytes(&args[2]);
    let iterations = as_int(&args[3]);
    let length = args.get(4).map(as_int).unwrap_or(0);
    let binary = as_bool(args.get(5));
    if hmac_block_size(&algo).is_none() {
        return Err(Thrown::error(
            "ValueError",
            "hash_pbkdf2(): Argument #1 ($algo) must be a valid cryptographic hashing algorithm",
        ));
    }
    if iterations <= 0 {
        return Err(Thrown::error(
            "ValueError",
            "hash_pbkdf2(): Argument #4 ($iterations) must be greater than 0",
        ));
    }
    if length < 0 {
        return Err(Thrown::error(
            "ValueError",
            "hash_pbkdf2(): Argument #5 ($length) must be greater than or equal to 0",
        ));
    }
    let key_len = length as usize;
    // $length counts the output: bytes when raw, hex digits otherwise (0:
    // the digest's full length), so only ceil(length / 2) bytes are derived
    // for hex output.
    let h_len = digest(&algo, b"").map_or(0, |d| d.len());
    let raw_len = match (key_len, binary) {
        (0, _) => h_len,
        (n, true) => n,
        (n, false) => n.div_ceil(2),
    };
    // safe_emalloc(loops, digest_size, 0) for the derived blocks: past the
    // hard limit php exits; don't allocate (or abort) here either.
    if h_len > 0
        && !rhp_values::mem::alloc_check(((raw_len.max(1) - 1) / h_len + 1).saturating_mul(h_len))
    {
        return Ok(Value::Null);
    }
    match pbkdf2(&algo, &pass, &salt, iterations, raw_len) {
        Some(raw) => {
            if binary {
                Ok(Value::str(raw))
            } else {
                let mut hex = to_hex(&raw);
                if key_len != 0 {
                    hex.truncate(key_len);
                }
                Ok(Value::str(hex))
            }
        }
        None => Err(invalid_algo("hash_pbkdf2")),
    }
}

/// RFC 5869 HKDF over HMAC (PHP_FUNCTION(hash_hkdf)): raw output.
fn fn_hash_hkdf(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let algo = conv::to_string_bytes(&args[0]).to_ascii_lowercase();
    let ikm = conv::to_string_bytes(&args[1]);
    let length = args.get(2).map(as_int).unwrap_or(0);
    let info = args.get(3).map(conv::to_string_bytes).unwrap_or_default();
    let salt = args.get(4).map(conv::to_string_bytes).unwrap_or_default();
    let Some(size) = hmac_block_size(&algo)
        .and_then(|_| digest(&algo, b""))
        .map(|d| d.len())
    else {
        return Err(Thrown::error(
            "ValueError",
            "hash_hkdf(): Argument #1 ($algo) must be a valid cryptographic hashing algorithm",
        ));
    };
    if ikm.is_empty() {
        return Err(Thrown::error(
            "ValueError",
            "hash_hkdf(): Argument #2 ($key) must not be empty",
        ));
    }
    let length = match length {
        n if n < 0 => {
            return Err(Thrown::error(
                "ValueError",
                "hash_hkdf(): Argument #3 ($length) must be greater than or equal to 0",
            ))
        }
        0 => size,
        n if n as u64 > size as u64 * 255 => {
            return Err(Thrown::error(
                "ValueError",
                format!(
                    "hash_hkdf(): Argument #3 ($length) must be less than or equal to {}",
                    size * 255
                ),
            ))
        }
        n => n as usize,
    };
    let fail = || invalid_algo("hash_hkdf");
    // Extract, then expand.
    let prk = Wiped(hmac(&algo, &salt, &ikm).ok_or_else(fail)?);
    let mut out = Vec::with_capacity(length);
    let mut t: Vec<u8> = Vec::new();
    let mut i: u8 = 1;
    while out.len() < length {
        let mut msg = std::mem::take(&mut t);
        msg.extend_from_slice(&info);
        msg.push(i);
        t = hmac(&algo, &prk.0, &msg).ok_or_else(fail)?;
        let n = (length - out.len()).min(t.len());
        out.extend_from_slice(&t[..n]);
        i = i.wrapping_add(1);
    }
    Ok(Value::str(out))
}

fn fn_hash_equals(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    // zpp takes any value ("zz"); only strings compare.
    let mut strs = [Vec::new(), Vec::new()];
    for (i, name) in ["known_string", "user_string"].into_iter().enumerate() {
        match deref(&args[i]) {
            Value::Str(s) => strs[i] = s.as_bytes().to_vec(),
            other => {
                return Err(Thrown::type_error(format!(
                    "hash_equals(): Argument #{} (${name}) must be of type string, {} given",
                    i + 1,
                    crate::zend::zpp::zval_value_name(host, &other)
                )))
            }
        }
    }
    let [known, user] = strs;
    // constant-time compare (length first, then byte diff accumulation)
    let eq = known.len() == user.len()
        && known
            .iter()
            .zip(user.iter())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    Ok(Value::Bool(eq))
}

/// The hash algorithms, in php_hash_hashtable order.
pub(crate) fn algo_names() -> &'static [&'static str] {
    ALGOS
}

fn fn_hash_algos(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(string_list(ALGOS))
}

fn fn_hash_hmac_algos(_: &mut dyn Host, _args: &[Value]) -> Result<Value, Thrown> {
    Ok(string_list(HMAC_ALGOS))
}

fn string_list(names: &[&str]) -> Value {
    let mut arr = PhpArray::new();
    for (i, name) in names.iter().enumerate() {
        arr.insert(ArrayKey::Int(i as i64), Value::str(*name));
    }
    Value::Array(arr)
}

/// Every algorithm rhp's `hash()` accepts, in PHP's `hash_algos()` order.
const ALGOS: &[&str] = &[
    "md2",
    "md4",
    "md5",
    "sha1",
    "sha224",
    "sha256",
    "sha384",
    "sha512/224",
    "sha512/256",
    "sha512",
    "sha3-224",
    "sha3-256",
    "sha3-384",
    "sha3-512",
    "ripemd128",
    "ripemd160",
    "ripemd256",
    "ripemd320",
    "whirlpool",
    "tiger128,3",
    "tiger160,3",
    "tiger192,3",
    "tiger128,4",
    "tiger160,4",
    "tiger192,4",
    "snefru",
    "snefru256",
    "gost",
    "gost-crypto",
    "adler32",
    "crc32",
    "crc32b",
    "crc32c",
    "fnv132",
    "fnv1a32",
    "fnv164",
    "fnv1a64",
    "joaat",
    "murmur3a",
    "murmur3c",
    "murmur3f",
    "xxh32",
    "xxh64",
    "xxh3",
    "xxh128",
    "haval128,3",
    "haval160,3",
    "haval192,3",
    "haval224,3",
    "haval256,3",
    "haval128,4",
    "haval160,4",
    "haval192,4",
    "haval224,4",
    "haval256,4",
    "haval128,5",
    "haval160,5",
    "haval192,5",
    "haval224,5",
    "haval256,5",
];

/// The subset valid for `hash_hmac()` / `hash_pbkdf2()` — crypto algorithms only.
const HMAC_ALGOS: &[&str] = &[
    "md2",
    "md4",
    "md5",
    "sha1",
    "sha224",
    "sha256",
    "sha384",
    "sha512/224",
    "sha512/256",
    "sha512",
    "sha3-224",
    "sha3-256",
    "sha3-384",
    "sha3-512",
    "ripemd128",
    "ripemd160",
    "ripemd256",
    "ripemd320",
    "whirlpool",
    "tiger128,3",
    "tiger160,3",
    "tiger192,3",
    "tiger128,4",
    "tiger160,4",
    "tiger192,4",
    "snefru",
    "snefru256",
    "gost",
    "gost-crypto",
    "haval128,3",
    "haval160,3",
    "haval192,3",
    "haval224,3",
    "haval256,3",
    "haval128,4",
    "haval160,4",
    "haval192,4",
    "haval224,4",
    "haval256,4",
    "haval128,5",
    "haval160,5",
    "haval192,5",
    "haval224,5",
    "haval256,5",
];

// ---------------------------------------------------------------------------
// registration
// ---------------------------------------------------------------------------

pub fn register(m: &mut crate::Registry) {
    crate::register(
        m,
        &[
            ("hash", fn_hash),
            ("hash_file", fn_hash_file),
            ("hash_update", fn_hash_update),
            ("hash_update_stream", fn_hash_update_stream),
            ("hash_update_file", fn_hash_update_file),
            ("hash_hmac", fn_hash_hmac),
            ("hash_hmac_file", fn_hash_hmac_file),
            ("hash_pbkdf2", fn_hash_pbkdf2),
            ("hash_hkdf", fn_hash_hkdf),
            ("hash_equals", fn_hash_equals),
            ("hash_algos", fn_hash_algos),
            ("hash_hmac_algos", fn_hash_hmac_algos),
            ("mhash", fn_mhash),
            ("mhash_count", fn_mhash_count),
            ("mhash_get_block_size", fn_mhash_get_block_size),
            ("mhash_get_hash_name", fn_mhash_get_hash_name),
            ("mhash_keygen_s2k", fn_mhash_keygen_s2k),
        ],
    );
    crate::register_helpers(
        m,
        &[
            ("__hash_init_options", fn_hash_init_options, 2, Some(2)),
            ("__hash_digest", fn_hash_digest, 3, Some(3)),
            ("__hash_context_new", fn_hash_context_new, 2, Some(2)),
            ("__hash_context_update", fn_hash_context_update, 3, Some(3)),
            ("__hash_context_final", fn_hash_context_final, 3, Some(3)),
            ("__hash_context_load", fn_hash_context_load, 2, Some(2)),
            ("__hash_hmac_key", fn_hash_hmac_key, 2, Some(2)),
            ("__hash_key_guard", fn_hash_key_guard, 1, Some(1)),
            ("__hash_key_free", fn_hash_key_free, 1, Some(1)),
            (
                "__hash_context_serialize",
                fn_hash_context_serialize,
                3,
                Some(3),
            ),
            (
                "__hash_context_unserialize",
                fn_hash_context_unserialize,
                3,
                Some(3),
            ),
        ],
    );
}

/// `HASH_HMAC` and the `MHASH_*` algorithm numbers (php's mhash_init).
pub fn constants() -> Vec<(&'static str, Value)> {
    let mut v = vec![("HASH_HMAC", Value::Int(1))];
    for (n, row) in MHASH.iter().enumerate() {
        if let Some((c, _)) = row {
            v.push((c, Value::Int(n as i64)));
        }
    }
    v
}

/// php's `mhash_to_hash` (PHP_MHASH_BC): by algorithm number, the
/// constant's name and the hash algorithm.
const MHASH: [Option<(&str, &str)>; 42] = [
    Some(("MHASH_CRC32", "crc32")),
    Some(("MHASH_MD5", "md5")),
    Some(("MHASH_SHA1", "sha1")),
    Some(("MHASH_HAVAL256", "haval256,3")),
    None,
    Some(("MHASH_RIPEMD160", "ripemd160")),
    None,
    Some(("MHASH_TIGER", "tiger192,3")),
    Some(("MHASH_GOST", "gost")),
    Some(("MHASH_CRC32B", "crc32b")),
    Some(("MHASH_HAVAL224", "haval224,3")),
    Some(("MHASH_HAVAL192", "haval192,3")),
    Some(("MHASH_HAVAL160", "haval160,3")),
    Some(("MHASH_HAVAL128", "haval128,3")),
    Some(("MHASH_TIGER128", "tiger128,3")),
    Some(("MHASH_TIGER160", "tiger160,3")),
    Some(("MHASH_MD4", "md4")),
    Some(("MHASH_SHA256", "sha256")),
    Some(("MHASH_ADLER32", "adler32")),
    Some(("MHASH_SHA224", "sha224")),
    Some(("MHASH_SHA512", "sha512")),
    Some(("MHASH_SHA384", "sha384")),
    Some(("MHASH_WHIRLPOOL", "whirlpool")),
    Some(("MHASH_RIPEMD128", "ripemd128")),
    Some(("MHASH_RIPEMD256", "ripemd256")),
    Some(("MHASH_RIPEMD320", "ripemd320")),
    None,
    Some(("MHASH_SNEFRU256", "snefru256")),
    Some(("MHASH_MD2", "md2")),
    Some(("MHASH_FNV132", "fnv132")),
    Some(("MHASH_FNV1A32", "fnv1a32")),
    Some(("MHASH_FNV164", "fnv164")),
    Some(("MHASH_FNV1A64", "fnv1a64")),
    Some(("MHASH_JOAAT", "joaat")),
    Some(("MHASH_CRC32C", "crc32c")),
    Some(("MHASH_MURMUR3A", "murmur3a")),
    Some(("MHASH_MURMUR3C", "murmur3c")),
    Some(("MHASH_MURMUR3F", "murmur3f")),
    Some(("MHASH_XXH32", "xxh32")),
    Some(("MHASH_XXH64", "xxh64")),
    Some(("MHASH_XXH3", "xxh3")),
    Some(("MHASH_XXH128", "xxh128")),
];

/// mhash_init registers every `MHASH_*` constant deprecated.
pub(crate) fn constant_deprecation(name: &[u8]) -> Option<String> {
    // (asked on every run-time constant fetch)
    if !name.starts_with(b"MHASH_") {
        return None;
    }
    MHASH
        .iter()
        .flatten()
        .any(|(c, _)| c.as_bytes() == name)
        .then(|| {
            format!(
                "Constant {} is deprecated since 8.5, as the mhash*() functions were deprecated",
                String::from_utf8_lossy(name)
            )
        })
}

fn mhash_row(n: i64) -> Option<(&'static str, &'static str)> {
    usize::try_from(n)
        .ok()
        .and_then(|n| MHASH.get(n).copied().flatten())
}

fn fn_mhash(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let Some((_, algo)) = mhash_row(as_int(&args[0])) else {
        return Ok(Value::Bool(false));
    };
    let data = conv::to_string_bytes(&args[1]);
    match args.get(2).map(crate::zend::zpp::deref) {
        Some(Value::Null) | None => Ok(Value::str(
            digest(algo.as_bytes(), &data).unwrap_or_default(),
        )),
        Some(k) => {
            let key = conv::to_string_bytes(&k);
            match hmac(algo.as_bytes(), &key, &data) {
                Some(raw) => Ok(Value::str(raw)),
                None => Err(Thrown::error(
                    "ValueError",
                    "mhash(): Argument #1 ($algo) must be a valid cryptographic hashing algorithm",
                )),
            }
        }
    }
}

fn fn_mhash_count(_: &mut dyn Host, _: &[Value]) -> Result<Value, Thrown> {
    Ok(Value::Int(MHASH.len() as i64 - 1))
}

fn fn_mhash_get_block_size(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(match mhash_row(as_int(&args[0])) {
        Some((_, algo)) => Value::Int(digest(algo.as_bytes(), b"").map_or(0, |d| d.len()) as i64),
        None => Value::Bool(false),
    })
}

fn fn_mhash_get_hash_name(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    Ok(match mhash_row(as_int(&args[0])) {
        Some((c, _)) => Value::str(c.as_bytes()["MHASH_".len()..].to_vec()),
        None => Value::Bool(false),
    })
}

/// The salted S2K: block i hashes i NUL bytes, the salt padded to 8 bytes
/// and the password.
fn fn_mhash_keygen_s2k(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let password = conv::to_string_bytes(&args[1]);
    let mut salt = conv::to_string_bytes(&args[2]);
    let bytes = as_int(&args[3]) as i32;
    if bytes <= 0 {
        return Err(Thrown::error(
            "ValueError",
            "mhash_keygen_s2k(): Argument #4 ($length) must be a greater than 0",
        ));
    }
    salt.resize(8, 0);
    let Some((_, algo)) = mhash_row(as_int(&args[0])) else {
        return Ok(Value::Bool(false));
    };
    let block = digest(algo.as_bytes(), b"").map_or(0, |d| d.len());
    if block == 0 {
        return Ok(Value::Bool(false));
    }
    let bytes = bytes as usize;
    let mut key = Vec::with_capacity(bytes + block);
    let mut i = 0;
    while key.len() < bytes {
        let mut input = vec![0u8; i];
        input.extend_from_slice(&salt);
        input.extend_from_slice(&password);
        key.extend(digest(algo.as_bytes(), &input).unwrap_or_default());
        i += 1;
    }
    key.truncate(bytes);
    Ok(Value::str(key))
}

/// The incremental-hashing API. A `HashContext` buffers the data fed to it
/// and digests it on `hash_final` with the one-shot primitives (the result
/// is identical to php's streaming state machines).
pub const PRELUDE_PHP: &str = include_str!("prelude.php");
