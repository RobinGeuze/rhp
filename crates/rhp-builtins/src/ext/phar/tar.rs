//! Tar-based `PharData` archives (php-src `ext/phar/tar.c`): reading a
//! (gzip / bzip2 compressed) tar into its entries and writing one back with
//! phar's own header layout (`phar_tar_writeheaders_int`: ustar magic, mode /
//! size / mtime as 7/11/11 octal digits, uid/gid left empty, names over 100
//! bytes split into `prefix`), followed by the two zero blocks. A gzip'd
//! archive is deflated like php's `zlib.deflate` stream filter (window 31).

use rhp_values::{ArrayKey, PhpArray, Value};

use super::{check_signature, hash_prefix, signature_hex, signature_name, Source};
use crate::{Host, Thrown};

/// One archive entry, in manifest order.
pub struct Entry {
    pub name: Vec<u8>,
    pub is_dir: bool,
    pub content: Vec<u8>,
    pub mtime: i64,
    pub mode: u32,
}

/// `Phar::GZ` / `Phar::BZ2`.
pub const GZ: i64 = 4096;
pub const BZ2: i64 = 8192;

fn octal(field: &[u8]) -> u64 {
    let mut n = 0u64;
    for &c in field {
        match c {
            b'0'..=b'7' => n = n * 8 + (c - b'0') as u64,
            b' ' | 0 if n == 0 => continue,
            _ => break,
        }
    }
    n
}

fn cstr(field: &[u8]) -> &[u8] {
    let end = field.iter().position(|&c| c == 0).unwrap_or(field.len());
    &field[..end]
}

/// A tar archive that was read.
pub struct Tar {
    /// The compression of the whole file.
    pub comp: i64,
    pub entries: Vec<Entry>,
    /// `.phar/signature.bin`, checked: its type and the signature.
    pub signature: Option<(u32, Vec<u8>)>,
}

/// Decompress (gzip / bzip2, detected by magic) and parse the tar `path`
/// (phar_parse_tarfile). `None` when the data is not a tar archive, or
/// php's error.
pub fn read(data: &[u8], path: &[u8]) -> Option<Result<Tar, String>> {
    let (comp, raw) = if data.starts_with(&[0x1f, 0x8b]) {
        (GZ, crate::ext::zlib::zraw::gunzip_transparent(data)?)
    } else if data.starts_with(b"BZh") {
        (BZ2, crate::ext::bz2::decompress(data, false).ok()?)
    } else {
        (0, data.to_vec())
    };
    let src = Source::Mem(raw);
    let Source::Mem(raw) = &src else {
        return None;
    };
    let mut signature = None;
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut long_name: Option<Vec<u8>> = None;
    while let Some(h) = raw.get(pos..pos + 512) {
        if h.iter().all(|&b| b == 0) {
            break;
        }
        // Verify the header checksum (phar_is_tar).
        let stored = octal(&h[148..156]);
        let sum: u64 = h
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                if (148..156).contains(&i) {
                    b' ' as u64
                } else {
                    b as u64
                }
            })
            .sum();
        if stored != sum {
            return if out.is_empty() {
                None
            } else {
                Some(Ok(Tar {
                    comp,
                    entries: out,
                    signature,
                }))
            };
        }
        let size = octal(&h[124..136]) as usize;
        let typeflag = h[156];
        let body_start = pos + 512;
        if size > raw.len() && cstr(&h[0..100]).starts_with(b".phar/.metadata") {
            return Some(Err(format!(
                "phar error: tar-based phar \"{}\" has invalid metadata in magic file \"{}\"",
                String::from_utf8_lossy(path),
                String::from_utf8_lossy(cstr(&h[0..100]))
            )));
        }
        let ustar = &h[257..262] == b"ustar";
        if cstr(&h[0..100]) == b".phar/signature.bin" && (!ustar || h[345] == 0) {
            match read_signature(&src, raw, pos, size, typeflag, path) {
                Ok(s) => signature = Some(s),
                Err(e) => return Some(Err(e)),
            }
            break;
        }
        let body = raw.get(body_start..body_start + size)?.to_vec();
        pos = body_start + size.div_ceil(512) * 512;
        if typeflag == b'L' {
            // GNU long name for the next entry.
            long_name = Some(cstr(&body).to_vec());
            continue;
        }
        let mut name = match long_name.take() {
            Some(n) => n,
            None => {
                let base = cstr(&h[0..100]);
                let prefix = if ustar { cstr(&h[345..500]) } else { b"" };
                if prefix.is_empty() {
                    base.to_vec()
                } else {
                    [prefix, b"/", base].concat()
                }
            }
        };
        if matches!(typeflag, b'g' | b'x') {
            continue; // pax headers
        }
        let is_dir = typeflag == b'5' || name.last() == Some(&b'/');
        while name.last() == Some(&b'/') {
            name.pop();
        }
        if name.is_empty() {
            continue;
        }
        out.push(Entry {
            name,
            is_dir,
            content: if is_dir { Vec::new() } else { body },
            mtime: octal(&h[136..148]) as i64,
            mode: (octal(&h[100..108]) & 0o777) as u32,
        });
    }
    let hashed = || {
        crate::ini_value(b"phar.require_hash")
            .flatten()
            .is_some_and(|v| crate::ini_parse_bool(&v))
    };
    if signature.is_none() && out.iter().any(|e| e.name == b".phar/stub.php") && hashed() {
        return Some(Err(format!(
            "tar-based phar \"{}\" does not have a signature",
            String::from_utf8_lossy(path)
        )));
    }
    Some(Ok(Tar {
        comp,
        entries: out,
        signature,
    }))
}

/// The signature in the entry whose header is at `pos`: it signs everything
/// before that header, and is the last entry.
fn read_signature(
    src: &Source,
    raw: &[u8],
    pos: usize,
    size: usize,
    typeflag: u8,
    path: &[u8],
) -> Result<(u32, Vec<u8>), String> {
    let name = String::from_utf8_lossy(path);
    if size > 511 {
        return Err(format!(
            "phar error: tar-based phar \"{name}\" has signature that is larger than 511 bytes, cannot process"
        ));
    }
    let body = pos + 512;
    let Some(sig) = raw.get(body..body + size).filter(|s| s.len() > 8) else {
        return Err(format!(
            "phar error: tar-based phar \"{name}\" signature cannot be read"
        ));
    };
    let kind = u32::from_le_bytes([sig[0], sig[1], sig[2], sig[3]]);
    let hash = check_signature(src, pos, kind, &sig[8..], path).map_err(|why| {
        format!("phar error: tar-based phar \"{name}\" signature cannot be verified: {why}")
    })?;
    // (php skips the block after it too, the first of the closing two)
    let next = body
        + if matches!(typeflag, 0 | b'0') {
            1024
        } else {
            512
        };
    match raw.get(next..next + 512) {
        None => Err(format!(
            "phar error: \"{name}\" is a corrupted tar file (truncated)"
        )),
        Some(h) if h.iter().any(|&b| b != 0) => Err(format!(
            "phar error: \"{name}\" has entries after signature, invalid phar"
        )),
        Some(_) => Ok((kind, hash)),
    }
}

fn put_octal(field: &mut [u8], val: u64, digits: usize) {
    let mut v = val;
    for i in (0..digits).rev() {
        field[i] = b'0' + (v & 7) as u8;
        v >>= 3;
    }
}

/// Append the entries the way phar_tar_flush does. `Err` names an entry
/// whose path is too long for the tar format.
fn write(out: &mut Vec<u8>, entries: &[Entry]) -> Result<(), String> {
    for e in entries {
        let mut h = [0u8; 512];
        let name = &e.name;
        if name.len() > 100 {
            if name.len() > 256 {
                return Err(String::from_utf8_lossy(name).into_owned());
            }
            let mut b = name.len() - 101;
            while b < name.len() && name[b] != b'/' {
                b += 1;
            }
            if b >= name.len() || b > 155 {
                return Err(String::from_utf8_lossy(name).into_owned());
            }
            h[345..345 + b].copy_from_slice(&name[..b]);
            h[..name.len() - b - 1].copy_from_slice(&name[b + 1..]);
        } else {
            h[..name.len()].copy_from_slice(name);
        }
        put_octal(&mut h[100..108], e.mode as u64, 7);
        let size = if e.is_dir { 0 } else { e.content.len() };
        put_octal(&mut h[124..136], size as u64, 11);
        put_octal(&mut h[136..148], e.mtime.max(0) as u64, 11);
        h[156] = if e.is_dir { b'5' } else { b'0' };
        h[257..262].copy_from_slice(b"ustar");
        h[263..265].copy_from_slice(b"00");
        h[148..156].copy_from_slice(b"        ");
        let sum: u64 = h.iter().map(|&b| b as u64).sum();
        put_octal(&mut h[148..156], sum, 7);
        out.extend_from_slice(&h);
        if size > 0 {
            out.extend_from_slice(&e.content);
            out.resize(out.len() + (size.div_ceil(512) * 512 - size), 0);
        }
    }
    Ok(())
}

/// The archive signed anew with the type it was signed with
/// (phar_create_signature). A private key is never set here.
fn sign(tar: Vec<u8>, kind: u32, path: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    let src = Source::Mem(tar);
    let Some(hash) = hash_prefix(&src, src.len(), kind) else {
        return Err(format!(
            "phar error: unable to write signature to tar-based phar: unable to write to phar \"{}\" with requested openssl signature",
            String::from_utf8_lossy(path)
        ));
    };
    let Source::Mem(mut tar) = src else {
        unreachable!("made above");
    };
    let len = hash.len() as u32;
    let entry = Entry {
        name: b".phar/signature.bin".to_vec(),
        is_dir: false,
        content: [&kind.to_le_bytes()[..], &len.to_le_bytes(), &hash].concat(),
        mtime: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64),
        mode: 0o666,
    };
    write(&mut tar, &[entry])?;
    Ok((tar, hash))
}

/// `[type, getSignature()'s array]`
fn signature_value(kind: u32, hash: &[u8]) -> Value {
    let mut a = PhpArray::new();
    a.insert(
        ArrayKey::from_bytes(b"hash"),
        Value::str(signature_hex(hash)),
    );
    a.insert(
        ArrayKey::from_bytes(b"hash_type"),
        Value::str(signature_name(kind)),
    );
    let mut r = PhpArray::new();
    r.push(Value::Int(kind.into()));
    r.push(Value::Array(a));
    Value::Array(r)
}

/// Compress a finished tar for `Phar::GZ` / `Phar::BZ2`.
pub fn compress(tar: Vec<u8>, comp: i64) -> Vec<u8> {
    match comp {
        GZ => crate::ext::zlib::zraw::deflate(&tar, -1, 31, 9, false).unwrap_or_default(),
        BZ2 => crate::ext::bz2::compress(&tar, 9, 0),
        _ => tar,
    }
}

fn entries_to_value(entries: Vec<Entry>) -> Value {
    let mut list = PhpArray::new();
    for e in entries {
        let mut a = PhpArray::new();
        a.insert(ArrayKey::from_bytes(b"name"), Value::str(e.name));
        a.insert(ArrayKey::from_bytes(b"dir"), Value::Bool(e.is_dir));
        a.insert(ArrayKey::from_bytes(b"content"), Value::str(e.content));
        a.insert(ArrayKey::from_bytes(b"mtime"), Value::Int(e.mtime));
        a.insert(ArrayKey::from_bytes(b"mode"), Value::Int(e.mode as i64));
        list.push(Value::Array(a));
    }
    Value::Array(list)
}

fn arg_bytes(args: &[Value], i: usize) -> Vec<u8> {
    rhp_values::conv::to_string_bytes(&super::deref(args.get(i).unwrap_or(&Value::Null)))
}

/// `__phardata_load(string $file): array|string|false` — php's error, or
/// `['comp' => int, 'entries' => [['name','dir','content','mtime','mode'], …],
/// 'signature' => signature_value() or null]`.
pub fn fn_load(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    let Ok(data) = std::fs::read(crate::zend::virtual_cwd::os_path(&path)) else {
        return Ok(Value::Bool(false));
    };
    let tar = match read(&data, &path) {
        None => return Ok(Value::Bool(false)),
        Some(Err(e)) => return Ok(Value::str(e)),
        Some(Ok(r)) => r,
    };
    let mut r = PhpArray::new();
    r.insert(ArrayKey::from_bytes(b"comp"), Value::Int(tar.comp));
    r.insert(
        ArrayKey::from_bytes(b"signature"),
        tar.signature
            .map_or(Value::Null, |(kind, hash)| signature_value(kind, &hash)),
    );
    r.insert(
        ArrayKey::from_bytes(b"entries"),
        entries_to_value(tar.entries),
    );
    Ok(Value::Array(r))
}

/// `__phardata_save(string $file, array $entries, int $comp, int $sig):
/// string|array|null` — the error text, or the signature of type `$sig` (0
/// for none) that was written, as signature_value().
pub fn fn_save(_: &mut dyn Host, args: &[Value]) -> Result<Value, Thrown> {
    let path = arg_bytes(args, 0);
    let comp = args
        .get(2)
        .map(|v| rhp_values::conv::to_int(&super::deref(v)))
        .unwrap_or(0);
    let mut entries = Vec::new();
    if let Value::Array(list) = super::deref(args.get(1).unwrap_or(&Value::Null)) {
        for e in list.values() {
            let Value::Array(e) = super::deref(e) else {
                continue;
            };
            let get = |k: &[u8]| {
                e.get(&ArrayKey::from_bytes(k))
                    .map(super::deref)
                    .unwrap_or(Value::Null)
            };
            entries.push(Entry {
                name: rhp_values::conv::to_string_bytes(&get(b"name")),
                is_dir: rhp_values::conv::to_bool(&get(b"dir")),
                content: rhp_values::conv::to_string_bytes(&get(b"content")),
                mtime: rhp_values::conv::to_int(&get(b"mtime")),
                mode: rhp_values::conv::to_int(&get(b"mode")) as u32,
            });
        }
    }
    let kind = rhp_values::conv::to_int(&super::deref(&args[3])) as u32;
    let mut tar = Vec::new();
    if let Err(name) = write(&mut tar, &entries) {
        return Ok(Value::str(format!(
            "tar-based phar \"{}\" cannot be created, filename \"{name}\" is too long for tar file format",
            String::from_utf8_lossy(&path)
        )));
    }
    let mut signature = Value::Null;
    if kind != 0 {
        match sign(tar, kind, &path) {
            Ok((signed, hash)) => {
                tar = signed;
                signature = signature_value(kind, &hash);
            }
            Err(e) => return Ok(Value::str(e)),
        }
    }
    tar.resize(tar.len() + 1024, 0);
    let data = compress(tar, comp);
    match crate::zend::virtual_cwd::write_file(&path, &data) {
        Ok(()) => Ok(signature),
        Err(e) => Ok(Value::str(format!(
            "unable to open new phar \"{}\" for writing: {e}",
            String::from_utf8_lossy(&path)
        ))),
    }
}
