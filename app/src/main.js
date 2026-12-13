import { createApp } from "vue";
import init from "ddd-wasm";
import App from "./App.vue";

if (import.meta.env.PROD && "serviceWorker" in navigator) navigator.serviceWorker.register("sw.js");

// ddd-wasm must be loaded before state.js (imported by App) touches it.
init().then(() => createApp(App).mount("#app"));
