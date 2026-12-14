# <img src="app/public/icon.svg" alt="" width="28" height="28"> DDD

A digital dead drop: content-addressed blobs and signed, updatable refs on an
HTTP store that neither reader nor writer has to trust. The spec is
[`docs/`](docs/README.md); what is left to do is in [`backlog.md`](backlog.md).

## Quickstart: a chat between the web app and the CLI

One server, one user in the browser, one on the command line. Run each
step in its own terminal, from the repository root.

You need Rust (stable, with the `wasm32-unknown-unknown` target),
`wasm-bindgen-cli` 0.2.130 (the same version as the `wasm-bindgen` crate),
Node.js and pnpm. `nix develop` gives you all of them.

**1. Server** (listens on `127.0.0.1:8080`, the default for both clients):

```sh
cargo run -p ddd-server -- --data /tmp/ddd.redb
```

**2. Web user.** Build the wasm bindings into `app/ddd-wasm`, then serve
the app with Vite:

```sh
cargo rustc -p ddd-client --lib --crate-type cdylib --release \
  --target wasm32-unknown-unknown --no-default-features --features wasm
wasm-bindgen --target web --out-dir app/ddd-wasm --out-name ddd \
  target/wasm32-unknown-unknown/release/ddd_client.wasm
cd app && pnpm install && pnpm dev
```

Open the URL it prints (`http://localhost:5173`). On first use, choose
**Generate signing key** or **Import signing key**. The app keeps the key
and chats in the browser's IndexedDB; a private window starts without a key.

Settings shows your shareable verifying identity. The download icon saves
`ddd-signing-key.bin`, the raw 32 Ed25519 signing-key bytes with no header,
encoding or newline. Keep this file safe and never share it. Importing it on
the identity setup screen restores the identity, not its chats. The red trash
icon removes only the saved signing key on this device. Existing chats are
read-only without their original signing key.

**3. CLI user.** Make an identity in a throwaway state directory:

```sh
export DDD_DIR=/tmp/ddd-cli               # default ~/.ddd
alias ddd='cargo run -q -p ddd-client --'
ddd id new                                # prints your id
```

**4. Set up the chat.** One side starts it, and so makes the chat's
seed; the other joins. Setups (`ddd:v1:chat:…`) are passed out of band:
here, copy and paste. A setup holds the seed, so whoever has it can read
the chat. Either way works:

- *CLI starts.* `ddd chat start test` prints the CLI's setup. In the app:
  paste it under "Or join one" and press **Join**. The app opens the chat
  and shows its own setup (text and QR code); copy it, then
  `ddd chat add test '<app setup>'`.
- *Web starts.* In the app: name the chat, **Start a chat**, copy the setup
  it shows. Then `ddd chat join test '<app setup>'` prints the CLI's setup;
  in the app, paste it under "Add a member" and press **Add**.

Both sides now list the other as a member (`ddd chat members test`).

**5. Chat.**

```sh
ddd chat send test 'hello from the *CLI*'
ddd chat poll test                        # prints new messages; Ctrl-C to stop
```

In the app, type a message and **Send** (Ctrl+Enter). The app polls
every 10 s (or press **Refresh**); `ddd chat poll` every 10 s
(`--interval`, or `--once`). Messages are Markdown.

Two CLI users work the same way, each with its own `DDD_DIR` (or
`--dir`): one `chat start`s, the other `chat join`s with that setup, the
first `chat add`s the setup it prints.

## Build and check

Everything goes through the Nix flake (flakes enabled):

```sh
nix develop               # shell: Rust (fenix stable, wasm32 + riscv32imc), cargo-nextest, Node.js, pnpm
nix build                 # ddd-server
nix build .#site          # docs/ and rustdoc as HTML, and the app, with result/index.html
nix flake check           # build, clippy -D warnings, fmt, tests, no_std builds
```

Inside the shell, the usual `cargo build`, `cargo test` and `cargo nextest run` work.

## Layout

| Path | Contents |
| --- | --- |
| `crates/core` | protocol core, `no_std` + `alloc` |
| `crates/dto` | HTTP surface shared by server and client |
| `crates/server` | HTTP service (`ddd-server`) |
| `crates/client` | client: the sans-IO protocol client (`no_std` + `alloc`) and a blocking HTTP transport (`cli`) |
| `crates/e2e` | end-to-end tests: server and client over HTTP |
| `vectors/` | test vectors (`ddd-v1.json`) |
| `site/` | index page for the published site |

## CI and Pages

Two GitHub Actions workflows, both installing Nix with
`DeterminateSystems/nix-installer-action` and caching the Nix store in the
GitHub Actions cache with `DeterminateSystems/magic-nix-cache-action`:

- `.github/workflows/ci.yml` runs `nix flake check` on every pull request
  and every push to `main`. A newer push cancels the older run.
- `.github/workflows/pages.yml` runs after CI succeeds on a push to `main`
  (or by hand, from the Actions tab). It builds `.#site`, which CI's check
  has just built and cached, and deploys it to GitHub Pages. Deploys don't
  overlap; only the newest queued one runs.

One-time setting: **Settings → Pages → Build and deployment → Source:
GitHub Actions**.

Actions are pinned to commit hashes, with the version in a comment. For a
cache shared with developer machines, a Cachix cache could replace or sit
beside the Magic Nix Cache.
