//! Run-time caches for lookups by name: php's run-time cache slots
//! (CACHE_ADDR / CACHE_PTR), which remember what a FETCH_OBJ_R,
//! INIT_METHOD_CALL or FETCH_CLASS resolved to.
//!
//! php keeps one slot per opline in the op_array. rhp's protos are shared
//! and never written (docs/design/bytecode.md §3.6), so the slots live in
//! the VM's own data instead: a small four-way table in each linked
//! class for its property, static property and method lookups, and one in the VM for class
//! names. An entry is keyed by the name's hash (a `PhpStr` caches it) and
//! holds only indices into the class's own tables, so a hit is checked
//! against the name the table stores and nothing outlives what it points
//! at. A miss falls back to the ordinary lookup, which fills the entry.
//!
//! Property entries also depend on the calling scope's class; when a class
//! id is reused (a class whose linking failed is removed), the VM empties
//! them all ([`Vm::flush_lookup_caches`]).

use std::cell::UnsafeCell;

use rhp_values::{ClassId, PhpStr};

use crate::Vm;

/// Slots per class and kind (of methods: at first); a power of two.
const SLOTS: usize = 16;
/// Slots of the VM's class-name cache; a power of two.
const CLASS_SLOTS: usize = 256;

#[derive(Clone, Copy, Default)]
struct Entry {
    /// The looked-up name's hash; 0 = empty (a `PhpStr` hash is never 0).
    hash: u64,
    /// The calling scope's class (`u32::MAX`: none), for properties.
    scope: u32,
    /// The index in the class's table (property slot, method entry, or
    /// class id).
    at: u32,
    /// The address of the name string last found here (`PhpStr::addr`;
    /// 0 for names held as bytes). A lookup with that same string (the
    /// same call site, or one sharing its name) needs no comparison.
    key: usize,
}

/// A cache hit: the index, and whether it was found with the very string
/// that last matched it (else the caller compares names, then calls
/// `refresh`).
#[derive(Clone, Copy)]
pub(crate) struct Hit {
    pub(crate) at: usize,
    pub(crate) same_key: bool,
}

/// The slot of a name. The scope has no part in it: which names share a slot
/// would change with the number of classes loaded before.
#[inline(always)]
fn slot(hash: u64, n: usize) -> usize {
    (hash.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as usize & (n - 1)
}

/// How many slots a key can be in: its own and the others of its group.
const WAYS: usize = 4;

/// A four-way table: a key's slot and its three neighbours. It has no block
/// until it is first filled, and grows, up to a size its user chooses, when a
/// key finds all its slots taken: most classes of a program that loads a
/// thousand test classes have a few of their hundreds of methods called.
#[derive(Default)]
struct Table(UnsafeCell<Box<[Entry]>>);

impl Table {
    /// The block: empty, or a power of two entries.
    #[inline(always)]
    fn entries(&self) -> &[Entry] {
        // SAFETY: a cell of this thread. `put` and `refresh` are the only
        // ones to write to it; neither calls anything that looks here, and
        // the borrow made here ends in the function of this module that
        // asked for it, before any of them runs.
        unsafe { &*self.0.get() }
    }

    /// The position of a key's entry.
    #[inline(always)]
    fn find(t: &[Entry], hash: u64, scope: u32) -> Option<usize> {
        if t.is_empty() {
            return None;
        }
        let i = slot(hash, t.len());
        (0..WAYS).map(|w| i ^ w).find(|&i| {
            let e = &t[i];
            e.hash == hash && e.scope == scope
        })
    }

    #[inline(always)]
    fn get(&self, hash: u64, scope: u32, key: usize) -> Option<Hit> {
        let t = self.entries();
        let e = &t[Self::find(t, hash, scope)?];
        Some(Hit {
            at: e.at as usize,
            same_key: e.key == key && key != 0,
        })
    }

    /// Remember `key` as the string that last matched the entry.
    #[inline]
    fn refresh(&self, hash: u64, scope: u32, key: usize) {
        // SAFETY: see `entries`; nothing else runs while this borrow lives.
        let t = unsafe { &mut *self.0.get() };
        if let Some(i) = Self::find(t, hash, scope) {
            t[i].key = key;
        }
    }

    /// Put `e` in the first free one of its slots, or over what is in its
    /// own. Several ways: keys a loop uses together (a property read from the
    /// class's scope and from outside) don't evict each other on every pass.
    fn place(t: &mut [Entry], e: Entry) {
        let i = slot(e.hash, t.len());
        let free = (0..WAYS).map(|w| i ^ w).find(|&i| t[i].hash == 0);
        t[free.unwrap_or(i)] = e;
    }

    /// Add an entry to a table of at most `n` slots.
    #[cold]
    fn put(&self, hash: u64, scope: u32, at: u32, key: usize, n: usize) {
        debug_assert!(n.is_power_of_two() && n >= SLOTS);
        // SAFETY: see `entries`; nothing else runs while this borrow lives
        // (the allocator does not come here).
        let t = unsafe { &mut *self.0.get() };
        let full = t.is_empty() || {
            let i = slot(hash, t.len());
            (0..WAYS).all(|w| t[i ^ w].hash != 0)
        };
        if full && t.len() < n {
            // Engine data php keeps in the op_array's run-time cache: not
            // counted in memory_get_usage().
            rhp_values::mem::uncounted(|| {
                let size = (4 * t.len()).clamp(SLOTS, n);
                let mut wider = vec![Entry::default(); size].into_boxed_slice();
                for e in t.iter().filter(|e| e.hash != 0) {
                    Self::place(&mut wider, *e);
                }
                *t = wider;
            });
        }
        Self::place(
            t,
            Entry {
                hash,
                scope,
                at,
                key,
            },
        );
    }
}

/// The most cache slots for the `n` methods or properties of a class: room for
/// each (php caches per call site, so a class with many never thrashes).
fn slots(n: usize) -> usize {
    (2 * n).next_power_of_two().clamp(SLOTS, 1024)
}

/// A linked class's property and method lookup cache. Cloning gives an
/// empty one.
#[derive(Default)]
pub struct ClassCache {
    props: Table,
    methods: Table,
    statics: Table,
}

impl Clone for ClassCache {
    fn clone(&self) -> Self {
        ClassCache::default()
    }
}

#[inline(always)]
fn scope_key(scope: Option<ClassId>) -> u32 {
    scope.unwrap_or(u32::MAX)
}

impl ClassCache {
    /// The property slot `name` resolved to from `scope`, if cached.
    #[inline(always)]
    pub(crate) fn prop(&self, name: &PhpStr, scope: Option<ClassId>) -> Option<Hit> {
        self.props
            .get(name.hash_value(), scope_key(scope), name.addr())
    }

    /// Cache `name` at slot `at` of a class of `n` properties. (Scopes take
    /// entries of their own, so there is room for more than one each.)
    pub(crate) fn put_prop(&self, name: &PhpStr, scope: Option<ClassId>, at: usize, n: usize) {
        self.props.put(
            name.hash_value(),
            scope_key(scope),
            at as u32,
            name.addr(),
            slots(2 * n),
        );
    }

    /// `name` matched the property entry it hit.
    #[inline]
    pub(crate) fn refresh_prop(&self, name: &PhpStr, scope: Option<ClassId>) {
        self.props
            .refresh(name.hash_value(), scope_key(scope), name.addr());
    }

    /// The method-table index `name` resolved to, if cached.
    #[inline(always)]
    pub(crate) fn method(&self, name: &PhpStr) -> Option<Hit> {
        self.methods.get(name.hash_value(), 0, name.addr())
    }

    /// Cache `name` at index `at` of a table of `n` methods.
    pub(crate) fn put_method(&self, name: &PhpStr, at: usize, n: usize) {
        self.methods
            .put(name.hash_value(), 0, at as u32, name.addr(), slots(n));
    }

    /// `name` matched the method entry it hit.
    #[inline]
    pub(crate) fn refresh_method(&self, name: &PhpStr) {
        self.methods.refresh(name.hash_value(), 0, name.addr());
    }

    /// The static-property table index `name` resolved to, if cached.
    #[inline(always)]
    pub(crate) fn static_prop(&self, name: &PhpStr) -> Option<usize> {
        self.statics.get(name.hash_value(), 0, 0).map(|h| h.at)
    }

    pub(crate) fn put_static_prop(&self, name: &PhpStr, at: usize, n: usize) {
        self.statics
            .put(name.hash_value(), 0, at as u32, 0, slots(n));
    }

    /// Forget the property entries (they name scope classes).
    pub(crate) fn flush(&mut self) {
        self.props = Table::default();
    }
}

/// The VM's class-name cache (FETCH_CLASS by name).
#[derive(Default)]
pub(crate) struct ClassNameCache(Table);

impl ClassNameCache {
    #[inline(always)]
    pub(crate) fn get(&self, name: &PhpStr) -> Option<Hit> {
        self.0.get(name.hash_value(), 0, name.addr())
    }

    pub(crate) fn put(&self, name: &PhpStr, id: ClassId) {
        self.0
            .put(name.hash_value(), 0, id, name.addr(), CLASS_SLOTS);
    }

    /// `name` matched the class it hit.
    #[inline]
    pub(crate) fn refresh(&self, name: &PhpStr) {
        self.0.refresh(name.hash_value(), 0, name.addr());
    }
}

/// The class-name cache for names the VM holds only as bytes (catch of an
/// engine error, string callables, reflection and the other functions
/// that take a class name): keyed by a hash that ignores ASCII case, so
/// no lowercase copy is made.
#[derive(Default)]
pub(crate) struct ClassBytesCache(Table);

/// A hash of `name` that is the same for every ASCII case of it (and
/// never 0): eight bytes at a time, each with bit 0x20 set.
#[inline]
pub(crate) fn fold_hash(name: &[u8]) -> u64 {
    const K: u64 = 0x517c_c1b7_2722_0a95;
    const FOLD: u64 = 0x2020_2020_2020_2020;
    let mut h = name.len() as u64 ^ 0x9E37_79B9_7F4A_7C15;
    let (chunks, rest) = name.as_chunks::<8>();
    for c in chunks {
        let w = u64::from_le_bytes(*c) | FOLD;
        h = (h.rotate_left(5) ^ w).wrapping_mul(K);
    }
    if !rest.is_empty() {
        let mut b = [0u8; 8];
        b[..rest.len()].copy_from_slice(rest);
        let w = u64::from_le_bytes(b) | (FOLD >> (8 * (8 - rest.len())));
        h = (h.rotate_left(5) ^ w).wrapping_mul(K);
    }
    h | 1
}

impl ClassBytesCache {
    #[inline(always)]
    pub(crate) fn get(&self, hash: u64) -> Option<ClassId> {
        self.0.get(hash, 0, 0).map(|h| h.at as ClassId)
    }

    pub(crate) fn put(&self, hash: u64, id: ClassId) {
        self.0.put(hash, 0, id, 0, CLASS_SLOTS);
    }
}

impl Vm {
    /// Empty the caches whose entries name a class id other than their own
    /// class: after a class was removed, its id is used again.
    pub(crate) fn flush_lookup_caches(&mut self) {
        for c in &mut self.classes {
            c.cache.flush();
        }
        // A name's entry may now hold another class's id.
        self.class_names = ClassNameCache::default();
        self.reflect_memo.flush();
        self.flush_sites();
    }
}

#[cfg(test)]
mod tests {
    use super::{fold_hash, slot, Entry, Table, SLOTS, WAYS};

    #[test]
    fn keys_stay_whatever_the_class_ids_are() {
        // One name from as many scopes as a group has slots, whose ids move.
        for first in 0..2000 {
            let t = Table::default();
            for w in 0..WAYS as u32 {
                t.put(77, first + w, w, 0, SLOTS);
            }
            for w in 0..WAYS as u32 {
                assert_eq!(t.get(77, first + w, 0).unwrap().at, w as usize);
            }
            assert_eq!(t.entries().len(), SLOTS);
        }
        // One more scope: the table grows no further than it may.
        let t = Table::default();
        for w in 0..=WAYS as u32 {
            t.put(77, w, w, 0, 4 * SLOTS);
        }
        assert_eq!(t.entries().len(), 4 * SLOTS);
        assert_eq!(t.get(77, WAYS as u32, 0).unwrap().at, WAYS);
        assert_eq!(slot(77, SLOTS), slot(77, 4 * SLOTS) % SLOTS);
        assert!(t.entries().iter().filter(|e: &&Entry| e.hash != 0).count() == WAYS);
    }

    #[test]
    fn fold_hash_ignores_ascii_case_only() {
        for n in [
            &b"A"[..],
            b"Abcdefgh",
            b"Abcdefghi",
            b"Foo\\Bar\\BazQuxQuux",
        ] {
            assert_eq!(fold_hash(n), fold_hash(&n.to_ascii_lowercase()));
            assert_eq!(fold_hash(n), fold_hash(&n.to_ascii_uppercase()));
            assert_ne!(fold_hash(n) & 1, 0);
        }
        assert_ne!(fold_hash(b"abc"), fold_hash(b"abd"));
        // the length is part of it: a short tail isn't padded into a match
        assert_ne!(fold_hash(b"abc"), fold_hash(b"abc\0"));
        assert_ne!(fold_hash(b""), fold_hash(b"\0"));
    }
}
