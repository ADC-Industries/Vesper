import { defineConfig } from "vitest/config";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { fileURLToPath } from "node:url";

// Where `npm run dev` proxies /api to. Override with VESPER_SERVER=http://host:port.
// TODO: drop the deprecated STAGE_SERVER fallback one release after the rename.
if (!process.env.VESPER_SERVER && process.env.STAGE_SERVER) {
  console.warn("STAGE_SERVER is deprecated and will be removed in the next release; use VESPER_SERVER");
}
const server = process.env.VESPER_SERVER ?? process.env.STAGE_SERVER ?? "http://127.0.0.1:5555";
/** The build's pages: Oriel, the web admin panel and the Vesper Launcher's window. */
const PAGES: Record<string, string> = { main: "./index.html", admin: "./admin.html", launcher: "./launcher.html" };
const bindings = fileURLToPath(new URL("../../crates/protocol/bindings", import.meta.url));
/** The shared packages (`@vesper/ui`, `@vesper/client`), built from source with the app. */
const packages = fileURLToPath(new URL("../../packages", import.meta.url));
/** The workspace's dependencies (npm workspaces install them at the repository's root). */
const modules = fileURLToPath(new URL("../../node_modules", import.meta.url));

export default defineConfig({
  plugins: [svelte()],
  // Relative asset paths, so the built files work when the server (or Tauri) serves them
  // from any path.
  base: "./",
  resolve: {
    alias: { $protocol: bindings },
  },
  server: {
    port: Number(process.env.PORT ?? 5173),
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
    // One build, several pages (each its own entry; shared code lands in shared chunks):
    // Oriel (`index.html`), the web admin panel (`admin.html`, served at /admin) and the Vesper
    // Launcher's window (`launcher.html`, served by the Launcher itself). A server page is added
    // here, and its prefix in the server's `UI_PAGES` (crates/vesper-server/src/api/mod.rs).
    // The manifest (`.vite/manifest.json`) lets packaging ship one page's files alone
    // (scripts/page-files.mjs: the Launcher's).
    manifest: true,
    rolldownOptions: {
      input: Object.fromEntries(Object.entries(PAGES).map(([name, file]) => [name, fileURLToPath(new URL(file, import.meta.url))])),
    },
  },
  test: {
    // The app's tests and the shared packages' (packages/*/src).
    include: ["src/**/*.test.ts", "../../packages/*/src/**/*.test.ts"],
    environment: "node",
  },
});
