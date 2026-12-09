// Canonical / hreflang / OG helpers (SPEC-016 AC-016-03, AC-016-05).

import { withBase } from "./base";
import seo from "../../seo.config";
import { DEFAULT_LANG, HREFLANG, LANGS, localePath, type Lang } from "../i18n/langs";

/** Absolute URL of a root-absolute path; the site base is added here when the path lacks it. */
export const absolute = (path: string): string => new URL(withBase(path), `${seo.site}/`).toString();

export interface Alternate {
  hreflang: string;
  href: string;
}

/** hreflang links for a page path (without language prefix): vi, en, ja + x-default (→ vi). */
export function alternates(path: string): Alternate[] {
  return [
    ...LANGS.map((l) => ({ hreflang: HREFLANG[l], href: absolute(localePath(l, path)) })),
    { hreflang: "x-default", href: absolute(localePath(DEFAULT_LANG, path)) },
  ];
}

/** OG image path for a page: `/og/<lang>/<slug>.png` (1200×630, generated at build). */
export function ogImagePath(lang: Lang, path: string): string {
  const slug = path.replace(/^\/|\/$/g, "") || "home";
  return `/og/${lang}/${slug}.png`;
}
