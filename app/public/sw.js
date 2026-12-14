// Offline support. Hashed build assets (assets/, the JS and the .wasm) never
// change, so they are served cache-first; the rest of the app network-first,
// falling back to the cache. Protocol requests (/ddd/v1/) are never cached.
const CACHE = "ddd-app";
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin || url.pathname.includes("/ddd/v1/")) return;
  e.respondWith(
    caches.open(CACHE).then(async (cache) => {
      const hit = url.pathname.includes("/assets/") && (await cache.match(e.request));
      if (hit) return hit;
      try {
        const r = await fetch(e.request);
        if (r.ok) cache.put(e.request, r.clone());
        return r;
      } catch {
        return (await cache.match(e.request)) ?? Response.error();
      }
    }),
  );
});
