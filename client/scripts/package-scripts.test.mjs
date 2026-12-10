// SPEC-024 AC-024-47/48: lệnh của client/ ().
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const pkg = JSON.parse(
  readFileSync(join(dirname(fileURLToPath(import.meta.url)), "..", "package.json"), "utf8"),
);
const s = pkg.scripts;

describe("client/package.json scripts", () => {
  it("AC-024-47: has the documented scripts", () => {
    for (const k of [
      "dev",
      "tauri",
      "build",
      "check",
      "lint",
      "format",
      "test",
      "test:rust",
      "eval",
      "eval:check",
      "release:check",
      "test:all",
    ])
      expect(s, k).toHaveProperty(k);
    expect(s.dev).toMatch(/vite/);
    expect(s["test:rust"]).toBe("cargo test --workspace --features flashtrans-ai/test-probe");
  });

  it("AC-024-48: test:all runs build → lint → Vitest → test:layout (SPEC-028) → test:rust → eval:check, chained with &&", () => {
    const steps = s["test:all"].split("&&").map((x) => x.trim());
    expect(steps).toEqual([
      "pnpm build",
      "pnpm lint",
      "pnpm test",
      "pnpm test:layout",
      "pnpm test:rust",
      "pnpm eval:check",
    ]);
    // lint = Prettier, ESLint, svelte-check, cargo fmt --check, clippy -D warnings
    const lint = [s.lint, s["lint:web"], s["lint:rust"]].join(" ");
    for (const part of [
      "prettier --check",
      "eslint . --max-warnings 0",
      "pnpm check",
      "cargo fmt --all --check",
      "clippy --workspace --all-targets --features flashtrans-ai/test-probe -- -D warnings",
    ])
      expect(lint, part).toContain(part);
    expect(s.test).toMatch(/vitest run/);
  });
});
