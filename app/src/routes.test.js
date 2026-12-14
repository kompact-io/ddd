import { describe, expect, it } from "vitest";
import { availableRoute, routeFromHash, routeHash } from "./routes.js";

const key = "k".repeat(43);
const contactId = "c".repeat(43);
const chat = { key, writable: true, members: [{ id: contactId }] };

describe("hash routes", () => {
  it.each([
    "#/chats",
    "#/chats/archived",
    "#/chats/options",
    "#/chats/new",
    `#/chats/new?with=${contactId}`,
    "#/chats/join",
    `#/chats/${key}`,
    `#/chats/${key}/settings`,
    `#/chats/${key}/settings?invite=add`,
    `#/chats/${key}/settings?invite=add&with=${contactId}`,
    `#/chats/${key}/settings?invite=check`,
    `#/chats/${key}/settings?invite=check&with=${contactId}`,
    `#/chats/${key}/settings?invite=return`,
    "#/contacts",
    "#/contacts/new",
    `#/contacts/${contactId}`,
    `#/contacts/${contactId}?from=${key}`,
    "#/events",
    "#/settings",
    "#/help",
  ])("round trips %s", (hash) => {
    expect(routeHash(routeFromHash(hash))).toBe(hash);
  });

  it("falls back for unknown or malformed paths", () => {
    for (const hash of ["", "#/unknown", "#/chats/%", `#/chats/${key}/settings/extra`]) {
      expect(routeFromHash(hash)).toEqual({ view: "chats" });
    }
  });

  it("does not turn an invalid targeted exchange into an unrestricted one", () => {
    expect(routeFromHash(`#/chats/${key}/settings?invite=add&with=nope`)).toEqual({ view: "chat-settings", key });
  });

  it("redirects old admin and exchange links to Chat Settings", () => {
    expect(routeHash(routeFromHash(`#/chats/${key}/admin`))).toBe(`#/chats/${key}/settings`);
    expect(routeHash(routeFromHash(`#/chats/${key}/admin?invite=return`))).toBe(`#/chats/${key}/settings?invite=return`);
    expect(routeHash(routeFromHash(`#/chats/${key}/exchange?mode=return`))).toBe(`#/chats/${key}/settings?invite=return`);
    expect(routeHash(routeFromHash(`#/chats/${key}/exchange?with=${contactId}`))).toBe(`#/chats/${key}/settings?invite=add&with=${contactId}`);
  });

  it("resolves missing local records to their lists", () => {
    expect(availableRoute({ view: "chat-settings", key }, [], [])).toEqual({ view: "chats" });
    expect(availableRoute({ view: "contacts", contactId }, [chat], [])).toEqual({ view: "contacts" });
  });

  it("keeps the link back to Chat Settings only when that chat still has the member", () => {
    const route = { view: "contacts", contactId, from: key };
    expect(availableRoute(route, [chat], [contactId])).toEqual(route);
    expect(availableRoute(route, [], [contactId])).toEqual({ ...route, from: null });
  });

  it("keeps Chat Settings open without an unavailable invite", () => {
    const route = { view: "chat-settings", key, invite: "add" };
    expect(availableRoute(route, [chat], [])).toEqual(route);
    for (const unavailable of [{ ...chat, archived: true }, { ...chat, writable: false }]) {
      expect(availableRoute(route, [unavailable], [])).toEqual({ view: "chat-settings", key });
    }
  });
});
