// Demo lines — the second source line of the scroll demo must stay inside its highlight and the selection frame.
// The frame is measured from `.dline` (scripts/demo.ts), so `.dline` has to be as wide as the longer of its two lines.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { ROOT } from "./dist";

const css = readFileSync(`${ROOT}src/styles/demo.css`, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

/** Declarations of every rule whose selector list contains `selector` exactly. */
function rules(selector: string): string[] {
  const out: string[] = [];
  for (const m of css.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const sels = m[1].split(",").map((s) => s.trim());
    if (sels.includes(selector)) out.push(m[2]);
  }
  return out;
}

describe("Demo lines: demo source lines", () => {
  it("Demo lines: both lines share one grid cell of .dline, so the box fits the longer line", () => {
    expect(rules(".dline").join(";")).toMatch(/display:\s*grid/);
    const displays = rules(".dline").flatMap((r) => [...r.matchAll(/display:\s*([\w-]+)/g)].map((m) => m[1]));
    expect(displays.at(-1)).toBe("grid");
    expect(rules(".dline .line1").join(";")).toMatch(/grid-area:\s*1\s*\/\s*1/);
    expect(rules(".dline .line2").join(";")).toMatch(/grid-area:\s*1\s*\/\s*1/);
  });

  it("Demo lines: no source line is taken out of the flow (absolute lines are not measured)", () => {
    for (const sel of [".dline .line1", ".dline .line2"]) {
      expect(rules(sel).join(";")).not.toMatch(/position:\s*(absolute|fixed)/);
    }
  });
});
