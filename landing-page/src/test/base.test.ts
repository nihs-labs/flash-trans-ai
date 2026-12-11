// Sub-path: the site works when served from a sub-path (GitHub Pages: /flash-trans-ai/).
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { normalizeBase } from "../../seo.config";
import { stripBase, withBase } from "../lib/base";
import { remarkBaseLinks } from "../lib/remark-base";
import { robotsTxt } from "../lib/robots";

const BASE = "/flash-trans-ai/";
const SITE = "https://nihs-labs.github.io";
const ROOT = fileURLToPath(new URL("../..", import.meta.url));

describe("Sub-path: base helpers", () => {
  it("Sub-path: normalizeBase gives a leading and trailing slash, unset = /", () => {
    expect(normalizeBase("")).toBe("/");
    expect(normalizeBase("/")).toBe("/");
    expect(normalizeBase("flash-trans-ai")).toBe(BASE);
    expect(normalizeBase("/flash-trans-ai/")).toBe(BASE);
  });
  it("Sub-path: withBase prefixes root-absolute paths only, idempotent", () => {
    expect(withBase("/x/", BASE)).toBe("/flash-trans-ai/x/");
    expect(withBase("/", BASE)).toBe(BASE);
    expect(withBase("/flash-trans-ai/x/", BASE)).toBe("/flash-trans-ai/x/");
    expect(withBase("https://a.b/x", BASE)).toBe("https://a.b/x");
    expect(withBase("#a", BASE)).toBe("#a");
    expect(withBase("//cdn/x", BASE)).toBe("//cdn/x");
    expect(withBase("/x/", "/")).toBe("/x/");
  });
  it("Sub-path: stripBase inverts withBase", () => {
    expect(stripBase("/flash-trans-ai/en/faq/", BASE)).toBe("/en/faq/");
    expect(stripBase("/flash-trans-ai/", BASE)).toBe("/");
    expect(stripBase("/en/faq/", "/")).toBe("/en/faq/");
  });
  it("Sub-path: remark plugin rewrites root-absolute links and images, not external", () => {
    const tree = {
      type: "root",
      children: [
        { type: "link", url: "/help/privacy/#a", children: [{ type: "text" }] },
        { type: "link", url: "https://x.y/z" },
        { type: "image", url: "/img.png" },
      ],
    };
    remarkBaseLinks({ base: BASE })(tree);
    expect(tree.children.map((c) => c.url)).toEqual([
      "/flash-trans-ai/help/privacy/#a",
      "https://x.y/z",
      "/flash-trans-ai/img.png",
    ]);
  });
  it("Sub-path: robots Sitemap line carries the base", () => {
    expect(robotsTxt({ site: SITE, aiBots: {} }, BASE)).toContain(`Sitemap: ${SITE}${BASE}sitemap.xml`);
    expect(robotsTxt({ site: SITE, aiBots: {} })).toContain(`Sitemap: ${SITE}/sitemap.xml`);
  });
});

describe("Sub-path: build with LANDING_BASE", () => {
  const out = mkOut();
  function mkOut(): string {
    return join(mkdtempSync(join(tmpdir(), "flas248-")), "dist");
  }
  const files: string[] = [];
  const walk = (d: string): void => {
    for (const f of readdirSync(d)) {
      const p = join(d, f);
      if (statSync(p).isDirectory()) walk(p);
      else files.push(p);
    }
  };
  const read = (rel: string): string => readFileSync(join(out, rel), "utf8");

  beforeAll(() => {
    execFileSync(process.execPath, ["node_modules/astro/bin/astro.mjs", "build", "--outDir", out], {
      cwd: ROOT,
      stdio: "ignore",
      env: { ...process.env, LANDING_BASE: BASE, LANDING_SITE_URL: SITE },
    });
    walk(out);
  }, 120_000);
  afterAll(() => rmSync(join(out, ".."), { recursive: true, force: true }));

  it("Sub-path: no HTML attribute holds an internal root-absolute URL without the base", () => {
    const bad: string[] = [];
    for (const f of files.filter((x) => x.endsWith(".html"))) {
      const html = readFileSync(f, "utf8");
      for (const m of html.matchAll(/\b(?:href|src|action|data-page)="(\/[^"]*)"/g)) {
        const u = m[1] ?? "";
        if (u.startsWith("//") || u.startsWith(BASE)) continue;
        bad.push(`${f}: ${u}`);
      }
    }
    expect(bad).toEqual([]);
  });

  it("Sub-path: txt / xml outputs have no internal URL without the base", () => {
    const bad: string[] = [];
    for (const f of files.filter((x) => /\.(txt|xml)$/.test(x))) {
      const t = readFileSync(f, "utf8");
      for (const m of t.matchAll(/\]\((\/[^)]*)\)|(?:href|<loc>)="?(\/[^"<\s]*)/g))
        bad.push(`${f}: ${m[1] ?? m[2]}`);
      for (const m of t.matchAll(/https:\/\/nihs-labs\.github\.io(\/[^\s)"<]*)/g)) {
        if (!(m[1] ?? "").startsWith(BASE)) bad.push(`${f}: ${m[0]}`);
      }
    }
    expect(bad).toEqual([]);
  });

  it("Sub-path: canonical, hreflang, og:image and JSON-LD use the Pages origin + base", () => {
    const html = read("en/faq/index.html");
    expect(html).toContain(`rel="canonical" href="${SITE}${BASE}en/faq/"`);
    for (const l of ["vi", "ja"]) expect(html).toContain(`hreflang="${l}"`);
    const alts = [...html.matchAll(/rel="alternate" hreflang="[^"]+" href="([^"]+)"/g)].map(
      (m) => m[1] ?? "",
    );
    expect(alts.length).toBe(4);
    for (const a of alts) expect(a.startsWith(`${SITE}${BASE}`)).toBe(true);
    expect(html).toContain(`${SITE}${BASE}og/en/faq.png`);
    expect(html).toContain(`href="${BASE}favicon.svg"`);
    const ld = [...html.matchAll(/"(?:url|@id|logo)":"(https?:[^"]+)"/g)].map((m) => m[1] ?? "");
    expect(ld.length).toBeGreaterThan(0);
    for (const u of ld) expect(u.startsWith(`${SITE}${BASE}`)).toBe(true);
  });

  it("AC-016-82: with the site base, the 'also for' links and main buttons open the Download page under the base", () => {
    for (const [file, prefix] of [
      ["index.html", ""],
      ["en/index.html", "/en"],
      ["ja/index.html", "/ja"],
    ] as const) {
      const html = read(file);
      const dl = `${BASE.slice(0, -1)}${prefix}/download/`;
      const links = [...html.matchAll(/<a [^>]*href="([^"]+)"[^>]*data-dl-os="(\w+)"/g)];
      expect(links.length, file).toBeGreaterThanOrEqual(6);
      for (const m of links) expect(m[1], file).toBe(`${dl}?os=${m[2]}`);
      const primaries = [...html.matchAll(/<a [^>]*href="([^"]+)"[^>]*data-dl-primary/g)];
      expect(primaries.length, file).toBeGreaterThanOrEqual(2);
      for (const m of primaries) expect(m[1], file).toBe(dl);
    }
    // the OS selectors of the Download page itself keep plain in-page anchors
    expect(read("download/index.html")).toContain('href="#dl-windows"');
  });

  it("Sub-path: sitemap, robots, llms use the base; language switcher and md links too", () => {
    const sm = read("sitemap.xml");
    const locs = [...sm.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1] ?? "");
    expect(locs.length).toBeGreaterThan(10);
    for (const l of locs) expect(l.startsWith(`${SITE}${BASE}`)).toBe(true);
    expect(read("robots.txt")).toContain(`Sitemap: ${SITE}${BASE}sitemap.xml`);
    expect(read("llms.txt")).toContain(`(${SITE}${BASE}`);
    expect(read("llms-full.txt")).toContain(`${SITE}${BASE}`);
    const faq = read("ja/faq/index.html");
    expect(faq).toContain(`href="${BASE}faq/" hreflang="vi"`.replace(' hreflang="vi"', ""));
    expect(faq).toContain(`href="${BASE}ja/help/privacy/`);
    expect(read("404.html")).toContain(`href="${BASE}en/"`);
  });
});
