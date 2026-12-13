//! Feed (`docs/pattern-feed.md`): a ref whose target is the newest of a
//! chain of entries, each naming the one before.
//!
//! ```text
//! blob  = Seed::seal(author, cbor(entry))
//! entry = [prev, more, content]     prev, more: 32-byte digest or null; content: bytes
//! ```
//!
//! | Operation | Cap | Does | Finishes with |
//! | --- | --- | --- | --- |
//! | [`append`] | write | a [`pointer::Write`] of the parts and the new entry | [`Written`](pointer::Written) |
//! | [`Fetch`] | read | a [`pointer::Poll`], then the walk back | [`Polled`] of [`Fetched`] |

use alloc::boxed::Box;
use alloc::vec::Vec;

use ddd_core::Digest;
use ddd_dto::Capabilities;
use minicbor::bytes::ByteArray;
use minicbor::encode::{self, Write};
use minicbor::{Decode, Decoder, Encode, Encoder, decode};

use super::capability::{NONCE_LEN, ReadCap, SEAL_OVERHEAD, WriteCap};
use super::pointer::{self, Poll, Polled, Seen};
use super::{Error, Operation, Step};
use crate::proto::{self, Request, Response};

/// A feed's blob, before sealing. The blob is
/// `seed.seal(author, cbor(entry))`, under the feed ref's cap, where
/// `cbor(entry)` is the CBOR array `[prev, more, content]` (null for
/// `None`, content a byte string).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The entry before; `None`: the first entry of a chain, or a part.
    pub prev: Option<Digest>,
    /// The rest of `content`, in a part.
    pub more: Option<Digest>,
    /// Arbitrary bytes: the pattern above decides.
    pub content: Vec<u8>,
}

/// The most an entry's CBOR adds to its content: the array, two digests,
/// and a byte string's longest head.
const CBOR_OVERHEAD: usize = 1 + 2 * (2 + 32) + 9;

/// A digest as a CBOR byte string, `None` as null.
fn cbor_digest(d: Option<Digest>) -> Option<ByteArray<32>> {
    d.map(|d| d.0.into())
}

impl<C> Encode<C> for Entry {
    fn encode<W: Write>(
        &self,
        e: &mut Encoder<W>,
        _: &mut C,
    ) -> Result<(), encode::Error<W::Error>> {
        e.array(3)?
            .encode(cbor_digest(self.prev))?
            .encode(cbor_digest(self.more))?
            .bytes(&self.content)?
            .ok()
    }
}

/// Exactly `[prev, more, content]`, definite lengths, digests 32 bytes.
impl<'b, C> Decode<'b, C> for Entry {
    fn decode(d: &mut Decoder<'b>, _: &mut C) -> Result<Entry, decode::Error> {
        if d.array()? != Some(3) {
            return Err(decode::Error::message("an entry is [prev, more, content]"));
        }
        let mut digest = || {
            Ok::<_, decode::Error>(
                d.decode::<Option<ByteArray<32>>>()?
                    .map(|b| Digest(b.into())),
            )
        };
        Ok(Entry {
            prev: digest()?,
            more: digest()?,
            content: d.bytes()?.to_vec(),
        })
    }
}

impl Entry {
    /// `[prev, more, content]` in CBOR.
    pub fn to_cbor(&self) -> Vec<u8> {
        minicbor::to_vec(self).expect("writing to a Vec doesn't fail")
    }

    /// One entry in CBOR, and nothing after it.
    pub fn from_cbor(bytes: &[u8]) -> Option<Entry> {
        let mut d = Decoder::new(bytes);
        let entry = d.decode().ok()?;
        (d.position() == bytes.len()).then_some(entry)
    }

    /// The blob: sealed under `cap`'s seed and author.
    pub fn seal(&self, cap: &WriteCap, nonce: [u8; NONCE_LEN]) -> Vec<u8> {
        cap.seed.seal(&cap.author(), &self.to_cbor(), nonce)
    }

    /// Open a blob sealed under `cap`.
    pub fn open(cap: &ReadCap, blob: &[u8]) -> Option<Entry> {
        Entry::from_cbor(&cap.seed.open(&cap.key, blob)?)
    }
}

/// Append an entry of `content` to the feed of `cap`, at `now`. Content
/// that won't fit in one blob is split into parts. `nonce` is called for
/// each blob and the pointer: random and fresh every time.
///
/// Fails, before any request, only if the maximum blob size leaves no room
/// for content.
pub fn append(
    cap: WriteCap,
    caps: Capabilities,
    content: &[u8],
    now: u64,
    mut nonce: impl FnMut() -> [u8; NONCE_LEN],
) -> Result<pointer::Write, Error> {
    let max = usize::try_from(caps.max_blob_size).unwrap_or(usize::MAX);
    let with_prev = Entry {
        prev: Some(Digest([0; 32])),
        more: None,
        content: content.to_vec(),
    };
    // Split, if need be, into pieces that fit with any prev and more.
    let room = if with_prev.to_cbor().len() + SEAL_OVERHEAD <= max {
        content.len().max(1)
    } else {
        max.saturating_sub(SEAL_OVERHEAD + CBOR_OVERHEAD)
    };
    if room == 0 {
        return Err(proto::Error::Refused(ddd_dto::Error::TooLarge).into());
    }
    let (head, rest) = content.split_at(room.min(content.len()));
    // The parts, from the end back to the start: each names the next.
    let (mut blobs, mut more) = (Vec::new(), None);
    for piece in rest.chunks(room).rev() {
        let part = Entry {
            prev: None,
            more,
            content: piece.to_vec(),
        };
        blobs.push(part.seal(&cap, nonce()));
        more = blobs.last().map(|b| Digest::of(b));
    }
    let (head, entry_nonce, seal) = (head.to_vec(), nonce(), cap.clone());
    let blobs = Box::new(move |prev| {
        let entry = Entry {
            prev,
            more,
            content: head,
        };
        blobs.push(entry.seal(&seal, entry_nonce));
        blobs
    });
    Ok(pointer::Write::new(cap, caps, now, nonce(), blobs))
}

/// An entry as handed to the reader: its content, joined from its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// The content, or its start if `missing`.
    pub content: Vec<u8>,
    /// `Some`: content stops before this part (missing, or past the limit).
    pub missing: Option<Digest>,
}

/// A reader's state for one feed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Follow {
    /// The last `seq` seen.
    pub seq: Option<u64>,
    /// That ref's expiry.
    pub expire_at: Option<u64>,
    /// The newest entry read: the target of that ref.
    pub head: Option<Digest>,
}

/// Why walking back stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// Reached `head`: everything new was read.
    Known,
    /// Reached an entry with no `prev`.
    Start,
    /// This entry is no longer stored.
    Gap(Digest),
    /// Stopped after the reader's limit.
    Limit,
}

/// What a [`Fetch`] read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The new entries, oldest first.
    pub entries: Vec<Read>,
    /// Why the walk back stopped.
    pub end: End,
    /// The walk ended at [`End::Start`] or [`End::Gap`] without reaching
    /// the old `head`: the writer has restarted, and the new chain doesn't
    /// reach the old one. Not new history.
    pub restarted: bool,
    /// The reader's new state.
    pub follow: Follow,
}

/// Read a feed with a read cap: follow its ref as in pointer, then walk
/// `prev` back from its target to `head`, joining each entry's parts.
/// `limit` counts blobs fetched, parts included.
#[derive(Debug, Clone)]
pub struct Fetch {
    ctx: Ctx,
    state: State,
}

#[derive(Debug, Clone)]
struct Ctx {
    cap: ReadCap,
    follow: Follow,
    limit: usize,
}

#[derive(Debug, Clone)]
enum State {
    Poll(Poll),
    Walk(Walk),
}

/// Walking back from `target`, fetching `next`: an entry, or (`part_of`
/// its `prev` and content so far) a part of one.
#[derive(Debug, Clone)]
struct Walk {
    seen: Seen,
    target: Digest,
    entries: Vec<Read>,
    fetched: usize,
    next: Digest,
    part_of: Option<(Option<Digest>, Vec<u8>)>,
}

type Next = Step<Fetch, Polled<Fetched>>;

impl Fetch {
    /// Read the feed of `cap` at `now`, from where `follow` left off,
    /// fetching at most `limit` blobs.
    pub fn new(cap: ReadCap, caps: Capabilities, now: u64, follow: Follow, limit: usize) -> Fetch {
        let last =
            (follow.seq.zip(follow.expire_at)).map(|(seq, expire_at)| Seen { seq, expire_at });
        Fetch {
            state: State::Poll(Poll::new(cap.clone(), caps, now, last)),
            ctx: Ctx { cap, follow, limit },
        }
    }
}

impl Ctx {
    fn next(self, w: Walk) -> Next {
        Step::Next(Fetch {
            ctx: self,
            state: State::Walk(w),
        })
    }

    /// Go on to the entry `d`, unless the walk ends there.
    fn entry(self, mut w: Walk, d: Digest) -> Next {
        if self.follow.head == Some(d) {
            return self.end(w, End::Known);
        }
        if w.fetched == self.limit {
            return self.end(w, End::Limit);
        }
        (w.next, w.part_of) = (d, None);
        self.next(w)
    }

    /// Go on to the part `d` of an entry, unless past the limit.
    fn part(self, mut w: Walk, prev: Option<Digest>, content: Vec<u8>, d: Digest) -> Next {
        if w.fetched == self.limit {
            w.entries.push(Read {
                content,
                missing: Some(d),
            });
            return self.end(w, End::Limit);
        }
        (w.next, w.part_of) = (d, Some((prev, content)));
        self.next(w)
    }

    /// An entry is read (all of it, or up to `missing`): walk on to `prev`.
    fn read(
        self,
        mut w: Walk,
        prev: Option<Digest>,
        content: Vec<u8>,
        missing: Option<Digest>,
    ) -> Next {
        w.entries.push(Read { content, missing });
        match prev {
            None => self.end(w, End::Start),
            Some(p) => self.entry(w, p),
        }
    }

    fn end(self, mut w: Walk, end: End) -> Next {
        w.entries.reverse();
        Step::Done(Polled::Moved(Fetched {
            entries: w.entries,
            end,
            restarted: matches!(end, End::Start | End::Gap(_)) && self.follow.head.is_some(),
            follow: Follow {
                seq: Some(w.seen.seq),
                expire_at: Some(w.seen.expire_at),
                head: Some(w.target),
            },
        }))
    }
}

impl Operation for Fetch {
    type Output = Polled<Fetched>;

    fn request(&self) -> Request {
        match &self.state {
            State::Poll(p) => p.request(),
            State::Walk(w) => proto::get_blob(&w.next),
        }
    }

    fn read(self, resp: &Response) -> Result<Next, Error> {
        let Fetch { ctx, state } = self;
        let mut w = match state {
            State::Walk(w) => w,
            State::Poll(p) => {
                return Ok(match p.read(resp)? {
                    Step::Next(p) => Step::Next(Fetch {
                        ctx,
                        state: State::Poll(p),
                    }),
                    Step::Done(Polled::Absent) => Step::Done(Polled::Absent),
                    Step::Done(Polled::Unchanged) => Step::Done(Polled::Unchanged),
                    Step::Done(Polled::Moved((seen, target))) => {
                        let w = Walk {
                            seen,
                            target,
                            entries: Vec::new(),
                            fetched: 0,
                            next: target,
                            part_of: None,
                        };
                        ctx.entry(w, target)
                    }
                });
            }
        };
        let blob = proto::read_blob(resp, &w.next)?;
        w.fetched += 1;
        let opened = match blob {
            Some(b) => Some(Entry::open(&ctx.cap, b).ok_or(Error::Open)?),
            None => None,
        };
        let missing = w.next;
        Ok(match (w.part_of.take(), opened) {
            // An entry gone: a gap. A part gone: its entry stops there.
            (None, None) => ctx.end(w, End::Gap(missing)),
            (Some((prev, content)), None) => ctx.read(w, prev, content, Some(missing)),
            (None, Some(e)) => match e.more {
                Some(m) => ctx.part(w, e.prev, e.content, m),
                None => ctx.read(w, e.prev, e.content, None),
            },
            (Some((prev, mut content)), Some(part)) => {
                content.extend(part.content);
                match part.more {
                    Some(m) => ctx.part(w, prev, content, m),
                    None => ctx.read(w, prev, content, None),
                }
            }
        })
    }
}

#[cfg(test)]
mod tests;
