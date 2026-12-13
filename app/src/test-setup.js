// Tests run in Node: an in-memory IndexedDB, and ddd-wasm loaded from its file.
import "fake-indexeddb/auto";
import { readFileSync } from "node:fs";
import { initSync } from "ddd-wasm";

initSync({ module: readFileSync(`${process.env.DDD_WASM}/ddd_bg.wasm`) });
