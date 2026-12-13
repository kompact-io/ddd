//! The patterns (capability, pointer, feed) against a real server.

use std::sync::atomic::{AtomicU64, Ordering};

use ddd_client::patterns::capability::{NONCE_LEN, ReadCap, Seed, WriteCap};
use ddd_client::patterns::feed::{self, End, Entry, Follow, Read};
use ddd_client::patterns::pointer::{self, Fetch, Poll, Polled, Seen, Target};
use ddd_client::patterns::{Error, Operation, Step};
use ddd_client::proto::{self, Request, Response};
use ddd_core::{Digest, PAYLOAD_LEN};

use super::{LIFE, Server, T0, caps, key};
use ddd_dto::Status;

/// A fresh nonce each call. (Real nonces are random; distinct is enough
/// here.)
pub(super) fn nonce() -> [u8; NONCE_LEN] {
    static N: AtomicU64 = AtomicU64::new(1);
    let mut n = [0; NONCE_LEN];
    n[..8].copy_from_slice(&N.fetch_add(1, Ordering::SeqCst).to_be_bytes());
    n
}

fn cap(k: u8, seed: u8) -> WriteCap {
    WriteCap {
        key: key(k),
        seed: Seed([seed; 32]),
    }
}

/// The expiry of a ref written now.
fn ref_expiry(s: &Server) -> u64 {
    s.now() + LIFE - 60
}

impl Server {
    /// Run an operation, each response passed through `tamper` first.
    fn run_with<O: Operation>(
        &self,
        mut op: O,
        mut tamper: impl FnMut(&Request, Response) -> Response,
    ) -> Result<O::Output, Error> {
        loop {
            let req = op.request();
            let resp = tamper(&req, self.send(req.clone()));
            match op.read(&resp)? {
                Step::Next(next) => op = next,
                Step::Done(out) => return Ok(out),
            }
        }
    }

    fn run<O: Operation>(&self, op: O) -> Result<O::Output, Error> {
        self.run_with(op, |_, resp| resp)
    }

    fn set(&self, cap: &WriteCap, target: &[u8]) -> Result<pointer::Written, Error> {
        self.run(pointer::set(
            cap.clone(),
            caps(),
            target.to_vec(),
            self.now(),
            nonce(),
        ))
    }

    fn fetch(&self, cap: &WriteCap, last: Option<Seen>) -> Result<Polled<Target>, Error> {
        self.run(Fetch::new(cap.into(), caps(), self.now(), last))
    }

    fn append(&self, cap: &WriteCap, content: &[u8]) -> pointer::Written {
        let op = feed::append(cap.clone(), caps(), content, self.now(), nonce).unwrap();
        self.run(op).unwrap()
    }

    fn read_feed(&self, cap: &WriteCap, follow: Follow, limit: usize) -> feed::Fetched {
        match self.run(feed::Fetch::new(
            cap.into(),
            caps(),
            self.now(),
            follow,
            limit,
        )) {
            Ok(Polled::Moved(f)) => f,
            other => panic!("{other:?}"),
        }
    }
}

fn read(content: &[u8]) -> Read {
    Read {
        content: content.to_vec(),
        missing: None,
    }
}

fn not_found() -> Response {
    Response {
        status: 404,
        ..Response::default()
    }
}

#[test]
fn capability() {
    let s = Server::start();
    let w = cap(1, 2);
    let r = ReadCap::from(&w);
    let sealed = w.seed.seal(&w.author(), b"secret", nonce());
    let d = Digest::of(&sealed);
    s.put_blob(&sealed, T0 + 10).unwrap();
    let got = s.get_blob(&d).unwrap().unwrap();
    assert_eq!(r.seed.open(&r.key, &got).unwrap(), b"secret");
    // The seed under another author (copied under another ref) doesn't open.
    assert_eq!(r.seed.open(&key(3).verifying_key(), &got), None);
}

#[test]
fn pointer() {
    let s = Server::start();
    let w = cap(1, 2);
    assert_eq!(s.fetch(&w, None), Ok(Polled::Absent));

    // Set, then follow: the server holds a 72-byte pointer and the target.
    let w0 = s.set(&w, b"first").unwrap();
    let seen0 = Seen {
        seq: 0,
        expire_at: ref_expiry(&s),
    };
    assert_eq!((w0.seen, w0.target), (seen0, Digest::of(b"first")));
    let stored = s.get_ref(&w.author()).unwrap().unwrap();
    assert_eq!(stored.payload.len(), PAYLOAD_LEN);
    assert_eq!(
        pointer::Pointer::from_payload(&stored.payload).open(&(&w).into()),
        Some(w0.target)
    );
    let target = |seen, blob: &[u8]| {
        Ok(Polled::Moved(Target {
            seen,
            digest: Digest::of(blob),
            blob: blob.to_vec(),
        }))
    };
    assert_eq!(s.fetch(&w, None), target(seen0, b"first"));
    assert_eq!(s.fetch(&w, Some(seen0)), Ok(Polled::Unchanged));
    // Through the transport's own runner too.
    let op = Fetch::new((&w).into(), caps(), s.now(), Some(seen0));
    assert_eq!(s.http.run(op).unwrap(), Polled::Unchanged);

    // Set again: seq 1.
    let w1 = s.set(&w, b"second").unwrap();
    assert_eq!(w1.seen.seq, 1);
    assert_eq!(s.fetch(&w, Some(seen0)), target(w1.seen, b"second"));

    // A server replaying seq 1 after seq 2 was seen: a rollback.
    let old_head = s.send(proto::head_ref(&w.author()));
    let old_get = s.send(proto::get_ref(&w.author()));
    let w2 = s.set(&w, b"third").unwrap();
    let poll = Poll::new((&w).into(), caps(), s.now(), Some(w2.seen));
    let replay = s.run_with(poll, |req, _| match req.method {
        proto::Method::Head => old_head.clone(),
        _ => old_get.clone(),
    });
    assert_eq!(replay, Err(Error::Rollback { seen: 2, got: 1 }));

    // A target gone while its pointer is live.
    let gone = s.run_with(
        Fetch::new((&w).into(), caps(), s.now(), None),
        |req, resp| {
            if req.path == proto::get_blob(&w2.target).path {
                not_found()
            } else {
                resp
            }
        },
    );
    assert_eq!(gone, Err(Error::Missing(w2.target)));

    // A write cap with the right key and the wrong seed can't open the
    // pointer, and writes nothing; a reader with the wrong seed neither.
    let wrong = cap(1, 9);
    assert_eq!(s.set(&wrong, b"x").map(|_| ()), Err(Error::Open));
    assert_eq!(s.fetch(&wrong, None), Err(Error::Open));
    assert_eq!(s.fetch(&w, Some(w1.seen)), target(w2.seen, b"third"));

    // Two writers race from seq 2: the second's seq 3 is taken.
    let mut a = pointer::set(w.clone(), caps(), b"a".to_vec(), s.now(), nonce());
    let mut b = pointer::set(w.clone(), caps(), b"b".to_vec(), s.now(), nonce());
    let next = |op| match step(&s, op) {
        Ok(Step::Next(op)) => op,
        _ => panic!(),
    };
    for _ in 0..2 {
        (a, b) = (next(a), next(b));
    }
    assert!(matches!(step(&s, a), Ok(Step::Done(_))));
    let Err(Error::Proto(lost)) = step(&s, b).map(|_| ()) else {
        panic!()
    };
    assert_eq!(lost.status(), Some(Status::Conflict));

    // All expires; the writer restarts at seq 0, and a reader who last saw
    // seq 3 takes it (a restart, not a rollback).
    let Ok(Polled::Moved(last)) = s.fetch(&w, None) else {
        panic!()
    };
    assert_eq!(last.seen.seq, 3);
    s.set_now(T0 + 2 * LIFE);
    assert_eq!(s.fetch(&w, Some(last.seen)), Ok(Polled::Absent));
    let again = s.set(&w, b"again").unwrap();
    assert_eq!(again.seen.seq, 0);
    assert_eq!(s.fetch(&w, Some(last.seen)), target(again.seen, b"again"));
}

/// One request of an operation.
fn step<O: Operation>(s: &Server, op: O) -> Result<Step<O, O::Output>, Error> {
    let resp = s.send(op.request());
    op.read(&resp)
}

#[test]
fn feed() {
    let s = Server::start();
    let w = cap(1, 2);
    let start = Follow::default();
    for c in [&b"a"[..], b"b", b"c"] {
        s.append(&w, c);
    }
    let f = s.read_feed(&w, start, 100);
    assert_eq!(f.entries, [read(b"a"), read(b"b"), read(b"c")]);
    assert_eq!(
        (f.end, f.restarted, f.follow.seq),
        (End::Start, false, Some(2))
    );
    let op = feed::Fetch::new((&w).into(), caps(), s.now(), f.follow, 100);
    assert_eq!(s.run(op), Ok(Polled::Unchanged));

    // Only what's new, up to the head already read.
    s.append(&w, b"d");
    let e = s.append(&w, b"e");
    let g = s.read_feed(&w, f.follow, 100);
    assert_eq!(
        (g.entries, g.end),
        (vec![read(b"d"), read(b"e")], End::Known)
    );
    assert_eq!(g.follow.head, Some(e.target));

    // Over the blob size: split into parts, joined by the reader.
    let big: Vec<u8> = (0..3000).map(|i| (i % 251) as u8).collect();
    let b = s.append(&w, &big);
    let h = s.read_feed(&w, g.follow, 100);
    assert_eq!((h.entries, h.end), (vec![read(&big)], End::Known));

    // The limit counts parts: two blobs read, the rest missing.
    let open = |d: &Digest| Entry::open(&(&w).into(), &s.get_blob(d).unwrap().unwrap()).unwrap();
    let head = open(&b.target);
    let part = open(&head.more.unwrap());
    let l = s.read_feed(&w, g.follow, 2);
    let partial = Read {
        content: [head.content.clone(), part.content].concat(),
        missing: part.more,
    };
    assert_eq!((l.entries, l.end), (vec![partial], End::Limit));

    // A part gone: that entry stops before it; the walk goes on.
    let first_part = head.more.unwrap();
    let op = feed::Fetch::new((&w).into(), caps(), s.now(), f.follow, 100);
    let m = s.run_with(op, |req, resp| {
        if req.path == proto::get_blob(&first_part).path {
            not_found()
        } else {
            resp
        }
    });
    let Ok(Polled::Moved(m)) = m else { panic!() };
    let cut = Read {
        content: head.content,
        missing: Some(first_part),
    };
    assert_eq!(m.entries, [read(b"d"), read(b"e"), cut]);
    assert_eq!(m.end, End::Known);
}

#[test]
fn feed_gap_and_restart() {
    let s = Server::start();
    let w = cap(1, 2);
    let first = s.append(&w, b"one");
    // Later entries outlive the first.
    s.set_now(T0 + 500);
    s.append(&w, b"two");
    let f = s.read_feed(&w, Follow::default(), 100);
    s.set_now(T0 + LIFE);
    let g = s.read_feed(&w, Follow::default(), 100);
    assert_eq!(g.entries, [read(b"two")]);
    assert_eq!((g.end, g.restarted), (End::Gap(first.target), false));

    // Everything expires; the writer starts a new chain. A reader that had
    // a head is told the writer restarted.
    s.set_now(T0 + 3 * LIFE);
    s.append(&w, b"anew");
    let h = s.read_feed(&w, f.follow, 100);
    assert_eq!(h.entries, [read(b"anew")]);
    assert_eq!((h.end, h.restarted), (End::Start, true));
}
