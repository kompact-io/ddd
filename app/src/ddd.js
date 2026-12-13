// The app's chats, without the UI. ddd-wasm builds each request and reads
// its response (sans-IO); this file sends them with `fetch`, and keeps state
// in IndexedDB (idb-keyval): the identity's signing key, and per chat its
// state as the library's bytes (Chat.toBytes) plus what was shown.
//
// Several tabs may run at once. Every change is one IndexedDB transaction
// that reloads the stored chat, changes it and saves it (idb-keyval's
// `update`, whose updater is synchronous); a fetch's messages are kept only
// if `Chat.record` (a compare-and-set on what's held) accepts them, so a
// message is never shown twice, nor a change lost.
import { createStore, del, entries, get, set, update } from "idb-keyval";
import { Chat, Identity, capsRequest, readCaps } from "ddd-wasm";

const KEEP = 1000; // log entries kept per chat
const LIMIT = 100; // messages fetched per member and poll

const random = (n) => crypto.getRandomValues(new Uint8Array(n));
const now = () => Math.floor(Date.now() / 1000);

/**
 * A chat as stored, under your author in it:
 * { name, state: Uint8Array, log: [entry], status: { [author]: { bad, note } } }
 * where an entry is { from (an author, or null: you), text, time, rx } for a
 * message, or with `note: true` for a note; `rx` orders entries received
 * at the same `time`. `status` holds a member's bad data (until they are
 * read cleanly) and what is missing of theirs now.
 */
const blank = (name, chat) => ({ name, state: chat.toBytes(), log: [], status: {} });

/**
 * A client on the IndexedDB databases named `db` and `db-chats`, sending
 * with `fetch`. Each tab has its own; tabs share the databases.
 */
export function client({ db = "ddd", fetch = globalThis.fetch } = {}) {
  const store = createStore(db, "keyval");
  const chatsDb = createStore(`${db}-chats`, "chats");

  let me;
  // Your identity: made once, from 32 random bytes.
  async function identity() {
    if (!me) {
      await update("id", (k) => k ?? random(32), store);
      me = new Identity(await get("id", store));
    }
    return me;
  }

  const view = (id, key, rec) => {
    const c = Chat.fromBytes(id, rec.state);
    return { ...rec, key, server: c.server, setup: c.setup(), members: c.members() };
  };
  const load = async (key) => Chat.fromBytes(await identity(), (await get(key, chatsDb)).state);

  // Send a ddd-wasm request to `server`; read the response with `read`.
  async function call(server, req, read) {
    const init = { method: req.method, headers: req.headers, body: req.body, cache: "no-store" };
    const r = await fetch(server.replace(/\/+$/, "") + req.path, init);
    return read(r.status, r.headers, new Uint8Array(await r.arrayBuffer()));
  }

  // Run an operation (Sending, Fetch) to its end.
  async function run(server, op) {
    for (let req; (req = op.request()); ) await call(server, req, (...a) => op.read(...a));
    return op;
  }

  const caps = (server) => call(server, capsRequest(), readCaps);

  // Change a stored chat in one transaction: `f(rec, chat)` changes `rec`
  // and the Chat of its state, which is saved after.
  async function change(key, f) {
    const id = await identity();
    await update(
      key,
      (rec) => {
        if (!rec) throw new Error("No such chat here.");
        const c = Chat.fromBytes(id, rec.state);
        f(rec, c);
        rec.log.sort((x, y) => x.time - y.time || x.rx - y.rx);
        rec.log.splice(0, rec.log.length - KEEP);
        return { ...rec, state: c.toBytes() };
      },
      chatsDb,
    );
  }

  return {
    /** Your identity's verifying key, base64url. */
    id: async () => (await identity()).id,

    /** The server for new chats (a chat keeps its own). */
    server: async () => (await get("server", store)) ?? "http://127.0.0.1:8080",
    setServer: (s) => set("server", s.trim(), store),

    /** Every chat: { key, name, server, setup, members: [{ id, author }], log, status }. */
    async chats() {
      const id = await identity();
      return (await entries(chatsDb)).map(([key, rec]) => view(id, key, rec));
    },

    /** One chat, as `chats` gives it, or undefined. */
    async chat(key) {
      const rec = await get(key, chatsDb);
      return rec && view(await identity(), key, rec);
    },

    /** Start a chat on `server`: its key. */
    async start(name, server) {
      const c = Chat.start(await identity(), random(32), server);
      await set(c.author, blank(name, c), chatsDb);
      return c.author;
    },

    /**
     * A setup's text, scanned or pasted: add its giver to the chat it is
     * for, or join that chat as `name`. Its key; throws if the setup can't
     * be used.
     */
    async scan(text, name) {
      const id = await identity();
      const joined = Chat.join(id, text);
      if (!joined.members().length) throw new Error("That is your own setup.");
      await update(
        joined.author,
        (rec) => {
          if (!rec) return blank(name || "chat", joined);
          const c = Chat.fromBytes(id, rec.state);
          c.add(text);
          return { ...rec, state: c.toBytes() };
        },
        chatsDb,
      );
      return joined.author;
    },

    remove: (key) => del(key, chatsDb),

    /** Send `text` (Markdown) to a chat. Throws if it wasn't sent. */
    async send(key, text) {
      const c = await load(key);
      const time = now();
      const op = await run(c.server, c.send(await caps(c.server), text, time, random(24), random(24)));
      await change(key, (rec, c) => {
        c.recordSent(op);
        rec.log.push({ from: null, text, time, rx: Date.now() });
      });
    },

    /**
     * Read every member of a chat and keep what is new. Bad and missing
     * data are kept in the chat (status, notes). Members who couldn't be
     * read (a request failed) are returned as [{ author, error }] (author
     * null: the server).
     */
    async poll(key) {
      const c = await load(key);
      if (!c.members().length) return [];
      const [ops, errors] = [[], []];
      try {
        const cs = await caps(c.server);
        for (const m of c.members()) {
          try {
            ops.push(await run(c.server, c.fetch(m.author, cs, now(), LIMIT)));
          } catch (e) {
            errors.push({ author: m.author, error: e.message });
          }
        }
      } catch (e) {
        return [{ author: null, error: e.message }];
      }
      await change(key, (rec, c) => {
        for (const op of ops) if (c.record(op)) keep(rec, op.result());
      });
      return errors;
    },
  };
}

// Keep what a recorded fetch found: bad data loudly (status), missing data
// quietly (a status note, or a note in the log), and the messages.
function keep(rec, f) {
  const from = f.author;
  const s = (rec.status[from] ??= {});
  if (f.bad) s.bad = f.bad;
  else delete s.bad;
  s.note = {
    ref: f.held ? "no ref: expired or dropped" : undefined,
    newest: "newest message missing",
    stale: "stale ref: old or replayed",
  }[f.missing];
  const rx = Date.now();
  const time = f.messages[0]?.time ?? now();
  const note = (text) => rec.log.push({ from, text, time, rx, note: true });
  if (f.restarted) note("restarted: they lost their state or began again");
  if (f.missed) note(`missed ${f.missed} message${f.missed > 1 ? "s" : ""}`);
  f.messages.forEach((m, i) => rec.log.push({ from, text: m.text, time: m.time, rx: rx + (i + 1) / 1e3 }));
}
