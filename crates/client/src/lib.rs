//! DDD client.
//!
//! - [`proto`]: the sans-IO protocol client (`docs/protocol.md`).
//!   Functions build requests (method, path, headers, body) and read
//!   responses (status, headers, body); the caller does the I/O and passes
//!   the time in. `core` + `alloc` only; feature `std` adds `Expires`
//!   parsing.
//! - [`patterns`]: the patterns (`docs/pattern-*.md`), each behind a
//!   feature of its name: `capability`, `pointer`, `feed`, `identity`,
//!   `read-sharing`, `chat`. Sans-IO too.
//! - [`http`] (feature `cli`, on by default): a blocking `reqwest`
//!   transport, which also runs pattern operations. The feature also
//!   builds the `ddd` binary, a command-line client (`src/bin/ddd`).
//!
//! - [`wasm`] (feature `wasm`): JavaScript bindings, the `ddd-wasm`
//!   package, for the browser app.
//!
//! Without `std`, `cli` and `wasm` the crate is `no_std` + `alloc`.
#![cfg_attr(not(any(test, feature = "std")), no_std)]

extern crate alloc;

#[cfg(any(feature = "cli", feature = "wasm"))]
pub mod build_info;
#[cfg(feature = "cli")]
pub mod http;
pub mod patterns;
pub mod proto;
#[cfg(feature = "wasm")]
pub mod wasm;
