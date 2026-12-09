// SPEC-023 §4.5 — user documentation `/help/`, checked on the built site (dist/) and on the sources.
import { readFileSync } from "node:fs";
import { relative } from "node:path";
import { describe, expect, it } from "vitest";
import catalog from "../data/model-catalog.json";
import seo from "../../seo.config";
import { product, requirements } from "../data/product";
import { shortcuts, shortcutForms } from "../data/shortcuts";
import { LANGS, localePath, type Lang } from "../i18n/langs";
import { PAGE_PATHS, formatDate, ui } from "../i18n/ui";
import { ROOT, htmlPages, page, readDist, stripLang, walk } from "./dist";

const SLUGS = ["install", "permissions", "choose-model", "shortcuts", "troubleshooting", "privacy"] as const;
const pages = htmlPages();
const site = seo.site.replace(/\/+$/, "");
const helpPath = (lang: Lang, slug?: string) => localePath(lang, `/help/${slug ? `${slug}/` : ""}`);
const doc = (lang: Lang, slug: string) => page(helpPath(lang, slug));
const ids = (d: Document) =>
  [...d.querySelectorAll("main h2, main h3")].map((h) => h.getAttribute("id") ?? "");
const mainText = (d: Document) => d.querySelector("main")!.textContent!.replace(/\s+/g, " ");

/** Text of the section that starts at `<h2 id="id">` and runs to the next h2. */
function section(d: Document, id: string): string {
  const h = d.getElementById(id);
  if (!h) return "";
  let out = "";
  for (let el = h.nextElementSibling; el && el.tagName !== "H2"; el = el.nextElementSibling) {
    out += ` ${el.textContent}`;
  }
  return out.replace(/\s+/g, " ");
}

const SRC = `${ROOT}src/`;
const contentFiles = (sub: string) =>
  walk(`${SRC}content/${sub}`)
    .filter((f) => f.endsWith(".md"))
    .map((f) => relative(ROOT, f));
const lines = (file: string) => readFileSync(`${ROOT}${file}`, "utf8").split("\n");

describe("SPEC-023 help pages (dist)", () => {
  it("AC-023-44: 6 help pages × vi / en / ja with the same slugs, plus an index page per language", () => {
    for (const lang of LANGS) {
      expect(pages, `index ${lang}`).toContain(helpPath(lang));
      for (const slug of SLUGS) expect(pages, `${lang} ${slug}`).toContain(helpPath(lang, slug));
    }
    const help = pages.filter((p) => stripLang(p).startsWith("/help/"));
    expect(help).toHaveLength(3 * (SLUGS.length + 1));
    // The index links to every page.
    for (const lang of LANGS) {
      const links = [...page(helpPath(lang)).querySelectorAll("main a")].map((a) => a.getAttribute("href"));
      for (const slug of SLUGS) expect(links).toContain(helpPath(lang, slug));
    }
  });

  it("AC-023-45: same number of h2 / h3 and the same hand-written anchor ids in vi / en / ja", () => {
    for (const slug of SLUGS) {
      const base = doc("vi", slug);
      const expected = ids(base);
      expect(expected.length, slug).toBeGreaterThan(0);
      for (const id of expected) expect(id, `${slug}: heading without id`).not.toBe("");
      const tags = (d: Document) => [...d.querySelectorAll("main h2, main h3")].map((h) => h.tagName);
      for (const lang of ["en", "ja"] as const) {
        const d = doc(lang, slug);
        expect(tags(d), `${lang}/${slug} heading levels`).toEqual(tags(base));
        expect(ids(d), `${lang}/${slug} anchors`).toEqual(expected);
      }
    }
  });

  it("AC-023-46: en and ja help pages contain no Vietnamese-only characters, except allow-listed app labels", () => {
    // en / ja pages quote the labels of the app in that language (SPEC-030); only the language name is allowed.
    const allowed = ["Tiếng Việt"];
    const vietnamese =
      /[ăâđêôơưĂÂĐÊÔƠƯàáảãạằắẳẵặầấẩẫậèéẻẽẹềếểễệìíỉĩịòóỏõọồốổỗộờớởỡợùúủũụừứửữựỳýỷỹỵÀÁẢÃẠẰẮẲẴẶẦẤẨẪẬÈÉẺẼẸỀẾỂỄỆÌÍỈĨỊÒÓỎÕỌỒỐỔỖỘỜỚỞỠỢÙÚỦŨỤỪỨỬỮỰỲÝỶỸỴ]/g;
    for (const lang of ["en", "ja"] as const) {
      for (const slug of [undefined, ...SLUGS]) {
        let text = mainText(slug ? doc(lang, slug) : page(helpPath(lang)));
        for (const a of [...allowed].sort((x, y) => y.length - x.length)) text = text.split(a).join(" ");
        expect(text.match(vietnamese) ?? [], `${lang}/${slug ?? "index"}`).toEqual([]);
      }
    }
  });

  it('AC-023-44: stale app strings and the "UI only in Vietnamese" sentence are gone from every help page', () => {
    const stale = [
      /Không khuyến nghị cho máy này/,
      /chỉ có tiếng Việt/,
      /Vietnamese only/i,
      /ベトナム語のみ/,
    ];
    for (const lang of LANGS) {
      for (const slug of SLUGS) {
        const src = readFileSync(`${SRC}content/help/${lang}/${slug}.md`, "utf8");
        for (const re of stale) expect(src, `${lang}/${slug} ${re}`).not.toMatch(re);
      }
    }
  });

  it("AC-023-44: help content wraps long inline code so none of the 18 pages overflows a 375 px viewport", () => {
    // No browser in the landing-page toolchain: check the rule that prevents the overflow,
    // and that every help page uses the `.prose.help` container the rule applies to.
    const css = readFileSync(`${SRC}styles/global.css`, "utf8");
    const rule = /\.prose\.help code \{([^}]*)\}/.exec(css)?.[1] ?? "";
    expect(rule).toMatch(/overflow-wrap:\s*anywhere/);
    expect(/\.prose\.help li,\s*\.prose\.help p \{([^}]*)\}/.exec(css)?.[1] ?? "").toMatch(
      /overflow-wrap:\s*anywhere/,
    );
    for (const lang of LANGS) {
      for (const slug of SLUGS) {
        expect(doc(lang, slug).querySelector("article.prose.help"), `${lang}/${slug}`).not.toBeNull();
      }
    }
  });

  it("AC-023-47: permissions has macos-screen-recording (reopen the app), windows-ocr-language-pack and linux-wayland", () => {
    const reopen = { vi: /mở lại/, en: /open it again|reopen/, ja: /開き直/ };
    for (const lang of LANGS) {
      const d = doc(lang, "permissions");
      for (const id of ["macos-screen-recording", "windows-ocr-language-pack", "linux-wayland"])
        expect(d.getElementById(id), `${lang} #${id}`).not.toBeNull();
      expect(section(d, "macos-screen-recording"), lang).toMatch(reopen[lang]);
      expect(section(d, "windows-ocr-language-pack"), lang).toContain("ms-settings:regionlanguage");
      expect(section(d, "linux-wayland"), lang).toContain("Panel");
    }
  });

  it("AC-023-48: troubleshooting has all 11 anchors", () => {
    const required = [
      "no-text-detected",
      "vietnamese-diacritics-linux",
      "windows-ocr-language-pack",
      "permission-denied",
      "model-download-failed",
      "checksum-mismatch",
      "not-enough-ram",
      "slow-translation",
      "multi-monitor-hidpi",
      "overlay-reads-itself",
      "update-failed",
    ];
    for (const lang of LANGS) {
      const d = doc(lang, "troubleshooting");
      for (const id of required) expect(d.getElementById(id), `${lang} #${id}`).not.toBeNull();
    }
  });

  it("AC-023-49: install has macos / windows / linux / verify-sha256 and links to /download/ in the same language", () => {
    for (const lang of LANGS) {
      const d = doc(lang, "install");
      for (const id of ["macos", "windows", "linux", "verify-sha256"])
        expect(d.getElementById(id), `${lang} #${id}`).not.toBeNull();
      const links = [...d.querySelectorAll("main a")].map((a) => a.getAttribute("href"));
      expect(links, lang).toContain(localePath(lang, PAGE_PATHS.download));
    }
  });

  it("AC-023-51: the shortcuts table lists every shortcuts.json entry in mac and PC form, with the Windows note", () => {
    for (const lang of LANGS) {
      const d = doc(lang, "shortcuts");
      const rows = [...d.querySelectorAll("table[data-shortcuts] tbody tr")];
      expect(rows.map((r) => r.getAttribute("data-shortcut"))).toEqual(shortcuts.map((s) => s.id));
      for (const s of shortcuts) {
        const kbd = [...d.querySelectorAll(`tr[data-shortcut="${s.id}"] kbd`)].map((k) => k.textContent);
        expect(kbd, `${lang} ${s.id}`).toEqual([s.mac, s.other]);
      }
      const note = d.querySelector("[data-pinned-note]")?.textContent ?? "";
      expect(note, lang).toContain("Ctrl+Alt+1…9");
      expect(note, lang).toContain("Windows");
      const pinned = shortcuts.find((s) => s.id === "pinned_regions")!;
      expect(pinned.default).toEqual({ macos: true, windows: false, linux: true });
    }
  });

  it("AC-023-54: the model table lists every translate model of the catalog with RAM and download size from it", () => {
    type M = { id: string; kind: string; ram_required_mb: number; files: { size: number }[] };
    const models = (catalog as { models: M[] }).models.filter((m) => m.kind === "translate");
    expect(models.length).toBeGreaterThan(0);
    const fmt = (v: number, lang: Lang) => {
      const r = String(Math.round(v * 10) / 10);
      return `${lang === "vi" ? r.replace(".", ",") : r} GB`;
    };
    for (const lang of LANGS) {
      const rows = [...doc(lang, "choose-model").querySelectorAll("table[data-models] tbody tr")];
      expect(rows.map((r) => r.getAttribute("data-model")).sort(), lang).toEqual(
        models.map((m) => m.id).sort(),
      );
      for (const m of models) {
        const row = doc(lang, "choose-model").querySelector(`tr[data-model="${m.id}"]`)!;
        const total = m.files.reduce((sum, f) => sum + f.size, 0);
        expect(row.querySelector("[data-ram]")?.textContent, `${lang} ${m.id} RAM`).toBe(
          fmt(m.ram_required_mb / 1000, lang),
        );
        expect(row.querySelector("[data-download]")?.textContent, `${lang} ${m.id} download`).toBe(
          fmt(total / 1e9, lang),
        );
      }
    }
  });

  it("AC-023-56: privacy has screen-content and 3 network anchors and no license section", () => {
    for (const lang of LANGS) {
      const d = doc(lang, "privacy");
      const all = ids(d);
      expect(all, lang).toContain("screen-content");
      const network = all.filter((id) => /download|update|license|network|activation/.test(id));
      expect(network.sort(), lang).toEqual(["app-update", "model-download", "other-network"]);
      expect(d.getElementById("license-activation"), lang).toBeNull();
    }
  });

  it("AC-023-58: internal links and #anchors in /help/, /guides/ and /faq/ point to real pages and ids", () => {
    const set = new Set(pages);
    const broken: string[] = [];
    const scope = pages.filter((p) => /^\/(help|guides|faq)\//.test(stripLang(p)));
    expect(scope.length).toBeGreaterThanOrEqual(3 * (SLUGS.length + 1 + 4 + 1));
    for (const p of scope) {
      const d = page(p);
      for (const a of d.querySelectorAll("a[href]")) {
        const href = a.getAttribute("href")!;
        if (/^(https?:|mailto:|tel:)/.test(href)) continue;
        const [path, frag] = href.split("#");
        const target = path === "" ? p : new URL(path, `https://x${p}`).pathname;
        if (!/\.\w+$/.test(target) && !set.has(target)) {
          broken.push(`${p} → ${href} (no such page)`);
          continue;
        }
        if (frag && set.has(target) && !page(target).getElementById(frag))
          broken.push(`${p} → ${href} (no such anchor)`);
      }
    }
    expect(broken).toEqual([]);
  });

  it("AC-023-59: the link check in landing.yml scans every built page (including /help/) and fails on errors", () => {
    const wf = readFileSync(`${ROOT}../.github/workflows/landing.yml`, "utf8");
    expect(wf).toContain("lycheeverse/lychee-action");
    expect(wf).toContain('"landing-page/dist/**/*.html"');
    expect(wf).toMatch(/fail:\s*true/);
    // External links in help pages must be plain https (lychee does not check other schemes).
    for (const lang of LANGS) {
      for (const slug of SLUGS) {
        for (const a of doc(lang, slug).querySelectorAll("main a[href]")) {
          const href = a.getAttribute("href")!;
          if (/^[a-z][a-z0-9+.-]*:/i.test(href)) expect(href, `${lang}/${slug}`).toMatch(/^https:\/\//);
        }
      }
    }
  });

  it("AC-023-60: the weak-pc guide links to /help/choose-model/ in its own language", () => {
    for (const lang of LANGS) {
      const d = page(localePath(lang, "/guides/weak-pc-offline-ai-model/"));
      const links = [...d.querySelectorAll("article a")].map((a) => a.getAttribute("href"));
      expect(links, lang).toContain(helpPath(lang, "choose-model"));
    }
  });

  it("AC-023-61: help pages are in sitemap.xml with vi / en / ja / x-default and in llms-full.txt", () => {
    const xml = readDist("sitemap.xml");
    const full = readDist("llms-full.txt");
    const txt = readDist("llms.txt");
    for (const lang of LANGS) {
      for (const slug of [undefined, ...SLUGS]) {
        const url = `${site}${helpPath(lang, slug)}`;
        const entry = xml.split("<url>").find((u) => u.startsWith(`<loc>${url}</loc>`));
        expect(entry, url).toBeTruthy();
        for (const hl of ["vi", "en", "ja", "x-default"])
          expect(entry, `${url} ${hl}`).toContain(`hreflang="${hl}"`);
      }
      expect(full, lang).toContain(ui(lang).meta.help.h1);
      for (const slug of SLUGS) {
        const title = /^title: "(.*)"$/m.exec(
          readFileSync(`${SRC}content/help/${lang}/${slug}.md`, "utf8"),
        )![1];
        expect(full, `${lang}/${slug}`).toContain(title);
      }
    }
    expect(txt).toContain("/en/help/");
  });

  it("AC-023-62: every help page has an `updated` date (YYYY-MM-DD) in its front matter and shows it", () => {
    for (const lang of LANGS) {
      for (const slug of SLUGS) {
        const src = readFileSync(`${SRC}content/help/${lang}/${slug}.md`, "utf8");
        const updated = /^updated: "(\d{4}-\d{2}-\d{2})"$/m.exec(src)?.[1];
        expect(updated, `${lang}/${slug} front matter`).toBeTruthy();
        const shown = doc(lang, slug).querySelector(".updated")?.textContent ?? "";
        expect(shown, `${lang}/${slug}`).toContain(formatDate(updated!, lang));
      }
    }
  });
});

describe("SPEC-023 help sources", () => {
  it("AC-023-52: every shortcut-like string in the content and ui.ts is one of the default shortcuts", () => {
    const allowed = new Set(shortcutForms());
    const mac = /[⌘⇧⌥⌃]+[A-Za-z0-9…]+/g;
    const pc = /\b(?:Ctrl|Cmd|Alt|Shift|Control|Option)(?:\+[A-Za-z0-9…↑↓←→]+)+/g;
    const files = [...contentFiles(""), "src/i18n/ui.ts"];
    const offenders: string[] = [];
    let found = 0;
    for (const f of files) {
      lines(f).forEach((line, i) => {
        for (const m of [...line.matchAll(mac), ...line.matchAll(pc)]) {
          found++;
          if (!allowed.has(m[0])) offenders.push(`${f}:${i + 1}: ${m[0]}`);
        }
      });
    }
    expect(found).toBeGreaterThan(0);
    expect(offenders).toEqual([]);
  });

  it("AC-023-53: product.hotkey equals the select_region shortcut in shortcuts.json", () => {
    const select = shortcuts.find((s) => s.id === "select_region")!;
    expect(product.hotkey).toEqual({ mac: select.mac, other: select.other });
  });

  it("AC-023-55: every `<n> GB` in guides, faq, help and legal comes from the model catalog or product.ts", () => {
    type M = { ram_required_mb: number; files: { size: number }[] };
    const models = (catalog as { models: M[] }).models;
    const round = (v: number) => Math.round(v * 10) / 10;
    const allowed = new Set<number>([
      requirements.minimum.ramGb,
      requirements.minimum.diskGb,
      requirements.recommended.ramGb,
      requirements.recommended.diskGb,
    ]);
    for (const m of models) {
      allowed.add(round(m.ram_required_mb / 1000));
      allowed.add(round(m.files.reduce((sum, f) => sum + f.size, 0) / 1e9));
    }
    const offenders: string[] = [];
    let found = 0;
    for (const f of ["guides", "faq", "help", "legal"].flatMap(contentFiles)) {
      lines(f).forEach((line, i) => {
        for (const m of line.matchAll(/(\d+(?:[.,]\d+)?)\s?GB\b/g)) {
          found++;
          if (!allowed.has(parseFloat(m[1].replace(",", ".")))) offenders.push(`${f}:${i + 1}: ${m[0]}`);
        }
      });
    }
    expect(found).toBeGreaterThan(0);
    expect(offenders).toEqual([]);
  });

  it("AC-023-57: FAQ 06-privacy names the 3 network uses in each language and links to /help/privacy/", () => {
    const keywords = {
      vi: [/tải model/, /bản cập nhật/, /Hugging Face/, /GitHub Releases/],
      en: [/download models/, /updates/, /Hugging Face/, /GitHub Releases/],
      ja: [/モデルのダウンロード/, /アップデート/, /Hugging Face/, /GitHub Releases/],
    };
    for (const lang of LANGS) {
      const d = page(localePath(lang, PAGE_PATHS.faq)).getElementById("06-privacy")!;
      expect(d, lang).not.toBeNull();
      const text = d.textContent!;
      for (const k of keywords[lang]) expect(text, `${lang} ${k}`).toMatch(k);
      expect(text, lang).not.toContain("device_hash");
      expect([...d.querySelectorAll("a")].map((a) => a.getAttribute("href"))).toContain(
        helpPath(lang, "privacy"),
      );
    }
  });
});
