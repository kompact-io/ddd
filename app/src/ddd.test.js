// The app's chats (ddd.js) against a mock server, and against a real
// ddd-server at $DDD_SERVER (skipped without it). Each client is a tab: two
// clients on one database are two tabs of one person. A test stands between
// client and server to drop or alter what the server sends.
import { describe, expect, test, vi } from "vitest";
import { createStore, get } from "idb-keyval";
import { Chat, Identity, SharePublish, capsRequest, readCaps } from "ddd-wasm";
import { client, MAX_POLL_SECONDS, NAME_LIMIT } from "./ddd.js";
import { checkServerBuild } from "./server-info.js";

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

const backends = [["a mock server", mock, "https://ddd.example", "https://share.example"]];
if (process.env.DDD_SERVER) backends.push(["ddd-server", () => fetch, process.env.DDD_SERVER, process.env.DDD_SHARE_SERVER]);

test.skipIf(!process.env.DDD_SHARE_SERVER)("read build info from both real server endpoints", async () => {
  expect(process.env.DDD_SERVER).not.toBe(process.env.DDD_SHARE_SERVER);
  const status = __DDD_BUILD__.ref === "unknown" ? "unknown" : "match";
  for (const server of [process.env.DDD_SERVER, process.env.DDD_SHARE_SERVER]) {
    expect(await checkServerBuild(server)).toEqual({ status, differences: [], revisionVerified: status === "match" });
  }
});

let dbs = 0;
const fresh = (name) => `${name}-${dbs++}-${Math.random()}`;

async function join(inviter, key, recipient, name) {
  const code = await inviter.publishCode(key);
  return recipient.acceptInvite(await recipient.previewInvite(code), name);
}

async function acceptReply(inviter, key, reply, expected) {
  const offer = await inviter.previewReply(key, reply, undefined, expected);
  return { ...offer, added: await inviter.acceptMember(key, offer, expected) };
}

test("polling defaults to five seconds and persists zero across tabs", async () => {
  const db = fresh("poll-cadence");
  const first = client({ db });
  const second = client({ db });
  expect(await first.pollCadence()).toBe(5);
  await first.setPollCadence(0);
  expect(await second.pollCadence()).toBe(0);
  for (const invalid of [-1, 0.5, "", MAX_POLL_SECONDS + 1]) {
    await expect(first.setPollCadence(invalid)).rejects.toThrow(RangeError);
  }
  expect(await second.pollCadence()).toBe(0);
  await second.setPollCadence(12);
  expect(await first.pollCadence()).toBe(12);
});

test("a transport module URL persists across tabs and accepts only http(s)", async () => {
  const db = fresh("transport");
  const first = client({ db });
  const second = client({ db });
  expect(await first.transport()).toBe("");
  const url = "https://example.org/customTransport.js";
  await first.setTransport(url);
  expect(await first.transport()).toBe(url);
  expect(await second.transport()).toBe(url);
  for (const invalid of ["not a URL", "ftp://example.org/customTransport.js", "https://user:pass@example.org/customTransport.js",
    "https://example.org/customTransport.js?v=1", "https://example.org/customTransport.js#main", "https://example.org/customTransport.js bad"]) {
    await expect(first.setTransport(invalid)).rejects.toThrow(/module URL/i);
  }
  expect(await second.transport()).toBe(url);
  await second.setTransport("");
  expect(await first.transport()).toBe("");
});

test("renaming a chat changes only its locally stored name", async () => {
  const db = fresh("rename-chat");
  const first = client({ db });
  const second = client({ db });
  await first.generateSigningKey();
  const id = await first.id();
  const key = await first.start("Before", "https://ddd.example");
  const before = await first.chat(key);
  await expect(first.renameChat(key, "  ", id)).rejects.toThrow(/chat name/);
  await expect(first.renameChat(key, "a".repeat(NAME_LIMIT + 1), id)).rejects.toThrow(/chat name/);
  expect((await second.chat(key)).name).toBe("Before");

  await first.renameChat(key, "  After  ", id);
  expect(await second.chat(key)).toEqual({ ...before, name: "After" });
});

test("a chat can switch servers without changing saved messages, members, or the default", async () => {
  const firstUrl = "https://first.example";
  const secondUrl = "https://second.example";
  const servers = new Map([[firstUrl, mock()], [secondUrl, mock()]]);
  const transport = (url, init) => servers.get(new URL(url).origin)(url, init);
  const alice = client({ db: fresh("move-alice"), fetch: transport });
  const bob = client({ db: fresh("move-bob"), fetch: transport });
  await Promise.all([alice.generateSigningKey(), bob.generateSigningKey()]);
  await alice.setServer(firstUrl);
  const ak = await alice.start("Chat", firstUrl);
  const { key: bk, reply } = await join(alice, ak, bob);
  await acceptReply(alice, ak, reply);
  await alice.send(ak, "before");
  await bob.poll(bk);
  const before = await bob.chat(bk);
  expect(before.lastUpdated).toBeTypeOf("number");

  const aliceId = await alice.id();
  await expect(alice.setChatServer(ak, "not a URL", aliceId)).rejects.toThrow(/server URL/);
  expect((await alice.chat(ak)).server).toBe(firstUrl);
  await alice.setChatServer(ak, `${secondUrl}/`, aliceId);
  expect(await alice.server()).toBe(firstUrl);
  expect((await alice.chat(ak)).server).toBe(secondUrl);
  expect((await bob.chat(bk)).server).toBe(firstUrl);

  const again = await alice.previewInvite(await bob.publishCode(bk));
  expect(again.chatServer).toBe(secondUrl);
  await alice.acceptInvite(again);
  expect((await alice.chat(ak)).server).toBe(secondUrl);

  await bob.setChatServer(bk, secondUrl, await bob.id());
  const moved = await bob.chat(bk);
  expect(moved.lastUpdated).toBeUndefined();
  const memberKeys = (chat) => chat.members.map(({ id, author }) => [id, author]);
  expect(memberKeys(moved)).toEqual(memberKeys(before));
  expect(moved.log).toEqual(before.log);
  await alice.send(ak, "after");
  expect(await bob.poll(bk)).toEqual([]);
  expect((await bob.chat(bk)).log.filter((entry) => !entry.note).map((entry) => entry.text)).toEqual(["before", "after"]);
});

describe.each(backends)("a chat on %s", (_, backend, server, shareServer = server) => {
  // Alice starts a chat, Bob accepts her invite, she accepts his reply.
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
    await Promise.all([alice.generateSigningKey(), bob.generateSigningKey()]);
    const ak = await alice.start("lunch", server);
    const { key: bk, reply } = await join(alice, ak, bob, "lunch");
    expect((await alice.chat(ak)).members).toEqual([]);
    await acceptReply(alice, ak, reply);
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

  test("archiving is local, retains history, and blocks new exchanges until restored", async () => {
    const { net, alice, bob, ak, bk, bob2 } = await pair();
    const view = ({ members, ...chat }) => ({ ...chat, members: members.map(({ id, author }) => ({ id, author })) });
    const id = await bob.id();
    await alice.send(ak, "keep this");
    await bob.poll(bk);
    const before = view(await bob.chat(bk));
    expect(before.archived).toBeUndefined();
    const requests = net.tamper = vi.fn();

    await bob.setArchived(bk, true, id);
    const reopened = bob2();
    expect((await reopened.snapshot()).chats.map(view)).toEqual([{ ...before, archived: true }]);
    expect(await reopened.poll(bk)).toEqual([]);
    await expect(reopened.send(bk, "not published")).rejects.toThrow(/restore/i);
    await expect(reopened.publishCode(bk)).rejects.toThrow(/restore/i);
    await expect(reopened.previewReply(bk, "unused")).rejects.toThrow(/restore/i);
    expect(requests).not.toHaveBeenCalled();

    await reopened.setArchived(bk, false, id);
    expect(view(await bob.chat(bk))).toEqual(before);
    expect(await bob.events()).toEqual([]);
    expect(requests).not.toHaveBeenCalled();

    await alice.send(ak, "catch up");
    await bob.poll(bk);
    expect(await texts(bob, bk)).toEqual(["keep this", "catch up"]);
    await bob.send(bk, "back");
    requests.mockClear();
    await bob.setArchived(bk, true, id);
    await reopened.remove(bk);
    expect(await bob.chats()).toEqual([]);
    await expect(bob.setArchived(bk, false, id)).rejects.toThrow(/no such chat/i);
    expect(requests).not.toHaveBeenCalled();
    await alice.poll(ak);
    expect(await texts(alice, ak)).toContain("back");
    expect((await alice.chat(ak)).archived).toBeUndefined();
  });

  test("last updated is local to the successfully refreshed chat and survives reopening", async () => {
    const { net, alice, bob, ak, bk, bob2 } = await pair();
    const otherAk = await alice.start("other", server);
    const { key: otherBk } = await join(alice, otherAk, bob);
    const updated = async (key = bk) => (await bob2().chat(key)).lastUpdated;
    const start = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(start);
    try {
      expect(await updated()).toBeUndefined();
      expect(await bob.poll(bk)).toEqual([]); // An absent ref is missing, not bad.
      expect(await updated()).toBe(start);
      expect(await updated(otherBk)).toBeUndefined();
      expect((await alice.chat(ak)).lastUpdated).toBeUndefined();

      clock.mockReturnValue(start + 1000);
      await bob.poll(otherBk);
      expect(await updated(otherBk)).toBe(start + 1000);
      expect(await updated()).toBe(start);

      clock.mockReturnValue(start + 2000);
      net.tamper = (path) => {
        if (path !== "/ddd/v1/") throw new Error("offline");
      };
      expect(await bob.poll(bk)).toMatchObject([{ error: "offline" }]);
      expect(await updated()).toBe(start);

      net.tamper = () => null;
      await alice.send(ak, "a new message");
      net.tamper = (path) => path.startsWith("/ddd/v1/b/") ? new Response("corrupted") : null;
      await bob.poll(bk);
      expect(Object.values((await bob.chat(bk)).status)[0].bad).toMatch(/digest/);
      expect(await updated()).toBe(start);

      net.tamper = () => null;
      await bob.poll(bk);
      expect(await updated()).toBe(start + 2000);
      expect(await updated(otherBk)).toBe(start + 1000);
      expect(await texts(bob, bk)).toEqual(["a new message"]);
    } finally {
      clock.mockRestore();
    }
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

  test("missing and invalid share codes and an unreachable chat server", async () => {
    const { net, alice, ak } = await pair();
    const code = await alice.publishCode(ak);
    await expect(alice.previewInvite(code)).rejects.toThrow(/your own invite/);
    await expect(alice.previewInvite("hello")).rejects.toThrow(/not a DDD code/);
    let offline = false;
    const carol = client({ db: fresh("carol"), fetch: (...args) => offline ? Promise.reject(new Error("offline")) : net.fetch(...args) });
    await carol.generateSigningKey();
    const bare = code.split(":")[3].split("?")[0];
    await expect(carol.previewInvite(bare)).rejects.toThrow(/share server/);
    net.tamper = (_, method) => method === "GET" ? new Response(null, { status: 404 }) : null;
    await expect(carol.previewInvite(bare, server)).rejects.toThrow(); // capabilities absent
    net.tamper = (path) => path.includes("/r/") ? new Response(null, { status: 404 }) : null;
    await expect(carol.previewInvite(bare, server)).resolves.toBeNull();
    net.tamper = () => null;
    const offer = await carol.previewInvite(bare, server);
    expect(await carol.chats()).toEqual([]);
    const { key: ck } = await carol.acceptInvite(offer, "lunch");
    offline = true;
    // A server that can't be reached: an error for the caller, nothing kept.
    expect(await carol.poll(ck)).toEqual([{ author: null, error: "offline" }]);
    await expect(carol.send(ck, "hi")).rejects.toThrow(/offline/);
    expect((await carol.chat(ck)).log).toEqual([]);
  });

  test("adding stays in the selected chat and can require the expected identity", async () => {
    const { net, alice, bob, ak, bk, bob2 } = await pair();
    const other = await alice.start("another chat", server);
    const bobCode = await bob.publishCode(bk, undefined, { reply: true });
    await expect(alice.previewReply(other, await bob.id())).rejects.toThrow(/not a chat certificate/);
    await expect(alice.previewReply(other, bobCode)).rejects.toThrow(/certificate/);
    expect((await alice.chat(other)).members).toEqual([]);
    expect((await alice.chats()).length).toBe(2);
    const carol = client({ db: fresh("carol"), fetch: net.fetch });
    await carol.generateSigningKey();
    const { reply: carolCode } = await join(alice, other, carol);
    await expect(alice.previewReply(other, carolCode, undefined, await bob.id())).rejects.toThrow(/identity doesn't match/);
    expect((await alice.chat(other)).members).toEqual([]);

    await expect(acceptReply(alice, ak, bobCode, await bob.id())).resolves.toMatchObject({ added: false, id: await bob.id() });
    const { reply } = await join(alice, other, bob2());
    const added = await acceptReply(alice, other, reply, await bob.id());
    expect(added).toMatchObject({ added: true, id: await bob.id() });
    expect(added.author).not.toBe((await alice.chat(ak)).members[0].author);
    await alice.name(added.id, "  Bob  ");
    expect(await alice.names()).toEqual({ [await bob.id()]: "Bob" });
    expect(await bob.names()).toEqual({});
    await alice.remove(other);
    expect(await alice.names()).toEqual({ [await bob.id()]: "Bob" });
    await alice.name(added.id, "");
    expect(await alice.names()).toEqual({});
  });

  test("invite, reply and introduction with a separate link server and an optional roster", async () => {
    const chatBackend = backend();
    const shareBackend = server === shareServer ? chatBackend : backend();
    const fetch = vi.fn((url, init) => (new URL(url).origin === server ? chatBackend : shareBackend)(url, init));
    const alice = client({ db: fresh("alice"), fetch });
    const bob = client({ db: fresh("bob"), fetch });
    const charlie = client({ db: fresh("charlie"), fetch });
    await Promise.all([alice.generateSigningKey(), bob.generateSigningKey(), charlie.generateSigningKey()]);
    const ak = await alice.start("lunch", server);
    const expectRoutes = (origin) => {
      expect(fetch.mock.calls.length).toBeGreaterThan(0);
      expect(new Set(fetch.mock.calls.map(([url]) => new URL(url).origin))).toEqual(new Set([origin]));
      fetch.mockClear();
    };
    const polled = (author) => fetch.mock.calls.some(([url, init]) => init.method === "GET" && url.endsWith(`/r/${author}`));
    const ids = async (client, key) => (await client.chat(key)).members.map(({ id }) => id);
    const invite = await alice.publishCode(ak, shareServer);
    expectRoutes(shareServer);
    const offer = await bob.previewInvite(invite);
    expect(offer).toMatchObject({ shareServer, chatServer: server });
    expect(await bob.chats()).toEqual([]);
    const { key: bk, reply } = await bob.acceptInvite(offer, "lunch");
    expectRoutes(shareServer);
    const wrongChat = await alice.start("not lunch", server);
    await expect(alice.previewReply(wrongChat, reply)).rejects.toThrow(/certificate/);
    expect(await ids(alice, wrongChat)).toEqual([]);
    const replyOffer = await alice.previewReply(ak, reply);
    expect(await ids(alice, ak)).toEqual([]);
    expectRoutes(shareServer);
    await alice.poll(ak);
    expect(polled(bk)).toBe(false);
    expect(await alice.acceptMember(ak, replyOffer)).toBe(true);

    const rosterLink = await alice.publishCode(ak, shareServer, { roster: true });
    await charlie.setServer(shareServer);
    const bare = rosterLink.split(":")[3].split("?")[0];
    const withRoster = await charlie.previewInvite(bare);
    expect(withRoster.roster.map((m) => m.id)).toEqual([await bob.id()]);
    const { key: ck } = await charlie.acceptInvite(withRoster, "lunch", []);
    expect(await ids(charlie, ck)).toEqual([await alice.id()]);
    expectRoutes(shareServer);

    await alice.introduce(ak, bk);
    await bob.send(bk, "hi from Bob");
    expectRoutes(server);
    await charlie.poll(ck);
    const intro = (await charlie.chat(ck)).log.find((e) => e.intro).intro;
    expect(intro.id).toBe(await bob.id());
    expect(await ids(charlie, ck)).toEqual([await alice.id()]);
    expect(polled(bk)).toBe(false);
    expectRoutes(server);
    expect(await charlie.acceptMember(ck, intro)).toBe(true);
    await charlie.poll(ck);
    expect(polled(bk)).toBe(true);
    expectRoutes(server);
    expect(await texts(charlie, ck)).toContain("hi from Bob");
    const withoutRoster = await charlie.previewInvite(invite);
    await charlie.acceptInvite(withoutRoster);
    expect(await ids(charlie, ck)).toEqual([await alice.id(), await bob.id()]);
  });

  test("missing and expired links are unavailable; a bad optional cert is skipped", async () => {
    const { net, alice, bob, ak, bk } = await pair();
    const charlie = client({ db: fresh("charlie"), fetch: net.fetch });
    await charlie.generateSigningKey();
    const id = new Identity(new Uint8Array(await (await alice.signingKeyFile(await alice.id())).arrayBuffer()));
    const chat = Chat.fromBytes(id, (await alice.chat(ak)).state);
    const bytes = chat.inviteBytes(true);
    // With one optional cert, its final byte is the final byte of the invite.
    bytes[bytes.length - 1] ^= 1;
    const request = async (req, read) => {
      const r = await net.fetch(server + req.path, req);
      return read(r.status, r.headers, new Uint8Array(await r.arrayBuffer()));
    };
    const share = new SharePublish(await request(capsRequest(), readCaps), bytes,
      Math.floor(Date.now() / 1000), crypto.getRandomValues(new Uint8Array(112)));
    for (let req; (req = share.request()); ) await request(req, (...a) => share.read(...a));
    const link = share.code(server, "chat.invite");
    net.tamper = (path) => path.includes("/b/") ? new Response(null, { status: 404 }) : null;
    expect(await charlie.previewInvite(link)).toBeNull();
    net.tamper = (path) => path.includes("/b/") ? new Response("altered") : null;
    await expect(charlie.previewInvite(link)).rejects.toThrow(/digest/);
    net.tamper = () => null;
    const clock = vi.spyOn(Date, "now").mockReturnValue(Date.now() + 2 * 86400 * 1000);
    try {
      expect(await charlie.previewInvite(link)).toBeNull();
    } finally {
      clock.mockRestore();
    }
    expect(await charlie.chats()).toEqual([]);
    const preview = await charlie.previewInvite(link);
    expect(preview).toMatchObject({ badRoster: 1, roster: [] });
    const { key } = await charlie.acceptInvite(preview, "lunch", [bk]);
    expect((await charlie.chat(key)).members.map((m) => m.id)).toEqual([await alice.id()]);
    const full = await charlie.previewInvite(await alice.publishCode(ak, undefined, { roster: true }));
    expect(full.roster.map((m) => m.author)).toEqual([bk]);
    await charlie.acceptInvite(full, "lunch", [bk]);
    expect((await charlie.chat(key)).members.map((m) => m.id)).toEqual([await alice.id(), await bob.id()]);
  });

  test("out-of-band invites and replies need no share server", async () => {    const fetch = vi.fn(backend());
    const alice = client({ db: fresh("alice"), fetch });
    const bob = client({ db: fresh("bob"), fetch });
    await Promise.all([alice.generateSigningKey(), bob.generateSigningKey()]);
    const ak = await alice.start("lunch", server);

    // Reading and checking an out-of-band invite makes no request, and the
    // reply share still lands on the chat server.
    fetch.mockClear();
    const offer = await bob.previewInvite(await alice.oobInvite(ak));
    expect(offer).toMatchObject({ chatServer: server, shareServer: server });
    expect(fetch).not.toHaveBeenCalled();
    await expect(alice.previewInvite(await alice.oobInvite(ak))).rejects.toThrow(/your own invite/);
    const { key: bk, reply } = await bob.acceptInvite(offer, "lunch");
    expect(new Set(fetch.mock.calls.map(([url]) => new URL(url).origin))).toEqual(new Set([server]));
    await acceptReply(alice, ak, reply);
    expect((await alice.chat(ak)).members.map((m) => m.id)).toEqual([await bob.id()]);

    // The roster option applies to the out-of-band invite too.
    const carol = client({ db: fresh("carol"), fetch });
    await carol.generateSigningKey();
    const withRoster = await carol.previewInvite(await alice.oobInvite(ak, true));
    expect(withRoster.roster.map((m) => m.id)).toEqual([await bob.id()]);
    const { key: ck } = await carol.acceptInvite(withRoster, "lunch", [bk]);
    expect((await carol.chat(ck)).members.map((m) => m.id)).toEqual([await alice.id(), await bob.id()]);

    // An out-of-band reply, as the CLI's accept-intro takes it: the cert
    // itself, checked with no request, accepted in the joiner's own chat.
    const dave = client({ db: fresh("dave"), fetch });
    await dave.generateSigningKey();
    const plain = await dave.previewInvite(await alice.oobInvite(ak));
    const { key: dk } = await dave.acceptInvite(plain, "lunch", []);
    const bobId = new Identity(new Uint8Array(await (await bob.signingKeyFile(await bob.id())).arrayBuffer()));
    const cert = Buffer.from(Chat.fromBytes(bobId, (await bob.chat(bk)).state).replyBytes()).toString("base64url");
    fetch.mockClear();
    const oobReply = await dave.previewReply(dk, cert);
    expect(oobReply.id).toBe(await bob.id());
    expect(fetch).not.toHaveBeenCalled();
    await expect(dave.acceptMember(dk, oobReply)).resolves.toBe(true);
  });

  test("the latest published invite link is kept on the chat record", async () => {
    const fetch = backend();
    const db = fresh("invite-record");
    const alice = client({ db, fetch });
    await alice.generateSigningKey();
    const ak = await alice.start("lunch", server);
    expect((await alice.chat(ak)).invite).toBeUndefined();

    // The link, its share server and the publish time survive a reload.
    const code = await alice.publishCode(ak, shareServer);
    const reloaded = await client({ db, fetch }).chat(ak);
    expect(reloaded.invite).toMatchObject({ code, server: shareServer });
    expect(reloaded.invite.at).toBeGreaterThan(Date.now() - 60_000);

    // A reply link published at join isn't kept, and the join's fresh
    // invite link replaces the one above.
    const bobDb = fresh("bob");
    const bob = client({ db: bobDb, fetch });
    await bob.generateSigningKey();
    const { key: bk } = await join(alice, ak, bob);
    expect((await client({ db: bobDb, fetch }).chat(bk)).invite).toBeUndefined();
    const after = await client({ db, fetch }).chat(ak);
    expect(after.invite).toMatchObject({ server, at: expect.any(Number) });
    expect(after.invite.code).not.toBe(code);
  });
});

test("manual contacts only change local display names, not chats or events", async () => {
  const request = vi.fn(mock());
  const db = fresh("contacts");
  const alice = client({ db, fetch: request });
  const bob = client({ db: fresh("bob"), fetch: request });
  await Promise.all([alice.generateSigningKey(), bob.generateSigningKey()]);
  const id = await bob.id();
  const chat = await alice.start("Lunch", "https://ddd.example");
  const before = await alice.chats();
  await alice.addContact(` \n${id}\t `, "  Bob  ");
  expect(await client({ db }).names()).toEqual({ [id]: "Bob" });
  expect(await alice.chats()).toEqual(before);
  expect(await alice.events()).toEqual([]);
  expect(request).not.toHaveBeenCalled();

  // A saved identity isn't membership. The chat still needs Bob's code.
  const { reply } = await join(alice, chat, bob);
  await expect(acceptReply(alice, chat, reply, id)).resolves.toMatchObject({ added: true, id });
  expect(await alice.names()).toEqual({ [id]: "Bob" });
});

test("manual contacts reject invalid text, invalid keys and one's own identity", async () => {
  const c = client({ db: fresh("contacts") });
  const other = client({ db: fresh("other") });
  await Promise.all([c.generateSigningKey(), other.generateSigningKey()]);
  const id = await other.id();
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
  const alias = id.slice(0, -1) + alphabet[alphabet.indexOf(id.at(-1)) + 1]; // stray trailing bit
  // Non-canonical curve point (y = p + 3), with canonical base64url.
  const point = Buffer.alloc(32, 255);
  point[0] = 0xf0;
  point[31] = 0x7f;
  for (const invalid of ["", id.slice(1), `${id}=`, alias, point.toString("base64url"), Buffer.alloc(32).toString("base64url")]) {
    await expect(c.addContact(invalid, "Other")).rejects.toMatchObject({ field: "identity", message: expect.stringMatching(/valid verifying identity/) });
  }
  await expect(c.addContact(await c.id(), "Me")).rejects.toThrow(/own verifying identity/);
  for (const name of [" \t ", "x".repeat(NAME_LIMIT + 1)]) {
    await expect(c.addContact(id, name)).rejects.toMatchObject({ field: "name" });
  }
  expect(await c.names()).toEqual({});
});

test("manual contact adds in two tabs cannot replace a name", async () => {
  const db = fresh("contacts");
  const tabs = [client({ db }), client({ db })];
  const other = client({ db: fresh("other") });
  await Promise.all([tabs[0].generateSigningKey(), other.generateSigningKey()]);
  const id = await other.id();
  const names = ["First", "Second"];
  const results = await Promise.allSettled(tabs.map((tab, i) => tab.addContact(id, names[i])));
  const winner = results.findIndex((r) => r.status === "fulfilled");
  expect(winner).not.toBe(-1);
  expect(results[1 - winner]).toMatchObject({
    status: "rejected",
    reason: expect.objectContaining({ field: "identity", message: expect.stringMatching(/already has a display name/) }),
  });
  expect(await tabs[0].names()).toEqual({ [id]: names[winner] });
  await tabs[1].name(id, "Edited");
  expect(await tabs[0].names()).toEqual({ [id]: "Edited" });
});

test("local diagnostics are bounded and accept only fixed event codes", async () => {
  const c = client({ db: fresh("events") });
  expect(() => c.event("ddd:v1:chat:secret")).toThrow(/Unknown event/);
  expect(() => c.event("toString")).toThrow(/Unknown event/);
  await c.event("started");
  for (let i = 0; i < 150; i++) await c.event("published");
  const events = await c.events();
  expect(events).toHaveLength(150);
  for (const e of events) expect(e).toEqual({ code: "published", time: expect.any(Number) });
  await c.clearEvents();
  expect(await c.events()).toEqual([]);
});

test("setting up an identity is explicit and generation persists one key across tabs", async () => {
  const db = fresh("identity");
  const a = client({ db });
  const b = client({ db });
  expect(await a.snapshot()).toEqual({ id: "", chats: [] });
  await expect(a.start("Lunch", "https://ddd.example")).rejects.toThrow(/signing key/);
  await expect(a.importSigningKey(new Blob([new Uint8Array(31)]))).rejects.toThrow(/32-byte/);
  expect((await get("id", createStore(db, "keyval"))) === undefined).toBe(true);
  await Promise.all([a.generateSigningKey(), b.generateSigningKey()]);
  const id = await a.id();
  expect(id).toHaveLength(43);
  expect(await b.id()).toBe(id);
  expect(await client({ db }).id()).toBe(id);
  await b.generateSigningKey();
  expect(await a.id()).toBe(id);
});

test("the exported file restores exactly the same identity without overwriting any key", async () => {
  const fetch = vi.fn();
  const a = client({ db: fresh("identity"), fetch });
  await a.generateSigningKey();
  const id = await a.id();
  const file = await a.signingKeyFile(id);
  const b = client({ db: fresh("identity"), fetch });
  expect(file.size).toBe(32);
  expect(new Identity(new Uint8Array(await file.arrayBuffer())).id).toBe(id);
  await b.importSigningKey(file);
  expect(await b.id()).toBe(id);
  const c = client({ db: fresh("identity"), fetch });
  await c.generateSigningKey();
  const original = await c.id();
  await expect(c.importSigningKey(file)).rejects.toThrow(/already saved/);
  expect(await c.id()).toBe(original);
  expect(await a.events()).toEqual([]);
  expect(await b.events()).toEqual([]);
  expect(fetch).not.toHaveBeenCalled();
});

test("deleting only the signing key gates all tabs until explicit setup", async () => {
  const db = fresh("identity");
  const server = "https://ddd.example";
  const a = client({ db, fetch: mock() });
  const tab = client({ db, fetch: vi.fn() });
  await a.generateSigningKey();
  const id = await tab.id();
  const file = await a.signingKeyFile(id);
  const k = await a.start("Lunch", server);
  await a.send(k, "keep this message");
  await a.setServer(server);
  await a.name("friend", "Friend");
  await a.event("published");
  const before = await tab.chat(k);
  const activity = await tab.events();

  await a.deleteSigningKey(id);
  expect((await get("id", createStore(db, "keyval"))) === undefined).toBe(true);
  expect(await tab.snapshot()).toEqual({ id: "", chats: [] });
  await expect(tab.start("New", server)).rejects.toThrow(/signing key/);
  await expect(tab.setArchived(k, true, id)).rejects.toThrow(/signing key/);
  await expect(tab.signingKeyFile(id)).rejects.toThrow(/signing key/);
  expect(await tab.names()).toEqual({ friend: "Friend" });
  expect(await tab.events()).toEqual(activity);
  expect(await tab.server()).toBe(server);

  await tab.generateSigningKey();
  const replacement = await a.id();
  expect(replacement).not.toBe(id);
  await expect(a.deleteSigningKey(id)).rejects.toThrow(/signing key/);
  expect(await tab.id()).toBe(replacement);
  expect(await tab.chat(k)).toEqual({ ...before, writable: false });
  await expect(tab.setArchived(k, true, id)).rejects.toThrow(/signing key/);
  await tab.setArchived(k, true, replacement);
  expect(await tab.chat(k)).toEqual({ ...before, archived: true, writable: false });
  await tab.setArchived(k, false, replacement);
  await expect(tab.send(k, "must not use either key")).rejects.toThrow(/original signing key/);

  await tab.deleteSigningKey(replacement);
  await a.importSigningKey(file);
  expect(await tab.id()).toBe(id);
  expect(await tab.chat(k)).toEqual(before);
});

test("a send in flight cannot record its response under a replacement identity", async () => {
  const db = fresh("identity");
  const net = mock();
  const pending = Promise.withResolvers();
  const resume = Promise.withResolvers();
  const a = client({ db, fetch: async (url, init) => {
    pending.resolve();
    await resume.promise;
    return net(url, init);
  } });
  const tab = client({ db });
  await a.generateSigningKey();
  const key = await a.start("Lunch", "https://ddd.example");
  const send = a.send(key, "in flight");
  await pending.promise;
  await tab.deleteSigningKey(await tab.id());
  await tab.generateSigningKey();
  resume.resolve();
  await expect(send).rejects.toThrow(/signing key/);
  expect((await tab.chat(key)).log).toEqual([]);
});

test("a transport installed on globalThis.fetch after client() carries its requests", async () => {
  const c = client({ db: fresh("late-transport") });
  await c.generateSigningKey();
  const key = await c.start("late", "https://ddd.example");
  const real = globalThis.fetch;
  const server = mock();
  const puts = [];
  globalThis.fetch = async (url, init) => {
    if (init.method === "PUT") puts.push(new URL(url).pathname);
    return server(url, init);
  };
  try {
    await c.send(key, "hello");
  } finally {
    globalThis.fetch = real;
  }
  expect(puts.length).toBeGreaterThan(0);
});
