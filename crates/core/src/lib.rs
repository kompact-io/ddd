//! DDD protocol core (`docs/protocol.md`): the two objects, their
//! encoding, hashing, signing and verification. `no_std` + `alloc`, so it
//! runs on the server, in the browser and on microcontrollers.
//!
//! - [`hash`]: SHA-256, domain-labelled hashes, blob [`Digest`]s.
//! - [`refs`]: [`Ref`] and [`RefSigned`]: the fixed-width 184-byte
//!   encoding, signing and strict verification.
//! - [`encoding`]: base64url without padding, as paths carry digests and
//!   authors.
//!
//! Keys come from the caller: [`SigningKey::from_bytes`] takes a 32-byte
//! seed.
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod encoding;
pub mod hash;
pub mod refs;

pub use ed25519_dalek::{self, Signature, SigningKey, VerifyingKey};

pub use hash::Digest;
pub use refs::{DecodeError, PAYLOAD_LEN, REF_LEN, Ref, RefSigned, VerifyError};

/// Protocol version prefix of labels and paths.
pub const PROTOCOL: &str = "ddd/v1";
