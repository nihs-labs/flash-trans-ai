// SPEC-036 §4.3: colour maths, halo, applyUserColors, palette.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { BASIC_COLORS, FRAME_COLORS, OVERLAY_BG_COLORS, OVERLAY_PAIRS, OVERLAY_TEXT_COLORS } from "./palette";
import {
  applyUserColors,
  bindUserColors,
  contrastRatio,
  contrastWarning,
  haloFor,
  hexToHsv,
  hsvToHex,
  popoverPlacement,
  normalizeHex,
} from "./user-colors";

const tokens = readFileSync(join(__dirname, "tokens.css"), "utf8");

function token(block: "light" | "dark", name: string): string {
  const css =
    block === "light"
      ? tokens.slice(tokens.indexOf(":root {"), tokens.indexOf(':root[data-theme="dark"]'))
      : tokens.slice(tokens.indexOf(':root[data-theme="dark"]'));
  const m = new RegExp(`${name}:\\s*(#[0-9a-fA-F]{6})`).exec(css);
  if (!m) throw new Error(`${name} not found in ${block}`);
  return m[1].toLowerCase();
}

const settingsWith = (frame: string, bg = "", fg = "") =>
  ({
    appearance: { theme: "system", frame_color: frame },
    overlay: { bg_color: bg, text_color: fg },
  }) as never;

describe("SPEC-036 user colours", () => {
  it("AC-036-57: applyUserColors sets the variables, an empty value removes them", () => {
    const root = document.createElement("div");
    applyUserColors(root, settingsWith("#00b7ff", "#ffffff", "#000000"));
    expect(root.style.getPropertyValue("--frame-color")).toBe("#00b7ff");
    expect(root.style.getPropertyValue("--overlay-bg")).toBe("#ffffff");
    expect(root.style.getPropertyValue("--overlay-fg")).toBe("#000000");
    applyUserColors(root, settingsWith("", "", ""));
    expect(root.style.getPropertyValue("--frame-color")).toBe("");
    expect(root.style.getPropertyValue("--overlay-bg")).toBe("");
    expect(root.style.getPropertyValue("--overlay-fg")).toBe("");
  });

  it("AC-036-60: a chosen colour stays when the theme flips; an empty one follows the theme token", () => {
    const root = document.documentElement;
    applyUserColors(root, settingsWith("", "#ffffff", ""));
    root.dataset.theme = "dark";
    expect(root.style.getPropertyValue("--overlay-bg")).toBe("#ffffff");
    root.dataset.theme = "light";
    expect(root.style.getPropertyValue("--overlay-bg")).toBe("#ffffff");
    applyUserColors(root, settingsWith("", "", ""));
    // No inline value: the `--overlay-bg: var(--ink)` token of tokens.css applies.
    expect(root.style.getPropertyValue("--overlay-bg")).toBe("");
    expect(tokens).toMatch(/--overlay-bg:\s*var\(--ink\)/);
    expect(tokens).toMatch(/--overlay-fg:\s*var\(--on-ink\)/);
    expect(tokens).toMatch(/--frame-color:\s*var\(--amber\)/);
  });

  it("AC-036-61: warns under 4.5:1 with the ratio, stays silent at or above it", () => {
    const rows: [string, string, number, boolean][] = [
      ["#888888", "#777777", 1.3, true],
      ["#ffffff", "#000000", 21, false],
      ["#ffffff", "#777777", 4.5, true], // 4.48: just under
      ["#ffffff", "#808080", 3.9, true], // 3.95
      ["#ffffff", "#767676", 4.5, false], // exactly the AA grey: 4.54
      ["#ffffff", "#757575", 4.6, false], // 4.6
      ["#000000", "#555555", 2.5, true],
    ];
    for (const [bg, fg, ratio, warn] of rows) {
      const note = contrastWarning(bg, fg);
      expect(note !== null, `${bg} / ${fg}`).toBe(warn);
      if (warn) {
        expect(note).toBe(
          `Độ tương phản ${contrastRatio(bg, fg).toFixed(1)}:1 — chữ có thể khó đọc. Nên ≥ 4.5:1`,
        );
        expect(contrastRatio(bg, fg)).toBeCloseTo(ratio, 0);
      }
    }
    expect(contrastWarning("#888888", "#777777")).toContain("1.3:1");
    expect(contrastWarning(null, "#000000")).toBeNull();
  });

  it("AC-036-62: default overlay text on background is at least 4.5:1 in both themes", () => {
    for (const theme of ["light", "dark"] as const) {
      const ink = token(theme, "--ink");
      const onInk = token(theme, "--on-ink");
      expect(contrastRatio(ink, onInk), theme).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("AC-036-63: palette sizes, 7:1 pairs and well-formed codes", () => {
    expect(FRAME_COLORS.length).toBeGreaterThanOrEqual(6);
    expect(OVERLAY_PAIRS.length).toBeGreaterThanOrEqual(4);
    for (const p of OVERLAY_PAIRS) {
      expect(contrastRatio(p.bg, p.fg), p.name).toBeGreaterThanOrEqual(7);
    }
    const all = [
      ...FRAME_COLORS.map((c) => c.value),
      ...OVERLAY_BG_COLORS.map((c) => c.value),
      ...OVERLAY_TEXT_COLORS.map((c) => c.value),
      ...OVERLAY_PAIRS.flatMap((p) => [p.bg, p.fg]),
    ];
    for (const c of all) expect(c).toMatch(/^#[0-9a-f]{6}$/);
    expect(OVERLAY_BG_COLORS.length).toBeGreaterThanOrEqual(6);
    expect(OVERLAY_TEXT_COLORS.length).toBeGreaterThanOrEqual(6);
  });

  it("AC-036-71: haloFor picks black or white, whichever contrasts more (a tie is black)", () => {
    const rows: [string, string][] = [
      ["#f27a1e", "#000000"],
      ["#ff8a2b", "#000000"],
      ["#ffffff", "#000000"],
      ["#000000", "#ffffff"],
      ["#ffd400", "#000000"],
      ["#0b2545", "#ffffff"],
      ["#00b7ff", "#000000"],
    ];
    for (const [color, halo] of rows) expect(haloFor(color), color).toBe(halo);
  });

  it("AC-036-72: applyUserColors sets --frame-halo from the real frame colour", () => {
    const root = document.documentElement;
    applyUserColors(root, settingsWith("#0b2545"));
    expect(root.style.getPropertyValue("--frame-halo")).toBe("#ffffff");
    applyUserColors(root, settingsWith("#ffd400"));
    expect(root.style.getPropertyValue("--frame-halo")).toBe("#000000");
    // Default colour: the theme's --amber is read; the default orange gets a black halo.
    root.style.setProperty("--amber", "#f27a1e");
    applyUserColors(root, settingsWith(""));
    expect(root.style.getPropertyValue("--frame-halo")).toBe("#000000");
    root.style.removeProperty("--amber");
    root.style.removeProperty("--frame-halo");
  });

  it("applyUserColors writes only valid codes", () => {
    const root = document.createElement("div");
    applyUserColors(root, settingsWith("red; background: url(x)", "#FFFFFF", "#12"));
    expect(root.style.getPropertyValue("--frame-color")).toBe("");
    expect(root.style.getPropertyValue("--overlay-bg")).toBe("#ffffff");
    expect(root.style.getPropertyValue("--overlay-fg")).toBe("");
  });

  it("AC-036-72: the halo is recomputed when the OS colour scheme flips", () => {
    let listener: (() => void) | null = null;
    const real = window.matchMedia;
    window.matchMedia = (() => ({
      matches: false,
      addEventListener: (_: string, l: () => void) => (listener = l),
      removeEventListener: () => (listener = null),
    })) as unknown as typeof window.matchMedia;
    const root = document.documentElement;
    try {
      root.style.setProperty("--amber", "#f27a1e");
      const stop = bindUserColors(root, settingsWith(""));
      expect(root.style.getPropertyValue("--frame-halo")).toBe("#000000");
      root.style.setProperty("--amber", "#0b2545"); // the theme token changed
      (listener as (() => void) | null)?.();
      expect(root.style.getPropertyValue("--frame-halo")).toBe("#ffffff");
      stop();
      expect(listener).toBeNull();
    } finally {
      window.matchMedia = real;
      root.style.removeProperty("--amber");
      root.style.removeProperty("--frame-halo");
    }
  });

  it("normalizeHex accepts #rrggbb in any case and nothing else", () => {
    expect(normalizeHex("#FF8800")).toBe("#ff8800");
    for (const bad of ["red", "#fff", "#ff880080", "rgb(1,2,3)", ""]) expect(normalizeHex(bad)).toBeNull();
  });
});

describe("SPEC-036 popover maths", () => {
  it("AC-036-76: hsvToHex(hexToHsv(x)) === x for every palette and basic colour", () => {
    const all = [
      ...FRAME_COLORS,
      ...OVERLAY_BG_COLORS,
      ...OVERLAY_TEXT_COLORS,
      ...BASIC_COLORS,
      ...OVERLAY_PAIRS.flatMap((p) => [
        { name: "bg", value: p.bg },
        { name: "fg", value: p.fg },
      ]),
    ];
    for (const c of all) expect(hsvToHex(hexToHsv(c.value)), c.name).toBe(c.value);
    expect(hexToHsv("#ff0000")).toEqual({ h: 0, s: 100, v: 100 });
    expect(hsvToHex({ h: 360, s: 100, v: 100 })).toBe("#ff0000");
  });

  const vp = (width: number, height: number) => ({ width, height });
  const anchor = (left: number, top: number) => ({ left, top, right: left + 32, bottom: top + 32 });
  const size = { width: 280, height: 380 };

  it("AC-036-78: wide window, room below: 280 px wide, 4 px under the swatch, left edges aligned", () => {
    const p = popoverPlacement(anchor(100, 100), size, vp(900, 600));
    expect(p).toMatchObject({ left: 100, top: 136, width: 280 });
  });

  it("AC-036-78: clamps to 8 px from the right edge", () => {
    const p = popoverPlacement(anchor(880, 100), size, vp(900, 600));
    expect(p.left).toBe(900 - 8 - 280);
  });

  it("AC-036-78: no room below flips above the swatch", () => {
    const p = popoverPlacement(anchor(100, 500), size, vp(900, 600));
    expect(p.top).toBe(500 - 4 - 380);
    expect(p.top).toBeGreaterThanOrEqual(8);
  });

  it("AC-036-78: taller than any room: max-height = room, stays inside the viewport", () => {
    const p = popoverPlacement(anchor(100, 150), { width: 280, height: 600 }, vp(900, 373));
    expect(p.maxHeight).toBe(Math.max(373 - 182 - 4 - 8, 150 - 4 - 8));
    expect(p.top).toBeGreaterThanOrEqual(8);
    expect(p.top + Math.min(600, p.maxHeight)).toBeLessThanOrEqual(373 - 8);
  });

  it("AC-036-78: narrow window (< 640): 100vw - 16 px wide, 8 px from both edges", () => {
    for (const w of [320, 639]) {
      const p = popoverPlacement(anchor(250, 100), size, vp(w, 600));
      expect(p.width).toBe(w - 16);
      expect(p.left).toBe(8);
    }
    expect(popoverPlacement(anchor(100, 100), size, vp(640, 600)).width).toBe(280);
  });
});
