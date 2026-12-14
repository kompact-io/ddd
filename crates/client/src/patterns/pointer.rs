//! Pointer (`docs/pattern-pointer.md`): a ref payload naming a blob, the
//! ref's target, sealed so that only read cap holders can tell which.
//!
//! ```text
//! payload = Seed::seal(author, target digest) = nonce (24) ‖ ciphertext (32) ‖ mac (16)
//! ```
//!
//! | Operation | Cap | Does | Finishes with |
//! | --- | --- | --- | --- |
//! | [`set`] ([`Write`]) | write | `GET` the ref, `PUT` the target, `PUT` the ref | [`Written`] |
//! | [`Poll`] | read | `HEAD`, `GET` and check the ref, open its pointer | [`Polled`] of the target's digest |
//! | [`Fetch`] | read | [`Poll`], then `GET` the target | [`Polled`] of a [`Target`] |

use alloc::boxed::Box;
use alloc::vec::Vec;

use ddd_core::{Digest, PAYLOAD_LEN, Ref, RefSigned};
use ddd_dto::{Capabilities, Precondition};

use super::capability::{MAC_LEN, NONCE_LEN, ReadCap, WriteCap};
use super::{Error, Operation, Step};
use crate::proto::{self, Request, Response};

/// Seconds of clock skew allowed: readers accept a ref expiring this much
/// beyond the maximum lifetime; writers keep that far under it, or a tenth
/// of the maximum if less.
pub const SKEW: u64 = 60;

/// A ref payload naming its target: the target's digest, sealed under the
/// cap's seed and the ref's author.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pointer {
    /// Random, fresh for every pointer.
    pub nonce: [u8; NONCE_LEN],
    /// The digest, encrypted.
    pub ciphertext: [u8; 32],
    /// Authenticates ciphertext and author.
    pub mac: [u8; MAC_LEN],
}

impl Pointer {
    /// Seal `target` under `cap`.
    pub fn new(cap: &WriteCap, target: &Digest, nonce: [u8; NONCE_LEN]) -> Pointer {
        let sealed = cap.seed.seal(&cap.author(), &target.0, nonce);
        Pointer::from_payload(&sealed.try_into().expect("24 + 32 + 16 bytes"))
    }

    /// The target's digest, or `None` if this pointer wasn't sealed under
    /// `cap`.
    pub fn open(&self, cap: &ReadCap) -> Option<Digest> {
        let digest = cap.seed.open(&cap.key, &self.to_payload())?;
        Some(Digest(digest.try_into().ok()?))
    }

    /// nonce ‖ ciphertext ‖ mac: exactly the protocol's 72-byte payload.
    pub fn to_payload(&self) -> [u8; PAYLOAD_LEN] {
        let v = [&self.nonce[..], &self.ciphertext, &self.mac].concat();
        v.try_into().expect("24 + 32 + 16 bytes")
    }

    /// Split a payload into its fields.
    pub fn from_payload(payload: &[u8; PAYLOAD_LEN]) -> Pointer {
        let (nonce, rest) = payload.split_first_chunk().expect("72 bytes");
        let (ciphertext, mac) = rest.split_first_chunk().expect("48 bytes");
        Pointer {
            nonce: *nonce,
            ciphertext: *ciphertext,
            mac: mac.try_into().expect("16 bytes"),
        }
    }
}

/// The expiry a writer gives a new ref and its target at `now`: a little
/// under the maximum, `min(60 s, max / 10)`, for clock skew.
pub fn expiry(caps: &Capabilities, now: u64) -> u64 {
    let max = caps.max_ref_lifetime;
    now.saturating_add(max - SKEW.min(max / 10))
}

/// The `seq` and expiry of the last ref a reader accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    /// Its `seq`.
    pub seq: u64,
    /// Its `expire_at`.
    pub expire_at: u64,
}

impl Seen {
    fn of(r: &Ref) -> Seen {
        Seen {
            seq: r.seq,
            expire_at: r.expire_at,
        }
    }
}

/// `GET` and check a ref as the server does, allowing [`SKEW`] beyond the
/// maximum lifetime.
fn read_ref(
    resp: &Response,
    cap: &ReadCap,
    caps: &Capabilities,
    now: u64,
) -> Result<Option<Ref>, Error> {
    Ok(proto::read_ref(
        resp,
        &cap.key,
        now,
        caps.max_ref_lifetime.saturating_add(SKEW),
    )?)
}

/// Read a `GET` of the ref of `cap`: check it as the server does (allowing
/// [`SKEW`]) and open its pointer. The ref and its target's digest, or
/// `None` if there's no live ref. No rollback check.
pub fn open_ref(
    resp: &Response,
    cap: &ReadCap,
    caps: &Capabilities,
    now: u64,
) -> Result<Option<(Ref, Digest)>, Error> {
    let Some(r) = read_ref(resp, cap, caps, now)? else {
        return Ok(None);
    };
    let target = Pointer::from_payload(&r.payload)
        .open(cap)
        .ok_or(Error::Open)?;
    Ok(Some((r, target)))
}

/// Builds a write's blobs once the current target is known: given it (if
/// the ref is live), the blobs to `PUT` in order, the target last.
pub type Blobs = Box<dyn FnOnce(Option<Digest>) -> Vec<Vec<u8>> + Send>;

/// Set a new target, as [`set`] makes it; feeds also use it to append.
pub struct Write {
    cap: WriteCap,
    caps: Capabilities,
    now: u64,
    nonce: [u8; NONCE_LEN],
    state: WriteState,
}

impl core::fmt::Debug for Write {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let state = match &self.state {
            WriteState::GetRef(_) => "get ref",
            WriteState::Put(blobs, ..) if !blobs.is_empty() => "put blob",
            WriteState::Put(..) => "put ref",
        };
        (f.debug_struct("Write"))
            .field("author", &self.cap.author())
            .field("state", &state)
            .finish_non_exhaustive()
    }
}

enum WriteState {
    GetRef(Blobs),
    /// Blobs left to `PUT`, the next first; then the ref.
    Put(Vec<Vec<u8>>, Box<Ref>, Precondition, Digest),
}

/// What a [`Write`] stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Written {
    /// The new ref's `seq` and expiry.
    pub seen: Seen,
    /// The new target.
    pub target: Digest,
}

/// Set the ref's target to the blob `target`, with `cap`, at `now`. The
/// `nonce` seals the pointer: random and fresh.
pub fn set(
    cap: WriteCap,
    caps: Capabilities,
    target: Vec<u8>,
    now: u64,
    nonce: [u8; NONCE_LEN],
) -> Write {
    Write::new(
        cap,
        caps,
        now,
        nonce,
        Box::new(move |_| alloc::vec![target]),
    )
}

impl Write {
    /// A write whose blobs `blobs` builds; `nonce` seals the pointer.
    pub fn new(
        cap: WriteCap,
        caps: Capabilities,
        now: u64,
        nonce: [u8; NONCE_LEN],
        blobs: Blobs,
    ) -> Write {
        Write {
            cap,
            caps,
            now,
            nonce,
            state: WriteState::GetRef(blobs),
        }
    }
}

/// From the ref read: the next `seq`, the precondition, the current
/// target.
fn next(cap: &ReadCap, current: Option<Ref>) -> Result<(u64, Precondition, Option<Digest>), Error> {
    let Some(r) = current else {
        return Ok((0, Precondition::IfNoneMatch, None));
    };
    let seq = (r.seq.checked_add(1)).ok_or(proto::Error::Refused(ddd_dto::Error::Seq))?;
    let target = Pointer::from_payload(&r.payload)
        .open(cap)
        .ok_or(Error::Open)?;
    Ok((seq, Precondition::IfMatch(r.seq), Some(target)))
}

impl Operation for Write {
    type Output = Written;

    fn request(&self) -> Request {
        match &self.state {
            WriteState::GetRef(_) => proto::get_ref(&self.cap.author()),
            WriteState::Put(blobs, ..) if !blobs.is_empty() => {
                proto::put_blob(blobs[0].clone(), expiry(&self.caps, self.now))
            }
            WriteState::Put(_, r, pre, _) => proto::put_ref(r, Some(*pre)),
        }
    }

    fn read(mut self, resp: &Response) -> Result<Step<Write, Written>, Error> {
        let expire_at = expiry(&self.caps, self.now);
        self.state = match self.state {
            WriteState::GetRef(blobs) => {
                let cap = ReadCap::from(&self.cap);
                let current = read_ref(resp, &cap, &self.caps, self.now)?;
                let (seq, pre, current) = next(&cap, current)?;
                let blobs = blobs(current);
                for b in &blobs {
                    proto::check_blob(&self.caps, b.len(), expire_at, self.now)?;
                }
                let target = Digest::of(blobs.last().expect("a target"));
                let payload = Pointer::new(&self.cap, &target, self.nonce).to_payload();
                let r = RefSigned {
                    seq,
                    expire_at,
                    payload,
                }
                .sign(&self.cap.key);
                proto::check_ref(&self.caps, &r, self.now)?;
                WriteState::Put(blobs, Box::new(r), pre, target)
            }
            WriteState::Put(mut blobs, r, pre, target) => {
                proto::read_put(resp)?;
                if blobs.is_empty() {
                    let seen = Seen::of(&r);
                    return Ok(Step::Done(Written { seen, target }));
                }
                blobs.remove(0);
                WriteState::Put(blobs, r, pre, target)
            }
        };
        Ok(Step::Next(self))
    }
}

/// What following a ref found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Polled<T> {
    /// No live ref.
    Absent,
    /// The `seq` last seen, and that ref is still live: nothing new.
    Unchanged,
    /// A new ref.
    Moved(T),
}

/// Follow a ref with a read cap (steps 1–4): `HEAD` it, stop if `seq`
/// hasn't changed; `GET` and check it; refuse a rollback; open its
/// pointer. Finishes with the new ref's [`Seen`] and its target's digest.
#[derive(Debug, Clone)]
pub struct Poll {
    cap: ReadCap,
    caps: Capabilities,
    now: u64,
    last: Option<Seen>,
    head_read: bool,
}

impl Poll {
    /// Follow the ref of `cap` at `now`; `last` is the ref accepted last
    /// time, if any.
    pub fn new(cap: ReadCap, caps: Capabilities, now: u64, last: Option<Seen>) -> Poll {
        Poll {
            cap,
            caps,
            now,
            last,
            head_read: false,
        }
    }

    /// The last ref seen is still live and has this `seq`.
    fn unchanged(&self, seq: u64) -> bool {
        (self.last).is_some_and(|l| l.seq == seq && self.now < l.expire_at)
    }
}

impl Operation for Poll {
    type Output = Polled<(Seen, Digest)>;

    fn request(&self) -> Request {
        if self.head_read {
            proto::get_ref(&self.cap.key)
        } else {
            proto::head_ref(&self.cap.key)
        }
    }

    fn read(mut self, resp: &Response) -> Result<Step<Poll, Self::Output>, Error> {
        if !self.head_read {
            return Ok(match proto::read_ref_head(resp)? {
                None => Step::Done(Polled::Absent),
                Some(h) if self.unchanged(h.seq) => Step::Done(Polled::Unchanged),
                Some(_) => {
                    self.head_read = true;
                    Step::Next(self)
                }
            });
        }
        let Some(r) = read_ref(resp, &self.cap, &self.caps, self.now)? else {
            return Ok(Step::Done(Polled::Absent));
        };
        if self.unchanged(r.seq) {
            return Ok(Step::Done(Polled::Unchanged));
        }
        if let Some(l) = self
            .last
            .filter(|l| r.seq < l.seq && self.now < l.expire_at)
        {
            return Err(Error::Rollback {
                seen: l.seq,
                got: r.seq,
            });
        }
        let target = Pointer::from_payload(&r.payload)
            .open(&self.cap)
            .ok_or(Error::Open)?;
        Ok(Step::Done(Polled::Moved((Seen::of(&r), target))))
    }
}

/// A target fetched by following its ref.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The ref's `seq` and expiry: pass it as `last` next time.
    pub seen: Seen,
    /// The target's digest.
    pub digest: Digest,
    /// The target, checked against its digest.
    pub blob: Vec<u8>,
}

/// Follow a ref with a read cap (steps 1–5): a [`Poll`], then `GET` the
/// target and check its digest.
#[derive(Debug, Clone)]
pub enum Fetch {
    /// Following the ref.
    Poll(Box<Poll>),
    /// Fetching the target.
    Target(Seen, Digest),
}

impl Fetch {
    /// As [`Poll::new`].
    pub fn new(cap: ReadCap, caps: Capabilities, now: u64, last: Option<Seen>) -> Fetch {
        Fetch::Poll(Box::new(Poll::new(cap, caps, now, last)))
    }
}

impl Operation for Fetch {
    type Output = Polled<Target>;

    fn request(&self) -> Request {
        match self {
            Fetch::Poll(p) => p.request(),
            Fetch::Target(_, d) => proto::get_blob(d),
        }
    }

    fn read(self, resp: &Response) -> Result<Step<Fetch, Polled<Target>>, Error> {
        Ok(match self {
            Fetch::Poll(p) => match (*p).read(resp)? {
                Step::Next(p) => Step::Next(Fetch::Poll(Box::new(p))),
                Step::Done(Polled::Moved((seen, d))) => Step::Next(Fetch::Target(seen, d)),
                Step::Done(Polled::Absent) => Step::Done(Polled::Absent),
                Step::Done(Polled::Unchanged) => Step::Done(Polled::Unchanged),
            },
            Fetch::Target(seen, digest) => {
                let blob = proto::read_blob(resp, &digest)?.ok_or(Error::Missing(digest))?;
                Step::Done(Polled::Moved(Target {
                    seen,
                    digest,
                    blob: blob.to_vec(),
                }))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patterns::capability::Seed;
    use ddd_core::SigningKey;

    const NOW: u64 = 1_800_000_000;

    fn cap(k: u8) -> WriteCap {
        WriteCap {
            key: SigningKey::from_bytes(&[k; 32]),
            seed: Seed([k + 1; 32]),
        }
    }

    fn caps() -> Capabilities {
        Capabilities {
            max_blob_size: 1024,
            max_blob_lifetime: 2000,
            max_ref_lifetime: 1000,
        }
    }

    fn ok(body: &[u8], etag: Option<u64>) -> Response {
        Response {
            status: 200,
            headers: etag
                .map(|s| ("etag".into(), ddd_dto::header::etag(s)))
                .into_iter()
                .collect(),
            body: body.to_vec(),
        }
    }

    fn pointer_ref(cap: &WriteCap, seq: u64, target: &Digest) -> Ref {
        let payload = Pointer::new(cap, target, [seq as u8; NONCE_LEN]).to_payload();
        RefSigned {
            seq,
            expire_at: expiry(&caps(), NOW),
            payload,
        }
        .sign(&cap.key)
    }

    #[test]
    fn pointer_round_trip() {
        let w = cap(1);
        let d = Digest::of(b"target");
        let p = Pointer::new(&w, &d, [9; NONCE_LEN]);
        assert_eq!(p.nonce, [9; NONCE_LEN]);
        assert_eq!(Pointer::from_payload(&p.to_payload()), p);
        assert_eq!(p.open(&(&w).into()), Some(d));
        // Under another cap's seed or author it doesn't open.
        let mut other: ReadCap = (&w).into();
        other.seed = Seed([0; 32]);
        assert_eq!(p.open(&other), None);
        assert_eq!(p.open(&(&cap(3)).into()), None);
    }

    #[test]
    fn expiry_margin() {
        assert_eq!(expiry(&caps(), NOW), NOW + 1000 - 60);
        let short = Capabilities {
            max_ref_lifetime: 100,
            ..caps()
        };
        assert_eq!(expiry(&short, NOW), NOW + 90);
    }

    /// Run a poll against canned responses: HEAD then GET.
    fn poll(last: Option<Seen>, now: u64, r: &Ref) -> Result<Polled<(Seen, Digest)>, Error> {
        let p = Poll::new((&cap(1)).into(), caps(), now, last);
        assert_eq!(p.request().method, proto::Method::Head);
        let Step::Next(p) = p.read(&ok(b"", Some(r.seq)))? else {
            return Ok(Polled::Unchanged);
        };
        assert_eq!(p.request().method, proto::Method::Get);
        match p.read(&ok(&r.encode(), Some(r.seq)))? {
            Step::Done(d) => Ok(d),
            Step::Next(_) => panic!("two steps"),
        }
    }

    #[test]
    fn rollback_and_restart() {
        let d = Digest::of(b"t");
        let r3 = pointer_ref(&cap(1), 3, &d);
        let seen = Seen::of(&r3);
        assert_eq!(poll(None, NOW, &r3), Ok(Polled::Moved((seen, d))));
        assert_eq!(poll(Some(seen), NOW, &r3), Ok(Polled::Unchanged));
        // A lower seq while seq 3 is live: a rollback.
        let r2 = pointer_ref(&cap(1), 2, &d);
        assert_eq!(
            poll(Some(seen), NOW, &r2),
            Err(Error::Rollback { seen: 3, got: 2 })
        );
        // Once seq 3 has expired, a lower (or the same) seq is a restart.
        let later = Seen {
            expire_at: NOW,
            ..seen
        };
        assert!(matches!(poll(Some(later), NOW, &r2), Ok(Polled::Moved(_))));
        assert!(matches!(poll(Some(later), NOW, &r3), Ok(Polled::Moved(_))));
        // A pointer sealed under another seed.
        let mut foreign = cap(1);
        foreign.seed = Seed([0; 32]);
        let r4 = pointer_ref(&foreign, 4, &d);
        assert_eq!(poll(Some(seen), NOW, &r4), Err(Error::Open));
    }

    #[test]
    fn clock_skew() {
        // A ref expiring 60 s beyond the maximum is accepted; 61 s is not.
        let w = cap(1);
        let at = |expire_at| {
            RefSigned {
                seq: 1,
                expire_at,
                payload: Pointer::new(&w, &Digest::of(b""), [0; NONCE_LEN]).to_payload(),
            }
            .sign(&w.key)
        };
        assert!(poll(None, NOW, &at(NOW + 1000 + SKEW)).is_ok());
        assert!(poll(None, NOW, &at(NOW + 1000 + SKEW + 1)).is_err());
    }

    #[test]
    fn write_steps() {
        let w = cap(1);
        let op = set(w.clone(), caps(), b"t".to_vec(), NOW, [5; NONCE_LEN]);
        assert_eq!(op.request(), proto::get_ref(&w.author()));
        // The ref is at seq 3: the next is 4, if it still has seq 3.
        let old = pointer_ref(&w, 3, &Digest::of(b"old"));
        let Ok(Step::Next(op)) = op.read(&ok(&old.encode(), None)) else {
            panic!()
        };
        assert_eq!(op.request(), proto::put_blob(b"t".to_vec(), NOW + 940));
        let Ok(Step::Next(op)) = op.read(&ok(b"", None)) else {
            panic!()
        };
        let put = op.request();
        let r = Ref::decode(&put.body).unwrap();
        assert_eq!((r.seq, r.expire_at), (4, NOW + 940));
        assert!(put.headers.contains(&Precondition::IfMatch(3).header()));
        let Ok(Step::Done(done)) = op.read(&ok(b"", None)) else {
            panic!()
        };
        let target = Digest::of(b"t");
        let seen = Seen {
            seq: 4,
            expire_at: NOW + 940,
        };
        assert_eq!(done, Written { seen, target });

        // No ref yet: seq 0, if there's still none. A 412 ends the write.
        let op = set(w.clone(), caps(), b"t".to_vec(), NOW, [5; NONCE_LEN]);
        let not_found = Response {
            status: 404,
            ..Response::default()
        };
        let Ok(Step::Next(op)) = op.read(&not_found) else {
            panic!()
        };
        let Ok(Step::Next(op)) = op.read(&ok(b"", None)) else {
            panic!()
        };
        let put = op.request();
        assert_eq!(Ref::decode(&put.body).unwrap().seq, 0);
        assert!(put.headers.contains(&Precondition::IfNoneMatch.header()));
        let failed = Response {
            status: 412,
            ..Response::default()
        };
        let e = op.read(&failed).err().unwrap();
        assert_eq!(
            e,
            Error::Proto(proto::Error::Status {
                code: 412,
                message: "".into()
            })
        );
    }
}
