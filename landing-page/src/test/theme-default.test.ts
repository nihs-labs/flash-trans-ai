// SPEC-016 amendment 2026-12-09: light by default, light demo stage, contrast in both modes.
import { readFileSync, readdirSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { darkTokens, lightTokens } from "../lib/theme";
import { ROOT, distFiles, readDist } from "./dist";

const app = readFileSync(`${ROOT}src/shared/tokens.css`, "utf8");
const web = readFileSync(`${ROOT}src/styles/web-tokens.css`, "utf8");
const light = { ...lightTokens(app), ...lightTokens(web) };
const dark = { ...light, ...darkTokens(app), ...darkTokens(web) };

type Rgba = [number, number, number, number];
function parse(v: string): Rgba {
  const hex = v.match(/^#([0-9a-f]{6})$/i);
  if (hex) {
    const n = parseInt(hex[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255, 1];
  }
  const m = v.match(/^rgb\(\s*(\d+)\s+(\d+)\s+(\d+)\s*(?:\/\s*([\d.]+)%)?\s*\)$/);
  if (!m) throw new Error(`cannot parse colour ${v}`);
  return [Number(m[1]), Number(m[2]), Number(m[3]), m[4] === undefined ? 1 : Number(m[4]) / 100];
}
const over = (top: Rgba, bottom: Rgba): Rgba => [
  ...([0, 1, 2].map((i) => top[i] * top[3] + bottom[i] * (1 - top[3])) as [number, number, number]),
  1,
];
const lum = ([r, g, b]: Rgba) => {
  const f = (c: number) => ((c /= 255) <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
};
const ratio = (a: Rgba, b: Rgba) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

function pairs(): [string, string, string][] {
  const rows: [string, string, string][] = [
    ["--kbd-ink/--kbd-bg", "--kbd-ink", "--kbd-bg"],
    ["--doc-ink/--doc-hl", "--doc-ink", "--doc-hl"],
    ["--ink/--surface", "--ink", "--surface"],
    ["--amber-ink/--amber-soft", "--amber-ink", "--amber-soft"],
    ["--ink/--paper", "--ink", "--paper"],
    ["--ink-2/--paper", "--ink-2", "--paper"],
    ["--ink-2/--surface", "--ink-2", "--surface"],
    ["--glow-text/--paper", "--glow-text", "--paper"],
    ["--on-amber/--amber", "--on-amber", "--amber"],
    ["--doc-muted/--doc-bar", "--doc-muted", "--doc-bar"],
  ];
  return rows;
}

describe("SPEC-016 amendment 2026-12-09: light by default", () => {
  it("AC-016-27: no prefers-color-scheme in dist/ or in page scripts", () => {
    for (const f of distFiles().filter((p) => /\.(html|css|js)$/.test(p)))
      expect(readDist(f), f).not.toContain("prefers-color-scheme");
    expect(readFileSync(`${ROOT}src/scripts/site.ts`, "utf8")).not.toContain("prefers-color-scheme");
    for (const f of readdirSync(`${ROOT}src/scripts`).filter((p) => p.endsWith(".ts")))
      expect(readFileSync(`${ROOT}src/scripts/${f}`, "utf8"), f).not.toMatch(
        /matchMedia\(\s*["'`]\(prefers-color/,
      );
  });

  it("AC-016-27: color-scheme is `only light` on the meta tag, :root and :root[data-theme=light]", () => {
    const html = readDist("index.html");
    expect(html).toContain('<meta name="color-scheme" content="only light"');
    expect(html).toMatch(/:root \{ color-scheme: only light; \}/);
    expect(html).toMatch(/:root\[data-theme="light"\] \{ color-scheme: only light; \}/);
    expect(html).toMatch(/:root\[data-theme="dark"\] \{ color-scheme: dark; \}/);
  });

  it("AC-016-27: every built page (404 included) declares the `only light` meta tag", () => {
    const pages = distFiles().filter((f) => f.endsWith(".html"));
    expect(pages.length).toBeGreaterThan(0);
    const missing = pages.filter(
      (f) => !readDist(f).includes('<meta name="color-scheme" content="only light"'),
    );
    expect(missing).toEqual([]);
  });

  it("AC-016-47: light stage tokens --scene-1..4 have WCAG luminance in [0.70, 0.85]", () => {
    for (const k of ["--scene-1", "--scene-2", "--scene-3", "--scene-4"]) {
      const l = lum(parse(light[k]));
      expect(l, k).toBeGreaterThanOrEqual(0.7);
      expect(l, k).toBeLessThanOrEqual(0.85);
    }
  });

  it("AC-016-47: dark stage keeps the old navy values", () => {
    expect([dark["--scene-1"], dark["--scene-2"], dark["--scene-3"], dark["--scene-4"]]).toEqual([
      "#1b2b4a",
      "#31476e",
      "#3b4f78",
      "#2a3350",
    ]);
  });

  for (const [mode, t] of [
    ["light", light],
    ["dark", dark],
  ] as const) {
    it(`AC-016-47: every demo text/background pair has contrast >= 4.5 (${mode})`, () => {
      for (const [name, fg, bg] of pairs()) {
        expect(ratio(parse(t[fg]), parse(t[bg])), `${name} ${mode}`).toBeGreaterThanOrEqual(4.5);
      }
      const lightest = ["--doc-bg", "--scene-1", "--scene-2", "--scene-3", "--scene-4"]
        .map((k) => parse(t[k]))
        .sort((a, b) => lum(b) - lum(a))[0];
      const fres = over(parse(t["--fres-bg"]), lightest);
      for (const k of ["--fres-ink", "--fres-label", "--fres-ai"])
        expect(ratio(parse(t[k]), fres), `${k}/--fres-bg ${mode}`).toBeGreaterThanOrEqual(4.5);
    });
  }
});
