# Pattern: Feed

Depends on:

- [Protocol](./protocol.md)
- [Capability](./pattern-capability.md)
- [Pointer](./pattern-pointer.md)

## Purpose

A pointer names one blob, so a reader who polls too slowly misses
updates. A **feed** is a ref whose target is the newest of a chain of
entries, each naming the one before: a reader walks back to the last entry
it saw, and misses nothing still stored.

## Representation

```rust
use ddd_capability::Seed;
use ddd_protocol::Digest;

/// A feed's blob, before sealing. The blob is
/// seed.seal(author, cbor(entry)), under the feed ref's cap, where
/// cbor(entry) is the CBOR array [prev, more, content] (null for None,
/// content a byte string).
pub struct Entry {
    pub prev: Option<Digest>,  // None: the first entry of a chain, or a part
    pub more: Option<Digest>,  // the rest of `content`, in a part
    pub content: Vec<u8>,      // arbitrary bytes: the pattern above decides
}

/// An entry as handed to the reader: its content, joined from its parts.
pub struct Read {
    pub content: Vec<u8>,
    pub missing: Option<Digest>, // Some: content stops before this part
}

/// A reader's state for one feed.
pub struct Follow {
    pub seq: Option<u64>,       // the last seq seen
    pub expire_at: Option<u64>, // that ref's expiry
    pub head: Option<Digest>,   // the newest entry read
}

/// Why walking back stopped.
pub enum End {
    Known,           // reached `head`: everything new was read
    Start,           // reached an entry with no `prev`
    Gap(Digest),     // this entry is no longer stored
    Limit,           // stopped after the reader's limit
}
```

## Use

Appending, with the feed's write cap:

1. `GET` the ref. If it's live, open its pointer: that digest is `prev`.
   If there's none, or it has expired, `prev` is `None`.
2. If the sealed entry would be over the maximum blob size, split
   `content`: the entry keeps the start, and `more` names a **part**, an
   `Entry { prev: None, more, content }` sealed the same way, holding the
   next piece, and so on. Each part names the next by digest, so `PUT`
   them from the end back to the start, with the ref's expiry.
3. Seal `Entry { prev, more, content }` as the new target, and write it as
   in [Pointer](./pattern-pointer.md).

Reading, with the feed's read cap and a `Follow`:

1. Follow the ref as in [Pointer](./pattern-pointer.md). If `seq` hasn't
   moved, stop.
2. From the target, walk `prev` back: fetch each entry, check its digest,
   open it, and follow its `more` to join its content. Stop at `head`
   (`Known`), an entry with no `prev` (`Start`), a missing entry (`Gap`),
   or the limit, counted in blobs fetched, parts included (`Limit`).
3. A part that is missing, or past the limit, ends that entry's content:
   hand over what was read, with that part's digest in `missing`. It is
   not a `Gap`: the walk back goes on (unless the limit was reached).
   Parts are reached only through `more`, never by walking `prev`.
4. Hand the entries over oldest first, and record the new `seq`, expiry
   and `head`. The new `head` is the ref's target, even when the walk
   ended at `Gap` or `Limit`: entries left unread then are not revisited.

Content is arbitrary bytes. A partial `content` is a prefix of them,
which may end inside whatever the pattern above put there; that pattern
copes with it.

If the walk ends at `Start` or `Gap` without passing `head`, and `head`
was set, the writer has **restarted**: their ref expired, and the new chain
doesn't reach the old one. Report it rather than treating it as new
history.

## Properties

- **History lasts one lifetime.** Each entry expires on its own. A writer
  who wants older entries kept re-`PUT`s them, which extends their expiry.
- **Nothing is dropped unnoticed.** The chain is hashed, so a missing
  entry shows as a gap; a lower `seq` shows as a rollback (Pointer).
- **The server sees no chain.** `prev` is sealed, so it sees blobs of some
  size and a ref updated over time, not how they link.
