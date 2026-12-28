import { defineConfig } from "vite";

export default defineConfig({
  // Keep Rust compiler errors visible in the terminal.
  clearScreen: false,
  server: {
    // Must match `build.devUrl` in src-tauri/tauri.conf.json.
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    // The CSP forbids `data:` URLs, so never inline images.
    assetsInlineLimit: 0,
    rollupOptions: { input: ["dock.html", "panel.html"] },
  },
});
