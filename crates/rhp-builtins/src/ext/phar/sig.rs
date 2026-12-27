//! Signatures (util.c's phar_verify_signature and phar_create_signature).

use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};

use super::model::{s, Archive, Phar, Why};
use super::source::Stream;

/// php's `phar_verify_signature`: whether `sig` signs the first `end` bytes
/// of `src`. Returns the signature, or php's reason.
pub(super) fn check_signature(
    src: &Stream,
    end: usize,
    sig_type: u32,
    sig: &[u8],
    path: &[u8],
) -> Result<Vec<u8>, &'static str> {
    let pubkey = [path, b".pubkey"].concat();
    let pubkey = crate::zend::virtual_cwd::os_path(&pubkey);
    if let 0x0010..=0x0012 = sig_type {
        let pem = match std::fs::read(pubkey) {
            Ok(p) if !p.is_empty() => p,
            _ => return Err("openssl public key could not be read"),
        };
        let algo = match sig_type {
            0x0012 => "sha512",
            0x0011 => "sha256",
            _ => "sha1",
        };
        let body = src.read(0, end).ok_or("broken openssl signature")?;
        return match crate::ext::openssl::verify_with_pem(&pem, algo, &body, sig) {
            Some(true) => Ok(sig.to_vec()),
            Some(false) => Err("broken openssl signature"),
            None => Err("openssl signature could not be processed"),
        };
    }
    // A key says the archive is signed with openssl: a keyless hash instead is
    // a downgrade.
    if std::fs::metadata(pubkey).is_ok() {
        return Err("openssl public key found, but the signature does not use openssl");
    }
    let digest = hash_prefix(src, end, sig_type).ok_or("broken or unsupported signature")?;
    match sig.get(..digest.len()) {
        Some(s) if s == digest => Ok(digest),
        // (php's SHA512 arm has the openssl one's text, and so has a SHA256
        // signature that is too short)
        None if sig_type == 0x0003 => Err("broken openssl signature"),
        _ if sig_type == 0x0004 => Err("broken openssl signature"),
        _ => Err("broken signature"),
    }
}

/// The keyless signature of type `sig_type` over the first `len` bytes.
fn hash_prefix(src: &Stream, len: usize, sig_type: u32) -> Option<Vec<u8>> {
    Some(match sig_type {
        0x0004 => digest_prefix::<Sha512>(src, len),
        0x0003 => digest_prefix::<Sha256>(src, len),
        0x0002 => digest_prefix::<Sha1>(src, len),
        0x0001 => digest_prefix::<Md5>(src, len),
        _ => return None,
    })
}

/// The `D` digest of the first `len` bytes of `src`.
fn digest_prefix<D: Digest>(src: &Stream, len: usize) -> Vec<u8> {
    let mut d = D::new();
    src.for_each_chunk(len, |c| d.update(c));
    d.finalize().to_vec()
}

/// phar_hex_str
pub(super) fn hex(sig: &[u8]) -> String {
    sig.iter().map(|b| format!("{b:02X}")).collect()
}

impl Phar {
    /// phar_create_signature: the signature of `fp` that `phar` is to have,
    /// which it gets.
    pub(super) fn create_signature(&self, phar: &mut Archive, fp: &Stream) -> Result<Vec<u8>, Why> {
        phar.signature = None;
        if !matches!(phar.sig_flags, 0x0001..=0x0004 | 0x0010..=0x0012) {
            phar.sig_flags = 0x0003;
        }
        let digest = match phar.sig_flags {
            0x0010 => "sha1",
            0x0011 => "sha256",
            0x0012 => "sha512",
            kind => {
                let hash = hash_prefix(fp, fp.len(), kind).unwrap_or_default();
                phar.signature = Some(hex(&hash));
                return Ok(hash);
            }
        };
        let key = self.openssl_privatekey.borrow();
        let key = key.as_ref().ok_or_else(|| {
            format!(
                "unable to write to phar \"{}\" with requested openssl signature",
                s(&phar.fname)
            )
        })?;
        let data = fp.read_some(0, fp.len());
        match crate::ext::openssl::sign_with_pem(key, digest, &data) {
            Ok(sig) => {
                phar.signature = Some(hex(&sig));
                Ok(sig)
            }
            Err(true) => Err(format!(
                "unable to write phar \"{}\" with requested openssl signature",
                s(&phar.fname)
            )),
            Err(false) => Err("unable to process private key".to_string()),
        }
    }
}

/// The contents of `.phar/signature.bin`.
pub(super) fn entry(kind: u32, sig: &[u8]) -> Vec<u8> {
    [
        &kind.to_le_bytes()[..],
        &(sig.len() as u32).to_le_bytes(),
        sig,
    ]
    .concat()
}
