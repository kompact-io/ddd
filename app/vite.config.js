import { realpathSync } from "node:fs";
import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";

// The ddd-wasm package, from $DDD_WASM or ./ddd-wasm. For development:
// `nix build .#ddd-wasm -o app/ddd-wasm`, then `pnpm install && pnpm dev`
// (or `pnpm test`) in app/.
const wasm = realpathSync(process.env.DDD_WASM ?? "ddd-wasm");

export default defineConfig({
  base: "./",
  resolve: { alias: { "ddd-wasm": `${wasm}/ddd.js` } },
  server: { fs: { allow: [".", wasm] } },
  plugins: [vue()],
  // Tests run in Node: IndexedDB from fake-indexeddb, the wasm loaded there.
  test: { setupFiles: ["src/test-setup.js"], env: { DDD_WASM: wasm } },
});
