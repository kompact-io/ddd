# Pattern: Capability

Depends on:

- [Protocol](./protocol.md)

## Purpose

The protocol lets anyone who knows a ref's author fetch it, and only the
author update it. A **capability** (cap) is a handle that grants one of
those rights over one ref, plus the means to read what's sealed under it:

- a **read cap** finds a ref and opens what's sealed under it;
- a **write cap** also signs the ref, so it can update it.

The terms are Tahoe-LAFS's.

## Representation

```rust
use ed25519_dalek::{SigningKey, VerifyingKey};

/// 32 bytes shared out of band. Private: random. Public: published.
pub struct Seed(pub [u8; 32]);

impl Seed {
    /// XChaCha20-Poly1305 under H("ddd/v1/key", seed), with `author` as
    /// associated data: nonce ‖ ciphertext ‖ mac, 40 bytes longer than
    /// `plaintext`.
    pub fn seal(&self, author: &VerifyingKey, plaintext: &[u8],
                nonce: [u8; 24]) -> Vec<u8>;
    /// `None` if the bytes were altered, or sealed under another seed or
    /// author.
    pub fn open(&self, author: &VerifyingKey, sealed: &[u8])
        -> Option<Vec<u8>>;
}

/// Everything needed to follow one ref: its author, and its seed.
pub struct ReadCap {
    pub key: VerifyingKey,
    pub seed: Seed,
}

/// Everything needed to update one ref, and so also to read it.
pub struct WriteCap {
    pub key: SigningKey,
    pub seed: Seed,
}

impl From<&WriteCap> for ReadCap { /* … */ }
```

## Notes

- **Caps are handles.** A read cap alone finds and opens one ref; a write
  cap alone updates it. Sharing a read cap shares that ref and no other.
- **Sealing is bound to the author.** The ref's author goes into the mac
  without being stored, so sealed bytes copied under another ref don't
  open.
- **The mac** is a checksum only a holder of the seed can compute. Bytes
  that were altered or forged don't open; they never yield wrong plaintext.
- **The nonce** is random. Never derive it from `seq`: two writers at the
  same `seq` would reuse one, which breaks the cipher.
- **`"ddd/v1/key"`** is a domain label: the encryption key is unrelated to
  any other hash of the seed.

## Properties

- **Integrity** comes from the protocol: a ref's signature and a blob's
  digest. Sealing adds confidentiality only; with a public seed anyone can
  seal.
- **No forward secrecy, no revocation.** A leaked seed opens everything
  still stored under it. To exclude someone, use a new seed and new refs.
