// SPEC-016 §4.3 — download, languages, analytics, legal, design and motion (dist + sources).
import { readFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { describe, expect, it } from "vitest";
import { builds, downloadsVersion, installerUrl, OS_LIST, published, RELEASES_PAGE } from "../data/downloads";
import { snapshotReleases } from "../data/releases";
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
  it("AC-016-14: installers belong to the latest release shown on the site", () => {
    expect(downloadsVersion).toBe(snapshotReleases()[0].version);
    // Published files link to the version-pinned GitHub release asset; unpublished ones to the Releases page.
    for (const b of builds)
      expect(b.url).toBe(
        published(b) ? `${RELEASES_PAGE}/download/v${downloadsVersion}/${b.file}` : RELEASES_PAGE,
      );
  });

  it("Downloads: a published file links to its version-pinned release asset, anything else to the Releases page", () => {
    const sha = "a".repeat(64);
    expect(installerUrl({ file: "X_1.2.3_x64-setup.exe", size: 1234, sha256: sha }, "1.2.3")).toBe(
      `${RELEASES_PAGE}/download/v1.2.3/X_1.2.3_x64-setup.exe`,
    );
    for (const bad of [
      { size: null, sha256: null },
      { size: 1234, sha256: null },
      { size: 0, sha256: sha },
      { size: 1234, sha256: "abc" },
    ])
      expect(installerUrl({ file: "X.dmg", ...bad }, "1.2.3")).toBe(RELEASES_PAGE);
  });

  it("Downloads: no download link points to a host that does not exist (dl.flashtrans.app)", () => {
    for (const f of distFiles().filter((p) => /\.(html|js|txt|json|xml)$/.test(p)))
      expect(readDist(f), f).not.toContain("dl.flashtrans.app");
    for (const b of builds) expect(b.url.startsWith(RELEASES_PAGE)).toBe(true);
  });

  it("AC-016-14: Download page lists all 3 OS installers with size and SHA-256, without JavaScript", () => {
    for (const prefix of ["", "/en", "/ja"]) {
      const doc = page(`${prefix}/download/`);
      const links = [...doc.querySelectorAll("a[href]")].map((a) => a.getAttribute("href"));
      for (const b of builds) expect(links).toContain(b.url);
      const rows = doc.querySelectorAll("table[data-builds] tbody tr");
      expect(rows).toHaveLength(builds.length);
      expect(new Set([...rows].map((r) => r.getAttribute("data-os")))).toEqual(new Set(OS_LIST));
      for (const r of rows) {
        expect(r.querySelector("[data-size]")?.textContent?.trim()).toBeTruthy();
        expect(r.querySelector("[data-sha256]")?.textContent?.trim()).toBeTruthy();
      }
      // Visible download buttons for every OS in the static HTML (macOS primary + the others).
      const block = doc.querySelector("[data-dl]")!;
      const visible = [...block.querySelectorAll("a")].filter((a) => !a.hasAttribute("hidden"));
      expect(visible.map((a) => a.getAttribute("href"))).toEqual(
        expect.arrayContaining(OS_LIST.map((os) => builds.find((b) => b.os === os)!.url)),
      );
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
      expect(primary.querySelector("[data-dl-arch]")?.textContent).toMatch(/Apple Silicon|Intel|x64/);
      for (const a of block.querySelectorAll("[data-dl-os]"))
        expect(a.querySelector("svg[data-os-icon]")).not.toBeNull();
      const targets = JSON.parse(block.getAttribute("data-targets")!) as { arch_label: string }[];
      expect(targets.map((t) => t.arch_label)).toEqual(expect.arrayContaining(["Apple Silicon", "Intel"]));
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
