# Pattern: Read Sharing

This pattern shall be called 'Linking'.

Depends on:

- [Protocol](./protocol.md)
- [Capability](./pattern-capability.md)
- [Pointer](./pattern-pointer.md)

## Purpose

Instead of sharing bytes out of band, put them behind a sealed pointer
and share its read cap. The out-of-band exchange stays the same size
regardless of the payload. The consumer decides what the bytes mean and
what checks they must pass.

## Representation

A [read cap](./pattern-capability.md) has three representations:

| Form | Representation |
| --- | --- |
| Raw | `author ‖ seed`: 32 bytes each, 64 bytes total |
| Base64url | The raw bytes as canonical base64url without padding, exactly 86 characters |
| URI | `ddd:v1:read:<cap>` with an optional query; `<cap>` is the same base64url text |

The base64url value can be inserted into or extracted from the URI
unchanged. The raw and base64url forms carry no metadata. Any of the
three forms can carry a read cap used by another pattern.

```text
ddd:v1:read:<cap>?server=https%3A%2F%2Fddd.example&hint=chat.invite
```

The query is a nonempty list of `name=value` pairs separated by `&`.
Names match `[a-z][a-z0-9-]*` and must not repeat. Values are nonempty
UTF-8 strings: encode bytes outside `[A-Za-z0-9._~-]` as `%HH`. There is
no fragment.

- `server` is an HTTP(S) base URL with no user information, query or
  fragment. If absent, use the server supplied by the receiving context
  or its configured default. If neither is available, ask for the URL.
  Apply the client's server policy before connecting.
- `hint` is an application hint. The receiving operation decides
  what it expects; this field does not establish the type or validity
  of the payload.
- Other names are optional extensions. Readers ignore names they do not
  understand. An extension cannot change how the cap is decoded or
  relax any check.

Query fields are not part of the cap and are not authenticated. They
are handled by the client, not forwarded as DDD request parameters.

## Use

1. For each share, make a fresh signing key and a fresh secret seed.
   Seal the bytes with `seed.seal(author, bytes, nonce)` using a fresh
   nonce. The sealed bytes must fit in one blob; they are not split.
2. Publish the blob and then its pointer, as in
   [Pointer](./pattern-pointer.md). Use `seq = 0` and
   `If-None-Match: *`, with the same short expiry for both objects.
   Do not update or reuse the ref. To share again, make a new one.
3. After both writes succeed, pass the read cap out of band. The signing
   key stays with the sender.
4. The reader fetches the ref, checks its author, signature and expiry,
   and opens its pointer. Fetch the target, check its digest, and open
   the seal. Hand the bytes to the consumer only after these checks pass.

An absent or expired ref or an absent blob is **missing**. A failed
check is **bad**: report it and do not use the bytes.

## Properties

- **Bearer secret.** Anyone with the cap can read the payload while it
  is available. The cap does not let them update the ref.
- **No identity or delivery guarantee.** The ref's signature checks
  against the author in the cap. It does not identify the person who
  shared it or prove that anyone received it. The server can withhold
  either object or replay the signed ref until it expires.
- **No revocation or single use.** Expiry limits when clients accept
  the ref. It does not revoke copies of the cap or data already fetched.
