// OG images (AC-016-05): one 1200×630 PNG per page and language, generated at build time
// with satori (HTML/CSS → SVG) and resvg (SVG → PNG). Colours come from the token files.
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import satori from "satori";
import { Resvg } from "@resvg/resvg-js";
import appTokens from "../shared/tokens.css?raw";
import webTokens from "../styles/web-tokens.css?raw";
import { darkTokens, lightTokens } from "./theme";
import { product } from "../data/product";

export const OG_WIDTH = 1200;
export const OG_HEIGHT = 630;

const require = createRequire(import.meta.url);
const pkgDir = (name: string) => dirname(require.resolve(`${name}/package.json`));

type Font = { name: string; data: Buffer; weight: 400 | 700; style: "normal" };
let baseFonts: Font[] | undefined;
const jpChunks = new Map<number, Buffer>();
/** Same font array object for the same chunk set, so satori's per-array font cache hits. */
const fontSets = new Map<string, Font[]>();
let jpRanges: { index: number; ranges: [number, number][] }[] | undefined;

function loadBaseFonts(): Font[] {
  if (baseFonts) return baseFonts;
  const dir = join(pkgDir("@fontsource/be-vietnam-pro"), "files");
  baseFonts = [];
  for (const weight of [400, 700] as const) {
    for (const subset of ["latin", "latin-ext", "vietnamese"]) {
      baseFonts.push({
        name: "Be Vietnam Pro",
        weight,
        style: "normal",
        data: readFileSync(join(dir, `be-vietnam-pro-${subset}-${weight}-normal.woff`)),
      });
    }
  }
  return baseFonts;
}

/** Noto Sans JP is split in ~120 chunks; load only those covering the text. */
function japaneseFonts(text: string): Font[] {
  const dir = pkgDir("@fontsource/noto-sans-jp");
  if (!jpRanges) {
    const css = readFileSync(join(dir, "700.css"), "utf8");
    jpRanges = [
      ...css.matchAll(/noto-sans-jp-(\d+)-700-normal\.woff\)[^;]*;\s*unicode-range:\s*([^;]+);/g),
    ].map((m) => ({
      index: Number(m[1]),
      ranges: m[2].split(",").map((r) => {
        const [a, b] = r.trim().replace(/^U\+/i, "").split("-");
        return [parseInt(a, 16), parseInt(b ?? a, 16)] as [number, number];
      }),
    }));
  }
  const needed = new Set<number>();
  for (const ch of text) {
    const cp = ch.codePointAt(0)!;
    if (cp < 0x2e80) continue;
    const chunk = jpRanges.find((c) => c.ranges.some(([a, b]) => cp >= a && cp <= b));
    if (chunk) needed.add(chunk.index);
  }
  return [...needed].map((i) => {
    if (!jpChunks.has(i))
      jpChunks.set(i, readFileSync(join(dir, "files", `noto-sans-jp-${i}-700-normal.woff`)));
    return { name: "Noto Sans JP", weight: 700, style: "normal", data: jpChunks.get(i)! };
  });
}

const light = { ...lightTokens(appTokens), ...lightTokens(webTokens) };
const dark = { ...light, ...darkTokens(appTokens), ...darkTokens(webTokens) };
const c = (name: string) => dark[name] ?? light[name] ?? "black";

type Node = { type: string; props: { style?: Record<string, unknown>; children?: unknown } };
const h = (type: string, style: Record<string, unknown>, children?: unknown): Node => ({
  type,
  props: { style, children },
});

export interface OgInput {
  title: string;
  /** Small line above the title (e.g. section name). */
  kicker?: string;
  /** Line at the bottom (site domain). */
  footer: string;
}

/** Bump when the image layout changes, to invalidate the build cache. */
const LAYOUT_VERSION = "1";
const CACHE_DIR = join(process.cwd(), "node_modules", ".cache", "og");

/** Cached by content: a rebuild only renders images whose title, footer or colours changed. */
export async function renderOg(input: OgInput): Promise<Buffer> {
  const key = createHash("sha256")
    .update(JSON.stringify([LAYOUT_VERSION, input, appTokens, webTokens]))
    .digest("hex")
    .slice(0, 24);
  const file = join(CACHE_DIR, `${key}.png`);
  if (existsSync(file)) return readFileSync(file);
  const png = await renderOgUncached(input);
  try {
    mkdirSync(CACHE_DIR, { recursive: true });
    writeFileSync(file, png);
  } catch {
    /* cache is optional */
  }
  return png;
}

async function renderOgUncached({ title, kicker, footer }: OgInput): Promise<Buffer> {
  const text = `${title}${kicker ?? ""}${footer}`;
  const jp = japaneseFonts(text);
  const key = jp
    .map((f) => jpChunks.size && [...jpChunks.entries()].find(([, d]) => d === f.data)?.[0])
    .join(",");
  let fonts = fontSets.get(key);
  if (!fonts) fontSets.set(key, (fonts = [...loadBaseFonts(), ...jp]));
  const size = title.length > 48 ? 58 : title.length > 30 ? 66 : 76;
  const tree = h(
    "div",
    {
      width: OG_WIDTH,
      height: OG_HEIGHT,
      display: "flex",
      flexDirection: "column",
      justifyContent: "space-between",
      padding: "64px 72px",
      color: c("--ink"),
      fontFamily: "Be Vietnam Pro, Noto Sans JP",
      backgroundColor: c("--paper"),
      backgroundImage: `radial-gradient(70% 60% at 50% 110%, ${c("--glow")}, transparent 70%), linear-gradient(180deg, ${c("--hero-top")}, ${c("--hero-mid")})`,
    },
    [
      h("div", { display: "flex", alignItems: "center", fontSize: 40, fontWeight: 700 }, [
        h("div", { display: "flex" }, product.wordmark.text),
        h(
          "div",
          {
            display: "flex",
            marginLeft: 8,
            padding: "4px 10px",
            borderRadius: 8,
            fontSize: 32,
            backgroundColor: c("--brand-ai"),
            color: c("--on-brand-ai"),
          },
          product.wordmark.badge,
        ),
      ]),
      h("div", { display: "flex", flexDirection: "column" }, [
        ...(kicker
          ? [h("div", { display: "flex", fontSize: 26, color: c("--glow-text"), marginBottom: 18 }, kicker)]
          : []),
        h(
          "div",
          {
            display: "flex",
            fontSize: size,
            fontWeight: 700,
            lineHeight: 1.12,
            letterSpacing: -1.5,
            maxWidth: 1040,
          },
          title,
        ),
      ]),
      h("div", { display: "flex", fontSize: 26, color: c("--ink-2") }, footer),
    ],
  );
  const svg = await satori(tree as unknown as Parameters<typeof satori>[0], {
    width: OG_WIDTH,
    height: OG_HEIGHT,
    fonts,
  });
  // satori already turns text into paths: skip resvg's slow system-font scan.
  return new Resvg(svg, { fitTo: { mode: "width", value: OG_WIDTH }, font: { loadSystemFonts: false } })
    .render()
    .asPng();
}
