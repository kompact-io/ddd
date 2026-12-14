# <img src="app/public/icon.svg" alt="" width="28" height="28"> DDD

A digital dead drop: content-addressed blobs and signed, updatable refs on an
HTTP store that neither reader nor writer has to trust. The spec is
[`docs/`](docs/README.md); what is left to do is in [`backlog.md`](backlog.md).

## Quickstart

Use `nix develop` or bring stable Rust with the `wasm32-unknown-unknown`
target, `wasm-bindgen-cli` 0.2.130, Node.js, and pnpm. Start from the repo root
in three terminals.

**Server**

```sh
cargo run -p ddd-server -- --data /tmp/ddd.redb
```

**Web app**

```sh
cargo rustc -p ddd-client --lib --crate-type cdylib --release \
  --target wasm32-unknown-unknown --no-default-features --features wasm
wasm-bindgen --target web --out-dir app/ddd-wasm --out-name ddd \
  target/wasm32-unknown-unknown/release/ddd_client.wasm
cd app && pnpm install && pnpm dev
```

**CLI**

```sh
export DDD_DIR="$(mktemp -d)"
alias ddd='cargo run -q -p ddd-client --'
ddd id new
ddd chat start test
ddd chat invite test
```

Open the Vite URL, generate a signing key, and use **Join** with the CLI’s
invite code. Check and accept the invite; copy the app’s reply code back
to the CLI. Share codes privately. The invite and reply are short-lived
read shares. `ddd chat invite --share-server URL test` can publish an
invite on a different server from the chat.

```sh
ddd chat accept-reply test '<app reply code>'
ddd chat send test 'hello from the CLI'
ddd chat poll test
```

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
