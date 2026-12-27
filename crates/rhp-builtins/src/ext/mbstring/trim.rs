//! mb_trim(), mb_ltrim(), mb_rtrim(), mb_ucfirst(), mb_lcfirst() and
//! mb_convert_kana().

use super::*;
use rhp_mbfl_sys::kana;

const LTRIM: u8 = 1;
const RTRIM: u8 = 2;

/// The characters trimmed without `$characters`.
const DEFAULT_CHARS: [u32; 27] = [
    0x20, 0x0C, 0x0A, 0x0D, 0x09, 0x0B, 0x00, 0xA0, 0x1680, 0x2000, 0x2001, 0x2002, 0x2003, 0x2004,
    0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200A, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000, 0x85,
    0x180E,
];

/// `trim_each_wchar`.
fn trim_each(s: StrArg, trims: impl Fn(u32) -> bool, mut mode: u8, enc: Enc) -> Value {
    let (mut left, mut right, mut total) = (0, 0, 0);
    for_each_chunk(enc, &s, |w, _| {
        total += w.len();
        for &c in w {
            if trims(c) {
                if mode & LTRIM != 0 {
                    left += 1;
                }
                if mode & RTRIM != 0 {
                    right += 1;
                }
            } else {
                mode &= !LTRIM;
                right = 0;
            }
        }
    });
    if left == 0 && right == 0 {
        return Value::Str(s.0);
    }
    // An all-trimmed string counts every character twice; php's size_t
    // wraps, and the substring from its end is empty either way.
    Value::str(get_substr(&s, left, total.wrapping_sub(right + left), enc))
}

/// `php_do_mb_trim`.
fn do_trim(host: &mut dyn Host, args: &[Value], f: &str, mode: u8) -> Result<Value, Thrown> {
    let s = str_arg(host, args, 0, f)?;
    let what = opt_str_arg(host, args, 1, f)?;
    let enc = enc_arg(host, args, 2, f)?;
    let Some(what) = what else {
        return Ok(trim_each(s, |c| DEFAULT_CHARS.contains(&c), mode, enc));
    };
    if what.is_empty() {
        return Ok(Value::Str(s.0));
    }
    // mb_trim_what_chars: a first chunk of at most 4 characters is all of it.
    let mut chars: Vec<u32> = Vec::new();
    let mut set: HashSet<u32> = HashSet::new();
    let mut buf = [0u32; 128];
    let mut rest = &what[..];
    let mut state = 0;
    while !rest.is_empty() {
        let n = enc.to_wchar(&mut rest, &mut buf, &mut state);
        if n <= 4 && set.is_empty() {
            chars.extend_from_slice(&buf[..n]);
            break;
        }
        set.extend(&buf[..n]);
    }
    Ok(if set.is_empty() {
        trim_each(s, |c| chars.contains(&c), mode, enc)
    } else {
        trim_each(s, |c| set.contains(&c), mode, enc)
    })
}

/// `mb_trim(string $string, ?string $characters = null, ?string $encoding = null)`.
pub(super) fn fn_mb_trim(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    do_trim(host, args, "mb_trim", LTRIM | RTRIM)
}

pub(super) fn fn_mb_ltrim(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    do_trim(host, args, "mb_ltrim", LTRIM)
}

pub(super) fn fn_mb_rtrim(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    do_trim(host, args, "mb_rtrim", RTRIM)
}

/// `php_mb_ulcfirst`.
fn ulcfirst(host: &mut dyn Host, args: &[Value], f: &str, mode: i32) -> Result<Value, Thrown> {
    let s = str_arg(host, args, 0, f)?;
    let enc = enc_arg(host, args, 1, f)?;
    let first = get_substr(&s, 0, 1, enc);
    let mut out = convert_case(mode, &first, enc);
    if out == first {
        return Ok(Value::Str(s.0));
    }
    out.extend_from_slice(&get_substr(&s, 1, UNTIL_END, enc));
    Ok(Value::str(out))
}

/// `mb_ucfirst(string $string, ?string $encoding = null)`.
pub(super) fn fn_mb_ucfirst(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    ulcfirst(host, args, "mb_ucfirst", case_mode::TITLE)
}

pub(super) fn fn_mb_lcfirst(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    ulcfirst(host, args, "mb_lcfirst", case_mode::LOWER)
}

/// `mb_convert_kana_flags`: the letter of each mode bit.
const KANA_FLAGS: &[u8; 17] = b"ARNSKHMCarnskhmcV";

/// The mode bits of mb_convert_kana's `$mode`, or why it is refused (with
/// the flag at fault, which may be any byte).
fn kana_mode(mode: &[u8]) -> Result<u32, (String, Option<u8>)> {
    let mut opt = 0;
    for &c in mode {
        opt |= match c {
            b'A' => kana::HAN2ZEN_ALL | kana::HAN2ZEN_ALPHA | kana::HAN2ZEN_NUMERIC,
            b'a' => kana::ZEN2HAN_ALL | kana::ZEN2HAN_ALPHA | kana::ZEN2HAN_NUMERIC,
            _ => match KANA_FLAGS.iter().position(|&f| f == c) {
                Some(i) => 1 << i,
                None => return Err(("contains invalid flag: '".into(), Some(c))),
            },
        };
    }
    let has = |bit: u32| opt & bit != 0;
    let combined =
        |a: char, b: char| Err((format!("must not combine '{a}' and '{b}' flags"), None));
    // A conversion and its reverse.
    let bad = (opt & 0xFF00) >> 8 & opt;
    if bad != 0 {
        let i = bad.trailing_zeros() as usize;
        let (mut to, mut from) = (KANA_FLAGS[i], KANA_FLAGS[i + 8]);
        if matches!(to, b'R' | b'N') && has(kana::HAN2ZEN_ALL) {
            to = b'A';
        }
        if matches!(from, b'r' | b'n') && has(kana::ZEN2HAN_ALL) {
            from = b'a';
        }
        return combined(to as char, from as char);
    }
    if has(kana::HAN2ZEN_HIRAGANA) && has(kana::HAN2ZEN_KATAKANA) {
        return combined('H', 'K');
    }
    for (bit, flag) in [(kana::ZEN2HAN_HIRAGANA, 'h'), (kana::ZEN2HAN_KATAKANA, 'k')] {
        if has(bit) {
            if has(kana::ZENKAKU_HIRA2KATA) {
                return combined(flag, 'C');
            }
            if has(kana::ZENKAKU_KATA2HIRA) {
                return combined(flag, 'c');
            }
            break;
        }
    }
    Ok(opt)
}

/// `jp_kana_convert`.
fn kana_convert(input: &[u8], enc: Enc, mode: u32) -> Vec<u8> {
    let (illegal, subst) = illegal_settings();
    let mut buf = ConvertBuf::new(input.len(), subst, illegal);
    let mut w = [0u32; 64];
    let mut out = Vec::with_capacity(128);
    // A character left over from the last round is at w[0].
    let mut offset = 0;
    let mut state = 0;
    let mut rest = input;
    while !rest.is_empty() {
        let n = offset + enc.to_wchar(&mut rest, &mut w[offset..], &mut state);
        if n == 0 {
            continue;
        }
        out.clear();
        let last = rest.is_empty();
        offset = 0;
        let mut i = 0;
        while i < n {
            if i == n - 1 && !last {
                // What it becomes depends on the next character.
                w[0] = w[i];
                offset = 1;
                break;
            }
            let next = if i == n - 1 { 0 } else { w[i + 1] };
            let k = mbfl::convert_kana_codepoint(w[i], next, mode);
            out.push(k.converted);
            if k.second != 0 {
                out.push(k.second);
            }
            i += if k.consumed && i < n - 1 { 2 } else { 1 };
        }
        enc.from_wchar(&out, &mut buf, last);
    }
    buf.result(enc)
}

/// `mb_convert_kana(string $string, string $mode = "KV", ?string $encoding = null)`.
pub(super) fn fn_mb_convert_kana(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "mb_convert_kana";
    let s = str_arg(host, args, 0, f)?;
    let mode = if args.len() > 1 {
        str_arg(host, args, 1, f)?.to_vec()
    } else {
        b"KV".to_vec()
    };
    let enc_name = opt_str_arg(host, args, 2, f)?;
    let mode = kana_mode(&mode).map_err(|(why, flag)| match flag {
        Some(c) => value_error_naming(host, f, 1, (&why, &[c], "'")),
        None => value_error(f, 1, &why),
    })?;
    let enc = get_encoding(host, enc_name.as_deref(), 2, f)?;
    Ok(Value::str(kana_convert(&s, enc, mode)))
}
