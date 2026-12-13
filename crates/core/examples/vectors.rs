//! Generates the test vectors, `vectors/ddd-v1.json`:
//!
//! ```sh
//! cargo run -q -p ddd-core --example vectors > vectors/ddd-v1.json
//! ```
//!
//! Deterministic: keys come from fixed seeds and Ed25519 signatures are
//! deterministic. Each rejection is checked here to fail as it says.

use data_encoding::HEXLOWER;
use ddd_core::ed25519_dalek::Verifier;
use ddd_core::encoding::b64url_encode;
use ddd_core::refs::{PAYLOAD_LEN, SIG_LABEL};
use ddd_core::{Digest, Ref, RefSigned, SigningKey};
use serde_json::{Value as Json, json};
use sha2::{Digest as _, Sha512};

const NOW: u64 = 1_800_000_000;
const MAX: u64 = 30 * 24 * 3600;

/// Seeds of RFC 8032 §7.1 TEST 1 and TEST 2.
const SEEDS: [&str; 2] = [
    "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
    "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
];

fn hex(b: &[u8]) -> Json {
    HEXLOWER.encode(b).into()
}

/// u64s are decimal strings: JSON numbers lose precision past 2^53 in JS.
fn num(n: u64) -> Json {
    n.to_string().into()
}

fn key(seed: &str) -> SigningKey {
    let seed = HEXLOWER.decode(seed.as_bytes()).unwrap();
    SigningKey::from_bytes(&seed.try_into().unwrap())
}

fn blobs() -> Json {
    let thousand: Vec<u8> = (0..1000).map(|i| i as u8).collect();
    let bodies: [&[u8]; 3] = [b"", b"abc", &thousand];
    (bodies.iter())
        .map(|body| {
            let d = Digest::of(body);
            json!({ "body": hex(body), "digest": hex(&d.0), "digest_b64": d.to_string() })
        })
        .collect()
}

fn good_refs() -> Json {
    let cases = [
        (SEEDS[0], 0, NOW + 3600, [0; PAYLOAD_LEN]),
        (SEEDS[1], 1, NOW + MAX, core::array::from_fn(|i| i as u8)),
        (SEEDS[0], u64::MAX, NOW + 1, [0xff; PAYLOAD_LEN]),
    ];
    (cases.into_iter())
        .map(|(seed, seq, expire_at, payload)| {
            let signed = RefSigned {
                seq,
                expire_at,
                payload,
            };
            let r = signed.sign(&key(seed));
            r.verify(NOW, MAX).unwrap();
            json!({
                "seed": seed,
                "author": hex(r.author.as_bytes()),
                "author_b64": b64url_encode(r.author.as_bytes()),
                "seq": num(seq),
                "expire_at": num(expire_at),
                "payload": hex(&payload),
                "signed": hex(&signed.to_bytes()),
                "sig": hex(&r.sig.to_bytes()),
                "ref": hex(&r.encode()),
                "now": num(NOW),
                "max_lifetime": num(MAX),
            })
        })
        .collect()
}

/// 32 bytes filled with `fill`, then `first` and `last` at the ends.
fn point(first: u8, fill: u8, last: u8) -> [u8; 32] {
    let mut p = [fill; 32];
    p[0] = first;
    p[31] = last;
    p
}

/// What the rejected refs sign, but for the payload.
fn signed(payload: [u8; PAYLOAD_LEN]) -> RefSigned {
    RefSigned {
        seq: 1,
        expire_at: NOW + 3600,
        payload,
    }
}

/// The encoding of a ref with fields of our choosing, signature included.
fn forged(author: [u8; 32], payload: [u8; PAYLOAD_LEN], sig: [u8; 64]) -> Vec<u8> {
    let fields = &signed(payload).to_bytes()[SIG_LABEL.len()..];
    [&author[..], fields, &sig].concat()
}

/// Cofactorless (lax) verification, which the small-order vectors pass
/// and strict verification must refuse.
fn lax_ok(bytes: &[u8]) -> bool {
    let r = Ref::decode(bytes).unwrap();
    r.author.verify(&r.signed().to_bytes(), &r.sig).is_ok()
}

fn rejects() -> Json {
    let k = key(SEEDS[0]);
    let a = k.verifying_key().to_bytes();
    let zeros = [0; PAYLOAD_LEN];
    let good = signed(zeros).sign(&k).encode().to_vec();
    let sig: [u8; 64] = good[good.len() - 64..].try_into().unwrap();

    // Small-order keys with R = identity, S = 0 pass lax verification when
    // [k]A is the identity: always for the identity, for the order-2 key
    // only when k is even, so pick a payload that makes it so.
    let identity = point(0x01, 0x00, 0x00);
    let ident_sig: [u8; 64] = [&identity[..], &[0; 32]].concat().try_into().unwrap();
    let order2 = (0u8..)
        .map(|b| forged(point(0xec, 0xff, 0x7f), [b; PAYLOAD_LEN], ident_sig))
        .find(|r| lax_ok(r))
        .unwrap();

    // A good key, R = identity and S = k·a: passes lax verification.
    let small_r = {
        let h = Sha512::new()
            .chain_update(identity)
            .chain_update(a)
            .chain_update(signed(zeros).to_bytes());
        let k_scalar = curve25519_dalek::Scalar::from_bytes_mod_order_wide(&h.finalize().into());
        let mut sig = ident_sig;
        sig[32..].copy_from_slice(&(k_scalar * k.to_scalar()).to_bytes());
        forged(a, zeros, sig)
    };

    // S + ℓ: the same signature, S not reduced.
    let high_s = {
        const ELL: [u8; 32] = [
            0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9,
            0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
        ];
        let mut s = sig;
        let mut carry = 0u16;
        for i in 0..32 {
            let v = u16::from(s[32 + i]) + u16::from(ELL[i]) + carry;
            s[32 + i] = v as u8;
            carry = v >> 8;
        }
        forged(a, zeros, s)
    };

    let small_key = forged(identity, zeros, ident_sig);
    for r in [&small_key, &order2, &small_r] {
        assert!(lax_ok(r));
    }
    let mut flipped = good.clone();
    flipped[48] ^= 1;
    let other = [&key(SEEDS[1]).verifying_key().to_bytes()[..], &good[32..]].concat();
    // y = p + 3: decompresses, but is not the canonical encoding.
    let non_canonical = forged(point(0xf0, 0xff, 0x7f), zeros, sig);

    let cases = [
        ("183 bytes", good[1..].to_vec(), NOW, MAX, "Decode"),
        ("185 bytes", [&good[..], &[0]].concat(), NOW, MAX, "Decode"),
        (
            "non-canonical author (y = p + 3)",
            non_canonical,
            NOW,
            MAX,
            "Decode",
        ),
        (
            "small-order author (identity), R = identity, S = 0",
            small_key,
            NOW,
            MAX,
            "Signature",
        ),
        (
            "small-order author (order 2), R = identity, S = 0",
            order2,
            NOW,
            MAX,
            "Signature",
        ),
        (
            "small-order R (identity), S = k·a",
            small_r,
            NOW,
            MAX,
            "Signature",
        ),
        ("non-canonical S (S + ℓ)", high_s, NOW, MAX, "Signature"),
        ("payload changed", flipped, NOW, MAX, "Signature"),
        ("author changed", other, NOW, MAX, "Signature"),
        (
            "expired: now = expire_at",
            good.clone(),
            NOW + 3600,
            MAX,
            "Expired",
        ),
        (
            "expire_at beyond the maximum lifetime",
            good,
            NOW,
            3599,
            "TooFarAhead",
        ),
    ];
    (cases.into_iter())
        .map(|(comment, r, now, max, want)| {
            let got = match Ref::decode(&r) {
                Err(_) => "Decode".to_string(),
                Ok(r) => format!("{:?}", r.verify(now, max).expect_err(comment)),
            };
            assert_eq!(got, want, "{comment}");
            json!({
                "comment": comment,
                "ref": hex(&r),
                "now": num(now),
                "max_lifetime": num(max),
                "error": want,
            })
        })
        .collect()
}

/// The whole file, as printed.
pub fn generate() -> String {
    let v = json!({
        "version": ddd_core::PROTOCOL,
        "generated_by": "cargo run -q -p ddd-core --example vectors > vectors/ddd-v1.json",
        "blobs": blobs(),
        "refs": good_refs(),
        "reject": rejects(),
    });
    serde_json::to_string_pretty(&v).unwrap() + "\n"
}

#[allow(dead_code)]
fn main() {
    print!("{}", generate());
}
