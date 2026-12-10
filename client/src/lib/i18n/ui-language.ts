// Options of the UI-language picker (SPEC-030 AC-030-09 / AC-030-44).
import { LANG_NATIVE } from "../api";
import { japaneseReviewed, type Locale } from "./index.svelte";

export interface UiLanguageOption {
  value: Locale;
  label: string;
  /** `lang` of the option so each name is shaped with its own language. */
  lang: Locale;
  /** "Beta" while the Japanese set has not been reviewed by a Japanese reader. */
  badge?: string;
  ariaLabel?: string;
}

/** Each name is written in its own language, the same at every UI language. */
export function uiLanguageOptions(): UiLanguageOption[] {
  const beta = !japaneseReviewed();
  return (["vi", "en", "ja"] as const).map((l) => {
    const o: UiLanguageOption = { value: l, label: LANG_NATIVE[l], lang: l };
    if (l === "ja" && beta) {
      o.badge = "Beta";
      o.ariaLabel = `${LANG_NATIVE.ja} (Beta)`;
    }
    return o;
  });
}
