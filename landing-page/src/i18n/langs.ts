import { withBase, stripBase } from "../lib/base";

// Languages and URL scheme (SPEC-016 AC-016-16): vi at `/`, en at `/en/`, ja at `/ja/`.

export const LANGS = ["vi", "en", "ja"] as const;
export type Lang = (typeof LANGS)[number];
export const DEFAULT_LANG: Lang = "vi";

/** Name of each language written in that language (used for aria-label / tooltip, AC-016-20). */
export const LANG_NAMES: Record<Lang, string> = { vi: "Tiếng Việt", en: "English", ja: "日本語" };

/** BCP 47 tags for `<html lang>` / hreflang / og:locale. */
export const HREFLANG: Record<Lang, string> = { vi: "vi", en: "en", ja: "ja" };
export const OG_LOCALE: Record<Lang, string> = { vi: "vi_VN", en: "en_US", ja: "ja_JP" };

export const isLang = (x: unknown): x is Lang => LANGS.includes(x as Lang);

/** Page path without language prefix (`/download/`) → URL path for `lang`. */
export function localePath(lang: Lang, path: string): string {
  const p = path.startsWith("/") ? path : `/${path}`;
  return withBase(lang === DEFAULT_LANG ? p : `/${lang}${p}`);
}

/** URL path → its language and the path without the language prefix. */
export function splitPath(rawPathname: string): { lang: Lang; path: string } {
  const pathname = stripBase(rawPathname);
  const m = pathname.match(/^\/(en|ja)(\/.*)?$/);
  if (m && isLang(m[1])) return { lang: m[1], path: m[2] || "/" };
  return { lang: DEFAULT_LANG, path: pathname || "/" };
}

/** Same page in another language (AC-016-16: never falls back to the home page). */
export function switchLang(pathname: string, to: Lang): string {
  return localePath(to, splitPath(pathname).path);
}

/** Astro `[...lang]` param for a language: undefined for the default language. */
export const langParam = (lang: Lang): string | undefined => (lang === DEFAULT_LANG ? undefined : lang);
