# DDD test vectors

`ddd-v1.json` holds fixed inputs and the outputs the protocol
(`docs/protocol.md`) requires for them, for checking any implementation
(Rust, WASM, a microcontroller, a reimplementation) against `ddd-core`.
Don't edit it by hand; regenerate it with

```sh
cargo run -q -p ddd-core --example vectors > vectors/ddd-v1.json
```

(source: `crates/core/examples/vectors.rs`). The output is deterministic.
`crates/core/tests/vectors.rs` checks that the file is what the generator
prints, and recomputes every vector.

## Format

- Byte strings are lowercase hex.
- Unsigned 64-bit integers (`seq`, `expire_at`, `now`, `max_lifetime`) are
  decimal **strings**, since JSON numbers lose precision past 2^53 in
  JavaScript.
- `*_b64` fields are base64url without padding, as in paths.

| Key | Each entry | Check |
| --- | --- | --- |
| `blobs` | `body`, `digest`, `digest_b64` | `digest = SHA-256(body)` |
| `refs` | `seed`, `author`, `author_b64`, `seq`, `expire_at`, `payload`, `signed`, `sig`, `ref`, `now`, `max_lifetime` | the Ed25519 key from the 32-byte `seed` (RFC 8032) is `author`; `signed = "ddd/v1/r/sig" ‖ seq ‖ expire_at ‖ payload` (big-endian); `sig` signs `signed` (Ed25519 is deterministic); `ref` is the 184-byte encoding; decoding `ref` and verifying it at `now` with `max_lifetime` succeeds |
| `reject` | `comment`, `ref`, `now`, `max_lifetime`, `error` | `error` is `Decode` if `ref` must not decode (not 184 bytes, or the author isn't a canonical point encoding), otherwise the first failing check of `Ref::verify`: `Signature`, `Expired` or `TooFarAhead` |

The seeds are those of RFC 8032 §7.1 TEST 1 and TEST 2, so `author` can be
checked against the RFC too.

The small-order author and small-order `R` vectors pass lax (cofactorless)
Ed25519 verification, so rejecting them shows the strict checks are in
place. A server answers every `reject` vector with `400`.

## Patterns

`ddd-v1-patterns.json` does the same for the patterns
(`docs/pattern-capability.md`, `pattern-pointer.md`, `pattern-feed.md`,
`pattern-identity.md`, `pattern-read-sharing.md`, `pattern-chat.md`).
Regenerate it with

```sh
cargo run -q -p ddd-client --features chat,feed --example pattern_vectors > vectors/ddd-v1-patterns.json
```

(source: `crates/client/examples/pattern_vectors.rs`; checked by
`crates/client/tests/pattern_vectors.rs`). Nonces are fixed here; real
ones are random. Same format rules as above; `null` stands for `None`.

Every `seal`, `pointer`, `entry` and `message` vector has its cap: `signing_key` (a
32-byte Ed25519 seed, RFC 8032 TEST 1 or 2), its `author`, the `seed`, and
`key = H("ddd/v1/key", seed) = SHA-256("ddd/v1/key" ‖ seed)`.

| Key | Each entry also has | Check |
| --- | --- | --- |
| `seal` | `nonce`, `plaintext`, `sealed` | `sealed = nonce ‖ XChaCha20-Poly1305(key, nonce, aad = author, plaintext)` (ciphertext then 16-byte mac), and it opens to `plaintext` |
| `open_fails` | `comment`, `author`, `seed`, `sealed` | doesn't open under that `seed` and `author` |
| `pointer` | `target`, `nonce`, `payload`, `seq`, `expire_at`, `ref` | `payload` (72 bytes) is `target` sealed as above; `ref` is that payload signed at `seq` and `expire_at` |
| `entry` | `comment`, `prev`, `more`, `content`, `cbor`, `nonce`, `blob`, `digest` | `cbor` is the CBOR array `[prev, more, content]` (null for `None`, byte strings); `blob` is `cbor` sealed as above; `digest = SHA-256(blob)` |
| `entry_reject` | `comment`, `cbor` | `cbor` isn't an entry |
| `read_share` | `raw`, `cap_b64`, `uri`, `plaintext`, `nonce`, `pointer_nonce`, `blob`, `ref`, `now`, `expire_at` | `raw = author ‖ seed`, and the cap encodes in bare and URI forms. `blob` seals `plaintext`; the ref at seq 0 seals its digest in the pointer and uses the same expiry as the blob |
| `message` | `comment`, `n`, `time`, `prev`, `body`, `cbor`, `nonce`, `blob`, `digest` | a chat `Message` (`docs/pattern-chat.md`): `cbor` is `[n, time, prev, body]`; a body is `[0, text bytes]` or `[1, chat certificate bytes]`. `blob` seals `cbor`; `digest = SHA-256(blob)`. The cap is the first `identity` vector's author |

The identity vectors have no cap fields of their own:

| Key | Each entry has | Check |
| --- | --- | --- |
| `identity` | `id_signing_key`, `id`, `seed`, `author_signing_key`, `author`, `cert_signed`, `sig`, `cert` | `id` is the Ed25519 key of `id_signing_key` (RFC 8032 TEST 1 or 2); `author_signing_key = H("ddd/v1/author", id_signing_key, seed)`, and `author` its key; `cert_signed = "ddd/v1/cert" ‖ author`; `sig` signs `cert_signed` under `id_signing_key`; `cert = id ‖ author ‖ sig` (128 bytes) |
| `cert_reject` | `comment`, `cert` | `cert` (`id ‖ author ‖ sig`) doesn't verify |
| `invite` | `id_signing_key`, `seed`, `chat_id`, `cert`, `id_signed`, `author_signed`, `server`, `roster`, `cbor` | `chat_id = H("ddd/v1/chat/id", seed)`; `cert = id ‖ author ‖ id_sig ‖ author_sig` (192 bytes). `id_signed` and `author_signed` are the two signature inputs from `pattern-chat.md`. `cbor` is `[seed, server, cert, roster]`; the roster is empty or contains optional chat certificates |
