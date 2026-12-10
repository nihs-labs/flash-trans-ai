// Errors from Rust arrive as `{ code, params, detail? }` (SPEC-030 AC-030-21): the UI words them.
import { LANG_NATIVE } from "./api";
import { hasKey, t, type MessageKey, type Params } from "./i18n/index.svelte";

/** What every command error and warning from Rust looks like. */
export interface AppErrorView {
  code: string;
  params?: Record<string, string | number | boolean | null>;
  /** Technical English, for logs only; never shown. */
  detail?: string;
}

export function isAppError(e: unknown): e is AppErrorView {
  return !!e && typeof e === "object" && typeof (e as { code?: unknown }).code === "string";
}

/** `vi,en` → "tiếng Việt, tiếng Anh" in the UI language. */
function langList(codes: string): string {
  return codes
    .split(",")
    .map((c) => {
      const key = `lang.name.${c.trim()}`;
      return hasKey(key) ? t(key) : c;
    })
    .join(", ");
}

function textParams(params: AppErrorView["params"], code: string): Params {
  const out: Params = {};
  for (const [k, v] of Object.entries(params ?? {})) {
    if (v === null || typeof v === "boolean") continue;
    out[k] = v;
  }
  // The language that could not be loaded, named in its own language (AC-030-09).
  if (code === "ui_language_load_failed" && typeof out.lang === "string" && out.lang in LANG_NATIVE) {
    out.lang = LANG_NATIVE[out.lang as keyof typeof LANG_NATIVE];
  }
  if (typeof out.langs === "string") out.langs = langList(out.langs);
  // Shortcut names inside "Clashes with the {other} shortcut".
  if (typeof out.other === "string" && code === "setting_shortcut_conflict") {
    const key = `shortcut_action.${out.other}`;
    if (hasKey(key)) out.other = t(key);
  }
  return out;
}

/** Text of an error code in the UI language (AC-030-23); unknown codes get the generic line (AC-030-24). */
export function errorMessage(e: AppErrorView): string {
  const key = `error.${e.code}`;
  if (hasKey(key)) return t(key, textParams(e.params, e.code));
  return t("error.unknown", { code: e.code });
}

/** Same for anything a `catch` may hold: an `AppErrorView`, an `Error` or a plain string. */
export function anyErrorMessage(err: unknown): string {
  if (isAppError(err)) return errorMessage(err);
  return t("error.unknown", { code: "unknown" });
}

/** Key helper so callers can pass a literal key and keep type checking. */
export function errorKey(code: string): MessageKey | null {
  const key = `error.${code}`;
  return hasKey(key) ? key : null;
}

/** Text of a `toast://show` payload (SPEC-030 AC-030-25), worded when it is shown. */
export function toastMessage(code: string, params?: AppErrorView["params"]): string {
  if (code === "pipeline_stopped") {
    const reason = typeof params?.reason === "string" ? params.reason : "";
    return t("toast.pipeline_stopped", { reason: errorMessage({ code: reason }) });
  }
  const key = `toast.${code}`;
  if (hasKey(key)) return t(key, textParams(params, code));
  return errorMessage({ code, params });
}
