// ddd-wasm from Node (`node --test`, DDD_WASM the package's directory):
// identity, shares, and chats driven with `fetch` against an in-memory
// server that keeps what it is given, and lets a test drop or alter it.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const dir = process.env.DDD_WASM;
const ddd = await import(`${dir}/ddd.js`);
ddd.initSync({ module: readFileSync(`${dir}/ddd_bg.wasm`) });
const { Chat, Identity, Invite, ReadLink, SharePublish, capsRequest, readCaps } = ddd;

const SERVER = "https://ddd.example";
const random = (n) => crypto.getRandomValues(new Uint8Array(n));
const now = () => Math.floor(Date.now() / 1000);

// The server: blobs and refs by path; no checks.
function server() {
  const store = new Map();
  const caps = new Uint8Array(24);
  const v = new DataView(caps.buffer);
  [32768n, 2592000n, 2592000n].forEach((x, i) => v.setBigUint64(8 * i, x));
  const fetch = async (url, req) => {
    const path = url.slice(SERVER.length);
    if (path === "/ddd/v1/") return new Response(caps);
    if (req.method === "PUT") {
      store.set(path, req.body);
      return new Response(null, { status: 204 });
    }
    const body = store.get(path);
    return body ? new Response(body) : new Response("absent", { status: 404 });
  };
  const blobs = () => [...store.keys()].filter((p) => p.startsWith("/ddd/v1/b/"));
  return { store, fetch, blobs };
}

const call = async (s, req, read) => {
  const r = await s.fetch(SERVER + req.path, req);
  return read(r.status, r.headers, new Uint8Array(await r.arrayBuffer()));
};
const run = async (s, op) => {
  for (let req; (req = op.request()); ) await call(s, req, (...a) => op.read(...a));
  return op;
};

// Alice starts a chat, Bob joins, Alice adds him.
function pair() {
  const [alice, bob] = [new Identity(random(32)), new Identity(random(32))];
  const a = Chat.start(alice, random(32), SERVER);
  const b = Chat.join(bob, Invite.fromBytes(a.inviteBytes(false)), SERVER);
  a.accept(b.replyBytes());
  return { alice, bob, a, b };
}

async function send(s, chat, text) {
  const caps = await call(s, capsRequest(), readCaps);
  chat.recordSent(await run(s, chat.send(caps, text, now(), random(24), random(24))));
}

async function fetch(s, chat) {
  const caps = await call(s, capsRequest(), readCaps);
  return run(s, chat.fetch(chat.members()[0].author, caps, now(), 100));
}

test("invitations, members and state bytes", () => {
  const { alice, bob, a, b } = pair();
  assert.equal(Invite.fromBytes(a.inviteBytes(true)).roster()[0].id, bob.id);
  assert.deepEqual(
    a.members().map((m) => m.id),
    [bob.id],
  );
  assert.equal(b.members()[0].id, alice.id);
  assert.equal(b.members()[0].author, a.author);
  assert.equal(b.server, SERVER);
  const again = Chat.fromBytes(alice, a.toBytes());
  assert.deepEqual(again.toBytes(), a.toBytes());
  assert.deepEqual(again.inviteBytes(true), a.inviteBytes(true));

  assert.throws(() => new ReadLink("nonsense"), /not a read share code/);
  const other = Chat.start(bob, random(32), SERVER);
  assert.throws(() => a.accept(other.replyBytes()), /certificate/);
  assert.throws(() => new Identity(random(3)), /32 bytes/);
  assert.throws(() => Chat.fromBytes(alice, random(10)), /not a chat/);
  assert.throws(() => a.fetch(alice.id, null, now(), 1));
});

test("published invite, bare cap and certificate reply", async () => {
  const s = server();
  const caps = await call(s, capsRequest(), readCaps);
  const [alice, bob] = [new Identity(random(32)), new Identity(random(32))];
  const a = Chat.start(alice, random(32), "https://chat.example");
  const publish = async (bytes, hint) => {
    const op = new SharePublish(caps, bytes, now(), random(112));
    assert.throws(() => op.code(SERVER, hint), /not published/);
    return (await run(s, op)).code(SERVER, hint);
  };
  const code = await publish(a.inviteBytes(false), "chat.invite");
  assert.match(code, /^ddd:v1:read:[A-Za-z0-9_-]{86}\?server=https%3A%2F%2Fddd.example&hint=chat.invite$/);
  const link = new ReadLink(code);
  assert.equal(link.server, SERVER);
  const bare = new ReadLink(code.split(":")[3].split("?")[0]);
  assert.equal(bare.server, undefined);
  const invite = Invite.fromBytes((await run(s, bare.fetch(caps, now()))).result());
  const b = Chat.join(bob, invite, invite.server, alice.id);
  assert.equal(b.server, "https://chat.example");
  assert.equal(a.members().length, 0);
  const reply = new ReadLink(await publish(b.replyBytes(), "chat.reply"));
  const cert = (await run(s, reply.fetch(caps, now()))).result();
  assert.equal(cert.length, 192);
  assert.equal(a.checkMember(cert).id, bob.id);
  assert.equal(a.members().length, 0);
  assert.equal(a.accept(cert), true);
  assert.equal(a.members()[0].id, bob.id);
});

test("send and fetch; record is a compare-and-set", async () => {
  const s = server();
  const { bob, a, b } = pair();
  await send(s, a, "hi");
  await send(s, a, "**there**");
  const f = await fetch(s, b);
  const got = f.result();
  assert.deepEqual(
    got.messages.map((m) => [m.n, m.text]),
    [
      [0, "hi"],
      [1, "**there**"],
    ],
  );
  assert.equal(got.author, a.author);
  assert.equal(got.held, false);
  assert.equal(got.missing, undefined);
  assert.equal(got.bad, undefined);
  // Recorded once; another tab, reloading the state after, is refused.
  assert.equal(b.record(f), true);
  assert.equal(Chat.fromBytes(bob, b.toBytes()).record(f), false);
  // Nothing new.
  const g = await fetch(s, b);
  assert.deepEqual(g.result().messages, []);
  assert.equal(g.result().held, true);
});

test("bad data loudly, missing data quietly", async () => {
  const s = server();
  const { a, b } = pair();
  await send(s, a, "one");
  // The newest message altered: bad, nothing used, nothing held.
  const [path] = s.blobs();
  const good = s.store.get(path);
  const altered = good.slice();
  altered[altered.length - 1] ^= 1;
  s.store.set(path, altered);
  let f = (await fetch(s, b)).result();
  assert.match(f.bad, /digest/);
  assert.deepEqual(f.messages, []);
  // Missing: the newest message dropped.
  s.store.delete(path);
  f = (await fetch(s, b)).result();
  assert.equal(f.missing, "newest");
  assert.equal(f.bad, undefined);
  // Back, and two more with the middle one dropped: one missed.
  s.store.set(path, good);
  await send(s, a, "two");
  await send(s, a, "three");
  s.store.delete(s.blobs()[1]);
  const op = await fetch(s, b);
  f = op.result();
  assert.deepEqual(
    f.messages.map((m) => m.text),
    ["three"],
  );
  assert.equal(f.missed, 2);
  assert.equal(b.record(op), true);
});

test("a message too large for one blob is refused", async () => {
  const s = server();
  const { a } = pair();
  const caps = await call(s, capsRequest(), readCaps);
  assert.equal(caps.maxBlobSize, 32768);
  assert.throws(() => a.send(caps, "x".repeat(40000), now(), random(24), random(24)), /too large/);
});
