// The transport loader against a fake importer. No test executes the
// default importer: a real dynamic import could touch the network or the
// filesystem, so every load here goes through an injected one.
import { expect, test, vi } from "vitest";
import { loadTransport, transportHost, unloadTransport } from "./transport.js";

test("a URL loads through the importer", async () => {
  const importer = vi.fn(async () => ({}));
  await expect(loadTransport("https://example.org/customTransport.js", importer)).resolves.toBeUndefined();
  expect(importer).toHaveBeenCalledTimes(1);
  expect(importer).toHaveBeenCalledWith("https://example.org/customTransport.js");
});

test("a load failure propagates to the caller", async () => {
  const importer = vi.fn(async () => {
    throw new Error("blocked by the network");
  });
  await expect(loadTransport("https://example.org/customTransport.js", importer)).rejects.toThrow(/blocked by the network/);
});

test("invalid input is rejected without calling the importer", async () => {
  const importer = vi.fn();
  for (const bad of ["", "not a URL", "ftp://example.org/customTransport.js", "https://user:pass@example.org/customTransport.js",
    "https://example.org/customTransport.js?v=1", "https://example.org/customTransport.js#main"]) {
    await expect(loadTransport(bad, importer)).rejects.toThrow(/module URL/i);
  }
  expect(importer).not.toHaveBeenCalled();
});

test("a default importer exists and is never reached by bad input", async () => {
  // The defaulted parameter is the platform dynamic import; asserting the
  // signature sees it without executing it. Bad input rejects first.
  expect(loadTransport.length).toBe(1);
  await expect(loadTransport("not a URL")).rejects.toThrow(/module URL/i);
});

test("the loader calls a module's install after importing it", async () => {
  const mod = { install: vi.fn(async () => {}) };
  const importer = vi.fn(async () => mod);
  await expect(loadTransport("https://example.org/customTransport.js", importer)).resolves.toBeUndefined();
  expect(importer).toHaveBeenCalledWith("https://example.org/customTransport.js");
  expect(mod.install).toHaveBeenCalledTimes(1);
});

test("re-saving the same URL reinstalls without an uninstall", async () => {
  const mod = { install: vi.fn(), uninstall: vi.fn() };
  await loadTransport("https://example.org/customTransport.js", async () => mod);
  await loadTransport("https://example.org/customTransport.js", async () => mod);
  expect(mod.install).toHaveBeenCalledTimes(2);
  expect(mod.uninstall).not.toHaveBeenCalled();
});

test("saving a different URL uninstalls the old module first", async () => {
  const first = { install: vi.fn(), uninstall: vi.fn() };
  const second = { install: vi.fn(), uninstall: vi.fn() };
  const importer = vi.fn(async (url) => (url === "https://one.org/t.js" ? first : second));
  await loadTransport("https://one.org/t.js", importer);
  await loadTransport("https://two.org/t.js", importer);
  expect(first.uninstall).toHaveBeenCalledTimes(1);
  expect(second.install).toHaveBeenCalledTimes(1);
  expect(first.uninstall.mock.invocationCallOrder[0]).toBeLessThan(second.install.mock.invocationCallOrder[0]);
});

test("unloading asks the remembered module to leave, then forgets it", async () => {
  const mod = { install: vi.fn(), uninstall: vi.fn(async () => {}) };
  await loadTransport("https://example.org/customTransport.js", async () => mod);
  await expect(unloadTransport()).resolves.toBeUndefined();
  expect(mod.uninstall).toHaveBeenCalledTimes(1);
  // Forgotten: a second clear is quiet.
  await expect(unloadTransport()).resolves.toBeUndefined();
  expect(mod.uninstall).toHaveBeenCalledTimes(1);
});

test("a namespace without the lifecycle hooks behaves as before", async () => {
  const importer = vi.fn(async () => ({}));
  await expect(loadTransport("https://example.org/t.js", importer)).resolves.toBeUndefined();
  await expect(unloadTransport()).resolves.toBeUndefined();
});

test("an uninstall that throws never fails the clear", async () => {
  const mod = { install: vi.fn(), uninstall: async () => { throw new Error("wedged"); } };
  await loadTransport("https://example.org/t.js", async () => mod);
  await expect(unloadTransport()).resolves.toBeUndefined();
});

test("the masthead fallback is the saved URL's host, never a claim it loaded", () => {
  expect(transportHost("")).toBe("");
  expect(transportHost("https://example.org/customTransport.js")).toBe("example.org");
  // Loopback modules keep their bare host; the port lives in the title's
  // full URL, not the fallback.
  expect(transportHost("http://127.0.0.1:8080/customTransport.js")).toBe("127.0.0.1");
  expect(transportHost("http://[::1]/customTransport.js")).toBe("[::1]");
  expect(transportHost("https://EXAMPLE.org/customTransport.js")).toBe("example.org");
  // Only validated URLs are ever saved; anything else shows as saved.
  expect(transportHost("not a URL")).toBe("not a URL");
});
