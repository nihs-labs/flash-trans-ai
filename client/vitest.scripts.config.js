// Test của script Node trong client/scripts (release, eval) — chạy môi trường node, không cần happy-dom.
import { defineConfig } from "vitest/config";

export default defineConfig({
  test: { environment: "node", include: ["scripts/**/*.test.mjs"] },
});
