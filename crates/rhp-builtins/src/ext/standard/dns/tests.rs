use super::*;

/// An answer without questions holding `records` as (type, rdata).
fn answer(records: &[(u16, &[u8])]) -> Vec<u8> {
    let mut m = vec![0, 1, 0x81, 0x80, 0, 0, 0, records.len() as u8, 0, 0, 0, 0];
    for (ty, rdata) in records {
        m.push(0); // the root name
        m.extend_from_slice(&ty.to_be_bytes());
        m.extend_from_slice(&[0, 1, 0, 0, 0, 60]);
        m.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        m.extend_from_slice(rdata);
    }
    m
}

fn mx(m: &[u8]) -> (bool, Vec<(Vec<u8>, i64)>) {
    let mut out = Vec::new();
    let ok = mx_records(m, &mut out).is_some();
    (ok, out)
}

#[test]
fn mx_answers() {
    let good = (T_MX, &b"\0\x0a\x01a\0"[..]);
    let one = vec![(b"a".to_vec(), 10)];
    assert_eq!(mx(&answer(&[good])), (true, one.clone()));
    // other types are skipped
    assert_eq!(
        mx(&answer(&[(1, b"\x7f\0\0\x01"), good])),
        (true, one.clone())
    );
    // bytes after the name belong to the record
    assert_eq!(
        mx(&answer(&[(T_MX, b"\0\x0a\x01a\0zz"), good])),
        (true, [one.clone(), one.clone()].concat())
    );
}

#[test]
fn malformed_mx_answers() {
    let good = (T_MX, &b"\0\x0a\x01a\0"[..]);
    let one = vec![(b"a".to_vec(), 10)];
    // rdata too short for the preference: what came before it stays
    assert_eq!(mx(&answer(&[good, (T_MX, b"\0")])), (false, one.clone()));
    // a name that runs past the end of its rdata
    assert_eq!(
        mx(&answer(&[good, (T_MX, b"\0\x0a\x01"), good])),
        (false, one.clone())
    );
    // rdata longer than the packet, and a header cut short
    let mut m = answer(&[good, good]);
    m.pop();
    assert_eq!(mx(&m), (false, one.clone()));
    m.truncate(m.len() - 8);
    assert_eq!(mx(&m), (false, one));
}
