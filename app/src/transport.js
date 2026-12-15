// A custom transport is a module that wraps the platform fetch — payment,
// rate limiting, telemetry, auth, anything. Loading it is all this app
// does: the module installs itself by replacing `globalThis.fetch`, the
// documented seam (client.call re-reads it per request, so a transport
// installed at any moment carries every request after it), and the
// hosts the app mounts once, for its whole lifetime —
// `<ddd-transport>` for status in the masthead, and
// `<ddd-transport-settings>` for settings inside Settings → Transport —
// are where its UI may attach shadow roots. The app never inspects
// what a loaded module did; failures belong to the caller. The README's
// "Custom transport" section defines the module interface, including
// the install()/uninstall() lifecycle driven here.

// The same checks as a server URL (server.js), but a module URL has a
// path, and "" means no transport at all.
export function transportUrl(value, pageProtocol = globalThis.location?.protocol) {
  const text = value.trim();
  if (!text) return "";
  const authority = /^https?:\/\/([^/]+)/i.exec(text)?.[1];
  if (!authority || /[?#\\\s]/.test(text) || authority.includes("@")) {
    throw new Error("Use an HTTP or HTTPS module URL without credentials, a query or a fragment.");
  }
  let url;
  try {
    url = new URL(text);
  } catch {
    throw new Error("Enter a full module URL, such as https://example.org/customTransport.js.");
  }
  if (!["http:", "https:"].includes(url.protocol) || url.username || url.password || url.search || url.hash) {
    throw new Error("Use an HTTP or HTTPS module URL without credentials, a query or a fragment.");
  }
  const loopback = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  if (pageProtocol === "https:" && url.protocol === "http:" && !loopback) {
    throw new Error("This page needs an HTTPS module URL (except for a local loopback module).");
  }
  return url.href;
}

// The masthead fallback: the saved module URL's host is all the app can
// show of a transport — never a claim that the module loaded or works,
// because the app never inspects a loaded module. A portal's shadow root
// replaces it once it mounts.
export function transportHost(url) {
  if (!url) return "";
  try {
    return new URL(url).hostname || url;
  } catch {
    return url;
  }
}

// The pinned call profile an installed transport is written against; the
// README's "Custom transport" section is the interface's one definition.
/**
 * @typedef {(
 *   url: string, // `${server}/ddd/v1…`
 *   init: {
 *     method: "GET" | "HEAD" | "PUT", // only PUTs mutate
 *     headers: Record<string, string>,
 *     body?: Uint8Array, // PUT only; bytes, never a stream
 *     cache: "no-store",
 *     signal: AbortSignal, // bounds the whole logical exchange
 *   },
 * ) => Promise<Response>} DddTransport // exactly one final response per call
 */

// The module imported through the knob, remembered only so the knob's
// clear can ask it to leave: { url, mod } or null. The app calls only
// the module's two documented lifecycle exports.
let loaded = null;

// The importer is injectable so tests load without real modules; the
// default is the platform dynamic import, left to the browser.
export async function loadTransport(url, importer = (target) => import(/* @vite-ignore */ target)) {
  const target = transportUrl(url);
  if (!target) throw new Error("Enter a module URL.");
  // A different module takes over from a clean fetch: unload the old
  // one before importing the new one.
  if (loaded && loaded.url !== target) await unloadTransport();
  const mod = await importer(target);
  loaded = { url: target, mod };
  // The module map caches a URL, so a re-save after a clear re-imports
  // nothing: install() is a cached module's way back in. A module
  // without one installed itself, as before.
  await mod.install?.();
}

// The knob's clear: best effort, never a failure. A module without an
// uninstall stays installed, as before.
export async function unloadTransport() {
  const mod = loaded?.mod;
  loaded = null;
  try {
    await mod?.uninstall?.();
  } catch {
    // Swallowed by design: the knob is cleared either way.
  }
}
