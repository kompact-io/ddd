//! Routes: `/ddd/v1/` (capabilities), `/ddd/v1/b/{digest}` (blobs) and
//! `/ddd/v1/r/{author}` (refs), digests and authors as canonical base64url
//! without padding.
//!
//! [`Route::parse`] takes the path only: strip any query string first.

use core::{fmt, str::FromStr};

use ddd_core::encoding::{B64Error, b64url_decode_32, b64url_encode};
use ddd_core::{DecodeError, Digest, VerifyingKey, refs};

/// Path prefix of every route, and the capabilities route itself.
pub const BASE: &str = "/ddd/v1/";

/// A DDD route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// `/ddd/v1/`: the capabilities.
    Caps,
    /// `/ddd/v1/b/{digest}`.
    Blob(Digest),
    /// `/ddd/v1/r/{author}`.
    Ref(VerifyingKey),
}

/// Why a path is not a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteError {
    /// Not a DDD path at all (404).
    NotFound,
    /// The digest or author isn't canonical base64url of 32 bytes (400).
    Base64(B64Error),
    /// The author isn't a canonical Ed25519 key (400).
    Author(DecodeError),
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RouteError::NotFound => f.write_str("no such route"),
            RouteError::Base64(e) => write!(f, "{e}"),
            RouteError::Author(e) => write!(f, "{e}"),
        }
    }
}

impl core::error::Error for RouteError {}

impl Route {
    /// Parse a path, e.g. `/ddd/v1/b/47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU`.
    pub fn parse(path: &str) -> Result<Route, RouteError> {
        let rest = path.strip_prefix(BASE).ok_or(RouteError::NotFound)?;
        if rest.is_empty() {
            return Ok(Route::Caps);
        }
        let (kind, key) = rest.split_once('/').ok_or(RouteError::NotFound)?;
        if !matches!(kind, "b" | "r") || key.contains('/') {
            return Err(RouteError::NotFound);
        }
        let bytes = b64url_decode_32(key).map_err(RouteError::Base64)?;
        if kind == "b" {
            Ok(Route::Blob(Digest(bytes)))
        } else {
            refs::author(&bytes)
                .map(Route::Ref)
                .map_err(RouteError::Author)
        }
    }
}

/// The path, e.g. `/ddd/v1/r/{author}`.
impl fmt::Display for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Route::Caps => f.write_str(BASE),
            Route::Blob(d) => write!(f, "{BASE}b/{d}"),
            Route::Ref(a) => write!(f, "{BASE}r/{}", b64url_encode(a.as_bytes())),
        }
    }
}

impl FromStr for Route {
    type Err = RouteError;

    fn from_str(s: &str) -> Result<Route, RouteError> {
        Route::parse(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::ToString};
    use ddd_core::SigningKey;

    const D: &str = "47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU";

    #[test]
    fn base_matches_protocol() {
        assert_eq!(BASE, format!("/{}/", ddd_core::PROTOCOL));
    }

    #[test]
    fn round_trips() {
        let author = SigningKey::from_bytes(&[7; 32]).verifying_key();
        let a = b64url_encode(author.as_bytes());
        for (route, path) in [
            (Route::Caps, "/ddd/v1/".to_string()),
            (Route::Blob(Digest::of(b"")), format!("/ddd/v1/b/{D}")),
            (Route::Ref(author), format!("/ddd/v1/r/{a}")),
        ] {
            assert_eq!(route.to_string(), path);
            assert_eq!(path.parse(), Ok(route));
        }
    }

    #[test]
    fn rejects() {
        use RouteError::*;
        let b64 = Base64(B64Error);
        // y = p + 3: a point, but not its canonical encoding.
        let mut y = [0xffu8; 32];
        y[0] = 0xf0;
        y[31] = 0x7f;
        let y = b64url_encode(&y);
        for (path, err) in [
            ("".to_string(), NotFound),
            ("/ddd/v1".into(), NotFound),
            ("/ddd/v2/".into(), NotFound),
            ("ddd/v1/".into(), NotFound),
            ("/ddd/v1/b".into(), NotFound),
            ("/ddd/v1/b/".into(), b64),
            (format!("/ddd/v1/x/{D}"), NotFound),
            (format!("/ddd/v1/b/{D}/"), NotFound),
            (format!("/ddd/v1/b/0/{D}"), NotFound),
            (format!("/ddd/v1//b/{D}"), NotFound),
            (format!("/ddd/v1/b/{D}="), b64),
            (format!("/ddd/v1/r/{}", D.replace("uFU", "uFV")), b64),
            (format!("/ddd/v1/r/{y}"), Author(DecodeError::Author)),
        ] {
            assert_eq!(Route::parse(&path), Err(err), "{path:?}");
        }
    }
}
