//! php-src's main/poll/poll_fd_table.c: entries by descriptor, walked in
//! the order they were added (zend_hash's).

use std::collections::BTreeMap;
use std::os::fd::RawFd;

use rustc_hash::FxHashMap;

pub struct FdTable<T> {
    /// Each descriptor's position.
    by_fd: FxHashMap<RawFd, u64>,
    entries: BTreeMap<u64, (RawFd, T)>,
    next: u64,
}

impl<T> Default for FdTable<T> {
    fn default() -> Self {
        FdTable {
            by_fd: FxHashMap::default(),
            entries: BTreeMap::new(),
            next: 0,
        }
    }
}

impl<T> FdTable<T> {
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, fd: RawFd) -> Option<&T> {
        let at = self.by_fd.get(&fd)?;
        self.entries.get(at).map(|(_, e)| e)
    }

    pub fn get_mut(&mut self, fd: RawFd) -> Option<&mut T> {
        let at = self.by_fd.get(&fd)?;
        self.entries.get_mut(at).map(|(_, e)| e)
    }

    /// Add an entry at the end, in the place of the one `fd` had.
    pub fn insert(&mut self, fd: RawFd, entry: T) -> Option<T> {
        let old = self.remove(fd);
        self.by_fd.insert(fd, self.next);
        self.entries.insert(self.next, (fd, entry));
        self.next += 1;
        old
    }

    pub fn remove(&mut self, fd: RawFd) -> Option<T> {
        let at = self.by_fd.remove(&fd)?;
        self.entries.remove(&at).map(|(_, e)| e)
    }

    pub fn iter(&self) -> impl Iterator<Item = (RawFd, &T)> {
        self.entries.values().map(|(fd, e)| (*fd, e))
    }
}
