// SPEC-016 AC-016-64..71, 75: the About page (vi / en / ja) on the built site.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { product, requirements } from "../data/product";
import { repoUrl } from "../data/downloads";
import { LANGS, localePath, type Lang } from "../i18n/langs";
import { PAGE_PATHS, UI_STRINGS } from "../i18n/ui";
import { ROOT, jsonLd, page } from "./dist";

const about = (lang: Lang) => page(localePath(lang, PAGE_PATHS.about));
const section = (lang: Lang, name: string) => about(lang).querySelector(`section[data-about="${name}"]`)!;
const text = (e: Element | null | undefined) => (e?.textContent ?? "").replace(/\s+/g, " ").trim();

// Subset of IT_RE / MEDIA_RE of the positioning rules (src/test/positioning.test.ts has the full ones).
const IT = /(?<![A-Za-z0-9])IT(?![A-Za-z0-9])|đặc tả|specifications?|仕様書|技術資料/u;
const MEDIA =
  /(?<![\p{L}\p{N}])(?:phim|phụ đề|anime|game|movies?|films?|subtitles?|games?|videos?)(?![\p{L}\p{N}])|映画|字幕|アニメ|ゲーム|動画/iu;

/** Statements that the app "never" / "only" uses the network are wrong: it does when the user downloads a model, updates, reports. */
const NO_NET_CLAIM_RE = new RegExp(
  [
    "không (?:bao giờ |hề )?(?:dùng|kết nối|cần) (?:tới |đến )?(?:mạng|internet)",
    "chỉ (?:cần|dùng) (?:mạng |internet )?(?:khi|để|cho)",
    "never (?:uses|connects to|needs) the (?:internet|network)",
    "only (?:uses?|needs?|needed) (?:the )?(?:network|internet) (?:to|when|for)",
    "(?:fully|completely|100%) offline",
    "(?:一切|まったく)(?:通信|ネットワークを使い)",
    "(?:ネットワーク|インターネット|通信)[^。]{0,20}のみ",
  ].join("|"),
  "iu",
);

describe("About page content", () => {
  it("AC-016-64: the 'why' section has its h2, the product's main use, and IT terms but no movie / game words", () => {
    for (const lang of LANGS) {
      const s = section(lang, "why");
      expect(text(s.querySelector("h2"))).toBe(UI_STRINGS[lang].about.why.title);
      expect(text(s)).toContain(product.primaryUse[lang]);
      expect(text(s)).toMatch(IT);
      expect(text(s)).not.toMatch(MEDIA);
    }
  });

  it("AC-016-65: three principles in order, each with a heading and a text, different in every language", () => {
    const seen: Record<string, string[]> = {};
    for (const lang of LANGS) {
      const items = [...section(lang, "principles").querySelectorAll("li")];
      expect(items.map((li) => li.getAttribute("data-principle"))).toEqual(["offline", "cpu", "privacy"]);
      const titles = items.map((li) => text(li.querySelector("h3")));
      expect(new Set(titles).size).toBe(3);
      for (const li of items) {
        const key = li.getAttribute("data-principle")!;
        expect(text(li.querySelector("h3")).length, `${lang} ${key}`).toBeGreaterThan(0);
        expect(text(li.querySelector("p")).length, `${lang} ${key}`).toBeGreaterThanOrEqual(20);
        (seen[key] ??= []).push(text(li));
      }
      expect(text(items[1])).toContain(String(requirements.minimum.ramGb));
    }
    for (const [key, texts] of Object.entries(seen)) expect(new Set(texts).size, key).toBe(3);
  });

  it("AC-016-66: offline and privacy say 'by default' (the app does use the network when the user asks)", () => {
    const words: Record<Lang, RegExp> = { vi: /theo mặc định/i, en: /by default/i, ja: /既定で/ };
    for (const lang of LANGS)
      for (const key of ["offline", "privacy"])
        expect(
          text(section(lang, "principles").querySelector(`li[data-principle="${key}"]`)),
          `${lang} ${key}`,
        ).toMatch(words[lang]);
  });

  it("AC-016-67: the privacy principle links to the privacy policy once", () => {
    for (const lang of LANGS) {
      const links = section(lang, "principles").querySelectorAll('li[data-principle="privacy"] a');
      expect(links).toHaveLength(1);
      expect(links[0]!.getAttribute("href")).toBe(localePath(lang, PAGE_PATHS.privacy));
    }
  });

  it("AC-016-68: the page never claims 'never uses the network' or 'only needs it to ...'", () => {
    for (const lang of LANGS) {
      const doc = about(lang);
      const all = [text(doc.querySelector("main")), doc.querySelector("title")!.textContent!];
      for (const t of all) expect(t, lang).not.toMatch(NO_NET_CLAIM_RE);
    }
  });

  it("AC-016-68: the claim regex catches the wrong sentences and lets the About sentences through", () => {
    for (const bad of [
      "mạng chỉ cần khi tải model",
      "only needs the network to download models",
      "通信はモデルのダウンロード時のみ",
      "FlashTransAI is fully offline",
      "không bao giờ dùng mạng",
    ])
      expect(bad, bad).toMatch(NO_NET_CLAIM_RE);
    for (const lang of LANGS) {
      const p = UI_STRINGS[lang].about.principles;
      for (const t of [p.offline.text, p.privacy.text]) expect(t, t).not.toMatch(NO_NET_CLAIM_RE);
    }
  });

  it("AC-016-69: open source section says GPL-3.0 and links to the repository and the license text", () => {
    for (const lang of LANGS) {
      const s = section(lang, "open-source");
      expect(text(s)).toContain("GPL-3.0");
      const hrefs = [...s.querySelectorAll("a")].map((a) => a.getAttribute("href"));
      expect(hrefs).toContain(repoUrl);
      expect(hrefs).toContain("https://www.gnu.org/licenses/gpl-3.0.html");
    }
  });

  it("AC-016-70: contact is GitHub issues; no e-mail address anywhere on the page", () => {
    for (const lang of LANGS) {
      const doc = about(lang);
      expect(
        [...section(lang, "contact").querySelectorAll("a")].map((a) => a.getAttribute("href")),
      ).toContain(`${repoUrl}/issues`);
      expect(doc.querySelectorAll('a[href^="mailto:"]')).toHaveLength(0);
      expect(text(doc.querySelector("main"))).not.toMatch(/[^\s@]+@[^\s@]+\.[a-z]{2,}/i);
    }
  });

  it("AC-016-71: 'who' says an independent developer and no person is named in the structured data", () => {
    for (const lang of LANGS) {
      expect(text(section(lang, "who").querySelector("p"))).toBe(UI_STRINGS[lang].about.who);
      expect(UI_STRINGS[lang].about.who).toMatch(/nhà phát triển độc lập|independent developer|個人開発者/iu);
      const nodes = jsonLd(about(lang));
      expect(nodes.some((n) => n["@type"] === "Person")).toBe(false);
      for (const n of nodes)
        for (const k of ["founder", "employee", "member", "alumni"]) expect(n, k).not.toHaveProperty(k);
    }
  });

  it("AC-016-75: Lighthouse CI also checks the About page", () => {
    const rc = JSON.parse(readFileSync(`${ROOT}lighthouserc.json`, "utf8")) as {
      ci: { collect: { url: string[] } };
    };
    expect(rc.ci.collect.url).toContain("/about/");
  });
});
