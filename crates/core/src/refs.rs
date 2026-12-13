//! Refs: signed, sequenced, expiring records with a fixed-size payload,
//! stored under their author. Fixed width, integers big-endian, no
//! framing:
//!
//! ```text
//! ref    = author (32) ‖ seq (8) ‖ expire_at (8) ‖ payload (72) ‖ sig (64)   184 bytes
//! signed = "ddd/v1/r/sig" ‖ seq ‖ expire_at ‖ payload
//! ```
//!
//! [`Ref::verify`] runs the server's checks 2 and 3 (signature, then
//! `expire_at`); check 1 (the path's author) and 4 (`seq` against the
//! stored ref) need the request and the store.

use alloc::vec::Vec;
use core::fmt;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

/// Bytes in a ref's payload.
pub const PAYLOAD_LEN: usize = 72;
/// Bytes in an encoded ref.
pub const REF_LEN: usize = 32 + 8 + 8 + PAYLOAD_LEN + 64;
/// Domain label of a ref's signature.
pub const SIG_LABEL: &str = "ddd/v1/r/sig";

/// What a ref's signature covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RefSigned {
    /// Sequence number: a higher one replaces the stored ref.
    pub seq: u64,
    /// When the ref expires, in Unix seconds.
    pub expire_at: u64,
    /// Opaque to the server.
    pub payload: [u8; PAYLOAD_LEN],
}

impl RefSigned {
    /// The signed message: `"ddd/v1/r/sig" ‖ seq ‖ expire_at ‖ payload`.
    pub fn to_bytes(&self) -> Vec<u8> {
        [
            SIG_LABEL.as_bytes(),
            &self.seq.to_be_bytes(),
            &self.expire_at.to_be_bytes(),
            &self.payload,
        ]
        .concat()
    }

    /// Sign as `key`'s author.
    pub fn sign(&self, key: &SigningKey) -> Ref {
        Ref {
            author: key.verifying_key(),
            seq: self.seq,
            expire_at: self.expire_at,
            payload: self.payload,
            sig: key.sign(&self.to_bytes()),
        }
    }
}

/// A ref, signed but not necessarily verified: build one with
/// [`RefSigned::sign`] or [`Ref::decode`], check it with [`Ref::verify`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ref {
    /// The key that signs it; the ref is stored under it.
    pub author: VerifyingKey,
    /// Sequence number.
    pub seq: u64,
    /// When the ref expires, in Unix seconds.
    pub expire_at: u64,
    /// Opaque to the server.
    pub payload: [u8; PAYLOAD_LEN],
    /// By `author`, over [`RefSigned`].
    pub sig: Signature,
}

/// Why bytes are not a ref.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    /// Not exactly [`REF_LEN`] bytes; holds the length found.
    Length(usize),
    /// The author isn't the canonical encoding of a curve point.
    Author,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Length(n) => write!(f, "a ref is {REF_LEN} bytes, not {n}"),
            DecodeError::Author => f.write_str("author is not a canonical Ed25519 key"),
        }
    }
}

impl core::error::Error for DecodeError {}

/// Which check a ref failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyError {
    /// Check 2: strict Ed25519 verification failed (including a
    /// small-order key or `R`, and a non-canonical `S`).
    Signature,
    /// Check 3: `expire_at` is not after `now`.
    Expired,
    /// Check 3: `expire_at` is more than the maximum lifetime after `now`.
    TooFarAhead,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            VerifyError::Signature => "bad signature",
            VerifyError::Expired => "expire_at is not in the future",
            VerifyError::TooFarAhead => "expire_at is beyond the maximum lifetime",
        })
    }
}

impl core::error::Error for VerifyError {}

/// An author from its 32 bytes: a curve point in its one canonical
/// encoding, so each author has one name (in paths too). Small-order keys
/// pass here; strict verification refuses them.
pub fn author(bytes: &[u8; 32]) -> Result<VerifyingKey, DecodeError> {
    VerifyingKey::from_bytes(bytes)
        .ok()
        // from_bytes accepts some non-canonical y (y ≥ p).
        .filter(|k| k.to_edwards().compress().to_bytes() == *bytes)
        .ok_or(DecodeError::Author)
}

/// `now < expire_at <= now + max_lifetime`, in Unix seconds: the expiry
/// check of refs and blobs alike.
pub fn check_expiry(expire_at: u64, now: u64, max_lifetime: u64) -> Result<(), VerifyError> {
    if expire_at <= now {
        Err(VerifyError::Expired)
    } else if expire_at - now > max_lifetime {
        Err(VerifyError::TooFarAhead)
    } else {
        Ok(())
    }
}

/// The first `N` bytes of `b`, which the caller has checked are there;
/// moves `b` past them.
fn take<const N: usize>(b: &mut &[u8]) -> [u8; N] {
    let (head, tail) = b.split_first_chunk().expect("length checked");
    *b = tail;
    *head
}

impl Ref {
    /// What the signature covers.
    pub fn signed(&self) -> RefSigned {
        RefSigned {
            seq: self.seq,
            expire_at: self.expire_at,
            payload: self.payload,
        }
    }

    /// The 184-byte encoding.
    pub fn encode(&self) -> [u8; REF_LEN] {
        let v = [
            self.author.as_bytes(),
            &self.seq.to_be_bytes()[..],
            &self.expire_at.to_be_bytes(),
            &self.payload,
            &self.sig.to_bytes(),
        ]
        .concat();
        v.try_into().expect("fields add up to REF_LEN")
    }

    /// Decode exactly [`REF_LEN`] bytes. Checks only the shape and the
    /// author's encoding; call [`Ref::verify`] next.
    pub fn decode(bytes: &[u8]) -> Result<Ref, DecodeError> {
        if bytes.len() != REF_LEN {
            return Err(DecodeError::Length(bytes.len()));
        }
        let mut b = bytes;
        Ok(Ref {
            author: author(&take(&mut b))?,
            seq: u64::from_be_bytes(take(&mut b)),
            expire_at: u64::from_be_bytes(take(&mut b)),
            payload: take(&mut b),
            sig: Signature::from_bytes(&take(&mut b)),
        })
    }

    /// Check 2: strict Ed25519 verification: small-order keys and `R`, and
    /// non-canonical `S`, are refused.
    pub fn verify_signature(&self) -> Result<(), VerifyError> {
        (self.author)
            .verify_strict(&self.signed().to_bytes(), &self.sig)
            .map_err(|_| VerifyError::Signature)
    }

    /// Check 3: `now < expire_at <= now + max_lifetime`.
    pub fn check_expiry(&self, now: u64, max_lifetime: u64) -> Result<(), VerifyError> {
        check_expiry(self.expire_at, now, max_lifetime)
    }

    /// Checks 2 and 3 in order; the error names the first that failed.
    pub fn verify(&self, now: u64, max_lifetime: u64) -> Result<(), VerifyError> {
        self.verify_signature()?;
        self.check_expiry(now, max_lifetime)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;
    const MAX: u64 = 30 * 24 * 3600;
    /// The group order ℓ, little-endian.
    const ELL: [u8; 32] = [
        0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde,
        0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
    ];

    fn signed() -> Ref {
        let key = SigningKey::from_bytes(&[7; 32]);
        RefSigned {
            seq: 3,
            expire_at: NOW + 3600,
            payload: [9; PAYLOAD_LEN],
        }
        .sign(&key)
    }

    /// The same ref with one field replaced, signature unchanged.
    fn tamper(r: &Ref, f: impl FnOnce(&mut Ref)) -> Ref {
        let mut r = *r;
        f(&mut r);
        r
    }

    #[test]
    fn sizes() {
        assert_eq!(REF_LEN, 184);
        assert_eq!(signed().signed().to_bytes().len(), 12 + 8 + 8 + 72);
    }

    #[test]
    fn layout() {
        let r = signed();
        let b = r.encode();
        assert_eq!(&b[..32], r.author.as_bytes());
        assert_eq!(b[32..40], 3u64.to_be_bytes());
        assert_eq!(b[40..48], (NOW + 3600).to_be_bytes());
        assert_eq!(b[48..120], [9; PAYLOAD_LEN]);
        assert_eq!(b[120..], r.sig.to_bytes());
        let m = r.signed().to_bytes();
        assert_eq!(&m[..12], b"ddd/v1/r/sig");
        assert_eq!(m[12..], b[32..120]);
    }

    #[test]
    fn round_trip_and_verify() {
        let r = signed();
        assert_eq!(Ref::decode(&r.encode()), Ok(r));
        assert_eq!(r.verify(NOW, MAX), Ok(()));
    }

    #[test]
    fn decode_rejects_length() {
        let b = signed().encode();
        assert_eq!(Ref::decode(&b[1..]), Err(DecodeError::Length(183)));
        assert_eq!(Ref::decode(&[b, b].concat()), Err(DecodeError::Length(368)));
        assert_eq!(Ref::decode(&[]), Err(DecodeError::Length(0)));
    }

    #[test]
    fn bad_signature() {
        let r = signed();
        let other = SigningKey::from_bytes(&[8; 32]).verifying_key();
        for bad in [
            tamper(&r, |r| r.seq += 1),
            tamper(&r, |r| r.expire_at += 1),
            tamper(&r, |r| r.payload[71] ^= 1),
            tamper(&r, |r| r.author = other),
            tamper(&r, |r| {
                let mut s = r.sig.to_bytes();
                s[0] ^= 1;
                r.sig = Signature::from_bytes(&s);
            }),
        ] {
            assert_eq!(bad.verify(NOW, MAX), Err(VerifyError::Signature));
        }
    }

    #[test]
    fn non_canonical_s_rejected() {
        // S + ℓ passes lax verification but is not canonical (S ≥ ℓ).
        let r = signed();
        let mut s = r.sig.to_bytes();
        let mut carry = 0u16;
        for i in 0..32 {
            let v = u16::from(s[32 + i]) + u16::from(ELL[i]) + carry;
            s[32 + i] = v as u8;
            carry = v >> 8;
        }
        let bad = tamper(&r, |r| r.sig = Signature::from_bytes(&s));
        assert_ne!(bad, r);
        assert_eq!(bad.verify(NOW, MAX), Err(VerifyError::Signature));
    }

    #[test]
    fn small_order_key_rejected() {
        // The identity (y = 1): with R = identity and S = 0 the lax
        // equation holds for every message.
        let mut b = signed().encode();
        b[..32].copy_from_slice(&[0; 32]);
        b[0] = 1;
        b[120..].copy_from_slice(&[0; 64]);
        b[120] = 1;
        let r = Ref::decode(&b).unwrap();
        assert!(r.author.is_weak());
        assert_eq!(r.verify(NOW, MAX), Err(VerifyError::Signature));
    }

    #[test]
    fn non_canonical_author_rejected() {
        // y = p + 3: decompresses to a point that is not weak, so only the
        // canonical-encoding check catches it.
        let mut key = [0xffu8; 32];
        key[0] = 0xf0;
        key[31] = 0x7f;
        assert!(VerifyingKey::from_bytes(&key).is_ok());
        assert_eq!(author(&key), Err(DecodeError::Author));
        let mut b = signed().encode();
        b[..32].copy_from_slice(&key);
        assert_eq!(Ref::decode(&b), Err(DecodeError::Author));
        // Not a point at all: the first small y with no x on the curve.
        let off = (2u8..)
            .map(|y| {
                let mut b = [0u8; 32];
                b[0] = y;
                b
            })
            .find(|b| VerifyingKey::from_bytes(b).is_err())
            .unwrap();
        assert_eq!(author(&off), Err(DecodeError::Author));
    }

    #[test]
    fn expiry() {
        let r = signed(); // expires at NOW + 3600
        let at = r.expire_at;
        assert_eq!(r.verify(at - 1, MAX), Ok(()));
        assert_eq!(r.verify(at, MAX), Err(VerifyError::Expired));
        assert_eq!(r.verify(at + 1, MAX), Err(VerifyError::Expired));
        assert_eq!(r.verify(NOW, 3600), Ok(()));
        assert_eq!(r.verify(NOW, 3599), Err(VerifyError::TooFarAhead));
        // The signature is checked first.
        let bad = tamper(&r, |r| r.seq += 1);
        assert_eq!(bad.verify(u64::MAX, MAX), Err(VerifyError::Signature));
    }
}
