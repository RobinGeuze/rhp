//! MIME headers and mail (mbstring.c): mb_encode_mimeheader(),
//! mb_decode_mimeheader() and mb_send_mail().

use super::settings::{language, strict_detection};
use super::*;
use rhp_mbfl_sys::no;

/// `transfer_encoded_size`.
fn transfer_encoded_size(tmp: &ConvertBuf, base64: bool) -> usize {
    if base64 {
        tmp.len().div_ceil(3) * 4
    } else {
        tmp.written()
            .iter()
            .map(|&c| if needs_qencode(c) { 3 } else { 1 })
            .sum()
    }
}

fn needs_qencode(c: u8) -> bool {
    c > 0x7F || c == b'=' || mbfl::mime_char_needs_qencode(c)
}

/// `transfer_encode_mime_bytes`: moves what `tmp` holds to `out`, encoded.
fn transfer_encode_mime_bytes(tmp: &mut ConvertBuf, out: &mut ConvertBuf, base64: bool) {
    if base64 {
        out.append(&crate::ext::standard::base64::base64_encode(tmp.written()));
    } else {
        let mut enc = Vec::with_capacity(tmp.len() * 3);
        for &c in tmp.written() {
            if needs_qencode(c) {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                enc.extend_from_slice(&[b'=', HEX[(c >> 4) as usize], HEX[(c & 0xF) as usize]]);
            } else {
                enc.push(c);
            }
        }
        out.append(&enc);
    }
    tmp.reset(0);
}

/// `MBSTRING_HEADER_ENC_WCHAR_BUFSIZE`: big enough that a full buffer has
/// the characters of a whole line of output.
const BUFSIZE: usize = 90;

/// `mb_mime_header_encode`. None when memory ran out.
fn mime_header_encode(
    input: &[u8],
    incode: Enc,
    outcode: Enc,
    base64: bool,
    linefeed: &[u8],
    indent: i64,
) -> Option<Vec<u8>> {
    if input.is_empty() {
        return Some(Vec::new());
    }
    let mut indent = if (0..74).contains(&indent) {
        indent as usize
    } else {
        0
    };
    // At most 8 bytes, and none from a NUL on.
    let linefeed = c_str(&linefeed[..linefeed.len().min(8)]);
    let feed = [linefeed, b" "].concat();
    let mime_name = outcode.mime_name().unwrap_or_default();

    let mut state = 0;
    let mut w = [0u32; BUFSIZE];
    // ASCII without spaces (but leading ones) passes through unchanged.
    let mut leading = true;
    let mut rest = input;
    let mut passthrough = true;
    'check: while !rest.is_empty() {
        let n = incode.to_wchar(&mut rest, &mut w, &mut state);
        for &c in &w[..n] {
            if leading && c == b' ' as u32 {
                continue;
            }
            leading = false;
            if !(0x21..=0x7E).contains(&c) || is_special(c) {
                passthrough = false;
                break 'check;
            }
        }
    }
    if passthrough {
        return Some(input.to_vec());
    }

    let mut rest = input;
    let mut buf = ConvertBuf::new(rest.len(), b'?' as u32, illegal_mode::CHAR);
    let mut offset = 0;
    let mut line_start = 0;
    let ascii = |w: &[u32]| w.iter().map(|&c| c as u8).collect::<Vec<u8>>();
    // Plain ASCII words as long as that is possible; `p..e` is what is left
    // to encode from the first word that isn't.
    let (mut p, mut e) = 'ascii: loop {
        if rest.is_empty() {
            return Some(buf.result(encodings::utf8()));
        }
        let n = incode.to_wchar(&mut rest, &mut w[offset..], &mut state);
        let mut p = 0;
        let e = offset + n;
        let mut word = 0;
        while p < e && w[p] == b' ' as u32 && p <= 74 {
            p += 1;
        }
        let mut encode = false;
        while p < e {
            let c = w[p];
            p += 1;
            if !(0x20..=0x7E).contains(&c) || is_special(c) || (c == b' ' as u32 && p - word > 74) {
                encode = true;
                break;
            } else if c == b' ' as u32 {
                if buf.len() - line_start + (p - word) + indent > 75 {
                    if !buf.append(&feed) {
                        return None;
                    }
                    indent = 0;
                    line_start = buf.len();
                } else if !buf.is_empty() && !buf.append(b" ") {
                    return None;
                }
                if !buf.append(&ascii(&w[word..p - 1])) {
                    return None;
                }
                word = p;
                while p < e && w[p] == b' ' as u32 {
                    p += 1;
                }
            }
        }
        // An unfinished word that leaves no room to decode more is encoded.
        if encode || (!rest.is_empty() && word < mbfl::MIN_WCHAR_BUFSIZE) {
            if buf.len() - line_start + indent + mime_name.len() > 55 {
                if !buf.append(&feed) {
                    return None;
                }
                indent = 0;
                line_start = buf.len();
            } else if !buf.is_empty() && !buf.append(b" ") {
                return None;
            }
            break 'ascii (word, e);
        }
        if !rest.is_empty() {
            offset = e - word;
            w.copy_within(word..e, 0);
        } else {
            if word < e && !buf.is_empty() {
                let sep: &[u8] = if buf.len() - line_start + (p - word) + indent > 74 {
                    &feed
                } else {
                    b" "
                };
                if !buf.append(sep) {
                    return None;
                }
            }
            if !buf.append(&ascii(&w[word..e])) {
                return None;
            }
        }
    };

    // Line by line: characters to bytes of `outcode` in `tmp`, as many as
    // fit once transfer-encoded.
    let mut tmp = ConvertBuf::new(rest.len(), b'?' as u32, illegal_mode::CHAR);
    let mut refill = BUFSIZE - (e - p) >= mbfl::MIN_WCHAR_BUFSIZE;
    loop {
        if refill {
            let offset = e - p;
            w.copy_within(p..e, 0);
            let n = incode.to_wchar(&mut rest, &mut w[offset..], &mut state);
            p = 0;
            e = offset + n;
        }
        let kind: &[u8] = if base64 { b"?B?" } else { b"?Q?" };
        if !buf.append(&[b"=?", mime_name, kind].concat()) {
            return None;
        }
        let mut n = 12;
        let space = 73usize
            .wrapping_sub(indent)
            .wrapping_sub(buf.len() - line_start);
        loop {
            // Where to go back to when `n` characters are too many.
            let (pos, st) = (tmp.len(), tmp.state());
            n = n.min(e - p);
            outcode.from_wchar(&w[p..p + n], &mut tmp, false);
            // And where the encoding's ending bytes start.
            let (pos2, st2) = (tmp.len(), tmp.state());
            outcode.from_wchar(&[], &mut tmp, true);
            if transfer_encoded_size(&tmp, base64) <= space || (n == 1 && pos == 0) {
                p += n;
                if p == e {
                    transfer_encode_mime_bytes(&mut tmp, &mut buf, base64);
                    if !buf.append(b"?=") {
                        return None;
                    }
                    return Some(buf.result(encodings::utf8()));
                }
                tmp.reset(pos2);
                tmp.set_state(st2);
                continue;
            }
            tmp.reset(pos);
            tmp.set_state(st);
            if n > 1 {
                n /= 2;
                continue;
            }
            // That many characters fit on this line.
            outcode.from_wchar(&[], &mut tmp, true);
            transfer_encode_mime_bytes(&mut tmp, &mut buf, base64);
            tmp.set_state(0);
            if !buf.append(b"?=") {
                return None;
            }
            indent = 0;
            if rest.is_empty() && p >= e {
                return Some(buf.result(encodings::utf8()));
            }
            if !buf.append(&feed) {
                return None;
            }
            line_start = buf.len();
            refill = !rest.is_empty() && BUFSIZE - (e - p) >= mbfl::MIN_WCHAR_BUFSIZE;
            break;
        }
    }
}

/// The printable characters with a meaning in an encoded word.
fn is_special(c: u32) -> bool {
    c == b'=' as u32 || c == b'?' as u32 || c == b'_' as u32
}

/// An argument declared `?string` that php parses as a string
/// (`Z_PARAM_STR`): null is an empty string, deprecated, or a TypeError
/// under strict_types. None when it was not passed.
fn str_not_null(
    host: &mut dyn Host,
    args: &[Value],
    i: usize,
    f: &str,
) -> Result<Option<Vec<u8>>, Thrown> {
    match args.get(i).map(deref) {
        None => return Ok(None),
        Some(Value::Null) => {}
        // zpp's type is string, whatever the stub says.
        Some(_) => return zpp::str_arg(host, args, i, f, pname(f, i)).map(Some),
    }
    let (n, name) = (i + 1, pname(f, i));
    if host.caller_strict_types() {
        return Err(Thrown::type_error(format!(
            "{f}(): Argument #{n} (${name}) must be of type string, null given"
        )));
    }
    let msg = format!("Passing null to parameter #{n} (${name}) of type ?string is deprecated");
    deprecated(host, f, &msg)?;
    Ok(Some(Vec::new()))
}

/// `mb_encode_mimeheader(string $string, ?string $charset = null, ?string $transfer_encoding = null, string $newline = "\r\n", int $indent = 0)`.
pub(super) fn fn_mb_encode_mimeheader(
    host: &mut dyn Host,
    args: &[Value],
) -> Result<Value, Thrown> {
    let f = "mb_encode_mimeheader";
    let s = str_arg(host, args, 0, f)?;
    let charset_name = str_not_null(host, args, 1, f)?;
    let transenc = str_not_null(host, args, 2, f)?;
    let newline = if args.len() > 3 {
        str_arg(host, args, 3, f)?.to_vec()
    } else {
        b"\r\n".to_vec()
    };
    let indent = long_arg(host, args, 4, f)?;
    let is_q = |t: &[u8]| matches!(t.first(), Some(b'Q' | b'q'));
    let mut base64 = true;
    let charset = match charset_name {
        Some(name) => {
            let enc = get_encoding(host, Some(&name), 1, f)?;
            if enc.mime_name().is_none_or(<[u8]>::is_empty) || enc == encodings::qprint() {
                let text = (
                    "\"",
                    &name[..],
                    "\" cannot be used for MIME header encoding",
                );
                return Err(value_error_naming(host, f, 1, text));
            }
            enc
        }
        None => {
            base64 = !is_q(language().mail_header_encoding().name());
            language().mail_charset()
        }
    };
    if transenc.is_some_and(|t| is_q(&t)) {
        base64 = false;
    }
    Ok(
        match mime_header_encode(&s, internal(), charset, base64, &newline, indent) {
            Some(r) => Value::str(r),
            None => Value::Null,
        },
    )
}

/// `mime_header_decode_encoded_word`: decodes the encoded word (RFC 2047)
/// at the start of `s` onto `out` and gives where it ends (possibly past
/// the end of `s`); None when it isn't one.
fn decode_encoded_word(
    s: &[u8],
    outcode: Enc,
    out: &mut ConvertBuf,
    state: &mut u32,
) -> Option<usize> {
    if s.len() < 6 {
        return None;
    }
    let charset_end = 2 + s[2..].iter().position(|&c| c == b'?')?;
    let encoding = charset_end + 1;
    let mut p = encoding + 2;
    if s.get(encoding + 1) != Some(&b'?') {
        return None;
    }
    let incode = Encoding::by_name(&s[2..charset_end])?;
    let e = match s[p..].windows(2).position(|t| t == b"?=") {
        Some(at) => p + at,
        // Not terminated, but a last '?' is taken for the end.
        None if p < s.len() && s.ends_with(b"?") => s.len() - 1,
        None => s.len(),
    };
    let mut bytes = Vec::with_capacity(e - p);
    match s[encoding] {
        b'Q' | b'q' => {
            let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
            while p < e {
                let c = s[p];
                p += 1;
                if c == b'_' {
                    bytes.push(b' ');
                    continue;
                } else if c == b'=' && e - p >= 2 {
                    let (c2, c3) = (s[p], s[p + 1]);
                    p += 2;
                    if let (Some(h), Some(l)) = (hex(c2), hex(c3)) {
                        bytes.push(h << 4 | l);
                        continue;
                    } else if c2 == b'\r' {
                        if c3 != b'\n' {
                            p -= 1;
                        }
                        continue;
                    } else if c2 == b'\n' {
                        p -= 1;
                        continue;
                    }
                }
                bytes.push(c);
            }
        }
        b'B' | b'b' => {
            let (mut bits, mut cache) = (0, 0u32);
            for &c in &s[p..e] {
                let decoded = match c {
                    b'\r' | b'\n' | b' ' | b'\t' | b'=' => continue,
                    b'A'..=b'Z' => c - b'A',
                    b'a'..=b'z' => c - b'a' + 26,
                    b'0'..=b'9' => c - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => {
                        bytes.push(b'?');
                        continue;
                    }
                };
                bits += 6;
                cache = cache << 6 | decoded as u32;
                if bits == 24 {
                    bytes.extend_from_slice(&cache.to_be_bytes()[1..]);
                    bits = 0;
                    cache = 0;
                }
            }
            if bits == 18 {
                bytes.extend_from_slice(&[(cache >> 10) as u8, (cache >> 2) as u8]);
            } else if bits == 12 {
                bytes.push((cache >> 4) as u8);
            }
        }
        _ => return None,
    }
    let mut w = [0u32; 128];
    let mut rest = &bytes[..];
    while !rest.is_empty() {
        let n = incode.to_wchar(&mut rest, &mut w, state);
        outcode.from_wchar(&w[..n], out, false);
    }
    Some(e + 2)
}

/// `mb_mime_header_decode`.
fn mime_header_decode(s: &[u8], outcode: Enc) -> Vec<u8> {
    let newline = |c: u8| c == b'\n' || c == b'\r';
    let blank = |c: u8| matches!(c, b'\n' | b'\r' | b'\t' | b' ');
    let space = [b' ' as u32];
    let mut p = 0;
    let mut state = 0;
    let mut space_pending = false;
    let mut buf = ConvertBuf::new(s.len(), b'?' as u32, illegal_mode::CHAR);
    while p < s.len() {
        if s[p..].starts_with(b"=?") && s.len() - p >= 6 {
            let charset_end = s[p + 2..].iter().position(|&c| c == b'?');
            if charset_end.is_some_and(|at| s.len() - (p + 2 + at) >= 3) {
                if let Some(end) = decode_encoded_word(&s[p..], outcode, &mut buf, &mut state) {
                    p += end;
                    // Blanks up to another encoded word are dropped; before
                    // anything else they are one space.
                    let from = p;
                    while p < s.len() && blank(s[p]) {
                        p += 1;
                    }
                    space_pending = p > from;
                    continue;
                }
            }
        }
        if space_pending {
            outcode.from_wchar(&space, &mut buf, false);
            space_pending = false;
        }
        // A run of plain ASCII characters.
        if !newline(s[p]) {
            let end = s[p + 1..]
                .iter()
                .position(|&c| c == b'=' || newline(c))
                .map_or(s.len(), |at| p + 1 + at);
            let mut w = [0u32; 128];
            let mut rest = &s[p..end];
            while !rest.is_empty() {
                let n = encodings::ascii().to_wchar(&mut rest, &mut w, &mut state);
                outcode.from_wchar(&w[..n], &mut buf, false);
            }
            p = end;
        }
        // A line break and the blanks after it are one space, or nothing at
        // the end of the string.
        if p < s.len() && newline(s[p]) {
            while p < s.len() && blank(s[p]) {
                p += 1;
            }
            if p < s.len() {
                outcode.from_wchar(&space, &mut buf, false);
            }
        }
    }
    outcode.from_wchar(&[], &mut buf, true);
    buf.result(outcode)
}

/// `mb_decode_mimeheader(string $string)`.
pub(super) fn fn_mb_decode_mimeheader(
    host: &mut dyn Host,
    args: &[Value],
) -> Result<Value, Thrown> {
    let s = str_arg(host, args, 0, "mb_decode_mimeheader")?;
    Ok(Value::str(mime_header_decode(&s, internal())))
}

// ---------------------------------------------------------------------------
// mb_send_mail
// ---------------------------------------------------------------------------

/// `_php_mbstr_parse_mail_headers`: the header fields by lowercase name,
/// the last of equal names winning.
fn parse_mail_headers(s: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    /// The run of `s` that php's `token`/`token_pos` delimit.
    fn run(s: &[u8], token: Option<usize>, len: usize) -> Option<Vec<u8>> {
        let from = token.filter(|_| len > 0)?;
        Some(s[from..(from + len).min(s.len())].to_vec())
    }
    fn put(
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
        name: &mut Option<Vec<u8>>,
        value: &mut Option<Vec<u8>>,
    ) {
        if let (Some(mut n), Some(v)) = (name.take(), value.take()) {
            n.make_ascii_lowercase();
            out.retain(|(k, _)| *k != n);
            out.push((n, v));
        }
    }
    let mut out = Vec::new();
    let mut state = 0;
    let mut crlf = -1;
    let mut token: Option<usize> = None;
    let mut len = 0usize;
    let (mut name, mut value) = (None, None);
    for (i, &c) in s.iter().enumerate() {
        match c {
            b':' => {
                if crlf == 1 {
                    len += 1;
                }
                if state == 0 || state == 1 {
                    if let Some(n) = run(s, token, len) {
                        name = Some(n);
                    }
                    state = 2;
                } else {
                    len += 1;
                }
                crlf = 0;
            }
            b'\n' => {
                if crlf == -1 {
                    break;
                }
                crlf = -1;
            }
            b'\r' => {
                if crlf == 1 {
                    len += 1;
                } else {
                    crlf = 1;
                }
            }
            b' ' | b'\t' => {
                if crlf == -1 {
                    // A folded line goes on; any other is skipped.
                    state = if state == 3 { 4 } else { 5 };
                } else {
                    if crlf == 1 {
                        len += 1;
                    }
                    if state == 1 || state == 3 {
                        len += 1;
                    }
                }
                crlf = 0;
            }
            _ => {
                match state {
                    0 => {
                        token = Some(i);
                        len = 0;
                        state = 1;
                    }
                    2 if crlf != -1 => {
                        token = Some(i);
                        len = 0;
                        state = 3;
                    }
                    2 | 3 if crlf == -1 => {
                        if let Some(v) = run(s, token, len) {
                            value = Some(v);
                        }
                        put(&mut out, &mut name, &mut value);
                        name = None;
                        value = None;
                        token = Some(i);
                        len = 0;
                        state = 1;
                    }
                    4 => {
                        len += 1;
                        state = 3;
                    }
                    _ => {}
                }
                if crlf == 1 {
                    len += 1;
                }
                len += 1;
                crlf = 0;
            }
        }
    }
    if state == 2 {
        token = None;
        state = 3;
    }
    if state == 3 {
        if let Some(v) = run(s, token, len) {
            value = Some(v);
        }
        put(&mut out, &mut name, &mut value);
    }
    out
}

/// `php_strtok_r`: the next token of `s` from `*pos`.
fn strtok<'a>(s: &'a [u8], delims: &[u8], pos: &mut usize) -> Option<&'a [u8]> {
    let from = *pos + s[*pos..].iter().position(|c| !delims.contains(c))?;
    let to = s[from..]
        .iter()
        .position(|c| delims.contains(c))
        .map_or(s.len(), |at| from + at);
    *pos = (to + 1).min(s.len());
    Some(&s[from..to])
}

/// The clean-up of `$to`: trailing whitespace off, control characters to
/// spaces but for a folded line's CRLF and blanks.
fn clean_to(to: &[u8]) -> Vec<u8> {
    let blank = |c: Option<&u8>| matches!(c, Some(b' ' | b'\t'));
    let is_space = |c: &u8| c.is_ascii_whitespace() || *c == 0x0b;
    let end = to.iter().rposition(|c| !is_space(c)).map_or(0, |p| p + 1);
    let mut to = to[..end].to_vec();
    let mut i = 0;
    while i < to.len() {
        if to[i].is_ascii_control() {
            if to[i] == b'\r' && to.get(i + 1) == Some(&b'\n') && blank(to.get(i + 2)) {
                i += 2;
                while blank(to.get(i + 1)) {
                    i += 1;
                }
            } else {
                to[i] = b' ';
            }
        }
        i += 1;
    }
    to
}

/// The charset a Content-Type header names, `current` when it names none.
fn header_charset(
    host: &mut dyn Host,
    f: &str,
    content_type: &[u8],
    current: Enc,
) -> Result<Enc, Thrown> {
    let value = c_str(content_type);
    let Some(semi) = value.iter().position(|&c| c == b';') else {
        return Ok(current);
    };
    let params = &value[semi + 1..];
    let blanks = params
        .iter()
        .take_while(|c| matches!(c, b' ' | b'\t'))
        .count();
    let params = &params[blanks..];
    let mut pos = 0;
    let is_charset =
        strtok(params, b"= ", &mut pos).is_some_and(|n| n.eq_ignore_ascii_case(b"charset"));
    let Some(charset) = is_charset
        .then(|| strtok(params, b"= \"", &mut pos))
        .flatten()
    else {
        return Ok(current);
    };
    if let Some(enc) = Encoding::by_name(charset) {
        return Ok(enc);
    }
    let msg = [
        b"Unsupported charset \"".as_slice(),
        charset,
        b"\" - will be regarded as ascii",
    ]
    .concat();
    crate::warn(host, f, &msg)?;
    Ok(encodings::ascii())
}

/// A string argument that takes no NUL (`Z_PARAM_PATH`).
fn path_arg(host: &mut dyn Host, args: &[Value], i: usize, f: &str) -> Result<StrArg, Thrown> {
    let s = str_arg(host, args, i, f)?;
    if s.contains(&0) {
        return Err(value_error(f, i, "must not contain any null bytes"));
    }
    Ok(s)
}

/// `mb_send_mail(string $to, string $subject, string $message, array|string $additional_headers = [], ?string $additional_params = null)`.
pub(super) fn fn_mb_send_mail(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let f = "mb_send_mail";
    let lang = language();
    let mut tran_cs = lang.mail_charset();
    let head_enc = lang.mail_header_encoding();
    let mut body_enc = lang.mail_body_encoding();

    let to = path_arg(host, args, 0, f)?;
    let subject = path_arg(host, args, 1, f)?;
    let message = path_arg(host, args, 2, f)?;
    let headers = match args.get(3).map(deref) {
        None => None,
        Some(Value::Array(a)) => Some(Err(a)),
        Some(_) => Some(Ok(str_arg(host, args, 3, f)?)),
    };
    let extra = match args.get(4).map(deref) {
        None | Some(Value::Null) => None,
        Some(_) => Some(path_arg(host, args, 4, f)?),
    };
    let headers: Vec<u8> = match headers {
        None => Vec::new(),
        Some(Ok(s)) => {
            if s.contains(&0) {
                return Err(value_error(f, 3, "must not contain any null bytes"));
            }
            crate::ext::standard::string::php_trim(&s, false, true).to_vec()
        }
        Some(Err(a)) => super::mail_headers::build(host, &a)?,
    };

    let fields = parse_mail_headers(&headers);
    let field = |name: &[u8]| fields.iter().find(|(n, _)| n == name).map(|(_, v)| &v[..]);
    let content_type = field(b"content-type");
    if let Some(v) = content_type {
        tran_cs = header_charset(host, f, v, tran_cs)?;
    }
    let transfer_encoding = field(b"content-transfer-encoding");
    if let Some(v) = transfer_encoding {
        body_enc = match Encoding::by_name(v) {
            Some(e) if [no::BASE64, no::SEVENBIT, no::EIGHTBIT].contains(&e.no()) => e,
            _ => {
                let msg = [
                    b"Unsupported transfer encoding \"".as_slice(),
                    c_str(v),
                    b"\" - will be regarded as 8bit",
                ]
                .concat();
                crate::warn(host, f, &msg)?;
                eight_bit()
            }
        };
    }

    let to = clean_to(&to);
    // The encoding of the subject and the message.
    let text_enc = |s: &[u8]| {
        let enc = internal();
        if enc != encodings::pass() {
            return enc;
        }
        let order = st(|s| s.detect_order.clone());
        guess_encoding(&[s], &order, strict_detection(), false).unwrap_or(enc)
    };
    let mixed = settings::ini(b"mail.mixed_lf_and_crlf")
        .is_some_and(|v| crate::main::ini::ini_parse_bool(&v));
    let line_sep: &[u8] = if mixed { b"\n" } else { b"\r\n" };
    let indent = "Subject: [PHP-jp nnnnnnnn]".len() + line_sep.len();
    let Some(subject) = mime_header_encode(
        &subject,
        text_enc(&subject),
        tran_cs,
        head_enc == encodings::base64(),
        line_sep,
        indent as i64,
    ) else {
        return Ok(Value::Null);
    };

    let convert =
        |s: &[u8], from, to| mbfl::fast_convert(s, from, to, b'?' as u32, illegal_mode::CHAR).0;
    let message = convert(&message, text_enc(&message), tran_cs);
    let message = convert(&message, eight_bit(), body_enc);

    // The caller's headers without their last line break, then ours.
    let mut lines: Vec<Vec<u8>> = Vec::new();
    if !headers.is_empty() {
        let h = headers.strip_suffix(b"\n").unwrap_or(&headers);
        lines.push(h.strip_suffix(b"\r").unwrap_or(h).to_vec());
    }
    if field(b"mime-version").is_none() {
        lines.push(b"MIME-Version: 1.0".to_vec());
    }
    if content_type.is_none() {
        let mut line = b"Content-Type: text/plain".to_vec();
        if let Some(n) = tran_cs.preferred_mime_name() {
            line.extend_from_slice(b"; charset=");
            line.extend_from_slice(n);
        }
        lines.push(line);
    }
    if transfer_encoding.is_none() {
        let mut line = b"Content-Transfer-Encoding: ".to_vec();
        line.extend_from_slice(body_enc.preferred_mime_name().unwrap_or(b"7bit"));
        lines.push(line);
    }
    let headers = lines.join(line_sep);

    let extra = settings::ini(b"mail.force_extra_parameters")
        .or_else(|| extra.map(|e| e.to_vec()))
        .map(|e| crate::ext::standard::exec::escape_shell_cmd(&e));
    let sent = crate::ext::standard::mail::php_mail(
        host,
        f,
        &to,
        c_str(&subject),
        &message,
        Some(&headers),
        extra.as_deref(),
    )?;
    Ok(Value::Bool(sent))
}

fn eight_bit() -> Enc {
    Encoding::by_no(no::EIGHTBIT).expect("libmbfl has 8bit")
}
