// SPEC-016 §4.4 — positioning: IT documents first, no promise of "realtime" for movies / games.
// Scans the built site (`dist/`) on the promo page set P. Constants, regexes and text extraction
// are declared once here, exactly as written in the spec (§4.4 conventions, §7 test plan).
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { Window } from "happy-dom";
import seo from "../../seo.config";
import { product } from "../data/product";
import { LANGS, LANG_NAMES, type Lang } from "../i18n/langs";
import { UI_STRINGS } from "../i18n/ui";
import { ROOT, htmlPages, langOf, page, readDist, stripLang } from "./dist";

// ---------------------------------------------------------------------------------------------
// Regexes (spec §4.4). `⟨…⟩` = Unicode word boundary via lookaround (never `\b`).
// ---------------------------------------------------------------------------------------------
const NFC = (s: string) => s.normalize("NFC");
const LB = "(?<![\\p{L}\\p{N}])";
const RB = "(?![\\p{L}\\p{N}])";
const bound = (alts: string) => `${LB}(?:${NFC(alts)})${RB}`;

const IT_TERMS = new RegExp(
  [
    bound("tài liệu kỹ thuật|tài liệu thiết kế|file thiết kế|đặc tả|dự án IT|màn hình hệ thống|log lỗi"),
    bound(
      "technical documents?|technical docs|design documents?|design docs?|specifications?|specs?|system screens?|error logs?",
    ),
    NFC("技術資料|設計書|仕様書|画面仕様|システム画面|エラーログ"), // Japanese: no boundary (particles follow the word)
  ].join("|"),
  "iu",
);
const IT_ABBR = /(?<![A-Za-z0-9])IT(?![A-Za-z0-9])/u; // case-sensitive
// IT_RE = IT_TERMS ∪ IT_ABBR. IT_ABBR is case-sensitive, so the two are matched separately.
const itHits = (s: string): { index: number; text: string }[] => [
  ...[...s.matchAll(new RegExp(IT_TERMS.source, "giu"))].map((m) => ({ index: m.index!, text: m[0] })),
  ...[...s.matchAll(new RegExp(IT_ABBR.source, "gu"))].map((m) => ({ index: m.index!, text: m[0] })),
];

const MEDIA_LATIN = "phim|phụ đề|anime|game|movies?|films?|subtitles?|games?|gamers?|videos?";
const MEDIA_RE = new RegExp(`${bound(MEDIA_LATIN)}|${NFC("映画|字幕|アニメ|ゲーム|動画")}`, "iu");

const REALTIME_RE = new RegExp(
  NFC(
    "realtime|real-time|real time|thời gian thực|ngay lập tức|tức thì|tức thời|instant\\w*|リアルタイム|即座|瞬時|即時",
  ),
  "iu",
);

const LATENCY_RE = new RegExp(
  "[0-9０-９]+(?:[.,][0-9０-９]+)?\\s?(?:(?:ms|mili ?giây|milli ?seconds?|giây|seconds?|secs?|s)(?![\\p{L}\\p{N}])|ミリ秒|秒)",
  "giu",
);

const MEDIA_CTX_RE = new RegExp(
  [
    MEDIA_RE.source,
    bound("câu thoại|lời thoại|hội thoại|khung thoại|video"),
    bound("dialogue|lines? of dialogue|visual novels?|line(?=s? changes?)"),
    NFC("セリフ|台詞|映像|ビデオ|ドラマ|ビジュアルノベル|再生"),
  ].join("|"),
  "iu",
);

const AUTO_RE = new RegExp(
  [
    NFC("tự (?:động )?(?:đổi|cập nhật)|đổi theo|cập nhật theo|ngay khi|mỗi khi"),
    "updates? (?:when|whenever|itself|automatically|as)",
    "keeps? (?:up|updating|following)",
    "follows?(?=\\s*(?:[.,;!]|$)|\\s+(?:the|along)(?![\\p{L}]))",
    "whenever|every time",
    "while [^.,;]{0,25}(?:plays?|playing)",
    NFC(
      "自動で(?:更新|切り替)|に合わせて(?:更新|切り替)|たびに|変われば|変わると|(?:再生|プレイ)中|(?:プレイ|再生|視聴)(?:し)?ながら",
    ),
  ].join("|"),
  "iu",
);

const SENTENCE_SPLIT = /(?<![0-9０-９])\.(?![0-9０-９])|[!?。！？]/u;
const URL_IN_TEXT = /https?:\/\/[^\s)<>"']+/gu;
const MD_LINK_TARGET = /\]\([^)]*\)/gu;
const URL_STRING = /^(?:https?:)?\/\/|^\//u;
const URL_KEYS = new Set([
  "url",
  "@id",
  "item",
  "image",
  "logo",
  "sameAs",
  "downloadUrl",
  "installUrl",
  "screenshot",
  "contentUrl",
]);

/** PROMISE_REGRESSION (AC-016-46): promises that were on the site on 2026-11-28. */
const PROMISE_REGRESSION: string[] = [
  "tự đổi theo phim",
  "tự cập nhật mỗi khi phụ đề đổi",
  "bản dịch tự cập nhật, chạy offline",
  "tự cập nhật khi phụ đề đổi",
  "Phụ đề đổi, bản dịch đổi theo",
  "tự cập nhật theo phim",
  "vùng chọn đổi chữ là bản dịch đổi theo",
  "ngay khi phim đang chạy",
  "ngay khi đang chơi",
  "Bản dịch tự cập nhật khi câu thoại đổi",
  "mỗi khi câu thoại đổi",
  "updates when the subtitle changes",
  "the translation updates itself",
  "updates whenever the subtitle changes",
  "follows the movie",
  "when the text changes, the translation follows",
  "New subtitle, new translation",
  "while the video plays",
  "while you play",
  "whenever the line changes",
  "The translation updates when the line changes",
  "字幕が変わるたびに更新されます",
  "翻訳が自動で更新され",
  "映像に合わせて更新されます",
  "字幕が変わると自動で更新されます",
  "字幕が変われば翻訳も変わる",
  "映画に合わせて更新されます",
  "全画面再生中にそのまま翻訳できます",
  "セリフが変わるたびに",
  "セリフが変わると翻訳も更新されます",
  "プレイしながら翻訳",
  "bản dịch hiện nhanh hơn trong lúc chơi",
  "プレイ中に翻訳が早く出る",
];

// ---------------------------------------------------------------------------------------------
// Matching helpers
// ---------------------------------------------------------------------------------------------
const global = (re: RegExp) => new RegExp(re.source, re.flags.includes("g") ? re.flags : `${re.flags}g`);
const hits = (re: RegExp, s: string): string[] => [...s.matchAll(global(re))].map((m) => m[0]);
const matches = (re: RegExp, s: string) => hits(re, s).length > 0;
const firstIndex = (re: RegExp, s: string) => s.search(new RegExp(re.source, re.flags.replace("g", "")));
const itMatches = (s: string) => itHits(s).length > 0;
const itFirstIndex = (s: string) => Math.min(...itHits(s).map((h) => h.index), Infinity);

const collapse = (s: string) => NFC(s).replace(/\s+/g, " ").trim();
const sentences = (unit: string) =>
  unit
    .split(SENTENCE_SPLIT)
    .map((s) => s.trim())
    .filter(Boolean);
const snippet = (s: string) => (s.length > 140 ? `${s.slice(0, 140)}…` : s);

// ---------------------------------------------------------------------------------------------
// Text units of an HTML page (spec §4.4: "đơn vị chữ")
// ---------------------------------------------------------------------------------------------
const BLOCK_TAGS = [
  "p", "li", "td", "th", "dt", "dd", "h1", "h2", "h3", "h4", "h5", "h6", "summary", "figcaption",
  "blockquote", "caption", "div", "section", "article", "header", "footer", "main", "nav", "aside",
  "figure", "button", "label",
]; // prettier-ignore
const BLOCK_SEL = BLOCK_TAGS.join(",");
const BLOCK = new Set(BLOCK_TAGS.map((t) => t.toUpperCase()));
const SKIP = new Set(["SCRIPT", "STYLE"]);

function textOf(n: Node): string {
  if (n.nodeType === 3) return n.textContent ?? "";
  if (n.nodeType !== 1 || SKIP.has((n as Element).tagName)) return "";
  return [...n.childNodes].map(textOf).join("");
}

function blockUnits(el: Element, out: string[] = []): string[] {
  if (SKIP.has(el.tagName)) return out;
  if (!el.querySelector(BLOCK_SEL)) {
    out.push(collapse(textOf(el)));
    return out;
  }
  let run = "";
  const flush = () => {
    out.push(collapse(run));
    run = "";
  };
  for (const child of [...el.childNodes]) {
    if (child.nodeType === 1) {
      const c = child as Element;
      if (SKIP.has(c.tagName)) continue;
      if (BLOCK.has(c.tagName) || c.querySelector(BLOCK_SEL)) {
        flush();
        blockUnits(c, out);
        continue;
      }
    }
    run += textOf(child);
  }
  flush();
  return out;
}

function jsonStrings(v: unknown, key: string, out: string[]): void {
  if (typeof v === "string") {
    if (!URL_KEYS.has(key) && !URL_STRING.test(v)) out.push(v);
  } else if (Array.isArray(v)) {
    for (const x of v) jsonStrings(x, key, out);
  } else if (v && typeof v === "object") {
    for (const [k, x] of Object.entries(v)) jsonStrings(x, k, out);
  }
}

const META_NAMES = new Set([
  "description",
  "og:title",
  "og:description",
  "twitter:title",
  "twitter:description",
]);

/** Units of a subtree (blocks, aria-label, embedded JSON, JSON-LD). */
function scopeUnits(root: Element): string[] {
  const out = blockUnits(root);
  for (const el of root.querySelectorAll("[aria-label]")) out.push(el.getAttribute("aria-label") ?? "");
  const own = root.getAttribute("aria-label");
  if (own) out.push(own);
  for (const s of root.querySelectorAll(
    'script[type="application/ld+json"], script[type="application/json"]',
  )) {
    jsonStrings(JSON.parse(s.textContent ?? "null"), "", out);
  }
  return out;
}

function cleanUnits(units: string[]): string[] {
  return units
    .map((u) => collapse(u.replace(URL_IN_TEXT, " ").replace(MD_LINK_TARGET, " ")))
    .filter((u) => u.length > 0);
}

/** All text units of a whole page (spec: body blocks, aria-label, title, meta, JSON-LD, embedded JSON). */
function htmlUnits(doc: Document): string[] {
  const out = scopeUnits(doc.body as unknown as Element);
  // JSON / JSON-LD in <head>
  for (const s of doc.head.querySelectorAll(
    'script[type="application/ld+json"], script[type="application/json"]',
  )) {
    jsonStrings(JSON.parse(s.textContent ?? "null"), "", out);
  }
  for (const el of doc.head.querySelectorAll("[aria-label]")) out.push(el.getAttribute("aria-label") ?? "");
  const title = doc.querySelector("title");
  if (title) out.push(title.textContent ?? "");
  for (const m of doc.querySelectorAll("meta")) {
    const name = m.getAttribute("name") ?? m.getAttribute("property") ?? "";
    if (META_NAMES.has(name)) out.push(m.getAttribute("content") ?? "");
  }
  return cleanUnits(out);
}

const sampleWindow = new Window({
  settings: { disableJavaScriptEvaluation: true, disableCSSFileLoading: true },
});
const docFromHtml = (html: string) =>
  new sampleWindow.DOMParser().parseFromString(html, "text/html") as unknown as Document;

// ---------------------------------------------------------------------------------------------
// llms.txt / llms-full.txt: the part that belongs to P
// ---------------------------------------------------------------------------------------------
const txtUnits = (lines: string[]) => cleanUnits(lines);

/** `/llms.txt` without the block from `## Help` up to (excluding) the next `## ` line. */
function llmsTxtP(txt: string): string[] {
  const out: string[] = [];
  let skipping = false;
  for (const line of txt.split("\n")) {
    if (line === "## Help") {
      skipping = true;
      continue;
    }
    if (skipping && line.startsWith("## ")) skipping = false;
    if (!skipping) out.push(line);
  }
  return out;
}

interface FullBlock {
  lang: Lang;
  p: string[]; // part belonging to P
  help: string[]; // Help section (outside P)
}
const LANG_HEADING = new RegExp(
  `^# (${LANGS.map((l) => LANG_NAMES[l].replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")}) \\(`,
  "u",
);

function llmsFullParts(txt: string): { preamble: string[]; blocks: FullBlock[] } {
  const lines = txt.split("\n");
  const starts: { i: number; lang: Lang }[] = [];
  lines.forEach((l, i) => {
    const m = LANG_HEADING.exec(l);
    if (m) starts.push({ i, lang: LANGS.find((x) => LANG_NAMES[x] === m[1])! });
  });
  const preamble = lines.slice(0, starts[0]?.i ?? lines.length);
  const blocks = starts.map((s, k) => {
    const body = lines.slice(s.i, starts[k + 1]?.i ?? lines.length);
    const h = body.findIndex((l) => l === `## ${UI_STRINGS[s.lang].meta.help.h1}`);
    return { lang: s.lang, p: h < 0 ? body : body.slice(0, h), help: h < 0 ? [] : body.slice(h) };
  });
  return { preamble, blocks };
}

// ---------------------------------------------------------------------------------------------
// The set P (promo pages) as analysable sources
// ---------------------------------------------------------------------------------------------
interface Source {
  id: string;
  lang: Lang;
  units: string[];
}

const isP = (path: string) => {
  const s = stripLang(path);
  return (
    ["/", "/download/", "/guides/", "/faq/", "/facts/", "/about/"].includes(s) || /^\/guides\/.+\//.test(s)
  );
};
const PREFIX: Record<Lang, string> = { vi: "", en: "/en", ja: "/ja" };

const htmlSources = (): Source[] =>
  htmlPages()
    .filter(isP)
    .map((p) => ({ id: p, lang: langOf(p) as Lang, units: htmlUnits(page(p)) }));

function txtSources(): Source[] {
  const full = llmsFullParts(readDist("llms-full.txt"));
  return [
    { id: "/llms.txt (phần P)", lang: "en", units: txtUnits(llmsTxtP(readDist("llms.txt"))) },
    { id: "/llms-full.txt (mở đầu)", lang: "en", units: txtUnits(full.preamble) },
    ...full.blocks.map((b) => ({ id: `/llms-full.txt [${b.lang}]`, lang: b.lang, units: txtUnits(b.p) })),
  ];
}

let cached: Source[] | undefined;
const pSources = () => (cached ??= [...htmlSources(), ...txtSources()]);

/** Spec §7 / Q12: AC-016-42 also reads the Help part of /llms-full.txt and /help/choose-model/. */
const helpSources = (): Source[] => [
  ...LANGS.map((l) => ({
    id: `${PREFIX[l]}/help/choose-model/`,
    lang: l,
    units: htmlUnits(page(`${PREFIX[l]}/help/choose-model/`)),
  })),
  ...llmsFullParts(readDist("llms-full.txt")).blocks.map((b) => ({
    id: `/llms-full.txt [${b.lang}] (Trợ giúp)`,
    lang: b.lang,
    units: txtUnits(b.help),
  })),
];

// ---------------------------------------------------------------------------------------------
// Rule implementations (shared by the dist scans and the self-checks)
// ---------------------------------------------------------------------------------------------
const report = (v: string[]) => (v.length ? `\n${v.join("\n")}` : "");

function scanUnits(sources: Source[], re: RegExp): string[] {
  const v: string[] = [];
  for (const s of sources)
    for (const u of s.units) for (const h of hits(re, u)) v.push(`${s.id}: «${h}» trong «${snippet(u)}»`);
  return v;
}

/** AC-016-43: sentences that are both a media / dialogue sentence and an "auto-follow" sentence. */
function promiseSentences(sources: Source[]): string[] {
  const v: string[] = [];
  for (const s of sources)
    for (const u of s.units)
      for (const sen of sentences(u))
        if (matches(MEDIA_CTX_RE, sen) && matches(AUTO_RE, sen)) v.push(`${s.id}: «${snippet(sen)}»`);
  return v;
}

/** AC-016-46 */
function regressionHits(sources: Source[]): string[] {
  const v: string[] = [];
  const list = PROMISE_REGRESSION.map((p) => ({ p, lower: collapse(p).toLowerCase() }));
  for (const s of sources)
    for (const u of s.units) {
      const low = u.toLowerCase();
      for (const { p, lower } of list)
        if (low.includes(lower)) v.push(`${s.id}: «${p}» trong «${snippet(u)}»`);
    }
  return v;
}

/** AC-016-42 */
function oneSevenBMedia(sources: Source[]): string[] {
  const v: string[] = [];
  for (const s of sources)
    for (const u of s.units)
      for (const sen of sentences(u))
        if (sen.includes("1.7B") && matches(MEDIA_RE, sen)) v.push(`${s.id}: «${snippet(sen)}»`);
  return v;
}

/** AC-016-36: a source with media words must carry the latencyNote verbatim. */
function missingLatencyNote(sources: Source[]): string[] {
  const v: string[] = [];
  for (const s of sources) {
    const media = s.units.flatMap((u) => hits(MEDIA_RE, u));
    if (media.length === 0) continue;
    const note = collapse(product.latencyNote[s.lang]);
    if (!s.units.some((u) => u.includes(note)))
      v.push(`${s.id}: có «${media[0]}» nhưng thiếu latencyNote[${s.lang}]`);
  }
  return v;
}

/** AC-016-44: forbidden key names in the source of product.ts. */
function forbiddenNames(src: string): string[] {
  const code = src
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/`(?:\\.|[^`\\])*`/g, "``")
    // string literals: a quoted object key keeps its text, any other string is blanked
    .replace(/"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'/g, (m, off: number, all: string) =>
      /^\s*\??:/.test(all.slice(off + m.length)) ? ` ${m.slice(1, -1)} ` : '""',
    )
    .split("\n")
    .filter((l) => !l.trim().startsWith("//"))
    .map((l) => l.replace(/\/\/.*$/, ""))
    .join("\n");
  const names = new Set<string>();
  for (const m of code.matchAll(/(?<![\w$.?-])([A-Za-z_$][\w$-]*)\s*\??:(?!:)/g)) names.add(m[1]);
  for (const m of code.matchAll(/export\s+(?:const|let|var|function)\s+([A-Za-z_$][\w$]*)/g)) names.add(m[1]);
  return [...names].filter(
    (n) =>
      n !== "latencyNote" &&
      (/latency|delay|speed|duration|timing|seconds?/i.test(n) || /(?:^|[_-])ms$|[a-z]Ms$/.test(n)),
  );
}

const SAMPLE_SRC_PREFIX = "<html><head><title>T</title></head><body>";
const sampleSource = (html: string, id = "mẫu", lang: Lang = "vi"): Source[] => [
  { id, lang, units: htmlUnits(docFromHtml(`${SAMPLE_SRC_PREFIX}${html}</body></html>`)) },
];

// ===============================================================================================
describe("SPEC-016 §4.4 positioning (dist)", () => {
  it("AC-016-28: hero lead of the home page is about IT documents and never mentions movies / games", () => {
    const v: string[] = [];
    for (const lang of LANGS) {
      const path = `${PREFIX[lang]}/`;
      const leads = [
        ["t.hero.lead", collapse(UI_STRINGS[lang].hero.lead)],
        [`${path} .hero .lead`, collapse(page(path).querySelector(".hero .lead")?.textContent ?? "")],
      ] as const;
      for (const [where, text] of leads) {
        if (!text) v.push(`${path}: không có ${where}`);
        if (!itMatches(text)) v.push(`${path} ${where}: không khớp IT_RE «${snippet(text)}»`);
        for (const h of hits(MEDIA_RE, text)) v.push(`${path} ${where}: «${h}» khớp MEDIA_RE`);
      }
    }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-29: home meta description mentions IT documents, no media words, 70–160 characters", () => {
    const v: string[] = [];
    for (const lang of LANGS) {
      const path = `${PREFIX[lang]}/`;
      const d = collapse(page(path).querySelector('meta[name="description"]')?.getAttribute("content") ?? "");
      if (!itMatches(d)) v.push(`${path}: description không khớp IT_RE «${d}»`);
      for (const h of hits(MEDIA_RE, d)) v.push(`${path}: description có «${h}» (MEDIA_RE) «${d}»`);
      const n = [...d].length;
      if (n < 70 || n > 160) v.push(`${path}: description dài ${n} ký tự «${d}»`);
    }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-30: the first feature card is about IT documents and has no media words", () => {
    const v: string[] = [];
    for (const lang of LANGS) {
      const path = `${PREFIX[lang]}/`;
      const card = page(path).querySelector("#features article");
      const text = collapse(
        `${card?.querySelector("h3")?.textContent ?? ""} ${card?.querySelector("p")?.textContent ?? ""}`,
      );
      if (!card) v.push(`${path}: không có thẻ tính năng`);
      if (!itMatches(text)) v.push(`${path}: thẻ đầu không khớp IT_RE «${text}»`);
      for (const h of hits(MEDIA_RE, text)) v.push(`${path}: thẻ đầu có «${h}» «${text}»`);
    }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-31: audience list leads with IT; at most one media item and it comes after every IT item", () => {
    const v: string[] = [];
    for (const lang of LANGS) {
      const path = `${PREFIX[lang]}/`;
      const items = [...page(path).querySelectorAll("#who article")].map((a) =>
        collapse(a.textContent ?? ""),
      );
      const it = items.map(itMatches);
      const media = items.map((t) => matches(MEDIA_RE, t));
      if (items.length === 0) v.push(`${path}: không có mục "Dùng cho ai"`);
      if (!it[0]) v.push(`${path}: mục đầu không khớp IT_RE «${snippet(items[0] ?? "")}»`);
      if (it.filter(Boolean).length < 2) v.push(`${path}: chỉ ${it.filter(Boolean).length} mục khớp IT_RE`);
      if (media.filter(Boolean).length > 1)
        v.push(`${path}: ${media.filter(Boolean).length} mục khớp MEDIA_RE (tối đa 1)`);
      const mi = media.indexOf(true);
      const lastIt = it.lastIndexOf(true);
      if (mi >= 0 && mi < lastIt)
        v.push(`${path}: mục media (#${mi + 1}) đứng trước mục IT (#${lastIt + 1}) «${snippet(items[mi])}»`);
    }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-32: hero, demo, steps, features, comparison, requirements and final CTA have zero media words", () => {
    const SECTIONS = [".hero-x", "#demo", "#how", "#features", "#compare", "#requirements", ".final"];
    const v: string[] = [];
    for (const lang of LANGS) {
      const path = `${PREFIX[lang]}/`;
      const doc = page(path);
      for (const sel of SECTIONS) {
        const root = doc.querySelector(sel);
        if (!root) {
          v.push(`${path}: thiếu phần ${sel}`);
          continue;
        }
        for (const u of cleanUnits(scopeUnits(root as unknown as Element)))
          for (const h of hits(MEDIA_RE, u)) v.push(`${path} ${sel}: «${h}» trong «${snippet(u)}»`);
      }
    }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-33: demo scenes are documents (data-kind=doc, no sun / hill / people), context chip is IT, 7 scenes + 4 static frames", () => {
    const v: string[] = [];
    for (const lang of LANGS) {
      const path = `${PREFIX[lang]}/`;
      const doc = page(path);
      const scenes = [...doc.querySelectorAll(".scene")];
      if (scenes.length === 0) v.push(`${path}: không có .scene`);
      scenes.forEach((s, i) => {
        if (s.getAttribute("data-kind") !== "doc")
          v.push(`${path}: .scene #${i + 1} data-kind=${s.getAttribute("data-kind")}`);
        for (const bad of [".sun", ".hill", ".people"])
          if (s.querySelector(bad)) v.push(`${path}: .scene #${i + 1} chứa ${bad}`);
      });
      const chip = collapse(doc.querySelector("#demo .chip")?.textContent ?? "");
      if (chip !== collapse(UI_STRINGS[lang].demo.ctxChip))
        v.push(`${path}: chip «${chip}» khác demo.ctxChip`);
      if (!itMatches(UI_STRINGS[lang].demo.ctxChip))
        v.push(`${path}: demo.ctxChip không khớp IT_RE «${UI_STRINGS[lang].demo.ctxChip}»`);
      if (!itMatches(chip)) v.push(`${path}: chip không khớp IT_RE «${chip}»`);
      const frames = doc.querySelectorAll("#demo .storyboard li.frame").length;
      if (frames !== 4) v.push(`${path}: ${frames} khung tĩnh (cần 4)`);
      const cfg = JSON.parse(doc.querySelector("#d-config")?.textContent ?? "{}") as { captions?: unknown[] };
      if (cfg.captions?.length !== 7) v.push(`${path}: ${cfg.captions?.length} chú thích cuộn (cần 7)`);
      if (UI_STRINGS[lang].demo.captions.length !== 7) v.push(`${lang}: ui demo.captions != 7`);
    }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-34: no realtime / instant promise anywhere on the promo pages", () => {
    const v = scanUnits(pSources(), REALTIME_RE);
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-74: the About page is in the promo set P (all three languages), so the rules above run on it", () => {
    const ids = pSources().map((s) => s.id);
    for (const lang of LANGS) expect(ids, lang).toContain(`${PREFIX[lang]}/about/`);
    // and the text of the About page is part of the text sources (llms-full.txt block of each language)
    const full = llmsFullParts(readDist("llms-full.txt"));
    for (const b of full.blocks)
      expect(
        b.p.some((l) => l === `## ${UI_STRINGS[b.lang].meta.about.h1}`),
        b.lang,
      ).toBe(true);
  });

  it("AC-016-35: no latency figure anywhere on the promo pages", () => {
    const v = scanUnits(pSources(), LATENCY_RE);
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-36: every source that mentions movies / subtitles / games carries product.latencyNote verbatim", () => {
    const sources = pSources();
    expect(sources.length).toBeGreaterThanOrEqual(35); // 10 pages × 3 languages (with About) + 5 text sources
    const v = missingLatencyNote(sources);
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-37: 'Cấu hình máy' minimum column is about IT documents with no media words (home, /download/, /facts/)", () => {
    const v: string[] = [];
    for (const lang of LANGS)
      for (const p of ["/", "/download/", "/facts/"]) {
        const path = `${PREFIX[lang]}${p}`;
        const f = page(path).querySelector('[data-tier="minimum"] .for');
        const text = collapse(f?.textContent ?? "");
        if (!f) v.push(`${path}: không có cột Tối thiểu (.for)`);
        if (!itMatches(text)) v.push(`${path}: không khớp IT_RE «${text}»`);
        for (const h of hits(MEDIA_RE, text)) v.push(`${path}: «${h}» trong «${text}»`);
      }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-38: the first guide card is translate-japanese-documents-it (order: 1 in all 3 languages)", () => {
    const v: string[] = [];
    for (const lang of LANGS) {
      const path = `${PREFIX[lang]}/guides/`;
      const href = page(path).querySelector(".list-cards a")?.getAttribute("href") ?? "";
      if (href !== `${PREFIX[lang]}/guides/translate-japanese-documents-it/`)
        v.push(`${path}: thẻ đầu trỏ tới «${href}»`);
      const md = readFileSync(`${ROOT}src/content/guides/${lang}/translate-japanese-documents-it.md`, "utf8");
      if (!/^order:\s*1\s*$/m.test(md)) v.push(`${lang}: front matter thiếu order: 1`);
    }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-39: /guides/ title, description and lead mention IT first; title ≤ 60, description 70–160", () => {
    const v: string[] = [];
    for (const lang of LANGS) {
      const path = `${PREFIX[lang]}/guides/`;
      const doc = page(path);
      const lead = collapse(doc.querySelector(".page-head .lead")?.textContent ?? "");
      if (lead !== collapse(UI_STRINGS[lang].guidesPage.lead))
        v.push(`${path}: lead khác guidesPage.lead «${snippet(lead)}»`);
      const fields = {
        title: collapse(doc.querySelector("title")?.textContent ?? ""),
        description: collapse(doc.querySelector('meta[name="description"]')?.getAttribute("content") ?? ""),
        lead,
      };
      for (const [name, text] of Object.entries(fields)) {
        if (!itMatches(text)) v.push(`${path} ${name}: không khớp IT_RE «${text}»`);
        const mi = firstIndex(MEDIA_RE, text);
        if (mi >= 0 && itFirstIndex(text) > mi)
          v.push(`${path} ${name}: media (vị trí ${mi}) đứng trước IT «${text}»`);
      }
      if ([...fields.title].length > 60) v.push(`${path}: title dài ${[...fields.title].length} ký tự`);
      const n = [...fields.description].length;
      if (n < 70 || n > 160) v.push(`${path}: description dài ${n} ký tự`);
    }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-40: /facts/ and /llms.txt state product.primaryUse (IT, no media, no realtime)", () => {
    const v: string[] = [];
    for (const lang of LANGS) {
      const s = product.primaryUse[lang];
      if (!itMatches(s)) v.push(`${lang}: primaryUse không khớp IT_RE`);
      for (const h of hits(MEDIA_RE, s)) v.push(`${lang}: primaryUse có «${h}»`);
      for (const h of hits(REALTIME_RE, s)) v.push(`${lang}: primaryUse có «${h}»`);
      const path = `${PREFIX[lang]}/facts/`;
      if (!htmlUnits(page(path)).some((u) => u.includes(collapse(s))))
        v.push(`${path}: thiếu nguyên văn primaryUse[${lang}]`);
    }
    if (!llmsTxtP(readDist("llms.txt")).join("\n").includes(product.primaryUse.en))
      v.push("/llms.txt: thiếu nguyên văn primaryUse.en");
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-41: the 4 existing guide URLs still exist in dist and in sitemap.xml (3 languages)", () => {
    const site = seo.site.replace(/\/+$/, "");
    const sitemap = readDist("sitemap.xml");
    const slugs = [
      "translate-japanese-subtitles-offline",
      "translate-games-realtime",
      "translate-japanese-documents-it",
      "weak-pc-offline-ai-model",
    ];
    const pages = new Set(htmlPages());
    const v: string[] = [];
    for (const slug of slugs)
      for (const lang of LANGS) {
        const path = `${PREFIX[lang]}/guides/${slug}/`;
        if (!pages.has(path)) v.push(`${path}: thiếu dist${path}index.html`);
        if (!sitemap.includes(`<loc>${site}${path}</loc>`)) v.push(`${path}: thiếu <loc> trong sitemap.xml`);
      }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-42: no sentence with 1.7B mentions movies / subtitles / games (promo pages, help page, llms-full help)", () => {
    const v = oneSevenBMedia([...pSources(), ...helpSources()]);
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-43: no sentence promises that the translation keeps up with a movie / subtitle / dialogue", () => {
    const v = promiseSentences(pSources());
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-44: product.ts declares no latency / speed / duration key (except latencyNote)", () => {
    const src = readFileSync(`${ROOT}src/data/product.ts`, "utf8");
    const bad = forbiddenNames(src);
    expect(bad, `tên bị cấm trong product.ts: ${bad.join(", ")}`).toEqual([]);
    expect(src).toMatch(/\blatencyNote\b/);
  });

  it("AC-016-45: product.latencyNote is plain wording: no promise, no figure, no quotes or ellipsis", () => {
    const v: string[] = [];
    for (const lang of LANGS) {
      const note = product.latencyNote[lang];
      for (const sen of sentences(note)) {
        for (const [name, re] of [
          ["REALTIME_RE", REALTIME_RE],
          ["LATENCY_RE", LATENCY_RE],
          ["AUTO_RE", AUTO_RE],
        ] as const)
          for (const h of hits(re, sen)) v.push(`${lang}: «${h}» khớp ${name} trong «${snippet(sen)}»`);
      }
      if (/[0-9０-９]/.test(note)) v.push(`${lang}: có chữ số`);
      if (/["'“”‘’]|\.\.\.|…/.test(note)) v.push(`${lang}: có dấu nháy hoặc dấu ba chấm`);
      if (!note.trim()) v.push(`${lang}: latencyNote rỗng`);
    }
    expect(v, report(v)).toEqual([]);
  });

  it("AC-016-46: none of the PROMISE_REGRESSION strings is back on the promo pages", () => {
    const v = regressionHits(pSources());
    expect(v, report(v)).toEqual([]);
  });
});

// ===============================================================================================
// Self-checks of the regexes and extraction helpers, with fixed samples (spec §7).
// ===============================================================================================
describe("SPEC-016 §4.4 positioning — regex and extraction self-checks", () => {
  const latency = (s: string) => matches(LATENCY_RE, s);

  it("AC-016-35: LATENCY_RE matches real figures (1,2 s / 300ms / 3 秒 / 2秒ごとに / ３秒 / mỗi 2 giây)", () => {
    for (const s of [
      "1,2 s",
      "300ms",
      "3 秒",
      "2秒ごとに",
      "３秒",
      "mỗi 2 giây kiểm quyền",
      "0.5 seconds",
      "250 ミリ秒",
    ])
      expect(latency(s), s).toBe(true);
  });

  it("AC-016-35: LATENCY_RE ignores 12 sự cố / 2 số / 2 phút / 64-bit / 8 GB RAM", () => {
    for (const s of [
      "12 sự cố",
      "2 số",
      "2 phút",
      "64-bit",
      "8 GB RAM",
      "Bắt đầu dịch trong 2 phút",
      "3 minutes",
    ])
      expect(latency(s), s).toBe(false);
  });

  it("AC-016-32: MEDIA_RE matches phim / phụ đề / game / movie / 字幕 but not phím or similar words", () => {
    for (const s of [
      "xem phim",
      "Phụ đề",
      "game nặng",
      "a movie",
      "subtitles",
      "Gamers",
      "字幕を翻訳",
      "ゲーム",
      "アニメ",
    ])
      expect(matches(MEDIA_RE, s), s).toBe(true);
    for (const s of ["phím tắt", "gameplay", "filmography", "Nhấn phím"])
      expect(matches(MEDIA_RE, s), s).toBe(false);
  });

  it("AC-016-28: IT_RE matches IT terms and abbreviation but not blog / login / logo / catalog / thiết kế giao diện", () => {
    for (const s of [
      "IT",
      "đặc tả",
      "仕様書",
      "error log",
      "dân IT",
      "ITエンジニア",
      "IT企業",
      "Technical documents",
      "file thiết kế",
    ])
      expect(itMatches(s), s).toBe(true);
    for (const s of ["blog", "login", "logo", "catalog", "thiết kế giao diện", "log", "project", "design"])
      expect(itMatches(s), s).toBe(false);
  });

  it("AC-016-28: IT_ABBR is case-sensitive and ASCII-bounded (ITEM / SPLIT / IT2 / it do not match)", () => {
    for (const s of ["ITエンジニア", "IT企業", "dân IT", "for IT teams"])
      expect(IT_ABBR.test(s), s).toBe(true);
    for (const s of ["ITEM", "SPLIT", "IT2", "it", "It is"]) expect(IT_ABBR.test(s), s).toBe(false);
  });

  it("AC-016-34: REALTIME_RE catches realtime / instant promises in vi / en / ja", () => {
    for (const s of [
      "dịch realtime",
      "real-time",
      "real time",
      "thời gian thực",
      "ngay lập tức",
      "tức thì",
      "instantly",
      "リアルタイム",
      "即座に",
      "瞬時",
      "即時",
    ])
      expect(matches(REALTIME_RE, s), s).toBe(true);
    expect(matches(REALTIME_RE, "Dịch tài liệu IT")).toBe(false);
  });

  it("AC-016-42: sentence splitting keeps 1.7B and 3.0 whole; Xong. Tiếp is two sentences; 1.7B + media is caught", () => {
    expect(sentences("Qwen3 1.7B: nhẹ, hợp với phụ đề")).toEqual(["Qwen3 1.7B: nhẹ, hợp với phụ đề"]);
    expect(sentences("Phiên bản 3.0 ra mắt")).toEqual(["Phiên bản 3.0 ra mắt"]);
    expect(sentences("Xong. Tiếp")).toEqual(["Xong", "Tiếp"]);
    expect(sentences("Giá trị ３．５ và ３.５ ra sao？Được。")).toEqual([
      "Giá trị ３．５ và ３.５ ra sao",
      "Được",
    ]);
    for (const text of [
      "Qwen3 1.7B: nhẹ, hợp với phụ đề",
      "Model 1.7B nhanh và nhẹ, hợp với phụ đề và menu game.",
    ])
      expect(oneSevenBMedia(sampleSource(`<p>${text}</p>`)), text).toHaveLength(1);
    expect(oneSevenBMedia(sampleSource("<p>Model 1.7B hợp tài liệu IT. Phim hay.</p>"))).toEqual([]);
  });

  // Whole original sentences (as on the site on 2026-11-28) that AC-016-43 must catch.
  const CAUGHT_BY_43 = [
    "Để dịch phụ đề tiếng Nhật offline, cài FlashTransAI, tải một model dịch, nhấn phím tắt và khoanh vùng phụ đề — bản dịch tiếng Việt hiện ngay dưới phụ đề và tự đổi theo phim",
    "Bản dịch hiện trong cửa sổ nhỏ ngay dưới phụ đề và tự cập nhật mỗi khi phụ đề đổi",
    "Hướng dẫn dịch phụ đề tiếng Nhật của anime, phim ngay trên máy tính bằng FlashTransAI: khoanh vùng phụ đề một lần, bản dịch tự cập nhật, chạy offline",
    "Bản dịch hiện trong một cửa sổ nhỏ luôn nằm trên, ngay dưới phụ đề, và tự cập nhật khi phụ đề đổi",
    "Phụ đề đổi, bản dịch đổi theo",
    "Cửa sổ nhỏ ngay dưới phụ đề, tự cập nhật theo phim",
    "Phụ đề anime, phim, game, trang web — vùng chọn đổi chữ là bản dịch đổi theo",
    "Dịch phụ đề cứng (hardsub) ngay khi phim đang chạy, kể cả toàn màn hình",
    "Dịch hội thoại, menu và nhiệm vụ trong game tiếng Nhật hoặc tiếng Anh ngay khi đang chơi bằng FlashTransAI, không cần bản Việt hoá, chạy offline",
    "Bản dịch tự cập nhật khi câu thoại đổi; tạm dừng bằng phím tắt khi không cần dịch",
    "Để dịch game realtime, khoanh vùng khung hội thoại của game bằng FlashTransAI; mỗi khi câu thoại đổi, app tự đọc chữ và hiện bản dịch tiếng Việt, không cần bản Việt hoá",
    "The translation appears in a small always-on-top window right below the subtitle and updates when the subtitle changes",
    "Translate Japanese anime and movie subtitles right on your computer with FlashTransAI: select the subtitle once, the translation updates itself, fully offline",
    "The translation appears in a small window right below the subtitle and updates whenever the subtitle changes",
    "To translate Japanese subtitles offline, install FlashTransAI, download a translation model, press the shortcut and frame the subtitle — the English translation appears right below it and follows the movie",
    "A small window under the subtitle follows the movie",
    "Anime and movie subtitles, games, web pages — when the text changes, the translation follows",
    "Translate burned-in subtitles while the video plays, even full screen",
    "Translate dialogue, menus and quests of Japanese games while you play with FlashTransAI — no fan translation patch needed, and everything runs offline",
    "To translate a game in real time, frame its dialogue box with FlashTransAI; whenever the line changes, the app reads the text and shows the English translation, with no translation patch needed",
    "The translation updates when the line changes; pause it with the shortcut when you do not need it",
    "字幕のすぐ下の小さなウィンドウに翻訳が表示され、字幕が変わるたびに更新されます",
    "FlashTransAI で海外ドラマや映画の英語字幕をパソコン上で翻訳する方法。字幕の範囲を一度選べば翻訳が自動で更新され、すべてオフラインで動作します",
    "日本語訳が字幕のすぐ下に表示され、映像に合わせて更新されます",
    "翻訳は字幕のすぐ下にある常に手前に表示される小さなウィンドウに表示され、字幕が変わると自動で更新されます",
    "字幕が変われば翻訳も変わる",
    "字幕の下の小さなウィンドウが映画に合わせて更新されます",
    "映像に焼き込まれた字幕も、全画面再生中にそのまま翻訳できます",
    "ゲームをリアルタイムで翻訳するには、FlashTransAI でゲームの会話ウィンドウを囲みます。セリフが変わるたびにアプリが文字を読み取り、日本語訳を表示するので、日本語化パッチは不要です",
    "セリフが変わると翻訳も更新されます。不要なときはショートカットで一時停止できます",
    "FlashTransAI で英語ゲームの会話、メニュー、クエストをプレイしながら翻訳。日本語化パッチは不要で、すべてパソコン上のオフライン AI で動作します",
  ];

  it("AC-016-43: every original promise sentence in the regression table is caught (media context + auto-follow)", () => {
    const v: string[] = [];
    for (const text of CAUGHT_BY_43)
      for (const sen of sentences(text).filter((s) => PROMISE_REGRESSION.some((p) => s.includes(p)))) {
        if (!matches(MEDIA_CTX_RE, sen)) v.push(`không khớp MEDIA_CTX_RE: «${sen}»`);
        if (!matches(AUTO_RE, sen)) v.push(`không khớp AUTO_RE: «${sen}»`);
      }
    expect(v, report(v)).toEqual([]);
    // every "caught" string of the table (all but the two documented exceptions) appears in a fixture sentence
    const NOT_CAUGHT = [
      "New subtitle, new translation",
      "bản dịch hiện nhanh hơn trong lúc chơi",
      "プレイ中に翻訳が早く出る",
    ];
    for (const p of PROMISE_REGRESSION.filter((x) => !NOT_CAUGHT.includes(x)))
      expect(
        CAUGHT_BY_43.some((s) => s.includes(p)),
        p,
      ).toBe(true);
  });

  it("AC-016-43: sentences without media context or without auto-follow wording are not caught", () => {
    const innocent = [
      "Yes, press the shortcut to select the subtitle region even while a movie or game runs full screen.",
      "Được, nhấn phím tắt để khoanh vùng phụ đề kể cả khi phim hay game đang chạy toàn màn hình.",
      "The app reads the region whenever its content changes.",
      "Run the -setup.exe file and follow the installer steps.",
      "Bản dịch hiện ngay dưới vùng chọn và tự cập nhật.",
      "文字が変われば翻訳も変わります",
      "New subtitle, new translation",
      "Máy yếu: dùng model nhẹ để bản dịch hiện nhanh hơn trong lúc chơi",
    ];
    expect(promiseSentences(sampleSource(innocent.map((t) => `<p>${t}</p>`).join(""))), "AC-016-43").toEqual(
      [],
    );
    // the documented ja exception: AUTO_RE matches but there is no media-context word
    expect(matches(AUTO_RE, "プレイ中に翻訳が早く出る")).toBe(true);
    expect(matches(MEDIA_CTX_RE, "プレイ中に翻訳が早く出る")).toBe(false);
  });

  it("AC-016-43: `follows` at the end of a sentence still matches AUTO_RE after the full stop is dropped", () => {
    const sen = sentences(
      "Anime and movie subtitles, games, web pages — when the text changes, the translation follows.",
    )[0];
    expect(matches(AUTO_RE, sen)).toBe(true);
    // "follow the installer steps" matches AUTO_RE, but has no media-context word, so the sentence passes
    expect(matches(MEDIA_CTX_RE, "Run the -setup.exe file and follow the installer steps")).toBe(false);
  });

  const storyboard = (d: string, b: string) =>
    `<ol><li><div class="scene"><span>x</span></div><b>${b}</b> <span class="d">${d}</span></li></ol>`;

  it("AC-016-43: inline text next to a block child (storyboard markup) is one unit and gets caught", () => {
    const html = storyboard("Cửa sổ nhỏ ngay dưới phụ đề, tự cập nhật theo phim.", "Bản dịch hiện ra");
    expect(sampleSource(html)[0].units).toContain(
      "Bản dịch hiện ra Cửa sổ nhỏ ngay dưới phụ đề, tự cập nhật theo phim.",
    );
    expect(promiseSentences(sampleSource(html)), "vi").toHaveLength(1);
    expect(
      promiseSentences(
        sampleSource(
          storyboard("A small window under the subtitle follows the movie.", "See the translation"),
        ),
      ),
      "en",
    ).toHaveLength(1);
    expect(
      promiseSentences(
        sampleSource(
          storyboard("字幕の下の小さなウィンドウが映画に合わせて更新されます。", "翻訳が表示される"),
        ),
      ),
      "ja",
    ).toHaveLength(1);
  });

  it("AC-016-46: the same storyboard markup is caught by the regression list (vi / en / ja)", () => {
    expect(
      regressionHits(sampleSource(storyboard("Cửa sổ nhỏ ngay dưới phụ đề, tự cập nhật theo phim.", "x"))),
    ).toHaveLength(1);
    expect(
      regressionHits(sampleSource(storyboard("A small window under the subtitle follows the movie.", "x"))),
    ).toHaveLength(1);
    expect(
      regressionHits(
        sampleSource(storyboard("字幕の下の小さなウィンドウが映画に合わせて更新されます。", "x")),
      ),
    ).toHaveLength(1);
    // matching is case-insensitive and on whitespace-collapsed text
    expect(regressionHits(sampleSource("<p>NEW   subtitle,\n new translation</p>"))).toHaveLength(1);
    // New subtitle, new translation is NOT caught by AC-016-43 but is caught by AC-016-46
    const html = "<p>New subtitle, new translation</p>";
    expect(promiseSentences(sampleSource(html))).toEqual([]);
    expect(regressionHits(sampleSource(html))).toHaveLength(1);
    expect(regressionHits(sampleSource("<p>Tài liệu IT tiếng Nhật.</p>"))).toEqual([]);
  });

  it("AC-016-46: the regression table has exactly 33 strings", () => {
    expect(PROMISE_REGRESSION).toHaveLength(33);
    expect(new Set(PROMISE_REGRESSION).size).toBe(33);
  });

  const withJson = (type: string) =>
    `<html><head><title>T</title></head><body><p>Nội dung IT.</p><script type="${type}" id="d-config">${JSON.stringify({ captions: [["Phụ đề đổi, bản dịch đổi theo", "x"]], target: "/" })}</script></body></html>`;

  it("AC-016-43: embedded JSON data (application/json) is read; the same text in a module script is not", () => {
    const src = (type: string): Source[] => [
      { id: "mẫu", lang: "vi", units: htmlUnits(docFromHtml(withJson(type))) },
    ];
    expect(promiseSentences(src("application/json"))).toHaveLength(1);
    expect(promiseSentences(src("module"))).toEqual([]);
  });

  it("AC-016-46: embedded JSON data is read by the regression list; module scripts and styles are not", () => {
    const src = (type: string): Source[] => [
      { id: "mẫu", lang: "vi", units: htmlUnits(docFromHtml(withJson(type))) },
    ];
    expect(regressionHits(src("application/json"))).toHaveLength(1);
    expect(regressionHits(src("module"))).toEqual([]);
    expect(
      regressionHits(sampleSource("<style>.a::after{content:'follows the movie'}</style><p>ok</p>")),
    ).toEqual([]);
  });

  it("AC-016-34: attributes, URLs and markdown link targets are ignored; aria-label, title, meta and JSON-LD text are read", () => {
    const ld = (extra: object) =>
      `<script type="application/ld+json">${JSON.stringify({ "@type": "Article", url: "https://x.app/guides/translate-games-realtime/", ...extra })}</script>`;
    const head = (m: string) => `<html><head><title>T</title>${m}</head><body><p>ok</p></body></html>`;
    const units = (html: string): Source[] => [
      { id: "mẫu", lang: "vi", units: htmlUnits(docFromHtml(html)) },
    ];
    // ignored
    expect(scanUnits(units(head(ld({}))), REALTIME_RE)).toEqual([]);
    expect(
      scanUnits(
        sampleSource('<a href="/guides/translate-games-realtime/" title="realtime">x</a><p>ok</p>'),
        REALTIME_RE,
      ),
    ).toEqual([]);
    expect(
      scanUnits(
        sampleSource(
          "<p>Xem https://x.app/guides/translate-games-realtime/ và [bài](/guides/translate-games-realtime/)</p>",
        ),
        REALTIME_RE,
      ),
    ).toEqual([]);
    expect(
      scanUnits(
        units(
          head(
            '<meta property="og:image" content="/og/realtime.png"><meta name="robots" content="instantly">',
          ),
        ),
        REALTIME_RE,
      ),
    ).toEqual([]);
    expect(
      scanUnits(units(head(ld({ image: "realtime", sameAs: ["//realtime.example"] }))), REALTIME_RE),
    ).toEqual([]);
    // read
    expect(scanUnits(units(head(ld({ headline: "Dịch realtime" }))), REALTIME_RE)).toHaveLength(1);
    expect(
      scanUnits(units(head('<meta name="description" content="Dịch realtime">')), REALTIME_RE),
    ).toHaveLength(1);
    expect(
      scanUnits(units(head("").replace("<title>T</title>", "<title>Realtime</title>")), REALTIME_RE),
    ).toHaveLength(1);
    expect(
      scanUnits(sampleSource('<button aria-label="Dịch ngay lập tức">x</button>'), REALTIME_RE),
    ).toHaveLength(1);
    expect(scanUnits(sampleSource("<p>Xem [dịch realtime](/x/) ngay</p>"), REALTIME_RE)).toHaveLength(1); // link name still counts
  });

  it("AC-016-34: /llms-full.txt sample: the Help block is outside P (instantly passes there, fails in the FAQ block)", () => {
    const h1 = UI_STRINGS.vi.meta.help.h1;
    const build = (faqLine: string, helpLine: string) =>
      [
        "# FlashTransAI",
        "",
        "> A free desktop app.",
        "",
        `# ${LANG_NAMES.vi} (https://x.app/)`,
        "",
        `## ${UI_STRINGS.vi.meta.faq.h1}`,
        faqLine,
        "",
        `## ${h1}`,
        helpLine,
        "",
        `# ${LANG_NAMES.en} (https://x.app/en/)`,
        "",
        "## Home",
        "ok",
      ].join("\n");
    const sources = (txt: string): Source[] => {
      const f = llmsFullParts(txt);
      return [
        { id: "mở đầu", lang: "en", units: txtUnits(f.preamble) },
        ...f.blocks.map((b) => ({ id: `[${b.lang}]`, lang: b.lang, units: txtUnits(b.p) })),
      ];
    };
    expect(scanUnits(sources(build("Câu trả lời bình thường.", "Dịch instantly")), REALTIME_RE)).toEqual([]);
    expect(scanUnits(sources(build("Dịch instantly", "Bình thường.")), REALTIME_RE)).toHaveLength(1);
    const parts = llmsFullParts(build("a", "b"));
    expect(parts.preamble.join("\n")).toContain("> A free desktop app.");
    expect(parts.blocks.map((b) => b.lang)).toEqual(["vi", "en"]);
    expect(parts.blocks[0].help[0]).toBe(`## ${h1}`);
    expect(parts.blocks[0].p.join("\n")).not.toContain(`## ${h1}`);
    // preamble belongs to P
    expect(
      scanUnits(
        sources("# FlashTransAI\n\n> Dịch realtime\n\n# English (https://x.app/en/)\nok"),
        REALTIME_RE,
      ),
    ).toHaveLength(1);
  });

  it("AC-016-34: /llms.txt sample: the `## Help` block is cut up to the next `## ` line", () => {
    const txt = [
      "# FlashTransAI",
      "## Guides",
      "- a",
      "## Help",
      "- [Help](https://x/): realtime",
      "## Other",
      "- b",
    ].join("\n");
    expect(llmsTxtP(txt)).toEqual(["# FlashTransAI", "## Guides", "- a", "## Other", "- b"]);
  });

  it("AC-016-36: a source with media words needs latencyNote; one without media words does not", () => {
    const note = product.latencyNote.vi;
    expect(missingLatencyNote(sampleSource("<p>Dịch phụ đề phim.</p>"))).toHaveLength(1);
    expect(missingLatencyNote(sampleSource(`<p>Dịch phụ đề phim.</p><p>${note}</p>`))).toEqual([]);
    expect(missingLatencyNote(sampleSource("<p>Dịch tài liệu IT.</p>"))).toEqual([]);
    expect(missingLatencyNote(sampleSource("<p>Dịch game.</p>", "mẫu", "en"))).toHaveLength(1);
  });

  it("AC-016-44: forbiddenNames flags latency / delay / speed / *_ms keys but not latencyNote, platforms, items or comments", () => {
    const src = [
      "// latency: this comment is ignored",
      "/* delay: ignored too */",
      "export const product = {",
      '  latencyNote: { vi: "x: delay in a string is ignored" },',
      '  platforms: ["macos"], items: [],',
      "  latency_ms: 5,",
      '  "speedFactor": 1,',
      "  timeoutMs: 3,",
      "};",
      "export const delayConfig = 1;",
    ].join("\n");
    expect(forbiddenNames(src).sort()).toEqual(["delayConfig", "latency_ms", "speedFactor", "timeoutMs"]);
    expect(forbiddenNames("export const product = { latencyNote: {}, platforms: [], items: [] };")).toEqual(
      [],
    );
  });

  it("AC-016-45: the AC-016-45 rule rejects digits, quotes, ellipsis and promise words in a note", () => {
    const bad = [
      "Sau 3 giây",
      'Nói "nhanh"',
      "Chờ...",
      "Dịch realtime",
      "Tự cập nhật khi chữ đổi và ngay khi cần",
    ];
    for (const note of bad) {
      const flagged =
        /[0-9０-９]/.test(note) ||
        /["'“”‘’]|\.\.\.|…/.test(note) ||
        matches(REALTIME_RE, note) ||
        matches(LATENCY_RE, note) ||
        matches(AUTO_RE, note);
      expect(flagged, note).toBe(true);
    }
  });
});
