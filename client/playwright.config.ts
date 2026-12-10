// SPEC-028: layout tests in real browsers on `vite preview` of the production build (run `pnpm build` first).
import { defineConfig, devices } from "@playwright/test";

const PORT = 4173;
// CI runs the browsers on Linux only (SPEC-028 §7): other OS jobs set FLASHTRANS_SKIP_LAYOUT=1.
const SKIP = process.env.FLASHTRANS_SKIP_LAYOUT === "1";

export default defineConfig({
  testDir: "tests/e2e",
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
        command: `pnpm exec vite preview --host 127.0.0.1 --port ${PORT} --strictPort`,
        url: `http://127.0.0.1:${PORT}`,
        reuseExistingServer: !process.env.CI,
        timeout: 60_000,
      },
});
