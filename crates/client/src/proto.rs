//! The sans-IO protocol client: functions that build a [`Request`] and
//! functions that read a [`Response`]. No I/O, no clock, no HTTP framework:
//! the caller sends the request however it can and passes `now` in. A read
//! that fails returns an error and nothing else.
//!
//! | Build | Read | What |
//! | --- | --- | --- |
//! | [`caps`] | [`read_caps`] | the deployment's limits |
//! | [`put_blob`] | [`read_put`] | store a blob (check it first with [`check_blob`]) |
//! | [`get_blob`] | [`read_blob`] | fetch a blob, checked against its digest |
//! | [`head_blob`] | [`read_blob_head`] | a blob's size and expiry |
//! | [`put_ref`] | [`read_put`] | store a ref (check it first with [`check_ref`]) |
//! | [`get_ref`] | [`read_ref`] | fetch a ref, verified |
//! | [`head_ref`] | [`read_ref_head`] | a ref's `seq` and expiry: cheap polling |

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use ddd_core::{DecodeError, Digest, Ref, VerifyError, VerifyingKey, refs};
use ddd_dto::caps::CapsLengthError;
use ddd_dto::header::{self, HeaderError};
use ddd_dto::{Capabilities, Precondition, Route, Status};

/// An HTTP method DDD uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// `GET`.
    Get,
    /// `HEAD`.
    Head,
    /// `PUT`.
    Put,
}

impl Method {
    /// The method's name, e.g. `"GET"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Put => "PUT",
        }
    }
}

/// A request to send. `path` starts with `/ddd/v1/`: append it to the
/// server's base URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The method.
    pub method: Method,
    /// The path, e.g. `/ddd/v1/b/{digest}`.
    pub path: String,
    /// Header names (lowercase) and values.
    pub headers: Vec<(&'static str, String)>,
    /// The body; empty for `GET` and `HEAD`.
    pub body: Vec<u8>,
}

/// A response received.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// Header names (any case) and values.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl Response {
    /// The first value of a header, matched case-insensitively.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Why a response was refused, or a write would be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The server answered with an error status; `message` is its body.
    Status {
        /// The status code.
        code: u16,
        /// The error body, for people.
        message: String,
    },
    /// The request would be refused by a server with these capabilities
    /// (checked before sending; the server would answer the same status).
    Refused(ddd_dto::Error),
    /// A response header is missing or malformed.
    Header(HeaderError),
    /// The capabilities aren't 24 bytes.
    Caps(CapsLengthError),
    /// A ref isn't 184 bytes, or its author isn't canonical.
    Decode(DecodeError),
    /// A blob doesn't match the digest it was fetched by.
    Digest,
    /// A ref isn't the author's it was fetched by.
    Author,
    /// A ref fails verification.
    Ref(VerifyError),
    /// A ref's `ETag` and its `seq` disagree.
    ETag {
        /// The `ETag`'s `seq`.
        etag: u64,
        /// The body's `seq`.
        seq: u64,
    },
}

impl Error {
    /// The DDD status, for [`Error::Status`] and [`Error::Refused`].
    pub fn status(&self) -> Option<Status> {
        match self {
            Error::Status { code, .. } => Status::from_code(*code),
            Error::Refused(e) => Some(e.status()),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Status { code, message } => write!(f, "server: {code} {message}"),
            Error::Refused(e) => write!(f, "refused before sending ({}): {e}", e.status().code()),
            Error::Header(e) => write!(f, "response: {e}"),
            Error::Caps(e) => write!(f, "response: {e}"),
            Error::Decode(e) => write!(f, "response: {e}"),
            Error::Digest => f.write_str("response: blob doesn't match its digest"),
            Error::Author => f.write_str("response: ref isn't by the author asked for"),
            Error::Ref(e) => write!(f, "response: ref: {e}"),
            Error::ETag { etag, seq } => write!(f, "response: etag {etag} but seq {seq}"),
        }
    }
}

impl core::error::Error for Error {}

fn request(method: Method, route: Route) -> Request {
    Request {
        method,
        path: route.to_string(),
        headers: Vec::new(),
        body: Vec::new(),
    }
}

/// `Ok` on 2xx, else [`Error::Status`].
fn success(resp: &Response) -> Result<(), Error> {
    if (200..300).contains(&resp.status) {
        Ok(())
    } else {
        Err(Error::Status {
            code: resp.status,
            message: String::from_utf8_lossy(&resp.body).into_owned(),
        })
    }
}

/// `Ok(false)` on 404, `Ok(true)` on 2xx.
fn found(resp: &Response) -> Result<bool, Error> {
    if resp.status == Status::NotFound.code() {
        return Ok(false);
    }
    success(resp).map(|()| true)
}

#[cfg(feature = "std")]
fn expires(resp: &Response) -> Result<Option<u64>, Error> {
    resp.header(header::EXPIRES)
        .map(header::parse_expires)
        .transpose()
        .map_err(Error::Header)
}

/// `GET /ddd/v1/`.
pub fn caps() -> Request {
    request(Method::Get, Route::Caps)
}

/// Read the capabilities.
pub fn read_caps(resp: &Response) -> Result<Capabilities, Error> {
    success(resp)?;
    Capabilities::decode(&resp.body).map_err(Error::Caps)
}

/// Check a blob `PUT` against the server's limits, as the server will:
/// `now < expire_at <= now + max` ([`ddd_dto::Error::ExpireAt`]), then
/// size ([`ddd_dto::Error::TooLarge`]).
pub fn check_blob(caps: &Capabilities, size: usize, expire_at: u64, now: u64) -> Result<(), Error> {
    refs::check_expiry(expire_at, now, caps.max_blob_lifetime)
        .map_err(|_| Error::Refused(ddd_dto::Error::ExpireAt))?;
    if size as u64 > caps.max_blob_size {
        return Err(Error::Refused(ddd_dto::Error::TooLarge));
    }
    Ok(())
}

/// `PUT /ddd/v1/b/{digest}` with `DDD-Expire-At`.
pub fn put_blob(body: Vec<u8>, expire_at: u64) -> Request {
    let route = Route::Blob(Digest::of(&body));
    Request {
        headers: alloc::vec![
            (header::DDD_EXPIRE_AT, header::expire_at(expire_at)),
            (header::CONTENT_TYPE, header::OCTET_STREAM.into()),
        ],
        body,
        ..request(Method::Put, route)
    }
}

/// Read the answer to a blob or ref `PUT`. A ref `PUT` fails with status
/// 409 if `seq` isn't higher than the stored ref's, 412 if the precondition
/// failed.
pub fn read_put(resp: &Response) -> Result<(), Error> {
    success(resp)
}

/// `GET /ddd/v1/b/{digest}`.
pub fn get_blob(digest: &Digest) -> Request {
    request(Method::Get, Route::Blob(*digest))
}

/// Read a blob: `None` if absent or expired; checked against `digest`.
pub fn read_blob<'a>(resp: &'a Response, digest: &Digest) -> Result<Option<&'a [u8]>, Error> {
    if !found(resp)? {
        return Ok(None);
    }
    if Digest::of(&resp.body) != *digest {
        return Err(Error::Digest);
    }
    Ok(Some(&resp.body))
}

/// `HEAD /ddd/v1/b/{digest}`.
pub fn head_blob(digest: &Digest) -> Request {
    request(Method::Head, Route::Blob(*digest))
}

/// What a blob `HEAD` tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlobHead {
    /// `Content-Length`: the blob's size in bytes.
    pub size: u64,
    /// `Expires`, in Unix seconds, if sent. Feature `std`.
    #[cfg(feature = "std")]
    pub expires: Option<u64>,
}

/// Read a blob `HEAD`: `None` if absent or expired.
pub fn read_blob_head(resp: &Response) -> Result<Option<BlobHead>, Error> {
    if !found(resp)? {
        return Ok(None);
    }
    let size = resp
        .header(header::CONTENT_LENGTH)
        .and_then(|v| v.parse().ok())
        .ok_or(Error::Header(HeaderError(header::CONTENT_LENGTH)))?;
    Ok(Some(BlobHead {
        size,
        #[cfg(feature = "std")]
        expires: expires(resp)?,
    }))
}

/// Check a ref `PUT` against the server's limits, as the server will:
/// `now < expire_at <= now + max`.
pub fn check_ref(caps: &Capabilities, r: &Ref, now: u64) -> Result<(), Error> {
    r.check_expiry(now, caps.max_ref_lifetime)
        .map_err(|e| Error::Refused(ddd_dto::Error::Ref(e)))
}

/// `PUT /ddd/v1/r/{author}`, with an optional compare-and-swap condition.
pub fn put_ref(r: &Ref, precondition: Option<Precondition>) -> Request {
    let mut headers = alloc::vec![(header::CONTENT_TYPE, header::OCTET_STREAM.into())];
    headers.extend(precondition.map(|p| p.header()));
    Request {
        headers,
        body: r.encode().to_vec(),
        ..request(Method::Put, Route::Ref(r.author))
    }
}

/// `GET /ddd/v1/r/{author}`.
pub fn get_ref(author: &VerifyingKey) -> Request {
    request(Method::Get, Route::Ref(*author))
}

/// Read a ref: `None` if absent or expired. It must be `author`'s, and
/// verify at `now` with the maximum ref lifetime (from the capabilities);
/// an `ETag`, if sent, must match its `seq`.
pub fn read_ref(
    resp: &Response,
    author: &VerifyingKey,
    now: u64,
    max_lifetime: u64,
) -> Result<Option<Ref>, Error> {
    if !found(resp)? {
        return Ok(None);
    }
    let r = Ref::decode(&resp.body).map_err(Error::Decode)?;
    if r.author != *author {
        return Err(Error::Author);
    }
    r.verify(now, max_lifetime).map_err(Error::Ref)?;
    if let Some(etag) = resp.header(header::ETAG) {
        let etag = header::parse_etag(etag).map_err(Error::Header)?;
        if etag != r.seq {
            return Err(Error::ETag { etag, seq: r.seq });
        }
    }
    Ok(Some(r))
}

/// `HEAD /ddd/v1/r/{author}`.
pub fn head_ref(author: &VerifyingKey) -> Request {
    request(Method::Head, Route::Ref(*author))
}

/// What a ref `HEAD` tells. Unverified: only the ref's signature binds the
/// `seq`, so act on it only to decide whether to `GET`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefHead {
    /// `ETag`: the stored ref's `seq`.
    pub seq: u64,
    /// `Expires`, in Unix seconds, if sent. Feature `std`.
    #[cfg(feature = "std")]
    pub expires: Option<u64>,
}

/// Read a ref `HEAD`: `None` if absent or expired.
pub fn read_ref_head(resp: &Response) -> Result<Option<RefHead>, Error> {
    if !found(resp)? {
        return Ok(None);
    }
    let seq = resp
        .header(header::ETAG)
        .ok_or(HeaderError(header::ETAG))
        .and_then(header::parse_etag)
        .map_err(Error::Header)?;
    Ok(Some(RefHead {
        seq,
        #[cfg(feature = "std")]
        expires: expires(resp)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddd_core::{PAYLOAD_LEN, RefSigned, SigningKey};

    const NOW: u64 = 1_800_000_000;

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[7; 32])
    }

    fn r(seq: u64) -> Ref {
        let s = RefSigned {
            seq,
            expire_at: NOW + 100,
            payload: [1; PAYLOAD_LEN],
        };
        s.sign(&key())
    }

    fn resp(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Response {
        Response {
            status,
            headers: (headers.iter())
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
            body: body.to_vec(),
        }
    }

    #[test]
    fn requests() {
        let a = key().verifying_key();
        let d = Digest::of(b"x");
        assert_eq!(caps().path, "/ddd/v1/");
        let p = put_blob(b"x".to_vec(), NOW);
        assert_eq!(
            (p.method, p.path, p.body),
            (Method::Put, Route::Blob(d).to_string(), b"x".to_vec())
        );
        assert!(
            p.headers
                .contains(&(header::DDD_EXPIRE_AT, NOW.to_string()))
        );
        assert_eq!(head_blob(&d).method, Method::Head);
        let p = put_ref(&r(3), Some(Precondition::IfMatch(2)));
        assert_eq!(p.path, Route::Ref(a).to_string());
        assert_eq!(p.body, r(3).encode());
        assert!(p.headers.contains(&(header::IF_MATCH, "\"2\"".into())));
        assert_eq!(get_ref(&a).path, p.path);
    }

    #[test]
    fn reads() {
        let a = key().verifying_key();
        let body = r(3).encode();
        // Absent, found, and an error status.
        assert_eq!(read_ref(&resp(404, &[], b""), &a, NOW, 100), Ok(None));
        let ok = resp(200, &[("ETag", "\"3\"")], &body);
        assert_eq!(read_ref(&ok, &a, NOW, 100), Ok(Some(r(3))));
        let err = read_ref(&resp(500, &[], b"boom"), &a, NOW, 100).unwrap_err();
        assert_eq!(err.status(), None);
        // Another author's ref, a forged one, an expired one, a wrong ETag.
        let other = SigningKey::from_bytes(&[8; 32]).verifying_key();
        assert_eq!(read_ref(&ok, &other, NOW, 100), Err(Error::Author));
        let mut forged = body;
        forged[40] ^= 1;
        let forged = resp(200, &[], &forged);
        assert_eq!(
            read_ref(&forged, &a, NOW, 100),
            Err(Error::Ref(VerifyError::Signature))
        );
        assert_eq!(
            read_ref(&ok, &a, NOW + 100, 100),
            Err(Error::Ref(VerifyError::Expired))
        );
        let wrong = resp(200, &[("etag", "\"4\"")], &body);
        assert_eq!(
            read_ref(&wrong, &a, NOW, 100),
            Err(Error::ETag { etag: 4, seq: 3 })
        );
        assert_eq!(
            read_ref(&resp(200, &[], &body[1..]), &a, NOW, 100),
            Err(Error::Decode(DecodeError::Length(183)))
        );
        // Heads.
        assert_eq!(read_ref_head(&ok).unwrap().unwrap().seq, 3);
        assert_eq!(
            read_ref_head(&resp(200, &[], b"")),
            Err(Error::Header(HeaderError(header::ETAG)))
        );
        let head = read_blob_head(&resp(200, &[("Content-Length", "7")], b"")).unwrap();
        assert_eq!(head.unwrap().size, 7);
        // Blobs.
        let d = Digest::of(b"x");
        assert_eq!(read_blob(&resp(200, &[], b"x"), &d), Ok(Some(&b"x"[..])));
        assert_eq!(read_blob(&resp(200, &[], b"y"), &d), Err(Error::Digest));
        // Capabilities.
        let c = Capabilities::default();
        assert_eq!(read_caps(&resp(200, &[], &c.encode())), Ok(c));
        assert_eq!(
            read_caps(&resp(200, &[], b"")),
            Err(Error::Caps(CapsLengthError(0)))
        );
    }

    #[test]
    fn checks() {
        let c = Capabilities {
            max_blob_size: 10,
            max_blob_lifetime: 200,
            max_ref_lifetime: 100,
        };
        assert_eq!(check_blob(&c, 10, NOW + 200, NOW), Ok(()));
        let refused = |e| Err(Error::Refused(e));
        assert_eq!(
            check_blob(&c, 11, NOW + 1, NOW),
            refused(ddd_dto::Error::TooLarge)
        );
        assert_eq!(
            check_blob(&c, 1, NOW, NOW),
            refused(ddd_dto::Error::ExpireAt)
        );
        assert_eq!(
            check_blob(&c, 1, NOW + 201, NOW),
            refused(ddd_dto::Error::ExpireAt)
        );
        assert_eq!(check_ref(&c, &r(1), NOW), Ok(()));
        let e = check_ref(&c, &r(1), NOW - 1).unwrap_err();
        assert_eq!(
            e,
            Error::Refused(ddd_dto::Error::Ref(VerifyError::TooFarAhead))
        );
        assert_eq!(e.status(), Some(Status::BadRequest));
    }
}
