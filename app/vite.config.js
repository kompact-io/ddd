import { readFileSync, realpathSync } from "node:fs";
import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { gitRef } from "./build-info.js";

// The ddd-wasm package, from $DDD_WASM or ./ddd-wasm. For development:
// `nix build .#ddd-wasm -o app/ddd-wasm`, then `pnpm install && pnpm dev`
// (or `pnpm test`) in app/.
const wasm = realpathSync(process.env.DDD_WASM ?? "ddd-wasm");
const { version } = JSON.parse(readFileSync(new URL("./package.json", import.meta.url), "utf8"));

export default defineConfig({
  base: "./",
  define: {
    __DDD_BUILD__: JSON.stringify({ version, ref: gitRef(process.env.DDD_GIT_REF) }),
  },
  resolve: { alias: { "ddd-wasm": `${wasm}/ddd.js` } },
  server: { fs: { allow: [".", wasm] } },
  // <ddd-transport> (the masthead status slot) and
  // <ddd-transport-settings> (the settings host inside Settings →
  // Transport) are empty hosts a custom transport may mount into:
  // native elements, never Vue components.
  plugins: [vue({ template: { compilerOptions: { isCustomElement: (tag) => ["ddd-transport", "ddd-transport-settings"].includes(tag) } } })],
  // Tests run in Node: IndexedDB from fake-indexeddb, the wasm loaded there.
  test: { setupFiles: ["src/test-setup.js"], env: { DDD_WASM: wasm } },
});
