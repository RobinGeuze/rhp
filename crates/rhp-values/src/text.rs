//! Message texts of any bytes in a Rust `String`.
//!
//! php's error texts quote names and values as they are, and those need not
//! be UTF-8. Messages here are built with `format!`, so [`lossless`] writes a
//! byte that is no UTF-8 as one of 128 private-use characters (U+10FF80 to
//! U+10FFFF), and [`bytes`] turns those back where the message leaves the
//! engine: in a Throwable's `message` or a diagnostic. Such a character in
//! the text itself is written byte by byte, so nothing is lost.

use std::borrow::Cow;

/// U+10FF00 plus the byte.
const BASE: u32 = 0x10_FF00;

/// Where `b` has one of the characters that stand for a byte.
fn escape_at(b: &[u8]) -> Option<usize> {
    if b.is_ascii() {
        return None;
    }
    b.windows(3)
        .position(|w| w[0] == 0xF4 && w[1] == 0x8F && w[2] >= 0xBE)
}

/// `b` for a message; see the module. Text without odd bytes is borrowed.
pub fn lossless(b: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(b) {
        Ok(s) if escape_at(b).is_none() => Cow::Borrowed(s),
        _ => Cow::Owned(escaped(b)),
    }
}

#[cold]
fn escaped(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len() + 8);
    let odd = |out: &mut String, b: &[u8]| {
        out.extend(b.iter().map(|&c| match c {
            0x80.. => char::from_u32(BASE + u32::from(c)).expect("a private-use character"),
            c => char::from(c),
        }));
    };
    for chunk in b.utf8_chunks() {
        for c in chunk.valid().chars() {
            if c as u32 >= BASE + 0x80 {
                odd(&mut out, c.encode_utf8(&mut [0; 4]).as_bytes());
            } else {
                out.push(c);
            }
        }
        odd(&mut out, chunk.invalid());
    }
    out
}

/// The bytes a message built with [`lossless`] stands for.
pub fn bytes(s: &str) -> Cow<'_, [u8]> {
    if escape_at(s.as_bytes()).is_none() {
        return Cow::Borrowed(s.as_bytes());
    }
    let mut out = Vec::with_capacity(s.len());
    for c in s.chars() {
        match (c as u32).checked_sub(BASE) {
            Some(b @ 0x80..) => out.push(b as u8),
            _ => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    Cow::Owned(out)
}

/// A message: a string stands for its [`bytes`], bytes for themselves.
pub trait Message {
    fn message(&self) -> Cow<'_, [u8]>;
}

impl Message for str {
    fn message(&self) -> Cow<'_, [u8]> {
        bytes(self)
    }
}

impl Message for String {
    fn message(&self) -> Cow<'_, [u8]> {
        bytes(self)
    }
}

impl Message for [u8] {
    fn message(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self)
    }
}

impl Message for Vec<u8> {
    fn message(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self)
    }
}

impl Message for Cow<'_, [u8]> {
    fn message(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self)
    }
}

impl<const N: usize> Message for [u8; N] {
    fn message(&self) -> Cow<'_, [u8]> {
        Cow::Borrowed(self)
    }
}

impl<T: Message + ?Sized> Message for &T {
    fn message(&self) -> Cow<'_, [u8]> {
        (**self).message()
    }
}

#[cfg(test)]
mod tests;
