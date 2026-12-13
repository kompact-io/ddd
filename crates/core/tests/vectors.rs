//! Checks `vectors/ddd-v1.json` (see `vectors/README.md`): the file is what
//! the generator prints, and every vector holds when recomputed here from
//! its inputs alone.

use data_encoding::HEXLOWER;
use ddd_core::encoding::b64url_encode;
use ddd_core::{Digest, Ref, RefSigned, SigningKey};
use serde_json::Value as Json;

#[allow(dead_code)]
#[path = "../examples/vectors.rs"]
mod generator;

const VECTORS: &str = include_str!("../../../vectors/ddd-v1.json");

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

fn num(v: &Json, key: &str) -> u64 {
    v[key].as_str().unwrap().parse().unwrap()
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
fn version() {
    assert_eq!(vectors()["version"], ddd_core::PROTOCOL);
}

#[test]
fn blobs() {
    for b in list(&vectors(), "blobs") {
        let d = Digest::of(&hex(b, "body"));
        assert_eq!(d.0.to_vec(), hex(b, "digest"));
        assert_eq!(d.to_string(), b["digest_b64"]);
    }
}

#[test]
fn refs() {
    for v in list(&vectors(), "refs") {
        let key = SigningKey::from_bytes(&hex(v, "seed").try_into().unwrap());
        let signed = RefSigned {
            seq: num(v, "seq"),
            expire_at: num(v, "expire_at"),
            payload: hex(v, "payload").try_into().unwrap(),
        };
        assert_eq!(signed.to_bytes(), hex(v, "signed"));
        let r = signed.sign(&key);
        assert_eq!(r.author.as_bytes().to_vec(), hex(v, "author"));
        assert_eq!(b64url_encode(r.author.as_bytes()), v["author_b64"]);
        assert_eq!(r.sig.to_bytes().to_vec(), hex(v, "sig"));
        assert_eq!(r.encode().to_vec(), hex(v, "ref"));
        let got = Ref::decode(&hex(v, "ref")).unwrap();
        assert_eq!(got, r);
        assert_eq!(got.verify(num(v, "now"), num(v, "max_lifetime")), Ok(()));
    }
}

#[test]
fn rejects() {
    for v in list(&vectors(), "reject") {
        let got = match Ref::decode(&hex(v, "ref")) {
            Err(_) => "Decode".to_string(),
            Ok(r) => match r.verify(num(v, "now"), num(v, "max_lifetime")) {
                Err(e) => format!("{e:?}"),
                Ok(()) => "Ok".to_string(),
            },
        };
        assert_eq!(got, v["error"], "{}", v["comment"]);
    }
}
