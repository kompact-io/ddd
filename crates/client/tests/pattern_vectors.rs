//! Checks `vectors/ddd-v1-patterns.json` (see `vectors/README.md`): the
//! file is what the generator prints, and every vector holds when
//! recomputed here from its inputs alone.

use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use ddd_client::patterns::capability::{KEY_LABEL, ReadCap, Seed, WriteCap};
use ddd_client::patterns::chat::{Body, ChatCert, Invite, Message, chat_id};
use ddd_client::patterns::feed::Entry;
use ddd_client::patterns::identity::{AUTHOR_LABEL, CERT_LABEL, Cert, Id};
use ddd_client::patterns::pointer::Pointer;
use ddd_client::patterns::read_sharing::{Fetch, Link};
use ddd_client::patterns::{Operation, Step};
use ddd_client::proto::Response;
use ddd_core::{Digest, Ref, RefSigned, SigningKey, VerifyingKey, hash};
use serde_json::Value as Json;

#[allow(dead_code)]
#[path = "../examples/pattern_vectors.rs"]
mod generator;

const VECTORS: &str = include_str!("../../../vectors/ddd-v1-patterns.json");

fn vectors() -> Json {
    serde_json::from_str(VECTORS).unwrap()
}

fn list<'a>(v: &'a Json, key: &str) -> &'a [Json] {
    let l = v[key].as_array().unwrap();
    assert!(!l.is_empty(), "{key}: empty");
    l
}

fn hex(v: &Json, key: &str) -> Vec<u8> {
    HEXLOWER
        .decode(v[key].as_str().unwrap().as_bytes())
        .unwrap()
}

fn arr<const N: usize>(v: &Json, key: &str) -> [u8; N] {
    hex(v, key).try_into().unwrap()
}

fn digest(v: &Json, key: &str) -> Option<Digest> {
    (!v[key].is_null()).then(|| Digest(arr(v, key)))
}

/// The write cap of a vector, checked against its author and key.
fn cap(v: &Json) -> WriteCap {
    let c = WriteCap {
        key: SigningKey::from_bytes(&arr(v, "signing_key")),
        seed: Seed(arr(v, "seed")),
    };
    assert_eq!(c.author().as_bytes()[..], hex(v, "author"));
    assert_eq!(hash::hash(KEY_LABEL, &[&c.seed.0])[..], hex(v, "key"));
    c
}

#[test]
fn file_is_generated() {
    assert_eq!(
        VECTORS,
        generator::generate(),
        "regenerate: see vectors/README.md"
    );
}

#[test]
fn seal() {
    for v in list(&vectors(), "seal") {
        let c = cap(v);
        let sealed = c
            .seed
            .seal(&c.author(), &hex(v, "plaintext"), arr(v, "nonce"));
        assert_eq!(sealed, hex(v, "sealed"));
        let r = ReadCap::from(&c);
        assert_eq!(r.seed.open(&r.key, &sealed), Some(hex(v, "plaintext")));
    }
}

#[test]
fn open_fails() {
    for v in list(&vectors(), "open_fails") {
        let author = VerifyingKey::from_bytes(&arr(v, "author")).unwrap();
        let opened = Seed(arr(v, "seed")).open(&author, &hex(v, "sealed"));
        assert_eq!(opened, None, "{}", v["comment"]);
    }
}

#[test]
fn pointer() {
    for v in list(&vectors(), "pointer") {
        let c = cap(v);
        let target = Digest(arr(v, "target"));
        let p = Pointer::new(&c, &target, arr(v, "nonce"));
        assert_eq!(p.to_payload()[..], hex(v, "payload"));
        assert_eq!(Pointer::from_payload(&arr(v, "payload")), p);
        assert_eq!(p.open(&ReadCap::from(&c)), Some(target));
        let signed = RefSigned {
            seq: v["seq"].as_str().unwrap().parse().unwrap(),
            expire_at: v["expire_at"].as_str().unwrap().parse().unwrap(),
            payload: p.to_payload(),
        };
        assert_eq!(signed.sign(&c.key).encode()[..], hex(v, "ref"));
        assert_eq!(Ref::decode(&hex(v, "ref")).unwrap().payload, p.to_payload());
    }
}

#[test]
fn entry() {
    for v in list(&vectors(), "entry") {
        let c = cap(v);
        let e = Entry {
            prev: digest(v, "prev"),
            more: digest(v, "more"),
            content: hex(v, "content"),
        };
        assert_eq!(e.to_cbor(), hex(v, "cbor"));
        assert_eq!(Entry::from_cbor(&hex(v, "cbor")), Some(e.clone()));
        let blob = e.seal(&c, arr(v, "nonce"));
        assert_eq!(blob, hex(v, "blob"));
        assert_eq!(Digest::of(&blob).0[..], hex(v, "digest"));
        assert_eq!(Entry::open(&ReadCap::from(&c), &blob), Some(e));
    }
}

#[test]
fn identity() {
    for v in list(&vectors(), "identity") {
        let id = Id {
            key: SigningKey::from_bytes(&arr(v, "id_signing_key")),
        };
        assert_eq!(id.key.verifying_key().as_bytes()[..], hex(v, "id"));
        let w = id.write_cap(Seed(arr(v, "seed")));
        let derived = hash::hash(
            AUTHOR_LABEL,
            &[&arr::<32>(v, "id_signing_key"), &arr::<32>(v, "seed")],
        );
        assert_eq!(w.key.to_bytes(), derived);
        assert_eq!(w.key.to_bytes()[..], hex(v, "author_signing_key"));
        assert_eq!(w.author().as_bytes()[..], hex(v, "author"));
        let signed = [CERT_LABEL.as_bytes(), w.author().as_bytes()].concat();
        assert_eq!(signed, hex(v, "cert_signed"));
        let c = id.cert(&w.author());
        assert_eq!(c.sig.to_bytes()[..], hex(v, "sig"));
        assert_eq!(c.to_bytes()[..], hex(v, "cert"));
        assert_eq!(Cert::from_bytes(&arr(v, "cert")), Some(c));
        assert!(c.verify());
    }
}

#[test]
fn cert_reject() {
    for v in list(&vectors(), "cert_reject") {
        let c = Cert::from_bytes(&arr(v, "cert")).unwrap();
        assert!(!c.verify(), "{}", v["comment"]);
    }
}

#[test]
fn entry_reject() {
    for v in list(&vectors(), "entry_reject") {
        assert_eq!(Entry::from_cbor(&hex(v, "cbor")), None, "{}", v["comment"]);
    }
}

#[test]
fn invite() {
    for v in list(&vectors(), "invite") {
        let invite = Invite {
            seed: Seed(arr(v, "seed")),
            inviter: ChatCert::from_bytes(&hex(v, "cert")).unwrap(),
            server: v["server"].as_str().unwrap().into(),
            roster: v["roster"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| {
                    ChatCert::from_bytes(&HEXLOWER.decode(s.as_str().unwrap().as_bytes()).unwrap())
                        .unwrap()
                })
                .collect(),
        };
        let chat = hash::hash("ddd/v1/chat/id", &[&invite.seed.0]);
        assert_eq!(chat, arr(v, "chat_id"));
        assert_eq!(chat_id(&invite.seed), chat);
        let c = invite.inviter;
        let id_signed = [b"ddd/v1/chat/cert".as_slice(), &chat, c.author.as_bytes()].concat();
        let author_signed = [
            b"ddd/v1/chat/cert/author".as_slice(),
            &chat,
            c.id.as_bytes(),
            c.author.as_bytes(),
            &c.id_sig.to_bytes(),
        ]
        .concat();
        assert_eq!(id_signed, hex(v, "id_signed"));
        assert_eq!(author_signed, hex(v, "author_signed"));
        assert!(c.id.verify_strict(&id_signed, &c.id_sig).is_ok());
        assert!(
            c.author
                .verify_strict(&author_signed, &c.author_sig)
                .is_ok()
        );
        assert_eq!(invite.to_cbor(), hex(v, "cbor"));
        let checked = Invite::from_cbor(&hex(v, "cbor")).unwrap();
        assert_eq!(checked.invite, invite);
        assert_eq!(checked.bad_roster, 0);
    }
}

#[test]
fn read_share() {
    for v in list(&vectors(), "read_share") {
        let text = v["cap_b64"].as_str().unwrap();
        let raw = arr(v, "raw");
        let cap = ReadCap::from_raw(&raw).unwrap();
        assert_eq!(cap, ReadCap::from(&self::cap(v)));
        assert_eq!(cap.to_base64(), text);
        assert_eq!(BASE64URL_NOPAD.encode(&raw), text);
        let link: Link = v["uri"].as_str().unwrap().parse().unwrap();
        assert_eq!(link.cap, cap);
        assert_eq!(link.server(), Some("http://[::1]:8080/ddd"));
        assert_eq!(link.hint(), Some("chat.invite"));
        let now = v["now"].as_str().unwrap().parse().unwrap();
        let caps = ddd_dto::Capabilities {
            max_blob_size: 1024,
            max_blob_lifetime: 2000,
            max_ref_lifetime: 1000,
        };
        let reference = Ref::decode(&hex(v, "ref")).unwrap();
        assert_eq!((reference.seq, reference.expire_at), (0, now + 940));
        let ok = |body| Response {
            status: 200,
            body,
            ..Response::default()
        };
        let Step::Next(fetch) = Fetch::new(cap, caps, now).read(&ok(hex(v, "ref"))).unwrap() else {
            panic!("needs blob")
        };
        let Step::Done(plain) = fetch.read(&ok(hex(v, "blob"))).unwrap() else {
            panic!("finished")
        };
        assert_eq!(plain, Some(hex(v, "plaintext")));
    }
}

#[test]
fn message() {
    for v in list(&vectors(), "message") {
        let c = cap(v);
        let int = |key: &str| v[key].as_str().unwrap().parse().unwrap();
        let m = Message {
            n: int("n"),
            time: int("time"),
            prev: digest(v, "prev"),
            body: {
                let body = v["body"].as_array().unwrap();
                let data = HEXLOWER
                    .decode(body[1].as_str().unwrap().as_bytes())
                    .unwrap();
                match body[0].as_u64().unwrap() {
                    0 => Body::Text(data),
                    1 => Body::intro(ChatCert::from_bytes(&data).unwrap()),
                    _ => panic!("bad tag"),
                }
            },
        };
        assert_eq!(m.to_cbor(), hex(v, "cbor"));
        assert_eq!(Message::from_cbor(&hex(v, "cbor")), Some(m.clone()));
        let blob = m.seal(&c, arr(v, "nonce"));
        assert_eq!(blob, hex(v, "blob"));
        assert_eq!(Digest::of(&blob).0[..], hex(v, "digest"));
        assert_eq!(Message::open(&ReadCap::from(&c), &blob), Some(m));
    }
}
