import { expect, test, vi } from "vitest";
import { checkServerBuild } from "./server-info.js";

const build = { version: "0.1.0", ref: "a".repeat(40) };
const changedRef = `${"a".repeat(39)}b`;
const base = "https://chat.example/ddd/";

// Test tuples contain short ASCII strings (one-byte length when < 24).
function tuple(version, revision) {
  const text = (s) => [...(s.length < 24 ? [0x60 + s.length] : [0x78, s.length]), ...new TextEncoder().encode(s)];
  return Uint8Array.of(0x82, ...text(version), ...text(revision));
}

function response(bytes) {
  return new Response(bytes, { headers: { "Content-Type": "application/cbor" } });
}

function check(version, revision, local = build) {
  return checkServerBuild(base, { build: local, fetch: async () => response(tuple(version, revision)) });
}

test("matches both fields and reports just the differing values", async () => {
  expect(await check(build.version, build.ref)).toEqual({ status: "match", differences: [], revisionVerified: true });
  expect(await check("0.2.0", build.ref)).toMatchObject({
    status: "warning", differences: [{ field: "Version", local: build.version, server: "0.2.0" }],
  });
  expect(await check(build.version, changedRef)).toMatchObject({
    status: "warning", differences: [{ field: "Git revision", local: build.ref, server: changedRef }],
  });
});

test("an unknown revision is never itself a difference", async () => {
  expect(await check(build.version, "unknown")).toEqual({ status: "unknown", differences: [], revisionVerified: false });
  expect(await check(build.version, build.ref, { ...build, ref: "unknown" })).toMatchObject({ status: "unknown" });
  expect(await check("0.2.0", "unknown")).toEqual({
    status: "warning", differences: [{ field: "Version", local: build.version, server: "0.2.0" }], revisionVerified: false,
  });
});

test("absent, malformed, oversized and failed checks are not verified", async () => {
  for (const fetch of [
    async () => new Response(null, { status: 404 }),
    async () => new Response(tuple(build.version, build.ref)),
    async () => response("invalid CBOR"),
    async () => response(Uint8Array.of(0x9f, ...tuple(build.version, build.ref).subarray(1), 0xff)),
    async () => response(Uint8Array.of(...tuple(build.version, build.ref), 0)),
    async () => response(new Uint8Array(4096)),
    async () => { throw new Error("network failure"); },
  ]) {
    expect(await checkServerBuild(base, { build, fetch })).toEqual({ status: "unavailable" });
  }
  const fetch = vi.fn();
  expect(await checkServerBuild("https://user@chat.example", { build, fetch })).toEqual({ status: "unavailable" });
  expect(fetch).not.toHaveBeenCalled();
});

test("chat and share diagnostics use the selected bases and retain path prefixes", async () => {
  const chat = "https://chat.example/ddd/info";
  const share = "https://share.example/link/info";
  const fetch = vi.fn(async (url) => {
    if (url === chat) return response(tuple(build.version, build.ref));
    if (url === share) return response(tuple(build.version, changedRef));
    throw new Error("unexpected target");
  });
  expect(await checkServerBuild(base, { build, fetch })).toMatchObject({ status: "match" });
  expect(await checkServerBuild("https://share.example/link", { build, fetch })).toMatchObject({ status: "warning" });
  expect(fetch.mock.calls.map(([url]) => url)).toEqual([chat, share]);
  expect(fetch).toHaveBeenCalledWith(chat, expect.objectContaining({ cache: "no-store", redirect: "error" }));
});
