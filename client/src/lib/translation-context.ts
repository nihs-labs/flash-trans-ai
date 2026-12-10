// Translation context + glossary API (SPEC-004 AC-07..12).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { t } from "./i18n/index.svelte";

export const CONTEXT_MAX = 500;
export const CONTEXT_DEBOUNCE_MS = 500;

export interface ContextState {
  text: string;
  recent: string[];
}

export interface Preset {
  id: string;
  label: string;
  text: string;
}

/** Why the context does not apply (SPEC-038 AC-038-65). */
export type ContextReason = "model" | "remote_prompt" | "remote_off" | "ocr_only";

export interface ContextSupport {
  supported: boolean;
  reason: ContextReason | null;
}

/** Payload of `context://changed`: flags only, never the text (AC-038-61). */
export interface ContextChanged extends ContextSupport {
  has_text: boolean;
}

/** `context://failed`: a save from the popup or opening it failed (AC-038-53, 85). */
export interface ContextFailure {
  kind: "save" | "open";
}

/** Popup size in logical px (AC-038-30). */
export const POPUP_SIZE = { width: 360, height: 240 } as const;

export const EVENT_CONTEXT_CHANGED = "context://changed";
export const EVENT_CONTEXT_FAILED = "context://failed";
/** The popup opened / closed: `{ open: boolean }`. */
export const EVENT_POPUP_STATE = "context://popup";
/** Rust asks the popup to save what is typed and close (AC-038-44, 54). */
export const EVENT_POPUP_FLUSH = "context://popup-flush";
/** Rust asks the Translate page to focus the context box (AC-038-93). */
export const EVENT_FOCUS_PANEL = "context://focus-panel";

/** Why the button is disabled, in words (AC-038-18, 19). */
export const REASON_TEXT: Record<ContextReason, string> = {
  get model() {
    return t("translation_context.the_current_model_translategemma_doesn");
  },
  get remote_prompt() {
    return t("translation_context.the_internal_ai_server_s");
  },
  get remote_off() {
    return t("translation_context.sending_context_to_the_internal");
  },
  /** SPEC-040 AC-040-40: nothing is translated, so there is no context. */
  get ocr_only() {
    return t("ocr_only.no_context");
  },
};

export interface GlossaryEntry {
  id: number;
  source: string;
  target: string;
  note: string;
  enabled: boolean;
}

export interface ImportReport {
  added: number;
  updated: number;
  errors: [number, string][];
}

export const contextApi = {
  get: () => invoke<ContextState>("context_get"),
  /** Saves and re-translates the line on screen with the new context (AC-004-08). */
  set: (text: string) => invoke<ContextState>("context_set", { text }),
  presets: () => invoke<Preset[]>("context_presets"),
  /** One source of truth for "does the active model take a context" (AC-038-65). */
  support: () => invoke<ContextSupport>("context_support"),
  /** Draft the popup could not save last time (RAM only, AC-038-53). */
  draft: () => invoke<string | null>("context_draft_get"),
  /** Button click: opens the popup window. */
  openPopup: () => invoke<boolean>("context_popup_open"),
  /** Closes the popup; `saveText` is saved first when given (AC-038-44). */
  closePopup: (saveText?: string) => invoke<void>("context_popup_close", { saveText: saveText ?? null }),
  onChanged: (cb: (c: ContextChanged) => void): Promise<UnlistenFn> =>
    listen<ContextChanged>(EVENT_CONTEXT_CHANGED, (e) => cb(e.payload)),
  onFailed: (cb: (f: ContextFailure) => void): Promise<UnlistenFn> =>
    listen<ContextFailure>(EVENT_CONTEXT_FAILED, (e) => cb(e.payload)),
  onPopupState: (cb: (p: { open: boolean }) => void): Promise<UnlistenFn> =>
    listen<{ open: boolean }>(EVENT_POPUP_STATE, (e) => cb(e.payload)),
  onFlush: (cb: () => void): Promise<UnlistenFn> => listen(EVENT_POPUP_FLUSH, () => cb()),
  onFocusPanel: (cb: () => void): Promise<UnlistenFn> => listen(EVENT_FOCUS_PANEL, () => cb()),
  /** True once if the `edit_context` shortcut asked for the context box (clears the request). */
  takeFocusRequest: () => invoke<boolean>("context_take_focus_request"),
};

/** Code points, like Rust's `chars().count()` (AC-038-49). */
export function codePoints(text: string): number {
  return [...text].length;
}

/** At most `CONTEXT_MAX` code points (never splits an emoji). */
export function clampContext(text: string): { text: string; cut: boolean } {
  const chars = [...text];
  return chars.length > CONTEXT_MAX
    ? { text: chars.slice(0, CONTEXT_MAX).join(""), cut: true }
    : { text, cut: false };
}

export const glossaryApi = {
  list: () => invoke<GlossaryEntry[]>("glossary_list"),
  upsert: (entry: GlossaryEntry) => invoke<GlossaryEntry>("glossary_upsert", { entry }),
  remove: (id: number) => invoke<void>("glossary_delete", { id }),
  importCsv: (csv: string) => invoke<ImportReport>("glossary_import_csv", { csv }),
  exportCsv: () => invoke<string>("glossary_export_csv"),
};
