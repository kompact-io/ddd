# Pattern: Pointer

Depends on:

- [Protocol](./protocol.md)
- [Capability](./pattern-capability.md)

## Purpose

A ref gives changing content a fixed name. A **pointer** is a ref payload
that names a blob, the ref's **target**, so that only holders of the ref's
read cap can tell which blob it is.

## Representation

```rust
use ddd_protocol::Digest;
use ddd_capability::{ReadCap, WriteCap};

/// A ref payload naming its target: the target's digest, sealed under the
/// cap's seed and the ref's author.
pub struct Pointer {
    pub nonce: [u8; 24],      // random, fresh for every pointer
    pub ciphertext: [u8; 32], // the digest, encrypted
    pub mac: [u8; 16],        // authenticates ciphertext and author
}

impl Pointer {
    pub fn new(cap: &WriteCap, target: &Digest, nonce: [u8; 24]) -> Pointer;
    pub fn open(&self, cap: &ReadCap) -> Option<Digest>;

    /// nonce ‖ ciphertext ‖ mac: exactly the protocol's 72-byte payload.
    pub fn to_payload(&self) -> [u8; 72];
    pub fn from_payload(payload: &[u8; 72]) -> Pointer;
}
```

A target is opaque to this pattern. Patterns built on it may seal their
targets with the same cap (`Seed::seal`, the ref's author).

## Use

With a write cap, to set a new target:

1. `GET` the ref; its `seq`, if any, gives the next one.
2. `PUT` the target, with the ref's expiry, so that while the server
   keeps both, the target lasts as long as the ref. (A reader still copes
   with it missing: see [Protocol](./protocol.md).)
3. `PUT` the ref with `Pointer::new(…).to_payload()`, at the next `seq`,
   with `If-Match` (or `If-None-Match: *`). Keep its expiry a little under
   the maximum (`min(60 s, max / 10)`), for clock skew.

With a read cap, to follow the ref:

1. `HEAD` the ref; if `seq` hasn't changed and the last ref seen is still
   live, stop. (Once it has expired, the same `seq` may be a restart.)
2. `GET` it and check it as the server does: author, signature, expiry
   (allowing 60 s beyond the maximum, for clock skew).
3. Refuse a lower `seq` than the last seen while that ref is still live
   (a rollback); after it expires, a lower `seq` is a restart.
4. `Pointer::from_payload`, then `open`: the target's digest, or an error.
5. `GET` the target and check its digest.

## Properties

- **The server** sees each pointer as 72 opaque bytes. It can't tell which
  blob a ref names, though a blob and a ref written together hint at it.
- **Integrity** of which target a ref names comes from the ref's signature
  and the target's digest, not from the seal.
