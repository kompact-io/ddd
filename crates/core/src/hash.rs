//! SHA-256: blob digests, and hashes over a domain label followed by their
//! inputs, `H(label, x, …) = SHA-256(label ‖ x ‖ …)`.

use core::{fmt, str::FromStr};

use sha2::{Digest as _, Sha256};

use crate::encoding::{B64Error, b64url_decode_32, b64url_encode};

/// `SHA-256(label ‖ parts…)`: a hash made for the purpose `label` names.
pub fn hash(label: &str, parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new_with_prefix(label.as_bytes());
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}

/// SHA-256 of a blob: the name it is stored under.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Digest(pub [u8; 32]);

impl Digest {
    /// The digest of a blob's bytes.
    pub fn of(blob: &[u8]) -> Digest {
        Digest(Sha256::digest(blob).into())
    }
}

/// Base64url without padding (43 characters), as in paths.
impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&b64url_encode(&self.0))
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Digest({self})")
    }
}

/// Canonical base64url without padding.
impl FromStr for Digest {
    type Err = B64Error;

    fn from_str(s: &str) -> Result<Digest, B64Error> {
        b64url_decode_32(s).map(Digest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_of_empty() {
        let d = Digest::of(b"");
        assert_eq!(d.to_string(), "47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU");
        assert_eq!(d.to_string().parse::<Digest>(), Ok(d));
        assert_eq!(
            alloc::format!("{d:?}"),
            "Digest(47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU)"
        );
    }

    #[test]
    fn labelled_hash_is_sha256_of_concatenation() {
        assert_eq!(hash("ab", &[b"c", b"", b"de"]), Digest::of(b"abcde").0);
        assert_eq!(hash("", &[]), Digest::of(b"").0);
    }
}
