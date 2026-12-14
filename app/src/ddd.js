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
import { eventRecords, EVENT_LIMIT, isEventCode } from "./events.js";
import { serverUrl } from "./server.js";

const KEEP = 1000; // log entries kept per chat
const LIMIT = 100; // messages fetched per member and poll
export const SIGNING_KEY_LENGTH = 32;
export const NAME_LIMIT = 80;
export const DEFAULT_POLL_SECONDS = 5;
export const MAX_POLL_SECONDS = Math.floor(0x7fffffff / 1000); // Browser timer limit.
export class ContactInputError extends Error {
  constructor(field, message) {
    super(message);
    this.field = field;
  }
}

const random = (n) => crypto.getRandomValues(new Uint8Array(n));
const now = () => Math.floor(Date.now() / 1000);
// The wasm interface currently exposes display strings, not error variants.
export function badResponse(error) {
  const message = error?.message ?? String(error);
  return message.startsWith("response: ") || message === "doesn't open under this cap";
}

const pollError = (author, e) => ({
  author,
  error: e.message,
  ...(badResponse(e) ? { bad: true } : {}),
});

/**
 * A chat as stored, under your author in it:
 * { name, createdAt, lastUpdated?, archived?, state: Uint8Array, log: [entry], status: { [author]: { bad, note } } }
 * `archived` is local metadata; a missing flag means the chat is active.
 * `lastUpdated` is the local time (Unix milliseconds) of a successful poll.
 * where an entry is { from (an author, or null: you), text, time, rx } for a
 * message, or with `note: true` for a note; `rx` orders entries received
 * at the same `time`. `status` holds a member's bad data (until they are
 * read cleanly) and what is missing of theirs now.
 */
const blank = (name, chat) => ({ name, createdAt: Date.now(), state: chat.toBytes(), log: [], status: {} });

/**
 * A client on the IndexedDB databases named `db` and `db-chats`, sending
 * with `fetch`. Each tab has its own; tabs share the databases.
 */
export function client({ db = "ddd", fetch = globalThis.fetch } = {}) {
  const store = createStore(db, "keyval");
  const chatsDb = createStore(`${db}-chats`, "chats");

  // Never keep a signer between operations: another tab may delete it.
  async function identity(expected) {
    const bytes = await get("id", store);
    const id = bytes && new Identity(bytes);
    if (!id || (expected && id.id !== expected)) throw new Error("The signing key changed on this device.");
    return id;
  }

  const view = (id, key, rec) => {
    const c = Chat.fromBytes(id, rec.state);
    return { ...rec, key, server: c.server, setup: c.author === key ? c.setup() : null, members: c.members() };
  };
  async function load(key) {
    const rec = await get(key, chatsDb);
    if (!rec) throw new Error("No such chat here.");
    return rec;
  }
  function requireActive(rec) {
    // Another tab may have archived the chat since this tab last rendered it.
    if (rec.archived) throw new Error("Restore this chat first.");
  }
  function requireAuthor(chat, key) {
    // `sent` in the stored chat is for this author, not a replacement identity.
    if (chat.author !== key) throw new Error("This chat needs its original signing key.");
  }

  async function snapshot() {
    const bytes = await get("id", store);
    if (!bytes) return { id: "", chats: [] };
    const id = new Identity(bytes);
    return { id: id.id, chats: (await entries(chatsDb)).map(([key, rec]) => view(id, key, rec)) };
  }

  // Send a ddd-wasm request to `server`; read the response with `read`.
  async function call(server, req, read) {
    const init = { method: req.method, headers: req.headers, body: req.body, cache: "no-store", signal: AbortSignal.timeout(10000) };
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
  async function change(key, expected, f) {
    const id = await identity(expected);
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
    id: async () => {
      const bytes = await get("id", store);
      return bytes ? new Identity(bytes).id : "";
    },
    snapshot,

    /** Create an identity only on request. Concurrent tabs keep the first key. */
    generateSigningKey: () => update("id", (key) => key ?? random(SIGNING_KEY_LENGTH), store),
    async importSigningKey(file) {
      if (file.size !== SIGNING_KEY_LENGTH) throw new Error("Choose a raw 32-byte signing key file.");
      const bytes = new Uint8Array(await file.arrayBuffer());
      if (bytes.byteLength !== SIGNING_KEY_LENGTH) throw new Error("Choose a raw 32-byte signing key file.");
      await update("id", (key) => {
        if (key) throw new Error("A signing key is already saved on this device.");
        return bytes;
      }, store);
    },
    /** The file is exactly the Ed25519 signing key bytes, with no header or encoding. */
    async signingKeyFile(expected) {
      const bytes = await get("id", store);
      if (!bytes || new Identity(bytes).id !== expected) throw new Error("The signing key changed on this device.");
      return new Blob([bytes], { type: "application/octet-stream" });
    },
    deleteSigningKey: (expected) => store("readwrite", (records) => {
      // Check and delete in one transaction so stale confirmations can't delete a new key.
      const read = records.get("id");
      read.onsuccess = () => {
        if (!read.result || new Identity(read.result).id !== expected) records.transaction.abort();
        else records.delete("id");
      };
      return new Promise((resolve, reject) => {
        records.transaction.oncomplete = () => resolve();
        records.transaction.onabort = records.transaction.onerror = () => reject(new Error("Couldn’t delete this signing key."));
      });
    }),

    /** The server for new chats (a chat keeps its own). */
    server: async () => (await get("server", store)) ?? "",
    setServer: (s) => set("server", serverUrl(s), store),

    pollCadence: async () => (await get("poll-seconds", store)) ?? DEFAULT_POLL_SECONDS,
    async setPollCadence(seconds) {
      if (!Number.isInteger(seconds) || seconds < 0 || seconds > MAX_POLL_SECONDS) {
        throw new RangeError("Enter a whole number of seconds within the allowed range.");
      }
      await set("poll-seconds", seconds, store);
    },

    /** Local display names, keyed by a member's identity, never by author. */
    names: async () => (await get("names", store)) ?? {},
    name: (id, name) => update("names", (existing) => {
      const names = existing ?? {};
      const value = name.trim();
      if (value) names[id] = value;
      else delete names[id];
      return names;
    }, store),

    /** Save a local contact without changing any chat's membership. */
    async addContact(identityText, name) {
      const id = identityText.trim();
      const value = name.trim();
      if (!value || value.length > NAME_LIMIT) {
        throw new ContactInputError("name", `Enter a display name of 1–${NAME_LIMIT} characters.`);
      }
      if (!Identity.isVerifyingIdentity(id)) {
        throw new ContactInputError("identity", "Paste a valid verifying identity from Settings.");
      }
      if (id === (await identity()).id) {
        throw new ContactInputError("identity", "You can’t add your own verifying identity.");
      }
      await update("names", (names = {}) => {
        if (Object.hasOwn(names, id)) {
          throw new ContactInputError("identity", "This contact already has a display name. To change it, open the contact in Contacts.");
        }
        return { ...names, [id]: value };
      }, store);
    },

    /** Diagnostics accept only fixed event codes, never arbitrary text. */
    events: async () => eventRecords(await get("events", store)),
    event: (code) => {
      if (!isEventCode(code)) throw new Error("Unknown event.");
      return update("events", (list = []) => [...list.slice(1 - EVENT_LIMIT), { code, time: Date.now() }], store);
    },
    clearEvents: () => del("events", store),

    /** Every chat, including archived chats and those without their original signing key. */
    chats: async () => (await snapshot()).chats,

    /** One chat, as `chats` gives it, or undefined. */
    async chat(key) {
      const rec = await get(key, chatsDb);
      return rec && view(await identity(), key, rec);
    },

    /** Change this device's display name for a chat without touching its state. */
    async renameChat(key, value, expectedId) {
      const name = value.trim();
      if (!name || name.length > NAME_LIMIT) {
        throw new RangeError(`Enter a chat name of 1–${NAME_LIMIT} characters.`);
      }
      await identity(expectedId);
      await update(key, (rec) => {
        if (!rec) throw new Error("No such chat here.");
        return { ...rec, name };
      }, chatsDb);
    },

    /** Switch the endpoint locally. Keep messages and membership; move no server data. */
    async setChatServer(key, server, expectedId) {
      const url = serverUrl(server);
      await change(key, expectedId, (rec, c) => {
        if (c.server === url) return;
        c.server = url;
        delete rec.lastUpdated;
        rec.status = {};
      });
    },

    /** Start a chat on `server`: its key. */
    async start(name, server) {
      const c = Chat.start(await identity(), random(32), serverUrl(server));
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
      serverUrl(joined.server);
      await update(
        joined.author,
        (rec) => {
          if (!rec) return blank(name || "chat", joined);
          requireActive(rec);
          const c = Chat.fromBytes(id, rec.state);
          c.add(text);
          return { ...rec, state: c.toBytes() };
        },
        chatsDb,
      );
      return joined.author;
    },

    /** Add only to this chat; a setup for another chat cannot create one. */
    async add(key, text, expectedId) {
      const own = await identity();
      if (Identity.isVerifyingIdentity(text)) throw new Error("a verifying identity is not a chat setup");
      const offered = Chat.join(own, text).members()[0];
      if (!offered) throw new Error("That is your own setup.");
      let added = false;
      await change(key, own.id, (rec, c) => {
        requireActive(rec);
        requireAuthor(c, key);
        if (expectedId && offered.id !== expectedId) throw new Error("That is a different identity.");
        const count = c.members().length;
        c.add(text);
        added = c.members().length > count;
      });
      return { id: offered.id, author: offered.author, added };
    },

    /** Change only local metadata, even if the original signing key is unavailable. */
    async setArchived(key, archived, expectedId) {
      await identity(expectedId);
      await update(key, (rec) => {
        if (!rec) throw new Error("No such chat here.");
        if (archived) rec.archived = true;
        else delete rec.archived;
        return rec;
      }, chatsDb);
    },

    remove: (key) => del(key, chatsDb),

    /** Send `text` (Markdown) to a chat. Throws if it wasn't sent. */
    async send(key, text) {
      const id = await identity();
      const rec = await load(key);
      requireActive(rec);
      const c = Chat.fromBytes(id, rec.state);
      requireAuthor(c, key);
      const time = now();
      const op = await run(c.server, c.send(await caps(c.server), text, time, random(24), random(24)));
      await change(key, id.id, (rec, c) => {
        c.recordSent(op);
        rec.log.push({ from: null, text, time, rx: Date.now() });
      });
    },

    /**
     * Read every member of a chat and keep what is new. Bad and missing
     * data are kept in the chat (status, notes). Members who couldn't be
     * read (a request failed) are returned as [{ author, error, bad? }]
     * (author null: the server).
     */
    async poll(key) {
      const id = await identity();
      const rec = await load(key);
      if (rec.archived) return [];
      const c = Chat.fromBytes(id, rec.state);
      const server = c.server;
      const members = c.members();
      const [ops, errors] = [[], []];
      if (members.length) {
        let cs;
        try {
          cs = await caps(server);
        } catch (e) {
          return [pollError(null, e)];
        }
        for (const m of members) {
          try {
            const op = await run(server, c.fetch(m.author, cs, now(), LIMIT));
            ops.push([op, op.result()]);
          } catch (e) {
            errors.push(pollError(m.author, e));
          }
        }
      }
      if (!ops.length && errors.length) return errors;
      const completedAt = Date.now();
      const clean = !errors.length && ops.every(([, result]) => !result.bad);
      await change(key, id.id, (rec, c) => {
        if (c.server !== server) {
          errors.length = 0;
          return;
        }
        for (const [op, result] of ops) {
          if (c.record(op)) keep(rec, result);
          else if (result.bad) errors.push({ author: result.author, error: result.bad, bad: true });
        }
        if (clean && !rec.archived && c.members().length === members.length) {
          rec.lastUpdated = Math.max(rec.lastUpdated ?? completedAt, completedAt);
        }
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
