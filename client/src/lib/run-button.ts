// The main button of the region bar from the run feedback (SPEC-036 §4.4a). Pure.
import { errorKey } from "./errors";
import { t } from "./i18n/index.svelte";
import type { RunFeedback } from "./run-feedback.svelte";

export interface MainButton {
  icon: "play" | "pause" | "spinner";
  /** `data-state`: what a click does now. */
  state: "play" | "pause" | "starting";
  /** `data-busy`: the spinner is turning. */
  busy: "starting" | "waiting" | null;
  notice: "no_text" | "error" | null;
  /** Label without the shortcut keys. */
  label: string;
  /** `start` = ▶, `pause` = ⏸, `ignore` = a start is under way. */
  action: "start" | "pause" | "ignore";
}

const LOOP_STATUSES = ["watching", "ocr", "translating", "held"];

/** Text of an error reason; a reason without a key gets the generic line (AC-036-95). */
function errorText(reason: string | null): { text: string; generic: boolean } {
  const key = reason ? errorKey(reason) : null;
  return key ? { text: t(key), generic: false } : { text: t("run.error_generic"), generic: true };
}

/**
 * `running` is `state.running`; for status `error` it decides ▶ / ⏸ (an OCR error keeps the
 * loop going, AC-036-94). Other statuses follow the loop statuses as before (AC-001-52).
 */
export function mainButton(feedback: RunFeedback, status: string, running: boolean): MainButton {
  const looping = status === "error" ? running : running || LOOP_STATUSES.includes(status);
  const pausing = (label: string): string => t("run.click_to_pause", { label });
  switch (feedback.phase) {
    case "starting":
      return {
        icon: "spinner",
        state: "starting",
        busy: "starting",
        notice: null,
        label: t("run.starting"),
        action: "ignore",
      };
    case "waiting":
    case "slow": {
      const base = feedback.translating ? t("result_card.translating") : t("status_pill.reading_text");
      const label = feedback.phase === "slow" ? t("run.slow", { label: base }) : base;
      return {
        icon: "spinner",
        state: "pause",
        busy: "waiting",
        notice: null,
        label: pausing(label),
        action: "pause",
      };
    }
    case "no_text":
      return {
        icon: "pause",
        state: "pause",
        busy: null,
        notice: "no_text",
        label: t("run.no_text"),
        action: "pause",
      };
    case "error": {
      const e = errorText(feedback.reason);
      if (looping) {
        return {
          icon: "pause",
          state: "pause",
          busy: null,
          notice: "error",
          label: pausing(e.text),
          action: "pause",
        };
      }
      const label = e.generic ? e.text : t("run.retry", { error: e.text });
      return { icon: "play", state: "play", busy: null, notice: "error", label, action: "start" };
    }
    default:
      return looping
        ? {
            icon: "pause",
            state: "pause",
            busy: null,
            notice: null,
            label: t("model_card.pause"),
            action: "pause",
          }
        : {
            icon: "play",
            state: "play",
            busy: null,
            notice: null,
            label: t("home.start_translating"),
            action: "start",
          };
  }
}
