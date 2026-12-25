//! php's incremental hash contexts: each algorithm's `hash_init`,
//! `hash_update` and `hash_final` over the context struct itself. A
//! `HashContext` keeps that struct as a string, byte for byte what the C
//! allocates, so a clone copies it and `php_hash_serialize_spec` reads it.
//!
//! The block functions are those of the one-shot digests (RustCrypto's cores,
//! and this module's HAVAL, Tiger and Snefru); only the buffering around them
//! is php's, because the bytes a buffer keeps from earlier blocks show in the
//! serialized form.

use digest::block_api::{Block, BlockSizeUser, Buffer, CoreProxy, FixedOutputCore, UpdateCore};
use digest::common::hazmat::{SerializableState, SerializedState};
use libz_sys as z;
use rhp_values::ops::deref;
use rhp_values::{ArrayKey, PhpArray, Value};

use super::murmur::{Murmur3a, Murmur3c, Murmur3f};
use super::xxhash::{Xxh32, Xxh64};
use super::{haval, snefru, tiger};

/// One algorithm's context.
pub(super) trait Context {
    fn update(&mut self, data: &[u8]);
    fn finish(&mut self) -> Vec<u8>;
    /// The C struct.
    fn image(&self) -> Vec<u8>;
    fn load(&mut self, image: &[u8]);
}

/// The compression function and finalization of a block-based algorithm.
pub(super) trait Core {
    /// Process whole blocks.
    fn blocks(&mut self, data: &[u8]);
    /// The digest, given the unprocessed bytes and the message length.
    fn finish(&mut self, tail: &[u8], total: u64) -> Vec<u8>;
    /// The chaining state as the C struct holds it.
    fn state(&self) -> Vec<u8>;
    /// `total` bytes led to `state`.
    fn set_state(&mut self, state: &[u8], total: u64);
}

/// Where php keeps the length and how it treats the buffer.
#[derive(Clone, Copy, PartialEq)]
enum Style {
    /// `state, count[2], buffer`, a 64-bit count (MD4, SHA-1, SHA-256, ...).
    Count32,
    /// The same with a 128-bit count (SHA-512).
    Count64,
    Md5,
    Md2,
    Whirlpool,
    Tiger,
    Snefru,
    Gost,
}

struct Blocks<C> {
    core: C,
    style: Style,
    buffer: Vec<u8>,
    pos: usize,
    total: u64,
    /// `PHP_MD5_CTX.block`: the words of the last block, which only machines
    /// without unaligned loads keep.
    md5_block: [u8; 64],
}

const MD5_KEEPS_BLOCK: bool = !cfg!(any(target_arch = "x86", target_arch = "x86_64"));

/// (The buffer may hold an HMAC key's pad.)
impl<C> Drop for Blocks<C> {
    fn drop(&mut self) {
        super::wipe(&mut self.buffer);
        super::wipe(&mut self.md5_block);
    }
}

impl<C: Core> Blocks<C> {
    fn boxed(core: C, block: usize, style: Style) -> Box<dyn Context>
    where
        C: 'static,
    {
        Box::new(Blocks {
            core,
            style,
            buffer: vec![0; block],
            pos: 0,
            total: 0,
            md5_block: [0; 64],
        })
    }

    fn process(&mut self, data: &[u8]) {
        self.core.blocks(data);
        if self.style == Style::Md5 && MD5_KEEPS_BLOCK {
            if let Some(last) = data.last_chunk::<64>() {
                self.md5_block = *last;
            }
        }
    }

    /// Complete the buffered block from `data` and process it.
    fn complete<'a>(&mut self, data: &'a [u8]) -> &'a [u8] {
        let (head, rest) = data.split_at(self.buffer.len() - self.pos);
        self.buffer[self.pos..].copy_from_slice(head);
        let block = std::mem::take(&mut self.buffer);
        self.process(&block);
        self.buffer = block;
        self.pos = 0;
        rest
    }
}

impl<C: Core> Context for Blocks<C> {
    fn update(&mut self, mut data: &[u8]) {
        let n = self.buffer.len();
        self.total = self.total.wrapping_add(data.len() as u64);
        if self.pos + data.len() >= n {
            match self.style {
                // the C always goes through the buffer first
                Style::Count32 | Style::Count64 => data = self.complete(data),
                _ if self.pos > 0 => data = self.complete(data),
                _ => {}
            }
            let (whole, rest) = data.split_at(data.len() / n * n);
            if !whole.is_empty() {
                self.process(whole);
            }
            match self.style {
                Style::Tiger | Style::Snefru | Style::Gost => self.buffer.fill(0),
                // byte by byte through the buffer
                Style::Whirlpool if !whole.is_empty() => {
                    self.buffer.copy_from_slice(&whole[whole.len() - n..]);
                }
                _ => {}
            }
            data = rest;
            if self.style == Style::Whirlpool {
                self.buffer[0] = 0;
            }
        }
        self.buffer[self.pos..self.pos + data.len()].copy_from_slice(data);
        self.pos += data.len();
        if self.style == Style::Whirlpool && !data.is_empty() {
            self.buffer[self.pos] = 0;
        }
    }

    fn finish(&mut self) -> Vec<u8> {
        self.core.finish(&self.buffer[..self.pos], self.total)
    }

    fn image(&self) -> Vec<u8> {
        let mut out = self.core.state();
        let bits = self.total.wrapping_mul(8);
        let pos = self.pos as u32;
        match self.style {
            Style::Count32 => {
                out.extend(bits.to_le_bytes());
                out.extend(&self.buffer);
            }
            Style::Count64 => {
                out.extend((u128::from(self.total) * 8).to_le_bytes());
                out.extend(&self.buffer);
            }
            Style::Md5 => {
                let mut o = (self.total as u32 & 0x1fff_ffff).to_le_bytes().to_vec();
                o.extend(((self.total >> 29) as u32).to_le_bytes());
                o.extend(out);
                o.extend(&self.buffer);
                o.extend(self.md5_block);
                out = o;
            }
            Style::Md2 => {
                out.extend(&self.buffer);
                out.push(pos as u8);
            }
            Style::Whirlpool => {
                out.extend([0; 16]);
                out.extend((u128::from(self.total) * 8).to_be_bytes());
                out.extend(pos.to_le_bytes());
                out.extend((pos * 8).to_le_bytes());
                out.extend(&self.buffer);
            }
            Style::Tiger => {
                out.extend(bits.wrapping_sub(u64::from(pos) * 8).to_le_bytes());
                out.extend(&self.buffer);
                out.extend(pos.to_le_bytes());
            }
            Style::Snefru => {
                out.extend(((bits >> 32) as u32).to_le_bytes());
                out.extend((bits as u32).to_le_bytes());
                out.push(pos as u8);
                out.extend(&self.buffer);
            }
            Style::Gost => {
                out.extend(bits.to_le_bytes());
                out.push(pos as u8);
                out.extend(&self.buffer);
            }
        }
        out
    }

    fn load(&mut self, image: &[u8]) {
        let n = self.buffer.len();
        let state = self.core.state().len();
        let mut r = Reader(image);
        let state_bytes;
        match self.style {
            Style::Count32 | Style::Count64 => {
                state_bytes = r.bytes(state);
                self.total = r.u64() / 8;
                if self.style == Style::Count64 {
                    self.total |= r.u64() << 61;
                }
                self.pos = (self.total % n as u64) as usize;
                self.buffer.copy_from_slice(r.bytes(n));
            }
            Style::Md5 => {
                self.total = u64::from(r.u32());
                self.total += u64::from(r.u32()) << 29;
                self.pos = (self.total % 64) as usize;
                state_bytes = r.bytes(state);
                self.buffer.copy_from_slice(r.bytes(n));
                self.md5_block.copy_from_slice(r.bytes(64));
            }
            Style::Md2 => {
                state_bytes = r.bytes(state);
                self.buffer.copy_from_slice(r.bytes(n));
                self.pos = r.bytes(1)[0].into();
            }
            Style::Whirlpool => {
                state_bytes = r.bytes(state);
                r.bytes(24);
                self.total = u64::from_be_bytes(*r.array()) / 8;
                self.pos = r.u32() as usize;
                r.u32();
                self.buffer.copy_from_slice(r.bytes(n));
            }
            Style::Tiger => {
                state_bytes = r.bytes(state);
                let passed = r.u64() / 8;
                self.buffer.copy_from_slice(r.bytes(n));
                self.pos = r.u32() as usize;
                self.total = passed.wrapping_add(self.pos as u64);
            }
            Style::Snefru | Style::Gost => {
                state_bytes = r.bytes(state);
                let (a, b) = (u64::from(r.u32()), u64::from(r.u32()));
                self.total = match self.style {
                    Style::Snefru => a << 32 | b,
                    _ => b << 32 | a,
                } / 8;
                self.pos = r.bytes(1)[0].into();
                self.buffer.copy_from_slice(r.bytes(n));
            }
        }
        self.core
            .set_state(state_bytes, self.total.wrapping_sub(self.pos as u64));
    }
}

/// Reads an image's fields in order.
pub(super) struct Reader<'a>(pub(super) &'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        head
    }

    pub(super) fn array<const N: usize>(&mut self) -> &'a [u8; N] {
        self.bytes(N).try_into().expect("N bytes")
    }

    pub(super) fn u32(&mut self) -> u32 {
        u32::from_le_bytes(*self.array())
    }

    pub(super) fn u64(&mut self) -> u64 {
        u64::from_le_bytes(*self.array())
    }
}

/// A RustCrypto block function. Its serialized form starts with the chaining
/// state, followed by the block count; GOST has `h, n, sigma` there.
struct Crypto<C> {
    core: C,
    state: usize,
    /// Whirlpool's crate keeps the state's words byte-swapped.
    swapped: bool,
}

/// Reverse the bytes of each 64-bit word.
fn swap_words(state: &mut [u8]) {
    state.chunks_mut(8).for_each(<[u8]>::reverse);
}

impl<C> Core for Crypto<C>
where
    C: FixedOutputCore + UpdateCore + SerializableState,
{
    fn blocks(&mut self, data: &[u8]) {
        self.core.update_blocks(Block::<C>::slice_as_chunks(data).0);
    }

    fn finish(&mut self, tail: &[u8], _: u64) -> Vec<u8> {
        let mut out = digest::Output::<C>::default();
        self.core
            .finalize_fixed_core(&mut Buffer::<C>::new(tail), &mut out);
        out.to_vec()
    }

    fn state(&self) -> Vec<u8> {
        let mut state = self.core.serialize()[..self.state].to_vec();
        if self.swapped {
            swap_words(&mut state);
        }
        state
    }

    fn set_state(&mut self, state: &[u8], total: u64) {
        let mut s = SerializedState::<C>::default();
        s[..self.state].copy_from_slice(state);
        if self.swapped {
            swap_words(&mut s[..self.state]);
        }
        if let Some(count) = s[self.state..].first_chunk_mut::<8>() {
            *count = (total / C::block_size() as u64).to_le_bytes();
        }
        self.core = C::deserialize(&s).unwrap_or_else(|_| unreachable!("a plain state"));
    }
}

struct Gost<C>(C);

impl<C> Core for Gost<C>
where
    C: FixedOutputCore + UpdateCore + SerializableState,
{
    fn blocks(&mut self, data: &[u8]) {
        self.0.update_blocks(Block::<C>::slice_as_chunks(data).0);
    }

    fn finish(&mut self, tail: &[u8], _: u64) -> Vec<u8> {
        let mut out = digest::Output::<C>::default();
        self.0
            .finalize_fixed_core(&mut Buffer::<C>::new(tail), &mut out);
        out.to_vec()
    }

    fn state(&self) -> Vec<u8> {
        let s = self.0.serialize();
        [&s[..32], &s[64..]].concat()
    }

    fn set_state(&mut self, state: &[u8], total: u64) {
        let mut s = SerializedState::<C>::default();
        s[..32].copy_from_slice(&state[..32]);
        s[32..48].copy_from_slice(&(u128::from(total) * 8).to_le_bytes());
        s[64..].copy_from_slice(&state[32..]);
        self.0 = C::deserialize(&s).unwrap_or_else(|_| unreachable!("a plain state"));
    }
}

fn crypto<D>(state: usize, style: Style) -> Box<dyn Context>
where
    D: CoreProxy,
    D::Core: FixedOutputCore + UpdateCore + SerializableState + Default + 'static,
{
    let core = Crypto {
        core: D::Core::default(),
        state,
        swapped: style == Style::Whirlpool,
    };
    Blocks::boxed(core, D::Core::block_size(), style)
}

/// The lanes the lane-complementing Keccak keeps inverted.
const COMPLEMENTED: [usize; 6] = [1, 2, 8, 12, 17, 20];

/// `Keccak_HashInstance`: the sponge absorbs a partial block at once.
struct Sha3<D>(D);

impl<D> Context for Sha3<D>
where
    D: digest::Digest + SerializableState + Clone,
{
    fn update(&mut self, data: &[u8]) {
        digest::Digest::update(&mut self.0, data);
    }

    fn finish(&mut self) -> Vec<u8> {
        self.0.clone().finalize().to_vec()
    }

    fn image(&self) -> Vec<u8> {
        let s = self.0.serialize();
        let mut out = s[..200].to_vec();
        complement(&mut out);
        out.extend([0; 4]);
        out.extend(u32::from(s[200]).to_le_bytes());
        out.extend([0; 9]);
        out
    }

    fn load(&mut self, image: &[u8]) {
        let mut s = SerializedState::<D>::default();
        s[..200].copy_from_slice(&image[..200]);
        complement(&mut s[..200]);
        s[200] = image[204];
        self.0 = D::deserialize(&s).unwrap_or_else(|_| unreachable!("the position is checked"));
    }
}

fn complement(state: &mut [u8]) {
    for lane in COMPLEMENTED {
        for b in &mut state[lane * 8..lane * 8 + 8] {
            *b = !*b;
        }
    }
}

/// The checksums whose context is one word.
struct Word {
    step: fn(u64, &[u8]) -> u64,
    last: fn(u64) -> Vec<u8>,
    size: usize,
    value: u64,
}

impl Context for Word {
    fn update(&mut self, data: &[u8]) {
        self.value = (self.step)(self.value, data);
    }

    fn finish(&mut self) -> Vec<u8> {
        (self.last)(self.value)
    }

    fn image(&self) -> Vec<u8> {
        self.value.to_le_bytes()[..self.size].to_vec()
    }

    fn load(&mut self, image: &[u8]) {
        let mut b = [0; 8];
        b[..self.size].copy_from_slice(&image[..self.size]);
        self.value = u64::from_le_bytes(b);
    }
}

fn word(
    size: usize,
    value: u64,
    step: fn(u64, &[u8]) -> u64,
    last: fn(u64) -> Vec<u8>,
) -> Box<dyn Context> {
    Box::new(Word {
        step,
        last,
        size,
        value,
    })
}

fn be32(v: u64) -> Vec<u8> {
    (v as u32).to_be_bytes().to_vec()
}

fn be64(v: u64) -> Vec<u8> {
    v.to_be_bytes().to_vec()
}

/// zlib keeps the CRC inverted between calls, php the plain register.
fn crc32b(state: u64, data: &[u8]) -> u64 {
    let mut crc = z::uLong::from(!(state as u32));
    for chunk in data.chunks(1 << 30) {
        // SAFETY: `chunk` is a live slice of the length passed.
        crc = unsafe { z::crc32(crc, chunk.as_ptr(), chunk.len() as z::uInt) };
    }
    u64::from(!(crc as u32))
}

fn adler32(state: u64, data: &[u8]) -> u64 {
    let mut sum = state as z::uLong;
    for chunk in data.chunks(1 << 30) {
        // SAFETY: `chunk` is a live slice of the length passed.
        sum = unsafe { z::adler32(sum, chunk.as_ptr(), chunk.len() as z::uInt) };
    }
    u64::from(sum as u32)
}

/// `algo`'s context after `hash_init`; None for xxh3 and xxh128, whose state
/// php does not serialize, and for an unknown name.
pub(super) fn new(algo: &[u8], seed: i64) -> Option<Box<dyn Context>> {
    use Style::*;
    let crc = u64::from(u32::MAX);
    Some(match algo {
        b"md2" => crypto::<md2::Md2>(64, Md2),
        b"md4" => crypto::<md4::Md4>(16, Count32),
        b"md5" => crypto::<md5::Md5>(16, Md5),
        b"sha1" => crypto::<sha1::Sha1>(20, Count32),
        b"sha224" => crypto::<sha2::Sha224>(32, Count32),
        b"sha256" => crypto::<sha2::Sha256>(32, Count32),
        b"sha384" => crypto::<sha2::Sha384>(64, Count64),
        b"sha512/224" => crypto::<sha2::Sha512_224>(64, Count64),
        b"sha512/256" => crypto::<sha2::Sha512_256>(64, Count64),
        b"sha512" => crypto::<sha2::Sha512>(64, Count64),
        b"sha3-224" => Box::new(Sha3(sha3::Sha3_224::default())),
        b"sha3-256" => Box::new(Sha3(sha3::Sha3_256::default())),
        b"sha3-384" => Box::new(Sha3(sha3::Sha3_384::default())),
        b"sha3-512" => Box::new(Sha3(sha3::Sha3_512::default())),
        b"ripemd128" => crypto::<ripemd::Ripemd128>(16, Count32),
        b"ripemd160" => crypto::<ripemd::Ripemd160>(20, Count32),
        b"ripemd256" => crypto::<ripemd::Ripemd256>(32, Count32),
        b"ripemd320" => crypto::<ripemd::Ripemd320>(40, Count32),
        b"whirlpool" => crypto::<whirlpool::Whirlpool>(64, Whirlpool),
        b"tiger128,3" => Blocks::boxed(tiger::Tiger::new(3, 16), 64, Tiger),
        b"tiger160,3" => Blocks::boxed(tiger::Tiger::new(3, 20), 64, Tiger),
        b"tiger192,3" => Blocks::boxed(tiger::Tiger::new(3, 24), 64, Tiger),
        b"tiger128,4" => Blocks::boxed(tiger::Tiger::new(4, 16), 64, Tiger),
        b"tiger160,4" => Blocks::boxed(tiger::Tiger::new(4, 20), 64, Tiger),
        b"tiger192,4" => Blocks::boxed(tiger::Tiger::new(4, 24), 64, Tiger),
        b"snefru" | b"snefru256" => Blocks::boxed(snefru::Snefru::default(), 32, Snefru),
        b"gost" => Blocks::boxed(
            self::Gost(<gost94::Gost94Test as CoreProxy>::Core::default()),
            32,
            Style::Gost,
        ),
        b"gost-crypto" => Blocks::boxed(
            self::Gost(<gost94::Gost94CryptoPro as CoreProxy>::Core::default()),
            32,
            Style::Gost,
        ),
        b"adler32" => word(4, 1, adler32, be32),
        b"crc32" => word(4, crc, super::crc32_msb, |v| {
            (!(v as u32)).to_le_bytes().to_vec()
        }),
        b"crc32b" => word(4, crc, crc32b, |v| be32(!v)),
        b"crc32c" => word(4, crc, super::crc32c, |v| be32(!v)),
        b"fnv132" => word(4, super::FNV32, super::fnv1_32, be32),
        b"fnv1a32" => word(4, super::FNV32, super::fnv1a_32, be32),
        b"fnv164" => word(8, super::FNV64, super::fnv1_64, be64),
        b"fnv1a64" => word(8, super::FNV64, super::fnv1a_64, be64),
        b"joaat" => word(4, 0, super::joaat, |v| be32(super::joaat_final(v))),
        b"murmur3a" => Box::new(Murmur3a::new(seed as u32)),
        b"murmur3c" => Box::new(Murmur3c::new(seed as u32)),
        b"murmur3f" => Box::new(Murmur3f::new(seed as u64)),
        b"xxh32" => Box::new(Xxh32::new(seed as u32)),
        b"xxh64" => Box::new(Xxh64::new(seed as u64)),
        _ => {
            let (bits, passes) = super::parse_haval(algo)?;
            Blocks::boxed(haval::Haval::new(bits, passes), 128, Count32)
        }
    })
}

/// `algo`'s context as `image` holds it.
pub(super) fn from_image(algo: &[u8], image: &[u8]) -> Option<Box<dyn Context>> {
    let mut c = new(algo, 0)?;
    c.load(image);
    Some(c)
}

const HASH_SPEC_FAILURE: i64 = -1;
const BYTE_OFFSET_POS_ERROR: i64 = -1000;
const CONTEXT_VALIDATION_FAILURE: i64 = -2000;

/// `serialize_spec` and the magic number that goes with it.
fn spec(algo: &[u8]) -> Option<(&'static str, i64)> {
    const MAGIC_SPEC: i64 = 2;
    // sha3/generic64lc
    const MAGIC_KECCAK: i64 = 100;
    let spec = match algo {
        b"md2" => "b48b16b16b.",
        b"md4" | b"ripemd128" => "l4l2b64.",
        b"md5" => "llllllb64l16.",
        b"sha1" | b"ripemd160" => "l5l2b64.",
        b"sha224" | b"sha256" | b"ripemd256" => "l8l2b64.",
        b"sha384" | b"sha512/224" | b"sha512/256" | b"sha512" => "q8q2b128.",
        b"sha3-224" | b"sha3-256" | b"sha3-384" | b"sha3-512" => {
            return Some(("b200IiIIB", MAGIC_KECCAK))
        }
        b"ripemd320" => "l10l2b64.",
        b"whirlpool" => "q8b32iib64.",
        b"tiger128,3" | b"tiger160,3" | b"tiger192,3" | b"tiger128,4" | b"tiger160,4"
        | b"tiger192,4" => "q3qb64l",
        b"snefru" | b"snefru256" | b"gost" | b"gost-crypto" => "l16l2bb32",
        b"adler32" | b"crc32" | b"crc32b" | b"crc32c" | b"fnv132" | b"fnv1a32" | b"joaat" => "l.",
        b"fnv164" | b"fnv1a64" => "q.",
        b"murmur3a" => "lll",
        b"murmur3c" => "lllllllll",
        b"murmur3f" => "qqqql",
        b"xxh32" => "llllllllllll",
        b"xxh64" => "qqqqqqqqqllq",
        _ => {
            super::parse_haval(algo)?;
            "l8l2b128"
        }
    };
    Some((spec, MAGIC_SPEC))
}

/// One field group of a spec: its byte offset, element size and count, and
/// whether it is skipped.
struct Field {
    pos: usize,
    size: usize,
    count: usize,
    skip: bool,
}

/// `parse_serialize_spec` over a whole spec.
fn fields(spec: &str) -> Vec<Field> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut s = spec.trim_end_matches('.').chars().peekable();
    while let Some(c) = s.next() {
        let size = match c.to_ascii_lowercase() {
            's' => 2,
            'l' | 'i' => 4,
            'q' => 8,
            _ => 1,
        };
        let mut count = 0;
        while let Some(d) = s.peek().and_then(|c| c.to_digit(10)) {
            count = 10 * count + d as usize;
            s.next();
        }
        let count = count.max(1);
        pos = pos.next_multiple_of(size);
        out.push(Field {
            pos,
            size,
            count,
            skip: c.is_ascii_uppercase(),
        });
        pos += count * size;
    }
    out
}

/// `php_hash_serialize_spec`: the state array and the magic number.
pub(super) fn serialize(algo: &[u8], image: &[u8]) -> Option<(PhpArray, i64)> {
    let (spec, magic) = spec(algo)?;
    let mut out = PhpArray::new();
    for f in fields(spec).iter().filter(|f| !f.skip) {
        let bytes = &image[f.pos..f.pos + f.count * f.size];
        if f.size == 1 && f.count > 1 {
            out.push(Value::str(bytes.to_vec()));
            continue;
        }
        for e in bytes.chunks(f.size) {
            // a 64-bit integer goes as its two halves
            for half in e.chunks(4) {
                let mut b = [0; 4];
                b[..half.len()].copy_from_slice(half);
                out.push(Value::Int(i32::from_le_bytes(b).into()));
            }
        }
    }
    Some((out, magic))
}

/// `php_hash_unserialize_spec` and the algorithm's own check: the context,
/// or the `hash_spec_result` code.
pub(super) fn unserialize(algo: &[u8], magic: i64, state: &Value) -> Result<Vec<u8>, i64> {
    let (spec, wanted) = spec(algo).ok_or(HASH_SPEC_FAILURE)?;
    let Value::Array(state) = state else {
        return Err(HASH_SPEC_FAILURE);
    };
    if magic != wanted {
        return Err(HASH_SPEC_FAILURE);
    }
    let mut image = new(algo, 0).ok_or(HASH_SPEC_FAILURE)?.image();
    let mut index = 0;
    let mut next = || {
        index += 1;
        state.get(&ArrayKey::Int(index - 1)).map(deref)
    };
    for f in fields(spec).iter().filter(|f| !f.skip) {
        let fail = |pos: usize| Err(BYTE_OFFSET_POS_ERROR - pos as i64);
        if f.size == 1 && f.count > 1 {
            match next() {
                Some(Value::Str(s)) if s.len() == f.count => {
                    image[f.pos..f.pos + f.count].copy_from_slice(s.as_bytes());
                }
                _ => return fail(f.pos),
            }
            continue;
        }
        for i in 0..f.count {
            let at = f.pos + i * f.size;
            for half in image[at..at + f.size].chunks_mut(4) {
                let Some(Value::Int(n)) = next() else {
                    return fail(at);
                };
                half.copy_from_slice(&n.to_le_bytes()[..half.len()]);
            }
        }
    }
    let word = |at: usize| u32::from_le_bytes(image[at..at + 4].try_into().expect("4 bytes"));
    let valid = match algo {
        b"md2" => image[80] < 16,
        b"sha3-224" => word(204) < 144,
        b"sha3-256" => word(204) < 136,
        b"sha3-384" => word(204) < 104,
        b"sha3-512" => word(204) < 72,
        b"snefru" | b"snefru256" | b"gost" | b"gost-crypto" => image[72] < 32,
        b"whirlpool" => word(96) < 64 && (word(96) * 8..word(96) * 8 + 8).contains(&word(100)),
        b"xxh32" => word(40) < 16,
        b"xxh64" => word(72) < 32,
        _ if algo.starts_with(b"tiger") => word(96) < 64,
        _ => true,
    };
    if valid {
        Ok(image)
    } else {
        Err(CONTEXT_VALIDATION_FAILURE)
    }
}
