// The app's chats (ddd.js) against a mock server, and against a real
// ddd-server at $DDD_SERVER (skipped without it). Each client is a tab: two
// clients on one database are two tabs of one person. A test stands between
// client and server to drop or alter what the server sends.
import { describe, expect, test } from "vitest";
import { client } from "./ddd.js";

// A server keeping what it is given, by path, without checks.
function mock() {
  const store = new Map();
  const caps = new Uint8Array(24);
  const v = new DataView(caps.buffer);
  [32768n, 2592000n, 2592000n].forEach((x, i) => v.setBigUint64(8 * i, x));
  return async (url, init) => {
    const path = new URL(url).pathname;
    if (path === "/ddd/v1/") return new Response(caps);
    if (init.method === "PUT") {
      store.set(path, init.body);
      return new Response(null, { status: 204 });
    }
    const body = store.get(path);
    return body ? new Response(body) : new Response("absent", { status: 404 });
  };
}

const backends = [["a mock server", mock, "https://ddd.example"]];
if (process.env.DDD_SERVER) backends.push(["ddd-server", () => fetch, process.env.DDD_SERVER]);

let dbs = 0;
const fresh = (name) => `${name}-${dbs++}-${Math.random()}`;

describe.each(backends)("a chat on %s", (_, backend, server) => {
  // Alice starts a chat, Bob joins with her setup, she adds him with his.
  // `net.tamper(path, method, response)` may replace a response.
  async function pair() {
    const base = backend();
    const net = { tamper: () => null };
    net.fetch = async (url, init) => {
      const r = await base(url, init);
      return (await net.tamper(new URL(url).pathname, init.method, r)) ?? r;
    };
    const bobDb = fresh("bob");
    const alice = client({ db: fresh("alice"), fetch: net.fetch });
    const bob = client({ db: bobDb, fetch: net.fetch });
    const ak = await alice.start("lunch", server);
    const bk = await bob.scan((await alice.chat(ak)).setup, "lunch");
    expect(await alice.scan((await bob.chat(bk)).setup)).toBe(ak);
    const bob2 = () => client({ db: bobDb, fetch: net.fetch });
    return { net, alice, bob, ak, bk, bob2 };
  }

  const texts = async (c, key) => (await c.chat(key)).log.filter((e) => !e.note).map((e) => e.text);
  const notes = async (c, key) => (await c.chat(key)).log.filter((e) => e.note).map((e) => e.text);

  test("members chat; two tabs keep each message once", async () => {
    const { alice, bob, ak, bk, bob2 } = await pair();
    const a = await alice.chat(ak);
    const b = await bob.chat(bk);
    expect(b.members.map((m) => m.id)).toEqual([await alice.id()]);
    expect(a.members.map((m) => m.id)).toEqual([await bob.id()]);
    expect(b.server).toBe(server);

    await alice.send(ak, "hi **bob**");
    await bob.send(bk, "hi alice");
    // Bob's two tabs poll at once: only one records Alice's message.
    const tab2 = bob2();
    expect(await Promise.all([bob.poll(bk), tab2.poll(bk)])).toEqual([[], []]);
    expect(await alice.poll(ak)).toEqual([]);
    expect((await texts(bob, bk)).sort()).toEqual(["hi **bob**", "hi alice"]);
    expect((await texts(alice, ak)).sort()).toEqual(["hi **bob**", "hi alice"]);
    // The other tab sees the same, and nothing new comes after.
    await tab2.poll(bk);
    expect((await tab2.chat(bk)).log).toEqual((await bob.chat(bk)).log);
    expect((await bob.chat(bk)).log.find((e) => e.text === "hi alice").from).toBe(null);
  });

  test("bad data loudly, missing data quietly", async () => {
    const { net, alice, bob, ak, bk } = await pair();
    const author = (await bob.chat(bk)).members[0].author;
    const status = async () => (await bob.chat(bk)).status[author];
    const blob = (path, method) => method === "GET" && path.startsWith("/ddd/v1/b/");
    await alice.send(ak, "one");

    // Altered: bad, nothing used.
    net.tamper = async (path, method, r) => {
      if (!blob(path, method)) return null;
      const body = new Uint8Array(await r.arrayBuffer());
      body[body.length - 1] ^= 1;
      return new Response(body);
    };
    await bob.poll(bk);
    expect((await status()).bad).toMatch(/digest/);
    expect(await texts(bob, bk)).toEqual([]);

    // Dropped: the newest is missing; no longer bad.
    net.tamper = (path, method) => (blob(path, method) ? new Response("", { status: 404 }) : null);
    await bob.poll(bk);
    expect(await status()).toEqual({ note: "newest message missing" });

    // Back.
    net.tamper = () => null;
    await bob.poll(bk);
    expect(await texts(bob, bk)).toEqual(["one"]);
    expect((await status()).note).toBe(undefined);

    // Two more, the earlier dropped: one missed.
    await alice.send(ak, "two");
    await alice.send(ak, "three");
    let served = 0;
    net.tamper = (path, method) => (blob(path, method) && served++ ? new Response("", { status: 404 }) : null);
    await bob.poll(bk);
    expect(await texts(bob, bk)).toEqual(["one", "three"]);
    expect(await notes(bob, bk)).toEqual(["missed 1 message"]);
  });

  test("setups that can't be used", async () => {
    const { alice, ak } = await pair();
    const setup = (await alice.chat(ak)).setup;
    await expect(alice.scan(setup)).rejects.toThrow(/your own setup/);
    await expect(alice.scan("hello")).rejects.toThrow(/not a chat setup/);
    const carol = client({ db: fresh("carol"), fetch: () => Promise.reject(new Error("offline")) });
    const ck = await carol.scan(setup, "lunch");
    const elsewhere = (await carol.chat(ck)).setup.replace(/:[^:]*:\/\/.*$/, ":https://elsewhere.example");
    await expect(alice.scan(elsewhere)).rejects.toThrow(/another server/);
    // A server that can't be reached: an error for the caller, nothing kept.
    expect(await carol.poll(ck)).toEqual([{ author: null, error: "offline" }]);
    await expect(carol.send(ck, "hi")).rejects.toThrow(/offline/);
    expect((await carol.chat(ck)).log).toEqual([]);
  });
});
