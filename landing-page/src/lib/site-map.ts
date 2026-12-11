// Every page of the site × language, with its last-modified date (AC-016-04).
import { getCollection } from "astro:content";
import { product } from "../data/product";
import { getReleases } from "../data/releases";
import { PAGE_PATHS, ui, type PageKey } from "../i18n/ui";
import { splitId } from "./pages";

export interface SitePage {
  key: PageKey | "guide" | "helpPage";
  path: string;
  lastmod: string;
}

export async function sitePages(): Promise<SitePage[]> {
  const { releases } = await getReleases();
  const latest = releases[0]?.date ?? product.updated;
  const guides = await getCollection("guides");
  const faq = await getCollection("faq");
  const legal = await getCollection("legal");
  const help = await getCollection("help");
  const max = (...d: string[]) => d.filter(Boolean).sort().at(-1)!;
  const guideDates = new Map<string, string>();
  for (const g of guides) {
    const { slug } = splitId(g.id);
    guideDates.set(slug, max(guideDates.get(slug) ?? "", g.data.updated));
  }
  const helpDates = new Map<string, string>();
  for (const h of help) {
    const { slug } = splitId(h.id);
    helpDates.set(slug, max(helpDates.get(slug) ?? "", h.data.updated));
  }
  const legalDate = (name: string) =>
    max(...legal.filter((e) => e.id.endsWith(`/${name}`)).map((e) => e.data.updated));
  const pages: SitePage[] = [
    { key: "home", path: PAGE_PATHS.home, lastmod: max(product.updated, latest) },
    { key: "download", path: PAGE_PATHS.download, lastmod: max(product.updated, latest) },
    { key: "whatsNew", path: PAGE_PATHS.whatsNew, lastmod: latest },
    { key: "guides", path: PAGE_PATHS.guides, lastmod: max(...guideDates.values()) },
    { key: "help", path: PAGE_PATHS.help, lastmod: max(...helpDates.values()) },
    { key: "faq", path: PAGE_PATHS.faq, lastmod: max(...faq.map((f) => f.data.updated)) },
    { key: "facts", path: PAGE_PATHS.facts, lastmod: max(product.updated, latest) },
    { key: "about", path: PAGE_PATHS.about, lastmod: ui("vi").about.updated },
    { key: "privacy", path: PAGE_PATHS.privacy, lastmod: legalDate("privacy") },
    { key: "terms", path: PAGE_PATHS.terms, lastmod: legalDate("terms") },
    { key: "licenses", path: PAGE_PATHS.licenses, lastmod: product.updated },
  ];
  for (const [slug, lastmod] of guideDates)
    pages.push({ key: "guide", path: `${PAGE_PATHS.guides}${slug}/`, lastmod });
  for (const [slug, lastmod] of helpDates)
    pages.push({ key: "helpPage", path: `${PAGE_PATHS.help}${slug}/`, lastmod });
  return pages;
}
