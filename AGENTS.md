# Agents: working on DDD

How work on DDD is done. The spec is `docs/` (start at `docs/README.md`);
what to do next, open questions and follow-ups are in `backlog.md`.

## Decisions

- **Chat only** for now. Files later via ERIS, no home-made file pattern.
  Feed is parked.
- **Chat is flat** (`docs/pattern-chat.md`): `[n, time, prev, body]`
  behind a pointer, no splitting. Invite and reply links use Read
  Sharing (Linking); accepting a chat certificate is a local choice.
- **Integrity, never service** (`docs/protocol.md` "Integrity"): refs and
  blobs may go missing, be stale or be replayed at any time. Failing a
  check is **bad** (loud, data never used); absent or out of date is
  **missing** (quiet, carry on).
- **Payment, if any, is a layer in front** of the server; DDD itself
  doesn't change for it.
- Nothing is deployed, so nothing migrates: formats change freely.
- Headings in docs are short noun titles.

## Coordinating a round

The coordinator takes the next task from `backlog.md` "Next" and owns
that file.

1. **Ask the user** before starting each task or deleting branches.
   **Never merge to or push `main` yourself** — merging is the user's
   alone (see 3).
2. **Run each task** in a subagent with `isolation: "worktree"`, branching
   from `main` (or from the task it builds on, if that isn't merged). Give
   it a self-contained prompt with the text pasted in: its task from
   `backlog.md` (with any open question it touches), "Decisions", "Rules
   for every task", "Defaults" and "Infrastructure" from this file, and
   the `docs/` files it implements.
   Tell it not to touch this file, `backlog.md` or `docs/`.
3. **When it comes back:** review the diff (conformance to `docs/`,
   correctness, the feature hierarchy, dependency rules); send back real
   problems. Run `nix flake check` on the branch yourself ("running 0
   flake checks" means the agent already built that commit: fine).
   **Never merge to `main`**: the round ends on the task branch (and
   the user's review branch, fast-forwarded if they keep one); what
   reaches `main`, and when, is the user's hand.
4. **Update on the task branch:** in `backlog.md`, remove what is
   done, add the follow-ups and open questions that came up, and order
   "Next"; here, "Decisions" and "Infrastructure" if they changed.
   Commit as the user; the bookkeeping rides the user's merge to
   `main`.
5. **Report** to the user: what was done, what was checked, open
   questions, follow-ups. End with a short prompt telling the next
   coordinator to read `AGENTS.md` and `backlog.md` and take the next
   task.

Delete finished worktrees under `.claude/worktrees/` and their
`worktree-agent-*` branches.

## Rules for every task

- Read `docs/` first: it is the spec. Don't change it. If it is wrong or
  unclear, stop and put the question in your final report instead of
  guessing.
- Do only your task. Note anything else under "Follow-ups" in your report.
- Work on a branch `task/<id>-<short-name>` and commit there. Don't push or
  merge. Don't edit `AGENTS.md`, `backlog.md` or `docs/`.
- `nix flake check` must pass before you report done.
- Rewrite freely: old code that doesn't fit `docs/` is deleted, not
  adapted around.
- Rust 2024 edition, `rust-version` = latest stable. `ddd-core`, `ddd-dto`
  and `ddd-client` without `std`, `cli` and `wasm` are `no_std` + `alloc`,
  and depend on nothing that can't run on a microcontroller.
- **Layers are features, not crates.** Each pattern in `docs/` is a module
  under `ddd_client::patterns` behind its own cargo feature, named after
  the pattern (`capability`, `pointer`, `feed`, `identity`, `read-sharing`,
  `chat`). A feature depends only on the features of the docs it depends
  on; `cli` and `wasm` sit on top. The `ddd-client-features` check builds
  and tests each feature alone: keep it in step.
- Keep commentary focused, relevant and terse: code comments, docs,
  commit messages and reports alike. Say what the reader needs and
  stop; less is often more.
- Words as in `docs/`: author, signing key / verifying key (never
  public/private key), seed, read cap / write cap, pointer, target, entry.
- Dependencies: all declared in the root `[workspace.dependencies]`;
  member crates use `x.workspace = true` (plus `optional = true`). Ed25519
  is `ed25519-dalek` (its `SigningKey`, `VerifyingKey`, `Signature`);
  SHA-256 is `sha2`; base64url is `data-encoding`; AEAD is
  `chacha20poly1305` 0.11. CBOR (`minicbor`) is the encoding for any
  structured bytes we define, local state included (JSON only for the
  dev-only vector files); fixed formats in `docs/` stay as they are.
- Keep lines of code low: prefer a small, well-known crate to hand-written
  code unless there's a concrete reason (no `no_std`, heavy dependencies).
  Don't hand-roll encoders, parsers or crypto.
- Operations are sans-IO (`request()` / `read(&Response)`); an error ends
  an operation and changes nothing. Randomness (nonces, seeds, keys) comes
  from the caller; so does time (`now`).
- Use subagents where they suit the work; keep the main session for
  decisions and the final check.
- Commits as the user: `git -c user.name=waalge -c
  user.email=waalge@kompact.io commit`, one-line messages, no trailers.
- Nix here needs `NIX_CONFIG="experimental-features = nix-command
  flakes"`. The flake sees only files tracked by git: `git add` new files
  before `nix flake check`.

## Defaults

| Question | Default |
| --- | --- |
| Blob size limit | 32 KiB |
| Lifetimes | 30 days for blobs and refs |
| Polling | plain polling; chat with a plain `GET` of each ref |
| Client TLS | rustls on `ring` (not locked in) |
| App | Vue PWA, no app-store wrapper |

## Infrastructure

- **Layout.** Crates in `crates/<name>`: `ddd-core`, `ddd-dto`,
  `ddd-server` (bin), `ddd-client` (lib, bin `ddd`, wasm bindings),
  `ddd-e2e` (tests against a real server); the Vue app in `app/`. License
  `Apache-2.0 OR MIT`.
- **Flake** (crane + fenix). Packages `ddd-server` (default), `ddd-client` (the `ddd` binary), `ddd-wasm`, `ddd-app` and `site`
  (`docs/` as HTML, `cargo doc` and the app). Checks: builds, `clippy`, `fmt`, `nextest`,
  `ddd-client-features` (each feature alone), riscv32 builds of the
  `no_std` crates (`ddd-core`, `ddd-dto`, `ddd-client`), `ddd-wasm`,
  `ddd-wasm-clippy`, `ddd-wasm-node`, `ddd-app`, `ddd-app-server` (the app
  against a real server on a free port; Linux only). `wasm-bindgen-cli` is
  in the devShell. Extend or replace checks as the tasks need.
- `nextest` sets `SSL_CERT_FILE`. `wasm-bindgen = "=0.2.130"` and
  `js-sys = "=0.3.107"` move together, only to a version nixpkgs has as
  `wasm-bindgen-cli_X_Y_Z`.
- **Server plumbing:** axum 0.8 + redb, CORS any origin, an expiry
  sweeper, config by flag or env (`DDD_LISTEN`, `DDD_DATA`, `DDD_MAX_*`,
  `DDD_SWEEP_INTERVAL`).
- **CI:** `ci.yml` runs `nix flake check`; `pages.yml` deploys `.#site`
  after CI on `main`. Neither verified on GitHub yet.
