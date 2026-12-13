//! Error statuses and bodies, from the protocol's Errors table.
//!
//! A server answers an [`Error`] with its [`Error::status`] and its
//! `Display` text as a `text/plain` body ([`crate::header::TEXT`]). The
//! body is for people; clients act on the [`Status`] alone.

use core::fmt;

use ddd_core::{DecodeError, VerifyError};

use crate::header::HeaderError;
use crate::route::RouteError;

/// An error status DDD uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// 400: malformed body, bad digest, author, signature or expiry.
    BadRequest,
    /// 404: absent or expired.
    NotFound,
    /// 409: `seq` not higher than stored (and the body differs).
    Conflict,
    /// 412: `If-Match` or `If-None-Match` not satisfied.
    PreconditionFailed,
    /// 413: blob over the size limit.
    PayloadTooLarge,
}

impl Status {
    /// The HTTP status code.
    pub const fn code(self) -> u16 {
        match self {
            Status::BadRequest => 400,
            Status::NotFound => 404,
            Status::Conflict => 409,
            Status::PreconditionFailed => 412,
            Status::PayloadTooLarge => 413,
        }
    }

    /// The status for a code, if DDD uses it. `None` for any code outside
    /// the Errors table: a client treats that as a generic failure.
    pub const fn from_code(code: u16) -> Option<Status> {
        Some(match code {
            400 => Status::BadRequest,
            404 => Status::NotFound,
            409 => Status::Conflict,
            412 => Status::PreconditionFailed,
            413 => Status::PayloadTooLarge,
            _ => return None,
        })
    }
}

/// Why a request failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// The path isn't a route (404), or has a malformed digest or author
    /// (400).
    Route(RouteError),
    /// A header is malformed (400).
    Header(HeaderError),
    /// The body isn't a ref (400).
    Body(DecodeError),
    /// The blob doesn't hash to the digest in the path (400).
    Digest,
    /// The ref's author isn't the one in the path (400).
    Author,
    /// A blob's `DDD-Expire-At` is missing, past or beyond the maximum
    /// blob lifetime (400).
    ExpireAt,
    /// A ref's signature or `expire_at` failed (400).
    Ref(VerifyError),
    /// Absent or expired (404).
    NotFound,
    /// The ref's `seq` is not higher than the stored one, and the body
    /// differs (409).
    Seq,
    /// `If-Match` or `If-None-Match` not satisfied (412).
    Precondition,
    /// The blob is over the size limit (413).
    TooLarge,
}

impl Error {
    /// The status to answer with.
    pub const fn status(&self) -> Status {
        match self {
            Error::Route(RouteError::NotFound) | Error::NotFound => Status::NotFound,
            Error::Route(_)
            | Error::Header(_)
            | Error::Body(_)
            | Error::Digest
            | Error::Author
            | Error::ExpireAt
            | Error::Ref(_) => Status::BadRequest,
            Error::Seq => Status::Conflict,
            Error::Precondition => Status::PreconditionFailed,
            Error::TooLarge => Status::PayloadTooLarge,
        }
    }
}

/// The response body.
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Route(e) => write!(f, "{e}"),
            Error::Header(e) => write!(f, "{e}"),
            Error::Body(e) => write!(f, "malformed body: {e}"),
            Error::Digest => f.write_str("body doesn't match the digest"),
            Error::Author => f.write_str("the ref's author isn't the one in the path"),
            Error::ExpireAt => f.write_str("ddd-expire-at missing, past or beyond the maximum"),
            Error::Ref(e) => write!(f, "{e}"),
            Error::NotFound => f.write_str("not found"),
            Error::Seq => f.write_str("seq is not higher than the stored ref's"),
            Error::Precondition => f.write_str("precondition failed"),
            Error::TooLarge => f.write_str("over the size limit"),
        }
    }
}

impl core::error::Error for Error {}

macro_rules! from {
    ($($t:ty => $v:ident),*) => {$(
        impl From<$t> for Error {
            fn from(e: $t) -> Self {
                Error::$v(e)
            }
        }
    )*};
}

from!(RouteError => Route, HeaderError => Header, DecodeError => Body, VerifyError => Ref);

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use ddd_core::encoding::B64Error;

    #[test]
    fn statuses() {
        for (err, code) in [
            (Error::Route(RouteError::NotFound), 404),
            (Error::Route(RouteError::Base64(B64Error)), 400),
            (Error::Route(RouteError::Author(DecodeError::Author)), 400),
            (Error::Header(HeaderError("etag")), 400),
            (Error::Body(DecodeError::Length(1)), 400),
            (Error::Digest, 400),
            (Error::Author, 400),
            (Error::ExpireAt, 400),
            (Error::Ref(VerifyError::Signature), 400),
            (Error::Ref(VerifyError::TooFarAhead), 400),
            (Error::NotFound, 404),
            (Error::Seq, 409),
            (Error::Precondition, 412),
            (Error::TooLarge, 413),
        ] {
            let status = err.status();
            assert_eq!(status.code(), code);
            assert_eq!(Status::from_code(code), Some(status));
            assert!(!err.to_string().is_empty());
        }
        assert_eq!(Status::from_code(200), None);
    }
}
