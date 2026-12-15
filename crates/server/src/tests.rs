//! The service in memory: build info, protocol checks and errors.

use std::sync::atomic::{AtomicU64, Ordering};

use axum::http::Request;
use ddd_core::{PAYLOAD_LEN, RefSigned, Signature, SigningKey};
use redb::backends::InMemoryBackend;
use tower::ServiceExt;

use super::*;

const NOW: u64 = 1_800_000_000;
const LIFE: u64 = 3600;

struct T {
    app: App,
    clock: Arc<AtomicU64>,
}

struct Res {
    status: u16,
    headers: HeaderMap,
    body: Bytes,
}

impl Res {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|v| v.to_str().unwrap())
    }
}

fn caps() -> Capabilities {
    Capabilities {
        max_blob_size: 100,
        max_blob_lifetime: 2 * LIFE,
        max_ref_lifetime: LIFE,
    }
}

fn db() -> Database {
    Database::builder()
        .create_with_backend(InMemoryBackend::new())
        .unwrap()
}

fn t() -> T {
    let clock = Arc::new(AtomicU64::new(NOW));
    let c = clock.clone();
    let app = App::new(db(), caps(), Arc::new(move || c.load(Ordering::SeqCst))).unwrap();
    T { app, clock }
}

impl T {
    async fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Res {
        let mut req = Request::builder().method(method).uri(path);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let req = req.body(Body::from(body.to_vec())).unwrap();
        let res = self.app.clone().router().oneshot(req).await.unwrap();
        let (parts, body) = res.into_parts();
        Res {
            status: parts.status.as_u16(),
            headers: parts.headers,
            body: axum::body::to_bytes(body, usize::MAX).await.unwrap(),
        }
    }

    fn set_now(&self, now: u64) {
        self.clock.store(now, Ordering::SeqCst);
    }

    async fn put_blob(&self, body: &[u8], expire_at: u64) -> Res {
        let exp = expire_at.to_string();
        let path = blob_path(body);
        (self.send("PUT", &path, &[(header::DDD_EXPIRE_AT, &exp)], body)).await
    }

    async fn put_ref(&self, r: &Ref, headers: &[(&str, &str)]) -> Res {
        self.send("PUT", &ref_path(r), headers, &r.encode()).await
    }
}

fn blob_path(body: &[u8]) -> String {
    Route::Blob(Digest::of(body)).to_string()
}

fn ref_path(r: &Ref) -> String {
    Route::Ref(r.author).to_string()
}

fn signed(seq: u64, expire_at: u64, fill: u8) -> Ref {
    let payload = [fill; PAYLOAD_LEN];
    let s = RefSigned {
        seq,
        expire_at,
        payload,
    };
    s.sign(&SigningKey::from_bytes(&[7; 32]))
}

fn ref_at(seq: u64) -> Ref {
    signed(seq, NOW + LIFE, seq as u8)
}

#[tokio::test]
async fn caps_and_routes() {
    let t = t();
    let res = t.send("GET", "/ddd/v1/", &[], b"").await;
    assert_eq!(res.status, 200);
    assert_eq!(res.header("content-type"), Some(header::OCTET_STREAM));
    assert_eq!(Capabilities::decode(&res.body), Ok(caps()));

    let d = Digest::of(b"");
    let r = ref_path(&ref_at(1));
    for (method, path, status) in [
        ("GET", "/nope".to_string(), 404),
        ("GET", "/ddd/v1/info".into(), 404),
        ("GET", "/ddd/v1/b".into(), 404),
        ("GET", format!("/ddd/v1/b/0/{d}"), 404),
        ("GET", format!("/ddd/v1/b/{d}x"), 400),
        ("GET", format!("/ddd/v1/r/{d}x"), 400),
        ("POST", format!("/ddd/v1/b/{d}"), 405),
        ("DELETE", r, 405),
        ("PUT", "/ddd/v1/".into(), 405),
    ] {
        let res = t.send(method, &path, &[], b"").await;
        assert_eq!(res.status, status, "{method} {path}");
        if status != 405 {
            assert_eq!(res.header("content-type"), Some(header::TEXT));
        }
    }
}

#[tokio::test]
async fn build_info() {
    let origin = ("origin", "https://app.example");
    let res = t().send("GET", "/info", &[origin], b"").await;
    assert_eq!(res.status, 200);
    assert_eq!(res.header("content-type"), Some("application/cbor"));
    assert_eq!(res.header("cache-control"), Some("no-store"));
    assert_eq!(res.header("access-control-allow-origin"), Some("*"));
    let mut cbor = minicbor::Decoder::new(&res.body);
    assert_eq!(cbor.array().unwrap(), Some(2));
    assert_eq!(cbor.str().unwrap(), env!("CARGO_PKG_VERSION"));
    assert_eq!(
        cbor.str().unwrap(),
        option_env!("DDD_GIT_REF").unwrap_or("unknown")
    );
    assert_eq!(cbor.position(), res.body.len());
}

#[test]
fn blob_lifetime_at_least_ref_lifetime() {
    let caps = |b, r| Capabilities {
        max_blob_size: 1,
        max_blob_lifetime: b,
        max_ref_lifetime: r,
    };
    assert!(App::new(db(), caps(1, 2), system_clock()).is_err());
    assert!(App::new(db(), caps(2, 2), system_clock()).is_ok());
}

#[tokio::test]
async fn blobs() {
    let t = t();
    let body = b"hello";
    let path = blob_path(body);
    assert_eq!(t.send("GET", &path, &[], b"").await.status, 404);
    assert_eq!(t.put_blob(body, NOW + 10).await.status, 204);

    for method in ["GET", "HEAD"] {
        let res = t.send(method, &path, &[], b"").await;
        assert_eq!(res.status, 200);
        assert_eq!(res.header("content-type"), Some(header::OCTET_STREAM));
        assert_eq!(res.header("content-length"), Some("5"));
        assert_eq!(res.header("expires"), Some(&*header::expires(NOW + 10)));
        let want: &[u8] = if method == "GET" { body } else { b"" };
        assert_eq!(&res.body[..], want);
    }

    // Re-PUT keeps the later expiry, either way round.
    assert_eq!(t.put_blob(body, NOW + 20).await.status, 204);
    assert_eq!(t.put_blob(body, NOW + 5).await.status, 204);
    let res = t.send("HEAD", &path, &[], b"").await;
    assert_eq!(res.header("expires"), Some(&*header::expires(NOW + 20)));

    // The largest blob fits, one byte more doesn't.
    assert_eq!(t.put_blob(&[1; 100], NOW + 1).await.status, 204);
    assert_eq!(t.put_blob(&[1; 101], NOW + 1).await.status, 413);
}

#[tokio::test]
async fn blob_checks_in_order() {
    let t = t();
    let body = b"hello";
    let path = blob_path(body);
    let exp = |n: u64| n.to_string();
    // 1. DDD-Expire-At missing, malformed, past, now, beyond the maximum.
    assert_eq!(t.send("PUT", &path, &[], body).await.status, 400);
    let res = (t.send("PUT", &path, &[(header::DDD_EXPIRE_AT, "01")], body)).await;
    assert_eq!(res.status, 400);
    for e in [NOW - 1, NOW, NOW + 2 * LIFE + 1] {
        assert_eq!(t.put_blob(body, e).await.status, 400, "{e}");
    }
    // ... before the size: a bad expiry on an oversized blob is 400.
    let big = [1; 101];
    let res = t.send("PUT", &blob_path(&big), &[], &big).await;
    assert_eq!(res.status, 400);
    // 2. The size before the digest: oversized and the wrong digest is 413.
    let e = exp(NOW + 1);
    let res = (t.send("PUT", &path, &[(header::DDD_EXPIRE_AT, &e)], &big)).await;
    assert_eq!(res.status, 413);
    // 3. The digest.
    let res = (t.send("PUT", &path, &[(header::DDD_EXPIRE_AT, &e)], b"other")).await;
    assert_eq!(res.status, 400);
    assert_eq!(t.put_blob(body, NOW + 2 * LIFE).await.status, 204);
}

#[tokio::test]
async fn blob_expiry_and_sweep() {
    let t = t();
    let path = blob_path(b"x");
    t.put_blob(b"x", NOW + 10).await;
    t.set_now(NOW + 9);
    assert_eq!(t.send("GET", &path, &[], b"").await.status, 200);
    // Expired: 404 before any sweep.
    t.set_now(NOW + 10);
    assert_eq!(t.send("GET", &path, &[], b"").await.status, 404);
    assert_eq!(t.send("HEAD", &path, &[], b"").await.status, 404);
    // A sweep at an earlier time keeps it; one at its expiry deletes it.
    t.app.sweep(NOW + 9).unwrap();
    t.set_now(NOW);
    assert_eq!(t.send("GET", &path, &[], b"").await.status, 200);
    t.app.sweep(NOW + 10).unwrap();
    assert_eq!(t.send("GET", &path, &[], b"").await.status, 404);
}

#[tokio::test]
async fn refs() {
    let t = t();
    let r = ref_at(1);
    let path = ref_path(&r);
    assert_eq!(t.send("GET", &path, &[], b"").await.status, 404);
    let res = t.put_ref(&r, &[]).await;
    assert_eq!(res.status, 204);
    assert_eq!(res.header("etag"), Some("\"1\""));

    for method in ["GET", "HEAD"] {
        let res = t.send(method, &path, &[], b"").await;
        assert_eq!(res.status, 200);
        assert_eq!(res.header("content-type"), Some(header::OCTET_STREAM));
        assert_eq!(res.header("etag"), Some("\"1\""));
        assert_eq!(res.header("expires"), Some(&*header::expires(NOW + LIFE)));
        assert_eq!(res.header("content-length"), Some("184"));
        let want: &[u8] = if method == "GET" { &r.encode() } else { b"" };
        assert_eq!(&res.body[..], want);
    }

    // A higher seq replaces it, even with an earlier expiry.
    let next = signed(5, NOW + 1, 0);
    assert_eq!(t.put_ref(&next, &[]).await.status, 204);
    let res = t.send("GET", &path, &[], b"").await;
    assert_eq!(&res.body[..], next.encode());
}

#[tokio::test]
async fn ref_checks_in_order() {
    let t = t();
    let r = ref_at(1);
    let path = ref_path(&r);
    // Not 184 bytes, however far over.
    let b = r.encode();
    for body in [&b[1..], &[&b[..], &[0]].concat(), &[0; 10_000], b""] {
        assert_eq!(t.send("PUT", &path, &[], body).await.status, 400);
    }
    // 1. The path's author: another key's path.
    let other = SigningKey::from_bytes(&[9; 32]).verifying_key();
    let res = (t.send("PUT", &Route::Ref(other).to_string(), &[], &b)).await;
    assert_eq!(res.status, 400);
    // 2. The signature: a field changed after signing; an expired forgery
    // fails the signature first (and so does any forgery whatever its seq).
    let forged = Ref { seq: 2, ..r };
    assert_eq!(t.put_ref(&forged, &[]).await.status, 400);
    let mut s = r.sig.to_bytes();
    s[0] ^= 1;
    let forged = Ref {
        sig: Signature::from_bytes(&s),
        ..r
    };
    assert_eq!(t.put_ref(&forged, &[]).await.status, 400);
    // 3. expire_at: past, now, beyond the maximum; the maximum is fine.
    for exp in [NOW - 1, NOW, NOW + LIFE + 1] {
        assert_eq!(
            t.put_ref(&signed(1, exp, 0), &[]).await.status,
            400,
            "{exp}"
        );
    }
    assert_eq!(t.put_ref(&signed(1, NOW + LIFE, 0), &[]).await.status, 204);
    // Bad precondition headers.
    for h in [
        [(header::IF_MATCH, "1")].as_slice(),
        &[(header::IF_MATCH, "*")],
        &[(header::IF_NONE_MATCH, "\"1\"")],
        &[(header::IF_MATCH, "\"1\""), (header::IF_NONE_MATCH, "*")],
    ] {
        assert_eq!(t.put_ref(&ref_at(2), h).await.status, 400, "{h:?}");
    }
}

#[tokio::test]
async fn ref_seq_and_retries() {
    let t = t();
    assert_eq!(t.put_ref(&ref_at(5), &[]).await.status, 204);
    // 4. Lower seq, and the same seq with a different body.
    assert_eq!(t.put_ref(&ref_at(4), &[]).await.status, 409);
    assert_eq!(t.put_ref(&signed(5, NOW + LIFE, 0), &[]).await.status, 409);
    // Both seq and If-Match fail: seq is checked first.
    let stale = [(header::IF_MATCH, "\"3\"")];
    assert_eq!(t.put_ref(&ref_at(4), &stale).await.status, 409);
    // A byte-identical retry succeeds, even with stale preconditions.
    for h in [&[][..], &stale, &[(header::IF_NONE_MATCH, "*")]] {
        assert_eq!(t.put_ref(&ref_at(5), h).await.status, 204);
    }
}

#[tokio::test]
async fn ref_preconditions() {
    let t = t();
    let if_match = |s: &'static str| [(header::IF_MATCH, s)];
    let none = [(header::IF_NONE_MATCH, "*")];
    // 5. Nothing stored: If-Match fails, If-None-Match holds.
    assert_eq!(t.put_ref(&ref_at(1), &if_match("\"0\"")).await.status, 412);
    assert_eq!(t.put_ref(&ref_at(1), &none).await.status, 204);
    // Stored seq 1.
    assert_eq!(t.put_ref(&ref_at(2), &none).await.status, 412);
    assert_eq!(t.put_ref(&ref_at(2), &if_match("\"0\"")).await.status, 412);
    assert_eq!(t.put_ref(&ref_at(2), &if_match("\"1\"")).await.status, 204);
    assert_eq!(t.put_ref(&ref_at(3), &if_match("\"1\"")).await.status, 412);
}

#[tokio::test]
async fn ref_expiry_and_sweep() {
    let t = t();
    let r = signed(5, NOW + 10, 0);
    let path = ref_path(&r);
    assert_eq!(t.put_ref(&r, &[]).await.status, 204);
    // Expired: 404 before any sweep, and absent for writes: If-Match on
    // its seq fails, a lower seq with If-None-Match succeeds.
    t.set_now(NOW + 10);
    assert_eq!(t.send("GET", &path, &[], b"").await.status, 404);
    assert_eq!(t.send("HEAD", &path, &[], b"").await.status, 404);
    let next = signed(6, NOW + 20, 0);
    let res = t.put_ref(&next, &[(header::IF_MATCH, "\"5\"")]).await;
    assert_eq!(res.status, 412);
    // The expired ref itself can't come back.
    assert_eq!(t.put_ref(&r, &[]).await.status, 400);
    let low = signed(1, NOW + 20, 0);
    let res = t.put_ref(&low, &[(header::IF_NONE_MATCH, "*")]).await;
    assert_eq!(res.status, 204);
    assert_eq!(t.send("GET", &path, &[], b"").await.body, low.encode()[..]);
    // Swept at its expiry.
    t.app.sweep(NOW + 20).unwrap();
    t.set_now(NOW);
    assert_eq!(t.send("GET", &path, &[], b"").await.status, 404);
}

#[tokio::test]
async fn sweep_keeps_a_replaced_ref() {
    let t = t();
    let old = signed(1, NOW + 10, 0);
    let new = signed(2, NOW + 20, 0);
    assert_eq!(t.put_ref(&old, &[]).await.status, 204);
    assert_eq!(t.put_ref(&new, &[]).await.status, 204);
    // The sweep at the old ref's expiry leaves the replacement.
    t.app.sweep(NOW + 10).unwrap();
    t.set_now(NOW + 15);
    let res = t.send("GET", &ref_path(&new), &[], b"").await;
    assert_eq!(res.status, 200);
    assert_eq!(res.body, new.encode()[..]);
}

/// A header's comma-separated values, lowercased and sorted.
fn list(res: &Res, name: &str) -> Vec<String> {
    let mut v: Vec<String> = (res.header(name).unwrap().split(','))
        .map(|s| s.trim().to_lowercase())
        .collect();
    v.sort();
    v
}

#[tokio::test]
async fn cors() {
    let t = t();
    let r = ref_at(1);
    let origin = ("origin", "https://app.example");
    let preflight = [
        origin,
        ("access-control-request-method", "PUT"),
        // `pay4put`: a custom transport's header, not one of ddd's own.
        (
            "access-control-request-headers",
            "content-type,if-match,pay4put",
        ),
    ];
    let res = t.send("OPTIONS", &ref_path(&r), &preflight, b"").await;
    assert_eq!(res.status, 200);
    assert_eq!(res.header("access-control-allow-origin"), Some("*"));
    assert_eq!(
        list(&res, "access-control-allow-methods"),
        ["get", "head", "put"]
    );
    // The preflight echoes back whatever headers the browser asked for.
    assert_eq!(
        list(&res, "access-control-allow-headers"),
        ["content-type", "if-match", "pay4put"]
    );
    assert_eq!(res.header("access-control-max-age"), Some("86400"));
    // Actual responses expose ETag and Expires.
    t.put_ref(&r, &[]).await;
    let res = t.send("HEAD", &ref_path(&r), &[origin], b"").await;
    assert_eq!(res.header("access-control-allow-origin"), Some("*"));
    assert_eq!(
        list(&res, "access-control-expose-headers"),
        ["etag", "expires"]
    );
}
