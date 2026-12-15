// The worked example of the README's "Custom transport" section — read
// that section for the interface; this file shows it working, and is
// not a second spec.
//
// Install it in the running app: Settings -> Transport -> Module URL ->
// http://localhost:5173/demoCustomTransport.js (with `pnpm dev`, this
// file is served at the site root). The app imports the module and
// calls install(). The wrapper is transparent: every request out of
// its scope forwards untouched, the same init by identity. Its scope
// is the narrowest form it targets — a PUT to a ddd write path,
// /ddd/v1/{b,r}/<43 base64url chars>, anchored, no query or fragment.
// Each such PUT "pays" with its own header on the wire, signed by the
// demo's own Ed25519 key (WebCrypto — no dependencies, nothing else on
// the wire, `signal` untouched):
//
//   PAY4PUT: {"cnt":N,"now":T,"sig":"<64-byte signature, hex>"}
//
// The signed bytes are the UTF-8 of JSON.stringify({cnt,now}) — the
// payload without "sig". Anyone holding the verifying key can check a
// header: import its raw 32 bytes with crypto.subtle.importKey("raw",
// bytes, {name:"Ed25519"}, true, ["verify"]), then verify over those
// bytes against the hex-decoded "sig".
//
// The demo's own key is not ddd's signing key (Settings -> Identity is
// ddd's; nothing here touches it). This key belongs to the transport
// alone, and its whole ceremony — generate, import, export, delete —
// runs in the settings host, shown there as the verifying key in hex,
// what a verifier needs. The key stays in memory only: never
// localStorage, never any store, so a reload or an uninstall loses it —
// export first to move or keep it. Export is one pasteable string: the
// private key's JWK, JSON with kty "OKP", crv "Ed25519", "x" the
// verifying half, "d" the private half (base64url inside, as JWK).
// Import parses exactly what Export produces. A PUT in its scope with
// no key throws before any round — "Generate or import the demo key
// first." — the interface's throw-before-any-round clause, and the
// payer's needs-setup pattern; everything else still passes.
//
// Why install() exists: the module map caches a URL, so saving it again
// after a clear re-imports nothing — this file's top level doesn't
// re-run. install() is the cached module's way back in, and it must be
// idempotent for the re-save case. uninstall() is the other half: the
// knob's clear calls it, so the widget leaves with its setting — all
// demo state drops, the key included (export first to keep it: memory
// only). No widget unless a module is loaded.
//
// The two mounts follow the interface's two hosts, two purposes: the
// status line on <ddd-transport> in the app's masthead — display
// only, the interface's norm: a terse summary of the actually
// relevant state, here just the PUT count (`demo · 3`) — and the key
// ceremony on <ddd-transport-settings> in the app's Settings ->
// Transport panel, both by closed shadow root with styles inside,
// both emptied at uninstall. The app parks the settings host out of
// view when Settings is closed, moving the element and never
// re-creating it, so what we mount survives every screen switch. With
// no host for a
// mount, that mount floats its own element; with no DOM at all (tests,
// workers) the demo runs headless. A shadow root can't be detached, so
// a hosted root is kept and reused across install cycles — attachShadow
// cannot run twice on the same host.
//
// The PUT counter — state, not a secret — persists in localStorage
// under "demoCustomTransport-puts" while installed (it survives reloads
// and is shared between tabs; localStorage is synchronous, so
// read-increment-write is atomic per tab; a race between tabs is
// last-write-wins, fine for a demo). With site storage unavailable it
// falls back to the install's memory. uninstall() drops it too.
//
// Note: a custom header makes a cross-origin PUT non-simple, so the
// browser sends a CORS preflight (OPTIONS) first; the ddd server must
// answer it or the PUT fails.

const KEY = "demoCustomTransport-puts";

// The demo's own key — memory only, never any store: { sign: CryptoKey,
// hex: the verifying key, 64 hex chars } or null.
let keys = null;

// Install-scoped state — all the demo has while it runs:
// { real, els, puts }.
let state = null;

// The mounts, kept for reuse: a hosted root per host tag (a shadow root
// can't be detached, and attachShadow can't run twice on one host), and
// the float elements that are ours outright — uninstall removes those
// and the next install makes fresh ones.
const roots = new Map();
let floats = [];

const subtle = globalThis.crypto.subtle;
const encoder = new TextEncoder();
const hex = (buf) => Array.from(new Uint8Array(buf), (b) => b.toString(16).padStart(2, "0")).join("");

const saved = (s) => {
  try { return Number(localStorage.getItem(KEY)) || 0; } catch { return s.puts; }
};
const nextCount = (s) => {
  try {
    const cnt = saved(s) + 1;
    localStorage.setItem(KEY, String(cnt));
    return cnt;
  } catch {
    return ++s.puts;
  }
};

const STATUS_CSS = `
  .panel { display: inline-flex; padding: .18rem .55rem; border: 1px solid var(--line);
    border-radius: var(--radius); background: var(--soft);
    font: 600 .75rem var(--mono); white-space: nowrap; }
`;

const CARD_CSS = `
  :host { display: block; }
  .keycard { display: grid; gap: .55rem; padding: .65rem .7rem; border: 1px solid var(--line);
    border-radius: var(--radius); background: var(--surface); color: var(--text);
    font: 600 .75rem var(--mono); }
  .keycard label { display: grid; gap: .25rem; }
  .keycard input { padding: .35rem .45rem; border: 1px solid var(--line); background: var(--bg);
    color: var(--text); font: inherit; }
  .keycard .row { display: flex; gap: .45rem; }
  .keycard button { cursor: pointer; padding: .35rem .6rem; border: 1px solid var(--line);
    background: var(--soft); color: var(--text); font: inherit; }
`;

// A mount for the host with `tag`: our kept root if we attached one
// before, the host's own fresh root, or — with no host — this page's
// own floating element.
function mountRoot(doc, tag, side) {
  const kept = roots.get(tag);
  if (kept) return kept;
  const host = doc.querySelector(tag);
  if (host) {
    try {
      const root = host.attachShadow({ mode: "closed" });
      roots.set(tag, root);
      return root;
    } catch { /* the host already has another portal */ }
  }
  const floating = doc.createElement("div");
  floating.className = "demo-float";
  floating.style.cssText = side === "left"
    ? "position:fixed;z-index:1;inset:auto auto .75rem .75rem;"
    : "position:fixed;z-index:1;inset:auto .75rem .75rem auto;";
  doc.body?.append(floating);
  floats.push(floating);
  return floating.attachShadow({ mode: "closed" });
}

// The status line: display only, no controls.
function buildStatus(doc, root) {
  const style = doc.createElement("style");
  style.textContent = STATUS_CSS;
  const panel = doc.createElement("div");
  panel.className = "panel";
  const status = doc.createElement("span");
  status.className = "status";
  panel.append(status);
  root.append(style, panel);
  return status;
}

// The key ceremony: the settings host's controls, in normal flow.
function buildKeyCard(doc, root) {
  const style = doc.createElement("style");
  style.textContent = CARD_CSS;
  const card = doc.createElement("div");
  card.className = "keycard";
  const shown = doc.createElement("label");
  shown.textContent = "Verifying key (hex — what a verifier needs)";
  const keyHex = doc.createElement("input");
  keyHex.className = "key-hex";
  keyHex.readOnly = true;
  keyHex.placeholder = "none yet";
  shown.append(keyHex);
  const row = doc.createElement("div");
  row.className = "row";
  const generate = doc.createElement("button");
  generate.className = "generate";
  generate.textContent = "Generate";
  const exportKey = doc.createElement("button");
  exportKey.className = "export";
  exportKey.textContent = "Export";
  const del = doc.createElement("button");
  del.className = "delete";
  del.textContent = "Delete";
  row.append(generate, exportKey, del);
  const pasteLabel = doc.createElement("label");
  pasteLabel.textContent = "Paste an exported key";
  const paste = doc.createElement("input");
  paste.className = "paste";
  paste.placeholder = "the string Export produces";
  pasteLabel.append(paste);
  const importKey = doc.createElement("button");
  importKey.className = "import";
  importKey.textContent = "Import";
  card.append(shown, row, pasteLabel, importKey);
  root.append(style, card);
  return { keyHex, paste, generate, exportKey, del, importKey };
}

const render = () => {
  const s = state;
  if (!s?.els) return;
  s.els.status.textContent = `demo · ${saved(s)}`;
  s.els.keyHex.value = keys?.hex ?? "";
};

async function generateKey() {
  const pair = await subtle.generateKey({ name: "Ed25519" }, true, ["sign", "verify"]);
  keys = { sign: pair.privateKey, hex: hex(await subtle.exportKey("raw", pair.publicKey)) };
  render();
}

async function exportOwnKey() {
  if (!keys) throw new Error("Generate or import the demo key first.");
  // One pasteable string: the private key's JWK. Import parses exactly
  // this.
  state.els.paste.value = JSON.stringify(await subtle.exportKey("jwk", keys.sign));
  state.els.paste.select?.();
}

async function importOwnKey(text) {
  const jwk = JSON.parse(text.trim());
  const sign = await subtle.importKey("jwk", jwk, { name: "Ed25519" }, true, ["sign"]);
  const verify = await subtle.importKey("jwk", { kty: jwk.kty, crv: jwk.crv, x: jwk.x }, { name: "Ed25519" }, true, ["verify"]);
  keys = { sign, hex: hex(await subtle.exportKey("raw", verify)) };
  render();
}

function deleteKey() {
  keys = null;
  render();
}

// The demo's whole scope: a PUT to a ddd write path — anchored, 43
// base64url chars, no query or fragment. Everything else — reads, the
// app's own non-protocol requests (its /info build ping, say), a PUT
// of any other form — forwards untouched, the same init by identity. A
// payment wrapper would also scope by the origin it was chosen for
// (subbit's dddWrite predicate does); noted, not implemented here.
function writePath(target) {
  try {
    const url = new URL(target instanceof Request ? target.url : `${target}`);
    return !url.search && !url.hash && /^\/ddd\/v1\/[br]\/[A-Za-z0-9_-]{43}$/.test(url.pathname);
  } catch {
    return false;
  }
}

// Only PUTs "pay"; the tag is the demo's own header on the wire, signed
// by its own key. No key: refuse before any round.
async function paid(s, send, input, init) {
  if (!keys) throw new Error("Generate or import the demo key first.");
  const cnt = nextCount(s);
  const now = Date.now();
  const unsigned = JSON.stringify({ cnt, now });
  const sig = await subtle.sign({ name: "Ed25519" }, keys.sign, encoder.encode(unsigned));
  const pay = JSON.stringify({ cnt, now, sig: hex(sig) });
  const headers = new Headers(init?.headers ?? input?.headers);
  headers.set("PAY4PUT", pay);
  console.info(`[demoCustomTransport] PUT #${cnt} pays ${pay}`);
  // ddd always calls fetch(url, init); the Request-clone path covers a
  // bare fetch(request) whose headers can't be edited in place.
  const response = await (init
    ? send(input, { ...init, headers })
    : send(new Request(input, { headers })));
  render();
  return response;
}

// Idempotent: re-saving the same URL calls this again. It never
// auto-generates a key — the settings card's Generate does that on
// demand.
export function install() {
  if (state) return;
  const doc = globalThis.document;
  let els = null;
  if (doc?.querySelector) {
    const status = buildStatus(doc, mountRoot(doc, "ddd-transport", "right"));
    const card = buildKeyCard(doc, mountRoot(doc, "ddd-transport-settings", "left"));
    els = { status, ...card };
    // Handlers are async and catch their own errors: a browser never
    // sees an unhandled rejection from a click.
    const click = (el, run) => el.addEventListener("click", async () => {
      try { await run(); } catch (e) { console.warn(`[demoCustomTransport] ${e.message}`); }
    });
    click(els.generate, generateKey);
    click(els.exportKey, exportOwnKey);
    click(els.del, deleteKey);
    click(els.importKey, () => importOwnKey(els.paste.value));
  }
  const real = globalThis.fetch;
  // Browser fetch must not be called with the demo state as its receiver.
  const send = real.bind(globalThis);
  state = { real, els, puts: 0 };
  globalThis.fetch = (...args) => {
    const [input, init] = args;
    const method = (init?.method ?? input?.method ?? "GET").toUpperCase();
    // Leave out-of-scope calls entirely to fetch: same arguments and result.
    if (method !== "PUT" || !writePath(input)) return send(...args);
    return paid(state, send, input, init);
  };
  render();
}

// The knob's clear calls this, best effort: the platform fetch goes
// back, both mounts' contents go with it, and the state drops — the
// key and the stored count included (export the key first to keep it).
// The app swallows any error; none is expected.
export function uninstall() {
  const s = state;
  state = null;
  keys = null;
  if (!s) return;
  globalThis.fetch = s.real;
  try { localStorage.removeItem(KEY); } catch { /* storage optional */ }
  for (const floating of floats) floating.remove();
  floats = [];
  // A shadow root can't be detached: emptied, and kept for reuse.
  for (const root of roots.values()) root.replaceChildren();
}
