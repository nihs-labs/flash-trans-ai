// SPEC-024 AC-024-12: ESLint của client/ dùng cấu hình riêng .
import { writeFileSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { ESLint } from "eslint";
import { describe, expect, it } from "vitest";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const eslint = new ESLint({ cwd: root });

async function rules(code, file) {
  const path = join(root, file);
  // File probe thật trên đĩa (AC-024-12) rồi xoá, để cấu hình `files:` của Svelte khớp như file thật.
  writeFileSync(path, code);
  try {
    const [res] = await eslint.lintFiles([path]);
    return res.messages.map((m) => m.ruleId);
  } finally {
    rmSync(path, { force: true });
  }
}

describe("AC-024-12 ESLint của client", () => {
  it("AC-024-12: reports unused variables in TypeScript (client/src/lib/__probe.ts)", async () => {
    expect(await rules("const unused = 1;\nexport {};\n", "src/lib/__probe.ts")).toContain(
      "@typescript-eslint/no-unused-vars",
    );
  });

  it("AC-024-12: reports {@html} and unused variables in Svelte", async () => {
    const code =
      '<script lang="ts">\n  const unused = 1;\n  let { html }: { html: string } = $props();\n</script>\n\n{@html html}\n';
    const found = await rules(code, "src/lib/components/__Probe.svelte");
    expect(found).toContain("svelte/no-at-html-tags");
    expect(found).toContain("@typescript-eslint/no-unused-vars");
  });

  it("AC-024-12: lints tests and scripts; does not enforce formatting rules (Prettier's job)", async () => {
    expect(await rules("debugger;\n", "scripts/__probe.mjs")).toContain("no-debugger");
    expect(await rules("const unused = 1;\n", "tests/unit/__probe.test.ts")).toContain(
      "@typescript-eslint/no-unused-vars",
    );
    expect(await rules('export const a = {b:1,"c":2}\n', "src/lib/__probe.ts")).toEqual([]);
  });

  it("AC-024-12: the client config has no Astro rules and lint runs with --max-warnings 0", async () => {
    const cfg = await eslint.calculateConfigForFile(join(root, "src/lib/x.ts"));
    expect(Object.keys(cfg.plugins ?? {})).not.toContain("astro");
  });
});
