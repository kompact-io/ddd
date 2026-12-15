// The transport loader against a fake importer. No test executes the
// default importer: a real dynamic import could touch the network or the
// filesystem, so every load here goes through an injected one.
import { expect, test, vi } from "vitest";
import { loadTransport } from "./transport.js";

test("a URL loads through the importer", async () => {
  const importer = vi.fn(async () => {});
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
