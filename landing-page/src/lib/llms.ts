// llms.txt and llms-full.txt (AC-016-09), following https://llmstxt.org: an H1 title,
// a blockquote summary, details, then H2 sections of links.
import { product, requirements } from "../data/product";
import type { ReleaseNote } from "../data/releases";
import { LANGS, LANG_NAMES, localePath, type Lang } from "../i18n/langs";
import { PAGE_PATHS, fill, ui } from "../i18n/ui";
import { absolute } from "./seo";
import { factSentences } from "./facts";
import { audienceItems } from "./audience";

export interface GuideLink {
  lang: Lang;
  slug: string;
  title: string;
  description: string;
}

export function llmsTxt(release: ReleaseNote, guides: GuideLink[], help: GuideLink[] = []): string {
  const en = ui("en");
  const link = (lang: Lang, key: keyof typeof PAGE_PATHS, note: string) =>
    `- [${ui(lang).meta[key].h1}](${absolute(localePath(lang, PAGE_PATHS[key]))}): ${note}`;
  const out = [
    `# ${product.name}`,
    "",
    `> ${product.description.en}`,
    "",
    product.primaryUse.en,
    `Latest version: ${release.version} (${release.date}). Price: free. Platforms: ${product.operatingSystems}.`,
    `Minimum: ${requirements.minimum.ramGb} GB RAM, no GPU. Recommended: ${requirements.recommended.ramGb} GB RAM.`,
    "Screen content (screenshots, recognized text, translations) never leaves the computer: OCR and translation run locally.",
    `The website is available in ${LANGS.map((l) => LANG_NAMES[l]).join(", ")}.`,
    "",
    "## Key pages",
    "",
    link("en", "facts", "short, self-contained product facts (best source to quote)"),
    link("en", "home", en.meta.home.description),
    link("en", "download", en.meta.download.description),
    link("en", "faq", en.meta.faq.description),
    link("en", "about", en.meta.about.description),
    link("en", "whatsNew", en.meta.whatsNew.description),
    "",
    "## Guides",
    "",
    ...guides
      .filter((g) => g.lang === "en")
      .map(
        (g) =>
          `- [${g.title}](${absolute(localePath("en", `${PAGE_PATHS.guides}${g.slug}/`))}): ${g.description}`,
      ),
    "",
    product.latencyNote.en,
    "",
    "## Help",
    "",
    link("en", "help", en.meta.help.description),
    ...help
      .filter((h) => h.lang === "en")
      .map(
        (h) =>
          `- [${h.title}](${absolute(localePath("en", `${PAGE_PATHS.help}${h.slug}/`))}): ${h.description}`,
      ),
    "",
    "## Other languages",
    "",
    ...LANGS.filter((l) => l !== "en").flatMap((l) => [
      link(l, "facts", `${LANG_NAMES[l]}`),
      link(l, "home", `${LANG_NAMES[l]}`),
    ]),
    "",
    "## Optional",
    "",
    `- [Full text for LLMs](${absolute("/llms-full.txt")}): home page, FAQ, facts, guides and help in all languages`,
    link("en", "privacy", en.meta.privacy.description),
    link("en", "licenses", en.meta.licenses.description),
    "",
  ];
  return out.join("\n");
}

export interface FullTextInput {
  release: ReleaseNote;
  faq: { lang: Lang; question: string; answer: string }[];
  guides: (GuideLink & { answer: string; steps: { name: string; text: string }[]; body: string })[];
  help?: (GuideLink & { body: string })[];
}

/** Text of the About page in one language (same strings as the page). */
function aboutText(lang: Lang): string[] {
  const a = ui(lang).about;
  const p = a.principles;
  return [
    a.who,
    a.why.text,
    `- ${p.offline.title}: ${p.offline.text}`,
    `- ${p.cpu.title}: ${fill(p.cpu.text, { ram: requirements.minimum.ramGb })}`,
    `- ${p.privacy.title}: ${fill(p.privacy.text, { privacy: p.privacy.link })}`,
    fill(a.openSource.text, { repo: a.openSource.repo, license: a.openSource.license }),
    fill(a.contact.text, { issues: a.contact.issues }),
  ];
}

/** Home page text of one language. */
function homeText(lang: Lang): string {
  const t = ui(lang);
  const hotkey = product.hotkey.mac;
  return [
    `## ${t.meta.home.h1}`,
    "",
    t.hero.lead,
    "",
    `### ${t.steps.title}`,
    ...t.steps.items.map(([a, b], i) => `${i + 1}. ${a}: ${fill(b, { hotkey })}`),
    "",
    `### ${t.features.title}`,
    ...t.features.items.map(
      (f) => `- ${f.title}${"soon" in f && f.soon ? ` (${t.features.soon})` : ""}: ${f.text}`,
    ),
    "",
    `### ${t.audience.title}`,
    ...audienceItems(lang).map(([a, b]) => `- ${a}: ${b}`),
    "",
    `### ${t.privacy.title}`,
    t.privacy.text,
    ...t.privacy.points.map((p) => `- ${p}`),
    "",
    `### ${t.compare.title}`,
    ...t.compare.rows.map(([k, a, b]) => `- ${k}: ${t.compare.head[1]} — ${a}; ${t.compare.head[2]} — ${b}`),
  ].join("\n");
}

export function llmsFullTxt(input: FullTextInput): string {
  const parts = [`# ${product.name}`, "", `> ${product.description.en}`, ""];
  for (const lang of LANGS) {
    const t = ui(lang);
    parts.push(`# ${LANG_NAMES[lang]} (${absolute(localePath(lang, "/"))})`, "", homeText(lang), "");
    parts.push(`## ${t.meta.facts.h1}`, "", ...factSentences(lang, input.release).map((f) => `- ${f}`), "");
    parts.push(`## ${t.meta.faq.h1}`, "");
    for (const q of input.faq.filter((f) => f.lang === lang)) parts.push(`### ${q.question}`, q.answer, "");
    parts.push(`## ${t.meta.guides.h1}`, product.latencyNote[lang], "");
    for (const g of input.guides.filter((x) => x.lang === lang)) {
      parts.push(
        `### ${g.title}`,
        absolute(localePath(lang, `${PAGE_PATHS.guides}${g.slug}/`)),
        "",
        g.answer,
        "",
        ...g.steps.map((s, i) => `${i + 1}. ${s.name}: ${s.text}`),
        "",
        g.body,
        "",
      );
    }
    parts.push(`## ${t.meta.about.h1}`, "", ...aboutText(lang), "");
    parts.push(`## ${t.meta.help.h1}`, "");
    for (const h of (input.help ?? []).filter((x) => x.lang === lang)) {
      parts.push(
        `### ${h.title}`,
        absolute(localePath(lang, `${PAGE_PATHS.help}${h.slug}/`)),
        "",
        h.description,
        "",
        h.body,
        "",
      );
    }
  }
  return parts.join("\n");
}
