// Pure selection geometry for the selector overlay (SPEC-001 AC-01..03).
import type { LogicalRect } from "$lib/region-api";

export interface Point {
  x: number;
  y: number;
}

export const MIN_SELECTION = 16;

/** Rectangle spanned by a drag from `a` to `b`, in any direction (AC-001-01). */
export function normalizeRect(a: Point, b: Point): LogicalRect {
  return {
    x: Math.min(a.x, b.x),
    y: Math.min(a.y, b.y),
    width: Math.abs(b.x - a.x),
    height: Math.abs(b.y - a.y),
  };
}

/** Clips a rectangle to the monitor (window) bounds (AC-001-03). */
export function clampRect(r: LogicalRect, width: number, height: number): LogicalRect {
  const x = Math.max(0, Math.min(r.x, width));
  const y = Math.max(0, Math.min(r.y, height));
  const right = Math.max(0, Math.min(r.x + r.width, width));
  const bottom = Math.max(0, Math.min(r.y + r.height, height));
  return { x, y, width: right - x, height: bottom - y };
}

/** Too small to be intentional — treated as a stray click (AC-001-02). */
export function isTooSmall(r: LogicalRect, min = MIN_SELECTION): boolean {
  return r.width < min || r.height < min;
}

/** Physical pixel size shown while dragging (AC-001-08). */
export function physicalSize(r: LogicalRect, scale: number): { width: number; height: number } {
  return { width: Math.round(r.width * scale), height: Math.round(r.height * scale) };
}

// ---------------------------------------------------------------- adjusting (AC-001-16..21)

export type Handle = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";
export type Hit = Handle | "move" | "outside";
export interface Bounds {
  width: number;
  height: number;
}
export interface Size {
  width: number;
  height: number;
}

/** Half of the 12×12 px mouse target around a handle (AC-001-16). */
export const HANDLE_REACH = 6;
/** Drawn size of a handle, logical px (AC-001-22). */
export const HANDLE_SIZE = 8;
export const HANDLES: readonly Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

/** Centre of a handle on the rectangle. */
export function handlePoint(r: LogicalRect, h: Handle): Point {
  const x = h.includes("w") ? r.x : h.includes("e") ? r.x + r.width : r.x + r.width / 2;
  const y = h.includes("n") ? r.y : h.includes("s") ? r.y + r.height : r.y + r.height / 2;
  return { x, y };
}

/**
 * What lies under `p`: a handle (within `reach` px on both axes of its centre —
 * the nearest wins, corners first on a tie), the inside of the rectangle
 * (`move`), or nothing (`outside`) (AC-001-16).
 */
export function hitTest(r: LogicalRect, p: Point, reach = HANDLE_REACH): Hit {
  let best: Handle | null = null;
  let bestDist = Infinity;
  // Corners come first so they win ties on a very small rectangle.
  for (const h of ["nw", "ne", "se", "sw", "n", "s", "w", "e"] as const) {
    const c = handlePoint(r, h);
    const dx = Math.abs(p.x - c.x);
    const dy = Math.abs(p.y - c.y);
    if (dx <= reach && dy <= reach && dx + dy < bestDist) {
      best = h;
      bestDist = dx + dy;
    }
  }
  if (best) return best;
  const inside = p.x >= r.x && p.x <= r.x + r.width && p.y >= r.y && p.y <= r.y + r.height;
  return inside ? "move" : "outside";
}

const CURSORS: Record<Hit, string> = {
  nw: "nwse-resize",
  se: "nwse-resize",
  ne: "nesw-resize",
  sw: "nesw-resize",
  n: "ns-resize",
  s: "ns-resize",
  e: "ew-resize",
  w: "ew-resize",
  move: "move",
  outside: "crosshair",
};

/** CSS cursor for a hit-test result (AC-001-16). */
export function cursorFor(hit: Hit): string {
  return CURSORS[hit];
}

/**
 * Drags `handle` by (dx, dy). Only the edges the handle touches move; they stop
 * at `min` from the opposite edge (no flipping, Q6) and at the screen edge
 * (AC-001-17..19).
 */
export function resizeRect(
  r: LogicalRect,
  handle: Handle,
  dx: number,
  dy: number,
  bounds: Bounds,
  min = MIN_SELECTION,
): LogicalRect {
  let left = r.x;
  let top = r.y;
  let right = r.x + r.width;
  let bottom = r.y + r.height;
  if (handle.includes("w")) left = Math.max(0, Math.min(left + dx, right - min));
  if (handle.includes("e")) right = Math.min(bounds.width, Math.max(right + dx, left + min));
  if (handle.includes("n")) top = Math.max(0, Math.min(top + dy, bottom - min));
  if (handle.includes("s")) bottom = Math.min(bounds.height, Math.max(bottom + dy, top + min));
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** Moves the rectangle; its size is kept and it never leaves the screen (AC-001-20). */
export function moveRect(r: LogicalRect, dx: number, dy: number, bounds: Bounds): LogicalRect {
  const x = Math.max(0, Math.min(r.x + dx, bounds.width - r.width));
  const y = Math.max(0, Math.min(r.y + dy, bounds.height - r.height));
  return { x, y, width: r.width, height: r.height };
}

/** Arrow key step: 1 px logical, 10 with Shift (AC-001-21). */
export function arrowDelta(key: string, shift: boolean): Point | null {
  const step = shift ? 10 : 1;
  switch (key) {
    case "ArrowLeft":
      return { x: -step, y: 0 };
    case "ArrowRight":
      return { x: step, y: 0 };
    case "ArrowUp":
      return { x: 0, y: -step };
    case "ArrowDown":
      return { x: 0, y: step };
    default:
      return null;
  }
}

/** Whole-edge margin the ✓ / ✕ bar keeps from the screen edge (AC-001-27). */
export const CHROME_MARGIN = 8;
const CHROME_GAP = 8;

function intersects(a: Point & Size, b: Point & Size): boolean {
  return a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
}

function fits(p: Point, size: Size, bounds: Bounds, margin: number): boolean {
  return (
    p.x >= margin &&
    p.y >= margin &&
    p.x + size.width <= bounds.width - margin &&
    p.y + size.height <= bounds.height - margin
  );
}

export interface ChromeLayout {
  /** Top-left of the ✓ / ✕ bar. */
  bar: Point;
  /** Top-left of the "W × H" label. */
  label: Point;
}

/**
 * Where the ✓ / ✕ bar and the size label go while adjusting (AC-001-27).
 * The bar sits below the region, right-aligned; with no room it flips above,
 * then goes inside at the bottom-right corner. It always stays `CHROME_MARGIN`
 * from the screen edge and never covers the label, which takes the first free
 * spot among below-left, above-left and inside top-left.
 */
export function adjustChromeLayout(r: LogicalRect, bar: Size, label: Size, bounds: Bounds): ChromeLayout {
  const clampX = (x: number) =>
    Math.max(CHROME_MARGIN, Math.min(x, bounds.width - CHROME_MARGIN - bar.width));
  const right = r.x + r.width;
  const bottom = r.y + r.height;
  const barX = clampX(right - bar.width);
  const below = { x: barX, y: bottom + CHROME_GAP };
  const above = { x: barX, y: r.y - CHROME_GAP - bar.height };
  const inside = { x: clampX(right - bar.width - CHROME_GAP), y: bottom - bar.height - CHROME_GAP };
  const barPos = [below, above].find((p) => fits(p, bar, bounds, CHROME_MARGIN)) ??
    // Last resort: inside the region; still kept on screen.
    {
      x: inside.x,
      y: Math.max(CHROME_MARGIN, Math.min(inside.y, bounds.height - CHROME_MARGIN - bar.height)),
    };
  const barBox = { ...barPos, ...bar };
  const labels: Point[] = [
    { x: r.x, y: bottom + CHROME_GAP },
    { x: r.x, y: r.y - CHROME_GAP - label.height },
    { x: r.x + CHROME_GAP, y: r.y + CHROME_GAP },
  ];
  const labelPos =
    labels.find((p) => fits(p, label, bounds, 0) && !intersects({ ...p, ...label }, barBox)) ??
    labels.find((p) => !intersects({ ...p, ...label }, barBox)) ??
    labels[2];
  return { bar: barPos, label: labelPos };
}

/** Label spot while dragging out a new region (no bar yet). */
export function labelPlacement(r: LogicalRect, label: Size, bounds: Bounds): Point {
  const spots: Point[] = [
    { x: r.x, y: r.y + r.height + CHROME_GAP },
    { x: r.x, y: r.y - CHROME_GAP - label.height },
    { x: r.x + CHROME_GAP, y: r.y + CHROME_GAP },
  ];
  return spots.find((p) => fits(p, label, bounds, 0)) ?? spots[2];
}
