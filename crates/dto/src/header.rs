//! Header names and values.
//!
//! Names are lowercase (HTTP names are case-insensitive), so they can be
//! passed to `http::HeaderName::from_static`. Values are parsed strictly:
//! exactly the forms the spec gives, nothing else.
//!
//! | Header | Value |
//! | --- | --- |
//! | `DDD-Expire-At` | Unix seconds, canonical decimal |
//! | `ETag`, `If-Match` | `"<seq>"`, `seq` canonical decimal |
//! | `If-None-Match` | `*` |
//! | `Expires` | HTTP-date (feature `std`) |

use alloc::{format, string::String};
use core::fmt;

use crate::parse_uint;

/// `DDD-Expire-At`: a blob's expiry, required on `PUT`.
pub const DDD_EXPIRE_AT: &str = "ddd-expire-at";
/// `ETag`: a ref's `seq`.
pub const ETAG: &str = "etag";
/// `Expires`: when a blob or ref expires.
pub const EXPIRES: &str = "expires";
/// `If-Match`: compare-and-swap on a ref's `seq`.
pub const IF_MATCH: &str = "if-match";
/// `If-None-Match`: create a ref only if none is stored.
pub const IF_NONE_MATCH: &str = "if-none-match";
/// `Content-Length`: a blob's size, on `HEAD`.
pub const CONTENT_LENGTH: &str = "content-length";
/// `Content-Type`.
pub const CONTENT_TYPE: &str = "content-type";

/// Content type of every successful body: capabilities, blobs and refs.
pub const OCTET_STREAM: &str = "application/octet-stream";
/// Content type of error bodies.
pub const TEXT: &str = "text/plain; charset=utf-8";

/// What [`HeaderError`] holds when `If-Match` and `If-None-Match` are both
/// sent.
pub const BOTH_PRECONDITIONS: &str = "if-match and if-none-match together";

/// A header's value is malformed, or a combination of headers is not
/// allowed. Holds the header name, or [`BOTH_PRECONDITIONS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderError(pub &'static str);

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "bad header: {}", self.0)
    }
}

impl core::error::Error for HeaderError {}

/// `DDD-Expire-At` value.
pub fn expire_at(unix_seconds: u64) -> String {
    format!("{unix_seconds}")
}

/// Parse a `DDD-Expire-At` value.
pub fn parse_expire_at(value: &str) -> Result<u64, HeaderError> {
    parse_uint(value).ok_or(HeaderError(DDD_EXPIRE_AT))
}

/// `ETag` (and `If-Match`) value for a ref's `seq`: `"<seq>"`.
pub fn etag(seq: u64) -> String {
    format!("\"{seq}\"")
}

/// Parse an `ETag` value: one strong tag `"<seq>"`.
pub fn parse_etag(value: &str) -> Result<u64, HeaderError> {
    parse_quoted(value).ok_or(HeaderError(ETAG))
}

fn parse_quoted(value: &str) -> Option<u64> {
    parse_uint(value.strip_prefix('"')?.strip_suffix('"')?)
}

/// A ref `PUT`'s compare-and-swap condition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precondition {
    /// `If-Match: "<seq>"`: only if the stored ref has this `seq`.
    IfMatch(u64),
    /// `If-None-Match: *`: only if no ref is stored.
    IfNoneMatch,
}

impl Precondition {
    /// From the request's `If-Match` and `If-None-Match` values. Each must
    /// be the spec's one form, and at most one may be present.
    pub fn from_headers(
        if_match: Option<&str>,
        if_none_match: Option<&str>,
    ) -> Result<Option<Precondition>, HeaderError> {
        match (if_match, if_none_match) {
            (None, None) => Ok(None),
            (Some(v), None) => parse_quoted(v)
                .map(|seq| Some(Precondition::IfMatch(seq)))
                .ok_or(HeaderError(IF_MATCH)),
            (None, Some("*")) => Ok(Some(Precondition::IfNoneMatch)),
            (None, Some(_)) => Err(HeaderError(IF_NONE_MATCH)),
            (Some(_), Some(_)) => Err(HeaderError(BOTH_PRECONDITIONS)),
        }
    }

    /// The header to send: name and value.
    pub fn header(&self) -> (&'static str, String) {
        match self {
            Precondition::IfMatch(seq) => (IF_MATCH, etag(*seq)),
            Precondition::IfNoneMatch => (IF_NONE_MATCH, "*".into()),
        }
    }

    /// Whether the condition holds, given the `seq` of the stored, unexpired
    /// ref, if any.
    pub fn holds(&self, stored_seq: Option<u64>) -> bool {
        match self {
            Precondition::IfMatch(seq) => stored_seq == Some(*seq),
            Precondition::IfNoneMatch => stored_seq.is_none(),
        }
    }
}

#[cfg(feature = "std")]
mod expires {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    /// The last second an HTTP-date can show: 9999-12-31T23:59:59Z.
    const MAX: u64 = 253_402_300_799;

    /// `Expires` value (IMF-fixdate) for Unix seconds; times after the year
    /// 9999 are shown as its last second.
    pub fn expires(unix_seconds: u64) -> String {
        httpdate::fmt_http_date(UNIX_EPOCH + Duration::from_secs(unix_seconds.min(MAX)))
    }

    /// Parse an `Expires` value (any HTTP-date form) to Unix seconds.
    pub fn parse_expires(value: &str) -> Result<u64, HeaderError> {
        httpdate::parse_http_date(value)
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .ok_or(HeaderError(EXPIRES))
    }
}

#[cfg(feature = "std")]
pub use expires::{expires, parse_expires};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expire_at_round_trips() {
        for n in [0, 1_800_000_000, u64::MAX] {
            assert_eq!(parse_expire_at(&expire_at(n)), Ok(n));
        }
        for bad in ["", "01", "-1", "1e9", " 1"] {
            assert_eq!(parse_expire_at(bad), Err(HeaderError(DDD_EXPIRE_AT)));
        }
    }

    #[test]
    fn etag_round_trips() {
        assert_eq!(etag(7), "\"7\"");
        for n in [0, 7, u64::MAX] {
            assert_eq!(parse_etag(&etag(n)), Ok(n));
        }
        for bad in ["7", "W/\"7\"", "\"07\"", "\"\"", "\"7", "\"7\", \"8\"", "*"] {
            assert_eq!(parse_etag(bad), Err(HeaderError(ETAG)), "{bad:?}");
        }
    }

    #[test]
    fn preconditions() {
        use Precondition::*;
        for p in [IfMatch(0), IfMatch(u64::MAX), IfNoneMatch] {
            let (name, value) = p.header();
            let got = match name {
                IF_MATCH => Precondition::from_headers(Some(&value), None),
                _ => Precondition::from_headers(None, Some(&value)),
            };
            assert_eq!(got, Ok(Some(p)));
        }
        assert_eq!(Precondition::from_headers(None, None), Ok(None));
        let err = |h| Err(HeaderError(h));
        assert_eq!(Precondition::from_headers(Some("*"), None), err(IF_MATCH));
        assert_eq!(
            Precondition::from_headers(Some("W/\"1\""), None),
            err(IF_MATCH)
        );
        assert_eq!(
            Precondition::from_headers(None, Some("\"1\"")),
            err(IF_NONE_MATCH)
        );
        assert_eq!(
            Precondition::from_headers(Some("\"1\""), Some("*")),
            err(BOTH_PRECONDITIONS)
        );

        assert!(IfMatch(3).holds(Some(3)));
        assert!(!IfMatch(3).holds(Some(4)));
        assert!(!IfMatch(3).holds(None));
        assert!(IfNoneMatch.holds(None));
        assert!(!IfNoneMatch.holds(Some(0)));
    }

    #[cfg(feature = "std")]
    #[test]
    fn expires_round_trips() {
        assert_eq!(expires(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(expires(1_800_000_000), "Fri, 15 Jan 2027 08:00:00 GMT");
        assert_eq!(expires(u64::MAX), "Fri, 31 Dec 9999 23:59:59 GMT");
        for n in [0, 1_800_000_000, 253_402_300_799] {
            assert_eq!(parse_expires(&expires(n)), Ok(n));
        }
        assert_eq!(parse_expires("tomorrow"), Err(HeaderError(EXPIRES)));
    }
}
