//! Port of mysqlnd_charset.c: the character sets (their table is generated,
//! tables.rs) and the two escaping functions behind
//! `mysqli_real_escape_string()` and `PDO::quote()`.

use super::tables::CHARSETS;

pub(crate) const MYSQLND_UTF8_MB3_DEFAULT_ID: u32 = 33;
pub(crate) const MYSQLND_UTF8_MB4_DEFAULT_ID: u32 = 45;

/// `enum mysqlnd_encoding_charlen`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Charlen {
    Null,
    Big5,
    Ujis,
    Sjis,
    Euckr,
    Gb2312,
    Gbk,
    Utf8mb3,
    Ucs2,
    Eucjpms,
    Utf8,
    Utf16,
    Utf32,
    Cp932,
    Gb18030,
}

/// `enum mysqlnd_encoding_valid`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Valid {
    Null,
    MbBig5,
    MbUjis,
    MbSjis,
    MbEuckr,
    MbGb2312,
    MbGbk,
    MbUtf8mb3Valid,
    MbUcs2,
    MbEucjpms,
    MbUtf8Valid,
    MbUtf16,
    MbUtf32,
    MbCp932,
    MyIsmbcharGb18030,
}

/// `MYSQLND_CHARSET`.
#[derive(Debug)]
pub(crate) struct Charset {
    pub(crate) nr: u32,
    pub(crate) name: &'static str,
    pub(crate) collation: &'static str,
    pub(crate) char_minlen: u32,
    pub(crate) char_maxlen: u32,
    pub(crate) mb_charlen: Charlen,
    pub(crate) mb_valid: Valid,
    /// Bytes below this one never start a multibyte character.
    pub(crate) lowest_mb_byte: u32,
}

/// `start[i]`: a C string, so its end reads as NUL (check_mb_ujis and the
/// fixed-width sets look past the last character).
fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

fn within(c: u8, lo: u8, hi: u8) -> bool {
    (lo..=hi).contains(&c)
}

fn tail(c: u8) -> bool {
    (c ^ 0x80) < 0x40
}

fn check_mb_utf8mb3_sequence(s: &[u8]) -> usize {
    let Some(&c) = s.first() else { return 0 };
    match c {
        0..=0x7f => 1,
        0x80..=0xc1 => 0,
        0xc2..=0xdf if s.len() >= 2 && tail(s[1]) => 2,
        0xe0..=0xef
            if s.len() >= 3 && tail(s[1]) && tail(s[2]) && (c >= 0xe1 || s[1] >= 0xa0) =>
        {
            3
        }
        _ => 0,
    }
}

fn check_mb_utf8_sequence(s: &[u8]) -> usize {
    match s.first() {
        // [F0][90..BF], [F1..F3][80..BF], [F4][80..8F], then two tails
        Some(&c @ 0xf0..=0xf4)
            if s.len() >= 4
                && tail(s[1])
                && tail(s[2])
                && tail(s[3])
                && (c >= 0xf1 || s[1] >= 0x90)
                && (c <= 0xf3 || s[1] <= 0x8f) =>
        {
            4
        }
        _ => check_mb_utf8mb3_sequence(s),
    }
}

fn valid_eucjpms(c: u8) -> bool {
    within(c, 0xa1, 0xfe)
}

fn valid_kata(c: u8) -> bool {
    within(c, 0xa1, 0xdf)
}

fn valid_sjis_head(c: u8) -> bool {
    within(c, 0x81, 0x9f) || within(c, 0xe0, 0xfc)
}

fn valid_sjis_tail(c: u8) -> bool {
    within(c, 0x40, 0x7e) || within(c, 0x80, 0xfc)
}

fn utf16_high_head(c: u8) -> bool {
    c & 0xfc == 0xd8
}

fn utf16_low_head(c: u8) -> bool {
    c & 0xfc == 0xdc
}

/// `mysqlnd_mbvalid_dispatch`: the length of the multibyte character `s`
/// starts with, 0 for none.
fn mbvalid(encoding: Valid, s: &[u8]) -> usize {
    let two = |ok: bool| if ok { 2 } else { 0 };
    let (c, d) = (at(s, 0), at(s, 1));
    match encoding {
        Valid::Null => 0,
        Valid::MbBig5 => two(
            within(c, 0xa1, 0xf9)
                && s.len() > 1
                && (within(d, 0x40, 0x7e) || within(d, 0xa1, 0xfe)),
        ),
        Valid::MbUjis => {
            if c < 0x80 {
                0
            } else if (valid_eucjpms(c) && valid_eucjpms(d)) || (c == 0x8e && valid_kata(d)) {
                2
            } else if c == 0x8f && s.len() > 2 && valid_eucjpms(d) && valid_eucjpms(s[2]) {
                3
            } else {
                0
            }
        }
        Valid::MbSjis | Valid::MbCp932 => {
            two(valid_sjis_head(c) && s.len() > 1 && valid_sjis_tail(d))
        }
        Valid::MbEuckr => two(s.len() > 1 && c >= 0x80 && within(d, 0xa1, 0xfe)),
        Valid::MbGb2312 => {
            two(within(c, 0xa1, 0xf7) && s.len() > 1 && within(d, 0xa1, 0xfe))
        }
        Valid::MbGbk => two(
            within(c, 0x81, 0xfe)
                && s.len() > 1
                && (within(d, 0x40, 0x7e) || within(d, 0x80, 0xfe)),
        ),
        Valid::MbUtf8mb3Valid => match check_mb_utf8mb3_sequence(s) {
            1 => 0,
            n => n,
        },
        Valid::MbUcs2 => 2,
        Valid::MbEucjpms => {
            if c < 0x80 || s.len() < 2 {
                0
            } else if (valid_eucjpms(c) && valid_eucjpms(d)) || (c == 0x8e && valid_kata(d)) {
                2
            } else if c == 0x8f && s.len() > 2 && valid_eucjpms(d) && valid_eucjpms(s[2]) {
                3
            } else {
                0
            }
        }
        Valid::MbUtf8Valid => match check_mb_utf8_sequence(s) {
            1 => 0,
            n => n,
        },
        Valid::MbUtf16 => {
            if s.len() < 2 || utf16_low_head(c) {
                0
            } else if utf16_high_head(c) {
                if s.len() >= 4 && utf16_low_head(s[2]) {
                    4
                } else {
                    0
                }
            } else {
                2
            }
        }
        Valid::MbUtf32 => 4,
        Valid::MyIsmbcharGb18030 => {
            if s.len() <= 1 || !within(c, 0x81, 0xfe) {
                0
            } else if within(d, 0x40, 0x7e) || within(d, 0x80, 0xfe) {
                2
            } else if s.len() > 3
                && within(d, 0x30, 0x39)
                && within(s[2], 0x81, 0xfe)
                && within(s[3], 0x30, 0x39)
            {
                4
            } else {
                0
            }
        }
    }
}

/// `mysqlnd_mbcharlen_dispatch(encoding, *escapestr)`: whether the byte
/// starts a multibyte character. The C passes a `char`, so a byte above 0x7f
/// arrives sign-extended, and the two utf8 functions, which compare the whole
/// integer, answer 0 for each.
fn mbcharlen(encoding: Charlen, c: u8) -> usize {
    let two = |head: bool| if head { 2 } else { 1 };
    match encoding {
        Charlen::Null | Charlen::Utf8 | Charlen::Utf8mb3 => usize::from(c < 0x80),
        Charlen::Big5 => two(within(c, 0xa1, 0xf9)),
        Charlen::Ujis | Charlen::Eucjpms => {
            if valid_eucjpms(c) || c == 0x8e {
                2
            } else if c == 0x8f {
                3
            } else {
                1
            }
        }
        Charlen::Sjis | Charlen::Cp932 => two(valid_sjis_head(c)),
        Charlen::Euckr => two(within(c, 0xa1, 0xfe)),
        Charlen::Gb2312 => two(within(c, 0xa1, 0xf7)),
        Charlen::Gbk | Charlen::Gb18030 => two(within(c, 0x81, 0xfe)),
        Charlen::Ucs2 => 2,
        Charlen::Utf16 => {
            if utf16_high_head(c) {
                4
            } else {
                2
            }
        }
        Charlen::Utf32 => 4,
    }
}

/// `mysqlnd_find_charset_nr`.
pub(crate) fn find_charset_nr(nr: u32) -> Option<&'static Charset> {
    CHARSETS.iter().find(|c| c.nr == nr)
}

/// `mysqlnd_find_charset_name`: the first of that name (any case).
pub(crate) fn find_charset_name(name: &[u8]) -> Option<&'static Charset> {
    CHARSETS
        .iter()
        .find(|c| c.name.as_bytes().eq_ignore_ascii_case(name))
}

/// Copies the multibyte character at `s[i..]` as it is; its length.
fn copy_mb(cset: &Charset, s: &[u8], i: usize, out: &mut Vec<u8>) -> usize {
    if u32::from(s[i]) < cset.lowest_mb_byte {
        return 0;
    }
    let len = mbvalid(cset.mb_valid, &s[i..]);
    out.extend((i..i + len).map(|j| at(s, j)));
    len
}

/// `mysqlnd_cset_escape_quotes`: `'` doubled (NO_BACKSLASH_ESCAPES).
pub(crate) fn cset_escape_quotes(cset: &Charset, s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 16);
    let mut i = 0;
    while i < s.len() {
        let len = copy_mb(cset, s, i, &mut out);
        if len > 0 {
            i += len;
            continue;
        }
        if s[i] == b'\'' {
            out.push(b'\'');
        }
        out.push(s[i]);
        i += 1;
    }
    out
}

/// `mysqlnd_cset_escape_slashes`.
pub(crate) fn cset_escape_slashes(cset: &Charset, s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + 16);
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let len = copy_mb(cset, s, i, &mut out);
        if len > 0 {
            i += len;
            continue;
        }
        let esc = if u32::from(c) >= cset.lowest_mb_byte && mbcharlen(cset.mb_charlen, c) > 1 {
            // the first byte of a truncated character: escaped, so that it
            // does not swallow the quote that follows
            Some(c)
        } else {
            match c {
                0 => Some(b'0'),
                b'\n' => Some(b'n'),
                b'\r' => Some(b'r'),
                b'\\' | b'\'' | b'"' => Some(c),
                0x1a => Some(b'Z'),
                _ => None,
            }
        };
        match esc {
            Some(e) => out.extend([b'\\', e]),
            None => out.push(c),
        }
        i += 1;
    }
    out
}
