//! ext/standard/md5.c: `md5` and `md5_file` (RustCrypto's md5).

use digest::Digest;
use rhp_values::ops::deref;
use rhp_values::{conv, Value};

use crate::ext::hash::as_bool;
use crate::ext::standard::file::{self, path_param};
use crate::ext::standard::string::to_hex;
use crate::{Host, Thrown};

// ---------------------------------------------------------------------------
// builtin wrappers
// ---------------------------------------------------------------------------

fn fn_md5(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let s = conv::to_str(&args[0]);
    let digest = md5::Md5::digest(s.as_bytes());
    let binary = args
        .get(1)
        .map(|v| conv::to_bool(&deref(v)))
        .unwrap_or(false);
    Ok(Value::str(if binary {
        digest.to_vec()
    } else {
        to_hex(&digest)
    }))
}

fn fn_md5_file(host: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = path_param(args, 0, "md5_file", "filename")?;
    let binary = as_bool(args.get(1));
    let mut ctx = md5::Md5::new();
    // (md5_file has the digest of what came before a failed read)
    let read = read_each(host, "md5_file", &path, &mut |b| ctx.update(b))?;
    if read.is_none() {
        return Ok(Value::Bool(false));
    }
    let raw = ctx.finalize().to_vec();
    Ok(Value::str(if binary { raw } else { to_hex(&raw) }))
}

/// `php_stream_open_wrapper(path, "rb", REPORT_ERRORS)` and reads of 1 KiB
/// to the end, each for `each`: whether no read failed. `None` after a
/// failed open or for a stream that is not at its end.
pub(crate) fn read_each(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
    each: &mut dyn FnMut(&[u8]),
) -> Result<Option<bool>, Thrown> {
    let res = file::fopen_as(host, fname, &[Value::str(path), Value::str("rb")])?;
    if !matches!(res, Value::Resource(_)) {
        return Ok(None);
    }
    // (only a user wrapper can tell the size of the reads)
    let user = crate::main::streams::userspace::with(host, &res, |_, _| ()).is_some();
    let size = if user { 1024 } else { 1 << 16 };
    let read = loop {
        match host.stream_read(&res, size) {
            Some(b) if !b.is_empty() => each(&b),
            Some(_) => break true,
            None => break false,
        }
    };
    let eof = host.stream_eof(&res);
    crate::flush_stream_diags(host, fname)?;
    host.stream_close(&res);
    Ok(eof.then_some(read))
}

/// [`read_each`] into one string: the data, and whether no read failed.
pub(crate) fn read_file(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
) -> Result<Option<(Vec<u8>, bool)>, Thrown> {
    let mut data = Vec::new();
    let ok = read_each(host, fname, path, &mut |b| data.extend_from_slice(b))?;
    Ok(ok.map(|ok| (data, ok)))
}

/// [`read_file`] for hash_file and others, which fail with a read.
pub(crate) fn read_file_for_hash(
    host: &mut dyn Host,
    fname: &str,
    path: &[u8],
) -> Result<Option<Vec<u8>>, Thrown> {
    Ok(read_file(host, fname, path)?.and_then(|(data, ok)| ok.then_some(data)))
}

pub fn register(m: &mut crate::Registry) {
    crate::register(m, &[("md5", fn_md5), ("md5_file", fn_md5_file)]);
}
