// SPEC-042 — the meaning language of the dictionary page (Vietnamese / English).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AiStatus,
  Analysis,
  DataSource,
  DictStatus,
  Entry,
  Example,
  Hit,
  KanjiDetail,
  MeaningLang,
  SearchResult,
  Star,
  Token,
} from "$lib/dictionary";

const invoke = vi.fn();
const handlers: Record<string, ((e: { payload: unknown }) => void)[]> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    (handlers[name] ??= []).push(cb);
    return Promise.resolve(() => {
      handlers[name] = (handlers[name] ?? []).filter((h) => h !== cb);
    });
  },
}));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/dictionary") } }));

import Page from "./+page.svelte";
import SourcesPage from "./sources/+page.svelte";
import WordDetail from "$lib/components/dict/WordDetail.svelte";
import KanjiPanel from "$lib/components/dict/KanjiPanel.svelte";
import AnalyzeTab from "$lib/components/dict/AnalyzeTab.svelte";
import { pickSenses, resolveMeaningLang } from "$lib/dictionary";
import { setLocale } from "$lib/i18n/index.svelte";
import { __resetExplainer, type ExplainSupport } from "$lib/explainer.svelte";
import { SETTINGS_EVENT, settings, type Settings } from "$lib/settings.svelte";

const AI_ON: AiStatus = { available: true, model_id: "qwen3-4b", explainer: true };
const AI_OFF: AiStatus = { available: false, model_id: null, explainer: false };
const AI_TRANSLATE_ONLY: AiStatus = { available: true, model_id: "hy-mt2", explainer: false };
/** SPEC-045: the translation model only translates and nothing else explains. */
const TRANSLATE_ONLY: ExplainSupport = {
  available: false,
  reason: "translate_only",
  translate_model: "hy-mt2-1.8b-q4km",
  translate_name: "Hy-MT2 1.8B",
  suggest: null,
};

const STATUS: DictStatus = {
  installed: true,
  meta: {
    version: "2026.12.0",
    built_at: "0",
    license: "CC-BY-SA-4.0",
    content_hash: "sha256:x",
    attribution: "",
    jlpt_words_verified: false,
  },
  pack_model_id: "ja-dict",
  pack_size_bytes: 1,
  ai: AI_ON,
  error: null,
};

const WIKI = [{ gloss: "Sự học", pos: "Danh từ", url: "https://vi.wiktionary.org/wiki/x" }];
const MT4 = [
  { ord: 0, gloss: "học tập; sự chăm chỉ" },
  { ord: 1, gloss: "kinh nghiệm" },
  { ord: 2, gloss: "bài học" },
  { ord: 3, gloss: "giảm giá" },
];

function entry(over: Partial<Entry> = {}): Entry {
  return {
    id: 1512670,
    headword: "勉強",
    reading: "べんきょう",
    furigana: [{ text: "勉強", ruby: "べんきょう" }],
    kanji_forms: ["勉強"],
    readings: ["べんきょう"],
    hanviet: "MIỄN CƯỜNG",
    common: true,
    senses: [
      { pos: ["n", "vs"], misc: [], glosses: ["study"] },
      { pos: ["n"], misc: [], glosses: ["diligence"] },
      { pos: ["n"], misc: [], glosses: ["experience", "lesson"] },
      { pos: ["n"], misc: [], glosses: ["discount"] },
    ],
    vi: WIKI,
    mt: MT4,
    ai: null,
    examples: [],
    kanji: [],
    jlpt: null,
    starred: false,
    ...over,
  };
}

const hit = (over: Partial<Hit> = {}): Hit => ({
  id: 1,
  headword: "勉強",
  reading: "べんきょう",
  common: true,
  gloss: "Sự học",
  gloss_lang: "vi",
  gloss_src: "wiktionary",
  ...over,
});

const result = (hits: Hit[], over: Partial<SearchResult> = {}): SearchResult => ({
  query: "q",
  kana: null,
  base_form: null,
  hits,
  multi_word: false,
  ms: 1,
  other_lang_hits: 0,
  en_search_supported: true,
  ...over,
});

function mkSettings(meaning: "auto" | "vi" | "en", ui: string, target = "vi"): Settings {
  return {
    appearance: { theme: "light", ui_language: ui, frame_color: "" },
    translate: { source: "auto", target, display: "panel", disk_cache: true },
    dictionary: { meaning_lang: meaning },
  } as unknown as Settings;
}

let stored: Settings;

function emitSettings(s: Settings) {
  stored = s;
  for (const h of handlers[SETTINGS_EVENT] ?? []) h({ payload: s });
}

const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);

function backend(over: Record<string, (args: Record<string, unknown>) => unknown> = {}) {
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown> = {}) => {
    if (over[cmd]) return over[cmd](args);
    switch (cmd) {
      case "settings_get":
        return stored;
      case "settings_update": {
        const patch = args.patch as { dictionary: { meaning_lang: "vi" | "en" } };
        emitSettings({ ...stored, dictionary: patch.dictionary });
        return stored;
      }
      case "dict_status":
        return STATUS;
      case "dict_history":
        return [];
      case "dict_stars":
        return [];
      default:
        return undefined;
    }
  });
}

/** Elements with `lang="vi"` that are not announced by an `VI` label (AC-042-07). */
function unlabelledVietnamese(root: ParentNode): Element[] {
  return [...root.querySelectorAll('[lang="vi"]')].filter(
    (el) => !el.previousElementSibling?.classList.contains("lang-badge"),
  );
}

beforeEach(() => {
  invoke.mockReset();
  localStorage.clear();
  __resetExplainer();
  window.history.replaceState({}, "", "/dictionary");
  stored = mkSettings("auto", "vi");
  settings.set(stored);
  backend();
});

afterEach(() => {
  vi.useRealTimers();
  setLocale("vi");
});

const select = () => screen.getByRole("combobox", { name: "Nghĩa" }) as HTMLSelectElement;

// ------------------------------------------------------------------ 4.1

describe("SPEC-042 §4.1 selector and default", () => {
  it("AC-042-01: a 'Nghĩa' select with Tiếng Việt and English (no Japanese) on every tab", async () => {
    render(Page);
    await screen.findByRole("tab", { name: "Tra từ" });
    for (const tab of ["Tra từ", "Phân tích câu", "Sổ từ"]) {
      await fireEvent.click(screen.getByRole("tab", { name: tab }));
      const s = select();
      const opts = [...s.options].map((o) => [o.value, o.textContent]);
      expect(opts).toEqual([
        ["vi", "Tiếng Việt"],
        ["en", "English"],
      ]);
      expect(s.value).toBe("vi");
    }
  });

  it("AC-042-02: no pack → no selector", async () => {
    backend({ dict_status: () => ({ ...STATUS, installed: false, meta: null }) });
    render(Page);
    await screen.findByTestId("dict-empty");
    expect(screen.queryByRole("combobox")).toBeNull();
  });

  it("AC-042-04: auto follows the UI language, then the translation target for a Japanese UI", () => {
    const rows: [string | undefined, string | undefined, MeaningLang][] = [
      [undefined, undefined, "vi"],
      ["vi", "en", "vi"],
      ["en", "vi", "en"],
      ["ja", "vi", "vi"],
      ["ja", "en", "en"],
      ["ja", "ja", "en"],
    ];
    for (const [ui, target, want] of rows) {
      expect(resolveMeaningLang("auto", ui, target), `${ui} / ${target}`).toBe(want);
    }
    for (const ui of ["vi", "en", "ja", undefined]) {
      expect(resolveMeaningLang("vi", ui, "en")).toBe("vi");
      expect(resolveMeaningLang("en", ui, "vi")).toBe("en");
    }
  });

  it("AC-042-05: choosing English saves once and the select shows it", async () => {
    render(Page);
    await screen.findByRole("tab", { name: "Tra từ" });
    expect(select().value).toBe("vi");
    await fireEvent.change(select(), { target: { value: "en" } });
    await waitFor(() => expect(select().value).toBe("en"));
    expect(calls("settings_update")).toHaveLength(1);
    expect(calls("settings_update")[0][1]).toEqual({ patch: { dictionary: { meaning_lang: "en" } } });
  });

  it("AC-042-06: a new UI language moves 'auto' but not an explicit choice", async () => {
    render(Page);
    await screen.findByRole("tab", { name: "Tra từ" });
    expect(select().value).toBe("vi");
    emitSettings(mkSettings("auto", "en"));
    // The label turns English too, so find the select by role.
    const box = () => screen.getByRole("combobox") as HTMLSelectElement;
    await waitFor(() => expect(box().value).toBe("en"));
    cleanup();
    stored = mkSettings("vi", "vi");
    settings.set(stored);
    render(Page);
    await screen.findByRole("tab", { name: "Tra từ" });
    emitSettings(mkSettings("vi", "en"));
    await new Promise((r) => setTimeout(r, 20));
    // The label is English now (the UI language changed), the choice is still Vietnamese.
    expect((screen.getByRole("combobox") as HTMLSelectElement).value).toBe("vi");
  });

  it("AC-042-07: switching to English searches again once, never reloads the word, drops unlabelled Vietnamese", async () => {
    const vi = result([hit()]);
    const en = result([hit({ gloss: "study", gloss_lang: "en", gloss_src: "jmdict" })]);
    backend({
      dict_search: (a) => (a.meaning_lang === "en" ? en : vi),
      dict_entry: () => entry(),
    });
    const { container } = render(Page);
    await fireEvent.input(await screen.findByTestId("dict-search"), { target: { value: "勉強" } });
    await fireEvent.click(await screen.findByTestId("hit", {}, { timeout: 2000 }));
    await screen.findByTestId("word-detail");
    expect(unlabelledVietnamese(container).length).toBeGreaterThan(0);
    const searches = calls("dict_search").length;
    const entries = calls("dict_entry").length;
    await fireEvent.change(select(), { target: { value: "en" } });
    await waitFor(() => expect(calls("dict_search")).toHaveLength(searches + 1));
    expect(calls("dict_search").at(-1)?.[1]).toMatchObject({ meaning_lang: "en" });
    await waitFor(() => expect(screen.getAllByTestId("hit")[0]).toHaveTextContent("study"));
    expect(calls("dict_entry")).toHaveLength(entries);
    // NFR-042-07: no model, no network.
    expect(calls("dict_explain")).toHaveLength(0);
    expect(unlabelledVietnamese(container)).toEqual([]);
  });
});

// ------------------------------------------------------------------ 4.2

describe("SPEC-042 §4.2 result list", () => {
  async function list(hits: Hit[], lang: "vi" | "en" = "vi") {
    stored = mkSettings(lang, "vi");
    settings.set(stored);
    backend({ dict_search: () => result(hits) });
    render(Page);
    await fireEvent.input(await screen.findByTestId("dict-search"), { target: { value: "x" } });
    return screen.findAllByTestId("hit", {}, { timeout: 2000 });
  }

  it("AC-042-12: an English fallback is labelled EN before the text and has lang=en", async () => {
    const rows = await list([hit({ gloss: "water", gloss_lang: "en", gloss_src: "jmdict" })]);
    const badge = within(rows[0]).getByText("EN");
    expect(badge).toHaveAttribute("title", "Nghĩa tiếng Anh");
    const text = within(rows[0]).getByText("water");
    expect(text).toHaveAttribute("lang", "en");
    expect(badge.compareDocumentPosition(text) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("AC-042-14: AI and machine-translated meanings say so in a title and carry no language label", async () => {
    const rows = await list([
      hit({ id: 1, gloss: "a", gloss_src: "ai" }),
      hit({ id: 2, gloss: "b", gloss_src: "mt" }),
      hit({ id: 3, gloss: "c", gloss_src: "wiktionary" }),
    ]);
    expect(within(rows[0]).getByText("a")).toHaveAttribute("title", "AI giải thích");
    expect(within(rows[1]).getByText("b")).toHaveAttribute("title", "Dịch máy");
    expect(within(rows[2]).getByText("c")).not.toHaveAttribute("title");
    for (const r of rows) expect(r.querySelector(".lang-badge")).toBeNull();
  });

  it("AC-042-12: in English mode a Vietnamese fallback would be labelled VI", async () => {
    const rows = await list([hit({ gloss: "học", gloss_lang: "vi" })], "en");
    expect(within(rows[0]).getByText("VI")).toHaveAttribute("title", "Nghĩa tiếng Việt");
  });
});

// ------------------------------------------------------------------ 4.3

describe("SPEC-042 §4.3 word detail", () => {
  const sense = () => screen.getAllByTestId("sense");

  it("AC-042-15: Wiktionary first, then every machine-translated sense in JMdict order, no 'JMdict · EN'", () => {
    render(WordDetail, { entry: entry(), ai: AI_ON, meaningLang: "vi" });
    const rows = sense();
    expect(rows).toHaveLength(5);
    expect(rows[0]).toHaveTextContent("Sự học");
    expect(within(rows[0]).getByRole("link", { name: "Wiktionary" })).toHaveAttribute(
      "href",
      "https://vi.wiktionary.org/wiki/x",
    );
    expect(rows.slice(1).map((r) => r.querySelector(".sense-text")?.textContent)).toEqual(
      MT4.map((m) => m.gloss),
    );
    for (const r of rows.slice(1)) {
      const link = within(r).getByRole("link", { name: "Dịch máy" });
      expect(link).toHaveAttribute("href", "/dictionary/sources#src-jmdict_vi_mt");
      expect(r.querySelector(".pos")?.textContent).toMatch(/Danh từ/);
      expect(r.querySelector(".lang-badge")).toBeNull();
    }
    expect(document.body.textContent).not.toContain("JMdict · EN");
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-042-16: a sense without a translation keeps its place with its English and an EN label", () => {
    render(WordDetail, {
      entry: entry({ vi: [], mt: [MT4[0], MT4[1]] }),
      ai: AI_OFF,
      meaningLang: "vi",
    });
    const rows = sense();
    expect(rows.map((r) => r.querySelector(".sense-text")?.textContent)).toEqual([
      "học tập; sự chăm chỉ",
      "kinh nghiệm",
      "experience; lesson",
      "discount",
    ]);
    expect(rows[2].querySelector(".sense-text")).toHaveAttribute("lang", "en");
    expect(within(rows[2]).getByText("EN")).toBeInTheDocument();
    expect(within(rows[3]).getByText("EN")).toBeInTheDocument();
    expect(rows[1].querySelector(".lang-badge")).toBeNull();
  });

  it("AC-042-17: no Wiktionary and no translation → every sense is English with an EN label; the AI starts itself", async () => {
    backend({ dict_explain: () => 7 });
    render(WordDetail, { entry: entry({ vi: [], mt: [] }), ai: AI_ON, meaningLang: "vi" });
    const rows = sense();
    expect(rows).toHaveLength(4);
    for (const r of rows) expect(within(r).getByText("EN")).toBeInTheDocument();
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
    expect(calls("dict_explain")[0][1]).toEqual({ target: "word", key: "1512670" });
  });

  it("AC-042-17: without a model that can explain, one notice says how to get one (AC-045-38)", () => {
    __resetExplainer(TRANSLATE_ONLY);
    render(WordDetail, { entry: entry({ vi: [], mt: [] }), ai: AI_TRANSLATE_ONLY, meaningLang: "vi" });
    expect(screen.getByTestId("explainer-notice")).toBeInTheDocument();
    expect(screen.queryByTestId("ai-block")).toBeNull();
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-042-18: machine translation present → no automatic AI; a button asks for it once", async () => {
    vi.useFakeTimers();
    backend({ dict_explain: () => 9 });
    render(WordDetail, { entry: entry({ vi: [] }), ai: AI_ON, meaningLang: "vi" });
    await vi.advanceTimersByTimeAsync(10_000);
    expect(calls("dict_explain")).toHaveLength(0);
    const btn = screen.getByRole("button", { name: "Giải thích bằng AI" });
    await fireEvent.click(btn);
    await vi.advanceTimersByTimeAsync(0);
    expect(calls("dict_explain")).toHaveLength(1);
    expect(screen.queryByRole("button", { name: "Giải thích bằng AI" })).toBeNull();
  });

  it("AC-042-18: a model that cannot explain gets no button and no warning for a word that has a translation", () => {
    __resetExplainer(TRANSLATE_ONLY);
    render(WordDetail, { entry: entry({ vi: [] }), ai: AI_TRANSLATE_ONLY, meaningLang: "vi" });
    expect(screen.queryByRole("button", { name: "Giải thích bằng AI" })).toBeNull();
    expect(screen.queryByTestId("ai-hint")).toBeNull();
    expect(screen.queryByTestId("explainer-notice")).toBeNull();
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-042-19: a saved AI meaning shows at once with its label and calls no model", () => {
    render(WordDetail, {
      entry: entry({ vi: [], ai: { meaning_vi: "học tập (đã lưu)" } }),
      ai: AI_ON,
      meaningLang: "vi",
    });
    expect(screen.getByTestId("ai-meaning")).toHaveTextContent("học tập (đã lưu)");
    expect(screen.getByText("AI giải thích — có thể chưa chính xác")).toBeInTheDocument();
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-042-20: English shows JMdict only — no Wiktionary, translation, AI block or hint", () => {
    render(WordDetail, {
      entry: entry({ ai: { meaning_vi: "đã lưu" } }),
      ai: AI_ON,
      meaningLang: "en",
    });
    const rows = sense();
    expect(rows).toHaveLength(4);
    for (const r of rows) {
      expect(r).toHaveAttribute("data-src", "jmdict");
      expect(within(r).getByText("JMdict")).toBeInTheDocument();
      expect(r.querySelector(".lang-badge")).toBeNull();
    }
    expect(screen.queryByTestId("ai-meaning")).toBeNull();
    expect(screen.queryByTestId("ai-hint")).toBeNull();
    expect(screen.queryByRole("link", { name: "Wiktionary" })).toBeNull();
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-042-21: every meaning's `lang` matches its text", () => {
    for (const m of ["vi", "en"] as const) {
      const { container, unmount } = render(WordDetail, {
        entry: entry({ mt: [MT4[0]] }),
        ai: AI_OFF,
        meaningLang: m,
      });
      for (const el of container.querySelectorAll(".sense-text")) {
        const src = el.closest("li")?.getAttribute("data-src");
        expect(el.getAttribute("lang")).toBe(src === "jmdict" ? "en" : "vi");
      }
      unmount();
    }
  });

  it("pickSenses: English is JMdict alone; Vietnamese puts Wiktionary first", () => {
    expect(pickSenses(entry(), "en").map((l) => l.src)).toEqual(Array(4).fill("jmdict"));
    expect(pickSenses(entry(), "vi").map((l) => l.src)).toEqual(["wiktionary", "mt", "mt", "mt", "mt"]);
  });
});

// ------------------------------------------------------------------ 4.4

describe("SPEC-042 §4.4 kanji", () => {
  const brief = (meaning_vi: Entry["kanji"][0]["meaning_vi"], meaning_en: string | null = "strong") => ({
    literal: "強",
    hanviet: "CƯỜNG",
    strokes: 11,
    grade: 2,
    meaning_vi,
    meaning_en,
  });

  it("AC-042-23: Vietnamese (plain), machine translation (titled), English (EN label) — and English mode", () => {
    const e = entry({
      kanji: [
        brief({ text: "mạnh", src: "wiktionary" }),
        { ...brief({ text: "nỗ lực", src: "mt" }), literal: "勉" },
        { ...brief(null), literal: "力" },
      ],
    });
    const { unmount } = render(WordDetail, { entry: e, ai: AI_OFF, meaningLang: "vi" });
    const cards = screen.getAllByTestId("kanji-card");
    expect(within(cards[0]).getByText("mạnh")).not.toHaveAttribute("title");
    expect(cards[0].querySelector(".lang-badge")).toBeNull();
    expect(within(cards[1]).getByText("nỗ lực")).toHaveAttribute("title", "Dịch máy");
    expect(within(cards[2]).getByText("strong")).toHaveAttribute("lang", "en");
    expect(within(cards[2]).getByText("EN")).toBeInTheDocument();
    unmount();
    render(WordDetail, { entry: e, ai: AI_OFF, meaningLang: "en" });
    for (const c of screen.getAllByTestId("kanji-card")) {
      expect(within(c).getByText("strong")).toBeInTheDocument();
      expect(c.querySelector(".lang-badge")).toBeNull();
    }
  });

  const detail = (over: Partial<KanjiDetail> = {}): KanjiDetail => ({
    literal: "勉",
    hanviet: "MIỄN",
    on: ["ベン"],
    kun: ["つと.める"],
    meanings: ["exertion", "endeavour"],
    meanings_vi: [],
    mt: [],
    strokes: 10,
    radical: 19,
    grade: 3,
    jlpt_old: null,
    words: [],
    stroke_paths: [],
    starred: false,
    ...over,
  });

  it("AC-042-24: one language at a time, never the two lists joined", () => {
    const meaning = () => screen.getByTestId("kanji-meaning");
    const cases: [Partial<KanjiDetail>, MeaningLang, string, boolean][] = [
      [{ meanings_vi: ["mạnh"], mt: ["khoẻ"] }, "vi", "mạnh", false],
      [{ mt: ["khoẻ", "bền"] }, "vi", "khoẻ, bền", false],
      [{}, "vi", "exertion, endeavour", true],
      [{ meanings_vi: ["mạnh"], mt: ["khoẻ"] }, "en", "exertion, endeavour", false],
    ];
    for (const [over, lang, want, badge] of cases) {
      const { unmount } = render(KanjiPanel, { kanji: detail(over), meaningLang: lang });
      expect(
        meaning()
          .textContent?.replace(/\s+/g, " ")
          .replace(/^EN\s*/, "")
          .trim(),
      ).toBe(want);
      expect(!!meaning().querySelector(".lang-badge")).toBe(badge);
      if (over.mt?.length && lang === "vi" && !over.meanings_vi?.length) {
        expect(meaning().querySelector("[title]")).toHaveAttribute("title", "Dịch máy");
      }
      unmount();
    }
  });

  it("AC-042-25: the kanji page asks for its words in the chosen language", async () => {
    backend({
      dict_search: () => result([hit()]),
      dict_entry: () => entry({ kanji: [brief({ text: "mạnh", src: "wiktionary" })], vi: WIKI }),
      dict_kanji: (a) => detail({ words: [hit({ gloss: String(a.meaning_lang) })] }),
    });
    render(Page);
    await fireEvent.input(await screen.findByTestId("dict-search"), { target: { value: "x" } });
    await fireEvent.click(await screen.findByTestId("hit", {}, { timeout: 2000 }));
    await fireEvent.click(await screen.findByTestId("kanji-card"));
    await screen.findByTestId("kanji-detail");
    expect(calls("dict_kanji").at(-1)?.[1]).toMatchObject({ literal: "強", meaning_lang: "vi" });
    await fireEvent.change(select(), { target: { value: "en" } });
    await waitFor(() => expect(calls("dict_kanji").at(-1)?.[1]).toMatchObject({ meaning_lang: "en" }));
  });
});

describe("SPEC-042 review fixes", () => {
  it("AC-042-25: changing the language on another tab reloads the open kanji without leaving the tab", async () => {
    backend({
      dict_search: () => result([hit()]),
      dict_entry: () =>
        entry({
          kanji: [
            {
              literal: "強",
              hanviet: "CƯỜNG",
              strokes: 11,
              grade: 2,
              meaning_vi: null,
              meaning_en: "strong",
            },
          ],
        }),
      dict_kanji: () => ({
        literal: "強",
        hanviet: "CƯỜNG",
        on: [],
        kun: [],
        meanings: ["strong"],
        meanings_vi: [],
        mt: [],
        strokes: 11,
        radical: 57,
        grade: 2,
        jlpt_old: null,
        words: [],
        stroke_paths: [],
        starred: false,
      }),
    });
    render(Page);
    await fireEvent.input(await screen.findByTestId("dict-search"), { target: { value: "x" } });
    await fireEvent.click(await screen.findByTestId("hit", {}, { timeout: 2000 }));
    await fireEvent.click(await screen.findByTestId("kanji-card"));
    await screen.findByTestId("kanji-detail");
    await fireEvent.click(screen.getByRole("tab", { name: "Sổ từ" }));
    await screen.findByTestId("notebook");
    const before = calls("dict_kanji").length;
    await fireEvent.change(select(), { target: { value: "en" } });
    await waitFor(() => expect(calls("dict_kanji")).toHaveLength(before + 1));
    expect(calls("dict_kanji").at(-1)?.[1]).toMatchObject({ meaning_lang: "en" });
    expect(screen.getByTestId("notebook")).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Sổ từ" })).toHaveAttribute("aria-selected", "true");
  });

  it("AC-042-20: choosing English while the AI streams cancels it", async () => {
    backend({ dict_explain: () => 5 });
    const { rerender } = render(WordDetail, {
      entry: entry({ vi: [], mt: [] }),
      ai: AI_ON,
      meaningLang: "vi",
    });
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
    await rerender({ entry: entry({ vi: [], mt: [] }), ai: AI_ON, meaningLang: "en" });
    await waitFor(() => expect(calls("dict_cancel").length).toBeGreaterThan(0));
  });
});

// ------------------------------------------------------------------ 4.5

describe("SPEC-042 §4.5 examples", () => {
  const ex = (vi: boolean, en: boolean): Example => ({
    id: 10,
    ja: "勉強する。",
    furigana: [[{ text: "勉強する。" }]],
    vi: vi ? { text: "Tôi học.", id: 201 } : null,
    en: en ? { text: "I study.", id: 202 } : null,
  });

  it("AC-042-27: Vietnamese mode shows the Vietnamese; English-only sentences carry an EN label", () => {
    render(WordDetail, {
      entry: entry({ examples: [ex(true, true), { ...ex(false, true), id: 11 }] }),
      ai: AI_OFF,
      meaningLang: "vi",
    });
    const [a, b] = screen.getAllByTestId("example");
    expect(within(a).getByText("Tôi học.")).toHaveAttribute("lang", "vi");
    expect(a.querySelector(".lang-badge")).toBeNull();
    expect(within(b).getByText("I study.")).toHaveAttribute("lang", "en");
    expect(within(b).getByText("EN")).toBeInTheDocument();
  });

  it("AC-042-28: English mode shows the English; a Vietnamese-only sentence carries VI and links its own id", () => {
    render(WordDetail, {
      entry: entry({ examples: [ex(true, true), { ...ex(true, false), id: 11 }] }),
      ai: AI_OFF,
      meaningLang: "en",
    });
    const [a, b] = screen.getAllByTestId("example");
    expect(within(a).getByText("I study.")).toBeInTheDocument();
    expect(a.querySelector(".lang-badge")).toBeNull();
    expect(within(a).getByRole("link", { name: "Tatoeba #202" })).toHaveAttribute(
      "href",
      "https://tatoeba.org/vi/sentences/show/202",
    );
    expect(within(b).getByText("VI")).toBeInTheDocument();
    expect(within(b).getByRole("link", { name: "Tatoeba #201" })).toHaveAttribute(
      "href",
      "https://tatoeba.org/vi/sentences/show/201",
    );
  });
});

// ------------------------------------------------------------------ 4.6

describe("SPEC-042 §4.6 search by meaning", () => {
  async function search(r: SearchResult, lang: "vi" | "en") {
    stored = mkSettings(lang, "vi");
    settings.set(stored);
    backend({ dict_search: () => r });
    render(Page);
    await fireEvent.input(await screen.findByTestId("dict-search"), { target: { value: "diligence" } });
    return screen.findByTestId("no-result", {}, { timeout: 2000 });
  }

  it("AC-042-32: no match here but some in the other language → a sentence and a button that switches", async () => {
    const none = await search(result([], { other_lang_hits: 3 }), "vi");
    expect(within(none).getByTestId("other-lang")).toHaveTextContent(
      "Không có kết quả theo nghĩa Tiếng Việt. Tìm theo English?",
    );
    const before = calls("dict_search").length;
    await fireEvent.click(within(none).getByRole("button", { name: "Tìm theo English" }));
    await waitFor(() => expect(select().value).toBe("en"));
    expect(calls("settings_update")).toHaveLength(1);
    await waitFor(() => expect(calls("dict_search")).toHaveLength(before + 1));
    expect(calls("dict_search").at(-1)?.[1]).toMatchObject({ meaning_lang: "en" });
  });

  it("AC-042-32: and the other way round", async () => {
    const none = await search(result([], { other_lang_hits: 2 }), "en");
    expect(within(none).getByTestId("other-lang")).toHaveTextContent(
      "Không có kết quả theo nghĩa English. Tìm theo Tiếng Việt?",
    );
  });

  it("AC-042-32: nothing in the other language either → no offer", async () => {
    const none = await search(result([]), "vi");
    expect(within(none).queryByTestId("other-lang")).toBeNull();
  });

  it("AC-042-34: an older pack cannot search English meanings and says how to fix it", async () => {
    const none = await search(result([], { en_search_supported: false }), "en");
    const note = within(none).getByTestId("en-unsupported");
    expect(note).toHaveTextContent(
      "Gói từ điển này chưa hỗ trợ tìm theo nghĩa English — cập nhật gói trong Thư viện",
    );
    expect(within(note).getByRole("link", { name: "Thư viện" })).toHaveAttribute(
      "href",
      "/models?filter=dictionary",
    );
  });
});

// ------------------------------------------------------------------ 4.7

describe("SPEC-042 §4.7 sentence analysis and notebook", () => {
  const tokens: Token[] = [
    {
      surface: "勉強",
      start: 0,
      reading: "べんきょう",
      furigana: [{ text: "勉強", ruby: "べんきょう" }],
      base: "勉強",
      pos: "noun",
      pos_label: "Danh từ",
      hanviet: "MIỄN CƯỜNG",
      romaji: "benkyou",
      entry_id: 5,
      gloss: "học tập",
      gloss_lang: "vi",
      gloss_src: "mt",
    },
  ];
  const analysis = (ts: Token[]): Analysis => ({
    text: "勉強",
    truncated: false,
    tokens: ts,
    ms: 1,
    ai: null,
  });

  it("AC-042-35: tokens are analysed in the chosen language; the card labels a different one", async () => {
    backend({
      dict_analyze: (a) =>
        analysis(
          a.meaning_lang === "en"
            ? [{ ...tokens[0], gloss: "study", gloss_lang: "en", gloss_src: "jmdict" }]
            : tokens,
        ),
    });
    const { rerender } = render(AnalyzeTab, { initial: "勉強", ai: AI_OFF, meaningLang: "vi" });
    await screen.findByTestId("tokens");
    expect(calls("dict_analyze")[0][1]).toEqual({ text: "勉強", meaning_lang: "vi" });
    await fireEvent.click(screen.getByTestId("token"));
    const meaning = screen.getByTestId("dict-meaning");
    expect(meaning).toHaveTextContent("học tập");
    expect(meaning.querySelector(".lang-badge")).toBeNull();
    expect(within(meaning).getByText("học tập")).toHaveAttribute("title", "Dịch máy");
    await rerender({ initial: "勉強", ai: AI_OFF, meaningLang: "en" });
    await waitFor(() => expect(screen.getByTestId("dict-meaning")).toHaveTextContent("study"));
    expect(calls("dict_analyze").at(-1)?.[1]).toEqual({ text: "勉強", meaning_lang: "en" });
    // English text while Vietnamese is chosen is labelled.
    await rerender({ initial: "勉強", ai: AI_OFF, meaningLang: "vi" });
    backend({
      dict_analyze: () => analysis([{ ...tokens[0], gloss: "study", gloss_lang: "en", gloss_src: "jmdict" }]),
    });
    await rerender({ initial: "勉強", ai: AI_OFF, meaningLang: "en" });
    await rerender({ initial: "勉強", ai: AI_OFF, meaningLang: "vi" });
    await waitFor(() =>
      expect(screen.getByTestId("dict-meaning").querySelector(".lang-badge")).not.toBeNull(),
    );
  });

  it("AC-042-37: the notebook shows meanings looked up in the chosen language", async () => {
    const star = (lang: "vi" | "en"): Star => ({
      kind: "word",
      key: "5",
      headword: "勉強",
      reading: "べんきょう",
      meaning: "học (đã lưu)",
      gloss: lang === "en" ? "study" : "Sự học",
      gloss_lang: lang,
      gloss_src: lang === "en" ? "jmdict" : "wiktionary",
    });
    backend({ dict_stars: (a) => [star(a.meaning_lang as "vi" | "en")] });
    render(Page);
    await fireEvent.click(await screen.findByRole("tab", { name: "Sổ từ" }));
    const nb = await screen.findByTestId("notebook");
    await waitFor(() => expect(nb).toHaveTextContent("Sự học"));
    expect(nb).not.toHaveTextContent("học (đã lưu)");
    expect(calls("dict_stars").at(-1)?.[1]).toEqual({ meaning_lang: "vi" });
    await fireEvent.change(select(), { target: { value: "en" } });
    await waitFor(() => expect(nb).toHaveTextContent("study"));
    expect(calls("dict_stars").at(-1)?.[1]).toEqual({ meaning_lang: "en" });
  });
});

// ------------------------------------------------------------------ 4.11 / 4.12

describe("SPEC-042 §4.11–4.12 sources, tokens, i18n", () => {
  it("AC-042-60: the machine-translation source has an anchor, license, EDRDG, model and the caveat", async () => {
    const sources: DataSource[] = [
      {
        id: "jmdict_vi_mt",
        name: "Nghĩa tiếng Việt dịch máy từ JMdict / KANJIDIC2",
        author: "FlashTransAI (dịch máy từ JMdict / KANJIDIC2 © EDRDG)",
        license: "CC BY-SA 4.0",
        license_file: "CC-BY-SA-4.0.txt",
        url: "https://www.edrdg.org/edrdg/licence.html",
        usage: "Bản dịch máy, có thể chưa chính xác. Model: unsloth/Qwen3 @ abc",
      },
    ];
    backend({ dict_sources: () => sources });
    render(SourcesPage);
    const row = await screen.findByTestId("source-row");
    expect(row).toHaveAttribute("id", "src-jmdict_vi_mt");
    expect(row).toHaveTextContent("Nghĩa tiếng Việt dịch máy từ JMdict / KANJIDIC2");
    expect(row).toHaveTextContent("CC BY-SA 4.0");
    expect(row).toHaveTextContent("EDRDG");
    expect(row).toHaveTextContent("Qwen3");
    expect(screen.getByTestId("mt-disclaimer")).toHaveTextContent("Bản dịch máy, có thể chưa chính xác");
  });

  it("AC-042-60: opening the sources page with #src-jmdict_vi_mt scrolls to the machine-translation row", async () => {
    const sources: DataSource[] = ["jmdict", "jmdict_vi_mt"].map((id) => ({
      id,
      name: id,
      author: "a",
      license: "CC",
      license_file: "x.txt",
      url: "https://example.org",
      usage: "u",
    }));
    backend({ dict_sources: () => sources });
    const scroll = vi.fn();
    Object.defineProperty(Element.prototype, "scrollIntoView", {
      value: scroll,
      configurable: true,
      writable: true,
    });
    try {
      window.location.hash = "#src-jmdict_vi_mt";
      render(SourcesPage);
      await waitFor(() => expect(scroll).toHaveBeenCalledTimes(1));
      expect(scroll.mock.contexts[0]).toBe(document.getElementById("src-jmdict_vi_mt"));
    } finally {
      // jsdom has no scrollIntoView: remove our stub and the hash again.
      Reflect.deleteProperty(Element.prototype, "scrollIntoView");
      window.location.hash = "";
    }
  });

  it("AC-042-63: the new and changed components take their colours from tokens.css", () => {
    const files = [
      "lib/components/dict/MeaningLangSelect.svelte",
      "lib/components/dict/LangBadge.svelte",
      "lib/components/dict/Gloss.svelte",
      "lib/components/dict/WordDetail.svelte",
      "lib/components/dict/KanjiPanel.svelte",
      "routes/dictionary/+page.svelte",
    ];
    for (const f of files) {
      const src = readFileSync(join(__dirname, "..", "..", f), "utf8");
      const style = [...src.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((m) => m[1]).join("\n");
      const inline = [...src.matchAll(/style="([^"]*)"/g)].map((m) => m[1]).join("\n");
      for (const css of [style, inline]) {
        expect(css, f).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
        expect(css, f).not.toMatch(/\b(rgb|rgba|hsl|hsla)\(/);
      }
    }
  });

  it("AC-042-64: with the pseudo-locale every new label goes through t() and content is not wrapped", async () => {
    setLocale("qps");
    backend({
      dict_search: () =>
        result([hit({ gloss: "water", gloss_lang: "en", gloss_src: "jmdict" })], { other_lang_hits: 1 }),
      dict_entry: () => entry({ vi: [], mt: [MT4[0]], kanji: [] }),
    });
    const { container } = render(Page);
    await screen.findAllByRole("tab", { name: /⟦/ });
    const s = screen.getByRole("combobox");
    expect(s.getAttribute("aria-label")).toMatch(/^⟦.*⟧$/);
    expect([...(s as HTMLSelectElement).options].map((o) => o.textContent)).toEqual([
      expect.stringMatching(/^⟦.*⟧$/),
      expect.stringMatching(/^⟦.*⟧$/),
    ]);
    await fireEvent.input(screen.getByTestId("dict-search"), { target: { value: "x" } });
    const row = await screen.findByTestId("hit", {}, { timeout: 2000 });
    const badge = row.querySelector(".lang-badge")!;
    expect(badge.getAttribute("title")).toMatch(/^⟦.*⟧$/);
    expect(within(row).getByText("water").textContent).toBe("water"); // content, not wrapped
    await fireEvent.click(row);
    await screen.findByTestId("word-detail");
    expect(screen.getByTestId("mt-source").textContent).toMatch(/⟦/);
    expect(container.querySelector("[data-testid=ask-ai]")?.textContent).toMatch(/⟦/);
  });

  it("AC-042-64: the empty-result sentences are wrapped too", async () => {
    setLocale("qps");
    backend({ dict_search: () => result([], { other_lang_hits: 1 }) });
    render(Page);
    await screen.findAllByRole("tab", { name: /⟦/ });
    await fireEvent.input(screen.getByTestId("dict-search"), { target: { value: "x" } });
    const none = await screen.findByTestId("no-result", {}, { timeout: 2000 });
    expect(within(none).getByTestId("other-lang").textContent).toMatch(/^\s*⟦.*⟧\s*$/);
    expect(within(none).getByRole("button").textContent).toMatch(/⟦/);
  });
});
