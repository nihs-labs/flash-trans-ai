// schema.org JSON-LD (SPEC-016 AC-016-06, AC-016-10, AC-016-26). Values come from
// data/product.ts and the release data only. Never add ratings or reviews (no fake stars).

import { product, schemaRequirements } from "../data/product";
import { HREFLANG, localePath, type Lang } from "../i18n/langs";
import { absolute } from "./seo";

type Json = Record<string, unknown>;

export const ORG_ID = () => `${absolute("/")}#organization`;

export function organization(): Json {
  return {
    "@type": "Organization",
    "@id": ORG_ID(),
    name: product.developer,
    url: absolute("/"),
    logo: absolute("/favicon.svg"),
    sameAs: [product.repository],
  };
}

/** Version and date shown for the app: from downloads.json on the Download page (AC-016-90), release notes elsewhere. */
export interface AppVersion {
  version: string;
  /** `YYYY-MM-DD`; null / undefined = unknown, then `datePublished` is left out. */
  date?: string | null;
}

export function softwareApplication(lang: Lang, release: AppVersion): Json {
  return {
    "@type": "SoftwareApplication",
    "@id": `${absolute(localePath(lang, "/"))}#app`,
    name: product.name,
    description: product.description[lang],
    url: absolute(localePath(lang, "/")),
    downloadUrl: absolute(localePath(lang, "/download/")),
    applicationCategory: product.applicationCategory,
    applicationSubCategory: product.applicationSubCategory,
    ...schemaRequirements(),
    softwareVersion: release.version,
    ...(release.date ? { datePublished: release.date } : {}),
    inLanguage: product.languages.map((l) => HREFLANG[l]),
    offers: {
      "@type": "Offer",
      price: product.price.amount,
      priceCurrency: product.price.currency,
      availability: "https://schema.org/InStock",
    },
    publisher: { "@id": ORG_ID() },
    author: { "@id": ORG_ID() },
  };
}

export function aboutPage(lang: Lang, name: string): Json {
  return {
    "@type": "AboutPage",
    "@id": `${absolute(localePath(lang, "/about/"))}#about`,
    name,
    url: absolute(localePath(lang, "/about/")),
    inLanguage: HREFLANG[lang],
    mainEntity: { "@id": ORG_ID() },
  };
}

export interface QA {
  question: string;
  answer: string;
}

export function faqPage(items: QA[]): Json {
  return {
    "@type": "FAQPage",
    mainEntity: items.map((q) => ({
      "@type": "Question",
      name: q.question,
      acceptedAnswer: { "@type": "Answer", text: q.answer },
    })),
  };
}

export interface HowToInput {
  name: string;
  description: string;
  url: string;
  steps: { name: string; text: string }[];
  dateModified: string;
  lang: Lang;
}

export function howTo(h: HowToInput): Json {
  return {
    "@type": "HowTo",
    name: h.name,
    description: h.description,
    inLanguage: HREFLANG[h.lang],
    dateModified: h.dateModified,
    tool: [{ "@type": "HowToTool", name: product.name }],
    step: h.steps.map((s, i) => ({
      "@type": "HowToStep",
      position: i + 1,
      name: s.name,
      text: s.text,
      url: `${h.url}#step-${i + 1}`,
    })),
  };
}

export function breadcrumbs(items: { name: string; url: string }[]): Json {
  return {
    "@type": "BreadcrumbList",
    itemListElement: items.map((it, i) => ({
      "@type": "ListItem",
      position: i + 1,
      name: it.name,
      item: it.url,
    })),
  };
}

/** One `<script type="application/ld+json">` body with an @graph; drops undefined values. */
export function graph(nodes: Json[]): string {
  return JSON.stringify({ "@context": "https://schema.org", "@graph": nodes }).replace(/</g, "\\u003c");
}
