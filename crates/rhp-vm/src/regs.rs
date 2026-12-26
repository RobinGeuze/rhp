//! Register files, and the memory they lie in.
//!
//! A frame made by a direct call ([`crate::direct`]) has its registers in the
//! [`Arena`] of its stack: one after the other, as php's frames lie on the VM
//! stack, so that a call is a few additions. Every other frame ({main}, an
//! include, a generator, a callback, anything built before it is pushed) owns
//! an allocation, since it may outlive its place on the stack.
//!
//! The rule for the arena: **a frame's registers are given back only after
//! every value in them is gone.** Dropping a value never calls back into the
//! VM, but what follows a return may push a frame over them. So a frame in
//! the arena leaves the stack in one of three ways: the direct return empties
//! it in place, `FrameStack::truncate` drops its values first, and
//! `FrameStack::pop` moves them to an allocation. A debug build overwrites
//! registers that were given back.

use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;

use rhp_values::mem::MemState;
use rhp_values::Value;

/// A frame's registers: an allocation of its own (`cap` > 0), or registers
/// of the arena, which it does not give back itself. It holds their values
/// either way and drops them.
pub(crate) struct Regs {
    ptr: NonNull<Value>,
    len: u32,
    cap: u32,
}

impl Regs {
    /// # Safety
    /// The `len` registers at `ptr` hold values, and no one else drops them.
    #[inline(always)]
    pub(crate) unsafe fn in_arena(ptr: NonNull<Value>, len: usize) -> Regs {
        Regs {
            ptr,
            len: len as u32,
            cap: 0,
        }
    }

    /// Whether these are registers of the arena.
    #[inline(always)]
    pub(crate) fn borrowed(&self) -> bool {
        self.cap == 0 && self.len > 0
    }

    #[inline(always)]
    pub(crate) fn base(&self) -> *mut Value {
        self.ptr.as_ptr()
    }

    /// The allocation, its values included; nothing stays here.
    pub(crate) fn take_vec(&mut self) -> Vec<Value> {
        debug_assert!(!self.borrowed());
        let r = std::mem::replace(self, Regs::from(Vec::new()));
        let r = std::mem::ManuallyDrop::new(r);
        // SAFETY: made from a `Vec` with this length and capacity.
        unsafe { Vec::from_raw_parts(r.ptr.as_ptr(), r.len as usize, r.cap as usize) }
    }

    /// Move the values from the arena to an allocation.
    #[cold]
    #[inline(never)]
    pub(crate) fn detach(&mut self, mem: &MemState) {
        let n = self.len as usize;
        let mut v = mem.uncounted(|| Vec::with_capacity(n));
        // SAFETY: the values move; `self` forgets them.
        unsafe {
            std::ptr::copy_nonoverlapping(self.base(), v.as_mut_ptr(), n);
            v.set_len(n);
            self.forget();
        }
        *self = Regs::from(v);
    }

    /// The values are gone (moved or dropped by the caller).
    ///
    /// # Safety
    /// Only for registers of the arena.
    #[inline(always)]
    pub(crate) unsafe fn forget(&mut self) {
        debug_assert!(self.cap == 0);
        self.len = 0;
    }
}

impl From<Vec<Value>> for Regs {
    #[inline]
    fn from(v: Vec<Value>) -> Regs {
        let mut v = std::mem::ManuallyDrop::new(v);
        Regs {
            // SAFETY: a `Vec`'s pointer is never null.
            ptr: unsafe { NonNull::new_unchecked(v.as_mut_ptr()) },
            len: v.len() as u32,
            cap: v.capacity() as u32,
        }
    }
}

impl Deref for Regs {
    type Target = [Value];
    #[inline(always)]
    fn deref(&self) -> &[Value] {
        // SAFETY: `len` registers with values.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len as usize) }
    }
}

impl DerefMut for Regs {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut [Value] {
        // SAFETY: as above; the frame alone uses them.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len as usize) }
    }
}

impl Drop for Regs {
    fn drop(&mut self) {
        if self.cap > 0 {
            let mut v = self.take_vec();
            v.clear();
            // The buffer was not counted (`frame_stack`).
            rhp_values::mem::uncounted(|| drop(v));
        } else if self.len > 0 {
            // SAFETY: the values are this frame's.
            unsafe { std::ptr::drop_in_place(&mut **self) };
        }
    }
}

/// Registers of a chunk (256 KiB, php's VM stack page).
const CHUNK: usize = 16 * 1024;
/// Registers of a fiber's first chunk (its VM stack page).
const FIBER_CHUNK: usize = 1024;

struct Chunk {
    base: NonNull<Value>,
    cap: usize,
    /// While a later chunk is in use: where the free part begins.
    top: *mut Value,
}

/// The registers of one stack's direct frames: chunks that never move, used
/// from the first to the last. Not counted by memory_get_usage()
/// ([`crate::frame_stack`] counts php's pages).
pub(crate) struct Arena {
    /// The first free register of the chunk in use, and its end.
    top: *mut Value,
    end: *mut Value,
    /// Chunks `[0, used)` are in use; at most one more is kept.
    chunks: Vec<Chunk>,
    used: usize,
    /// The start of the chunk in use: registers given back there may leave
    /// it empty.
    base: *mut Value,
    first: usize,
    mem: &'static MemState,
}

impl Arena {
    pub(crate) fn new(mem: &'static MemState, fiber: bool) -> Arena {
        Arena {
            top: std::ptr::null_mut(),
            end: std::ptr::null_mut(),
            chunks: Vec::new(),
            used: 0,
            base: std::ptr::null_mut(),
            first: if fiber { FIBER_CHUNK } else { CHUNK },
            mem,
        }
    }

    /// `n` (> 0) registers, uninitialized.
    #[inline(always)]
    pub(crate) fn alloc(&mut self, n: usize) -> NonNull<Value> {
        debug_assert!(n > 0);
        if (self.end as usize - self.top as usize) / size_of::<Value>() < n {
            self.next_chunk(n);
        }
        // SAFETY: the chunk has room for `n` more.
        unsafe {
            let p = self.top;
            self.top = p.add(n);
            NonNull::new_unchecked(p)
        }
    }

    #[cold]
    #[inline(never)]
    fn next_chunk(&mut self, n: usize) {
        let mem = self.mem;
        if self.used > 0 {
            self.chunks[self.used - 1].top = self.top;
        }
        // The chunk kept from before, when it is large enough.
        if self.chunks.get(self.used).is_some_and(|c| c.cap < n) {
            self.free_from(self.used);
        }
        if self.chunks.len() == self.used {
            let cap = n.max(if self.used == 0 { self.first } else { CHUNK });
            mem.uncounted(|| {
                let v: Vec<Value> = Vec::with_capacity(cap);
                let mut v = std::mem::ManuallyDrop::new(v);
                self.chunks.push(Chunk {
                    // SAFETY: a `Vec`'s pointer is never null.
                    base: unsafe { NonNull::new_unchecked(v.as_mut_ptr()) },
                    cap: v.capacity(),
                    top: std::ptr::null_mut(),
                });
            });
        }
        self.used += 1;
        let c = &self.chunks[self.used - 1];
        self.base = c.base.as_ptr();
        self.top = self.base;
        // SAFETY: the end of the allocation.
        self.end = unsafe { self.base.add(c.cap) };
    }

    /// Free the chunks from index `at` on.
    fn free_from(&mut self, at: usize) {
        self.mem.uncounted(|| {
            for c in self.chunks.drain(at..) {
                // SAFETY: allocated by `next_chunk` as such a `Vec`, empty.
                drop(unsafe { Vec::from_raw_parts(c.base.as_ptr(), 0, c.cap) });
            }
        });
    }

    /// Give back the registers from `p`, those of the last frame that has
    /// any, whose values are gone.
    #[inline(always)]
    pub(crate) fn release(&mut self, p: *mut Value) {
        #[cfg(debug_assertions)]
        self.scribble(p);
        self.top = p;
        if p == self.base {
            self.previous_chunk();
        }
    }

    /// The chunk in use is empty: the one before it is in use again.
    #[cold]
    #[inline(never)]
    fn previous_chunk(&mut self) {
        if self.used < 2 {
            return;
        }
        self.used -= 1;
        // One is kept, for a loop whose calls go back and forth over the end.
        self.free_from((self.used + 1).min(self.chunks.len()));
        let c = &self.chunks[self.used - 1];
        self.base = c.base.as_ptr();
        self.top = c.top;
        // SAFETY: the end of the allocation.
        self.end = unsafe { self.base.add(c.cap) };
    }

    /// Give back the registers from `p` on, in any chunk: several frames'.
    pub(crate) fn release_to(&mut self, p: *mut Value) {
        while self.used > 1 {
            let c = &self.chunks[self.used - 1];
            // SAFETY: the end of the allocation.
            let end = unsafe { c.base.as_ptr().add(c.cap) };
            if (c.base.as_ptr()..end).contains(&p) {
                break;
            }
            self.release(self.base);
        }
        self.release(p);
    }

    /// Debug builds: make a use of registers given back show.
    #[cfg(debug_assertions)]
    fn scribble(&self, p: *mut Value) {
        assert!(self.base <= p && p <= self.top, "registers out of order");
        // SAFETY: free registers of the chunk in use.
        unsafe {
            let n = self.top.offset_from(p) as usize;
            std::ptr::write_bytes(p.cast::<u8>(), 0xA5, n * size_of::<Value>());
        }
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        self.free_from(0);
        let v = std::mem::take(&mut self.chunks);
        self.mem.uncounted(|| drop(v));
    }
}

#[cfg(test)]
mod tests;
