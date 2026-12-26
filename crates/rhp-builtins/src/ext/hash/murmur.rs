//! MurmurHash3 as php streams it: the port of `murmur/PMurHash.c` and
//! `PMurHash128.c`. A context is the running hash, a carry (whose low four
//! bits count the bytes in it) and the length.
//!
//! The carry words also keep bits of earlier input that no digest reads.
//! They follow the C's path for machines with unaligned loads.

use super::context::{Context, Reader};

fn fmix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    h
}

fn fmix64(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
    k ^= k >> 33;
    k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    k ^= k >> 33;
    k
}

fn mix32(k: u32, c1: u32, r: u32, c2: u32) -> u32 {
    k.wrapping_mul(c1).rotate_left(r).wrapping_mul(c2)
}

fn mix64(k: u64, c1: u64, r: u32, c2: u64) -> u64 {
    k.wrapping_mul(c1).rotate_left(r).wrapping_mul(c2)
}

/// murmur3a: MurmurHash3_x86_32.
pub(super) struct Murmur3a {
    h: u32,
    carry: u32,
    len: u32,
}

impl Murmur3a {
    const C1: u32 = 0xcc9e_2d51;
    const C2: u32 = 0x1b87_3593;

    pub(super) fn new(seed: u32) -> Self {
        Murmur3a {
            h: seed,
            carry: 0,
            len: 0,
        }
    }

    /// `doblock`, which leaves the mixed word in `k`.
    fn block(&mut self, k: &mut u32) {
        *k = mix32(*k, Self::C1, 15, Self::C2);
        self.h = (self.h ^ *k)
            .rotate_left(13)
            .wrapping_mul(5)
            .wrapping_add(0xe654_6b64);
    }
}

impl Context for Murmur3a {
    fn update(&mut self, data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u32);
        let mut c = self.carry;
        let mut n = c & 3;
        let mut one = |this: &mut Self, n: &mut u32, b: u8| {
            c = c >> 8 | u32::from(b) << 24;
            *n += 1;
            if *n == 4 {
                this.block(&mut c);
                *n = 0;
            }
        };
        let (head, data) = data.split_at(data.len().min((4 - n as usize) & 3));
        for &b in head {
            one(self, &mut n, b);
        }
        let (words, rest) = data.as_chunks::<4>();
        for w in words {
            self.block(&mut u32::from_le_bytes(*w));
        }
        for &b in rest {
            one(self, &mut n, b);
        }
        self.carry = c & !0xff | n;
    }

    fn finish(&mut self) -> Vec<u8> {
        let mut h = self.h;
        let n = self.carry & 3;
        if n > 0 {
            h ^= mix32(self.carry >> ((4 - n) * 8), Self::C1, 15, Self::C2);
        }
        fmix32(h ^ self.len).to_be_bytes().to_vec()
    }

    fn image(&self) -> Vec<u8> {
        [self.h, self.carry, self.len]
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect()
    }

    fn load(&mut self, image: &[u8]) {
        let mut r = Reader(image);
        *self = Murmur3a {
            h: r.u32(),
            carry: r.u32(),
            len: r.u32(),
        };
    }
}

/// murmur3c: MurmurHash3_x86_128.
pub(super) struct Murmur3c {
    h: [u32; 4],
    carry: [u32; 4],
    len: u32,
}

impl Murmur3c {
    const C: [u32; 4] = [0x239b_961b, 0xab0e_9789, 0x38b3_4ae5, 0xa1e3_8b93];
    const ROT_K: [u32; 4] = [15, 16, 17, 18];
    const ROT_H: [u32; 4] = [19, 17, 15, 13];
    const ADD: [u32; 4] = [0x561c_cd1b, 0x0bca_a747, 0x96cd_1c35, 0x32ac_3b17];

    pub(super) fn new(seed: u32) -> Self {
        Murmur3c {
            h: [seed; 4],
            carry: [0; 4],
            len: 0,
        }
    }

    fn mix(k: u32, i: usize) -> u32 {
        mix32(k, Self::C[i], Self::ROT_K[i], Self::C[(i + 1) % 4])
    }

    fn block(&mut self, k: &mut [u32; 4]) {
        for (i, k) in k.iter_mut().enumerate() {
            *k = Self::mix(*k, i);
            self.h[i] = (self.h[i] ^ *k)
                .rotate_left(Self::ROT_H[i])
                .wrapping_add(self.h[(i + 1) % 4])
                .wrapping_mul(5)
                .wrapping_add(Self::ADD[i]);
        }
    }

    fn byte(&mut self, k: &mut [u32; 4], n: &mut usize, b: u8) {
        let w = &mut k[*n / 4];
        *w = *w >> 8 | u32::from(b) << 24;
        *n += 1;
        if *n == 16 {
            self.block(k);
            *n = 0;
        }
    }
}

impl Context for Murmur3c {
    fn update(&mut self, data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u32);
        let mut k = self.carry;
        let mut n = (k[3] & 15) as usize;
        let (head, data) = split_carry(data, n);
        for &b in head {
            self.byte(&mut k, &mut n, b);
        }
        let (blocks, rest) = data.as_chunks::<16>();
        for block in blocks {
            for (w, b) in k.iter_mut().zip(block.as_chunks::<4>().0) {
                *w = u32::from_le_bytes(*b);
            }
            self.block(&mut k);
        }
        for &b in rest {
            self.byte(&mut k, &mut n, b);
        }
        k[3] = k[3] & !0xff | n as u32;
        self.carry = k;
    }

    fn finish(&mut self) -> Vec<u8> {
        let mut h = self.h;
        let n = self.carry[3] & 15;
        for (i, h) in h.iter_mut().enumerate() {
            let start = i as u32 * 4;
            if n > start {
                // a partly filled word sits at the top
                let k = self.carry[i] >> (4u32.saturating_sub(n - start) * 8);
                *h ^= Self::mix(k, i);
            }
        }
        let spread = |h: &mut [u32; 4]| {
            h[0] = h.iter().fold(0, |a, &b| a.wrapping_add(b));
            for i in 1..4 {
                h[i] = h[i].wrapping_add(h[0]);
            }
        };
        h = h.map(|w| w ^ self.len);
        spread(&mut h);
        h = h.map(fmix32);
        spread(&mut h);
        h.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    fn image(&self) -> Vec<u8> {
        let words = self.h.iter().chain(&self.carry).chain([&self.len]);
        words.flat_map(|w| w.to_le_bytes()).collect()
    }

    fn load(&mut self, image: &[u8]) {
        let mut r = Reader(image);
        self.h = std::array::from_fn(|_| r.u32());
        self.carry = std::array::from_fn(|_| r.u32());
        self.len = r.u32();
    }
}

/// murmur3f: MurmurHash3_x64_128.
pub(super) struct Murmur3f {
    h: [u64; 2],
    carry: [u64; 2],
    len: u32,
}

impl Murmur3f {
    const C1: u64 = 0x87c3_7b91_1142_53d5;
    const C2: u64 = 0x4cf5_ad43_2745_937f;

    pub(super) fn new(seed: u64) -> Self {
        Murmur3f {
            h: [seed; 2],
            carry: [0; 2],
            len: 0,
        }
    }

    fn mix(k: u64, i: usize) -> u64 {
        match i {
            0 => mix64(k, Self::C1, 31, Self::C2),
            _ => mix64(k, Self::C2, 33, Self::C1),
        }
    }

    fn block(&mut self, k: &mut [u64; 2]) {
        for (i, (rot, add)) in [(27, 0x52dc_e729), (31, 0x3849_5ab5)]
            .into_iter()
            .enumerate()
        {
            k[i] = Self::mix(k[i], i);
            self.h[i] = (self.h[i] ^ k[i])
                .rotate_left(rot)
                .wrapping_add(self.h[1 - i])
                .wrapping_mul(5)
                .wrapping_add(add);
        }
    }

    fn byte(&mut self, k: &mut [u64; 2], n: &mut usize, b: u8) {
        let w = &mut k[*n / 8];
        *w = *w >> 8 | u64::from(b) << 56;
        *n += 1;
        if *n == 16 {
            self.block(k);
            *n = 0;
        }
    }
}

impl Context for Murmur3f {
    fn update(&mut self, data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u32);
        let mut k = self.carry;
        let mut n = (k[1] & 15) as usize;
        let (head, data) = split_carry(data, n);
        for &b in head {
            self.byte(&mut k, &mut n, b);
        }
        let (blocks, rest) = data.as_chunks::<16>();
        for block in blocks {
            for (w, b) in k.iter_mut().zip(block.as_chunks::<8>().0) {
                *w = u64::from_le_bytes(*b);
            }
            self.block(&mut k);
        }
        for &b in rest {
            self.byte(&mut k, &mut n, b);
        }
        k[1] = k[1] & !0xff | n as u64;
        self.carry = k;
    }

    fn finish(&mut self) -> Vec<u8> {
        let mut h = self.h;
        let n = (self.carry[1] & 15) as u32;
        for (i, h) in h.iter_mut().enumerate() {
            let start = i as u32 * 8;
            if n > start {
                let k = self.carry[i] >> (8u32.saturating_sub(n - start) * 8);
                *h ^= Self::mix(k, i);
            }
        }
        let spread = |h: &mut [u64; 2]| {
            h[0] = h[0].wrapping_add(h[1]);
            h[1] = h[1].wrapping_add(h[0]);
        };
        h = h.map(|w| w ^ u64::from(self.len));
        spread(&mut h);
        h = h.map(fmix64);
        spread(&mut h);
        h.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    fn image(&self) -> Vec<u8> {
        let words = self.h.iter().chain(&self.carry);
        let mut out: Vec<u8> = words.flat_map(|w| w.to_le_bytes()).collect();
        out.extend(self.len.to_le_bytes());
        out
    }

    fn load(&mut self, image: &[u8]) {
        let mut r = Reader(image);
        self.h = std::array::from_fn(|_| r.u64());
        self.carry = std::array::from_fn(|_| r.u64());
        self.len = r.u32();
    }
}

/// The bytes that fill a carry of `n`, when there are enough, and the rest.
fn split_carry(data: &[u8], n: usize) -> (&[u8], &[u8]) {
    let need = (16 - n) & 15;
    data.split_at(if need <= data.len() { need } else { 0 })
}
