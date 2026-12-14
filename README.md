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

Use a systemd-based **NixOS** host, with the same Linux system as the build
(`x86_64-linux` or `aarch64-linux`). Enable Nix commands and flakes on the
build machine and host. The SSH account must be able to import the build's
closure into the host Nix store (`ssh-ng`, with appropriate Nix trust or
signatures) and run the bundle commands as root. No DDD secrets are needed.

### Host setup

- Provision a **dedicated ext4 filesystem on a finite volume** and mount it at
  `/var/lib/ddd-server`. Choose the volume size for this host's storage
  budget, independently of the DDD object limits. Configure the mount in the
  host's NixOS configuration (or mount it before each activation). Do not
  use a directory on the root filesystem. The unit refuses to start without
  the mount and stops when it goes away.
- Keep the filesystem root owned by root with mode `0755`. Activation
  creates the system user/group `ddd-server` if needed;
  use mutable users (the NixOS default) or declare that same system
  user/group on the host without enabling the managed service. The unit
  prepares a mode-`0700` `db/` directory owned by that account.
  The database is `/var/lib/ddd-server/db/ddd.redb`. Monitor free space on
  the volume; if it fills, writes can fail. Grow the volume **and** its
  filesystem to restore headroom without deleting live data, then restart
  `ddd-server.service`. Confirm recovery with a new valid DDD write and
  read it back; `/info` can remain healthy while writes fail.
- Reserve loopback port 3000, and provision a stable DNS hostname and a
  trusted HTTPS certificate. Configure
  the host's reverse proxy to forward `/info` and `/ddd/v1/` (including its
  subpaths) verbatim to `http://127.0.0.1:3000`, with `PUT` and `OPTIONS`
  allowed and the server's CORS headers preserved. Do not cache `/info`.
  Use the public HTTPS origin, not the loopback URL, as the server URL in
  the web app on GitHub Pages.

### Activation

Build from a clean, committed checkout so the bundle identifies an exact
version and full Git revision. Set `host` to the SSH destination and run
from the repository root:

```sh
bundle=$(nix build .#adhoc-deploy --no-link --print-out-paths)
nix copy --to "ssh-ng://$host" "$bundle"
ssh "$host" "sudo $bundle/bin/activate"
```

Activation links the generated service into `/run/systemd/system`, pins the
bundle as a Nix GC root, and restarts the server. It refuses to replace a
host-managed unit. Repeat the same steps with a new bundle to redeploy.
If startup fails, inspect `journalctl -u ddd-server.service` on the host,
then retry activation or deactivate.

The default bundle does not use a config file. To opt into TOML tuning,
install a file such as `/etc/ddd-server.toml` on the host, readable by
`ddd-server` (e.g. root-owned mode `0644` for this non-secret config). Build
that variant instead, then copy and activate as above:

```sh
bundle=$(nix build --impure --no-link --print-out-paths --expr '
  (builtins.getFlake ("git+file://" + toString ./.)).packages.${builtins.currentSystem}.adhoc-deploy.override {
    configFile = "/etc/ddd-server.toml";
  }
')
```

The file uses flat keys `max_blob_size`, `max_blob_lifetime`,
`max_ref_lifetime` and `sweep_interval` for tuning (bytes and seconds).
Precedence is flags, then `DDD_*` environment, then TOML, then defaults.
The unit always supplies `--listen` and `--data`; do not use `listen` or
`data` in the TOML to try to override the deployment wiring.

### Verification

Check the public origin after each rollout. This compares the CBOR `/info`
response with the exact bundle manifest and smoke-tests capabilities and
CORS through the proxy. Set `url` to the public HTTPS origin without a
trailing slash, and `pages_origin` to the origin hosting the Pages app.

```sh
nix shell --impure --expr '
  let pkgs = (builtins.getFlake ("git+file://" + toString ./.)).inputs.nixpkgs.legacyPackages.${builtins.currentSystem};
  in pkgs.python3.withPackages (p: [ p.cbor2 ])
' --command python - "$url" "$pages_origin" "$bundle/manifest.cbor" <<'PY'
import re, struct, sys
from urllib.request import Request, urlopen
import cbor2

url, origin, manifest = sys.argv[1:]
with open(manifest, "rb") as f:
    expected_version, expected_revision = cbor2.load(f)
if not re.fullmatch(r"[0-9a-f]{40}", expected_revision):
    raise SystemExit("Rebuild the bundle from a clean Git checkout")
with urlopen(Request(url + "/info", headers={"Origin": origin}), timeout=15) as r:
    assert r.status == 200 and r.headers.get_content_type() == "application/cbor"
    assert "no-store" in r.headers.get("Cache-Control", "")
    assert r.headers.get("Access-Control-Allow-Origin") == "*"
    version, revision = cbor2.load(r)
    assert (version, revision) == (expected_version, expected_revision)
    print(f"ddd-server {version} ({revision})")
with urlopen(Request(url + "/ddd/v1/", headers={"Origin": origin}), timeout=15) as r:
    assert r.status == 200 and r.headers.get("Access-Control-Allow-Origin") == "*"
    print("Capabilities (bytes, seconds, seconds):", struct.unpack(">QQQ", r.read()))
PY
```

### Deactivation

```sh
ssh "$host" "sudo $bundle/bin/deactivate"
```

Deactivation stops the ad-hoc service and removes its runtime link and GC
root. Reboot also clears the runtime deployment; reactivate explicitly to
serve again. The account, TOML, filesystem and DB survive either operation.
Use the current bundle to deactivate; an old bundle may already have been
garbage-collected.

To exercise the deployment lifecycle and storage exhaustion in an isolated
NixOS VM on Linux, run `nix build .#adhoc-deploy-test -L`. To also test
TOML tuning, override the test package's `configuredServer` with a
`ddd-server` package that supports `--config`.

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
