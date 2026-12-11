// SPEC-016 §4.1 — technical SEO, checked on the built site (dist/).
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import seo from "../../seo.config";
import { absolute } from "../lib/seo";
import { HREFLANG, LANGS, localePath, type Lang } from "../i18n/langs";
import { PAGE_PATHS, UI_STRINGS } from "../i18n/ui";
import { product } from "../data/product";
import { DIST, distFiles, htmlPages, jsonLd, langOf, meta, page, readDist, stripLang } from "./dist";

const pages = htmlPages();
const site = seo.site.replace(/\/+$/, "");

describe("SPEC-016 technical SEO (dist)", () => {
  it("builds every page in vi / en / ja", () => {
    // 10 fixed pages (with About, AC-016-60) + 4 guides + help index + 6 help pages (SPEC-023), × 3 languages
    expect(pages).toHaveLength(63);
    for (const p of pages.filter((x) => langOf(x) === "vi")) {
      expect(pages).toContain(`/en${p}`);
      expect(pages).toContain(`/ja${p}`);
    }
  });

  it("AC-016-01: static HTML has the full text, one <h1>, and no skipped heading levels", () => {
    for (const p of pages) {
      const doc = page(p);
      expect(doc.querySelectorAll("h1"), p).toHaveLength(1);
      expect(doc.querySelector("h1")?.textContent?.trim().length, p).toBeGreaterThan(1);
      const main = doc.querySelector("main")?.textContent?.replace(/\s+/g, " ") ?? "";
      expect(main.length, `${p} main text`).toBeGreaterThan(200);
      let prev = 1;
      for (const h of doc.querySelectorAll("main h1, main h2, main h3, main h4")) {
        const level = Number(h.tagName[1]);
        expect(
          level - prev,
          `${p}: ${h.tagName} "${h.textContent?.trim()}" after h${prev}`,
        ).toBeLessThanOrEqual(1);
        prev = level;
      }
    }
    // Home: hero, every section and FAQ answers are in the HTML itself (bots run no JS).
    const home = page("/").querySelector("main")!.textContent!;
    for (const text of [
      "ngay trên máy bạn",
      "Ba bước",
      "Làm được gì",
      "Dùng cho ai",
      "Cấu hình máy",
      "Có, FlashTransAI miễn phí",
    ]) {
      expect(home).toContain(text);
    }
  });

  it("AC-016-02: unique <title> ≤ 60 chars and meta description 70–160 chars per page and language", () => {
    const titles = new Set<string>();
    const descriptions = new Set<string>();
    for (const p of pages) {
      const doc = page(p);
      const title = doc.querySelector("title")?.textContent ?? "";
      const desc = meta(doc, 'meta[name="description"]') ?? "";
      expect([...title].length, `${p} title "${title}"`).toBeLessThanOrEqual(60);
      expect(title.length).toBeGreaterThan(10);
      expect([...desc].length, `${p} description`).toBeGreaterThanOrEqual(70);
      expect([...desc].length, `${p} description`).toBeLessThanOrEqual(160);
      titles.add(title);
      descriptions.add(desc);
    }
    expect(titles.size).toBe(pages.length);
    expect(descriptions.size).toBe(pages.length);
  });

  it("AC-016-03: canonical + hreflang vi/en/ja/x-default that point at each other", () => {
    for (const p of pages) {
      const doc = page(p);
      expect(doc.querySelector('link[rel="canonical"]')?.getAttribute("href")).toBe(`${site}${p}`);
      const alt = Object.fromEntries(
        [...doc.querySelectorAll('link[rel="alternate"][hreflang]')].map((l) => [
          l.getAttribute("hreflang"),
          l.getAttribute("href"),
        ]),
      );
      expect(Object.keys(alt).sort()).toEqual(["en", "ja", "vi", "x-default"]);
      const base = stripLang(p);
      expect(alt.vi).toBe(`${site}${base}`);
      expect(alt.en).toBe(`${site}/en${base}`);
      expect(alt.ja).toBe(`${site}/ja${base}`);
      expect(alt["x-default"]).toBe(alt.vi);
      expect(alt[langOf(p)]).toBe(`${site}${p}`); // self-reference
      // Reciprocity: each alternate lists this page back.
      for (const lang of ["vi", "en", "ja"]) {
        const other = page(alt[lang]!.slice(site.length));
        const back = other
          .querySelector(`link[rel="alternate"][hreflang="${langOf(p)}"]`)
          ?.getAttribute("href");
        expect(back, `${alt[lang]} → ${p}`).toBe(`${site}${p}`);
      }
      expect(doc.documentElement.getAttribute("lang")).toBe(langOf(p));
    }
  });

  it("AC-016-04: sitemap.xml lists every page in 3 languages with lastmod; robots.txt points to it", () => {
    const xml = readDist("sitemap.xml");
    const locs = [...xml.matchAll(/<url><loc>([^<]+)<\/loc><lastmod>(\d{4}-\d{2}-\d{2})<\/lastmod>/g)];
    expect(locs.map((m) => m[1]).sort()).toEqual(pages.map((p) => `${site}${p}`).sort());
    expect(xml.match(/<url>/g)).toHaveLength(pages.length);
    expect(xml).toContain('hreflang="x-default"');
    expect(readDist("robots.txt")).toContain(`Sitemap: ${site}/sitemap.xml`);
  });

  it("AC-016-05: Open Graph + Twitter Card with a 1200×630 PNG per page showing its title", () => {
    const images = new Set<string>();
    for (const p of pages) {
      const doc = page(p);
      for (const sel of [
        'meta[property="og:title"]',
        'meta[property="og:description"]',
        'meta[property="og:url"]',
      ]) {
        expect(meta(doc, sel), `${p} ${sel}`).toBeTruthy();
      }
      expect(meta(doc, 'meta[name="twitter:card"]')).toBe("summary_large_image");
      const img = meta(doc, 'meta[property="og:image"]')!;
      expect(meta(doc, 'meta[name="twitter:image"]')).toBe(img);
      expect(img.startsWith(`${site}/og/`)).toBe(true);
      const file = join(DIST, img.slice(site.length));
      expect(existsSync(file), file).toBe(true);
      const png = readFileSync(file);
      expect(png.subarray(1, 4).toString()).toBe("PNG");
      expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([1200, 630]);
      images.add(img);
    }
    expect(images.size).toBe(pages.length);
  });

  it("AC-016-06: valid JSON-LD — SoftwareApplication, Organization, FAQPage, HowTo, BreadcrumbList, no ratings", () => {
    const types = (p: string) => jsonLd(page(p)).map((n) => n["@type"]);
    for (const lang of ["", "/en", "/ja"]) {
      expect(types(`${lang}/`)).toEqual(
        expect.arrayContaining(["SoftwareApplication", "Organization", "FAQPage"]),
      );
      expect(types(`${lang}/download/`)).toEqual(
        expect.arrayContaining(["SoftwareApplication", "BreadcrumbList"]),
      );
      expect(types(`${lang}/faq/`)).toEqual(expect.arrayContaining(["FAQPage", "BreadcrumbList"]));
      expect(types(`${lang}/guides/translate-games-realtime/`)).toEqual(
        expect.arrayContaining(["HowTo", "BreadcrumbList"]),
      );
    }
    for (const p of pages) {
      const raw = [...page(p).querySelectorAll('script[type="application/ld+json"]')]
        .map((s) => s.textContent)
        .join();
      expect(raw).not.toMatch(/aggregateRating|"Review"|ratingValue|reviewCount/);
      for (const node of jsonLd(page(p))) {
        if (node["@type"] === "SoftwareApplication") {
          expect(node).toMatchObject({
            name: "FlashTransAI",
            applicationCategory: expect.any(String),
            operatingSystem: expect.stringContaining("Windows"),
            softwareVersion: expect.stringMatching(/^\d+\.\d+\.\d+/),
            datePublished: expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/),
            offers: { "@type": "Offer", price: "0", priceCurrency: expect.any(String) },
          });
        }
        if (node["@type"] === "FAQPage") {
          const qs = node.mainEntity as { name: string; acceptedAnswer: { text: string } }[];
          expect(qs.length).toBeGreaterThanOrEqual(6);
          for (const q of qs) expect(q.acceptedAnswer.text.length).toBeGreaterThan(20);
        }
        if (node["@type"] === "HowTo") {
          const steps = node.step as { "@type": string; text: string }[];
          expect(steps.length).toBeGreaterThanOrEqual(2);
          expect(steps.every((s) => s["@type"] === "HowToStep" && s.text)).toBe(true);
        }
        if (node["@type"] === "BreadcrumbList") {
          const items = node.itemListElement as { position: number; item: string }[];
          expect(items[0].item).toMatch(new RegExp(`^${site}/`));
          expect(items.at(-1)!.item).toBe(`${site}${p}`);
        }
      }
    }
  });

  it("AC-016-08 / AC-023-58: no broken internal links, anchors or assets", () => {
    const files = new Set(distFiles());
    const exists = (url: string) => {
      const path = decodeURI(url.split(/[?#]/)[0]).replace(/^\//, "");
      return files.has(path) || files.has(`${path}index.html`) || files.has(`${path}/index.html`);
    };
    const broken: string[] = [];
    for (const p of pages) {
      const doc = page(p);
      for (const el of doc.querySelectorAll("[href], [src]")) {
        const url = el.getAttribute("href") ?? el.getAttribute("src") ?? "";
        if (/^(https?:|mailto:|data:|#)/.test(url)) {
          if (url.startsWith(`${site}/`) && !exists(url.slice(site.length))) broken.push(`${p} → ${url}`);
          if (url.startsWith("#") && url.length > 1 && !doc.getElementById(url.slice(1)))
            broken.push(`${p} → ${url}`);
          continue;
        }
        const abs = new URL(url, `https://x${p}`).pathname;
        if (!exists(abs)) broken.push(`${p} → ${url}`);
        // SPEC-023 AC-023-58: an anchor on another page must exist on that page.
        const frag = url.split("#")[1];
        if (frag && pages.includes(abs) && !page(abs).getElementById(decodeURI(frag)))
          broken.push(`${p} → ${url} (no such anchor)`);
      }
    }
    expect(broken).toEqual([]);
  });

  it("AC-016-60: the About page exists in vi / en / ja with its own title, description, h1, canonical, hreflang and OG image", () => {
    expect(PAGE_PATHS.about).toBe("/about/");
    expect(pages.filter((p) => stripLang(p) === "/about/")).toEqual(["/about/", "/en/about/", "/ja/about/"]);
    for (const lang of LANGS) {
      const m = UI_STRINGS[lang].meta.about;
      const p = localePath(lang, "/about/");
      const doc = page(p);
      expect(doc.querySelectorAll("h1")).toHaveLength(1);
      expect(doc.querySelector("h1")!.textContent!.trim()).toBe(m.h1);
      expect(doc.querySelector("title")!.textContent).toBe(m.title);
      expect([...m.title].length).toBeLessThanOrEqual(60);
      expect(meta(doc, 'meta[name="description"]')).toBe(m.description);
      expect([...m.description].length).toBeGreaterThanOrEqual(70);
      expect([...m.description].length).toBeLessThanOrEqual(160);
      expect(doc.querySelector('link[rel="canonical"]')!.getAttribute("href")).toBe(absolute(p));
      expect(doc.querySelectorAll('link[rel="alternate"][hreflang]')).toHaveLength(4);
      expect(meta(doc, 'meta[property="og:image"]')).toContain(`/og/${lang}/about.png`);
    }
  });

  it("AC-016-62: sitemap.xml has the three About URLs with hreflang alternates and lastmod from the page text", () => {
    const xml = readDist("sitemap.xml");
    for (const lang of LANGS) {
      const loc = absolute(localePath(lang, "/about/"));
      const m = new RegExp(`<url><loc>${loc}</loc><lastmod>([^<]+)</lastmod>(.*?)</url>`).exec(xml);
      expect(m, loc).not.toBeNull();
      expect(m![1]).toBe(UI_STRINGS.vi.about.updated);
      expect(UI_STRINGS.vi.about.updated).toMatch(/^\d{4}-\d{2}-\d{2}$/);
      for (const h of ["vi", "en", "ja", "x-default"]) expect(m![2]).toContain(`hreflang="${h}"`);
    }
  });

  it("AC-016-73: the About page has AboutPage JSON-LD pointing at the organization, a 2-step breadcrumb, and every page lists the repository", () => {
    for (const lang of LANGS as readonly Lang[]) {
      const p = localePath(lang, "/about/");
      const nodes = jsonLd(page(p));
      const about = nodes.find((n) => n["@type"] === "AboutPage")!;
      expect(about).toBeDefined();
      expect(about.url).toBe(absolute(p));
      expect(about.inLanguage).toBe(HREFLANG[lang]);
      const org = nodes.find((n) => n["@type"] === "Organization")!;
      expect(about.mainEntity).toEqual({ "@id": org["@id"] });
      const crumbs = nodes.find((n) => n["@type"] === "BreadcrumbList")!.itemListElement as {
        name: string;
      }[];
      expect(crumbs.map((c) => c.name)).toEqual([UI_STRINGS[lang].nav.home, UI_STRINGS[lang].meta.about.h1]);
    }
    for (const p of pages) {
      const org = jsonLd(page(p)).find((n) => n["@type"] === "Organization")!;
      expect(org.sameAs, p).toEqual([product.repository]);
    }
  });
});
