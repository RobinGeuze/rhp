//! `$a . 'b' . $c` and `"$a-$c"` in one allocation, as php's ROPE_END joins
//! an interpolated string.
//!
//! The compiler makes a chain of `Concat`s of it, each taking the result of
//! the one before, with the constants loaded in between. The first `Concat`
//! looks ahead over the chain for as long as the operands are strings and
//! ints that are there already, which convert without a word, and joins them
//! all. The instruction after the last one it took goes on with the result.

use rhp_bytecode::{FunctionProto, Instr, Reg};
use rhp_values::{conv, PhpStr, Value};

use crate::Vm;

/// The operands taken in one go. (The chain goes on after them.)
const MOST: usize = 12;
/// The ints among them.
const INTS: usize = 3;
/// A longer result is left to grow in place: what a peak of the memory use
/// or a limit sees is then what php has.
const LONGEST: usize = 64 * 1024;

/// The operands of the chain so far.
struct Pieces {
    at: [(*const u8, usize); MOST],
    n: usize,
    len: usize,
    digits: [[u8; 20]; INTS],
    ints: usize,
}

impl Pieces {
    /// Add the string or int `v`, also behind a reference; false: it is
    /// neither, or there is no room.
    #[inline(always)]
    fn add(&mut self, v: &Value) -> bool {
        if self.n == MOST {
            return false;
        }
        let bytes = match v {
            Value::Str(s) => s.as_bytes(),
            Value::Ref(rc) => match rc.try_borrow().as_deref() {
                Ok(Value::Str(s)) => {
                    let b = s.as_bytes();
                    // SAFETY: nothing runs before the pieces are joined, so
                    // the reference keeps the string.
                    unsafe { std::slice::from_raw_parts(b.as_ptr(), b.len()) }
                }
                _ => return false,
            },
            Value::Int(n) if self.ints < INTS => {
                self.ints += 1;
                conv::int_digits(*n, &mut self.digits[self.ints - 1])
            }
            _ => return false,
        };
        if self.len + bytes.len() > LONGEST {
            return false;
        }
        self.at[self.n] = (bytes.as_ptr(), bytes.len());
        self.len += bytes.len();
        self.n += 1;
        true
    }
}

impl Vm {
    /// The chain that the `Concat` of `a` and `b` into `dst` at `ip` starts.
    /// Gives how many instructions that was; `None`: nothing was done.
    ///
    /// # Safety
    /// `ip` is an instruction of `proto`, which frame `top` runs with the
    /// registers `regs`.
    #[inline(never)]
    pub(crate) unsafe fn concat_direct(
        &mut self,
        top: usize,
        proto: &FunctionProto,
        regs: *mut Value,
        ip: *const Instr,
        [mut dst, a, b]: [Reg; 3],
    ) -> Option<usize> {
        let reg = |r: Reg| &*regs.add(r as usize);
        let first = dst;
        // (`$a = $a . 'x'` grows in place.)
        if let Instr::Assign { cv, .. } | Instr::AssignOp { cv, .. } = *ip.add(1) {
            if cv == a {
                return None;
            }
        }
        let mut p = Pieces {
            at: [(std::ptr::null(), 0); MOST],
            n: 0,
            len: 0,
            digits: [[0; 20]; INTS],
            ints: 0,
        };
        if !p.add(reg(a)) || !p.add(reg(b)) {
            return None;
        }
        let mut n = 1;
        // (A body ends with a return, so no look is past it.)
        loop {
            match *ip.add(n) {
                Instr::Concat { dst: d, a, b } if a == dst && b != dst => {
                    if !p.add(reg(b)) {
                        break;
                    }
                    dst = d;
                    n += 1;
                }
                // A constant, which only the `Concat` after it reads.
                Instr::LoadConst { dst: r, k } if r != dst => {
                    let Instr::Concat { dst: d, a, b } = *ip.add(n + 1) else {
                        break;
                    };
                    if a != dst || b != r || !p.add(&proto.consts[k as usize]) {
                        break;
                    }
                    dst = d;
                    n += 2;
                }
                _ => break,
            }
        }
        // (php has strings of one byte once: see `note_own_char`. One piece
        // more for what a temporary holds grows in place.)
        if p.len < 2 || (a == first && n == 1 && p.at[0].1 > 0) {
            return None;
        }
        // SAFETY: the registers and constants still hold the pieces.
        let s = PhpStr::join(
            p.len,
            p.at[..p.n]
                .iter()
                .map(|&(b, n)| unsafe { std::slice::from_raw_parts(b, n) }),
        );
        self.reg_set(top, dst, Value::Str(s));
        Some(n)
    }
}
