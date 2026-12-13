//! Checks `vectors/ddd-v1-patterns.json` (see `vectors/README.md`): the
//! file is what the generator prints, and every vector holds when
//! recomputed here from its inputs alone.

use data_encoding::{BASE64URL_NOPAD, HEXLOWER};
use ddd_client::patterns::capability::{KEY_LABEL, ReadCap, Seed, WriteCap};
use ddd_client::patterns::chat::{Message, Setup};
use ddd_client::patterns::feed::Entry;
use ddd_client::patterns::identity::{AUTHOR_LABEL, CERT_LABEL, Cert, Id};
use ddd_client::patterns::pointer::Pointer;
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
fn setup() {
    for v in list(&vectors(), "setup") {
        let text = v["text"].as_str().unwrap();
        let s = Setup {
            seed: Seed(arr(v, "seed")),
            cert: Cert::from_bytes(&arr(v, "cert")).unwrap(),
            server: v["server"].as_str().unwrap().into(),
        };
        assert!(s.cert.verify());
        // Both ways: the setup's text, and the text's setup.
        assert_eq!(s.to_string(), text);
        assert_eq!(text.parse(), Ok(s));
        let data = [&hex(v, "seed")[..], &hex(v, "cert")].concat();
        let want = format!("ddd:v1:chat:{}:", BASE64URL_NOPAD.encode(&data));
        assert_eq!(text.strip_prefix(&want), v["server"].as_str());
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
            text: hex(v, "text"),
        };
        assert_eq!(m.to_cbor(), hex(v, "cbor"));
        assert_eq!(Message::from_cbor(&hex(v, "cbor")), Some(m.clone()));
        let blob = m.seal(&c, arr(v, "nonce"));
        assert_eq!(blob, hex(v, "blob"));
        assert_eq!(Digest::of(&blob).0[..], hex(v, "digest"));
        assert_eq!(Message::open(&ReadCap::from(&c), &blob), Some(m));
    }
}
