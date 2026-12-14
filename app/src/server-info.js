import { BuildCheck } from "ddd-wasm";
import { serverUrl } from "./server.js";

// Don't buffer a full response from a server that may not implement /info.
async function boundedBody(body, limit) {
  if (!body) return new Uint8Array();
  const reader = body.getReader();
  const bytes = new Uint8Array(limit);
  let offset = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return bytes.subarray(0, offset);
      if (value.length > limit - offset) {
        void reader.cancel().catch(() => {});
        throw new Error("build info too large");
      }
      bytes.set(value, offset);
      offset += value.length;
    }
  } finally {
    reader.releaseLock();
  }
}

/** Check one explicitly selected route. Never persist or log its result. */
export async function checkServerBuild(server, { build = __DDD_BUILD__, fetch = globalThis.fetch, signal } = {}) {
  try {
    const timeout = AbortSignal.timeout(10000);
    const r = await fetch(serverUrl(server) + BuildCheck.path(), {
      cache: "no-store",
      redirect: "error",
      signal: signal ? AbortSignal.any([signal, timeout]) : timeout,
    });
    if (r.status !== 200) {
      void r.body?.cancel().catch(() => {});
      return { status: "unavailable" };
    }
    const bytes = await boundedBody(r.body, BuildCheck.maxBody());
    const checked = BuildCheck.read(build.version, build.ref, r.status, r.headers.get("content-type") ?? "", bytes);
    try {
      const { differentVersion, differentRevision, revisionVerified } = checked;
      const differences = [];
      if (differentVersion !== undefined) differences.push({ field: "Version", local: build.version, server: differentVersion });
      if (differentRevision !== undefined) differences.push({ field: "Git revision", local: build.ref, server: differentRevision });
      return { status: differences.length ? "warning" : revisionVerified ? "match" : "unknown", differences, revisionVerified };
    } finally {
      checked.free();
    }
  } catch {
    return { status: "unavailable" };
  }
}
