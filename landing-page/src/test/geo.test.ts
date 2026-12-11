// SPEC-016 §4.2 — GEO: understood and quoted correctly by AI tools.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import seo from "../../seo.config";
import { gb, osVersions, product, requirements, schemaRequirements } from "../data/product";
import { snapshotReleases } from "../data/releases";
import { robotsTxt } from "../lib/robots";
import { LANGS, LANG_NAMES, localePath } from "../i18n/langs";
import { UI_STRINGS } from "../i18n/ui";
import { absolute } from "../lib/seo";
import { downloadsData } from "../data/downloads";
import { ROOT, htmlPages, jsonLd, page, readDist } from "./dist";

const site = seo.site.replace(/\/+$/, "");
const latest = snapshotReleases()[0];

describe("SPEC-016 GEO (dist)", () => {
  it("AC-016-09: /llms.txt follows the llms.txt format with the important links", () => {
    const txt = readDist("llms.txt");
    const lines = txt.split("\n");
    expect(lines[0]).toBe("# FlashTransAI");
    expect(txt).toMatch(/\n> .{40,}\n/); // blockquote summary
    expect(txt).toContain("## Key pages");
    const links = [...txt.matchAll(/^- \[([^\]]+)\]\((https?:\/\/[^)]+)\)(?::\s*(.+))?$/gm)];
    expect(links.length).toBeGreaterThanOrEqual(10);
    for (const path of [
      "/en/facts/",
      "/en/download/",
      "/en/faq/",
      "/en/guides/weak-pc-offline-ai-model/",
      "/llms-full.txt",
    ]) {
      expect(links.map((l) => l[2])).toContain(`${site}${path}`);
    }
    expect(txt).toContain(latest.version);
  });

  it("AC-016-90: on the built Download page the SoftwareApplication version and date are those of downloads.json", () => {
    for (const prefix of ["", "/en", "/ja"]) {
      const app = jsonLd(page(`${prefix}/download/`)).find((n) => n["@type"] === "SoftwareApplication")!;
      expect(app.softwareVersion).toBe(downloadsData.version);
      if (downloadsData.releasedAt) expect(app.datePublished).toBe(downloadsData.releasedAt);
      else expect(app).not.toHaveProperty("datePublished");
    }
  });

  it("AC-016-63: llms.txt lists the English About page once, llms-full.txt has an About block before Help in every language", () => {
    const en = UI_STRINGS.en.meta.about;
    const line = `- [${en.h1}](${absolute(localePath("en", "/about/"))}): ${en.description}`;
    expect(
      readDist("llms.txt")
        .split("\n")
        .filter((l) => l === line),
    ).toHaveLength(1);
    const full = readDist("llms-full.txt");
    for (const lang of LANGS) {
      const t = UI_STRINGS[lang];
      const start = full.indexOf(`# ${LANG_NAMES[lang]} (`);
      const block = full.slice(
        start,
        full.indexOf("\n# ", start + 1) < 0 ? undefined : full.indexOf("\n# ", start + 1),
      );
      const aboutAt = block.indexOf(`\n## ${t.meta.about.h1}\n`);
      const helpAt = block.indexOf(`\n## ${t.meta.help.h1}\n`);
      expect(aboutAt, lang).toBeGreaterThan(-1);
      expect(aboutAt, lang).toBeLessThan(helpAt);
      expect(block.slice(aboutAt, helpAt), lang).toContain(t.about.who);
    }
  });

  it("AC-016-76: the developer sentence says independent developer + GPL-3.0, never 'team', on /facts and in llms-full.txt", () => {
    const full = readDist("llms-full.txt");
    for (const prefix of ["", "/en", "/ja"]) {
      const lang = (prefix.slice(1) || "vi") as "vi" | "en" | "ja";
      const sentence = UI_STRINGS[lang].facts.items.developer;
      const items = [...page(`${prefix}/facts/`).querySelectorAll("[data-facts] li")].map((li) =>
        li.textContent!.trim(),
      );
      expect(items).toContain(sentence);
      expect(full).toContain(sentence);
      expect(sentence).toMatch(/nhà phát triển độc lập|independent developer|個人開発者/iu);
      expect(sentence).toContain("GPL-3.0");
      expect(sentence).not.toMatch(/nhóm|team|チーム/iu);
    }
  });

  it("AC-016-09: /llms-full.txt holds the full text of home, FAQ, facts and guides", () => {
    const full = readDist("llms-full.txt");
    for (const lang of ["vi", "en", "ja"] as const) {
      const t = UI_STRINGS[lang];
      expect(full).toContain(t.hero.lead);
      expect(full).toContain(t.meta.facts.h1);
      expect(full).toContain(product.description[lang]);
      for (const q of page(lang === "vi" ? "/faq/" : `/${lang}/faq/`).querySelectorAll("summary")) {
        expect(full).toContain(q.textContent!.trim());
      }
    }
    for (const g of page("/en/guides/").querySelectorAll("h2")) expect(full).toContain(g.textContent!.trim());
    expect(full).toContain("Qwen3 1.7B");
  });

  it("AC-016-10: /facts, JSON-LD and llms.txt use the same values from product.ts", () => {
    for (const prefix of ["", "/en", "/ja"]) {
      const lang = (prefix.slice(1) || "vi") as "vi" | "en" | "ja";
      const doc = page(`${prefix}/facts/`);
      const facts = doc.querySelector("[data-facts]")!;
      const items = [...facts.querySelectorAll("li")].map((li) => li.textContent!.trim());
      // short self-contained sentences
      expect(items.length).toBeGreaterThanOrEqual(10);
      for (const s of items) expect(s).toMatch(/FlashTransAI/);
      expect(items).toContain(product.description[lang]);
      const app = jsonLd(doc).find((n) => n["@type"] === "SoftwareApplication")!;
      expect(app.softwareVersion).toBe(latest.version);
      expect(facts.getAttribute("data-version")).toBe(latest.version);
      expect(app.datePublished).toBe(latest.date);
      expect(facts.getAttribute("data-release-date")).toBe(latest.date);
      expect(app.description).toBe(product.description[lang]);
      expect(app.offers).toMatchObject({
        price: product.price.amount,
        priceCurrency: product.price.currency,
      });
      expect(app.operatingSystem).toBe(product.operatingSystems);
      const text = items.join(" ");
      expect(text).toContain(String(requirements.minimum.ramGb));
      expect(text).toContain(latest.version);
      expect(text).toContain(product.developer);
      expect(text).toContain("Qwen3 1.7B");
      // OS versions on /facts and in the requirements table come from product.ts.
      const reqMin = doc.querySelector('[data-tier="minimum"]')!.textContent!;
      for (const v of Object.values(osVersions.minimum)) {
        expect(text).toContain(v);
        expect(reqMin).toContain(v);
        expect(String(app.operatingSystem)).toContain(v);
      }
      expect(Number(product.price.amount) === 0).toBe(true);
      // The home page JSON-LD says the same.
      const home = jsonLd(page(`${prefix}/`)).find((n) => n["@type"] === "SoftwareApplication")!;
      expect(home).toEqual(app);
    }
    expect(readDist("llms.txt")).toContain(`${latest.version} (${latest.date})`);
  });

  it("AC-016-10: FAQ and guides quote the same RAM numbers as product.ts", () => {
    const minRam = `${requirements.minimum.ramGb} GB`;
    const recRam = `${requirements.recommended.ramGb} GB`;
    const modelRam = gb(requirements.minimum.model.ram_required_mb, "en");
    const enFaq = page("/en/faq/").querySelector("main")!.textContent!;
    expect(enFaq).toContain(minRam);
    expect(enFaq).toContain(recRam);
    expect(enFaq).toContain(`about ${modelRam}`);
  });

  it("AC-016-12: robots.txt allows search engines and applies the AI bot policy from seo.config.ts", () => {
    const robots = readDist("robots.txt");
    expect(robots).toMatch(/User-agent: \*\nAllow: \//);
    for (const bot of ["GPTBot", "ClaudeBot", "PerplexityBot", "Google-Extended", "CCBot"]) {
      expect(seo.aiBots[bot]).toBe("allow"); // default: allow, so AI answers can cite us
      expect(robots).toContain(`User-agent: ${bot}\nAllow: /`);
    }
    const custom = robotsTxt({
      site: "https://example.test",
      aiBots: { GPTBot: "disallow", ClaudeBot: "allow" },
    });
    expect(custom).toContain("User-agent: GPTBot\nDisallow: /");
    expect(custom).toContain("User-agent: ClaudeBot\nAllow: /");
    expect(custom).toContain("Sitemap: https://example.test/sitemap.xml");
  });

  it("AC-016-13: one product name, the FlashTrans + orange AI wordmark, one canonical description", () => {
    for (const p of htmlPages()) {
      const doc = page(p);
      const marks = doc.querySelectorAll("[data-wordmark]");
      expect(marks.length, p).toBeGreaterThanOrEqual(1);
      for (const m of marks) {
        expect(m.textContent!.replace(/\s+/g, "")).toBe("FlashTransAI");
        expect(m.querySelector(".ai")?.textContent).toBe("AI");
      }
      const text = doc.body.textContent!;
      // Never "Flash Trans", "FlashTrans AI", "Flashtrans", "FlashTransAi"...
      expect(text, p).not.toMatch(
        /Flash\s+Trans|FlashTrans\s+AI\b|Flashtrans|FlashTransAi\b|FLASHTRANS(?!AI)/,
      );
      expect(doc.querySelector('meta[property="og:site_name"]')?.getAttribute("content")).toBe(
        "FlashTransAI",
      );
    }
    const css = readFileSync(`${ROOT}src/styles/global.css`, "utf8");
    expect(css).toMatch(
      /\.wordmark \.ai \{[^}]*background: var\(--brand-ai\);[^}]*color: var\(--on-brand-ai\);/,
    );
    const tokens = readFileSync(`${ROOT}src/shared/tokens.css`, "utf8");
    expect(tokens).toMatch(/--on-brand-ai:\s*#fff/i);
    // The canonical description is declared once and reused.
    for (const lang of ["vi", "en", "ja"] as const) {
      const home = jsonLd(page(lang === "vi" ? "/" : `/${lang}/`)).find(
        (n) => n["@type"] === "SoftwareApplication",
      );
      expect(home?.description).toBe(product.description[lang]);
    }
  });

  it("AC-016-26: requirements go into JSON-LD (operatingSystem, memory, storage, processor)", () => {
    const app = jsonLd(page("/download/")).find((n) => n["@type"] === "SoftwareApplication")!;
    expect(app).toMatchObject(schemaRequirements());
    expect(app.memoryRequirements).toContain(`${requirements.minimum.ramGb} GB`);
  });
});

describe("SPEC-016 answer-first content", () => {
  // Word limit can be checked automatically for space-separated languages (vi, en);
  // Japanese is reviewed by hand (manual checklist).
  const words = (s: string) => s.trim().split(/\s+/).length;
  const firstSentence = (s: string) => s.trim().split(/(?<=[.!?])\s/)[0];

  it("AC-016-11: FAQ answers and guides open with a direct answer of ≤ 50 words and show an updated date", () => {
    for (const prefix of ["", "/en"]) {
      const faq = page(`${prefix}/faq/`);
      expect(faq.querySelector(".updated")?.textContent).toMatch(/\d/);
      for (const a of faq.querySelectorAll(".answer")) {
        const first = a.querySelector("p")!.textContent!;
        expect(words(firstSentence(first)), first).toBeLessThanOrEqual(50);
      }
      for (const g of page(`${prefix}/guides/`).querySelectorAll(".list-cards a h2")) {
        const href = g.closest("a")!.getAttribute("href")!;
        const doc = page(href);
        const answer = doc.querySelector("[data-answer]")!;
        expect(answer, href).not.toBeNull();
        // the direct answer is the first paragraph of the article
        expect(doc.querySelector("article.prose > p")).toBe(answer);
        expect(words(answer.textContent!), href).toBeLessThanOrEqual(50);
        expect(doc.querySelector(".updated")?.textContent, href).toMatch(/\d/);
      }
    }
    for (const g of page("/ja/guides/").querySelectorAll(".list-cards a")) {
      expect(page(g.getAttribute("href")!).querySelector("[data-answer]")).not.toBeNull();
    }
  });
});
