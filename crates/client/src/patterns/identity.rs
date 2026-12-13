//! Identity (`docs/pattern-identity.md`): a long-lived key pair that names
//! a person (or device, or service) across many refs, to those it tells.
//!
//! ```text
//! author signing key = H("ddd/v1/author", id signing key, seed)
//! cert sig           = Ed25519(id signing key, "ddd/v1/cert" ‖ author)
//! ```
//!
//! The id signing key is its 32 bytes, as [`SigningKey::to_bytes`] gives
//! them.

use alloc::vec::Vec;

use ddd_core::{Signature, SigningKey, VerifyingKey, hash, refs};

use super::capability::{Seed, WriteCap};

/// Domain label of an author's derivation.
pub const AUTHOR_LABEL: &str = "ddd/v1/author";
/// Domain label of a certificate's signature.
pub const CERT_LABEL: &str = "ddd/v1/cert";
/// Bytes in a certificate: `id ‖ author ‖ sig`.
pub const CERT_LEN: usize = 32 + 32 + 64;

/// A long-lived key pair naming one identity. Never signs anything the
/// server sees.
#[derive(Debug, Clone)]
pub struct Id {
    /// The root: whoever holds it can write as any of its authors.
    pub key: SigningKey,
}

/// "This author is me": the identity's signature over an author.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cert {
    /// The identity.
    pub id: VerifyingKey,
    /// One of its authors.
    pub author: VerifyingKey,
    /// By `id`, over `"ddd/v1/cert" ‖ author`.
    pub sig: Signature,
}

/// What a certificate's signature covers.
fn cert_signed(author: &VerifyingKey) -> Vec<u8> {
    [CERT_LABEL.as_bytes(), author.as_bytes()].concat()
}

impl Id {
    /// The identity's author for `seed`: its signing key is
    /// `H("ddd/v1/author", id signing key, seed)`.
    pub fn write_cap(&self, seed: Seed) -> WriteCap {
        let key = hash::hash(AUTHOR_LABEL, &[self.key.as_bytes(), &seed.0]);
        WriteCap {
            key: SigningKey::from_bytes(&key),
            seed,
        }
    }

    /// A certificate for an author of this identity.
    pub fn cert(&self, author: &VerifyingKey) -> Cert {
        use ddd_core::ed25519_dalek::Signer;
        Cert {
            id: self.key.verifying_key(),
            author: *author,
            sig: self.key.sign(&cert_signed(author)),
        }
    }
}

impl Cert {
    /// Checks the signature, strictly (as the protocol checks a ref's).
    pub fn verify(&self) -> bool {
        (self.id)
            .verify_strict(&cert_signed(&self.author), &self.sig)
            .is_ok()
    }

    /// `id ‖ author ‖ sig`, fixed width as in the protocol.
    pub fn to_bytes(&self) -> [u8; CERT_LEN] {
        let v = [
            &self.id.as_bytes()[..],
            self.author.as_bytes(),
            &self.sig.to_bytes(),
        ]
        .concat();
        v.try_into().expect("32 + 32 + 64 bytes")
    }

    /// Split `id ‖ author ‖ sig`; `None` unless both keys are canonical
    /// point encodings (as the server requires of authors). Doesn't check
    /// the signature.
    pub fn from_bytes(b: &[u8; CERT_LEN]) -> Option<Cert> {
        let (id, rest) = b.split_first_chunk::<32>()?;
        let (author, sig) = rest.split_first_chunk::<32>()?;
        Some(Cert {
            id: refs::author(id).ok()?,
            author: refs::author(author).ok()?,
            sig: Signature::from_bytes(sig.try_into().ok()?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patterns::capability::ReadCap;

    fn id(k: u8) -> Id {
        Id {
            key: SigningKey::from_bytes(&[k; 32]),
        }
    }

    #[test]
    fn authors_are_derived() {
        let (a, s) = (id(1), Seed([2; 32]));
        let w = a.write_cap(s.clone());
        // The same on every device; one per identity per seed.
        assert_eq!(ReadCap::from(&w), ReadCap::from(&a.write_cap(s.clone())));
        assert_ne!(w.author(), a.write_cap(Seed([3; 32])).author());
        assert_ne!(w.author(), id(4).write_cap(s.clone()).author());
        assert_ne!(w.author(), a.key.verifying_key());
        let key = hash::hash(AUTHOR_LABEL, &[&[1; 32], &[2; 32]]);
        assert_eq!(w.key.to_bytes(), key);
        assert_eq!(w.seed, s);
    }

    #[test]
    fn certs() {
        let a = id(1);
        let author = a.write_cap(Seed([2; 32])).author();
        let c = a.cert(&author);
        assert!(c.verify());
        assert_eq!(c.id, a.key.verifying_key());
        assert_eq!(Cert::from_bytes(&c.to_bytes()), Some(c));

        // Another author, another identity, a flipped bit: no.
        let other = id(3).key.verifying_key();
        assert!(!Cert { author: other, ..c }.verify());
        assert!(!Cert { id: other, ..c }.verify());
        let mut b = c.to_bytes();
        b[CERT_LEN - 1] ^= 1;
        assert!(Cert::from_bytes(&b).is_none_or(|c| !c.verify()));

        // A non-canonical key (y = p + 3, a valid point) is refused, as
        // author or as id.
        let mut odd = [0xff; 32];
        (odd[0], odd[31]) = (0xf0, 0x7f);
        assert!(VerifyingKey::from_bytes(&odd).is_ok());
        for at in [0, 32] {
            let mut b = c.to_bytes();
            b[at..at + 32].copy_from_slice(&odd);
            assert_eq!(Cert::from_bytes(&b), None);
        }
    }
}
