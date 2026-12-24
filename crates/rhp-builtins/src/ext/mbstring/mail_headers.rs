//! php_mail_build_headers (ext/standard/mail.c), which mb_send_mail()
//! shares with mail(). `ext/standard/mail.rs` has the same code, private
//! to it.

use super::*;

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn value_err(msg: String) -> Thrown {
    Thrown::error("ValueError", msg)
}

/// php_mail_build_headers_check_field_value: why a header value is refused.
fn check_field_value(v: &[u8]) -> Option<&'static str> {
    let folded = |i: usize| matches!(v.get(i), Some(b' ' | b'\t'));
    let mut i = 0;
    while i < v.len() {
        match v[i] {
            b'\r' if v.get(i + 1) != Some(&b'\n') => {
                return Some("contains CR character that is not allowed in the header")
            }
            b'\r' if folded(i + 2) => i += 3,
            b'\r' => return Some(
                "contains CRLF characters that are used as a line separator and are not allowed in the header",
            ),
            b'\n' if folded(i + 1) => i += 2,
            b'\n' => return Some("contains LF character that is not allowed in the header"),
            0 => return Some("contains NULL character that is not allowed in the header"),
            _ => i += 1,
        }
    }
    None
}

/// php_mail_build_headers_elem for a string.
fn build_elem(s: &mut Vec<u8>, key: &[u8], v: &[u8]) -> Result<(), Thrown> {
    if key.iter().any(|&c| !(33..=126).contains(&c) || c == b':') {
        let msg = format!("Header name \"{}\" contains invalid characters", lossy(key));
        return Err(value_err(msg));
    }
    if let Some(why) = check_field_value(v) {
        return Err(value_err(format!("Header \"{}\" {why}", lossy(key))));
    }
    s.extend_from_slice(&[key, b": ", v, b"\r\n"].concat());
    Ok(())
}

/// php_mail_build_headers.
pub(super) fn build(host: &dyn Host, headers: &PhpArray) -> Result<Vec<u8>, Thrown> {
    let type_name = |v: &Value| zpp::zval_value_name(host, v);
    let mut s = Vec::new();
    for (k, v) in headers.iter() {
        let key = match &k {
            ArrayKey::Int(i) => {
                return Err(Thrown::type_error(format!(
                    "Header name cannot be numeric, {i} given"
                )))
            }
            ArrayKey::Str(k) => k.as_bytes(),
        };
        let v = deref(v);
        let lk = key.to_ascii_lowercase();
        let single = matches!(
            &lk[..],
            b"orig-date"
                | b"from"
                | b"sender"
                | b"reply-to"
                | b"cc"
                | b"bcc"
                | b"message-id"
                | b"references"
                | b"in-reply-to"
        );
        match (&lk[..], &v) {
            (b"to", _) | (b"subject", _) => {
                let name = if lk == b"to" { "To" } else { "Subject" };
                return Err(value_err(format!(
                    "The additional headers cannot contain the \"{name}\" header"
                )));
            }
            (_, Value::Str(v)) => build_elem(&mut s, key, v.as_bytes())?,
            (_, Value::Array(_)) if single => {
                return Err(Thrown::type_error(format!(
                    "Header \"{}\" must be of type string, array given",
                    lossy(&lk)
                )))
            }
            // php_mail_build_headers_elems
            (_, Value::Array(a)) => {
                for (k, v) in a.iter() {
                    if let ArrayKey::Str(k) = k {
                        return Err(Thrown::type_error(format!(
                            "Header \"{}\" must only contain numeric keys, \"{}\" found",
                            lossy(key),
                            lossy(k.as_bytes())
                        )));
                    }
                    match deref(v) {
                        Value::Str(v) => build_elem(&mut s, key, v.as_bytes())?,
                        v => {
                            return Err(Thrown::type_error(format!(
                                "Header \"{}\" must only contain values of type string, {} found",
                                lossy(key),
                                type_name(&v)
                            )))
                        }
                    }
                }
            }
            (_, v) => {
                return Err(Thrown::type_error(format!(
                    "Header \"{}\" must be of type array|string, {} given",
                    lossy(key),
                    type_name(v)
                )))
            }
        }
    }
    s.truncate(s.len().saturating_sub(2));
    Ok(s)
}
