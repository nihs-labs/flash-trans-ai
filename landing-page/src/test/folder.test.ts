// SPEC-024: landing-page là project độc lập — lệnh, ESLint riêng, build public không lộ trang admin.
import { readFileSync, existsSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { ESLint } from "eslint";
import { ROOT, distFiles, readDist } from "./dist";

const pkg = JSON.parse(readFileSync(`${ROOT}package.json`, "utf8")) as { scripts: Record<string, string> };

describe("landing-page scripts and lint", () => {
  it("AC-024-49: package.json has dev, build, preview, lint, format, test and test:all (build → lint → test)", () => {
    for (const k of ["dev", "build", "preview", "lint", "format", "test", "test:all"]) {
      expect(pkg.scripts, k).toHaveProperty(k);
    }
    expect(pkg.scripts["test:all"].split("&&").map((s) => s.trim())).toEqual([
      "pnpm build",
      "pnpm lint",
      "pnpm test",
    ]);
  });

  it("AC-024-13: ESLint reports unused variables in an Astro probe file", async () => {
    const eslint = new ESLint({ cwd: ROOT });
    const [res] = await eslint.lintText("---\nconst unused = 1;\n---\n<p>x</p>\n", {
      filePath: `${ROOT}src/pages/__probe.astro`,
    });
    expect(res.messages.map((m) => m.ruleId)).toContain("@typescript-eslint/no-unused-vars");
  });
});

describe("admin placeholder", () => {
  it("AC-024-38: the public build has no dist/admin/ and no link to /admin or /v1/admin/", () => {
    expect(distFiles().filter((f) => f.startsWith("admin/") || f.includes("/admin/"))).toEqual([]);
    expect(existsSync(`${ROOT}dist/admin`)).toBe(false);
    for (const f of distFiles().filter((x) => x.endsWith(".html"))) {
      const html = readDist(f);
      expect(html, f).not.toMatch(/href=["'][^"']*\/admin(\/|["'#?])/i);
      expect(html, f).not.toContain("/v1/admin/");
    }
  });
});
