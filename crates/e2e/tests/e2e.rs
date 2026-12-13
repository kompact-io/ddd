//! `ddd-server` on a local port, driven through `ddd-client`: its sans-IO
//! protocol client over its blocking HTTP transport. Each server has an
//! in-memory store and the test's clock, so expiry tests move time instead
//! of waiting.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ddd_client::http::Http;
use ddd_client::proto::{self, BlobHead, Error, RefHead, Request, Response};
use ddd_core::{Digest, PAYLOAD_LEN, Ref, RefSigned, SigningKey, VerifyError, VerifyingKey};
use ddd_dto::{Capabilities, Precondition, Status};
use ddd_server::App;
use redb::backends::InMemoryBackend;

#[path = "e2e/patterns.rs"]
mod patterns;

#[path = "e2e/chat.rs"]
mod chat;

#[path = "e2e/cli.rs"]
mod cli;

const T0: u64 = 1_800_000_000;
/// The maximum ref lifetime; blobs may live twice as long.
const LIFE: u64 = 1000;

fn caps() -> Capabilities {
    Capabilities {
        max_blob_size: 1024,
        max_blob_lifetime: 2 * LIFE,
        max_ref_lifetime: LIFE,
    }
}

struct Server {
    base: String,
    http: Http,
    app: App,
    clock: Arc<AtomicU64>,
}

impl Server {
    /// A server on a free local port, serving from its own thread and
    /// runtime until the test process exits; its clock at `T0`.
    fn start() -> Server {
        Server::start_at(T0)
    }

    /// As [`Server::start`], its clock at `now`.
    fn start_at(now: u64) -> Server {
        let clock = Arc::new(AtomicU64::new(now));
        let c = clock.clone();
        let db = redb::Database::builder()
            .create_with_backend(InMemoryBackend::new())
            .unwrap();
        let app = App::new(db, caps(), Arc::new(move || c.load(Ordering::SeqCst))).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = app.clone().router();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(listener, router).await.unwrap();
            });
        });
        Server {
            http: Http::new(&base).unwrap(),
            base,
            app,
            clock,
        }
    }

    fn now(&self) -> u64 {
        self.clock.load(Ordering::SeqCst)
    }

    /// Move the server's clock (the client is passed the same time) and
    /// sweep what has expired.
    fn set_now(&self, now: u64) {
        self.clock.store(now, Ordering::SeqCst);
        self.app.sweep(now).unwrap();
    }

    fn send(&self, req: Request) -> Response {
        self.http.send(req).unwrap()
    }

    fn put_blob(&self, body: &[u8], expire_at: u64) -> Result<(), Error> {
        proto::read_put(&self.send(proto::put_blob(body.to_vec(), expire_at)))
    }

    fn get_blob(&self, digest: &Digest) -> Result<Option<Vec<u8>>, Error> {
        let resp = self.send(proto::get_blob(digest));
        proto::read_blob(&resp, digest).map(|b| b.map(<[u8]>::to_vec))
    }

    fn head_blob(&self, digest: &Digest) -> Result<Option<BlobHead>, Error> {
        proto::read_blob_head(&self.send(proto::head_blob(digest)))
    }

    fn put_ref(&self, r: &Ref, pre: Option<Precondition>) -> Result<(), Error> {
        proto::read_put(&self.send(proto::put_ref(r, pre)))
    }

    /// `PUT` raw bytes as a ref under `author`.
    fn put_raw(&self, author: &VerifyingKey, body: Vec<u8>) -> Result<(), Error> {
        let mut req = proto::put_ref(&ref_by(1, 0, T0 + 1, 0), None);
        (req.path, req.body) = (proto::get_ref(author).path, body);
        proto::read_put(&self.send(req))
    }

    fn get_ref(&self, author: &VerifyingKey) -> Result<Option<Ref>, Error> {
        let resp = self.send(proto::get_ref(author));
        proto::read_ref(&resp, author, self.now(), LIFE)
    }

    fn head_ref(&self, author: &VerifyingKey) -> Result<Option<RefHead>, Error> {
        proto::read_ref_head(&self.send(proto::head_ref(author)))
    }
}

fn key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

/// A ref by `key(seed)`, its payload filled with `fill`.
fn ref_by(seed: u8, seq: u64, expire_at: u64, fill: u8) -> Ref {
    let s = RefSigned {
        seq,
        expire_at,
        payload: [fill; PAYLOAD_LEN],
    };
    s.sign(&key(seed))
}

fn status<T: std::fmt::Debug>(res: Result<T, Error>) -> Option<Status> {
    res.unwrap_err().status()
}

#[test]
fn capabilities() {
    let s = Server::start();
    assert_eq!(proto::read_caps(&s.send(proto::caps())), Ok(caps()));
}

#[test]
fn blob_round_trip() {
    let s = Server::start();
    let body = b"hello, dead drop";
    let d = Digest::of(body);
    assert_eq!(s.get_blob(&d), Ok(None));
    assert_eq!(s.head_blob(&d), Ok(None));

    proto::check_blob(&caps(), body.len(), T0 + 10, s.now()).unwrap();
    s.put_blob(body, T0 + 10).unwrap();
    assert_eq!(s.get_blob(&d), Ok(Some(body.to_vec())));
    let head = BlobHead {
        size: body.len() as u64,
        expires: Some(T0 + 10),
    };
    assert_eq!(s.head_blob(&d), Ok(Some(head)));

    // Stored again: the later expiry is kept.
    s.put_blob(body, T0 + 20).unwrap();
    s.put_blob(body, T0 + 5).unwrap();
    assert_eq!(s.head_blob(&d).unwrap().unwrap().expires, Some(T0 + 20));

    // Over the size limit: the client refuses before sending, and the
    // server answers the same.
    let big = vec![0; 1025];
    let refused = proto::check_blob(&caps(), big.len(), T0 + 10, s.now());
    assert_eq!(status(refused), Some(Status::PayloadTooLarge));
    assert_eq!(
        status(s.put_blob(&big, T0 + 10)),
        Some(Status::PayloadTooLarge)
    );
    // The wrong digest in the path.
    let mut req = proto::put_blob(b"other".to_vec(), T0 + 10);
    req.path = proto::get_blob(&d).path;
    assert_eq!(
        status(proto::read_put(&s.send(req))),
        Some(Status::BadRequest)
    );
}

#[test]
fn ref_round_trip() {
    let s = Server::start();
    let a = key(1).verifying_key();
    assert_eq!(s.get_ref(&a), Ok(None));
    assert_eq!(s.head_ref(&a), Ok(None));

    let r = ref_by(1, 7, T0 + 100, 42);
    proto::check_ref(&caps(), &r, s.now()).unwrap();
    s.put_ref(&r, None).unwrap();
    assert_eq!(s.get_ref(&a), Ok(Some(r)));
    let head = RefHead {
        seq: 7,
        expires: Some(T0 + 100),
    };
    assert_eq!(s.head_ref(&a), Ok(Some(head)));
    // Another author's ref is elsewhere.
    assert_eq!(s.get_ref(&key(2).verifying_key()), Ok(None));
}

#[test]
fn compare_and_swap() {
    let s = Server::start();
    let a = key(1).verifying_key();
    let pre = |seq| Some(Precondition::IfMatch(seq));
    let none = Some(Precondition::IfNoneMatch);
    // Create only if absent: once.
    s.put_ref(&ref_by(1, 1, T0 + 100, 1), none).unwrap();
    let again = s.put_ref(&ref_by(1, 2, T0 + 100, 2), none);
    assert_eq!(status(again), Some(Status::PreconditionFailed));
    // Swap from the seq read.
    let seen = s.head_ref(&a).unwrap().unwrap().seq;
    s.put_ref(&ref_by(1, 2, T0 + 100, 2), pre(seen)).unwrap();
    // Two writers read seq 2 and race: the first wins; the second, with the
    // same seq, is a conflict; with a higher seq, its precondition fails.
    s.put_ref(&ref_by(1, 3, T0 + 100, 3), pre(2)).unwrap();
    let lost = s.put_ref(&ref_by(1, 3, T0 + 100, 4), pre(2));
    assert_eq!(status(lost), Some(Status::Conflict));
    let lost = s.put_ref(&ref_by(1, 4, T0 + 100, 4), pre(2));
    assert_eq!(status(lost), Some(Status::PreconditionFailed));
    assert_eq!(s.get_ref(&a), Ok(Some(ref_by(1, 3, T0 + 100, 3))));
}

#[test]
fn lower_seq_refused() {
    let s = Server::start();
    let a = key(1).verifying_key();
    let r = ref_by(1, 5, T0 + 100, 5);
    s.put_ref(&r, None).unwrap();
    for (seq, fill) in [(4, 4), (0, 0), (5, 6)] {
        let older = ref_by(1, seq, T0 + 100, fill);
        assert_eq!(status(s.put_ref(&older, None)), Some(Status::Conflict));
    }
    // A retry of the stored ref succeeds, preconditions or not.
    s.put_ref(&r, None).unwrap();
    s.put_ref(&r, Some(Precondition::IfMatch(1))).unwrap();
    assert_eq!(s.get_ref(&a), Ok(Some(r)));
}

#[test]
fn forged_ref_refused() {
    let s = Server::start();
    let a = key(1).verifying_key();
    let good = ref_by(1, 1, T0 + 100, 1);
    s.put_ref(&good, None).unwrap();

    // A payload changed after signing, with a higher seq.
    let mut body = ref_by(1, 2, T0 + 100, 2).encode();
    body[100] ^= 1;
    assert_eq!(
        status(s.put_raw(&a, body.to_vec())),
        Some(Status::BadRequest)
    );
    // Another key's ref under this author.
    let mallory = ref_by(2, 9, T0 + 100, 9).encode().to_vec();
    assert_eq!(status(s.put_raw(&a, mallory)), Some(Status::BadRequest));
    // Another key claiming to be this author: its signature fails.
    let mut claim = ref_by(2, 9, T0 + 100, 9).encode();
    claim[..32].copy_from_slice(a.as_bytes());
    assert_eq!(
        status(s.put_raw(&a, claim.to_vec())),
        Some(Status::BadRequest)
    );
    // Not 184 bytes.
    let short = good.encode()[1..].to_vec();
    assert_eq!(status(s.put_raw(&a, short)), Some(Status::BadRequest));
    assert_eq!(s.get_ref(&a), Ok(Some(good)));

    // A server answering with a forged ref: the reader refuses it.
    let mut body = good.encode().to_vec();
    body[100] ^= 1;
    let resp = Response {
        status: 200,
        headers: vec![],
        body,
    };
    let got = proto::read_ref(&resp, &a, s.now(), LIFE);
    assert_eq!(got, Err(Error::Ref(VerifyError::Signature)));
}

#[test]
fn expiry() {
    let s = Server::start();
    let a = key(1).verifying_key();
    let d = Digest::of(b"x");
    // expire_at in the past, now, or beyond the maximum: refused.
    for exp in [T0 - 1, T0, T0 + LIFE + 1] {
        let r = ref_by(1, 1, exp, 0);
        assert_eq!(status(s.put_ref(&r, None)), Some(Status::BadRequest));
    }
    for exp in [T0, T0 + 2 * LIFE + 1] {
        assert_eq!(status(s.put_blob(b"x", exp)), Some(Status::BadRequest));
    }

    s.put_blob(b"x", T0 + 2 * LIFE).unwrap();
    s.put_ref(&ref_by(1, 1, T0 + LIFE, 1), None).unwrap();
    // A higher seq replaces the ref even with an earlier expiry.
    let r = ref_by(1, 2, T0 + 10, 2);
    s.put_ref(&r, None).unwrap();
    s.set_now(T0 + 9);
    assert_eq!(s.get_ref(&a), Ok(Some(r)));
    // At its expiry the ref is gone, and the one it replaced doesn't come
    // back; the blob lives on until its own.
    s.set_now(T0 + 10);
    assert_eq!(s.get_ref(&a), Ok(None));
    assert_eq!(s.head_ref(&a), Ok(None));
    assert_eq!(s.get_blob(&d), Ok(Some(b"x".to_vec())));
    s.set_now(T0 + 2 * LIFE);
    assert_eq!(s.get_blob(&d), Ok(None));
    assert_eq!(s.head_blob(&d), Ok(None));
    // Expired, the author may start again at any seq.
    let fresh = ref_by(1, 0, T0 + 2 * LIFE + 1, 0);
    s.put_ref(&fresh, Some(Precondition::IfNoneMatch)).unwrap();
    assert_eq!(s.get_ref(&a), Ok(Some(fresh)));
}
