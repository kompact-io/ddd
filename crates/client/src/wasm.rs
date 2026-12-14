//! JavaScript bindings (feature `wasm`): the `ddd-wasm` package, through
//! `wasm-bindgen`. What the browser app needs: an identity, chats, and
//! their sans-IO operations, which JS drives with `fetch`:
//!
//! ```js
//! const op = chat.send(caps, "hi", now, nonce(), nonce());
//! for (let req; (req = op.request()); ) {
//!   const r = await fetch(chat.server + req.path, req);
//!   op.read(r.status, r.headers, new Uint8Array(await r.arrayBuffer()));
//! }
//! chat.recordSent(op);
//! ```
//!
//! Bytes are `Uint8Array`s; numbers (`now`, `n`, `time`) are whole Unix
//! seconds or counts; keys and authors are base64url text. Randomness
//! (identity keys, seeds, nonces) and time come from the caller. Errors are
//! JS `Error`s with a message for people; an error from `read` ends the
//! operation.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use ddd_core::encoding::{b64url_decode_32, b64url_encode};
use ddd_core::{SigningKey, VerifyingKey};
use ddd_dto::Capabilities;
use js_sys::Array;
use wasm_bindgen::prelude::*;

use crate::patterns::capability::Seed;
use crate::patterns::chat::{self, Missing};
use crate::patterns::identity::Id;
use crate::patterns::{Error, Operation, Step};
use crate::proto;

type JsResult<T> = Result<T, JsError>;

fn bytes<const N: usize>(b: &[u8], what: &str) -> JsResult<[u8; N]> {
    b.try_into()
        .map_err(|_| JsError::new(&format!("{what}: expected {N} bytes")))
}

/// Whole Unix seconds.
fn secs(now: f64) -> JsResult<u64> {
    if (0.0..9.0e15).contains(&now) && now.fract() == 0.0 {
        Ok(now as u64)
    } else {
        Err(JsError::new("now: expected whole Unix seconds"))
    }
}

fn parse_author(s: &str) -> JsResult<VerifyingKey> {
    let b = b64url_decode_32(s).map_err(|_| JsError::new("not an author"))?;
    VerifyingKey::from_bytes(&b).map_err(|_| JsError::new("not an author"))
}

fn b64(k: &VerifyingKey) -> String {
    b64url_encode(k.as_bytes())
}

/// An identity: a long-lived key pair, from its 32-byte signing key.
#[wasm_bindgen]
pub struct Identity(Id);

#[wasm_bindgen]
impl Identity {
    /// From 32 random bytes (the signing key, to keep secret and stored).
    #[wasm_bindgen(constructor)]
    pub fn new(key: &[u8]) -> JsResult<Identity> {
        Ok(Identity(Id {
            key: SigningKey::from_bytes(&bytes(key, "key")?),
        }))
    }

    /// The identity's verifying key, base64url: how members know you.
    #[wasm_bindgen(getter)]
    pub fn id(&self) -> String {
        b64(&self.0.key.verifying_key())
    }

    /// Whether text has the verifying key format used by `id`.
    #[wasm_bindgen(js_name = isVerifyingIdentity)]
    pub fn is_verifying_identity(text: &str) -> bool {
        b64url_decode_32(text)
            .ok()
            // The certificate decoder uses the same canonical point check.
            .and_then(|bytes| ddd_core::refs::author(&bytes).ok())
            .is_some_and(|key| !key.is_weak())
    }
}

/// A request to send: `fetch(server + path, request)`. `body` is
/// `undefined` for `GET` and `HEAD`.
#[wasm_bindgen(getter_with_clone)]
pub struct Request {
    pub method: String,
    pub path: String,
    /// `[name, value]` pairs.
    pub headers: Array,
    pub body: Option<Vec<u8>>,
}

fn request(r: proto::Request) -> Request {
    let headers = (r.headers.into_iter())
        .map(|(n, v)| Array::of2(&n.into(), &v.into()))
        .collect();
    Request {
        method: r.method.as_str().into(),
        path: r.path,
        headers,
        body: (r.method == proto::Method::Put).then_some(r.body),
    }
}

/// A response from its status, headers (a `Headers`, or any iterable of
/// `[name, value]` pairs) and body.
fn response(status: u16, headers: &JsValue, body: Vec<u8>) -> JsResult<proto::Response> {
    let bad = || JsError::new("headers: expected [name, value] pairs");
    let mut pairs = Vec::new();
    for h in js_sys::try_iter(headers).ok().flatten().ok_or_else(bad)? {
        let h: Array = h.ok().ok_or_else(bad)?.into();
        let (n, v) = (h.get(0).as_string(), h.get(1).as_string());
        pairs.push((n.ok_or_else(bad)?, v.ok_or_else(bad)?));
    }
    Ok(proto::Response {
        status,
        headers: pairs,
        body,
    })
}

/// A server's limits, from `capsRequest()` and `readCaps`.
#[wasm_bindgen]
#[derive(Clone, Copy)]
pub struct Caps(Capabilities);

#[wasm_bindgen]
impl Caps {
    /// The largest blob, in bytes.
    #[wasm_bindgen(getter, js_name = maxBlobSize)]
    pub fn max_blob_size(&self) -> f64 {
        self.0.max_blob_size as f64
    }
}

/// `GET /ddd/v1/`: the server's limits.
#[wasm_bindgen(js_name = capsRequest)]
pub fn caps_request() -> Request {
    request(proto::caps())
}

/// Read the answer to `capsRequest()`.
#[wasm_bindgen(js_name = readCaps)]
pub fn read_caps(status: u16, headers: JsValue, body: Vec<u8>) -> JsResult<Caps> {
    Ok(Caps(proto::read_caps(&response(status, &headers, body)?)?))
}

/// One step of an operation: on `Done`, keep its output.
fn step<O: Operation>(
    op: &mut Option<O>,
    out: &mut Option<O::Output>,
    status: u16,
    headers: &JsValue,
    body: Vec<u8>,
) -> JsResult<()> {
    let o = op.take().ok_or_else(|| JsError::new("finished"))?;
    match o.read(&response(status, headers, body)?)? {
        Step::Next(o) => *op = Some(o),
        Step::Done(o) => *out = Some(o),
    }
    Ok(())
}

/// Sending a message, from `Chat.send`: drive it, then `Chat.recordSent`.
#[wasm_bindgen]
pub struct Sending {
    op: Option<chat::Sending>,
    sent: Option<chat::Sent>,
}

#[wasm_bindgen]
impl Sending {
    /// The request to send next; `undefined` when finished (or failed).
    pub fn request(&self) -> Option<Request> {
        self.op.as_ref().map(|o| request(o.request()))
    }

    /// Read the answer to `request()`. Throws if the send failed, which
    /// ends it (nothing was recorded).
    pub fn read(&mut self, status: u16, headers: JsValue, body: Vec<u8>) -> JsResult<()> {
        step(&mut self.op, &mut self.sent, status, &headers, body)
    }
}

/// A message read and checked.
#[wasm_bindgen(getter_with_clone)]
#[derive(Clone)]
pub struct Message {
    /// The sender's number: 0 for their first, then +1 each.
    pub n: f64,
    /// The sender's clock, Unix seconds: their claim, unchecked.
    pub time: f64,
    /// UTF-8 Markdown, decoded lossily.
    pub text: String,
}

/// What a `Fetch` of a member found (docs/pattern-chat.md "Errors"):
/// messages, what was missing (quiet) and what was bad (loud).
#[wasm_bindgen(getter_with_clone)]
pub struct Fetched {
    /// The member's author.
    pub author: String,
    /// New messages, oldest first.
    pub messages: Vec<Message>,
    /// Whether anything of theirs was held before this fetch.
    pub held: bool,
    /// Missing: `"ref"` (no live ref), `"newest"` (newest message not
    /// stored), `"stale"` (an old ref); `undefined` if not.
    pub missing: Option<String>,
    /// Messages missed before the oldest read.
    pub missed: f64,
    /// The member began again: lost their state, or started over.
    pub restarted: bool,
    /// Bad data, if any: the check that failed. None of it is used.
    pub bad: Option<String>,
}

/// Reading a member's new messages, from `Chat.fetch`: drive it, then
/// `Chat.record`.
#[wasm_bindgen]
pub struct Fetch {
    op: Option<chat::Fetch>,
    done: Option<chat::Fetched>,
}

#[wasm_bindgen]
impl Fetch {
    /// The request to send next; `undefined` when finished (or failed).
    pub fn request(&self) -> Option<Request> {
        self.op.as_ref().map(|o| request(o.request()))
    }

    /// Read the answer to `request()`. Throws only if a request failed
    /// (missing and bad data finish it), which ends it.
    pub fn read(&mut self, status: u16, headers: JsValue, body: Vec<u8>) -> JsResult<()> {
        step(&mut self.op, &mut self.done, status, &headers, body)
    }

    /// What it found, once finished.
    pub fn result(&self) -> Option<Fetched> {
        let f = self.done.as_ref()?;
        let messages = (f.messages.iter())
            .map(|m| Message {
                n: m.n as f64,
                time: m.time as f64,
                text: m.text(),
            })
            .collect();
        let missing = f.missing.map(|m| match m {
            Missing::Ref => "ref",
            Missing::Newest(_) => "newest",
            Missing::Stale => "stale",
        });
        Some(Fetched {
            author: b64(&f.author),
            messages,
            held: f.from.is_some(),
            missing: missing.map(Into::into),
            missed: f.missed as f64,
            restarted: f.restarted,
            bad: f.bad.as_ref().map(Error::to_string),
        })
    }
}

/// A member: their identity and their author in the chat.
#[wasm_bindgen(getter_with_clone)]
pub struct Member {
    pub id: String,
    pub author: String,
}

/// A chat as you keep it (docs/pattern-chat.md). Store `toBytes()`; it
/// doesn't hold your identity.
#[wasm_bindgen]
pub struct Chat(chat::Chat);

#[wasm_bindgen]
impl Chat {
    /// A new chat on `server` under `seed` (32 random bytes), with no one
    /// else yet.
    pub fn start(id: &Identity, seed: &[u8], server: String) -> JsResult<Chat> {
        let seed = Seed(bytes(seed, "seed")?);
        Ok(Chat(chat::Chat::start(&id.0, seed, server)))
    }

    /// Join the chat of a setup's text, its giver the first member. Throws
    /// if it isn't a setup or its certificate doesn't verify.
    pub fn join(id: &Identity, setup: &str) -> JsResult<Chat> {
        Ok(Chat(chat::Chat::join(&id.0, setup.trim().parse()?)?))
    }

    /// From `toBytes()`, as `id` sees it.
    #[wasm_bindgen(js_name = fromBytes)]
    pub fn from_bytes(id: &Identity, bytes: &[u8]) -> JsResult<Chat> {
        chat::Chat::from_bytes(&id.0, bytes)
            .map(Chat)
            .ok_or_else(|| JsError::new("not a chat"))
    }

    /// The chat's state: CBOR, as docs/pattern-chat.md gives it.
    #[wasm_bindgen(js_name = toBytes)]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.to_bytes()
    }

    /// The server's base URL.
    #[wasm_bindgen(getter)]
    pub fn server(&self) -> String {
        self.0.server.clone()
    }

    /// Change the configured server, keeping membership and message cursors.
    #[wasm_bindgen(setter)]
    pub fn set_server(&mut self, server: String) {
        self.0.server = server;
    }

    /// Your author in this chat: one per identity and chat, so a key for
    /// it.
    #[wasm_bindgen(getter)]
    pub fn author(&self) -> String {
        b64(&self.0.me.author())
    }

    /// Your setup's text, to show to a new member.
    pub fn setup(&self) -> String {
        self.0.setup().to_string()
    }

    /// Add the giver of a setup's text. Throws if it isn't a setup, its
    /// certificate doesn't verify, or it's for another chat or server.
    pub fn add(&mut self, setup: &str) -> JsResult<()> {
        Ok(self.0.add(setup.trim().parse()?)?)
    }

    /// Everyone else, in the order added.
    pub fn members(&self) -> Vec<Member> {
        (self.0.members.iter())
            .map(|m| Member {
                id: b64(&m.cert.id),
                author: b64(&m.cert.author),
            })
            .collect()
    }

    /// Send `text` (Markdown) at `now`; `nonce1` and `nonce2` are 24
    /// random bytes each. Throws if it can't fit in one blob.
    pub fn send(
        &self,
        caps: &Caps,
        text: &str,
        now: f64,
        nonce1: &[u8],
        nonce2: &[u8],
    ) -> JsResult<Sending> {
        let nonces = [bytes(nonce1, "nonce1")?, bytes(nonce2, "nonce2")?];
        Ok(Sending {
            op: Some(self.0.send(caps.0, text, secs(now)?, nonces)?),
            sent: None,
        })
    }

    /// Record a finished `Sending` as your newest message sent. Throws if
    /// it didn't finish.
    #[wasm_bindgen(js_name = recordSent)]
    pub fn record_sent(&mut self, s: &Sending) -> JsResult<()> {
        let sent = s.sent.as_ref().ok_or_else(|| JsError::new("not sent"))?;
        self.0.record_sent(sent);
        Ok(())
    }

    /// Read the member with `author`'s new messages at `now`, at most
    /// `limit`. Throws if they aren't a member.
    pub fn fetch(&self, author: &str, caps: &Caps, now: f64, limit: u32) -> JsResult<Fetch> {
        let op = self
            .0
            .fetch(&parse_author(author)?, caps.0, secs(now)?, limit as usize);
        Ok(Fetch {
            op: Some(op.ok_or_else(|| JsError::new("not a member"))?),
            done: None,
        })
    }

    /// Record a finished `Fetch`: `false`, changing nothing, if it didn't
    /// finish, the member is gone, or what is held of them changed since
    /// it began (another tab recorded it first: drop its messages).
    pub fn record(&mut self, f: &Fetch) -> bool {
        f.done.as_ref().is_some_and(|f| self.0.record(f))
    }
}
