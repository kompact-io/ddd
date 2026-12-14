import { expect, test } from "vitest";
import { chatRows } from "./chat-list.js";
import { pollEvents } from "./events.js";
import { textPreview } from "./markdown.js";
import { serverUrl } from "./server.js";

test("refresh diagnostics record transitions, not each poll", () => {
  const good = { bad: false, failed: false };
  const bad = { bad: true, failed: false };
  const failed = { bad: false, failed: true };
  expect(pollEvents(undefined, good)).toEqual([]);
  expect(pollEvents(good, bad)).toEqual(["bad"]);
  expect(pollEvents(bad, bad)).toEqual([]);
  expect(pollEvents(bad, good)).toEqual(["verified"]);
  expect(pollEvents(good, failed)).toEqual(["unreachable"]);
  expect(pollEvents(failed, failed)).toEqual([]);
  expect(pollEvents(failed, good)).toEqual(["reconnected"]);
});

test("server settings work for HTTPS Pages and loopback development", () => {
  expect(serverUrl(" https://ddd.example/path/ ", "https:")).toBe("https://ddd.example/path");
  expect(serverUrl("http://127.0.0.1:8080", "https:")).toBe("http://127.0.0.1:8080");
  expect(() => serverUrl("http://ddd.example", "https:")).toThrow(/HTTPS/);
  for (const s of ["ftp://ddd.example", "https://user:pw@ddd.example", "https://ddd.example/?x", "https://ddd.example/#x"]) {
    expect(() => serverUrl(s)).toThrow(/Use an HTTP or HTTPS/);
  }
});

test("chat rows use local activity for order and the last transcript message for the preview", () => {
  const entry = (time, rx, text) => ({ time, rx, text, from: null });
  const old = { name: "Old", log: [entry(9000, 1, "Far future time"), { note: true, time: 9001, rx: 9, text: "missed" }] };
  const fresh = { name: "Fresh", createdAt: 3, log: [] };
  const recent = { name: "Recent", log: [entry(8, 4, "**Recent** message"), { note: true, time: 9, rx: 5, text: "missed" }] };
  const rows = chatRows([old, fresh, recent]);
  expect(rows.map((row) => row.chat.name)).toEqual(["Recent", "Fresh", "Old"]);
  expect(rows.map((row) => row.last?.time)).toEqual([8, undefined, 9000]);
  expect(rows.map((row) => row.preview)).toEqual(["Recent message", "", "Far future time"]);
});

test("preview flattens Markdown to bounded text without generating HTML", () => {
  expect(textPreview("# Hello\n\n**Bob** [a link](https://example.org) ![alt](https://example.org/i) `<b>ok</b>`"))
    .toBe("Hello Bob a link alt <b>ok</b>");
  expect(textPreview("🌱".repeat(101))).toBe(`${"🌱".repeat(99)}…`);
});
