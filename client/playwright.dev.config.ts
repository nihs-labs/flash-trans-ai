// SPEC-028 / SPEC-043: layout of the Develop menu, which exists only in a debug build
// (`TAURI_ENV_DEBUG=true` defines __FLASHTRANS_DEV_TOOLS__), so it runs on `vite dev`, not the production preview.
import { defineConfig, devices } from "@playwright/test";

const PORT = 4174;
const SKIP = process.env.FLASHTRANS_SKIP_LAYOUT === "1";

export default defineConfig({
  testDir: "tests/e2e-dev",
  testMatch: SKIP ? /^$/ : /.*\.spec\.ts/,
  passWithNoTests: true,
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: 0,
  reporter: [["list"]],
  timeout: 60_000,
  use: { baseURL: `http://127.0.0.1:${PORT}`, reducedMotion: "reduce" },
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"] } },
    { name: "webkit", use: { ...devices["Desktop Safari"] } },
  ],
  webServer: SKIP
    ? undefined
    : {
        command: `pnpm exec vite dev --host 127.0.0.1 --port ${PORT} --strictPort`,
        env: { TAURI_ENV_DEBUG: "true" },
        url: `http://127.0.0.1:${PORT}`,
        reuseExistingServer: !process.env.CI,
        timeout: 120_000,
      },
});
