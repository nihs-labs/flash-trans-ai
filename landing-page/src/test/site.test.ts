// SPEC-016 §4.3 — download, languages, analytics, legal, design and motion (dist + sources).
import { readFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { describe, expect, it } from "vitest";
import {
  OS_LIST,
  assetUrl,
  downloadsData,
  formatSize,
  isVerified,
  releasesUrl,
  resolveBuilds,
  type DownloadFile,
} from "../data/downloads";
import { localePath, type Lang } from "../i18n/langs";
import { PAGE_PATHS, ui } from "../i18n/ui";
import { requirements } from "../data/product";
import { LANG_NAMES } from "../i18n/langs";
import { ROOT, distFiles, htmlPages, langOf, page, readDist, stripLang, walk } from "./dist";

const pages = htmlPages();
const src = (p: string) => readFileSync(`${ROOT}${p}`, "utf8");

/** JavaScript of a page: same-site module files and inline scripts (not JSON data). */
function pageScripts(path: string): string[] {
  const scripts = [...page(path).querySelectorAll("script")].filter(
    (s) => !(s.getAttribute("type") ?? "").includes("json"),
  );
  return scripts.flatMap((s) => {
    const src = s.getAttribute("src");
    if (!src) return [s.textContent ?? ""];
    return src.startsWith("/") ? [readDist(src.slice(1))] : [];
  });
}

describe("SPEC-016 download, languages, analytics, legal (dist)", () => {
  // The committed downloads.json, as the build resolves it without a network check (data verified by `downloads:update`).
  const D = downloadsData;
  const { builds } = resolveBuilds(D, { kind: "unknown" }, () => {});

  it("AC-016-14: installers belong to the release in downloads.json: published files pin its tag, others go to Releases", () => {
    expect(builds.length).toBeGreaterThanOrEqual(OS_LIST.length);
    for (const b of builds)
      expect(b.href, b.file).toBe(
        b.published ? `${releasesUrl}/download/v${D.version}/${b.file}` : releasesUrl,
      );
  });

  it("AC-016-14: a file counts as published without a check only when verified (size and SHA-256), anything else links to Releases", () => {
    const sha = "a".repeat(64);
    const file = (f: Partial<DownloadFile>): DownloadFile => ({
      os: "windows",
      arch: "x86_64",
      file: "FlashTransAI_1.2.3_x64-setup.exe",
      size: null,
      sha256: null,
      ...f,
    });
    const one = (f: DownloadFile) =>
      resolveBuilds(
        { version: "1.2.3", releasedAt: null, repo: D.repo, files: [f] },
        { kind: "unknown" },
        () => {},
      ).builds.find((b) => b.os === "windows" && !b.placeholder)!;
    expect(one(file({ size: 1234, sha256: sha })).href).toBe(
      `${releasesUrl}/download/v1.2.3/FlashTransAI_1.2.3_x64-setup.exe`,
    );
    for (const bad of [
      { size: null, sha256: null },
      { size: 1234, sha256: null },
      { size: 0, sha256: sha },
      { size: 1234, sha256: "abc" },
    ])
      expect(one(file(bad)).href).toBe(releasesUrl);
    expect(assetUrl(D, "x")).toBe(`${releasesUrl}/download/v${D.version}/x`);
  });

  it("Downloads: no download link points to a host that does not exist (dl.flashtrans.app)", () => {
    for (const f of distFiles().filter((p) => /\.(html|js|txt|json|xml)$/.test(p)))
      expect(readDist(f), f).not.toContain("dl.flashtrans.app");
    for (const b of builds) expect(b.href.startsWith(releasesUrl)).toBe(true);
  });

  it("AC-016-14: Download page lists every installer with size and SHA-256 and has the 3 OS selectors, without JavaScript", () => {
    for (const prefix of ["", "/en", "/ja"]) {
      const doc = page(`${prefix}/download/`);
      const table = [...doc.querySelectorAll("table[data-builds] a[href]")].map((a) =>
        a.getAttribute("href"),
      );
      for (const b of builds) expect(table, b.file).toContain(b.href);
      const rows = doc.querySelectorAll("table[data-builds] tbody tr");
      expect(rows).toHaveLength(builds.length);
      expect(new Set([...rows].map((r) => r.getAttribute("data-os")))).toEqual(new Set(OS_LIST));
      for (const r of rows) {
        expect(r.querySelector("[data-size]")?.textContent?.trim()).toBeTruthy();
        expect(r.querySelector("[data-sha256]")?.textContent?.trim()).toBeTruthy();
      }
      // One main button and three visible OS selectors (they switch the main button, they are not installer links).
      const block = doc.querySelector("[data-dl]")!;
      expect(block.querySelectorAll("[data-dl-primary]")).toHaveLength(1);
      const selects = [...block.querySelectorAll("[data-dl-select]")];
      expect(selects.map((a) => a.getAttribute("data-dl-select"))).toEqual(OS_LIST);
      expect(selects.every((a) => !a.hasAttribute("hidden"))).toBe(true);
    }
  });

  it("AC-016-16: the language switch goes to the same page in the other language", () => {
    for (const p of pages) {
      const doc = page(p);
      const links = [...doc.querySelectorAll(".lang a")];
      expect(links).toHaveLength(3);
      const base = stripLang(p);
      expect(links.map((a) => a.getAttribute("href"))).toEqual([base, `/en${base}`, `/ja${base}`]);
    }
  });

  it("AC-016-17: no cookies, no consent banner, no unknown tracking scripts", () => {
    const headers = readDist("_headers");
    expect(headers).not.toMatch(/set-cookie/i);
    const allowedHosts = ["static.cloudflareinsights.com", "plausible.io"];
    for (const p of pages) {
      for (const s of page(p).querySelectorAll("script[src]")) {
        const url = s.getAttribute("src")!;
        if (/^https?:/.test(url)) expect(allowedHosts).toContain(new URL(url).host);
      }
      expect(page(p).body.innerHTML).not.toMatch(/cookie-?banner|cookie-?consent/i);
    }
    for (const f of distFiles().filter((x) => x.endsWith(".js"))) {
      const js = readDist(f);
      expect(js, f).not.toMatch(/document\.cookie|google-analytics|googletagmanager|gtag\(|fbq\(/);
    }
  });

  it("AC-016-18: the licenses page lists every source from docs/legal (copy) and the model licenses", () => {
    const legal = readFileSync(`${ROOT}src/content/legal/third-party-data-licenses.md`, "utf8");
    for (const prefix of ["", "/en", "/ja"]) {
      const text = page(`${prefix}/licenses/`).querySelector("main")!.textContent!;
      for (const name of [
        "JMdict",
        "KANJIDIC2",
        "KanjiVG",
        "Unihan",
        "Tatoeba",
        "Wiktionary",
        "UniDic",
        "Lindera",
      ]) {
        expect(legal).toContain(name);
        expect(text).toContain(name);
      }
      for (const lic of [
        "CC BY-SA 4.0",
        "CC BY-SA 3.0",
        "Unicode License v3",
        "CC BY 2.0 FR",
        "MIT",
        "BSD",
        "Apache-2.0",
        "Gemma Terms of Use",
      ]) {
        expect(text).toContain(lic);
      }
    }
  });

  it("AC-016-20: SVG flags with the language name as aria-label + tooltip, current one marked", () => {
    for (const p of pages) {
      const links = [...page(p).querySelectorAll(".lang a")];
      expect(page(p).querySelector(".lang")?.getAttribute("role")).toBe("group");
      for (const a of links) {
        expect(a.querySelector("svg.flag")).not.toBeNull();
        expect(Object.values(LANG_NAMES)).toContain(a.getAttribute("aria-label"));
        expect(a.getAttribute("title")).toBe(a.getAttribute("aria-label"));
        expect(a.textContent).not.toMatch(/\p{Regional_Indicator}/u); // no emoji flags
      }
      const current = links.filter((a) => a.getAttribute("aria-current") === "page");
      expect(current).toHaveLength(1);
      expect(current[0].getAttribute("aria-label")).toBe(LANG_NAMES[langOf(p)]);
    }
    expect(src("src/styles/global.css")).toMatch(
      /\.lang a\[aria-current\] \{\s*box-shadow: 0 0 0 2px var\(--amber\);/,
    );
  });

  it("AC-016-21: download buttons carry an OS icon and the architecture", () => {
    for (const p of ["/", "/download/", "/en/", "/ja/download/"]) {
      const block = page(p).querySelector("[data-dl]")!;
      const primary = block.querySelector("[data-dl-primary]")!;
      expect(primary.querySelectorAll("svg[data-os-icon]").length).toBe(3);
      expect(primary.querySelector("[data-dl-arch]")?.textContent).toMatch(/Apple Silicon|x64/);
      for (const a of block.querySelectorAll("[data-dl-os], [data-dl-select]"))
        expect(a.querySelector("svg[data-os-icon]")).not.toBeNull();
      const targets = JSON.parse(block.getAttribute("data-targets")!) as { arch_label: string }[];
      // There is no Intel Mac build (AC-016-88): macOS is Apple Silicon, the others x64.
      expect(targets.map((t) => t.arch_label)).toContain("Apple Silicon");
      expect(targets.map((t) => t.arch_label)).not.toContain("Intel");
    }
  });
});

describe("SPEC-016 design & motion", () => {
  it("AC-016-19: no raw colours outside the token files; tokens imported from the app", () => {
    const tokenFiles = ["src/styles/web-tokens.css", "src/shared/tokens.css"];
    const offenders: string[] = [];
    for (const f of walk(`${ROOT}src`)) {
      const rel = f.slice(ROOT.length);
      if (tokenFiles.includes(rel) || /\.test\.ts$|\/test\//.test(rel) || !/\.(astro|css|ts|md)$/.test(rel))
        continue;
      const text = readFileSync(f, "utf8").replace(/&#x?[0-9a-f]+;/gi, "");
      for (const m of text.matchAll(/(?<![\w&/])#(?:[0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3,4})(?![\w-])/gi)) {
        offenders.push(`${rel}: ${m[0]}`);
      }
      for (const m of text.matchAll(/\brgba?\(\s*\d/g)) offenders.push(`${rel}: ${m[0]}`);
    }
    expect(offenders).toEqual([]);
    expect(src("src/layouts/Base.astro")).toContain("shared/tokens.css?raw");
    expect(src("src/components/Icon.astro")).toContain("shared/icons/paths");
    // Light by default whatever the OS says (amendment 2026-12-09): no OS media query at all.
    const html = readDist("index.html");
    expect(html).not.toContain("prefers-color-scheme");
    expect(html).toMatch(/:root\[data-theme="dark"\]\s*\{[^}]*--paper:/);
  });

  it("AC-016-22: the demo animates with transform / opacity / clip-path only, ≤ 6KB, passive scroll", () => {
    const demo = src("src/scripts/demo.ts");
    const props = [...demo.matchAll(/\.style\.(\w+)\s*=/g)].map((m) => m[1]);
    expect(new Set(props)).toEqual(new Set(["transform", "opacity", "clipPath"]));
    // Layout properties are only set by measure(), outside the scroll loop.
    const renderBody = demo.slice(demo.indexOf("const render = ()"), demo.indexOf("let raf"));
    expect(renderBody).not.toMatch(/\b(left|top|width|height):\s*`/);
    expect(demo).toMatch(/requestAnimationFrame/);
    expect(demo).toMatch(/IntersectionObserver/);
    const jsBytes = pageScripts("/")
      .filter((js) => js.includes("scaleX("))
      .reduce((n, js) => n + gzipSync(js).length, 0);
    expect(jsBytes).toBeGreaterThan(0);
    expect(jsBytes).toBeLessThanOrEqual(6 * 1024);
    // Captions: no step numbers; the hero has no still image duplicating the demo.
    const home = page("/");
    expect(home.querySelector("#d-cap")?.textContent).not.toMatch(/^\s*\d|[①-⑦]/);
    expect(home.querySelector(".hero img, .hero picture")).toBeNull();
    expect(home.querySelector(".hero-x + .demo")).not.toBeNull();
  });

  it("AC-016-24: reduced motion / no JS shows a static 4-frame storyboard with captions", () => {
    for (const prefix of ["", "/en", "/ja"]) {
      const frames = page(`${prefix}/`).querySelectorAll(".storyboard li.frame");
      expect(frames).toHaveLength(4);
      for (const f of frames) {
        expect(f.querySelector(".scene")).not.toBeNull();
        expect(f.querySelector("b")?.textContent?.trim()).toBeTruthy();
        expect(f.querySelector(".d")?.textContent?.trim()).toBeTruthy();
      }
    }
    const css = src("src/styles/demo.css");
    // Without JS (no `.js` class) the sticky animation is hidden and the storyboard shown.
    expect(css).toMatch(/\.demo-sticky \{\s*display: none;/);
    const reduce = css.slice(css.indexOf("@media (prefers-reduced-motion: reduce)"));
    expect(reduce).toMatch(/\.js \.demo-sticky \{\s*display: none;/);
    expect(reduce).toMatch(/\.js \.demo \{\s*height: auto;/);
    const global = src("src/styles/global.css");
    const g = global.slice(global.indexOf("@media (prefers-reduced-motion: reduce)"));
    expect(g).toMatch(/animation: none !important;/);
    expect(g).toMatch(/transition: none !important;/);
    expect(src("src/scripts/demo.ts")).toMatch(/prefers-reduced-motion: reduce\)"\)\.matches\) return/);
  });

  it("AC-016-25: scroll listeners are passive and animations cause no layout shift", () => {
    for (const f of ["src/scripts/site.ts", "src/scripts/demo.ts"]) {
      for (const m of src(f).matchAll(/addEventListener\("scroll",[^)]*\)/g))
        expect(m[0]).toContain("passive: true");
    }
    // Reveal and demo only use opacity / transform (no layout-affecting transitions).
    const global = src("src/styles/global.css");
    const reveal = global.slice(global.indexOf(".js .reveal {"), global.indexOf(".js .reveal.in"));
    expect(reveal).toMatch(/transition:\s*opacity 0\.6s ease,\s*transform 0\.6s ease;/);
  });

  it("AC-016-23: reveal = fade + 16px slide, ≤ 600ms, staggered 60ms, once; cards lift on hover", () => {
    const global = src("src/styles/global.css");
    expect(global).toMatch(/\.js \.reveal \{\s*opacity: 0;\s*transform: translateY\(16px\);/);
    // Every transition (entrance / hover) is ≤ 600ms.
    for (const t of global.matchAll(/transition:([^;]+);/g)) {
      for (const d of t[1].matchAll(/(\d*\.?\d+)s/g)) expect(Number(d[1]), t[0]).toBeLessThanOrEqual(0.6);
    }
    const site = src("src/scripts/site.ts");
    expect(site).toMatch(/io\.unobserve\(e\.target\)/);
    const delays = [...readDist("index.html").matchAll(/--d:(\d+)ms/g)].map((m) => Number(m[1]));
    expect(delays.length).toBeGreaterThan(6);
    expect(delays.every((d) => d % 60 === 0)).toBe(true);
    expect(global).toMatch(/\.lift:hover \{\s*transform: translateY\(-4px\);/);
  });

  it("AC-016-26: Minimum / Recommended requirements on home, download and facts, from product.ts", () => {
    for (const p of pages.filter((x) => /^\/((en|ja)\/)?(download\/|facts\/)?$/.test(x))) {
      const doc = page(p);
      const tiers = [...doc.querySelectorAll("[data-tier]")].map((t) => t.getAttribute("data-tier"));
      expect(tiers, p).toEqual(["minimum", "recommended"]);
      const min = doc.querySelector('[data-tier="minimum"]')!.textContent!;
      const rec = doc.querySelector('[data-tier="recommended"]')!.textContent!;
      expect(min).toContain(`${requirements.minimum.ramGb} GB`);
      expect(rec).toContain(`${requirements.recommended.ramGb} GB`);
      expect(min).toContain(requirements.minimum.model.name);
      expect(rec).toContain(requirements.recommended.altModel.name);
      expect(doc.querySelectorAll('[data-tier="minimum"] dt')).toHaveLength(6); // OS, CPU, RAM, disk, GPU, network
    }
    expect(pages.filter((x) => /^\/((en|ja)\/)?(download\/|facts\/)?$/.test(x))).toHaveLength(9);
    // RAM of each model comes from the app catalog.
    const catalog = JSON.parse(src("src/data/model-catalog.json")) as {
      models: { id: string; ram_required_mb: number }[];
    };
    const ram = (id: string) => catalog.models.find((m) => m.id === id)!.ram_required_mb;
    expect(requirements.minimum.model.ram_required_mb).toBe(ram("qwen3-1.7b-q4km"));
    expect(requirements.recommended.model.ram_required_mb).toBe(ram("qwen3-4b-2507-q4km"));
  });

  it("AC-016-27: theme button in every page, labelled, and the theme is applied before first paint", () => {
    for (const p of pages) {
      const doc = page(p);
      const btn = doc.querySelector("button#theme-toggle")!;
      expect(btn.getAttribute("type")).toBe("button");
      expect(btn.getAttribute("aria-label")).toBeTruthy();
      expect(btn.getAttribute("title")).toBe(btn.getAttribute("aria-label"));
      expect(btn.getAttribute("data-to-dark")).toBeTruthy();
      expect(btn.getAttribute("data-to-light")).toBeTruthy();
      expect(btn.querySelectorAll("svg")).toHaveLength(2); // sun + moon
      // Inline pre-paint script comes before any stylesheet in <head>.
      const head = doc.head.innerHTML;
      const pre = head.indexOf("ft-theme");
      expect(pre).toBeGreaterThan(-1);
      expect(pre).toBeLessThan(head.indexOf("<style"));
    }
  });

  it("NFR-016-01: total JavaScript on the home page ≤ 30KB gzip", () => {
    const total = pageScripts("/").reduce((n, js) => n + gzipSync(js).length, 0);
    expect(total).toBeGreaterThan(0);
    expect(total).toBeLessThanOrEqual(30 * 1024);
  });
});

// ---------------------------------------------------------------------------------------------
// SPEC-016 §4.5 on the built site. `dist/` is built without LANDING_RELEASE_CHECK, so every page
// shows what downloads.json says (files verified by `downloads:update` link straight to the asset).
// ---------------------------------------------------------------------------------------------
describe("SPEC-016 §4.5 download links (dist)", () => {
  const D = downloadsData;
  const LANGS3: Lang[] = ["vi", "en", "ja"];
  const prefixOf = (lang: Lang) => (lang === "vi" ? "" : `/${lang}`);
  const DL = (lang: Lang) => localePath(lang, PAGE_PATHS.download);
  const direct = (file: string) => `${releasesUrl}/download/v${D.version}/${file}`;
  const targetsOf = (doc: Document) =>
    [...doc.querySelectorAll("[data-dl]")].flatMap(
      (b) =>
        JSON.parse(b.getAttribute("data-targets") ?? "[]") as {
          os: string;
          url: string;
          label: string;
          primary: boolean;
        }[],
    );

  it("AC-016-55: each file on the built page is a direct link when verified, 'coming soon' with the Releases page otherwise", () => {
    for (const lang of LANGS3) {
      const t = ui(lang);
      const doc = page(`${prefixOf(lang)}/download/`);
      for (const f of D.files) {
        const row = [...doc.querySelectorAll("table[data-builds] tbody tr")].find(
          (r) => r.querySelector("[data-file]")?.textContent?.trim() === f.file,
        )!;
        expect(row, f.file).toBeDefined();
        const cell = (sel: string) => row.querySelector(sel)?.textContent?.trim();
        if (isVerified(f)) {
          expect(row.querySelector("a[data-file]")?.getAttribute("href")).toBe(direct(f.file));
          expect([cell("[data-size]"), cell("[data-sha256]")]).toEqual([formatSize(f.size, lang), f.sha256]);
        } else {
          expect(row.querySelector("a[data-soon]")?.getAttribute("href")).toBe(releasesUrl);
          expect(cell("a[data-soon]")).toBe(t.dl.comingSoon);
          expect([cell("[data-size]"), cell("[data-sha256]")]).toEqual([
            t.download.pending,
            t.download.pending,
          ]);
        }
      }
    }
  });

  it("AC-016-58: every download href on every page is a link the rules allow, and no installer link is a latest/ link", () => {
    const bad: string[] = [];
    for (const p of pages) {
      const lang = langOf(p) as Lang;
      const doc = page(p);
      const ids = new Set([...doc.querySelectorAll("[id]")].map((e) => e.getAttribute("id")));
      const allowed = new Set<string>([releasesUrl]);
      for (const f of D.files) if (isVerified(f)) allowed.add(direct(f.file));
      for (const os of OS_LIST) {
        allowed.add(`${localePath(lang, "/help/install/")}#${os}`);
        allowed.add(DL(lang));
        allowed.add(`${DL(lang)}?os=${os}`);
        if (ids.has(`dl-${os}`)) allowed.add(`#dl-${os}`);
      }
      const hrefs = [
        ...doc.querySelectorAll("[data-dl] a[href]:not([data-dl-secondary]), table[data-builds] a[href]"),
      ].map((a) => a.getAttribute("href")!);
      hrefs.push(...targetsOf(doc).map((t) => t.url));
      for (const h of hrefs) if (!allowed.has(h)) bad.push(`${p}: ${h}`);
      // (c) any link into /releases/download/ is the direct URL of a verified file; nothing uses /releases/latest/
      const all = [...doc.querySelectorAll("a[href]")]
        .map((a) => a.getAttribute("href")!)
        .concat(targetsOf(doc).map((t) => t.url));
      for (const h of all) {
        if (h.includes("/releases/latest/")) bad.push(`${p}: latest link ${h}`);
        if (h.includes("/releases/download/") && !D.files.some((f) => isVerified(f) && direct(f.file) === h))
          bad.push(`${p}: ${h}`);
      }
    }
    expect(bad).toEqual([]);
  });

  it("AC-016-61: every page has exactly one footer link to the About page", () => {
    for (const p of pages) {
      const lang = langOf(p) as Lang;
      // (on the About page the language switch also points at its own URL, hence the text check)
      const links = [...page(p).querySelectorAll("footer.site a")].filter(
        (a) =>
          a.getAttribute("href") === localePath(lang, PAGE_PATHS.about) &&
          a.textContent?.trim() === ui(lang).meta.about.h1,
      );
      expect(links, p).toHaveLength(1);
      expect(links[0]!.textContent?.trim(), p).toBe(ui(lang).meta.about.h1);
    }
  });

  it("AC-016-98: every page has one GitHub icon link in the top bar, between the flags and the theme button", () => {
    const repo = JSON.parse(readFileSync(`${ROOT}/src/data/downloads.json`, "utf8")).repo as string;
    for (const p of pages) {
      const lang = langOf(p) as Lang;
      const doc = page(p);
      const links = [...doc.querySelectorAll("header.nav a[data-repo-link]")];
      expect(links, p).toHaveLength(1);
      const a = links[0]!;
      expect(a.getAttribute("href"), p).toBe(repo);
      expect(a.getAttribute("aria-label"), p).toBe(ui(lang).nav.source);
      expect(a.getAttribute("title"), p).toBe(ui(lang).nav.source);
      expect(a.hasAttribute("target"), p).toBe(false);
      expect(a.children.length, p).toBe(1);
      const svg = a.children[0]!;
      expect(svg.tagName.toLowerCase(), p).toBe("svg");
      expect(svg.getAttribute("aria-hidden"), p).toBe("true");
      expect(svg.innerHTML, p).toContain("currentColor");
      expect(a.querySelector("img, script, use, image"), p).toBeNull();
      const kids = [...doc.querySelector("header.nav .wrap")!.children];
      const iLang = kids.findIndex((e) => e.classList.contains("lang"));
      const iLink = kids.indexOf(a);
      const iTheme = kids.findIndex((e) => e.id === "theme-toggle");
      expect(iLang < iLink && iLink < iTheme, p).toBe(true);
    }
  });

  it("AC-016-99: every page has one GitHub text link in the first footer nav", () => {
    const repo = JSON.parse(readFileSync(`${ROOT}/src/data/downloads.json`, "utf8")).repo as string;
    for (const p of pages) {
      const foot = page(p).querySelector("footer.site")!;
      const links = [...foot.querySelectorAll("a[data-repo-link]")];
      expect(links, p).toHaveLength(1);
      expect(links[0]!.textContent?.trim(), p).toBe("GitHub");
      expect(links[0]!.getAttribute("href"), p).toBe(repo);
      expect(links[0]!.closest("nav"), p).toBe(foot.querySelector("nav"));
    }
  });

  it("AC-016-100: Nav and Footer take the repository URL from product.repository", () => {
    for (const f of ["Nav.astro", "Footer.astro"]) {
      const src = readFileSync(`${ROOT}/src/components/${f}`, "utf8");
      expect(src, f).toContain("href={product.repository}");
      expect(src, f).not.toMatch(/github\.com/);
    }
  });

  it("top bar: the language-dependent menu and download button cannot move the flags and buttons", () => {
    const css = readFileSync(`${ROOT}/src/styles/global.css`, "utf8");
    const rule = (sel: string, from = 0) => {
      const i = css.indexOf(`${sel} {`, from);
      return i < 0 ? "" : css.slice(i, css.indexOf("}", i));
    };
    // The download button has one width in vi / en / ja and never shrinks.
    expect(rule(".nav-cta")).toMatch(/min-width: 160px/);
    expect(rule(".nav-cta")).toMatch(/flex: none/);
    expect(rule(".lang")).toMatch(/flex: none/);
    // Below 1160px the menu (its width differs per language, vi ~436px) is hidden and the group sits at the right.
    const mq = css.indexOf("@media (max-width: 1160px)");
    expect(mq).toBeGreaterThan(-1);
    expect(rule(".links", mq)).toMatch(/display: none/);
    expect(rule(".lang", mq)).toMatch(/margin-left: auto/);
    expect(css.slice(mq, css.indexOf("@media", mq + 1))).toMatch(/\.lang \{[^}]*margin-left: auto/);
    // The bar with the 160px button needs ~602px: the button is hidden at 640px and below.
    const mqCta = css.indexOf("@media (max-width: 640px)");
    expect(mqCta).toBeGreaterThan(-1);
    expect(css.slice(mqCta, css.indexOf("@media", mqCta + 1))).toMatch(/\.nav-cta \{[^}]*display: none/);
    // Narrow phones / windows (≤440px, room for a classic scrollbar): compact bar so the theme button fits.
    const mqTight = css.indexOf("@media (max-width: 440px)");
    expect(mqTight).toBeGreaterThan(-1);
    expect(css.slice(mqTight, css.indexOf("@media", mqTight + 1))).toMatch(/\.theme \{[^}]*width: 32px/);
    // Menu labels never wrap to two lines.
    expect(rule(".links a")).toMatch(/white-space: nowrap/);
  });

  it("AC-016-77: the OS selectors in the static HTML are visible, pressed-state buttons that point at the table rows", () => {
    for (const lang of LANGS3) {
      const doc = page(`${prefixOf(lang)}/download/`);
      const selects = [...doc.querySelectorAll("a[data-dl-select]")];
      expect(selects.map((a) => a.getAttribute("data-dl-select"))).toEqual(["macos", "windows", "linux"]);
      const primaryId = doc.querySelector("[data-dl-primary]")!.getAttribute("id");
      expect(primaryId).toBeTruthy();
      for (const a of selects) {
        const os = a.getAttribute("data-dl-select")!;
        expect(a.hasAttribute("hidden"), os).toBe(false);
        expect(a.getAttribute("role")).toBe("button");
        expect(a.getAttribute("aria-pressed")).toBe(os === "macos" ? "true" : "false");
        expect(a.getAttribute("aria-controls")).toBe(primaryId);
        expect(a.querySelector("svg[data-os-icon]")).not.toBeNull();
        const href = a.getAttribute("href")!;
        expect(href).toBe(`#dl-${os}`);
        expect(href).not.toMatch(/github\.com|\/releases|\.(dmg|exe|msi|AppImage|deb)$/);
        expect(doc.querySelectorAll(`[id="dl-${os}"]`), os).toHaveLength(1);
        const first = doc.querySelector(`table[data-builds] tbody tr[data-os="${os}"]`)!;
        expect(first.getAttribute("id")).toBe(`dl-${os}`);
      }
    }
  });

  it("AC-016-82: the home page 'also for' links open the Download page on that OS", () => {
    for (const lang of LANGS3) {
      const doc = page(`${prefixOf(lang)}/`);
      const links = [...doc.querySelectorAll("a[data-dl-os]")];
      expect(links.length).toBeGreaterThanOrEqual(6); // hero + row
      for (const a of links)
        expect(a.getAttribute("href")).toBe(`${DL(lang)}?os=${a.getAttribute("data-dl-os")}`);
      for (const primary of doc.querySelectorAll("a[data-dl-primary]"))
        expect(primary.getAttribute("href")).toBe(DL(lang));
    }
  });

  it("AC-016-88: no Intel Mac build: one fixed sentence in the macOS block and no x64 .dmg anywhere", () => {
    for (const lang of LANGS3) {
      const doc = page(`${prefixOf(lang)}/download/`);
      const notes = doc.querySelectorAll('[data-note="no-mac-intel"]');
      expect(notes).toHaveLength(1);
      expect(notes[0]!.closest('[data-os-block="macos"]')).not.toBeNull();
      expect(notes[0]!.textContent?.trim()).toBe(ui(lang).dl.noMacIntel);
      expect(doc.querySelectorAll('table[data-builds] tr[data-arch="x86_64"][data-os="macos"]')).toHaveLength(
        0,
      );
      const html = readDist(`${prefixOf(lang).slice(1)}${prefixOf(lang) ? "/" : ""}download/index.html`);
      expect(html).not.toContain("_x64.dmg");
    }
  });
});

describe("SPEC-016 §4.5 download data (dist)", () => {
  it("AC-016-14: the version line on the page is the version of downloads.json", () => {
    const D = downloadsData;
    for (const prefix of ["", "/en", "/ja"]) {
      const line = page(`${prefix}/download/`).querySelector("[data-version-line]")?.textContent ?? "";
      expect(line).toContain(D.version);
    }
  });
});
