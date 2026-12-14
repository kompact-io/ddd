// A static HTTPS app needs its own DDD endpoint. Allow HTTP for local
// development (including loopback on HTTPS), not mixed-content remotes.
export function serverUrl(value, pageProtocol = globalThis.location?.protocol) {
  const text = value.trim();
  const authority = /^https?:\/\/([^/]+)/i.exec(text)?.[1];
  if (!authority || /[?#\\\s]/.test(text) || authority.includes("@")) {
    throw new Error("Use an HTTP or HTTPS server URL without credentials, a query or a fragment.");
  }
  let url;
  try {
    url = new URL(text);
  } catch {
    throw new Error("Enter a full server URL, such as https://ddd.example.");
  }
  if (!["http:", "https:"].includes(url.protocol) || url.username || url.password || url.search || url.hash) {
    throw new Error("Use an HTTP or HTTPS server URL without credentials, a query or a fragment.");
  }
  const loopback = ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  if (pageProtocol === "https:" && url.protocol === "http:" && !loopback) {
    throw new Error("This page needs an HTTPS server URL (except for a local loopback server).");
  }
  return url.href.replace(/\/+$/, "");
}
