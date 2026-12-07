import { defineConfig } from "vitest/config";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { fileURLToPath } from "node:url";

// The package's own unit tests (`npm test` here); the apps run them too (their vitest includes
// packages/*/src). The apps build the package from source: nothing is built here.
const bindings = fileURLToPath(new URL("../../crates/protocol/bindings", import.meta.url));

export default defineConfig({
  plugins: [svelte()],
  resolve: { alias: { $protocol: bindings } },
  test: {
    include: ["src/**/*.test.ts"],
    environment: "node",
  },
});
