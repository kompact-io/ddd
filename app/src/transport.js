// A custom transport is a module that wraps the platform fetch — payment,
// rate limiting, telemetry, auth, anything. Loading it is all this app
// does: the module installs itself by replacing `globalThis.fetch`, the
// documented seam (client.call re-reads it per request, so a transport
// installed at any moment carries every request after it), and
// `<ddd-transport>` — the empty element Settings always renders — is the
// optional host its UI may mount into. The app never inspects what a
// loaded module did; failures belong to the caller.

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

// The importer is injectable so tests load without real modules; the
// default is the platform dynamic import, left to the browser.
export async function loadTransport(url, importer = (target) => import(/* @vite-ignore */ target)) {
  const target = transportUrl(url);
  if (!target) throw new Error("Enter a module URL.");
  await importer(target);
}
