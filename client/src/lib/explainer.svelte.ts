// The model that explains words and sentences in the Dictionary (SPEC-045).
// Rust resolves it and announces every change; the UI never polls.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { BlockReason } from "./models";

export const EVENT_SUPPORT = "explain://support";
export const EVENT_EXPLAIN_MODEL = "explain://model";
/** `localStorage` key: the reason whose notice the learner hid (AC-045-41). */
export const HIDDEN_KEY = "dict.explainer_notice.hidden";

export type RunMode = "shared" | "concurrent" | "swap";
export type ExplainReason = "translate_only" | "disabled" | "blocked" | "no_model";

export interface ExplainSuggest {
  id: string;
  name: string;
  size_bytes: number;
  installed: boolean;
  blocked_reasons: BlockReason[];
}

export interface ExplainSupport {
  available: boolean;
  model?: string;
  model_name?: string;
  mode?: RunMode;
  reason?: ExplainReason;
  translate_model?: string;
  translate_name?: string;
  suggest?: ExplainSuggest | null;
  blocked_reasons?: BlockReason[];
  /** What the learner chose: `auto`, `none` or a model id. */
  choice?: string;
}

let support = $state<ExplainSupport | null>(null);
let hiddenNow = $state<string | null>(hiddenReason());
let unlisten: UnlistenFn | null = null;
let starting: Promise<void> | null = null;

/** Reads the support once and follows `explain://support` (no timer, AC-045-17). */
export function startExplainer(): Promise<void> {
  hiddenNow ??= hiddenReason();
  starting ??= (async () => {
    try {
      unlisten = await listen<ExplainSupport>(EVENT_SUPPORT, ({ payload }) => setSupport(payload));
      const first = await invoke<ExplainSupport | undefined>("explain_support");
      if (first && typeof first === "object") setSupport(first);
    } catch {
      /* the UI keeps the old behaviour (AiStatus) when the command is missing */
    }
  })();
  return starting;
}

export function stopExplainer() {
  unlisten?.();
  unlisten = null;
  starting = null;
}

function setSupport(s: ExplainSupport) {
  support = s;
  // A hidden notice only stays hidden while its reason holds (AC-045-41): another
  // reason, or an available model, forgets it, so the same reason shows again later.
  if (s.available || (hiddenNow !== null && s.reason !== hiddenNow)) clearHidden();
}

/** Resets the store (tests). */
export function __resetExplainer(v: ExplainSupport | null = null) {
  stopExplainer();
  support = v;
  hiddenNow = hiddenReason();
}

export const explainer = {
  get support(): ExplainSupport | null {
    return support;
  },
  /** The reason whose notice the learner hid, if any (reactive). */
  get hidden(): string | null {
    return hiddenNow;
  },
};

/** `"auto"`, `"none"` or a model id (AC-045-08). */
export const setExplainer = (value: string) => invoke<void>("model_set_explainer", { value });

// ---- the hidden notice (AC-045-41)

export function hiddenReason(): string | null {
  try {
    return localStorage.getItem(HIDDEN_KEY);
  } catch {
    return null;
  }
}

export function hideReason(reason: string) {
  hiddenNow = reason;
  try {
    localStorage.setItem(HIDDEN_KEY, reason);
  } catch {
    /* private mode: the notice just comes back */
  }
}

export function clearHidden() {
  hiddenNow = null;
  try {
    localStorage.removeItem(HIDDEN_KEY);
  } catch {
    /* nothing to clear */
  }
}

// ---- one notice at a time (AC-045-38)

let holder = $state<symbol | null>(null);

/** The first component that asks for the notice gets it until it lets go. */
export const noticeSlot = {
  claim(id: symbol): boolean {
    if (holder === null || holder === id) {
      holder = id;
      return true;
    }
    return false;
  },
  release(id: symbol) {
    if (holder === id) holder = null;
  },
  get holder(): symbol | null {
    return holder;
  },
};

/** The legacy fallback while the support is not known yet: the dictionary's own `AiStatus`. */
export function canExplain(ai: { explainer: boolean }): boolean {
  return support ? support.available : ai.explainer;
}
