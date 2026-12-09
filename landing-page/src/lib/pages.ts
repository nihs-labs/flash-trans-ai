// Static paths for every page × language (vi at /, en at /en/, ja at /ja/).
import { getCollection, type CollectionEntry } from "astro:content";
import { LANGS, langParam, type Lang } from "../i18n/langs";

export const langPaths = () => LANGS.map((lang) => ({ params: { lang: langParam(lang) }, props: { lang } }));

/** Entry id "vi/01-free" → language + slug. */
export function splitId(id: string): { lang: Lang; slug: string } {
  const [lang, ...rest] = id.split("/");
  return { lang: lang as Lang, slug: rest.join("/") };
}

export async function faqFor(lang: Lang): Promise<CollectionEntry<"faq">[]> {
  return (await getCollection("faq", (e) => splitId(e.id).lang === lang)).sort(
    (a, b) => a.data.order - b.data.order,
  );
}

export async function guidesFor(lang: Lang): Promise<CollectionEntry<"guides">[]> {
  return (await getCollection("guides", (e) => splitId(e.id).lang === lang)).sort(
    (a, b) => a.data.order - b.data.order,
  );
}

/** The 6 help pages in menu order (AC-023-44). */
export const HELP_SLUGS = [
  "install",
  "permissions",
  "choose-model",
  "shortcuts",
  "troubleshooting",
  "privacy",
] as const;

export async function helpFor(lang: Lang): Promise<CollectionEntry<"help">[]> {
  return (await getCollection("help", (e) => splitId(e.id).lang === lang)).sort(
    (a, b) => a.data.order - b.data.order,
  );
}

/** Plain text of a Markdown body (for JSON-LD answers and llms-full.txt). */
export function plainText(md: string): string {
  return md
    .replace(/```[\s\S]*?```/g, "")
    .replace(/<[^>]+>/g, "")
    .replace(/^#+\s*/gm, "")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}
