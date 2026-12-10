// Per-button feedback after a copy (SPEC-005 Q3): "copied" for 1500 ms, "failed"
// for 3000 ms, then back to idle. One instance per button; the timer restarts on
// every click.
import { clipboardWrite } from "./clipboard";

export type CopyPhase = "idle" | "copied" | "failed";

export const COPIED_MS = 1500;
export const FAILED_MS = 3000;

export function createCopyFeedback(onfail?: () => void) {
  let phase = $state<CopyPhase>("idle");
  let timer: ReturnType<typeof setTimeout> | null = null;

  function show(next: CopyPhase, ms: number) {
    phase = next;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      phase = "idle";
      timer = null;
    }, ms);
  }

  return {
    get phase() {
      return phase;
    },
    /** Shows a phase decided elsewhere (e.g. an event from Rust). */
    show,
    /** Writes `text`; returns whether it worked. */
    async copy(text: string): Promise<boolean> {
      try {
        await clipboardWrite(text);
      } catch {
        show("failed", FAILED_MS);
        onfail?.();
        return false;
      }
      show("copied", COPIED_MS);
      return true;
    },
    dispose() {
      if (timer) clearTimeout(timer);
      timer = null;
    },
  };
}
