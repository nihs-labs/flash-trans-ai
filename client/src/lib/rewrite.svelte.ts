// Helpers of "Gợi ý cách nói" (SPEC-041): where a change falls in the source
// sentence, the busy indicator timing, and the arrow-key tab order.
import type { Register, RewriteChange, Token } from "./dictionary";
import { REGISTERS } from "./dictionary";

/** The busy icon shows after this long (SPEC-036 rule, AC-041-38)... */
export const SHOW_AFTER_MS = 300;
/** ...and stays at least this long once shown. */
export const HOLD_MS = 400;

export interface Mark {
  /** Code point range [start, end) in the source sentence. */
  start: number;
  end: number;
  note: string;
}

/** Code point range of each change's `from` in `source` (first occurrence); a change not found is left out. */
export function markRanges(source: string, changes: RewriteChange[]): Mark[] {
  const out: Mark[] = [];
  for (const c of changes) {
    if (!c.from) continue;
    const at = source.indexOf(c.from);
    if (at < 0) continue;
    const start = [...source.slice(0, at)].length;
    out.push({ start, end: start + [...c.from].length, note: c.note });
  }
  return out;
}

/** The mark that covers part of a token, if any (AC-041-36). */
export function markOf(token: Token, marks: Mark[]): { note: string; index: number } | null {
  const start = token.start;
  const end = start + [...token.surface].length;
  const index = marks.findIndex((m) => m.start < end && start < m.end);
  return index < 0 ? null : { note: marks[index].note, index };
}

/** Next tab for an arrow / Home / End key; `null` when the key does nothing (AC-041-41). */
export function nextRegister(current: Register, key: string): Register | null {
  const i = REGISTERS.indexOf(current);
  const n = REGISTERS.length;
  switch (key) {
    case "ArrowRight":
      return REGISTERS[(i + 1) % n];
    case "ArrowLeft":
      return REGISTERS[(i - 1 + n) % n];
    case "Home":
      return REGISTERS[0];
    case "End":
      return REGISTERS[n - 1];
    default:
      return null;
  }
}

/**
 * A flag that follows `busy` but turns on only after SHOW_AFTER_MS of work and,
 * once on, stays on for HOLD_MS. Holds no timer once it is off (AC-041-58).
 */
export function createBusyFlag(now: () => number = Date.now) {
  let shown = $state(false);
  let shownAt = 0;
  let timer: ReturnType<typeof setTimeout> | null = null;

  const clear = () => {
    if (timer) clearTimeout(timer);
    timer = null;
  };

  return {
    get shown() {
      return shown;
    },
    set(busy: boolean) {
      clear();
      if (busy) {
        if (shown) return; // still held from before: keep it on
        timer = setTimeout(() => {
          timer = null;
          shown = true;
          shownAt = now();
        }, SHOW_AFTER_MS);
      } else if (shown) {
        const left = HOLD_MS - (now() - shownAt);
        if (left <= 0) {
          shown = false;
        } else {
          timer = setTimeout(() => {
            timer = null;
            shown = false;
          }, left);
        }
      }
    },
    destroy() {
      clear();
      shown = false;
    },
  };
}
