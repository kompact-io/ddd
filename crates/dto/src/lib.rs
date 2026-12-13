//! The DDD HTTP surface (`docs/protocol.md`), shared by server and client,
//! with no HTTP framework dependency:
//!
//! - [`route`]: paths (`/ddd/v1/`, `b/{digest}`, `r/{author}`), parsed and
//!   printed.
//! - [`caps`]: the [`Capabilities`] served at `GET /ddd/v1/`.
//! - [`header`]: header names and values (`DDD-Expire-At`, `ETag`,
//!   `Expires`, `If-Match`, `If-None-Match`).
//! - [`error`]: error statuses and plain-text bodies.
//!
//! `no_std` + `alloc` without the default `std` feature, which adds only
//! `Expires` (HTTP-date) formatting and parsing.
#![cfg_attr(not(any(test, feature = "std")), no_std)]

extern crate alloc;

pub mod caps;
pub mod error;
pub mod header;
pub mod route;

pub use caps::Capabilities;
pub use error::{Error, Status};
pub use header::{HeaderError, Precondition};
pub use route::{Route, RouteError};

/// A canonical decimal `u64`: ASCII digits only, no sign, no leading zero
/// (except `0` itself).
pub(crate) fn parse_uint(s: &str) -> Option<u64> {
    let canonical = s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    canonical.then(|| s.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_uints() {
        assert_eq!(parse_uint("0"), Some(0));
        assert_eq!(parse_uint("42"), Some(42));
        assert_eq!(parse_uint("18446744073709551615"), Some(u64::MAX));
        for bad in [
            "",
            "00",
            "01",
            "+1",
            "-1",
            " 1",
            "1 ",
            "1.0",
            "18446744073709551616",
        ] {
            assert_eq!(parse_uint(bad), None, "{bad:?}");
        }
    }
}
