//! The streaming states of XXH32 and XXH64 (`xxhash/xxhash.h`), whose fields
//! php serializes; the xxhash-rust crate keeps its own private.

use super::context::{Context, Reader};

const P32: [u32; 5] = [
    0x9E37_79B1,
    0x85EB_CA77,
    0xC2B2_AE3D,
    0x27D4_EB2F,
    0x1656_67B1,
];

const P64: [u64; 5] = [
    0x9E37_79B1_85EB_CA87,
    0xC2B2_AE3D_27D4_EB4F,
    0x1656_67B1_9E37_79F9,
    0x85EB_CA77_C2B2_AE63,
    0x27D4_EB2F_1656_67C5,
];

/// `XXH32_state_s`.
pub(super) struct Xxh32 {
    total_len: u32,
    large_len: u32,
    v: [u32; 4],
    mem: [u8; 16],
    memsize: u32,
    reserved: u32,
}

impl Xxh32 {
    pub(super) fn new(seed: u32) -> Self {
        Xxh32 {
            total_len: 0,
            large_len: 0,
            v: [
                seed.wrapping_add(P32[0]).wrapping_add(P32[1]),
                seed.wrapping_add(P32[1]),
                seed,
                seed.wrapping_sub(P32[0]),
            ],
            mem: [0; 16],
            memsize: 0,
            reserved: 0,
        }
    }

    fn stripe(&mut self, stripe: &[u8; 16]) {
        for (v, w) in self.v.iter_mut().zip(stripe.as_chunks::<4>().0) {
            *v = v
                .wrapping_add(u32::from_le_bytes(*w).wrapping_mul(P32[1]))
                .rotate_left(13)
                .wrapping_mul(P32[0]);
        }
    }
}

impl Context for Xxh32 {
    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u32);
        self.large_len |= u32::from(data.len() >= 16 || self.total_len >= 16);
        let have = self.memsize as usize;
        if have + data.len() < 16 {
            self.mem[have..have + data.len()].copy_from_slice(data);
            self.memsize += data.len() as u32;
            return;
        }
        if have > 0 {
            let (head, rest) = data.split_at(16 - have);
            self.mem[have..].copy_from_slice(head);
            let mem = self.mem;
            self.stripe(&mem);
            self.memsize = 0;
            data = rest;
        }
        let (stripes, rest) = data.as_chunks::<16>();
        for s in stripes {
            self.stripe(s);
        }
        self.mem[..rest.len()].copy_from_slice(rest);
        self.memsize = rest.len() as u32;
    }

    fn finish(&mut self) -> Vec<u8> {
        let mut h = if self.large_len != 0 {
            let rot = [1, 7, 12, 18];
            let lanes = self.v.iter().zip(rot).map(|(v, r)| v.rotate_left(r));
            lanes.fold(0, u32::wrapping_add)
        } else {
            self.v[2].wrapping_add(P32[4])
        };
        h = h.wrapping_add(self.total_len);
        let (words, bytes) = self.mem[..self.memsize as usize].as_chunks::<4>();
        for w in words {
            h = h
                .wrapping_add(u32::from_le_bytes(*w).wrapping_mul(P32[2]))
                .rotate_left(17)
                .wrapping_mul(P32[3]);
        }
        for &b in bytes {
            h = h
                .wrapping_add(u32::from(b).wrapping_mul(P32[4]))
                .rotate_left(11)
                .wrapping_mul(P32[0]);
        }
        h = (h ^ h >> 15).wrapping_mul(P32[1]);
        h = (h ^ h >> 13).wrapping_mul(P32[2]);
        (h ^ h >> 16).to_be_bytes().to_vec()
    }

    fn image(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(48);
        for w in [self.total_len, self.large_len].iter().chain(&self.v) {
            out.extend(w.to_le_bytes());
        }
        out.extend(self.mem);
        out.extend(self.memsize.to_le_bytes());
        out.extend(self.reserved.to_le_bytes());
        out
    }

    fn load(&mut self, image: &[u8]) {
        let mut r = Reader(image);
        *self = Xxh32 {
            total_len: r.u32(),
            large_len: r.u32(),
            v: std::array::from_fn(|_| r.u32()),
            mem: *r.array(),
            memsize: r.u32(),
            reserved: r.u32(),
        };
    }
}

/// `XXH64_state_s`.
pub(super) struct Xxh64 {
    total_len: u64,
    v: [u64; 4],
    mem: [u8; 32],
    memsize: u32,
    reserved32: u32,
    reserved64: u64,
}

fn round64(acc: u64, input: u64) -> u64 {
    acc.wrapping_add(input.wrapping_mul(P64[1]))
        .rotate_left(31)
        .wrapping_mul(P64[0])
}

impl Xxh64 {
    pub(super) fn new(seed: u64) -> Self {
        Xxh64 {
            total_len: 0,
            v: [
                seed.wrapping_add(P64[0]).wrapping_add(P64[1]),
                seed.wrapping_add(P64[1]),
                seed,
                seed.wrapping_sub(P64[0]),
            ],
            mem: [0; 32],
            memsize: 0,
            reserved32: 0,
            reserved64: 0,
        }
    }

    fn stripe(&mut self, stripe: &[u8; 32]) {
        for (v, w) in self.v.iter_mut().zip(stripe.as_chunks::<8>().0) {
            *v = round64(*v, u64::from_le_bytes(*w));
        }
    }
}

impl Context for Xxh64 {
    fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);
        let have = self.memsize as usize;
        if have + data.len() < 32 {
            self.mem[have..have + data.len()].copy_from_slice(data);
            self.memsize += data.len() as u32;
            return;
        }
        if have > 0 {
            let (head, rest) = data.split_at(32 - have);
            self.mem[have..].copy_from_slice(head);
            let mem = self.mem;
            self.stripe(&mem);
            self.memsize = 0;
            data = rest;
        }
        let (stripes, rest) = data.as_chunks::<32>();
        for s in stripes {
            self.stripe(s);
        }
        self.mem[..rest.len()].copy_from_slice(rest);
        self.memsize = rest.len() as u32;
    }

    fn finish(&mut self) -> Vec<u8> {
        let mut h = if self.total_len >= 32 {
            let rot = [1, 7, 12, 18];
            let lanes = self.v.iter().zip(rot).map(|(v, r)| v.rotate_left(r));
            let h = lanes.fold(0, u64::wrapping_add);
            self.v.iter().fold(h, |h, &v| {
                (h ^ round64(0, v))
                    .wrapping_mul(P64[0])
                    .wrapping_add(P64[3])
            })
        } else {
            self.v[2].wrapping_add(P64[4])
        };
        h = h.wrapping_add(self.total_len);
        // XXH64_finalize takes the low bits of the length
        let tail = &self.mem[..(self.total_len & 31) as usize];
        let (longs, rest) = tail.as_chunks::<8>();
        for w in longs {
            h = (h ^ round64(0, u64::from_le_bytes(*w)))
                .rotate_left(27)
                .wrapping_mul(P64[0])
                .wrapping_add(P64[3]);
        }
        let (words, bytes) = rest.as_chunks::<4>();
        for w in words {
            h = (h ^ u64::from(u32::from_le_bytes(*w)).wrapping_mul(P64[0]))
                .rotate_left(23)
                .wrapping_mul(P64[1])
                .wrapping_add(P64[2]);
        }
        for &b in bytes {
            h = (h ^ u64::from(b).wrapping_mul(P64[4]))
                .rotate_left(11)
                .wrapping_mul(P64[0]);
        }
        h = (h ^ h >> 33).wrapping_mul(P64[1]);
        h = (h ^ h >> 29).wrapping_mul(P64[2]);
        (h ^ h >> 32).to_be_bytes().to_vec()
    }

    fn image(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(88);
        for w in [self.total_len].iter().chain(&self.v) {
            out.extend(w.to_le_bytes());
        }
        out.extend(self.mem);
        out.extend(self.memsize.to_le_bytes());
        out.extend(self.reserved32.to_le_bytes());
        out.extend(self.reserved64.to_le_bytes());
        out
    }

    fn load(&mut self, image: &[u8]) {
        let mut r = Reader(image);
        *self = Xxh64 {
            total_len: r.u64(),
            v: std::array::from_fn(|_| r.u64()),
            mem: *r.array(),
            memsize: r.u32(),
            reserved32: r.u32(),
            reserved64: r.u64(),
        };
    }
}
