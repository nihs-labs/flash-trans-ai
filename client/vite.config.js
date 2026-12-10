import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
import tailwindcss from "@tailwindcss/vite";
import { svelteTesting } from "@testing-library/svelte/vite";
import { readFileSync } from "node:fs";
import process from "node:process";
import { devToolsFlag } from "./vite.dev-flag.js";

export { devToolsFlag };

// SPEC-030 AC-030-49: `_meta.reviewed` of ja.json is read at build time so the "Beta" label does not
// need the `ja` chunk.
const jaReviewed =
  JSON.parse(readFileSync(new URL("./src/lib/i18n/locales/ja.json", import.meta.url), "utf8"))[
    "_meta.reviewed"
  ] === true;

const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  // SPEC-043: compile-time constant; the Develop menu is dropped from release bundles.
  define: {
    __FLASHTRANS_DEV_TOOLS__: JSON.stringify(devToolsFlag(process.env)),
    __FLASHTRANS_JA_REVIEWED__: JSON.stringify(jaReviewed),
  },

  plugins: [tailwindcss(), sveltekit(), svelteTesting()],

  // Tauri: don't hide Rust errors, use a fixed port, don't watch src-tauri.
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },

  test: {
    environment: "happy-dom",
    include: ["src/**/*.test.ts", "tests/unit/**/*.test.ts"],
    setupFiles: ["./vitest.setup.ts"],
  },
}));
