# Backlog

What is left to do, most pressing first. How work is done is in
`AGENTS.md`; the spec is `docs/`. The coordinator takes the next task from
"Next", and at the end of a round removes what is done and adds what came
up.

## Next

1. **Deploy.** Ask the user which host runs `ddd-server` (none named
   yet), then serve the app on Pages pointed at it. Verify the CI and Pages
   workflows on GitHub on the way.

Design work (metapatterns, the cleanups below) waits until chat is
deployed.

## Open questions

For the user.

- **Certificates: transferable or deniable?** Anyone with a generic
  certificate can verify the identity–author binding. A chat certificate
  also requires the chat ID, which a verifier could pass on.
- **Authors: derived or random?** Derived from the identity and a seed,
  nothing is stored per chat; random, a leaked identity key can't write as
  its authors.
- **Blob size before fetching.** A pointer holds only a digest; per-byte
  pricing needs a blob `HEAD` first.
- **Size limits.** Is 32 KiB right for blobs?
- A text form for write caps. Read-cap forms are specified in Linking.
- **Transport packaging:** lib-mode app build or a `ddd-client-js`
  artifact for the importable `client` (subbit's Ask 2)?

## Follow-ups

**Transport seam (payment)**

The module interface is the README's "Custom transport";
`app/public/demoCustomTransport.js` is its worked example. From
subbit's proposal, left:

- **Ask 2**: package `client` importable in the browser and Node
  (lib-mode app build or a `ddd-client-js` artifact), so harnesses
  drive the real client, not a copy of its driver loop.
- **Conformance kit** (needs Ask 2): a Node script driving the real
  `client` through a candidate transport against a scripted server.
  It checks that reads pass through untouched; a paid write completes,
  receipt applied; a refused first PUT plus admitted retry completes
  the operation once, in two rounds with byte-identical bodies; a
  terminal refusal rejects the call once, with the transport's cause;
  an aborted signal leaves nothing in flight; two tabs keep the
  transport's state consistent. subbit offers its payer as the first
  consumer and the assertions.
- **Cross-origin**: expose the `subbit` response header (the receipt)
  in `crates/server/src/lib.rs`'s CORS layer. Request headers already
  pass (`allow_headers` mirrors the request).
- **Stateful demo.** `demoCustomTransport.js` keeps its key in memory
  only, so a reload loses it. Persist it (wrapped under a
  non-extractable `CryptoKey` in IndexedDB) and the PUT count, per
  the README's "State"; its settings get an explicit erase.
- Notice event: a module dispatches `ddd-transport-notice` on a host;
  the app shows `detail.text` (plain, capped, prefixed with the
  module's host) as a toast.
- Document the style tokens modules may read (`--bg`, `--surface`,
  `--soft`, `--text`, `--muted`, `--line`, `--accent`, `--on-accent`,
  `--danger`, `--radius`, `--mono`) as best effort.
- A manual browser/phone pass of the widget (no browser in the dev
  sandbox): the keycard's look, the settings host's park/move
  choreography, safe-area — and the small-screen bottom bar's tab
  order (the nav is visually bottom but still early in DOM order).
- The App.vue park/move and clear wiring has no node test (no
  component harness; `@vue/test-utils` deliberately not added).
- The demo scopes by method and path only; a payment wrapper would
  also scope by the chosen origin (subbit's `dddWrite` does).
- `saveServer`'s catch has an unreachable `record("storage")` after
  its `throw` (pre-existing).
- Subbit-side widget feedback (their repo, recorded from the review):
  `startPayer` cannot pass the portal a host `mount`; an aborted
  consent wedges the portal and the next write auto-declines; the
  refusal cause is on the `ViewModel`, not the thrown error — plus,
  now, adopting the two hosts and the `install()`/`uninstall()`
  lifecycle.

**Chat**

- One server per chat is a single point of failure (no service
  guarantee). Later: support several chat servers as routing hints.
- If your own ref is bad, sending stops; best effort could send from
  `sent`.
- Clients trust the server's limits (a lie only causes missing data).
- `docs/pattern-chat.md` heading "Who knows what": a noun title?

**CLI**

- Invite and reply caps passed as arguments can appear in shell history
  and `ps`: add stdin or file input.
- No list or remove for chats.
- `cargo test -p ddd-e2e` alone needs `DDD_BIN` or a prior build.

**App**

- `checkServerBuild`'s bare catch reports every failure identically
  ("unreachable"): distinguish an invalid URL, a loaded transport's
  rejection, genuinely unreachable, and no build info, and log the
  cause. Found live: a loaded transport's rejection showed as "server
  unreachable" with no network event.
- `Chat.join` stores `invite.server` unvalidated (`ddd.js`); the
  other chat-server write paths validate. Validate at join.
- Test invite and reply QR scanning on two physical phones.
- Download the local Events log as JSON Lines (`.jsonl`). Export only the
  existing event timestamps and codes, never message text, chat codes,
  server URLs, keys, or raw errors.
- Let users change the server for an existing chat. Decide how members
  coordinate the switch and what happens to data stored on the old server.
- Keep the Refresh button still during refresh. Show a separate
  last-updated timestamp that advances after a successful refresh.
- Let users configure the polling interval in Settings.
- Local nicknames for members.
- Flag a new member's id seen in another chat (the CLI does).
- Your other devices' messages aren't shown: chat doesn't read your own
  ref back.
- Pause polling in hidden tabs.
- Harmless 404 console noise for refs not yet written.
- `ddd-wasm` has no `wasm-opt` (355 KB, 106 KB gzipped).

**Server**

- An expiry index for the sweeper instead of full scans.
- Request logging.
- Config file as JSON by default instead of TOML, loaded with `figment`
  (flags, env, file, defaults) instead of the hand-written merge. Figment
  ignores a missing file: keep failing on one.

**Tests and build**

- **Faster CI, not Nix.** Move CI to faster build options (plain cargo
  and pnpm with their caches, prebuilt toolchain actions), above all on
  the deploy paths (`pages.yml`: the app and the site; the server
  deploy), so a deploy doesn't wait on a full `nix flake check`.
  Nix stays for local checks.
- e2e: send every `reject` vector to a live server and expect `400`.
- `cargo doc -D warnings` fails: ``[`pointer`]`` in `patterns/mod.rs` is
  ambiguous with the primitive type; use `mod@pointer`.
- Clippy runs only on default features; no-default builds are only
  `cargo test`ed.

**Feed and pointer (parked)**

- Nothing re-`PUT`s older entries; the split overhead is conservative.
- A writer whose pointer doesn't open fails with `Error::Open`:
  `pointer::Write` opens the current target (for feed's `prev`) though a
  plain pointer write needs only the `seq`. Split `Write` into a `GET`
  step returning the current ref and a `PUT` step, and drop the `Blobs`
  closure.
- The pointer and feed docs treat a rollback as an error; under
  "Integrity" a replay is stale. Align them.
- `docs/pattern-feed.md`: a walk ending at `Gap` without reaching `head`
  counts as a restart, so a slow reader whose unread entries expired is
  told the writer restarted. Proposed: restart = `Start` without reaching
  `head`; `Gap` = missed entries. Also define `limit = 0` (reject it), and
  `Follow` as `{ last: Option<(seq, expire_at)>, head }`.

## Cleanups

From a code review, checked against the current code. Each stands alone;
none changes behaviour.

- **Plaintext pointer fetch.** `pointer::{Fetch, Target}` and
  `Error::Missing` fetch a target as a plaintext blob; no client uses them.
  Cut them.
- **`Expires` parsing.** `header::parse_expires`, the `std` features of
  `ddd-client` and `ddd-dto`, and the `cfg(feature = "std")` fields
  `RefHead.expires` / `BlobHead.expires` have no reader. Move `expires()`
  and `httpdate` to `ddd-server`; drop the rest and `std` from the
  features check.
- **Errors.** Client-side conditions dressed as server refusals:
  `seq` overflow as `Refused(Seq)` (`pointer.rs`), no room as
  `Refused(TooLarge)` (`feed.rs`). Add `patterns::Error` variants. The
  server's ad-hoc `400`s and `405` bypass `dto::Error`; `App::new` returns
  `Result<_, String>`; `server/lib.rs` uses a literal `"content-length"`
  beside `header::CONTENT_LENGTH`.
- **Test layers.** The vector "recompute" tests (`core/tests/vectors.rs`,
  `client/tests/pattern_vectors.rs`) repeat what `file_is_generated` and
  the generators' asserts pin. Unit tests in `refs.rs` and `encoding.rs`
  repeat the `reject` vectors and data-encoding itself. The e2e protocol
  tests repeat `server/src/tests.rs`. Keep the e2e pointer race and
  rollback replay.
- **Flake.** `ddd-core-riscv32` and `ddd-dto-riscv32` are subsumed by
  `ddd-client-riscv32`; `cli` in the features loop duplicates `nextest`.
- **Terminal Markdown.** `show.rs` styles bold and italic with
  `pulldown-cmark`; keep only the escaping (`safe`).
- **Doc comments restating `docs/`** (module headers, copied tables and
  prose): one line and a link, so there is one source of truth.
- **Dead or misplaced API.** `ddd_core::PROTOCOL` (unused; labels
  hard-code `"ddd/v1"`), `pub` on `Ref::verify_signature` /
  `check_expiry`, `Route: FromStr`; `Precondition::holds` belongs in the
  server.
- **Docs hygiene** (the user's call, as `docs/` is the spec). Snippets
  import crates that don't exist (`ddd_protocol`, `ddd_capability`,
  `ddd_identity`). Docs list dependencies inconsistently. The Errors table
  lacks `405` and `500`. No vector for the 24-byte capabilities encoding.
- **Crates** (the user's call). Move `Capabilities` into `ddd-core` or
  fold `ddd-dto` into it; move the e2e tests to `crates/server/tests/`
  (`ddd-e2e`'s library is empty).

## Later

- More algorithms (hashes, signature schemes, post-quantum keys) under a
  new protocol version.
- **Files** via ERIS (eris.codeberg.page), stored as blobs, rather than a
  DDD file pattern: its 1 KiB and 32 KiB blocks fit this design.
- **Metapatterns.** Feed, chat and files share mechanisms without one
  being built on another: *seal* (bytes under a seed and author), *slot*
  (a ref naming a sealed digest), *chain* (items naming the previous by
  digest, walked back to a known one; a counter makes gaps countable),
  *split* (content over several blobs; ERIS), *derive* (an author from an
  identity and a seed), *handshake* (invite and reply caps exchanged
  out of band). A pattern would fix its own flat format and cite
  mechanisms for behaviour. Extract them once chat, feed and an ERIS
  file exist to generalise from.
- **Log with spot-checks:** a device writes readings as a feed and, every
  *N* writes, fetches a random recent entry back; a missing one shows the
  store isn't keeping what it's paid for. A pattern to write.
- **Mailboxes (parked).** DDD has no inbox: a reader must be told where to
  look, so no one can leave something for you unannounced.

## Prior art

For design work.

- **Tahoe-LAFS:** untrusted storage servers, immutable content plus signed
  mutable slots, and read and write capabilities. DDD takes the cap model
  and terms; it differs in one plain HTTP server instead of an
  erasure-coded grid, a fixed-size ref naming a blob instead of a mutable
  file, compare-and-swap for concurrent writers, and a client small enough
  for a microcontroller.
- **BEP 44, Pkarr, IPNS:** signed mutable records with a sequence number.
  DDD adds a signed expiry (no replay once forgotten) and a sealed payload.
- **Secure Scuttlebutt, Hypercore:** signed append-only feeds chained by
  hash. DDD's feed pattern chains sealed entries behind one ref.
- **Nostr:** dumb relays storing signed events whose meaning clients
  define. DDD's server is as dumb, and also blind.
