# Protocol

The protocol is everything the server knows and enforces.

## Objects

The server stores two kinds of object, and lists neither: a client fetches
only what it can name.

- A **blob** is bytes, stored under their SHA-256 (the **digest**). It never
  changes.
- A **ref** is a signed, sequenced, expiring record with a fixed-size
  payload. Its **author** is the Ed25519 key that signs it: a pseudonym, as
  far as the server knows. Each author has one ref, stored under the
  author. A higher `seq` replaces it.

The server doesn't know what a payload or a blob means, who is behind an
author, or how refs and blobs relate.

```rust
use ed25519_dalek::{Signature, VerifyingKey};

pub struct Digest(pub [u8; 32]);   // SHA-256 of a blob

/// Opaque bytes, at most the deployment's maximum blob size.
pub struct Blob(pub Vec<u8>);

pub struct Ref {
    pub author: VerifyingKey,
    pub seq: u64,
    pub expire_at: u64,        // Unix seconds
    pub payload: [u8; 72],     // opaque to the server
    pub sig: Signature,        // by author, over RefSigned
}

/// What a ref's signature covers (domain label "ddd/v1/r/sig").
pub struct RefSigned {
    pub seq: u64,
    pub expire_at: u64,
    pub payload: [u8; 72],
}
```

## Encoding

Fixed width: fields in order, integers big-endian, no framing. Every ref
is exactly 184 bytes, so that every ref looks alike:

| Field       | Bytes |
| ----------- | ----- |
| `author`    | 32    |
| `seq`       | 8     |
| `expire_at` | 8     |
| `payload`   | 72    |
| `sig`       | 64    |

Hashes and signatures are over a **domain label** followed by their
inputs, encoded the same way: `H(label, x, …) = SHA-256(label ‖ x ‖ …)`.
The label is a fixed ASCII string naming what the bytes are for, so a hash
or signature made for one purpose can never be mistaken for another. A
ref's signature is over `"ddd/v1/r/sig" ‖ seq ‖ expire_at ‖ payload`.

A body that isn't exactly 184 bytes is `400`. Paths carry digests and
authors as base64url without padding (43 characters).

## Endpoints

```
GET  /ddd/v1/                capabilities
PUT  /ddd/v1/b/{digest}      header DDD-Expire-At
GET  /ddd/v1/b/{digest}
HEAD /ddd/v1/b/{digest}      → Content-Length, Expires
PUT  /ddd/v1/r/{author}      optional If-Match: "<seq>" or If-None-Match: *
GET  /ddd/v1/r/{author}      → ETag: "<seq>", Expires
HEAD /ddd/v1/r/{author}      → ETag: "<seq>", Expires
```

```rust
/// The deployment's limits, from `GET /ddd/v1/`.
pub struct Capabilities {
    pub max_blob_size: u64,      // bytes
    pub max_blob_lifetime: u64,  // seconds, ≥ max_ref_lifetime
    pub max_ref_lifetime: u64,   // seconds
}
```

`GET /ddd/v1/` returns the capabilities encoded like a ref: the three
fields in order, big-endian, 24 bytes.

## What the server checks

On a blob `PUT`, in order:

1. `DDD-Expire-At` is in the future and no further than the maximum blob
   lifetime (`400`);
2. the size is within the maximum (`413`; an oversized body is never read);
3. SHA-256(body) is the digest in the path (`400`).

A `PUT` of a blob already stored succeeds and keeps the later expiry.

On a ref `PUT`:

1. the author in the path is the body's author (`400`);
2. the signature verifies, strictly: small-order keys, non-canonical
   author encodings (in the path too) and non-canonical signatures are
   rejected (`400`);
3. `expire_at` is in the future and no further than the maximum ref
   lifetime (`400`);
4. `seq` is higher than the stored ref's (`409`). A `PUT` byte-identical to
   the stored ref succeeds, so retries are safe; this is checked before the
   preconditions;
5. `If-Match: "<seq>"` holds only if the stored ref has that `seq`;
   `If-None-Match: *` only if none is stored (`412`).

A higher `seq` replaces the stored ref even if its `expire_at` is earlier.
The server keeps only the latest ref per author, and deletes refs and
blobs at their `expire_at`. A successful `PUT` is `204` (with `ETag` for a
ref).

## Errors

| Status | Meaning                                                    |
| ------ | ---------------------------------------------------------- |
| `400`  | malformed body, bad digest, author, signature or expiry    |
| `404`  | absent or expired                                          |
| `409`  | `seq` not higher than stored (and the body differs)        |
| `412`  | `If-Match` or `If-None-Match` not satisfied                |
| `413`  | blob over the size limit                                   |

Error bodies are text for humans; clients act on the status. The server
allows any origin (CORS).

## What the server knows

This is the server's whole view:

- every ref: author, `seq`, expiry and payload (as opaque bytes);
- every blob's digest, size and expiry (and its bytes, opaque);
- who connects, when, and which authors and digests they read or write.

It knows nothing else: not what a payload or blob means, nor who is behind
an author. Because each author has one ref, nothing in the stored data
ties two refs together; only timing and who accesses what can.

## Integrity

Integrity, never service. A ref checks by its signature and a blob by its
digest, so a client can always tell **bad** data (forged or altered: it
fails a check) from good. The server promises nothing else: it may drop,
withhold or replay any ref or blob, early or at any time. **Missing**
data is normal, and every pattern copes with it.
