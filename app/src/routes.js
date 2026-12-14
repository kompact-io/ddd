const paths = {
  chats: "/chats",
  archived: "/chats/archived",
  "chat-options": "/chats/options",
  new: "/chats/new",
  join: "/chats/join",
  contacts: "/contacts",
  "new-contact": "/contacts/new",
  events: "/events",
  settings: "/settings",
  help: "/help",
};
const staticViews = new Map(Object.entries(paths).map(([view, path]) => [path, view]));
// Chat authors and verifying identities are 32 bytes encoded as unpadded base64url.
const identifier = (value) => value?.length === 43 && !/[^A-Za-z0-9_-]/.test(value) ? value : null;

export function routeFromHash(hash) {
  const separator = hash.indexOf("?");
  const path = hash.slice(1, separator < 0 ? undefined : separator);
  const params = new URLSearchParams(separator < 0 ? "" : hash.slice(separator + 1));
  const view = staticViews.get(path);
  if (view === "new") return { view, withId: identifier(params.get("with")) };
  if (view) return { view };

  const chat = path.match(/^\/chats\/([^/]+)(?:\/(settings|admin|exchange))?$/);
  const key = identifier(chat?.[1]);
  if (key) {
    if (!chat[2]) return { view: "chat", key };
    const invite = chat[2] === "exchange"
      ? params.get("mode") === "return" ? "return" : "add"
      : params.get("invite");
    const withId = identifier(params.get("with"));
    if (["add", "check", "return"].includes(invite) && (!params.has("with") || (withId && invite !== "return"))) {
      return { view: "chat-settings", key, invite, withId };
    }
    return { view: "chat-settings", key };
  }

  const contactId = identifier(path.match(/^\/contacts\/([^/]+)$/)?.[1]);
  if (contactId) return { view: "contacts", contactId, from: identifier(params.get("from")) };
  return { view: "chats" };
}

export function routeHash({ view, key, contactId, from, invite, withId }) {
  const params = new URLSearchParams();
  let path = paths[view];
  if (key) path = `${paths.chats}/${key}${view === "chat-settings" ? "/settings" : ""}`;
  if (contactId) {
    path = `${paths.contacts}/${contactId}`;
    if (from) params.set("from", from);
  }
  if (invite) params.set("invite", invite);
  if (withId) params.set("with", withId);
  return `#${path}${params.size ? `?${params}` : ""}`;
}

export function availableRoute(route, chats, contacts) {
  if (route.key) {
    const chat = chats.find((c) => c.key === route.key);
    if (!chat) return { view: "chats" };
    if (route.invite && (chat.archived || !chat.writable)) {
      return { view: "chat-settings", key: chat.key };
    }
  }
  if (route.contactId) {
    if (!contacts.includes(route.contactId)) return { view: "contacts" };
    if (route.from && !chats.some((c) => c.key === route.from && c.members.some((m) => m.id === route.contactId))) {
      return { ...route, from: null };
    }
  }
  return route;
}
