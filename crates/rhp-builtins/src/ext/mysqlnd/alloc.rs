//! Port of mysqlnd_alloc.c, of which rhp needs the counting: with
//! `mysqlnd.collect_memory_statistics` the client's statistics say how often
//! the C called each allocator function and for how many bytes. rhp allocates
//! as Rust does; a [`Block`] stands for an allocation of the C, so the
//! numbers are php's, not what rhp uses. Without the setting it is empty.

use std::cell::Cell;
use std::ops::Deref;

use super::statistics::inc_global_by;
use super::tables::*;

thread_local! {
    /// `MYSQLND_G(collect_memory_statistics)`, kept by [`super::globals`].
    static COLLECT: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn set_collect_memory_statistics(on: bool) {
    COLLECT.set(on);
}

pub(super) fn collect_memory_statistics() -> bool {
    COLLECT.get()
}

/// What the C allocates per object: `sizeof` on a 64-bit system, with a
/// pointer for each plugin behind the objects that plugins can extend.
const PLUGINS: usize = super::LOADED_PLUGINS.len() * 8;
pub(super) const SIZEOF_MYSQLND: usize = 24 + PLUGINS;
pub(super) const SIZEOF_CONN_DATA: usize = 1088 + PLUGINS;
pub(super) const SIZEOF_PFC: usize = 32 + PLUGINS + 128 + PLUGINS;
pub(super) const SIZEOF_VIO: usize = 16 + PLUGINS + 248 + PLUGINS;
pub(super) const SIZEOF_PAYLOAD_DECODER_FACTORY: usize = 176 + PLUGINS;
pub(super) const SIZEOF_STMT: usize = 16 + PLUGINS;
pub(super) const SIZEOF_STMT_DATA: usize = 800;
pub(super) const SIZEOF_PARAM_BIND: usize = 24;
pub(super) const SIZEOF_RESULT_BIND: usize = 24;
pub(super) const SIZEOF_PACKET_ROW: usize = 680;
pub(super) const SIZEOF_ROW_BUFFER: usize = 16;
pub(super) const SIZEOF_READ_BUFFER: usize = 64;
pub(super) const SIZEOF_INFILE_INFO: usize = 536;
pub(super) const SIZEOF_HASHTABLE: usize = 56;
pub(super) const SIZEOF_ZVAL: usize = 16;

/// An allocation that was counted; dropping it counts `mnd_pefree`.
#[derive(Debug, Default)]
pub(super) struct Block(Option<Counted>);

#[derive(Clone, Copy, Debug)]
struct Counted {
    /// What the C keeps in front of the memory: the size asked for.
    size: usize,
    persistent: bool,
}

impl Block {
    /// Counts a call, with its bytes if it has a statistic for them.
    fn count(size: usize, persistent: bool, count: usize, amount: Option<usize>) -> Block {
        if !collect_memory_statistics() {
            return Block(None);
        }
        inc_global_by(count, 1);
        if let Some(amount) = amount {
            inc_global_by(amount, size as u64);
        }
        Block(Some(Counted { size, persistent }))
    }

    /// `mnd_emalloc`.
    pub(super) fn emalloc(size: usize) -> Block {
        Block::pemalloc(size, false)
    }

    /// `mnd_pemalloc`.
    pub(super) fn pemalloc(size: usize, persistent: bool) -> Block {
        let (count, amount) = if persistent {
            (STAT_MEM_MALLOC_COUNT, STAT_MEM_MALLOC_AMOUNT)
        } else {
            (STAT_MEM_EMALLOC_COUNT, STAT_MEM_EMALLOC_AMOUNT)
        };
        Block::count(size, persistent, count, Some(amount))
    }

    /// `mnd_ecalloc`: the C counts the size of one element, however many
    /// there are.
    pub(super) fn ecalloc(size: usize) -> Block {
        Block::pecalloc(size, false)
    }

    /// `mnd_pecalloc`.
    pub(super) fn pecalloc(size: usize, persistent: bool) -> Block {
        let (count, amount) = if persistent {
            (STAT_MEM_CALLOC_COUNT, STAT_MEM_CALLOC_AMOUNT)
        } else {
            (STAT_MEM_ECALLOC_COUNT, STAT_MEM_ECALLOC_AMOUNT)
        };
        Block::count(size, persistent, count, Some(amount))
    }

    /// `mnd_perealloc`: the old block is not counted as freed.
    pub(super) fn perealloc(&mut self, size: usize, persistent: bool) {
        let (count, amount) = if persistent {
            (STAT_MEM_REALLOC_COUNT, STAT_MEM_REALLOC_AMOUNT)
        } else {
            (STAT_MEM_EREALLOC_COUNT, STAT_MEM_EREALLOC_AMOUNT)
        };
        self.0 = None;
        *self = Block::count(size, persistent, count, Some(amount));
    }

    /// `mnd_erealloc`.
    pub(super) fn erealloc(&mut self, size: usize) {
        self.perealloc(size, false);
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        let Some(c) = self.0 else { return };
        let (count, amount) = if c.persistent {
            (STAT_MEM_FREE_COUNT, STAT_MEM_FREE_AMOUNT)
        } else {
            (STAT_MEM_EFREE_COUNT, STAT_MEM_EFREE_AMOUNT)
        };
        inc_global_by(count, 1);
        inc_global_by(amount, c.size as u64);
    }
}

/// A string the C keeps in memory of its own.
#[derive(Debug, Default)]
pub(crate) struct MndStr {
    s: Vec<u8>,
    _block: Block,
}

impl MndStr {
    /// `mnd_pestrdup`: its size counts the NUL.
    pub(super) fn pestrdup(s: impl Into<Vec<u8>>, persistent: bool) -> MndStr {
        let s = s.into();
        let count = if persistent {
            STAT_MEM_STRDUP_COUNT
        } else {
            STAT_MEM_ESTRDUP_COUNT
        };
        let _block = Block::count(s.len() + 1, persistent, count, None);
        MndStr { s, _block }
    }

    /// `mnd_pestrndup`: its size does not count the NUL.
    pub(super) fn pestrndup(s: impl Into<Vec<u8>>, persistent: bool) -> MndStr {
        let s = s.into();
        let count = if persistent {
            STAT_MEM_STRNDUP_COUNT
        } else {
            STAT_MEM_ESTRNDUP_COUNT
        };
        let _block = Block::count(s.len(), persistent, count, None);
        MndStr { s, _block }
    }

    /// `mnd_pemalloc(size)` and a `memcpy`.
    pub(super) fn pemalloc(s: impl Into<Vec<u8>>, size: usize, persistent: bool) -> MndStr {
        let s = s.into();
        let _block = Block::pemalloc(size, persistent);
        MndStr { s, _block }
    }
}

impl Deref for MndStr {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.s
    }
}

impl PartialEq for MndStr {
    fn eq(&self, other: &MndStr) -> bool {
        self.s == other.s
    }
}

/// `mysqlnd_set_string` for a string that may be absent: rhp's callers have
/// an empty one where the C has NULL.
pub(super) fn message(s: &[u8]) -> Option<MndStr> {
    (!s.is_empty()).then(|| MndStr::pestrndup(s, false))
}
