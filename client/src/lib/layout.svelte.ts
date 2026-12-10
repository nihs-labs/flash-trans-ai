// SPEC-028: reactive layout tier from `matchMedia` (viewport in CSS px, so zoom / HiDPI are handled).
import { MQ, type LayoutMode } from "$lib/design/breakpoints";

function query(q: string): boolean {
  return (
    typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia(q).matches
  );
}

class LayoutStore {
  // Read synchronously so the first paint already has the right tier (no wide -> narrow flash).
  mode = $state<LayoutMode>(
    query(MQ.wide)
      ? "wide"
      : query(MQ.medium)
        ? "medium"
        : typeof window === "undefined" || typeof window.matchMedia !== "function"
          ? "wide"
          : "narrow",
  );
  short = $state(query(MQ.short));
  private stop: (() => void) | null = null;

  /** Subscribes to the media queries; returns the unsubscribe function. Safe to call repeatedly. */
  start(): () => void {
    this.stop?.();
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return () => {};
    const medium = window.matchMedia(MQ.medium);
    const wide = window.matchMedia(MQ.wide);
    const short = window.matchMedia(MQ.short);
    const sync = () => {
      this.mode = wide.matches ? "wide" : medium.matches ? "medium" : "narrow";
      this.short = short.matches;
    };
    sync();
    for (const q of [medium, wide, short]) q.addEventListener("change", sync);
    this.stop = () => {
      for (const q of [medium, wide, short]) q.removeEventListener("change", sync);
      this.stop = null;
    };
    return this.stop;
  }
}

export const layout = new LayoutStore();
