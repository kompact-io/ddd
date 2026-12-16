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

Needs: a systemd host with Nix (NixOS here), on the same system as the
build machine; an SSH login there as root, or as a Nix
`trusted-users` member with `sudo`.

**1. Set up the host (once):** an HTTPS proxy to the server, e.g. in its
NixOS configuration:

```nix
services.caddy = {
  enable = true;
  virtualHosts."ddd.example.org".extraConfig = "reverse_proxy 127.0.0.1:8080";
};
```

Then create the config file. Empty means defaults, listening on
`127.0.0.1:8080`; set `listen` to use another port:

```sh
ssh "$host" sudo touch /etc/ddd-server.toml
```

**2. Deploy** (again for each new version), from a clean checkout:

```sh
bundle=$(nix build .#adhoc-deploy --no-link --print-out-paths)
nix copy --no-check-sigs --to "ssh-ng://$host" "$bundle"
ssh "$host" sudo "$bundle/bin/activate"
```

**3. Check** that the server runs this build, then try a chat from the
Pages app with `https://ddd.example.org` as its server:

```sh
nix shell .#ddd-client -c ddd server --share-server https://ddd.example.org
```

**4. Stop:**

```sh
ssh "$host" sudo "$bundle/bin/deactivate"
```

Stopping or rebooting removes the service; the config and database
(`/var/lib/ddd-server/ddd.redb`, made by systemd) stay. Logs:
`journalctl -u ddd-server`. Config keys: `listen`, `max_blob_size`,
`max_blob_lifetime`, `max_ref_lifetime`, `sweep_interval` (bytes,
seconds).

## Custom transport

A transport is an ES module that wraps the platform `fetch`: payment,
rate limiting, telemetry, auth. Settings → Transport holds its URL.
Worked example: `app/public/demoCustomTransport.js`.

**Install.** Importing the module installs it: its top-level code
wraps `globalThis.fetch`. The app imports it on save and at each
start, and reads `globalThis.fetch` per request. Two optional exports,
the only ones the app calls:

- `install()`: called after every import. A URL is imported only once
  per page, so this is how a cleared and re-saved module comes back.
  Idempotent.
- `uninstall()`: called when the URL is cleared or replaced. Restore
  the wrapped `fetch` and empty your UI. Errors are ignored. Without
  it, the module stays until the page reloads.

**Call.** Every protocol request has this profile:

```ts
type DddTransport = (
  url: string, // `${server}/ddd/v1…`
  init: {
    method: "GET" | "HEAD" | "PUT"; // only PUTs mutate
    headers: Record<string, string>;
    body?: Uint8Array; // PUT only; bytes, never a stream
    cache: "no-store";
    signal: AbortSignal; // bounds the whole logical exchange
  },
) => Promise<Response>; // exactly one final response per call
```

**Traffic.** `GET /ddd/v1/` and `GET`/`HEAD`/`PUT` on
`/ddd/v1/{b,r}/<43>`. The app retries compare-and-set conflicts, so
expect repeat PUTs.

**Rules.**

- Act only on your own scope (method, then path). Forward everything
  else untouched, with the same `init`.
- You may throw before any round: the operation ends and changes
  nothing.
- You may run several HTTP rounds, but return one final `Response`.
  The app must never see an intermediate status such as a 402.
- You may add headers. A cross-origin server must then allow them
  (CORS).

**UI.** Two hosts, each for a closed shadow root. Both live for the
app's lifetime; `uninstall()` empties them.

- `<ddd-transport>` in the masthead: status only, terse.
- `<ddd-transport-settings>` in Settings → Transport: details and
  controls.

With no host, or for a prompt mid-use (such as a payer's consent),
float your own element.

**State.** A module may keep state that outlives reloads (a channel,
a key, a counter) in the origin's site storage (`localStorage`,
IndexedDB), under names of its own; the `ddd` prefix is reserved.
All tabs share it. Whether `uninstall()` keeps or erases it is the
module's choice. Site storage is readable by any script in the
origin and stored in the clear: wrap secrets under a non-extractable
`CryptoKey` in IndexedDB to protect them at rest.

**Trust.** The module runs in the app and sees every request. Only
load a URL you trust.

Reference wrappers: the demo
[`demoCustomTransport.js`](app/public/demoCustomTransport.js) and
[subbit](https://github.com/kompact-io/subbit-xyz), a payment wrapper.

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
