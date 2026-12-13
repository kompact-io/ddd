//! Capability (`docs/pattern-capability.md`): a handle that grants reading
//! or writing one ref, plus the seed that opens what's sealed under it.
//!
//! ```text
//! key    = H("ddd/v1/key", seed)
//! sealed = nonce (24) ‖ XChaCha20-Poly1305(key, nonce, aad = author, plaintext) ‖ mac (16)
//! ```

use alloc::vec::Vec;

use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use ddd_core::{SigningKey, VerifyingKey, hash};

/// Domain label of the sealing key.
pub const KEY_LABEL: &str = "ddd/v1/key";
/// Bytes in a nonce, at the start of sealed bytes.
pub const NONCE_LEN: usize = 24;
/// Bytes in a mac, at the end of sealed bytes.
pub const MAC_LEN: usize = 16;
/// How much longer sealed bytes are than their plaintext.
pub const SEAL_OVERHEAD: usize = NONCE_LEN + MAC_LEN;

/// 32 bytes shared out of band. Private: random. Public: published.
#[derive(Clone, PartialEq, Eq)]
pub struct Seed(pub [u8; 32]);

impl core::fmt::Debug for Seed {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Seed(..)")
    }
}

impl Seed {
    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(&hash::hash(KEY_LABEL, &[&self.0]).into())
    }

    /// XChaCha20-Poly1305 under `H("ddd/v1/key", seed)`, with `author` as
    /// associated data: nonce ‖ ciphertext ‖ mac, [`SEAL_OVERHEAD`] bytes
    /// longer than `plaintext`. The nonce must be random (never derived
    /// from `seq`), and fresh.
    pub fn seal(&self, author: &VerifyingKey, plaintext: &[u8], nonce: [u8; NONCE_LEN]) -> Vec<u8> {
        let payload = Payload {
            msg: plaintext,
            aad: author.as_bytes(),
        };
        let sealed = (self.cipher().encrypt(&nonce.into(), payload)).expect("fits in memory");
        [&nonce[..], &sealed].concat()
    }

    /// `None` if the bytes were altered, or sealed under another seed or
    /// author.
    pub fn open(&self, author: &VerifyingKey, sealed: &[u8]) -> Option<Vec<u8>> {
        let (nonce, msg) = sealed.split_first_chunk::<NONCE_LEN>()?;
        let payload = Payload {
            msg,
            aad: author.as_bytes(),
        };
        self.cipher().decrypt(nonce.into(), payload).ok()
    }
}

/// Everything needed to follow one ref: its author, and its seed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadCap {
    /// The ref's author.
    pub key: VerifyingKey,
    /// Opens what's sealed under the ref.
    pub seed: Seed,
}

/// Everything needed to update one ref, and so also to read it.
#[derive(Debug, Clone)]
pub struct WriteCap {
    /// Signs the ref.
    pub key: SigningKey,
    /// Seals what goes under the ref.
    pub seed: Seed,
}

impl WriteCap {
    /// The ref's author.
    pub fn author(&self) -> VerifyingKey {
        self.key.verifying_key()
    }
}

impl From<&WriteCap> for ReadCap {
    fn from(cap: &WriteCap) -> ReadCap {
        ReadCap {
            key: cap.author(),
            seed: cap.seed.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(k: u8, s: u8) -> WriteCap {
        WriteCap {
            key: SigningKey::from_bytes(&[k; 32]),
            seed: Seed([s; 32]),
        }
    }

    #[test]
    fn seal_and_open() {
        let w = cap(1, 2);
        let r = ReadCap::from(&w);
        assert_eq!(r.key, w.author());
        let sealed = w.seed.seal(&r.key, b"hello", [3; NONCE_LEN]);
        assert_eq!(sealed.len(), 5 + SEAL_OVERHEAD);
        assert_eq!(sealed[..NONCE_LEN], [3; NONCE_LEN]);
        assert_eq!(r.seed.open(&r.key, &sealed).as_deref(), Some(&b"hello"[..]));
        let empty = r.seed.seal(&r.key, b"", [4; NONCE_LEN]);
        assert_eq!(r.seed.open(&r.key, &empty), Some(Vec::new()));

        // Another seed, another author, any byte altered, cut short.
        assert_eq!(cap(1, 9).seed.open(&r.key, &sealed), None);
        assert_eq!(r.seed.open(&cap(9, 2).author(), &sealed), None);
        for i in 0..sealed.len() {
            let mut bad = sealed.clone();
            bad[i] ^= 1;
            assert_eq!(r.seed.open(&r.key, &bad), None, "byte {i}");
        }
        for n in 0..sealed.len() {
            assert_eq!(r.seed.open(&r.key, &sealed[..n]), None, "{n} bytes");
        }
    }
}
