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

The transport widget round landed (through f0ed788): the README's
"Custom transport" section defines the module interface —
install-on-import with per-request resolution, the pinned
`DddTransport` call profile, the optional `install()`/`uninstall()`
lifecycle (clearing the knob asks a loaded module to leave; a cached
re-save reinstalls), the two hosts (`<ddd-transport>` for terse status
in the masthead, `<ddd-transport-settings>` for a module's controls
under Settings → Transport; both live for the app's whole lifetime,
one element moved, never re-created), and the transparency norm (act
only on your method-and-path scope; forward every other request
untouched, the same init by identity).
`app/public/demoCustomTransport.js` is the worked example: its own
WebCrypto Ed25519 key, managed in the settings host, signing each
in-scope PUT's `PAY4PUT` header. Proposals untracked at the root:
`payer-widget.md`, `ddd-transport-seam.md`, `demo-widget/`. Left:

- **Ask 2**: package `client` importable in the browser and Node
  (lib-mode app build or a `ddd-client-js` artifact), so harnesses and
  the transport conformance kit drive the real client, not a driver
  copy (`demo-widget/paid-chat.mjs` carries one).
- **Cross-origin**: allow and expose the `subbit` header in
  `crates/server/src/lib.rs`'s CORS layer; same-origin deployments need
  nothing.
- The knob's papercuts (predating the round): `transportUrl` rejects
  query strings, so a cache-busting module URL is refused; another
  tab's save doesn't refresh this tab's Settings display until reload
  (same as the server field); the startup import races the first poll,
  so a wrapper may miss it.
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
