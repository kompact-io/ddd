# Pattern: Chat

Depends on:

- [Protocol](./protocol.md)
- [Capability](./pattern-capability.md)
- [Pointer](./pattern-pointer.md)
- [Identity](./pattern-identity.md)

## Purpose

A few people exchange messages that only they can read, each knowing who
wrote what, through a server that learns neither.

## Representation

```rust
use ddd_capability::Seed;
use ddd_identity::Cert;
use ddd_protocol::Digest;

/// What a new member is given, shown as a QR code: the chat's seed, the
/// giver's certificate (their identity and their author in this chat),
/// and the server.
pub struct Setup {
    pub seed: Seed,
    pub cert: Cert,
    pub server: String,  // base URL
}

/// One message, before sealing. Its blob is
/// seed.seal(author, cbor(message)), where cbor(message) is the CBOR
/// array [n, time, prev, text] (null for None, text a byte string).
pub struct Message {
    pub n: u64,               // 0 for a member's first, then +1 each
    pub time: u64,            // the sender's clock, Unix seconds
    pub prev: Option<Digest>, // the sender's previous message, if known
    pub text: Vec<u8>,        // UTF-8 Markdown
}

/// A message, by its number, time and blob's digest.
pub struct Last {
    pub n: u64,
    pub time: u64,
    pub digest: Digest,
}

/// A chat as one member's client keeps it. Its bytes are the CBOR array
/// [seed, server, sent, [[cert, held], …]] (null for None, a Last as
/// [n, time, digest]). The write cap and your own cert are derived from your
/// identity and the seed, so they aren't stored.
pub struct State {
    pub seed: Seed,
    pub server: String,
    pub sent: Option<Last>,               // your newest message sent
    pub members: Vec<(Cert, Option<Last>)>, // each one's newest message held
}
```

A chat is a seed shared by its members. Each member has one ref: its
write cap is `Id::write_cap(seed)`, and each other member reads it with
the read cap `(cert.author, seed)`. Chat adds no domain label to the
author's derivation, so no other pattern may write under a chat's seed.
The ref is a [pointer](./pattern-pointer.md) whose target is the member's
newest message. `text` is decoded lossily (invalid bytes become U+FFFD)
and rendered as far as the client can. A message must fit in one blob:
a longer one is refused, not split.

As text (for a QR code, or to paste), a `Setup` is

```text
ddd:v1:chat:<base64url-nopad(seed ‖ id ‖ author ‖ sig)>:<server>
```

with the certificate's bytes as in [Identity](./pattern-identity.md): the
160 bytes are 214 characters, and the server's base URL follows as is.

## Use

Starting, joining, adding:

1. Alice makes a seed and shows her `Setup` to Bob in person.
2. Bob checks `cert`'s signature. If he knows `cert.id` from another chat, it's the
   same Alice; otherwise he trusts the code because she showed it. He
   shows his `Setup` back.
3. Alice checks Bob's `cert` the same way. Each now has the other as a
   member.

Membership is whoever's `Setup` you've scanned; nothing about it is stored
on the server. A third member exchanges codes with each of the others. A
member can't be removed: start a new chat with a new seed.

The server keeps nothing for sure (see
[Protocol](./protocol.md#integrity)), so a client relies
on its `State` and uses the server's copies only to learn what's new.
Anything else it shows (the messages themselves) it keeps as it likes.

Sending, with your write cap and `sent`:

1. `GET` your ref, for its `seq` and the precondition. If it's there and
   opens, its target is `prev`. If that is `sent`'s digest, `n` is
   `sent.n` + 1. Otherwise another of your devices sent it (or the server
   replays an old ref of yours): fetch it, and `n` is the larger of its
   `n` and `sent.n`, + 1; if it's missing, `sent.n` + 1 (0 without
   `sent`). Its `n` is yours: your ref's signature covers its digest. If
   there's no ref, `prev` and `n` come from `sent` alone (`None` and 0
   without it).
2. Seal the `Message`, with `time` now, and write it as in
   [Pointer](./pattern-pointer.md). If the ref changed meanwhile (the
   precondition fails), start again from 1. Record the new `sent`.

Reading a member, with their read cap and `held`:

1. `GET` their ref and check it as the server does (author, signature,
   expiry, allowing 60 s for clock skew). No ref, or an expired one:
   nothing new. Open its pointer: the target's digest. If it is `held`'s
   digest, nothing new.
2. Fetch the target, check its digest and open it. If it's missing: the
   **newest is missing**, nothing new. If its `n` is not above `held.n`
   and its `time` is not after `held.time`, it is **stale** (an old ref,
   replayed or not yet replaced): nothing new. If its `n` is not above
   `held.n` but its `time` is after, the member **restarted** (lost their
   state, or began again): read on as if nothing were held.
3. Walk `prev` back from the target, checking and opening each message,
   until `held`'s digest, an `n` not above `held.n`, a `prev` of `None`,
   a missing or bad message, or the client's limit.
4. Hand over the messages read, oldest first, and set `held` to the
   target. Say if messages were **missed**: the oldest read is above
   `held.n` + 1 (or above 0 without `held`).

Chat keeps no `seq` and makes no rollback check: a replayed ref shows as
stale, never as new.

A client shows messages across members by `time`, then as received.
`time` is the sender's claim; nothing checks it.

### Errors

The server guarantees nothing but what checks (see
[Protocol](./protocol.md#integrity)), so every outcome is
one of three:

- **Good:** everything was there and checked.
- **Missing** (poor, but normal): something wasn't there, or was out of
  date: no ref, an expired or stale one, a missing blob, messages missed.
  Report it quietly, hand over what was read, carry on.
- **Bad** (unsafe): something failed a check, so it was forged, altered,
  or isn't what chat writes: a signature, a digest, a seal that doesn't
  open, bytes that aren't a `Message`, a cert that doesn't verify. Report
  it loudly and never use that data. Bad data in the ref or the target
  leaves that member's `held` as it was; bad data further back only ends
  the walk, and what was read and checked before it is handed over.

### Recovery

Best effort, from whatever is left:

- **Lost `State`:** exchange `Setup`s again with each member (each
  holds only their own cert and yours). Your own ref, if still there,
  gives `n` back on your next send.
- **Two devices, one identity:** each learns the other's last message
  from the ref when it sends (step 1). An `n` used twice only skews a
  reader's count of missed messages.
- **Your ref missing, `sent` kept:** carry on from `sent`; readers report
  your newest message's `prev` as missed.

## Who knows what

Alice and Bob chat; Victor runs the server; Chuck is nosy: he can send
Victor any request he likes, and nothing more.

| Fact                                   | Alice | Bob | Victor | Chuck |
| -------------------------------------- | ----- | --- | ------ | ----- |
| message text, time, number             | ✓     | ✓   |        |       |
| which message a ref names; the chain   | ✓     | ✓   | (1)    |       |
| that Alice's author is Alice           | ✓     | ✓   |        |       |
| same Alice in two chats                | ✓     | ✓   |        |       |
| Alice's and Bob's authors share a chat | ✓     | ✓   | (2)    |       |
| authors, `seq`, expiry, sizes          | ✓     | ✓   | ✓      | (3)   |
| who connects, when, how much           |       |     | ✓      |       |

1. Only from timing: a message and a ref written together.
2. Only from who polls what.
3. Only for a ref whose author he already knows: the server lists
   nothing, and a ref is found only by its author. Even then he sees
   only that ref, and can't open its pointer or name its target.

## Properties

- **Polling leaks interest.** A member's client polls every other
  member's ref, so the server can group authors by who reads them. Hiding
  that is the transport's job (separate connections, a mix network).
- **Anyone with a member's `Setup` can read.** It holds the seed. Show it
  only to members.
- **Attribution is the certificates'.** See [Identity](./pattern-identity.md)
  for what a certificate discloses, and to whom.
