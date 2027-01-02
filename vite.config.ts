import { defineConfig } from "vite";
// @ts-expect-error type error without @types/node package
import process from "node:process";
import tauri from "./src-tauri/tauri.conf.json" with { type: "json" };
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // two pages: the pet's two windows (index.html) and the panel
  // every picture stays a file: as data: inside a page or a style, the content security policy would refuse it
  build: { rolldownOptions: { input: ["index.html", "panel.html"] }, assetsInlineLimit: 0 },
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1430,
    strictPort: true,
    // Tauri adds its policy only to the built pages. The dev ones get the same, and Vite's own socket
    headers: { "Content-Security-Policy": tauri.app.security.csp.replace("connect-src", `connect-src ws://${host || "localhost"}:*`) },
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1431,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri` and the folders that are not part of the windows
      ignored: ["**/src-tauri/**", "**/pet.db*", "**/notch-test/**", "**/training/**", "**/data/**", "**/.venv/**"],
    },
  },
}));
