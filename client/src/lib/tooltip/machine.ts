// Pure state machine of the self-drawn tooltip on the owner pages (SPEC-001 AC-001-75..79, 85, 86).
// Rust reports where the pointer is (`tooltip://pointer`), the page finds the element with a
// `title` under it and decides here when to show / hide. No DOM, no timers: the caller feeds
// events with the time and runs the returned action.

/** The pointer must rest this long on an element before its tooltip shows (Q20). */
export const TOOLTIP_DELAY_MS = 500;

export interface TipRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** The element with a non-empty `title` under the pointer. `id` identifies the element. */
export interface TipHit {
  id: number;
  text: string;
  anchor: TipRect;
}

export interface TipState {
  phase: "idle" | "waiting" | "shown";
  hit: TipHit | null;
  /** When the pointer started to rest on `hit` (ms). */
  since: number;
  /** After a `pointerdown`: no tooltip for this element until the pointer has been elsewhere (AC-001-86). */
  suppressed: number | null;
}

export type TipEvent =
  | { type: "pointer"; hit: TipHit | null }
  | { type: "leave" }
  | { type: "pointerdown" }
  | { type: "titleChanged"; hit: TipHit | null }
  | { type: "tick" };

export type TipAction = { type: "show"; text: string; anchor: TipRect } | { type: "hide" } | { type: "none" };

export const initialTipState: TipState = { phase: "idle", hit: null, since: 0, suppressed: null };

const NONE: TipAction = { type: "none" };
const HIDE: TipAction = { type: "hide" };

const sameAnchor = (a: TipRect, b: TipRect) =>
  a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;

function show(hit: TipHit): TipAction {
  return { type: "show", text: hit.text, anchor: hit.anchor };
}

export function tooltipMachine(
  state: TipState,
  event: TipEvent,
  nowMs: number,
): { state: TipState; action: TipAction } {
  switch (event.type) {
    case "leave":
      return gone(state, false);
    case "pointerdown":
      // Hide in the same handler; the pressed element stays quiet until the pointer moves on.
      return state.phase === "idle"
        ? { state, action: NONE }
        : { state: { ...initialTipState, suppressed: state.hit?.id ?? null }, action: HIDE };
    case "tick":
      if (state.phase === "waiting" && state.hit && nowMs - state.since >= TOOLTIP_DELAY_MS) {
        return { state: { ...state, phase: "shown" }, action: show(state.hit) };
      }
      return { state, action: NONE };
    case "titleChanged":
      if (state.phase === "idle") return { state, action: NONE };
      return onPointer(state, event.hit, nowMs);
    case "pointer":
      return onPointer(state, event.hit, nowMs);
  }
}

function gone(state: TipState, keepSuppressed: boolean): { state: TipState; action: TipAction } {
  const next = { ...initialTipState, suppressed: keepSuppressed ? state.suppressed : null };
  return { state: next, action: state.phase === "idle" ? NONE : HIDE };
}

function onPointer(state: TipState, hit: TipHit | null, now: number): { state: TipState; action: TipAction } {
  if (!hit) return gone(state, false);
  if (state.suppressed === hit.id) return { state, action: NONE };
  const base = { ...state, suppressed: null };
  const cur = state.hit;
  if (state.phase === "shown") {
    if (cur && cur.id === hit.id) {
      // Same element: only a new text / place is worth another call (AC-001-79).
      const changed = cur.text !== hit.text || !sameAnchor(cur.anchor, hit.anchor);
      return { state: { ...base, hit }, action: changed ? show(hit) : NONE };
    }
    // Another element while a tooltip is up: switch at once, no new delay, no hide (AC-001-77).
    return { state: { ...base, hit, since: now }, action: show(hit) };
  }
  if (state.phase === "waiting" && cur && cur.id === hit.id) {
    if (now - state.since >= TOOLTIP_DELAY_MS) {
      return { state: { ...base, phase: "shown", hit }, action: show(hit) };
    }
    return { state: { ...base, hit }, action: NONE };
  }
  return { state: { ...base, phase: "waiting", hit, since: now }, action: NONE };
}
