// Section backgrounds — sections below the hero get their own background layers (tinted bands, soft glows, dot grid)
// so the page does not read as one flat colour; text on the bands keeps WCAG AA contrast in both modes.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { darkTokens, lightTokens } from "../lib/theme";
import { ROOT } from "./dist";

const app = readFileSync(`${ROOT}src/shared/tokens.css`, "utf8");
const web = readFileSync(`${ROOT}src/styles/web-tokens.css`, "utf8");
const light = { ...lightTokens(app), ...lightTokens(web) };
const dark = { ...light, ...darkTokens(app), ...darkTokens(web) };
const css = readFileSync(`${ROOT}src/styles/global.css`, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

const rgb = (v: string): [number, number, number] => {
  const m = v.match(/^#([0-9a-f]{6})$/i);
  if (!m) throw new Error(`expected an opaque hex colour, got ${v}`);
  const n = parseInt(m[1], 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
};
const lum = (v: string) => {
  const f = (c: number) => ((c /= 255) <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  const [r, g, b] = rgb(v);
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
};
const ratio = (a: string, b: string) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

/** Declarations of every rule whose selector list contains `selector` (commas inside :is() kept). */
function rules(selector: string): string {
  const norm = (x: string) => x.replace(/\s+/g, " ").trim();
  const split = (list: string) => {
    const out: string[] = [];
    let depth = 0;
    let cur = "";
    for (const ch of list) {
      if (ch === "(") depth++;
      if (ch === ")") depth--;
      if (ch === "," && depth === 0) {
        out.push(norm(cur));
        cur = "";
      } else cur += ch;
    }
    return [...out, norm(cur)];
  };
  const out: string[] = [];
  for (const m of css.matchAll(/([^{}]+)\{([^{}]*)\}/g))
    if (split(m[1]).includes(norm(selector))) out.push(m[2]);
  return out.join(";");
}

const TOKENS = ["--band", "--band-edge", "--sec-glow", "--sec-glow-2", "--dot", "--card-sheen"];

describe("Section backgrounds: section backgrounds", () => {
  it("Section backgrounds: background tokens are declared for light and overridden for dark", () => {
    for (const t of TOKENS) {
      expect(lightTokens(web)[t], `light ${t}`).toBeTruthy();
      expect(darkTokens(web)[t], `dark ${t}`).toBeTruthy();
      expect(darkTokens(web)[t], `dark ${t} differs`).not.toBe(lightTokens(web)[t]);
    }
  });

  it("Section backgrounds: text on the band, and on the band under the peak glow, keeps contrast >= 4.5", () => {
    for (const [mode, t] of [
      ["light", light],
      ["dark", dark],
    ] as const) {
      const band = rgb(t["--band"]);
      const glow = t["--sec-glow"].match(/^rgb\((\d+) (\d+) (\d+) \/ ([\d.]+)%\)$/);
      expect(glow, `${mode} --sec-glow is rgb(r g b / a%)`).toBeTruthy();
      const a = Number(glow![4]) / 100;
      const lit = band.map((c, i) => Math.round(Number(glow![i + 1]) * a + c * (1 - a)));
      const litHex = "#" + lit.map((c) => c.toString(16).padStart(2, "0")).join("");
      for (const ink of ["--ink", "--ink-2", "--glow-text"]) {
        expect(ratio(t[ink], t["--band"]), `${mode} ${ink}/--band`).toBeGreaterThanOrEqual(4.5);
        if (ink !== "--glow-text")
          expect(ratio(t[ink], litHex), `${mode} ${ink}/--band+glow`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("Section backgrounds: decorations are scoped to the five home-page sections (other pages and cards unchanged)", () => {
    expect(css).not.toMatch(/section\.block::(before|after)/);
    expect(rules(".card")).not.toMatch(/--card-sheen/);
    const scoped = [
      ...css.matchAll(/([^{}]+)\{[^{}]*var\(--(sec-glow|sec-glow-2|dot|band|card-sheen)\)/g),
    ].map((m) => m[1]);
    expect(scoped.length).toBeGreaterThan(0);
    for (const sel of scoped) expect(sel, sel.trim()).toMatch(/#(how|features|who|compare|faq)\b/);
  });

  it("Section backgrounds: every section below the hero has its own decoration layer", () => {
    const all = "#how, #features, #who, #compare, #faq";
    expect(rules(`:is(${all})::before`)).toMatch(/radial-gradient\([^;]*var\(--sec-glow\)/);
    expect(rules(":is(#how, #who, #faq)::after")).toMatch(/var\(--dot\)/);
    expect(rules(":is(#features, #compare)")).toMatch(/var\(--band\)/);
    expect(rules(`:is(${all}) .card`)).toMatch(/var\(--card-sheen\)/);
  });

  it("Section backgrounds: decorations sit behind content, ignore the pointer and never animate", () => {
    const all = "#how, #features, #who, #compare, #faq";
    const deco = rules(`:is(${all})::before`);
    expect(deco).toMatch(/z-index:\s*-1/);
    expect(deco).toMatch(/pointer-events:\s*none/);
    expect(rules(`:is(${all})`)).toMatch(/isolation:\s*isolate/);
    expect(css).not.toMatch(
      /#(how|features|who|compare|faq)[^{}]*::(before|after)[^{}]*\{[^{}]*(animation|transition)/,
    );
  });
});
