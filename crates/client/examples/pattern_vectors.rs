//! Generates the pattern test vectors, `vectors/ddd-v1-patterns.json`:
//!
//! ```sh
//! cargo run -q -p ddd-client --features chat,feed --example pattern_vectors > vectors/ddd-v1-patterns.json
//! ```
//!
//! Deterministic: keys, seeds and nonces are fixed. (Real nonces are
//! random; fixed ones are for vectors only.)

use data_encoding::HEXLOWER;
use ddd_client::patterns::capability::{KEY_LABEL, NONCE_LEN, ReadCap, Seed, WriteCap};
use ddd_client::patterns::chat::{Body, Chat, Message, chat_id};
use ddd_client::patterns::feed::Entry;
use ddd_client::patterns::identity::{CERT_LABEL, Cert, Id};
use ddd_client::patterns::pointer::Pointer;
use ddd_client::patterns::read_sharing::{Link, Publish};
use ddd_client::patterns::{Operation, Step};
use ddd_client::proto::Response;
use ddd_core::{Digest, RefSigned, Signature, SigningKey, hash};
use ddd_dto::Capabilities;
use serde_json::{Value as Json, json};

/// Signing key seeds of RFC 8032 §7.1 TEST 1 and TEST 2, as in
/// `ddd-v1.json`.
const KEYS: [&str; 2] = [
    "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
    "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
];

fn hex(b: &[u8]) -> Json {
    HEXLOWER.encode(b).into()
}

fn opt(d: Option<Digest>) -> Json {
    d.map_or(Json::Null, |d| hex(&d.0))
}

fn cap(key: &str, seed: u8) -> WriteCap {
    let key = HEXLOWER.decode(key.as_bytes()).unwrap();
    WriteCap {
        key: SigningKey::from_bytes(&key.try_into().unwrap()),
        seed: Seed(core::array::from_fn(|i| seed.wrapping_add(i as u8))),
    }
}

/// The fields every vector under a cap has.
fn cap_json(key: &str, cap: &WriteCap) -> Json {
    json!({
        "signing_key": key,
        "author": hex(cap.author().as_bytes()),
        "seed": hex(&cap.seed.0),
        "key": hex(&hash::hash(KEY_LABEL, &[&cap.seed.0])),
    })
}

fn with(mut base: Json, more: Json) -> Json {
    base.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    base
}

fn seal() -> Json {
    let thousand: Vec<u8> = (0..1000).map(|i| i as u8).collect();
    let cases: [(&str, u8, &[u8], u8); 3] = [
        (KEYS[0], 0, b"", 0),
        (KEYS[0], 0, b"abc", 1),
        (KEYS[1], 0x80, &thousand, 0xff),
    ];
    (cases.into_iter())
        .map(|(key, seed, plaintext, nonce)| {
            let c = cap(key, seed);
            let sealed = c.seed.seal(&c.author(), plaintext, [nonce; NONCE_LEN]);
            assert_eq!(c.seed.open(&c.author(), &sealed).unwrap(), plaintext);
            let v = json!({
                "nonce": hex(&[nonce; NONCE_LEN]),
                "plaintext": hex(plaintext),
                "sealed": hex(&sealed),
            });
            with(cap_json(key, &c), v)
        })
        .collect()
}

fn open_fails() -> Json {
    let c = cap(KEYS[0], 0);
    let sealed = c.seed.seal(&c.author(), b"abc", [1; NONCE_LEN]);
    let other = cap(KEYS[1], 0);
    let mut flipped = sealed.clone();
    flipped[30] ^= 1;
    let cases = [
        ("another author", &other, &c, sealed.clone()),
        ("another seed", &c, &cap(KEYS[0], 1), sealed.clone()),
        ("a ciphertext byte flipped", &c, &c, flipped),
        (
            "cut short of a mac",
            &c,
            &c,
            sealed[..NONCE_LEN + 15].to_vec(),
        ),
    ];
    (cases.into_iter())
        .map(|(comment, author, seed, sealed)| {
            assert_eq!(seed.seed.open(&author.author(), &sealed), None, "{comment}");
            json!({
                "comment": comment,
                "author": hex(author.author().as_bytes()),
                "seed": hex(&seed.seed.0),
                "sealed": hex(&sealed),
            })
        })
        .collect()
}

fn pointers() -> Json {
    let cases = [
        (KEYS[0], 0, b"target" as &[u8], 2, 7),
        (KEYS[1], 0x80, b"", 3, 0),
    ];
    (cases.into_iter())
        .map(|(key, seed, target, nonce, seq)| {
            let c = cap(key, seed);
            let digest = Digest::of(target);
            let p = Pointer::new(&c, &digest, [nonce; NONCE_LEN]);
            assert_eq!(p.open(&ReadCap::from(&c)), Some(digest));
            let signed = RefSigned {
                seq,
                expire_at: 1_800_000_000,
                payload: p.to_payload(),
            };
            let v = json!({
                "target": hex(&digest.0),
                "nonce": hex(&[nonce; NONCE_LEN]),
                "payload": hex(&p.to_payload()),
                "seq": seq.to_string(),
                "expire_at": signed.expire_at.to_string(),
                "ref": hex(&signed.sign(&c.key).encode()),
            });
            with(cap_json(key, &c), v)
        })
        .collect()
}

fn entries() -> Json {
    let d = |s: &[u8]| Some(Digest::of(s));
    let cases = [
        ("first entry", None, None, b"hello" as &[u8]),
        ("next entry", d(b"one"), None, b"world"),
        ("entry with a part", d(b"two"), d(b"part"), b"start of"),
        ("part", None, d(b"next part"), b" the content"),
        ("last part, empty", None, None, b""),
    ];
    let c = cap(KEYS[0], 0x40);
    (cases.into_iter().enumerate())
        .map(|(i, (comment, prev, more, content))| {
            let e = Entry {
                prev,
                more,
                content: content.to_vec(),
            };
            let nonce = [i as u8 + 10; NONCE_LEN];
            let blob = e.seal(&c, nonce);
            assert_eq!(Entry::open(&ReadCap::from(&c), &blob), Some(e.clone()));
            let v = json!({
                "comment": comment,
                "prev": opt(prev),
                "more": opt(more),
                "content": hex(content),
                "cbor": hex(&e.to_cbor()),
                "nonce": hex(&nonce),
                "blob": hex(&blob),
                "digest": hex(&Digest::of(&blob).0),
            });
            with(cap_json(KEYS[0], &c), v)
        })
        .collect()
}

fn entry_rejects() -> Json {
    let good = Entry {
        prev: None,
        more: None,
        content: b"x".to_vec(),
    }
    .to_cbor();
    let cases: [(&str, Vec<u8>); 6] = [
        ("trailing byte", [&good[..], &[0]].concat()),
        ("two elements", vec![0x82, 0xf6, 0xf6]),
        ("four elements", vec![0x84, 0xf6, 0xf6, 0x40, 0xf6]),
        (
            "indefinite-length array",
            vec![0x9f, 0xf6, 0xf6, 0x40, 0xff],
        ),
        (
            "prev of 31 bytes",
            [&[0x83, 0x58, 31][..], &[0; 31], &[0xf6, 0x40]].concat(),
        ),
        ("content as text", vec![0x83, 0xf6, 0xf6, 0x61, b'x']),
    ];
    (cases.into_iter())
        .map(|(comment, cbor)| {
            assert_eq!(Entry::from_cbor(&cbor), None, "{comment}");
            json!({ "comment": comment, "cbor": hex(&cbor) })
        })
        .collect()
}

fn identities() -> Json {
    let cases = [(KEYS[0], 0x20), (KEYS[0], 0x21), (KEYS[1], 0x20)];
    (cases.into_iter())
        .map(|(key, seed)| {
            let id = Id {
                key: cap(key, 0).key,
            };
            let w = id.write_cap(cap(key, seed).seed);
            let c = id.cert(&w.author());
            assert!(c.verify());
            let signed = [CERT_LABEL.as_bytes(), w.author().as_bytes()].concat();
            json!({
                "id_signing_key": key,
                "id": hex(id.key.verifying_key().as_bytes()),
                "seed": hex(&w.seed.0),
                "author_signing_key": hex(&w.key.to_bytes()),
                "author": hex(w.author().as_bytes()),
                "cert_signed": hex(&signed),
                "sig": hex(&c.sig.to_bytes()),
                "cert": hex(&c.to_bytes()),
            })
        })
        .collect()
}

fn cert_rejects() -> Json {
    let id = Id {
        key: cap(KEYS[0], 0).key,
    };
    let other = cap(KEYS[1], 0).author();
    let c = id.cert(&id.write_cap(Seed([0x20; 32])).author());
    let mut flipped = c.sig.to_bytes();
    flipped[0] ^= 1;
    let sig = Signature::from_bytes(&flipped);
    let cases = [
        ("another author", Cert { author: other, ..c }),
        ("another identity", Cert { id: other, ..c }),
        ("a signature bit flipped", Cert { sig, ..c }),
    ];
    (cases.into_iter())
        .map(|(comment, c)| {
            assert!(!c.verify(), "{comment}");
            json!({ "comment": comment, "cert": hex(&c.to_bytes()) })
        })
        .collect()
}

fn invites() -> Json {
    let cases = [
        (KEYS[0], 0x20, "https://ddd.example"),
        (KEYS[1], 0x60, "http://127.0.0.1:8080/ddd"),
    ];
    (cases.into_iter())
        .enumerate()
        .map(|(i, (key, seed, server))| {
            let id = Id {
                key: cap(key, 0).key,
            };
            let seed = cap(key, seed).seed;
            let mut chat = Chat::start(&id, seed.clone(), server.into());
            let other = Id { key: cap(KEYS[1 - i], 0).key };
            chat.accept(Chat::start(&other, seed, server.into()).cert).unwrap();
            let invite = chat.invite(i != 0);
            let cert = invite.inviter;
            let chat_id = chat_id(&invite.seed);
            json!({
                "id_signing_key": key,
                "seed": hex(&invite.seed.0),
                "chat_id": hex(&chat_id),
                "cert": hex(&cert.to_bytes()),
                "id_signed": hex(&[b"ddd/v1/chat/cert".as_slice(), &chat_id, cert.author.as_bytes()].concat()),
                "author_signed": hex(&[b"ddd/v1/chat/cert/author".as_slice(), &chat_id, cert.id.as_bytes(), cert.author.as_bytes(), &cert.id_sig.to_bytes()].concat()),
                "roster": invite.roster.iter().map(|c| hex(&c.to_bytes())).collect::<Vec<_>>(),
                "server": server,
                "cbor": hex(&invite.to_cbor()),
            })
        })
        .collect()
}

fn shares() -> Json {
    let w = cap(KEYS[1], 0xa0);
    let plaintext = b"short read share";
    let nonces = [[0x51; NONCE_LEN], [0x52; NONCE_LEN]];
    let now = 1_800_000_000;
    let caps = Capabilities {
        max_blob_size: 1024,
        max_blob_lifetime: 2000,
        max_ref_lifetime: 1000,
    };
    let op = Publish::new(w.clone(), caps, plaintext, now, nonces).unwrap();
    let blob = op.request().body;
    let ok = Response {
        status: 204,
        ..Response::default()
    };
    let Step::Next(op) = op.read(&ok).unwrap() else {
        panic!("needs ref")
    };
    let reference = op.request().body;
    let Step::Done(cap) = op.read(&ok).unwrap() else {
        panic!("finished")
    };
    let link = Link::new(
        cap,
        Some("http://[::1]:8080/ddd".into()),
        Some("chat.invite".into()),
    )
    .unwrap();
    let vector = with(
        cap_json(KEYS[1], &w),
        json!({
            "raw": hex(&link.cap.to_raw()),
            "cap_b64": link.cap.to_base64(),
            "uri": link.to_string(),
            "plaintext": hex(plaintext),
            "nonce": hex(&nonces[0]),
            "pointer_nonce": hex(&nonces[1]),
            "blob": hex(&blob),
            "ref": hex(&reference),
            "now": now.to_string(),
            "expire_at": (now + 940).to_string(),
        }),
    );
    json!([vector])
}

/// Chat messages, sealed under an identity's author (the first `identity`
/// vector's).
fn messages() -> Json {
    let id = Id {
        key: cap(KEYS[0], 0).key,
    };
    let w = id.write_cap(cap(KEYS[0], 0x20).seed);
    let guest = Id {
        key: cap(KEYS[1], 0).key,
    };
    let intro = Chat::start(&guest, w.seed.clone(), String::new()).cert;
    let cases = [
        (
            "first message",
            0,
            None,
            Body::Text(b"hello **Bob**".to_vec()),
        ),
        (
            "next message",
            1,
            Some(Digest::of(b"one")),
            Body::Text("λ".as_bytes().into()),
        ),
        (
            "invalid UTF-8, kept as bytes",
            2,
            Some(Digest::of(b"two")),
            Body::Text(b"caf\xc3".to_vec()),
        ),
        (
            "introduction",
            3,
            Some(Digest::of(b"three")),
            Body::intro(intro),
        ),
    ];
    (cases.into_iter().enumerate())
        .map(|(i, (comment, n, prev, body))| {
            let m = Message {
                n,
                time: 1_800_000_000 + i as u64,
                prev,
                body,
            };
            let nonce = [i as u8 + 20; NONCE_LEN];
            let blob = m.seal(&w, nonce);
            assert_eq!(Message::open(&ReadCap::from(&w), &blob), Some(m.clone()));
            let v = json!({
                "comment": comment,
                "n": n.to_string(),
                "time": m.time.to_string(),
                "prev": opt(prev),
                "body": match &m.body {
                    Body::Text(text) => json!([0, hex(text)]),
                    Body::Intro(cert) => json!([1, hex(&cert.to_bytes())]),
                },
                "cbor": hex(&m.to_cbor()),
                "nonce": hex(&nonce),
                "blob": hex(&blob),
                "digest": hex(&Digest::of(&blob).0),
            });
            with(cap_json(&HEXLOWER.encode(&w.key.to_bytes()), &w), v)
        })
        .collect()
}

/// The whole file, as printed.
pub fn generate() -> String {
    let v = json!({
        "version": ddd_core::PROTOCOL,
        "generated_by": "cargo run -q -p ddd-client --features chat,feed --example pattern_vectors > vectors/ddd-v1-patterns.json",
        "seal": seal(),
        "open_fails": open_fails(),
        "pointer": pointers(),
        "entry": entries(),
        "entry_reject": entry_rejects(),
        "identity": identities(),
        "cert_reject": cert_rejects(),
        "read_share": shares(),
        "invite": invites(),
        "message": messages(),
    });
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}

#[allow(dead_code)]
fn main() {
    print!("{}", generate());
}
