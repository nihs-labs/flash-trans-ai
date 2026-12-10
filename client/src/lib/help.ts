// Links to the landing-page help (/help/<slug>/) in the UI language (SPEC-030 AC-030-37).
import { invoke } from "@tauri-apps/api/core";
import { getLocale, type AnyLocale } from "./i18n/index.svelte";

export type HelpSlug =
  "permissions" | "choose-model" | "troubleshooting" | "shortcuts" | "install" | "privacy";

const BASE = "https://nihs-labs.github.io/flash-trans-ai";

/** `vi` → `/help/…`, `en` → `/en/help/…`, `ja` → `/ja/help/…` (SPEC-016 AC-016-16). */
export function helpUrl(slug: HelpSlug, locale: AnyLocale = getLocale()): string {
  const prefix = locale === "vi" ? "" : locale === "ja" ? "/ja" : "/en";
  return `${BASE}${prefix}/help/${slug}/`;
}

/** Opens the help page in the system browser (through the checked `open_external` command). */
export function openHelp(slug: HelpSlug): Promise<void> {
  return invoke<void>("open_external", { url: helpUrl(slug) });
}
