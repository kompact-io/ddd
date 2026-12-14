//! Chat (`docs/pattern-chat.md`): a seed shared by a few members, each
//! writing one pointer to their newest message, which names the one
//! before.
//!
//! | Operation | Does | Finishes with |
//! | --- | --- | --- |
//! | [`Chat::send`] ([`Sending`]) | `GET` your ref (and its target, if another device sent it), `PUT` the new message and the ref | [`Sent`], for [`Chat::record_sent`] |
//! | [`Chat::fetch`] ([`Fetch`]) | `GET` a member's ref, then their messages back to one held | [`Fetched`], for [`Chat::record`] |
//!
//! The server keeps nothing for sure: a client relies on its own state,
//! and reading finishes with what was **missing** (no ref, a stale one,
//! a missing message: [`Fetched::missing`], [`Fetched::missed`]) and
//! what was **bad** (failed a check: [`Fetched::bad`]), never an error
//! for either. Only a failed request is an error.
//!
//! A chat's local state ([`Chat::to_bytes`]) is the CBOR array
//! `[seed, server, sent, [[cert, held], …]]`: `seed` 32 bytes, `server`
//! text, `cert` 192 bytes; `sent` (your newest message sent) and `held`
//! (the member's newest held) null or a [`Last`] as `[n, time, digest]`.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use ddd_core::{Digest, Ref, RefSigned, VerifyError, VerifyingKey};
use ddd_dto::{Capabilities, Precondition, Status};
use minicbor::bytes::ByteArray;
use minicbor::encode::{self, Write};
use minicbor::{Decoder, Encoder, decode};

use super::capability::{NONCE_LEN, ReadCap, SEAL_OVERHEAD, Seed, WriteCap};
use super::identity::Id;
use super::pointer::{self, Pointer};
use super::{Error, Operation, Step};
use crate::proto::{self, Request, Response};

mod invite;
pub use invite::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Text(Vec<u8>),
    Intro(Box<ChatCert>),
}

impl Body {
    pub fn intro(cert: ChatCert) -> Self {
        Self::Intro(Box::new(cert))
    }
}

/// One message. Its blob is `seed.seal(author, cbor(message))`, where
/// `cbor(message)` is the CBOR array `[n, time, prev, body]` (null for
/// `None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// 0 for a member's first, then +1 each.
    pub n: u64,
    /// The sender's clock, Unix seconds; unchecked.
    pub time: u64,
    /// The member's previous message, if stored.
    pub prev: Option<Digest>,
    pub body: Body,
}

impl Message {
    /// `[n, time, prev, body]` in CBOR.
    pub fn to_cbor(&self) -> Vec<u8> {
        let mut e = Encoder::new(Vec::new());
        (e.array(4).and_then(|e| e.u64(self.n)))
            .and_then(|e| e.u64(self.time))
            .and_then(|e| e.encode(self.prev.map(|d| ByteArray::from(d.0))))
            .and_then(|e| e.array(2))
            .and_then(|e| match &self.body {
                Body::Text(text) => e.u8(0)?.bytes(text),
                Body::Intro(cert) => e.u8(1)?.bytes(&cert.to_bytes()),
            })
            .expect("writing to a Vec doesn't fail");
        e.into_writer()
    }

    /// Exactly one `[n, time, prev, body]`, with no trailing bytes.
    /// An Intro's certificate still needs verification in its chat.
    pub fn from_cbor(bytes: &[u8]) -> Option<Message> {
        let mut d = Decoder::new(bytes);
        if d.array().ok()? != Some(4) {
            return None;
        }
        let m = Message {
            n: d.u64().ok()?,
            time: d.u64().ok()?,
            prev: (d.decode::<Option<ByteArray<32>>>().ok()?).map(|b| Digest(b.into())),
            body: {
                if d.array().ok()? != Some(2) {
                    return None;
                }
                match d.u8().ok()? {
                    0 => Body::Text(d.bytes().ok()?.to_vec()),
                    1 => Body::intro(ChatCert::from_bytes(d.bytes().ok()?)?),
                    _ => return None,
                }
            },
        };
        (d.position() == bytes.len()).then_some(m)
    }

    /// The blob: sealed under `cap`'s seed and author.
    pub fn seal(&self, cap: &WriteCap, nonce: [u8; NONCE_LEN]) -> Vec<u8> {
        cap.seed.seal(&cap.author(), &self.to_cbor(), nonce)
    }

    /// Open a blob sealed under `cap`.
    pub fn open(cap: &ReadCap, blob: &[u8]) -> Option<Message> {
        let m = Message::from_cbor(&cap.seed.open(&cap.key, blob)?)?;
        m.body.valid(&cap.seed).then_some(m)
    }

    /// The text, decoded lossily: invalid bytes become U+FFFD.
    pub fn text(&self) -> Option<String> {
        match &self.body {
            Body::Text(text) => Some(String::from_utf8_lossy(text).into_owned()),
            Body::Intro(_) => None,
        }
    }
}

impl Body {
    fn valid(&self, seed: &Seed) -> bool {
        match self {
            Body::Text(_) => true,
            Body::Intro(cert) => cert.verify(&chat_id(seed)),
        }
    }
}

/// A message, by its number, time and blob's digest: a member's newest
/// held, or your newest sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Last {
    /// Its `n`.
    pub n: u64,
    /// Its `time`.
    pub time: u64,
    /// Its blob's digest.
    pub digest: Digest,
}

impl Last {
    /// The message `m`, whose blob's digest is `digest`.
    pub fn of(digest: Digest, m: &Message) -> Last {
        Last {
            n: m.n,
            time: m.time,
            digest,
        }
    }
}

/// The `n` after `last`: 0 without it.
fn after(last: Option<Last>) -> u64 {
    last.map_or(0, |l| l.n.saturating_add(1))
}

/// An accepted member and their newest message held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Who they are, and their author in this chat.
    pub cert: ChatCert,
    /// Their newest message held, if any.
    pub held: Option<Last>,
}

/// One chat, as one member sees it. Membership is local.
#[derive(Debug, Clone)]
pub struct Chat {
    /// Writes your own ref: `Id::write_cap(seed)`.
    pub me: WriteCap,
    /// Your certificate for `me`.
    pub cert: ChatCert,
    /// The server's base URL.
    pub server: String,
    /// Your newest message sent, if any: see [`Chat::record_sent`].
    pub sent: Option<Last>,
    /// Everyone else, each by their author (`cert.author`).
    pub members: Vec<Member>,
}

impl Chat {
    /// A new chat on `server`, under a fresh random `seed`, with no one
    /// else yet.
    pub fn start(id: &Id, seed: Seed, server: String) -> Chat {
        let me = id.write_cap(seed);
        Chat {
            cert: ChatCert::new(id, &me),
            me,
            server,
            sent: None,
            members: Vec::new(),
        }
    }

    /// Join, accepting only the inviter. The caller chooses the server
    /// after applying its policy and can explicitly accept roster entries.
    pub fn join(
        id: &Id,
        invite: &Invite,
        server: String,
        expected: Option<&VerifyingKey>,
    ) -> Result<Chat, MembershipError> {
        let mut chat = Chat::start(id, invite.seed.clone(), server);
        chat.accept_inviter(invite, expected)?;
        Ok(chat)
    }

    /// Prepare an invite for publication via Read Sharing.
    pub fn invite(&self, include_roster: bool) -> Invite {
        Invite {
            seed: self.me.seed.clone(),
            inviter: self.cert,
            server: self.server.clone(),
            roster: if include_roster {
                self.members.iter().map(|m| m.cert).collect()
            } else {
                Vec::new()
            },
        }
    }

    /// Apply an invitation to an existing chat without changing its server.
    pub fn accept_inviter(
        &mut self,
        invite: &Invite,
        expected: Option<&VerifyingKey>,
    ) -> Result<bool, MembershipError> {
        if invite.seed != self.me.seed {
            return Err(MembershipError::Chat);
        }
        if expected.is_some_and(|id| *id != invite.inviter.id) {
            return Err(MembershipError::Identity);
        }
        self.accept(invite.inviter)
    }

    /// Verify a reply, Intro, or roster entry before offering acceptance.
    pub fn check_member(&self, cert: &ChatCert) -> Result<bool, MembershipError> {
        if !cert.verify(&chat_id(&self.me.seed)) {
            return Err(MembershipError::Cert);
        }
        let known = if cert.author == self.cert.author {
            Some(&self.cert)
        } else {
            self.member(&cert.author).map(|m| &m.cert)
        };
        match known {
            Some(known) if known.id != cert.id => Err(MembershipError::Binding),
            Some(_) => Ok(false),
            None => Ok(true),
        }
    }

    /// Explicitly accept a certificate. Never replace a binding.
    pub fn accept(&mut self, cert: ChatCert) -> Result<bool, MembershipError> {
        let new = self.check_member(&cert)?;
        if new {
            self.members.push(Member { cert, held: None });
        }
        Ok(new)
    }

    /// The member whose author is `author`.
    pub fn member(&self, author: &VerifyingKey) -> Option<&Member> {
        self.members.iter().find(|m| m.cert.author == *author)
    }

    /// The read cap of `author`'s ref in this chat: `(author, seed)`.
    pub fn read_cap(&self, author: &VerifyingKey) -> ReadCap {
        ReadCap {
            key: *author,
            seed: self.me.seed.clone(),
        }
    }

    /// Send `text` (Markdown) at `now`, after [`Chat::sent`]. `nonces`
    /// seal the message and the pointer: random and fresh. Refused, before
    /// any request, if the message might not fit in one blob. Pass what it
    /// sent to [`Chat::record_sent`].
    pub fn send(
        &self,
        caps: Capabilities,
        text: &str,
        now: u64,
        nonces: [[u8; NONCE_LEN]; 2],
    ) -> Result<Sending, Error> {
        self.send_body(caps, Body::Text(text.into()), now, nonces)
    }

    pub fn send_body(
        &self,
        caps: Capabilities,
        body: Body,
        now: u64,
        nonces: [[u8; NONCE_LEN]; 2],
    ) -> Result<Sending, Error> {
        Sending::new(self.me.clone(), caps, self.sent, body, now, nonces)
    }

    /// Record what a [`Sending`] sent as your newest message.
    pub fn record_sent(&mut self, s: &Sent) {
        self.sent = Some(Last::of(s.digest, &s.message));
    }

    /// Read `author`'s new messages at `now`, fetching at most `limit`
    /// (at least 1); `None` if they aren't a member. Pass what it finds to
    /// [`Chat::record`].
    pub fn fetch(
        &self,
        author: &VerifyingKey,
        caps: Capabilities,
        now: u64,
        limit: usize,
    ) -> Option<Fetch> {
        let m = self.member(author)?;
        Some(Fetch::new(self.read_cap(author), caps, now, m.held, limit))
    }

    /// Record what a [`Fetch`] found: the member's newest message held.
    /// `false`, changing nothing, if the member is gone or their newest
    /// held has changed since the fetch began (another reader recorded it
    /// first): then drop `f`'s messages, as they were handed over there.
    pub fn record(&mut self, f: &Fetched) -> bool {
        let m = self.members.iter_mut().find(|m| m.cert.author == f.author);
        match m {
            Some(m) if m.held == f.from => {
                m.held = f.newest;
                true
            }
            _ => false,
        }
    }

    /// The chat as bytes (see the module docs), without what `id`
    /// derives.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut e = Encoder::new(Vec::new());
        self.encode(&mut e).expect("writing to a Vec doesn't fail");
        e.into_writer()
    }

    fn encode<W: Write>(&self, e: &mut Encoder<W>) -> Result<(), encode::Error<W::Error>> {
        let last = |l: Option<Last>| l.map(|l| (l.n, l.time, ByteArray::from(l.digest.0)));
        e.array(4)?.bytes(&self.me.seed.0)?.str(&self.server)?;
        e.encode(last(self.sent))?
            .array(self.members.len() as u64)?;
        for m in &self.members {
            e.array(2)?
                .bytes(&m.cert.to_bytes())?
                .encode(last(m.held))?;
        }
        Ok(())
    }

    /// The chat of [`Chat::to_bytes`], as `id` sees it; `None` if the
    /// bytes aren't one, or a certificate doesn't verify.
    pub fn from_bytes(id: &Id, bytes: &[u8]) -> Option<Chat> {
        let mut d = Decoder::new(bytes);
        let chat = Chat::decode(id, &mut d).ok()?;
        (d.position() == bytes.len()).then_some(chat)
    }

    fn decode(id: &Id, d: &mut Decoder<'_>) -> Result<Chat, decode::Error> {
        let bad = || decode::Error::message("not a chat");
        let last = |d: &mut Decoder<'_>| {
            let l: Option<(u64, u64, ByteArray<32>)> = d.decode()?;
            Ok(l.map(|(n, time, digest)| Last {
                n,
                time,
                digest: Digest(digest.into()),
            }))
        };
        if d.array()? != Some(4) {
            return Err(bad());
        }
        let seed: ByteArray<32> = d.decode()?;
        let mut chat = Chat::start(id, Seed(seed.into()), d.str()?.into());
        chat.sent = last(d)?;
        for _ in 0..d.array()?.ok_or_else(bad)? {
            if d.array()? != Some(2) {
                return Err(bad());
            }
            let cert = ChatCert::from_bytes(d.bytes()?).ok_or_else(bad)?;
            if !chat.accept(cert).map_err(|_| bad())? {
                return Err(bad());
            }
            chat.members.last_mut().expect("just accepted").held = last(d)?;
        }
        Ok(chat)
    }
}

/// A live ref read, or `None`: an expired one is as none.
fn live<T>(r: Result<Option<T>, Error>) -> Result<Option<T>, Error> {
    match r {
        Err(Error::Proto(proto::Error::Ref(VerifyError::Expired))) => Ok(None),
        r => r,
    }
}

/// How often a [`Sending`] tries, when your ref changes meanwhile.
pub const TRIES: u8 = 3;

/// What a [`Sending`] stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// The message's blob's digest: your ref's new target.
    pub digest: Digest,
    /// The message.
    pub message: Message,
}

/// Send a message after your newest sent: `GET` your ref, and its target
/// if that isn't your newest sent (another device sent it); `PUT` the new
/// message, then the ref naming it. If the ref changed meanwhile (`409` or
/// `412`), again from the start, up to [`TRIES`] times; then the last
/// error.
#[derive(Debug, Clone)]
pub struct Sending {
    cap: WriteCap,
    caps: Capabilities,
    sent: Option<Last>,
    now: u64,
    body: Body,
    nonces: [[u8; NONCE_LEN]; 2],
    tries: u8,
    state: SendState,
}

#[derive(Debug, Clone)]
enum SendState {
    GetRef,
    /// The live ref's `seq`, and its target.
    GetPrev(u64, Digest),
    PutBlob(Vec<u8>, Ref, Precondition, Sent),
    PutRef(Ref, Precondition, Sent),
}

impl Sending {
    /// Send `body` with `cap` at `now`, after `sent`, your newest message
    /// sent; `nonces` seal the message and the pointer (on a retry, each
    /// with the try's number XORed into its last byte). Refused if the
    /// message might not fit in one blob.
    pub fn new(
        cap: WriteCap,
        caps: Capabilities,
        sent: Option<Last>,
        body: Body,
        now: u64,
        nonces: [[u8; NONCE_LEN]; 2],
    ) -> Result<Sending, Error> {
        if !body.valid(&cap.seed) {
            return Err(Error::Open);
        }
        let largest = Message {
            n: u64::MAX,
            time: now,
            prev: Some(Digest([0; 32])),
            body,
        };
        if (largest.to_cbor().len() + SEAL_OVERHEAD) as u64 > caps.max_blob_size {
            return Err(Error::TooLarge);
        }
        Ok(Sending {
            cap,
            caps,
            sent,
            now,
            body: largest.body,
            nonces,
            tries: 0,
            state: SendState::GetRef,
        })
    }

    /// Message `n` after `prev`, sealed, and the ref naming it, after the
    /// ref at `seq` (`None`: no ref).
    fn seal(&self, seq: Option<u64>, prev: Option<Digest>, n: u64) -> Result<SendState, Error> {
        let message = Message {
            n,
            time: self.now,
            prev,
            body: self.body.clone(),
        };
        let [blob_nonce, ptr_nonce] = self.nonces.map(|mut nonce| {
            nonce[NONCE_LEN - 1] ^= self.tries;
            nonce
        });
        let blob = message.seal(&self.cap, blob_nonce);
        let expire_at = pointer::expiry(&self.caps, self.now);
        proto::check_blob(&self.caps, blob.len(), expire_at, self.now)?;
        let digest = Digest::of(&blob);
        let r = RefSigned {
            // At u64::MAX the server refuses the same seq.
            seq: seq.map_or(0, |s| s.saturating_add(1)),
            expire_at,
            payload: Pointer::new(&self.cap, &digest, ptr_nonce).to_payload(),
        }
        .sign(&self.cap.key);
        proto::check_ref(&self.caps, &r, self.now)?;
        let pre = seq.map_or(Precondition::IfNoneMatch, Precondition::IfMatch);
        Ok(SendState::PutBlob(blob, r, pre, Sent { digest, message }))
    }
}

impl Operation for Sending {
    type Output = Sent;

    fn request(&self) -> Request {
        match &self.state {
            SendState::GetRef => proto::get_ref(&self.cap.author()),
            SendState::GetPrev(_, d) => proto::get_blob(d),
            SendState::PutBlob(blob, ..) => {
                proto::put_blob(blob.clone(), pointer::expiry(&self.caps, self.now))
            }
            SendState::PutRef(r, pre, _) => proto::put_ref(r, Some(*pre)),
        }
    }

    fn read(mut self, resp: &Response) -> Result<Step<Sending, Sent>, Error> {
        let cap = ReadCap::from(&self.cap);
        let sent = self.sent.map(|s| s.digest);
        self.state = match core::mem::replace(&mut self.state, SendState::GetRef) {
            SendState::GetRef => match live(pointer::open_ref(resp, &cap, &self.caps, self.now))? {
                Some((r, t)) if Some(t) == sent => {
                    self.seal(Some(r.seq), sent, after(self.sent))?
                }
                Some((r, t)) => SendState::GetPrev(r.seq, t),
                None => self.seal(None, sent, after(self.sent))?,
            },
            SendState::GetPrev(seq, t) => {
                // Never below `sent`: the ref may be an old one replayed.
                let n = match proto::read_blob(resp, &t)? {
                    Some(blob) => Message::open(&cap, blob)
                        .ok_or(Error::Open)?
                        .n
                        .saturating_add(1),
                    None => 0,
                };
                let n = after(self.sent).max(n);
                self.seal(Some(seq), Some(t), n)?
            }
            SendState::PutBlob(_, r, pre, sent) => {
                proto::read_put(resp)?;
                SendState::PutRef(r, pre, sent)
            }
            SendState::PutRef(_, _, sent) => match proto::read_put(resp) {
                Err(e)
                    if self.tries + 1 < TRIES
                        && matches!(
                            e.status(),
                            Some(Status::Conflict | Status::PreconditionFailed)
                        ) =>
                {
                    self.tries += 1;
                    SendState::GetRef
                }
                r => {
                    r?;
                    return Ok(Step::Done(sent));
                }
            },
        };
        Ok(Step::Next(self))
    }
}

/// What a [`Fetch`] found missing: poor, but normal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// No live ref: none, or expired.
    Ref,
    /// The newest message, the ref's target, isn't stored.
    Newest(Digest),
    /// The ref names a message no newer than the one held: an old ref,
    /// replayed or not yet replaced.
    Stale,
}

/// What a [`Fetch`] of a member found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The member's author.
    pub author: VerifyingKey,
    /// Their newest message held when the fetch began.
    pub from: Option<Last>,
    /// Their newest message held now: the ref's target if it was read and
    /// checked, or else `from`.
    pub newest: Option<Last>,
    /// The new messages read and checked, oldest first.
    pub messages: Vec<Message>,
    /// The member began again (a lower `n`, a later `time`): `messages`
    /// are new, though numbered as before.
    pub restarted: bool,
    /// Missing, if so: nothing new from the ref.
    pub missing: Option<Missing>,
    /// Messages missed before the oldest read: missing, or past the limit.
    pub missed: u64,
    /// Bad data, if any: the check that failed. Nothing of it is used. In
    /// the ref or the target, `newest` is `from`; further back, it only
    /// ended the walk, and `messages` are those read before it.
    pub bad: Option<Error>,
}

/// Read a member's new messages: `GET` their ref, check it and open its
/// pointer; unless its target is held, `GET` it, check it isn't stale,
/// and walk `prev` back until a message held (or no newer), a first
/// message, a missing one, or the limit.
///
/// Missing data and bad data finish it with a [`Fetched`] saying so; it
/// fails only when a request fails.
#[derive(Debug, Clone)]
pub struct Fetch {
    cap: ReadCap,
    caps: Capabilities,
    now: u64,
    from: Option<Last>,
    /// Where the walk stops: `from`, or `None` once restarted.
    held: Option<Last>,
    limit: usize,
    /// The next message to `GET`; `None`: the ref first.
    next: Option<Digest>,
    /// Messages read, newest first.
    got: Vec<(Digest, Message)>,
    missing: Option<Missing>,
    restarted: bool,
}

impl Fetch {
    /// Read the ref of `cap` at `now`, `from` the newest message held,
    /// fetching at most `limit` messages (at least 1).
    pub fn new(
        cap: ReadCap,
        caps: Capabilities,
        now: u64,
        from: Option<Last>,
        limit: usize,
    ) -> Fetch {
        Fetch {
            cap,
            caps,
            now,
            from,
            held: from,
            limit: limit.max(1),
            next: None,
            got: Vec::new(),
            missing: None,
            restarted: false,
        }
    }

    /// Bad data in the ref or the target leaves `got` empty, so `newest`
    /// is `from`.
    fn done(self, bad: Option<Error>) -> Fetched {
        let newest = self.got.first().map(|(d, m)| Last::of(*d, m));
        let oldest = self.got.last().map(|(_, m)| m.n);
        Fetched {
            author: self.cap.key,
            from: self.from,
            newest: newest.or(self.from),
            messages: self.got.into_iter().rev().map(|(_, m)| m).collect(),
            restarted: self.restarted,
            missing: self.missing,
            missed: oldest.map_or(0, |n| n.saturating_sub(after(self.held))),
            bad,
        }
    }

    /// Read one response; `true` when done.
    fn step(&mut self, resp: &Response) -> Result<bool, Error> {
        let Some(d) = self.next else {
            let r = live(pointer::open_ref(resp, &self.cap, &self.caps, self.now))?;
            match r {
                None => self.missing = Some(Missing::Ref),
                Some((_, t)) if Some(t) != self.from.map(|h| h.digest) => self.next = Some(t),
                Some(_) => {}
            }
            return Ok(self.next.is_none());
        };
        let Some(blob) = proto::read_blob(resp, &d)? else {
            if self.got.is_empty() {
                self.missing = Some(Missing::Newest(d));
            }
            return Ok(true);
        };
        let m = Message::open(&self.cap, blob).ok_or(Error::Open)?;
        match self.held {
            Some(h) if m.n <= h.n && self.got.is_empty() => {
                if m.time <= h.time {
                    self.missing = Some(Missing::Stale);
                    return Ok(true);
                }
                (self.restarted, self.held) = (true, None);
            }
            Some(h) if m.n <= h.n => return Ok(true),
            _ => {}
        }
        self.next = m.prev.filter(|p| Some(*p) != self.held.map(|h| h.digest));
        self.got.push((d, m));
        Ok(self.next.is_none() || self.got.len() >= self.limit)
    }
}

impl Operation for Fetch {
    type Output = Fetched;

    fn request(&self) -> Request {
        match &self.next {
            None => proto::get_ref(&self.cap.key),
            Some(d) => proto::get_blob(d),
        }
    }

    fn read(mut self, resp: &Response) -> Result<Step<Fetch, Fetched>, Error> {
        match self.step(resp) {
            Ok(false) => Ok(Step::Next(self)),
            Ok(true) => Ok(Step::Done(self.done(None))),
            Err(e) if e.is_bad() => Ok(Step::Done(self.done(Some(e)))),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use ddd_core::SigningKey;

    use super::*;

    fn id(k: u8) -> Id {
        Id {
            key: SigningKey::from_bytes(&[k; 32]),
        }
    }

    const SERVER: &str = "https://ddd.example";

    #[test]
    fn invite_and_certificates() {
        let mut alice = Chat::start(&id(1), Seed([2; 32]), SERVER.into());
        let bob = Chat::start(&id(3), Seed([2; 32]), SERVER.into());
        alice.accept(bob.cert).unwrap();
        for with_roster in [false, true] {
            let invite = alice.invite(with_roster);
            let checked = Invite::from_cbor(&invite.to_cbor()).unwrap();
            assert_eq!(checked.invite, invite);
            assert_eq!(checked.bad_roster, 0);
            assert_eq!(invite.roster.len(), usize::from(with_roster));
            let carol = Chat::join(&id(4), &invite, SERVER.into(), Some(&alice.cert.id)).unwrap();
            assert_eq!(carol.members.len(), 1);
            assert!(carol.member(&bob.cert.author).is_none());
        }

        let other = Chat::start(&id(3), Seed([3; 32]), SERVER.into());
        let mut bad_signature = bob.cert.to_bytes();
        bad_signature[CERT_LEN - 1] ^= 1;
        let bad_signature = ChatCert::from_bytes(&bad_signature).unwrap();
        let mut invite = alice.invite(true);
        invite.roster.extend([other.cert, bad_signature]);
        let checked = Invite::from_cbor(&invite.to_cbor()).unwrap();
        assert_eq!(checked.bad_roster, 2);
        assert_eq!(checked.invite.roster, [bob.cert]);
        invite.inviter = bad_signature;
        assert_eq!(
            Invite::from_cbor(&invite.to_cbor()).unwrap_err(),
            MembershipError::Cert
        );

        for key in [0, 32] {
            let mut bytes = bob.cert.to_bytes();
            let mut noncanonical = [0xff; 32];
            (noncanonical[0], noncanonical[31]) = (0xf0, 0x7f);
            bytes[key..key + 32].copy_from_slice(&noncanonical);
            assert!(ChatCert::from_bytes(&bytes).is_none());
            bytes[key..key + 32].fill(0);
            assert!(ChatCert::from_bytes(&bytes).is_none());
        }
    }

    #[test]
    fn members() {
        let (alice, bob, carol) = (id(1), id(2), id(3));
        let mut a = Chat::start(&alice, Seed([9; 32]), SERVER.into());
        let mut b = Chat::join(&bob, &a.invite(false), SERVER.into(), None).unwrap();
        assert_eq!(b.members[0].cert, a.cert);
        assert!(a.accept(b.cert).unwrap());
        // Own certificate and a member's again: no change.
        assert!(!a.accept(a.cert).unwrap());
        assert!(!a.accept(b.cert).unwrap());
        assert_eq!(a.members.len(), 1);
        // Each reads the other's ref with the cap the other writes.
        assert_eq!(a.read_cap(&b.me.author()), ReadCap::from(&b.me));
        assert!(a.member(&b.me.author()).is_some());
        assert!(a.fetch(&a.me.author(), caps(), 0, 1).is_none());

        let other_chat = Chat::start(&carol, Seed([8; 32]), SERVER.into());
        assert_eq!(a.accept(other_chat.cert), Err(MembershipError::Cert));
        let c = Chat::start(&carol, Seed([9; 32]), "https://other.example".into());
        assert!(
            b.accept_inviter(&c.invite(false), Some(&c.cert.id))
                .unwrap()
        );
        assert_eq!(b.server, SERVER);
        assert_eq!(
            b.accept_inviter(&c.invite(false), Some(&a.cert.id)),
            Err(MembershipError::Identity)
        );
        let conflicting = ChatCert::new(&carol, &a.me);
        assert_eq!(b.accept(conflicting), Err(MembershipError::Binding));
        assert_eq!(b.member(&a.cert.author).unwrap().cert, a.cert);
        assert_eq!(a.members.len(), 1);
    }

    #[test]
    fn state_bytes() {
        let mut a = Chat::start(&id(1), Seed([9; 32]), SERVER.into());
        // [seed, server, null, []]
        let empty = [
            &[0x84, 0x58, 0x20][..],
            &[9; 32],
            &[0x73],
            SERVER.as_bytes(),
            &[0xf6, 0x80],
        ];
        assert_eq!(a.to_bytes(), empty.concat());
        for k in [2, 3] {
            a.accept(Chat::start(&id(k), Seed([9; 32]), SERVER.into()).cert)
                .unwrap();
        }
        let last = |n| Last {
            n,
            time: 1_800_000_000,
            digest: Digest([4; 32]),
        };
        (a.sent, a.members[1].held) = (Some(last(3)), Some(last(7)));
        let bytes = a.to_bytes();
        // sent: [3, time, digest]
        let sent = [
            &[0x83, 0x03, 0x1a, 0x6b, 0x49, 0xd2, 0x00, 0x58, 0x20][..],
            &[4; 32],
        ];
        assert!(bytes.windows(41).any(|w| w == sent.concat()));
        let b = Chat::from_bytes(&id(1), &bytes).unwrap();
        assert_eq!(
            (b.members, b.server, b.sent),
            (a.members.clone(), a.server.clone(), a.sent)
        );
        assert_eq!(b.me.author(), a.me.author());
        // Trailing bytes, cut short, a certificate that doesn't verify.
        assert!(Chat::from_bytes(&id(1), &[&bytes[..], &[0]].concat()).is_none());
        assert!(Chat::from_bytes(&id(1), &bytes[..bytes.len() - 1]).is_none());
        a.members[0].cert.author = a.members[1].cert.author;
        assert!(Chat::from_bytes(&id(1), &a.to_bytes()).is_none());
    }

    #[test]
    fn message_cbor() {
        let m = Message {
            n: 3,
            time: 1_800_000_000,
            prev: Some(Digest([5; 32])),
            body: Body::Text(b"caf\xc3".to_vec()),
        };
        assert_eq!(Message::from_cbor(&m.to_cbor()), Some(m.clone()));
        assert_eq!(m.text().as_deref(), Some("caf\u{fffd}"));
        let first = Message { prev: None, ..m };
        assert_eq!(first.to_cbor()[..4], [0x84, 0x03, 0x1a, 0x6b]);
        assert_eq!(Message::from_cbor(&first.to_cbor()), Some(first.clone()));
        let good = first.to_cbor();
        let bad = [
            [&good[..], &[0]].concat(),
            good[..good.len() - 1].to_vec(),
            [&[0x83], &good[1..good.len() - 5]].concat(),
            [&[0x9f], &good[1..], &[0xff]].concat(),
        ];
        for b in bad {
            assert_eq!(Message::from_cbor(&b), None, "{b:?}");
        }
    }

    fn caps() -> Capabilities {
        Capabilities {
            max_blob_size: 200,
            max_blob_lifetime: 2000,
            max_ref_lifetime: 1000,
        }
    }

    #[test]
    fn too_large() {
        let a = Chat::start(&id(1), Seed([9; 32]), SERVER.into());
        // 40 sealing, 1 array, 9 n, 5 time, 34 prev, 2 body tag, 2 text head.
        let fits = "x".repeat(200 - 40 - 1 - 9 - 5 - 34 - 2 - 2);
        assert!(a.send(caps(), &fits, 1_800_000_000, [[0; 24]; 2]).is_ok());
        let over = [&fits, "x"].concat();
        let e = a.send(caps(), &over, 1_800_000_000, [[0; 24]; 2]).err();
        assert_eq!(e, Some(Error::TooLarge));
    }
}
