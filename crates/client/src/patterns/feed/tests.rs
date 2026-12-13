use alloc::collections::BTreeMap;
use alloc::vec;

use ddd_core::{Ref, SigningKey};
use ddd_dto::Route;

use super::*;
use crate::patterns::capability::Seed;
use crate::proto::Method;

const NOW: u64 = 1_800_000_000;

fn cap() -> WriteCap {
    WriteCap {
        key: SigningKey::from_bytes(&[1; 32]),
        seed: Seed([2; 32]),
    }
}

fn caps() -> Capabilities {
    Capabilities {
        max_blob_size: 300,
        max_blob_lifetime: 2000,
        max_ref_lifetime: 1000,
    }
}

/// A store answering as a server would, without its checks.
#[derive(Default)]
struct Store {
    blobs: BTreeMap<Digest, Vec<u8>>,
    r: Option<Ref>,
    nonce: u8,
    now: u64,
}

impl Store {
    fn new() -> Store {
        Store {
            now: NOW,
            ..Store::default()
        }
    }

    fn send(&mut self, req: Request) -> Response {
        let found = |body: Vec<u8>, etag: Option<u64>| Response {
            status: 200,
            headers: etag
                .map(|s| ("etag".into(), ddd_dto::header::etag(s)))
                .into_iter()
                .collect(),
            body,
        };
        let not_found = Response {
            status: 404,
            ..Response::default()
        };
        let route: Route = req.path.parse().unwrap();
        match (req.method, route) {
            (Method::Put, Route::Blob(d)) => {
                self.blobs.insert(d, req.body);
                found(vec![], None)
            }
            (Method::Put, Route::Ref(_)) => {
                self.r = Some(Ref::decode(&req.body).unwrap());
                found(vec![], None)
            }
            (Method::Get, Route::Blob(d)) => match self.blobs.get(&d) {
                Some(b) => found(b.clone(), None),
                None => not_found,
            },
            (m, Route::Ref(_)) => match self.r {
                Some(r) if m == Method::Head => found(vec![], Some(r.seq)),
                Some(r) => found(r.encode().to_vec(), Some(r.seq)),
                None => not_found,
            },
            _ => unreachable!(),
        }
    }

    fn run<O: Operation>(&mut self, mut op: O) -> Result<O::Output, Error> {
        loop {
            let resp = self.send(op.request());
            match op.read(&resp)? {
                Step::Next(next) => op = next,
                Step::Done(out) => return Ok(out),
            }
        }
    }

    fn append(&mut self, content: &[u8]) -> pointer::Written {
        let mut n = self.nonce;
        let op = append(cap(), caps(), content, self.now, || {
            n += 1;
            [n; NONCE_LEN]
        });
        self.nonce = n;
        self.run(op.unwrap()).unwrap()
    }

    fn fetch(&mut self, follow: Follow, limit: usize) -> Fetched {
        let op = Fetch::new((&cap()).into(), caps(), self.now, follow, limit);
        match self.run(op).unwrap() {
            Polled::Moved(f) => f,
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

#[test]
fn cbor() {
    let d = |b| Some(Digest([b; 32]));
    let e = Entry {
        prev: d(1),
        more: None,
        content: b"hi".to_vec(),
    };
    let cbor = e.to_cbor();
    // [h'0101…', null, h'6869']
    assert_eq!(cbor[..3], [0x83, 0x58, 32]);
    assert_eq!(cbor[3..35], [1; 32]);
    assert_eq!(cbor[35..], [0xf6, 0x42, b'h', b'i']);
    assert_eq!(Entry::from_cbor(&cbor), Some(e.clone()));
    let both = Entry { more: d(2), ..e };
    assert_eq!(Entry::from_cbor(&both.to_cbor()), Some(both));

    // Not an entry: trailing bytes, two or four elements, an indefinite
    // array, a short digest, content as text.
    let bad: [&[u8]; 6] = [
        &[&cbor[..], &[0]].concat(),
        &[0x82, 0xf6, 0xf6],
        &[0x84, 0xf6, 0xf6, 0x40, 0xf6],
        &[0x9f, 0xf6, 0xf6, 0x40, 0xff],
        &[0x83, 0x41, 0, 0xf6, 0x40],
        &[0x83, 0xf6, 0xf6, 0x60],
    ];
    for b in bad {
        assert_eq!(Entry::from_cbor(b), None, "{b:02x?}");
    }
    assert!(Entry::from_cbor(&[0x83, 0xf6, 0xf6, 0x40]).is_some());
}

#[test]
fn chain() {
    let mut s = Store::new();
    let empty = Follow::default();
    let w1 = s.append(b"one");
    s.append(b"two");
    let f = s.fetch(empty, 10);
    assert_eq!(f.entries, [read(b"one"), read(b"two")]);
    assert_eq!((f.end, f.restarted), (End::Start, false));
    assert_eq!(f.follow.seq, Some(1));

    // Nothing new: unchanged. Then only what's new.
    let op = Fetch::new((&cap()).into(), caps(), NOW, f.follow, 10);
    assert_eq!(s.run(op), Ok(Polled::Unchanged));
    let w3 = s.append(b"three");
    let g = s.fetch(f.follow, 10);
    assert_eq!((g.entries, g.end), (vec![read(b"three")], End::Known));
    assert_eq!(g.follow.head, Some(w3.target));

    // A gap: the first entry gone.
    s.blobs.remove(&w1.target);
    let h = s.fetch(empty, 10);
    assert_eq!(h.entries, [read(b"two"), read(b"three")]);
    assert_eq!(h.end, End::Gap(w1.target));
    // The limit, in blobs fetched.
    let l = s.fetch(empty, 1);
    assert_eq!((l.entries, l.end), (vec![read(b"three")], End::Limit));
}

#[test]
fn parts() {
    let mut s = Store::new();
    // 300-byte blobs leave 300 - 40 - 1 - 68 - 9 = 182 bytes per piece.
    let big: Vec<u8> = (0..500).map(|i| i as u8).collect();
    s.append(b"before");
    let w = s.append(&big);
    assert_eq!(s.blobs.len(), 1 + 3);
    assert!(s.blobs.values().all(|b| b.len() <= 300));
    let f = s.fetch(Follow::default(), 10);
    assert_eq!(f.entries, [read(b"before"), read(&big)]);

    // The parts, through `more`.
    let open = |d: &Digest| Entry::open(&(&cap()).into(), &s.blobs[d]).unwrap();
    let head = open(&w.target);
    let p1 = head.more.unwrap();
    let p2 = open(&p1).more.unwrap();
    assert_eq!(
        (head.content.len(), open(&p1).prev, open(&p2).more),
        (182, None, None)
    );

    // Past the limit: the entry stops before the part, and so does the walk.
    let l = s.fetch(Follow::default(), 2);
    let partial = Read {
        content: big[..364].to_vec(),
        missing: Some(p2),
    };
    assert_eq!((l.entries, l.end), (vec![partial.clone()], End::Limit));

    // A part missing: the entry stops there, and the walk goes on.
    s.blobs.remove(&p2);
    let m = s.fetch(Follow::default(), 10);
    assert_eq!(m.entries, [read(b"before"), partial]);
    assert_eq!(m.end, End::Start);
}

#[test]
fn restart() {
    let mut s = Store::new();
    s.append(b"old");
    let f = s.fetch(Follow::default(), 10);
    // The writer's ref expired; they start a new chain, at seq 0 again.
    (s.r, s.blobs, s.now) = (None, BTreeMap::new(), NOW + 1000);
    s.append(b"new");
    let g = s.fetch(f.follow, 10);
    assert_eq!(
        (g.entries, g.end, g.restarted),
        (vec![read(b"new")], End::Start, true)
    );
}

#[test]
fn too_small() {
    let tiny = Capabilities {
        max_blob_size: 118,
        ..caps()
    };
    let e = append(cap(), tiny, &[0; 100], NOW, || [0; NONCE_LEN]).err();
    assert_eq!(
        e,
        Some(proto::Error::Refused(ddd_dto::Error::TooLarge).into())
    );
    // Small content still fits whole.
    assert!(append(cap(), tiny, b"x", NOW, || [0; NONCE_LEN]).is_ok());
}
