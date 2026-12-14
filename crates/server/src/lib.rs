//! DDD HTTP service: the protocol (`docs/protocol.md`) on axum, blobs and
//! refs in redb (`db`).
//!
//! One handler serves protocol paths: [`Route::parse`] picks the route, and
//! any error becomes its status from the Errors table with a plain-text body.
//! The server runs exactly the checks the protocol lists, in its order.
//! Expired objects are `404` as soon as they expire; [`App::sweep`]
//! deletes them later.
//!
//! Successful `PUT`s answer `204 No Content` (a ref `PUT` also carries its
//! `ETag`). Anything but `GET`, `HEAD` and `PUT` on a route is `405`.
//!
//! CORS allows any origin, so the browser app can be served from elsewhere:
//! preflights (`OPTIONS`) are answered by the CORS layer, and `ETag` and
//! `Expires` are exposed to scripts.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use ddd_core::{DecodeError, Digest, REF_LEN, Ref, refs};
use ddd_dto::header::{self, HeaderError, Precondition};
use ddd_dto::{Capabilities, Error, Route};
use redb::Database;
use tower_http::cors::{Any, CorsLayer};

mod db;
use db::Db;

/// The server's Cargo package version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The full Git revision supplied at build time, or `unknown`.
pub const REVISION: &str = match option_env!("DDD_GIT_REF") {
    Some(revision) => revision,
    None => "unknown",
};

/// The current time, in Unix seconds.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The system clock.
pub fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    })
}

/// The service: storage, the limits it advertises and enforces, and a clock.
#[derive(Clone)]
pub struct App {
    db: Arc<Db>,
    caps: Arc<Capabilities>,
    now: Clock,
}

/// A failed request: its status and plain-text body.
#[derive(Debug)]
pub struct Fail(StatusCode, String);

impl From<Error> for Fail {
    fn from(e: Error) -> Fail {
        let status = StatusCode::from_u16(e.status().code()).expect("valid status");
        Fail(status, e.to_string())
    }
}

macro_rules! fail_from {
    ($($t:ty),*) => {$(
        impl From<$t> for Fail {
            fn from(e: $t) -> Fail {
                Fail::from(Error::from(e))
            }
        }
    )*};
}
fail_from!(
    ddd_dto::RouteError,
    HeaderError,
    DecodeError,
    ddd_core::VerifyError
);

/// Storage failures are `500`.
impl From<redb::Error> for Fail {
    fn from(e: redb::Error) -> Fail {
        Fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        (self.0, [(header::CONTENT_TYPE, header::TEXT)], self.1).into_response()
    }
}

type Result<T, E = Fail> = std::result::Result<T, E>;

impl App {
    /// Check the advertised limits without opening the database.
    pub fn validate_capabilities(caps: &Capabilities) -> Result<(), String> {
        if caps.max_blob_lifetime < caps.max_ref_lifetime {
            return Err(
                "the maximum blob lifetime must be at least the maximum ref lifetime".into(),
            );
        }
        Ok(())
    }

    /// A service on `db` (tables are created if missing), enforcing and
    /// advertising `caps`. Refuses a maximum blob lifetime shorter than the
    /// maximum ref lifetime.
    pub fn new(db: Database, caps: Capabilities, now: Clock) -> Result<App, String> {
        Self::validate_capabilities(&caps)?;
        Ok(App {
            db: Arc::new(Db::new(db).map_err(|e| e.to_string())?),
            caps: Arc::new(caps),
            now,
        })
    }

    /// The operational and protocol routes, behind CORS.
    pub fn router(self) -> Router {
        let name = HeaderName::from_static;
        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods([Method::GET, Method::HEAD, Method::PUT])
            .allow_headers(
                [
                    header::DDD_EXPIRE_AT,
                    header::IF_MATCH,
                    header::IF_NONE_MATCH,
                    header::CONTENT_TYPE,
                ]
                .map(name),
            )
            .expose_headers([header::ETAG, header::EXPIRES].map(name));
        Router::new()
            .route("/info", get(info))
            .fallback(handle)
            .with_state(self)
            .layer(cors)
    }

    /// Delete every blob and ref expired at `now`.
    pub fn sweep(&self, now: u64) -> Result<(), redb::Error> {
        self.db.sweep(now)
    }

    /// Sweep every `interval` seconds, forever.
    pub async fn sweeper(self, interval: u64) {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(interval.max(1)));
        loop {
            tick.tick().await;
            let app = self.clone();
            let now = (self.now)();
            match tokio::task::spawn_blocking(move || app.sweep(now)).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("sweep failed: {e}"),
                Err(e) => eprintln!("sweep failed: {e}"),
            }
        }
    }
}

/// `GET /info` returns `200` with operational metadata (not part of DDD):
/// an `application/cbor` definite-length array of two text strings
/// `[version, revision]`. `Cache-Control: no-store` keeps rollout checks fresh.
async fn info() -> impl IntoResponse {
    let body = minicbor::to_vec((VERSION, REVISION)).expect("writing to a Vec doesn't fail");
    (
        [
            (header::CONTENT_TYPE, "application/cbor"),
            ("cache-control", "no-store"),
        ],
        body,
    )
}

/// Every protocol route. axum sets `Content-Length` from the body and strips the
/// body for `HEAD`.
async fn handle(
    State(app): State<App>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Body,
) -> Result<Response> {
    let route = Route::parse(uri.path())?;
    if !matches!(method, Method::GET | Method::HEAD | Method::PUT) {
        return Ok((
            StatusCode::METHOD_NOT_ALLOWED,
            [("allow", "GET, HEAD, PUT")],
        )
            .into_response());
    }
    let put = method == Method::PUT;
    let now = (app.now)();
    match route {
        Route::Caps if put => {
            Ok((StatusCode::METHOD_NOT_ALLOWED, [("allow", "GET, HEAD")]).into_response())
        }
        Route::Caps => Ok(ok(app.caps.encode(), &[])),
        Route::Blob(digest) if put => {
            // 1. DDD-Expire-At.
            let expire_at = header_str(&headers, header::DDD_EXPIRE_AT)?.ok_or(Error::ExpireAt)?;
            let expire_at = header::parse_expire_at(expire_at)?;
            refs::check_expiry(expire_at, now, app.caps.max_blob_lifetime)
                .map_err(|_| Error::ExpireAt)?;
            // 2. Size, from Content-Length before reading, and while reading.
            let max = app.caps.max_blob_size;
            let declared = header_str(&headers, "content-length")?.and_then(|v| v.parse().ok());
            if declared.is_some_and(|n: u64| n > max) {
                Err(Error::TooLarge)?
            }
            let body = read(body, max).await?.ok_or(Error::TooLarge)?;
            // 3. Digest.
            if Digest::of(&body) != digest {
                Err(Error::Digest)?
            }
            blocking(move || Ok(app.db.put_blob(digest, expire_at, &body)?)).await?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Route::Blob(digest) => {
            let found = blocking(move || Ok(app.db.get_blob(digest, now)?)).await?;
            let (exp, body) = found.ok_or(Error::NotFound)?;
            Ok(ok(body, &[(header::EXPIRES, header::expires(exp))]))
        }
        Route::Ref(author) if put => {
            let pre = Precondition::from_headers(
                header_str(&headers, header::IF_MATCH)?,
                header_str(&headers, header::IF_NONE_MATCH)?,
            )?;
            // Exactly 184 bytes; a longer body is 400, read no further.
            let body = read(body, REF_LEN as u64).await?.ok_or(Fail(
                StatusCode::BAD_REQUEST,
                format!("malformed body: a ref is {REF_LEN} bytes, not more"),
            ))?;
            let r = Ref::decode(&body)?;
            // 1. The path's author.
            if r.author != author {
                Err(Error::Author)?
            }
            // 2. Signature, strictly; 3. expire_at.
            r.verify(now, app.caps.max_ref_lifetime)?;
            // 4. seq (a byte-identical retry succeeds); 5. preconditions.
            let etag = header::etag(r.seq);
            blocking(move || Ok(app.db.put_ref(&r, &body, pre, now)??)).await?;
            Ok((StatusCode::NO_CONTENT, [(header::ETAG, etag)]).into_response())
        }
        Route::Ref(author) => {
            let found = blocking(move || Ok(app.db.get_ref(&author, now)?)).await?;
            let (exp, seq, body) = found.ok_or(Error::NotFound)?;
            let extra = [
                (header::ETAG, header::etag(seq)),
                (header::EXPIRES, header::expires(exp)),
            ];
            Ok(ok(body, &extra))
        }
    }
}

/// A `200` with an opaque body.
fn ok(body: Vec<u8>, extra: &[(&'static str, String)]) -> Response {
    let mut headers = HeaderMap::new();
    let mut set = |name: &'static str, value: String| {
        let value = HeaderValue::try_from(value).expect("header values are ASCII");
        headers.insert(HeaderName::from_static(name), value);
    };
    set(header::CONTENT_TYPE, header::OCTET_STREAM.into());
    for (name, value) in extra {
        set(name, value.clone());
    }
    (StatusCode::OK, headers, body).into_response()
}

/// Read the whole body: `None` if it is over `limit` bytes (read no
/// further); any other failure is `400`.
async fn read(body: Body, limit: u64) -> Result<Option<Bytes>> {
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let e = match axum::body::to_bytes(body, limit).await {
        Ok(b) => return Ok(Some(b)),
        Err(e) => e.into_inner(),
    };
    if e.is::<http_body_util::LengthLimitError>() {
        Ok(None)
    } else {
        Err(Fail(
            StatusCode::BAD_REQUEST,
            format!("reading the body: {e}"),
        ))
    }
}

/// A header's value, if present; one that isn't visible ASCII is malformed.
fn header_str<'a>(headers: &'a HeaderMap, name: &'static str) -> Result<Option<&'a str>> {
    headers
        .get(name)
        .map(|v| v.to_str().map_err(|_| HeaderError(name)))
        .transpose()
        .map_err(Fail::from)
}

/// Run a storage call off the async workers.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
}

#[cfg(test)]
mod tests;
