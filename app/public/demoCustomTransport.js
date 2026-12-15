// A custom transport demo: every PUT "pays".
//
// Install it in the running app: Settings -> Transport -> Module URL ->
// http://localhost:5173/demoCustomTransport.js (with `pnpm dev`, this file is
// served at the site root). It then carries every ddd request, and each
// PUT gains a header:
//
//   PAY4PUT: {"cnt":<this PUT's number>,"now":<Date.now() at send time>}
//
// The counter is state that persists: it lives in localStorage under
// "demoCustomTransport-puts", so it survives reloads and is shared between tabs
// (localStorage is synchronous, so read-increment-write is atomic per tab;
// a race between tabs is last-write-wins, which is fine for a demo). If
// site storage is unavailable, the count falls back to this page's memory
// and simply restarts at the next load.
//
// Note: a custom header makes a cross-origin PUT non-simple, so the
// browser sends a CORS preflight (OPTIONS) first; the ddd server must
// answer it or the PUT fails.

const KEY = "demoCustomTransport-puts";
const real = globalThis.fetch;
let inMemory = 0;

const nextCount = () => {
  try {
    const cnt = (Number(localStorage.getItem(KEY)) || 0) + 1;
    localStorage.setItem(KEY, String(cnt));
    return cnt;
  } catch {
    return ++inMemory;
  }
};

globalThis.fetch = (input, init) => {
  const method = (init?.method ?? input?.method ?? "GET").toUpperCase();
  if (method !== "PUT") return real(input, init);
  const cnt = nextCount();
  const pay = JSON.stringify({ cnt, now: Date.now() });
  const headers = new Headers(init?.headers ?? input?.headers);
  headers.set("PAY4PUT", pay);
  console.info(`[demoCustomTransport] PUT #${cnt} pays ${pay}`);
  // ddd always calls fetch(url, init); the Request-clone path covers a
  // bare fetch(request) whose headers can't be edited in place.
  return init
    ? real(input, { ...init, headers })
    : real(new Request(input, { headers }));
};
