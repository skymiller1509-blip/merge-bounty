import { defineConfig } from "vite";

// The Stellar SDK expects a Node-like `global` in the browser.
export default defineConfig({
  define: { global: "globalThis" },
  build: { target: "es2022" },
});
