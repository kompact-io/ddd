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

A transport is third-party code wrapping the platform `fetch` —
payment, rate limiting, telemetry, auth, anything. This section defines
the whole module interface;
`app/public/demoCustomTransport.js` is its worked example.

**Install.** A transport is an ES module, and *importing it installs
it*: the app runs `await import(url)` on save and at each app start,
and the module's top-level code wraps `globalThis.fetch`. The app
resolves `globalThis.fetch` per request, so one install carries every
request after it. A module MAY also export two lifecycle hooks, the
only exports the app ever calls. `install()`: the app calls it after
the import — the module map caches a URL, so saving a URL again
after a clear re-imports nothing and top-level code doesn't re-run,
which makes `install()` a cached module's only way back in; it must
be idempotent, and a module that self-installs at top level and
exports nothing behaves as today. `uninstall()`: the app calls it
when the knob is cleared, and before loading a different URL, so the
new module wraps a clean fetch — best effort, restoring what it
wrapped and removing its UI; a module without one keeps stacking, as
today. The app remembers only the namespace it imported through the
knob, and swallows `uninstall()` errors: clearing the field never
fails.

**The call.** Every protocol request goes through one profile:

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

**The traffic.** `GET /ddd/v1/` (capabilities) and `GET`/`HEAD`/`PUT`
on `/ddd/v1/{b,r}/<43>`. Only PUTs mutate. Expect repeat writes: the
app retries compare-and-set conflicts, so tagging or paying twice is
correct behaviour.

**Its freedom.** Throw before any round — the app surfaces the error;
the operation ends and changes nothing. Run several HTTP rounds
internally and return exactly one final `Response`: a payment dialect
collapses its 402 into the retry, and the app must never see an
intermediate status. Add its own headers — the CORS preflight that
causes is the wrapper's concern, as the demo's comments note. And be
transparent: act only on the narrowest scope — the method, then the
path form — and forward every other request untouched, the same
`init` by identity; a wrapper that rejects a request which isn't its
own breaks the app around it.

**Its UI.** Two hosts, two purposes, both by closed shadow root with
every node and style inside. Status on `<ddd-transport>`: mounted in
the masthead, between the logo and the tab nav, for the app's whole
lifetime (on small screens, at the top bar's right end, with the tab
nav on a fixed bottom bar) — display only, carrying a terse summary
of the actually relevant state; details and controls belong in the
settings host. Settings on
`<ddd-transport-settings>`: inside Settings → Transport, below the
knob; the app parks it out of view when Settings is closed, moving
the element — never re-creating it — so a module's mounted shadow
tree survives every screen switch. A module with nothing to
configure needs only the status host; `uninstall()` empties both.
No host found → float your own element; a mid-use prompt (a payer's
consent, say) may float too — Settings is not always open. ddd
renders nothing of the transport's inside either host — at most the
saved URL's host as a fallback on the status host, which the shadow
root's takeover replaces. That takeover is one-way: an attached
shadow root keeps the host's light DOM from rendering, so after an
`uninstall` empties its roots the slots are simply blank — no
fallback pill returns while a stopped module's root is attached (a
cleared URL hides it anyway).

**Its state.** All the module's own. ddd stores only the module URL
(the Settings → Transport knob) and never inspects a loaded module. A
module's secrets are its own ceremony — ddd offers no storage for
them, by design.

**Trust.** A loaded module runs in the app and sees every request —
only enter a URL you trust. Clearing the field stops future loads and
asks the loaded module to `uninstall()` if it exports one; without
one it stays until the page reloads.

Reference wrappers: the in-repo demo
[`demoCustomTransport.js`](app/public/demoCustomTransport.js) (safe to
run) and [subbit](https://github.com/kompact-io/subbit-xyz), a real
payment wrapper (`docs/design/payer-widget.md`).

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
