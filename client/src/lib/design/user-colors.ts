// User-chosen colours (SPEC-036 §4.3): contrast maths, halo colour and the
// function that writes the CSS variables of a window.
import type { Settings } from "../settings.svelte";
import { BP } from "./breakpoints";
import { t } from "../i18n/index.svelte";

const HEX = /^#[0-9a-f]{6}$/;

export const colorError = () => t("user_colors.the_color_code_must_look");
export const MIN_CONTRAST = 4.5;

/** `#rrggbb` (any case) or null. */
export function normalizeHex(value: string): string | null {
  const v = value.trim().toLowerCase();
  return HEX.test(v) ? v : null;
}

function channel(v: number): number {
  const s = v / 255;
  return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

/** WCAG 2.x relative luminance of `#rrggbb`. */
export function luminance(hex: string): number {
  const n = parseInt(hex.slice(1), 16);
  return 0.2126 * channel((n >> 16) & 255) + 0.7152 * channel((n >> 8) & 255) + 0.0722 * channel(n & 255);
}

/** WCAG 2.x contrast ratio of two opaque `#rrggbb` colours (1..21). */
export function contrastRatio(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

const BLACK = "#000000";
const WHITE = "#ffffff";

/** Black or white, whichever contrasts more with `color`; a tie gives black (AC-036-71). */
export function haloFor(color: string): string {
  return contrastRatio(color, WHITE) > contrastRatio(color, BLACK) ? WHITE : BLACK;
}

type ColorSettings = Pick<Settings, "appearance" | "overlay">;

/** Only a valid `#rrggbb` is written; anything else removes the property (no CSS injection). */
function setOrRemove(root: HTMLElement, name: string, value: string) {
  const hex = normalizeHex(value);
  if (hex) root.style.setProperty(name, hex);
  else root.style.removeProperty(name);
}

/**
 * Writes the user's colours onto `root` (AC-036-57). An empty value removes the
 * property, so the token of the current theme applies again. `--frame-halo` is
 * always set from the colour the frame really has (AC-036-72).
 */
export function applyUserColors(root: HTMLElement, s: Partial<ColorSettings> | null | undefined) {
  const frame = s?.appearance?.frame_color ?? "";
  setOrRemove(root, "--frame-color", frame);
  setOrRemove(root, "--overlay-bg", s?.overlay?.bg_color ?? "");
  setOrRemove(root, "--overlay-fg", s?.overlay?.text_color ?? "");
  let actual = normalizeHex(frame);
  if (!actual && typeof getComputedStyle === "function") {
    actual = normalizeHex(getComputedStyle(root).getPropertyValue("--amber"));
  }
  root.style.setProperty("--frame-halo", haloFor(actual ?? BLACK));
}

/**
 * `applyUserColors`, again whenever the OS colour scheme flips: with the default
 * frame colour the halo follows the theme's `--amber` (AC-036-72). Returns the cleanup.
 */
export function bindUserColors(root: HTMLElement, s: Partial<ColorSettings> | null | undefined): () => void {
  applyUserColors(root, s);
  if (typeof matchMedia !== "function") return () => {};
  const media = matchMedia("(prefers-color-scheme: dark)");
  const again = () => applyUserColors(root, s);
  media.addEventListener?.("change", again);
  return () => media.removeEventListener?.("change", again);
}

export interface Hsv {
  /** Degrees 0..360. */
  h: number;
  /** Percent 0..100. */
  s: number;
  /** Percent 0..100. */
  v: number;
}

/** `#rrggbb` to HSV (unrounded, so `hsvToHex(hexToHsv(x)) === x`). */
export function hexToHsv(hex: string): Hsv {
  const n = parseInt(hex.slice(1), 16);
  const r = ((n >> 16) & 255) / 255;
  const g = ((n >> 8) & 255) / 255;
  const b = (n & 255) / 255;
  const max = Math.max(r, g, b);
  const d = max - Math.min(r, g, b);
  let h = 0;
  if (d !== 0) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h *= 60;
    if (h < 0) h += 360;
  }
  return { h, s: max === 0 ? 0 : (d / max) * 100, v: max * 100 };
}

/** HSV to `#rrggbb` lower case; inputs are clamped. */
export function hsvToHex({ h, s, v }: Hsv): string {
  const hh = Math.min(360, Math.max(0, h));
  const ss = Math.min(100, Math.max(0, s)) / 100;
  const vv = Math.min(100, Math.max(0, v)) / 100;
  const f = (n: number) => {
    const k = (n + hh / 60) % 6;
    return vv - vv * ss * Math.max(0, Math.min(k, 4 - k, 1));
  };
  const to = (x: number) =>
    Math.round(x * 255)
      .toString(16)
      .padStart(2, "0");
  return `#${to(f(5))}${to(f(3))}${to(f(1))}`;
}

export interface Rect {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Placement {
  left: number;
  top: number;
  width: number;
  /** Room on the chosen side; the popover scrolls inside when it is taller. */
  maxHeight: number;
}

export const POPOVER_WIDTH = 280;
const GAP = 4;
const MARGIN = 8;

/**
 * Where the colour popover goes (AC-036-78): under the swatch, left edges aligned,
 * flipped above when there is no room below; full width (less 8 px each side) in
 * the narrow tier.
 */
export function popoverPlacement(
  anchor: Rect,
  size: { width: number; height: number },
  viewport: { width: number; height: number },
): Placement {
  const narrow = viewport.width < BP.medium;
  const width = narrow ? viewport.width - 2 * MARGIN : Math.min(POPOVER_WIDTH, viewport.width - 2 * MARGIN);
  const left = Math.max(MARGIN, Math.min(anchor.left, viewport.width - MARGIN - width));
  const below = viewport.height - anchor.bottom - GAP - MARGIN;
  const above = anchor.top - GAP - MARGIN;
  const useBelow = size.height <= below || (size.height > above && below >= above);
  const room = Math.max(0, useBelow ? below : above);
  const height = Math.min(size.height, room);
  const top = useBelow ? anchor.bottom + GAP : anchor.top - GAP - height;
  return { left, top, width, maxHeight: room };
}

/** `--name` of the current theme as a code (the default colour of a setting), or `fallback`. */
export function tokenHex(name: string, fallback = "#000000"): string {
  if (typeof getComputedStyle !== "function" || typeof document === "undefined") return fallback;
  return normalizeHex(getComputedStyle(document.documentElement).getPropertyValue(name)) ?? fallback;
}

/**
 * "Độ tương phản 1.3:1 — chữ có thể khó đọc. Nên ≥ 4.5:1" when the text colour
 * is hard to read on the background (AC-036-61); null when fine or unknown.
 */
export function contrastWarning(bg: string | null, fg: string | null): string | null {
  if (!bg || !fg) return null;
  const ratio = contrastRatio(bg, fg);
  if (ratio >= MIN_CONTRAST) return null;
  return t("user_colors.contrast_1_the_text_may", { v: ratio.toFixed(1), MIN_CONTRAST });
}
