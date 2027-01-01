import { defineConfig } from "vitest/config";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { fileURLToPath } from "node:url";

// Where `npm run dev` proxies /api to. Override with VESPER_SERVER=http://host:port.
const server = process.env.VESPER_SERVER ?? "http://127.0.0.1:5555";
const bindings = fileURLToPath(new URL("../../crates/protocol/bindings", import.meta.url));
/** The shared packages (`@vesper/ui`, `@vesper/client`), built from source with the app. */
const packages = fileURLToPath(new URL("../../packages", import.meta.url));
/** The workspace's dependencies (npm workspaces install them at the repository's root). */
const modules = fileURLToPath(new URL("../../node_modules", import.meta.url));

export default defineConfig({
  plugins: [svelte()],
  // Relative asset paths, so the built files work wherever Tauri serves them from.
  base: "./",
  resolve: {
    alias: { $protocol: bindings },
  },
  server: {
    // (Oriel is on 5173, Transept on 5174, Cantor | Live on 5175: all can run at once.)
    port: Number(process.env.PORT ?? 5176),
    strictPort: true,
    fs: { allow: [".", bindings, packages, modules] },
    proxy: {
      "/api": { target: server, ws: true, changeOrigin: false },
    },
  },
  preview: {
    proxy: {
      "/api": { target: server, ws: true, changeOrigin: false },
    },
  },
  build: {
    outDir: "dist",
    target: "es2022",
    chunkSizeWarningLimit: 800,
    // The app, and the musicians' mix page the server serves at /mix/ (src/mix).
    rollupOptions: { input: { main: "index.html", mix: "mix.html" } },
  },
  test: {
    // The app's own tests (the shared packages' run with Oriel's and in the packages).
    include: ["src/**/*.test.ts"],
    environment: "node",
  },
});
