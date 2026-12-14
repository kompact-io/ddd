//! Read Sharing (Linking, `docs/pattern-read-sharing.md`): exchange a read cap
//! to a one-shot sealed share. Routing and hints are unauthenticated.

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;
use core::{fmt, str::FromStr};

use data_encoding::BASE64URL_NOPAD;
use ddd_core::{Digest, Ref, RefSigned, VerifyError, refs};
use ddd_dto::{Capabilities, Precondition};
use fluent_uri::Uri;
use fluent_uri::pct_enc::{EStr, EString, encoder::Data};

use super::capability::{NONCE_LEN, ReadCap, SEAL_OVERHEAD, Seed, WriteCap};
use super::pointer::{self, Pointer};
use super::{Error, Operation, Step};
use crate::proto::{self, Request, Response};

pub const PREFIX: &str = "ddd:v1:read:";
pub const RAW_LEN: usize = 64;
/// Client policy: at most one day, shortened for the deployment's limits.
pub const LIFETIME: u64 = 24 * 3600;

impl ReadCap {
    pub fn to_raw(&self) -> [u8; RAW_LEN] {
        let mut raw = [0; RAW_LEN];
        raw[..32].copy_from_slice(self.key.as_bytes());
        raw[32..].copy_from_slice(&self.seed.0);
        raw
    }

    pub fn from_raw(raw: &[u8; RAW_LEN]) -> Option<Self> {
        let (author, seed) = raw.split_first_chunk::<32>()?;
        let key = refs::author(author).ok().filter(|k| !k.is_weak())?;
        Some(Self {
            key,
            seed: Seed(seed.try_into().ok()?),
        })
    }

    pub fn to_base64(&self) -> String {
        BASE64URL_NOPAD.encode(&self.to_raw())
    }

    pub fn from_base64(text: &str) -> Option<Self> {
        let mut raw = [0; RAW_LEN];
        if text.len() != 86 {
            return None;
        }
        BASE64URL_NOPAD.decode_mut(text.as_bytes(), &mut raw).ok()?;
        Self::from_raw(&raw)
    }
}

/// A read cap with optional, unauthenticated routing metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub cap: ReadCap,
    server: Option<String>,
    hint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkError;

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a read share code")
    }
}

impl core::error::Error for LinkError {}

impl Link {
    pub fn new(
        cap: ReadCap,
        server: Option<String>,
        hint: Option<String>,
    ) -> Result<Self, LinkError> {
        if server.as_deref().is_some_and(|s| !valid_server(s))
            || hint.as_deref().is_some_and(str::is_empty)
        {
            return Err(LinkError);
        }
        Ok(Self { cap, server, hint })
    }

    pub fn server(&self) -> Option<&str> {
        self.server.as_deref()
    }

    pub fn hint(&self) -> Option<&str> {
        self.hint.as_deref()
    }
}

/// Syntax only; callers must also apply their connection policy.
pub fn valid_server(server: &str) -> bool {
    Uri::parse(server).is_ok_and(|uri| {
        let scheme = uri.scheme().as_str();
        (scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http"))
            && uri.authority().is_some_and(|a| {
                !a.host().is_empty() && a.userinfo().is_none() && a.port_to_u16().is_ok()
            })
            && uri.query().is_none()
            && uri.fragment().is_none()
    })
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIX}{}", self.cap.to_base64())?;
        let mut sep = '?';
        for (name, value) in [("server", &self.server), ("hint", &self.hint)] {
            if let Some(value) = value {
                let mut encoded = EString::<Data>::new();
                encoded.encode_str::<Data>(value);
                write!(f, "{sep}{name}={}", encoded.as_str())?;
                sep = '&';
            }
        }
        Ok(())
    }
}

impl FromStr for Link {
    type Err = LinkError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (cap, query) = match text.strip_prefix(PREFIX) {
            Some(uri) => uri
                .split_once('?')
                .map_or((uri, None), |(c, q)| (c, Some(q))),
            None => (text, None),
        };
        let cap = ReadCap::from_base64(cap).ok_or(LinkError)?;
        let mut link = Link {
            cap,
            server: None,
            hint: None,
        };
        if let Some(query) = query {
            let mut seen = BTreeSet::new();
            for pair in query.split('&') {
                let (name, value) = pair.split_once('=').ok_or(LinkError)?;
                let mut chars = name.bytes();
                if !chars.next().is_some_and(|b| b.is_ascii_lowercase())
                    || !chars.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                    || !seen.insert(name)
                    || value.is_empty()
                {
                    return Err(LinkError);
                }
                let value = EStr::<Data>::new(value).ok_or(LinkError)?;
                let value = value.decode().to_string().map_err(|_| LinkError)?;
                match name {
                    "server" if valid_server(&value) => link.server = Some(value.into_owned()),
                    "server" => return Err(LinkError),
                    "hint" => link.hint = Some(value.into_owned()),
                    _ => {}
                }
            }
        }
        Ok(link)
    }
}

/// Publish one share. Supply a fresh signing key, seed and two nonces.
/// Only a completed operation hands back the read cap.
#[derive(Debug)]
pub struct Publish {
    cap: ReadCap,
    blob: Option<Vec<u8>>,
    reference: Ref,
}

impl Publish {
    pub fn new(
        cap: WriteCap,
        caps: Capabilities,
        plaintext: &[u8],
        now: u64,
        [blob_nonce, pointer_nonce]: [[u8; NONCE_LEN]; 2],
    ) -> Result<Self, Error> {
        let max = caps
            .max_ref_lifetime
            .min(caps.max_blob_lifetime)
            .min(LIFETIME);
        let expire_at = now.saturating_add(max - pointer::SKEW.min(max / 10));
        let size = plaintext
            .len()
            .checked_add(SEAL_OVERHEAD)
            .ok_or(Error::TooLarge)?;
        proto::check_blob(&caps, size, expire_at, now)?;
        let blob = cap.seed.seal(&cap.author(), plaintext, blob_nonce);
        let reference = RefSigned {
            seq: 0,
            expire_at,
            payload: Pointer::new(&cap, &Digest::of(&blob), pointer_nonce).to_payload(),
        }
        .sign(&cap.key);
        proto::check_ref(&caps, &reference, now)?;
        Ok(Self {
            cap: ReadCap::from(&cap),
            blob: Some(blob),
            reference,
        })
    }
}

impl Operation for Publish {
    type Output = ReadCap;

    fn request(&self) -> Request {
        match &self.blob {
            Some(blob) => proto::put_blob(blob.clone(), self.reference.expire_at),
            None => proto::put_ref(&self.reference, Some(Precondition::IfNoneMatch)),
        }
    }

    fn read(mut self, resp: &Response) -> Result<Step<Self, ReadCap>, Error> {
        proto::read_put(resp)?;
        if self.blob.take().is_some() {
            Ok(Step::Next(self))
        } else {
            Ok(Step::Done(self.cap))
        }
    }
}

/// Follow and open a share. `None` means missing or expired.
#[derive(Debug)]
pub struct Fetch {
    cap: ReadCap,
    caps: Capabilities,
    now: u64,
    target: Option<Digest>,
}

impl Fetch {
    pub fn new(cap: ReadCap, caps: Capabilities, now: u64) -> Self {
        Self {
            cap,
            caps,
            now,
            target: None,
        }
    }
}

impl Operation for Fetch {
    type Output = Option<Vec<u8>>;

    fn request(&self) -> Request {
        match &self.target {
            Some(target) => proto::get_blob(target),
            None => proto::get_ref(&self.cap.key),
        }
    }

    fn read(mut self, resp: &Response) -> Result<Step<Self, Self::Output>, Error> {
        if let Some(target) = self.target {
            let plaintext = proto::read_blob(resp, &target)?
                .map(|blob| self.cap.seed.open(&self.cap.key, blob).ok_or(Error::Open))
                .transpose()?;
            return Ok(Step::Done(plaintext));
        }
        match pointer::open_ref(resp, &self.cap, &self.caps, self.now) {
            Ok(None) | Err(Error::Proto(proto::Error::Ref(VerifyError::Expired))) => {
                Ok(Step::Done(None))
            }
            Ok(Some((_, target))) => {
                self.target = Some(target);
                Ok(Step::Next(self))
            }
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::format;

    use ddd_core::SigningKey;

    use super::*;

    fn write_cap() -> WriteCap {
        WriteCap {
            key: SigningKey::from_bytes(&[1; 32]),
            seed: Seed([2; 32]),
        }
    }

    #[test]
    fn representations() {
        let cap = ReadCap::from(&write_cap());
        let bare = cap.to_base64();
        assert_eq!(bare.len(), 86);
        assert_eq!(ReadCap::from_raw(&cap.to_raw()), Some(cap.clone()));
        assert_eq!(bare.parse::<Link>().unwrap().cap, cap);
        let uri = format!("{PREFIX}{bare}");
        let link: Link = format!(
            "{uri}?server=https%3a%2f%2fddd.example%2Fa&hint=chat.invite&x-extra=%CE%BB%26"
        )
        .parse()
        .unwrap();
        assert_eq!(link.server.as_deref(), Some("https://ddd.example/a"));
        assert_eq!(link.hint.as_deref(), Some("chat.invite"));
        assert_eq!(
            link.to_string(),
            format!("{uri}?server=https%3A%2F%2Fddd.example%2Fa&hint=chat.invite")
        );
        assert_eq!(uri.parse::<Link>().unwrap().cap, cap);
        for suffix in [
            "?",
            "?x",
            "?x=",
            "?x=y&",
            "?x=y&&z=w",
            "?x=y&x=z",
            "?X=y",
            "?1x=y",
            "?a_b=y",
            "?x=%",
            "?x=%XY",
            "?x=%FF",
            "?x=λ",
            "?x=a:b",
            "?x=a+b",
            "?x=y#fragment",
            "#",
            "?server=ftp%3A%2F%2Fddd.example",
            "?server=https%3A%2F%2F%40ddd.example",
            "?server=https%3A%2F%2Fddd.example%3F",
            "?server=https%3A%2F%2Fddd.example%23",
        ] {
            assert_eq!(
                format!("{uri}{suffix}").parse::<Link>(),
                Err(LinkError),
                "{suffix}"
            );
        }
        for invalid in [
            format!("{bare}="),
            format!("{bare}?hint=x"),
            format!("{}B", &bare[..85]),
        ] {
            assert_eq!(invalid.parse::<Link>(), Err(LinkError));
        }
    }

    #[test]
    fn publish_blob_then_new_ref() {
        let caps = Capabilities {
            max_blob_size: 1024,
            max_blob_lifetime: 30 * LIFETIME,
            max_ref_lifetime: 30 * LIFETIME,
        };
        let now = 1_800_000_000;
        let write = write_cap();
        let p = Publish::new(write.clone(), caps, b"share", now, [[3; 24], [4; 24]]).unwrap();
        let blob = write.seed.seal(&write.author(), b"share", [3; 24]);
        let expires = now + LIFETIME - pointer::SKEW;
        assert_eq!(p.request(), proto::put_blob(blob.clone(), expires));
        let ok = Response {
            status: 204,
            ..Response::default()
        };
        let Step::Next(p) = p.read(&ok).unwrap() else {
            panic!("needs ref")
        };
        let put = p.request();
        assert!(put.headers.contains(&Precondition::IfNoneMatch.header()));
        let r = Ref::decode(&put.body).unwrap();
        let cap = ReadCap::from(&write);
        assert_eq!((r.seq, r.expire_at), (0, expires));
        assert_eq!(
            Pointer::from_payload(&r.payload).open(&cap),
            Some(Digest::of(&blob))
        );
        let Step::Done(out) = p.read(&ok).unwrap() else {
            panic!("finished")
        };
        assert_eq!(out, cap);
    }
}
