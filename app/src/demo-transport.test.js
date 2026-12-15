// The demo transport (../public/demoCustomTransport.js) — the worked
// example of the README's "Custom transport" interface — is inert at
// import and installs on demand: install() wraps the platform fetch,
// mounts its terse status line — just the PUT count — on the
// <ddd-transport> host and its key ceremony on the
// <ddd-transport-settings> host, and uninstall() restores the fetch
// and empties both. The wrapper is transparent: only a PUT to a ddd
// write path is its own; every other request forwards untouched. The
// demo's own Ed25519 key (never ddd's signing key) is managed in the
// settings host. Node has no DOM, so this test supplies fake hosts
// and restores the fetch it saved; Node's WebCrypto does the rest.
import { expect, test, vi } from "vitest";

test("the demo installs on demand, keys its own PUTs, and uninstalls cleanly", async () => {
  const platform = globalThis.fetch;
  const quiet = vi.spyOn(console, "info").mockImplementation(() => {});
  const warned = vi.spyOn(console, "warn").mockImplementation(() => {});
  const made = [];
  const element = () => {
    const node = {
      className: "", textContent: "", value: "", placeholder: "", readOnly: false,
      style: { cssText: "" }, handlers: {},
      append: vi.fn(), remove: vi.fn(), select: vi.fn(),
      addEventListener: vi.fn((type, fn) => { node.handlers[type] = fn; }),
    };
    made.push(node);
    return node;
  };
  const statusRoot = { append: vi.fn(), replaceChildren: vi.fn() };
  const settingsRoot = { append: vi.fn(), replaceChildren: vi.fn() };
  const hosts = {
    "ddd-transport": { attachShadow: vi.fn(() => statusRoot) },
    "ddd-transport-settings": { attachShadow: vi.fn(() => settingsRoot) },
  };
  const savedDoc = globalThis.document;
  globalThis.document = {
    querySelector: vi.fn((selector) => hosts[selector] ?? null),
    createElement: element,
  };
  // Like browser fetch, reject being called as a method on an unrelated object.
  const serve = vi.fn(async function () {
    if (this !== undefined && this !== globalThis) throw new TypeError("Illegal invocation");
    return new Response(null, { status: 204 });
  });
  globalThis.fetch = serve;
  const byClass = (name) => made.filter((node) => node.className === name);
  const into = (root) => root.append.mock.calls.flat();
  const controls = ["keycard", "key-hex", "paste", "generate", "export", "delete", "import"];
  // Realistic targets: ddd names blobs and refs with 43 base64url chars.
  const name = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefg";
  const blob = `https://ddd.example/ddd/v1/b/${name}`;
  const ref = `https://ddd.example/ddd/v1/r/${name}`;
  const write = () => ({ method: "PUT", headers: { "content-type": "application/octet-stream" }, body: new Uint8Array(4), cache: "no-store", signal: AbortSignal.timeout(1000) });
  try {
    const demo = await import("../public/demoCustomTransport.js");

    // Importing is inert: the module installs only on demand.
    expect(globalThis.fetch).toBe(serve);
    expect(hosts["ddd-transport"].attachShadow).not.toHaveBeenCalled();
    expect(hosts["ddd-transport-settings"].attachShadow).not.toHaveBeenCalled();

    demo.install();
    const wrapped = globalThis.fetch;
    expect(wrapped).not.toBe(serve);
    for (const host of Object.values(hosts)) expect(host.attachShadow).toHaveBeenCalledWith({ mode: "closed" });

    // Two hosts, two purposes: the masthead root carries only the
    // status line; the settings root carries the key ceremony.
    expect(byClass("status")).toHaveLength(1);
    expect(into(statusRoot).some((node) => controls.includes(node.className))).toBe(false);
    expect(into(settingsRoot).some((node) => node.className === "keycard")).toBe(true);

    // A second install never double-wraps.
    demo.install();
    expect(globalThis.fetch).toBe(wrapped);
    expect(hosts["ddd-transport"].attachShadow).toHaveBeenCalledTimes(1);
    expect(hosts["ddd-transport-settings"].attachShadow).toHaveBeenCalledTimes(1);

    // No key yet: an in-scope PUT refuses before any round.
    await expect(wrapped(blob, write())).rejects.toThrow("Generate or import the demo key first.");
    expect(serve).not.toHaveBeenCalled();

    // The app's /info ping leaves the method implicit. It must get the
    // platform's promise back directly, with the original URL and init.
    const info = "https://ddd.example/info";
    const ping = { cache: "no-store", redirect: "error", signal: AbortSignal.timeout(1000) };
    const result = wrapped(info, ping);
    await expect(result).resolves.toHaveProperty("status", 204);
    expect(serve).toHaveBeenCalledTimes(1);
    expect(serve.mock.calls[0][0]).toBe(info);
    expect(serve.mock.calls[0][1]).toBe(ping);
    expect(result).toBe(serve.mock.results[0].value);

    // A read of a matching write path is also out of scope.
    const read = { method: "GET", headers: {}, cache: "no-store", signal: AbortSignal.timeout(1000) };
    await wrapped(blob, read);
    expect(serve).toHaveBeenCalledTimes(2);
    expect(serve.mock.calls.at(-1)[1]).toBe(read);
    // The status line is terse: just the count — no last call, no key
    // state, in the masthead root.
    expect(byClass("status").at(-1).textContent).toBe("demo · 0");
    expect(byClass("status").at(-1).textContent).not.toMatch(/last|key/i);

    // Transparency: a PUT out of scope forwards untouched, exactly like
    // a read — no key needed, no count, no header. Wrong form, a query
    // string, another origin.
    for (const target of ["https://ddd.example/ddd/v1/b/short", `${blob}?v=1`, "https://other.example/put"]) {
      const out = { method: "PUT", headers: { "content-type": "text/plain" }, body: new Uint8Array(2), cache: "no-store", signal: AbortSignal.timeout(1000) };
      expect((await wrapped(target, out)).status).toBe(204);
      expect(serve.mock.calls.at(-1)[1]).toBe(out);
      expect("PAY4PUT" in out.headers).toBe(false);
    }
    expect(byClass("status").at(-1).textContent).toBe("demo · 0");

    // Generate: the settings card shows the verifying key, and a PUT
    // pays signed.
    await byClass("generate").at(-1).handlers.click();
    const verifying = byClass("key-hex").at(-1).value;
    expect(verifying).toMatch(/^[0-9a-f]{64}$/);
    const w1 = write();
    expect((await wrapped(blob, w1)).status).toBe(204);
    const [url, init] = serve.mock.calls.at(-1);
    expect(url).toBe(blob);
    expect(init.body).toBe(w1.body);
    expect(init.signal).toBe(w1.signal);
    expect(init.headers.get("content-type")).toBe("application/octet-stream");
    const pay = JSON.parse(init.headers.get("PAY4PUT"));
    expect(pay.cnt).toBe(1);
    expect(pay.sig).toMatch(/^[0-9a-f]{128}$/);

    // The comments' recipe holds: a holder of the verifying key checks
    // the header over the payload without "sig".
    const key = await crypto.subtle.importKey("raw", Uint8Array.from(verifying.match(/../g), (b) => parseInt(b, 16)), { name: "Ed25519" }, true, ["verify"]);
    const sig = Uint8Array.from(pay.sig.match(/../g), (b) => parseInt(b, 16));
    expect(await crypto.subtle.verify({ name: "Ed25519" }, key, sig, new TextEncoder().encode(JSON.stringify({ cnt: pay.cnt, now: pay.now })))).toBe(true);

    // The status line shows the count, and only that.
    expect(byClass("status").at(-1).textContent).toBe("demo · 1");

    // Export → delete → refusal → import: the roundtrip restores
    // signing with the same verifying key.
    await byClass("export").at(-1).handlers.click();
    const exported = byClass("paste").at(-1).value;
    expect(exported).toContain('"kty"');
    await byClass("delete").at(-1).handlers.click();
    expect(byClass("key-hex").at(-1).value).toBe("");
    await expect(wrapped(blob, write())).rejects.toThrow(/demo key first/);
    byClass("paste").at(-1).value = exported;
    await byClass("import").at(-1).handlers.click();
    expect(byClass("key-hex").at(-1).value).toBe(verifying);
    await wrapped(ref, write());
    const again = JSON.parse(serve.mock.calls.at(-1)[1].headers.get("PAY4PUT"));
    expect(again.cnt).toBe(2);
    expect(again.sig).toMatch(/^[0-9a-f]{128}$/);

    // Uninstall: fetch restored by identity, both roots emptied, the
    // key gone with it — after a reinstall the refusal is back and both
    // roots are reused.
    demo.uninstall();
    expect(globalThis.fetch).toBe(serve);
    expect(statusRoot.replaceChildren).toHaveBeenCalledTimes(1);
    expect(settingsRoot.replaceChildren).toHaveBeenCalledTimes(1);
    demo.install();
    expect(hosts["ddd-transport"].attachShadow).toHaveBeenCalledTimes(1);
    expect(hosts["ddd-transport-settings"].attachShadow).toHaveBeenCalledTimes(1);
    await expect(globalThis.fetch(blob, write())).rejects.toThrow(/demo key first/);
    expect(byClass("status").at(-1).textContent).toBe("demo · 0");
  } finally {
    globalThis.fetch = platform;
    globalThis.document = savedDoc;
    quiet.mockRestore();
    warned.mockRestore();
  }
});
