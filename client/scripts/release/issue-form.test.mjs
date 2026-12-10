import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const here = dirname(fileURLToPath(import.meta.url));
const yml = readFileSync(join(here, "public-workflows/bug_report.yml"), "utf8");
const fields = JSON.parse(readFileSync(join(here, "../../src/lib/report/issue-fields.json"), "utf8"));

describe("issue form", () => {
  it("AC-056-66: form ids equal the ids the app fills, logs has render text, privacy reminder present", () => {
    const ids = [...yml.matchAll(/^\s+id:\s*(\S+)/gm)].map((m) => m[1]).sort();
    expect(ids).toEqual([...fields.fields].sort());
    expect(yml).toMatch(/id: logs[\s\S]*render: text/);
    expect(yml).toMatch(/do not paste screenshots/i);
  });
});
