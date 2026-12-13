# Pattern: Identity

Depends on:

- [Protocol](./protocol.md)
- [Capability](./pattern-capability.md)

## Purpose

To the server, a ref's author is a pseudonym, and each author has one ref.
An **identity** lets a person (or device, or service) be recognised across
many refs, but only by those they choose to tell.

## Representation

```rust
use ddd_capability::{Seed, WriteCap};
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};

/// A long-lived key pair naming one identity. Never signs anything the
/// server sees.
pub struct Id {
    pub key: SigningKey,
}

/// "This author is me": the identity's signature over an author
/// (domain label "ddd/v1/cert").
pub struct Cert {
    pub id: VerifyingKey,
    pub author: VerifyingKey,
    pub sig: Signature,
}

impl Id {
    /// The identity's author for `seed`: its signing key is
    /// H("ddd/v1/author", id signing key, seed).
    pub fn write_cap(&self, seed: Seed) -> WriteCap;
    /// A certificate for an author of this identity.
    pub fn cert(&self, author: &VerifyingKey) -> Cert;
}

impl Cert {
    /// Checks the signature.
    pub fn verify(&self) -> bool;
}
```

As bytes, a certificate is `id ‖ author ‖ sig`: 32 + 32 + 64 = 128 bytes.

## Notes

- **Authors are derived,** from the identity's signing key and a seed: one
  author per identity per seed. Every device holding the identity derives
  the same author, so nothing extra is stored or synced. A pattern needing
  more than one ref per seed adds its own domain label to the derivation.
- **The server never sees an identity.** It sees authors only, and nothing
  it stores ties two authors, or an author to an identity.
- **An identity can't be probed.** Deriving its authors takes its signing
  key, and the identity owns no ref itself, so knowing its verifying key
  doesn't let anyone ask the server whether it has refs, or how many.
- **A certificate discloses.** Whoever holds one can tie that author to
  the identity; everyone else can't.

## Disclosure

What an identity gives, per author:

| Gives                | The recipient can                            |
| -------------------- | -------------------------------------------- |
| read cap             | follow the ref, but not tell whose it is     |
| read cap, cert       | follow it, and know whose it is              |
| cert only            | know whose the author is, read nothing       |

## Properties

- **Certificates are transferable.** A certificate is a signature anyone
  can check, so its holder can prove to anyone, the server included, whose
  the author is.
- **The identity's signing key is the root.** Whoever has it can derive
  the identity's author, and so write as it, for any seed they also know.
  A seed alone gives neither the author's signing key nor a certificate.

## Open

- **Deniable disclosure.** If a certificate should convince only its
  recipient, it can't be a plain signature.
- **Derived or random authors.** Random authors survive a leak of the
  identity's signing key, at the cost of storing and syncing each one.
