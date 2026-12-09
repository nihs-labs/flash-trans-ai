// Helpers to read the built site (`landing-page/dist/`) in tests.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { Window } from "happy-dom";

export const DIST = fileURLToPath(new URL("../../dist/", import.meta.url));
export const ROOT = fileURLToPath(new URL("../../", import.meta.url));

export function walk(dir: string, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) walk(full, out);
    else out.push(full);
  }
  return out;
}

export const distFiles = () => walk(DIST).map((f) => relative(DIST, f).split(sep).join("/"));

/** URL path of every HTML page, e.g. `/`, `/en/download/`. */
export const htmlPages = () =>
  distFiles()
    .filter((f) => f.endsWith("index.html"))
    .map((f) => `/${f.replace(/index\.html$/, "")}`)
    .sort();

export const readDist = (path: string) => readFileSync(join(DIST, path), "utf8");

const window = new Window({ settings: { disableJavaScriptEvaluation: true, disableCSSFileLoading: true } });
const cache = new Map<string, Document>();

/** Parsed page (scripts are NOT executed: this is what a bot without JS sees). */
export function page(path: string): Document {
  let doc = cache.get(path);
  if (!doc) {
    const html = readDist(`${path.replace(/^\//, "")}index.html`);
    doc = new window.DOMParser().parseFromString(html, "text/html") as unknown as Document;
    cache.set(path, doc);
  }
  return doc;
}

export const meta = (doc: Document, sel: string) => doc.querySelector(sel)?.getAttribute("content") ?? null;

export interface LdNode {
  "@type": string;
  [k: string]: unknown;
}
export function jsonLd(doc: Document): LdNode[] {
  return [...doc.querySelectorAll('script[type="application/ld+json"]')].flatMap((s) => {
    const data = JSON.parse(s.textContent ?? "{}") as { "@graph"?: LdNode[] } & LdNode;
    return data["@graph"] ?? [data];
  });
}

export const langOf = (path: string) =>
  path.startsWith("/en/") ? "en" : path.startsWith("/ja/") ? "ja" : "vi";
export const stripLang = (path: string) => path.replace(/^\/(en|ja)(?=\/)/, "") || "/";
