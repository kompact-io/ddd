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

## Ad-hoc deployment

Use a **NixOS** host (or any systemd host with Nix) with the same Linux
system as the build (`x86_64-linux` or `aarch64-linux`), and Nix with
flakes on the build machine. The SSH account must be able to import the
closure into the host's Nix store (`ssh-ng`, with Nix trust or signatures)
and run the bundle's scripts as root. No DDD secrets are needed.

### Host setup

- **Storage:** a dedicated filesystem on a finite volume, sized for the
  storage budget and mounted at `/var/lib/private/ddd-server` (the
  service runs as a systemd `DynamicUser`; `/var/lib/ddd-server` links
  there). The unit won't start without the mount and stops if it goes
  away. The database is `/var/lib/ddd-server/ddd.redb`. If the volume
  fills, writes fail: grow the volume and its filesystem, then restart
  `ddd-server.service`.
- **Config:** `/etc/ddd-server.toml`, world-readable. It may be empty;
  activation refuses to run without it. Flat keys `max_blob_size`,
  `max_blob_lifetime`, `max_ref_lifetime` and `sweep_interval` (bytes and
  seconds). The unit sets `DDD_LISTEN` and `DDD_DATA`, which beat the file.
- **Proxy:** the server listens on `127.0.0.1:3000`. Forward `/info` and
  `/ddd/v1/` (and its subpaths) verbatim from a stable HTTPS hostname,
  allowing `PUT` and `OPTIONS` and keeping the server's CORS headers. Don't
  cache `/info`. Use that HTTPS origin as the server in the Pages app.

### Activation

From a clean checkout, with `host` the SSH destination:

```sh
bundle=$(nix build .#adhoc-deploy --no-link --print-out-paths)
nix copy --to "ssh-ng://$host" "$bundle"
ssh "$host" "sudo $bundle/bin/activate"
```

Activation pins the bundle as a GC root at `/run/ddd-adhoc`, links its
unit into `/run/systemd/system` and restarts the server. It refuses if
the host already defines `ddd-server.service` (unit, mask or drop-in).
Run it again with a new bundle to redeploy. On failure, see
`journalctl -u ddd-server.service`.

### Verification

Built from the same checkout, the CLI compares the server's `/info` with
its own build:

```sh
nix shell .#ddd-client -c ddd server --share-server "$url"
```

Then try a chat from the Pages app against `$url`.

### Deactivation

```sh
ssh "$host" "sudo $bundle/bin/deactivate"
```

Deactivation stops the server and removes the runtime unit and GC root.
Reboot does the same. The config, filesystem and database survive both.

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
