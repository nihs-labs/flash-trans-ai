// SPEC-014 — dictionary UI.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AiStatus,
  Analysis,
  DataSource,
  DictStatus,
  Entry,
  ExplainEvent,
  KanjiDetail,
  SearchResult,
  Token,
} from "$lib/dictionary";
import type { ModelView } from "$lib/models";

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
import ModelsPage from "../models/+page.svelte";
import WordDetail from "$lib/components/dict/WordDetail.svelte";
import KanjiPanel from "$lib/components/dict/KanjiPanel.svelte";
import KanjiStrokes from "$lib/components/dict/KanjiStrokes.svelte";
import AnalyzeTab from "$lib/components/dict/AnalyzeTab.svelte";
import ResultCard from "$lib/components/ResultCard.svelte";
import { aiLabel, EVENT_EXPLAIN, MAX_ANALYZE_CHARS, posLabel } from "$lib/dictionary";
import { aiNotice } from "$lib/pipeline.svelte";
import { analyzeHref } from "$lib/nav";

const AI_ON: AiStatus = { available: true, model_id: "qwen3-4b", explainer: true };
const AI_OFF: AiStatus = { available: false, model_id: null, explainer: false };

const STATUS: DictStatus = {
  installed: true,
  meta: {
    version: "2026.11.0",
    built_at: "0",
    license: "CC-BY-SA-4.0",
    content_hash: "sha256:x",
    attribution: "",
    jlpt_words_verified: false,
  },
  pack_model_id: "ja-dict",
  pack_size_bytes: 98 * 1024 * 1024,
  ai: AI_ON,
  error: null,
};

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
      { pos: ["n", "vs", "vt"], misc: [], glosses: ["study"] },
      { pos: ["n"], misc: [], glosses: ["discount", "price reduction"] },
    ],
    vi: [{ gloss: "Học, học tập", pos: "Danh từ", url: "https://vi.wiktionary.org/wiki/%E5%8B%89%E5%BC%B7" }],
    mt: [],
    ai: null,
    examples: [],
    kanji: [
      { literal: "勉", hanviet: "MIỄN", strokes: 10, grade: 3, meaning_vi: null, meaning_en: "exertion" },
    ],
    jlpt: null,
    starred: false,
    ...over,
  };
}

const TOKENS: Token[] = [
  ["毎日", "まいにち", "毎日", "noun", "MỖI NHẬT", "mainichi"],
  ["日本語", "にほんご", "日本語", "noun", "NHẬT BẢN NGỮ", "nihongo"],
  ["を", "を", "を", "particle", "", "wo"],
  ["勉強", "べんきょう", "勉強", "noun", "MIỄN CƯỜNG", "benkyou"],
  ["し", "し", "する", "verb", "", "shi"],
  ["て", "て", "て", "particle", "", "te"],
  ["います", "います", "いる", "verb", "", "imasu"],
  ["。", "", "。", "symbol", "", ""],
].map(([surface, reading, base, pos, hanviet, romaji], i) => ({
  surface,
  start: i,
  reading,
  furigana: [{ text: surface, ruby: /[一-鿿]/.test(surface) ? reading : undefined }],
  base,
  pos: pos as Token["pos"],
  pos_label: pos === "noun" ? "Danh từ" : pos === "verb" ? "Động từ" : "Trợ từ",
  hanviet,
  romaji,
  entry_id: pos === "symbol" ? null : 100 + i,
  gloss: surface === "勉強" ? "study" : null,
  gloss_lang: surface === "勉強" ? ("en" as const) : null,
  gloss_src: surface === "勉強" ? ("jmdict" as const) : null,
}));

const SENTENCE = "毎日日本語を勉強しています。";
const analysis = (over: Partial<Analysis> = {}): Analysis => ({
  text: SENTENCE,
  truncated: false,
  tokens: TOKENS,
  ms: 3,
  ai: null,
  ...over,
});

function backend(over: Record<string, (args: Record<string, unknown>) => unknown> = {}) {
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown> = {}) => {
    if (over[cmd]) return over[cmd](args);
    switch (cmd) {
      case "dict_status":
        return STATUS;
      case "dict_history":
        return [];
      case "dict_analyze":
        return analysis({ text: String(args.text) });
      case "dict_stars":
        return [];
      default:
        return undefined;
    }
  });
}

function emit(ev: Partial<ExplainEvent>) {
  for (const h of handlers[EVENT_EXPLAIN] ?? [])
    h({ payload: { req: 1, message: null, data: null, ...ev } as ExplainEvent });
}

const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);

beforeEach(() => {
  invoke.mockReset();
  for (const k of Object.keys(handlers)) delete handlers[k];
  localStorage.clear();
  window.history.replaceState({}, "", "/dictionary");
});

afterEach(() => {
  vi.useRealTimers();
});

describe("SPEC-014 dictionary page", () => {
  it("AC-014-01: no pack → illustrated empty state with a download button to the model store", async () => {
    backend({ dict_status: () => ({ ...STATUS, installed: false, meta: null }) });
    render(Page);
    const empty = await screen.findByTestId("dict-empty");
    expect(empty.querySelector("svg")).not.toBeNull();
    const btn = screen.getByTestId("get-pack");
    expect(btn).toHaveTextContent("Tải gói từ điển (98.0 MB)");
    expect(btn).toHaveAttribute("href", "/models?filter=dictionary");
    expect(screen.queryByRole("tab")).toBeNull();
  });

  it("AC-014-02: the model store has a Từ điển filter showing dictionary packs", async () => {
    const model = (id: string, kind: ModelView["kind"]): ModelView => ({
      id,
      name: id,
      kind,
      runtime: "sqlite",
      languages: ["ja", "vi", "en"],
      size_bytes: 1,
      ram_required_mb: 80,
      license: "CC-BY-SA-4.0",
      commercial_use: true,
      description: "",
      status: "active",
      replaced_by: null,
      fit: "ok",
      state: { status: "not_installed" },
      state_version: 1,
      active: false,
    });
    invoke.mockImplementation(async (cmd: string) =>
      cmd === "models_list" ? [model("ja-dict", "dictionary"), model("qwen", "translate")] : undefined,
    );
    window.history.replaceState({}, "", "/models?filter=dictionary");
    render(ModelsPage);
    await screen.findAllByTestId("model-card");
    expect(screen.getByRole("button", { name: "Từ điển" })).toHaveAttribute("aria-pressed", "true");
    await waitFor(() => expect(screen.getAllByTestId("model-card")).toHaveLength(1));
    const card = screen.getByTestId("model-card");
    expect(within(card).getByTestId("kind-art")).toHaveAttribute("data-kind", "dictionary");
    expect(within(card).getByRole("button", { name: /Tải/ })).toBeInTheDocument();
  });

  it("AC-014-07: no result → 'Không tìm thấy'; a sentence suggests Phân tích câu", async () => {
    const empty: SearchResult = {
      query: "x",
      kana: null,
      base_form: null,
      hits: [],
      multi_word: true,
      ms: 1,
      other_lang_hits: 0,
      en_search_supported: true,
    };
    backend({ dict_search: () => empty });
    render(Page);
    const input = await screen.findByTestId("dict-search");
    await fireEvent.input(input, { target: { value: "私は学生です" } });
    const none = await screen.findByTestId("no-result", {}, { timeout: 2000 });
    expect(none).toHaveTextContent("Không tìm thấy");
    await fireEvent.click(within(none).getByRole("button", { name: /Phân tích câu/ }));
    expect(await screen.findByTestId("analyze-input")).toHaveValue("私は学生です");
    await waitFor(() =>
      expect(calls("dict_analyze").at(-1)?.[1]).toEqual({ text: "私は学生です", meaning_lang: "vi" }),
    );
  });

  it("AC-014-05: shows 'Dạng gốc' for a conjugated query", async () => {
    backend({
      dict_search: () => ({
        query: "食べた",
        kana: null,
        base_form: "食べる",
        hits: [
          {
            id: 1,
            headword: "食べる",
            reading: "たべる",
            common: true,
            gloss: "to eat",
            gloss_lang: "en",
            gloss_src: "jmdict",
          },
        ],
        multi_word: false,
        ms: 1,
        other_lang_hits: 0,
        en_search_supported: true,
      }),
    });
    render(Page);
    await fireEvent.input(await screen.findByTestId("dict-search"), { target: { value: "食べた" } });
    expect(await screen.findByTestId("base-form", {}, { timeout: 2000 })).toHaveTextContent(
      "Dạng gốc: 食べる",
    );
  });

  it("AC-014-26: history of lookups with delete one / clear all", async () => {
    let hist = ["勉強", "食べる"];
    backend({
      dict_history: () => hist,
      dict_history_remove: (a) => {
        hist = hist.filter((h) => h !== a.query);
      },
      dict_history_clear: () => {
        hist = [];
      },
    });
    render(Page);
    const box = await screen.findByTestId("history");
    await waitFor(() => expect(within(box).getByRole("button", { name: "勉強" })).toBeInTheDocument());
    await fireEvent.click(within(box).getByRole("button", { name: "Xoá “勉強” khỏi lịch sử" }));
    expect(calls("dict_history_remove")[0][1]).toEqual({ query: "勉強" });
    await waitFor(() => expect(within(box).queryByRole("button", { name: "勉強" })).toBeNull());
    await fireEvent.click(within(box).getByRole("button", { name: "Xoá lịch sử" }));
    expect(calls("dict_history_clear")).toHaveLength(1);
    await waitFor(() => expect(box).toHaveTextContent("Chưa có lần tra nào."));
  });

  it("AC-014-26: opening a word records the lookup", async () => {
    backend({
      dict_search: () => ({
        query: "benkyou",
        kana: "べんきょう",
        base_form: null,
        hits: [
          {
            id: 1512670,
            headword: "勉強",
            reading: "べんきょう",
            common: true,
            gloss: "học",
            gloss_lang: "vi",
            gloss_src: "wiktionary",
          },
        ],
        multi_word: false,
        ms: 1,
        other_lang_hits: 0,
        en_search_supported: true,
      }),
      dict_entry: () => entry(),
      dict_history: () => ["benkyou"],
    });
    render(Page);
    await fireEvent.input(await screen.findByTestId("dict-search"), { target: { value: "benkyou" } });
    expect(await screen.findByTestId("romaji-hint", {}, { timeout: 2000 })).toHaveTextContent(
      "romaji → べんきょう",
    );
    await fireEvent.click(await screen.findByTestId("hit"));
    await screen.findByTestId("word-detail");
    expect(calls("dict_history_add")[0][1]).toEqual({ query: "benkyou" });
  });

  it("AC-014-27: star saves to Sổ từ and unstar removes it", async () => {
    let stars = [
      {
        kind: "word",
        key: "1512670",
        headword: "勉強",
        reading: "べんきょう",
        meaning: "học",
        gloss: "học",
        gloss_lang: "vi",
        gloss_src: "wiktionary",
      },
    ];
    backend({
      dict_stars: () => stars,
      dict_star_word: (a) => {
        if (!a.on) stars = [];
      },
    });
    render(Page);
    await fireEvent.click(await screen.findByRole("tab", { name: "Sổ từ" }));
    const nb = await screen.findByTestId("notebook");
    await waitFor(() => expect(nb).toHaveTextContent("勉強"));
    await fireEvent.click(within(nb).getByRole("button", { name: "Bỏ “勉強” khỏi sổ từ" }));
    expect(calls("dict_star_word")[0][1]).toEqual({ id: 1512670, on: false });
    await waitFor(() => expect(nb).not.toHaveTextContent("勉強"));
  });

  it("AC-014-25: sources & licenses screen, reachable from the dictionary and Giới thiệu", async () => {
    const sources: DataSource[] = [
      ["jmdict", "JMdict", "EDRDG", "CC BY-SA 4.0", "CC-BY-SA-4.0.txt"],
      ["kanjidic2", "KANJIDIC2", "EDRDG", "CC BY-SA 4.0", "CC-BY-SA-4.0.txt"],
      ["kanjivg", "KanjiVG", "© Ulrich Apel", "CC BY-SA 3.0", "CC-BY-SA-3.0.txt"],
      ["unihan", "Unicode Unihan", "© Unicode, Inc.", "Unicode License v3", "Unicode-3.0.txt"],
      ["tatoeba", "Tatoeba", "Cộng đồng Tatoeba", "CC BY 2.0 FR", "CC-BY-2.0-FR.txt"],
      ["wiktionary_vi", "Wiktionary tiếng Việt", "Wiktionary", "CC BY-SA 4.0", "CC-BY-SA-4.0.txt"],
      ["unidic", "UniDic", "© The UniDic Consortium", "BSD", "UniDic-BSD.txt"],
      ["lindera", "Lindera", "Lindera contributors", "MIT", "Lindera-MIT.txt"],
    ].map(([id, name, author, license, license_file]) => ({
      id,
      name,
      author,
      license,
      license_file,
      url: `https://example.org/${id}`,
      usage: "x",
    }));
    backend({ dict_sources: () => sources, dict_license: (a) => `FULL TEXT OF ${a.file}` });
    render(Page);
    expect(await screen.findByTestId("sources-link")).toHaveAttribute("href", "/dictionary/sources");

    render(SourcesPage);
    await waitFor(() => expect(screen.getAllByTestId("source-row")).toHaveLength(8));
    const kvg = screen.getAllByTestId("source-row")[2];
    expect(kvg).toHaveTextContent("KanjiVG");
    expect(kvg).toHaveTextContent("© Ulrich Apel");
    expect(kvg).toHaveTextContent("CC BY-SA 3.0");
    expect(within(kvg).getByRole("link")).toHaveAttribute("href", "https://example.org/kanjivg");
    expect(screen.getByTestId("attribution")).toHaveTextContent(
      "Dữ liệu đã được chuyển đổi và bổ sung bởi FlashTransAI — CC BY-SA 4.0",
    );
    await fireEvent.click(within(kvg).getByRole("button", { name: "Xem license" }));
    expect(await screen.findByTestId("license-text")).toHaveTextContent("FULL TEXT OF CC-BY-SA-3.0.txt");

    // "Giới thiệu" section of Settings links here too.
    const settingsSrc = readFileSync(join(__dirname, "..", "settings", "+page.svelte"), "utf8");
    expect(settingsSrc).toMatch(/settings\.about[\s\S]*href="\/dictionary\/sources"/);
  });

  it("AC-014-19: the sentence is kept after 'Xem chi tiết' and coming back to Phân tích câu", async () => {
    backend({ dict_entry: () => entry() });
    render(Page);
    await fireEvent.click(await screen.findByRole("tab", { name: "Phân tích câu" }));
    const input = await screen.findByTestId("analyze-input");
    await fireEvent.input(input, { target: { value: SENTENCE } });
    await screen.findByTestId("tokens", {}, { timeout: 2000 });
    await fireEvent.click(screen.getAllByTestId("token")[3]);
    await fireEvent.click(screen.getByRole("button", { name: "Xem chi tiết" }));
    await screen.findByTestId("word-detail");
    expect(calls("dict_history_add").at(-1)?.[1]).toEqual({ query: "勉強" });
    await fireEvent.click(screen.getByRole("tab", { name: "Phân tích câu" }));
    expect(await screen.findByTestId("analyze-input")).toHaveValue(SENTENCE);
  });

  it("AC-014-23: 'Phân tích' on a Japanese translation opens the analysis tab pre-filled", async () => {
    const onanalyze = vi.fn();
    render(ResultCard, {
      result: {
        id: 1,
        original: SENTENCE,
        translation: "Tôi học tiếng Nhật mỗi ngày.",
        source: "ja",
        target: "vi",
        ms: 10,
        cached: false,
        streaming: false,
        suspicious: false,
        note: null,
        kept: { all: false, count: 0, reason: null, lang: "vi", segments: [] },
        segments: [],
        error: null,
        fading: false,
      } as never,
      onanalyze,
    });
    await fireEvent.click(screen.getByRole("button", { name: /Phân tích/ }));
    expect(onanalyze).toHaveBeenCalledWith(SENTENCE);
    const href = analyzeHref(SENTENCE);
    expect(href.startsWith("/dictionary?tab=analyze&text=")).toBe(true);

    backend();
    window.history.replaceState({}, "", href);
    render(Page);
    expect(await screen.findByTestId("analyze-input")).toHaveValue(SENTENCE);
    await waitFor(() => expect(calls("dict_analyze")[0][1]).toEqual({ text: SENTENCE, meaning_lang: "vi" }));
    expect(screen.getByRole("tab", { name: "Phân tích câu" })).toHaveAttribute("aria-selected", "true");
  });
});

describe("SPEC-014 word & kanji details", () => {
  it("AC-014-08: furigana, reading, Hán Việt, Thông dụng, Vietnamese POS names, English glosses — no AI wait", () => {
    backend();
    const { container } = render(WordDetail, { entry: entry(), ai: AI_ON });
    const ruby = container.querySelector("ruby")!;
    expect(ruby.textContent).toBe("勉強べんきょう");
    expect(ruby.querySelector("rt")).toHaveTextContent("べんきょう");
    expect(screen.getByTestId("hanviet")).toHaveTextContent("MIỄN CƯỜNG");
    expect(screen.getByText("Thông dụng")).toBeInTheDocument();
    const pos = screen.getAllByTestId("pos-tag").map((t) => t.textContent);
    expect(pos).toEqual(["Danh từ", "Động từ する", "Tha động từ"]);
    // SPEC-042: Wiktionary first, then JMdict's English glosses, each labelled EN.
    expect(screen.getAllByTestId("sense")[1]).toHaveTextContent("study");
    expect(screen.getAllByTestId("sense")[1]).toHaveTextContent("EN");
    expect(screen.getAllByTestId("sense")[1]).toHaveTextContent("JMdict");
    expect(posLabel("v5k")).toBe("Động từ nhóm 1");
    expect(posLabel("adj-i")).toBe("Tính từ đuôi い");
    // Has Vietnamese data → no AI request.
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-014-09: Vietnamese meaning from Wiktionary with source label and link", () => {
    backend();
    render(WordDetail, { entry: entry(), ai: AI_ON });
    const vi = screen.getAllByTestId("sense")[0];
    expect(vi).toHaveTextContent("Học, học tập");
    const link = within(vi).getByRole("link", { name: "Wiktionary" });
    expect(link).toHaveAttribute("href", "https://vi.wiktionary.org/wiki/%E5%8B%89%E5%BC%B7");
  });

  it("AC-014-10: no Vietnamese data → AI meaning streams in with the AI label; saved result shows at once", async () => {
    backend();
    const e = entry({ vi: [] });
    render(WordDetail, { entry: e, ai: AI_ON });
    await waitFor(() => expect(calls("dict_explain")[0][1]).toEqual({ target: "word", key: "1512670" }));
    emit({ target: "word", key: "1512670", phase: "streaming", data: { meaning_vi: "học" } });
    const block = await screen.findByTestId("ai-block");
    expect(block).toHaveTextContent(aiLabel());
    expect(screen.getByTestId("ai-meaning")).toHaveTextContent("học");
    expect(screen.getByTestId("ai-caret")).toBeInTheDocument();
    emit({
      target: "word",
      key: "1512670",
      phase: "done",
      data: { meaning_vi: "học, học tập", example_ja: "毎日勉強する。", example_vi: "Học mỗi ngày." },
    });
    await waitFor(() => expect(screen.getByTestId("ai-meaning")).toHaveTextContent("học, học tập"));
    expect(screen.queryByTestId("ai-caret")).toBeNull();
    expect(block).toHaveTextContent("毎日勉強する。");
    expect(screen.getByTestId("ai-notice")).toBeInTheDocument();
    // Events for another word are ignored.
    emit({ target: "word", key: "999", phase: "done", data: { meaning_vi: "khác" } });
    expect(screen.getByTestId("ai-meaning")).toHaveTextContent("học, học tập");
  });

  it("AC-014-10: starring keeps the running AI meaning; a cancelled request stops the caret", async () => {
    backend({ dict_explain: () => 7 });
    const e = entry({ vi: [] });
    const r = render(WordDetail, { entry: e, ai: AI_ON });
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
    emit({ req: 7, target: "word", key: "1512670", phase: "streaming", data: { meaning_vi: "học" } });
    await screen.findByTestId("ai-caret");
    await r.rerender({ entry: { ...e, starred: true }, ai: AI_ON });
    expect(calls("dict_explain")).toHaveLength(1);
    expect(screen.getByTestId("ai-meaning")).toHaveTextContent("học");
    // An older request's events are ignored; this one's cancel ends streaming.
    emit({ req: 3, target: "word", key: "1512670", phase: "done", data: { meaning_vi: "cũ" } });
    expect(screen.getByTestId("ai-meaning")).toHaveTextContent("học");
    emit({ req: 7, target: "word", key: "1512670", phase: "cancelled" });
    await waitFor(() => expect(screen.queryByTestId("ai-caret")).toBeNull());
  });

  it("AC-014-10: a saved AI meaning shows immediately without a new request", () => {
    backend();
    render(WordDetail, { entry: entry({ vi: [], ai: { meaning_vi: "học tập (đã lưu)" } }), ai: AI_ON });
    expect(screen.getByTestId("ai-meaning")).toHaveTextContent("học tập (đã lưu)");
    expect(screen.queryByTestId("ai-caret")).toBeNull();
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-014-11: no AI model → English meaning plus a hint to download one", () => {
    backend();
    render(WordDetail, { entry: entry({ vi: [] }), ai: AI_OFF });
    expect(screen.getAllByTestId("sense")[0]).toHaveTextContent("study");
    expect(screen.getByTestId("ai-hint")).toHaveTextContent(
      "Tải model AI ở Thư viện để xem giải thích tiếng Việt",
    );
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-014-12: up to 5 examples with furigana, translation (EN tagged) and a Tatoeba link", () => {
    backend();
    const examples = [1, 2, 3, 4, 5].map((i) => ({
      id: 1000 + i,
      ja: "毎日勉強する。",
      furigana: [[{ text: "勉強", ruby: "べんきょう" }], [{ text: "する。" }]],
      vi: i < 3 ? { text: `Học ${i}`, id: 2000 + i } : null,
      en: i < 3 ? null : { text: `Study ${i}`, id: 2000 + i },
    }));
    render(WordDetail, { entry: entry({ examples }), ai: AI_OFF });
    const ex = screen.getAllByTestId("example");
    expect(ex).toHaveLength(5);
    expect(ex[0].querySelector("rt")).toHaveTextContent("べんきょう");
    expect(within(ex[0]).queryByText("EN")).toBeNull();
    expect(within(ex[3]).getByText("EN")).toBeInTheDocument();
    expect(within(ex[3]).getByRole("link", { name: "Tatoeba #2004" })).toHaveAttribute(
      "href",
      "https://tatoeba.org/vi/sentences/show/2004",
    );
  });

  it("AC-014-24: word JLPT level only when the pack provides it", () => {
    backend();
    const { unmount } = render(WordDetail, { entry: entry(), ai: AI_OFF });
    expect(screen.queryByTestId("jlpt")).toBeNull();
    unmount();
    render(WordDetail, { entry: entry({ jlpt: 4 }), ai: AI_OFF });
    expect(screen.getByTestId("jlpt")).toHaveTextContent("JLPT N4");
  });

  it("AC-014-27: Lưu toggles the star on the word", async () => {
    backend();
    const onstar = vi.fn();
    render(WordDetail, { entry: entry(), ai: AI_OFF, onstar });
    const btn = screen.getByRole("button", { name: "Lưu vào sổ từ" });
    expect(within(btn).getByTestId("label")).toHaveTextContent("Lưu");
    await fireEvent.click(btn);
    expect(onstar).toHaveBeenCalledWith(true);
  });

  const KANJI: KanjiDetail = {
    literal: "強",
    hanviet: "CƯỜNG",
    on: ["キョウ", "ゴウ"],
    kun: ["つよ.い", "し.いる"],
    meanings: ["strong"],
    meanings_vi: [],
    mt: [],
    strokes: 11,
    radical: 57,
    grade: 2,
    jlpt_old: 3,
    words: Array.from({ length: 20 }, (_, i) => ({
      id: i,
      headword: `強${i}`,
      reading: "きょう",
      common: true,
      gloss: "x",
      gloss_lang: "en" as const,
      gloss_src: "jmdict" as const,
    })),
    stroke_paths: Array.from({ length: 11 }, (_, i) => `M${10 + i},${20 + i}c1,1 2,2 3,3`),
    starred: false,
  };

  it("AC-014-13: kanji Hán Việt, On (katakana), Kun (hiragana), meaning, strokes, radical, grade, old JLPT, ≤20 words", () => {
    render(KanjiPanel, { kanji: KANJI });
    expect(screen.getByTestId("kanji-hanviet")).toHaveTextContent("CƯỜNG");
    expect(screen.getByTestId("kanji-on")).toHaveTextContent("キョウ、ゴウ");
    expect(screen.getByTestId("kanji-kun")).toHaveTextContent("つよ.い、し.いる");
    expect(screen.getByText("strong")).toBeInTheDocument();
    expect(screen.getByTestId("kanji-strokes-count")).toHaveTextContent("11");
    expect(screen.getByText("số 57")).toBeInTheDocument();
    expect(screen.getByTestId("kanji-grade")).toHaveTextContent("lớp 2");
    expect(screen.getByText("JLPT (cũ)")).toBeInTheDocument();
    expect(screen.getByTestId("kanji-jlpt")).toHaveTextContent("cấp 3");
    expect(screen.getByTestId("kanji-jlpt")).not.toHaveTextContent("N");
    expect(within(screen.getByTestId("kanji-words")).getAllByRole("button")).toHaveLength(20);
  });

  it("AC-014-14: 'Xem cách viết' animates numbered strokes with replay; reduced motion is static", async () => {
    render(KanjiPanel, { kanji: KANJI });
    await fireEvent.click(screen.getByRole("button", { name: /Xem cách viết/ }));
    const fig = screen.getByTestId("kanji-strokes");
    expect(fig).toHaveAttribute("data-animated", "true");
    expect(screen.getAllByTestId("stroke")).toHaveLength(11);
    expect(screen.getAllByTestId("stroke")[0]).toHaveClass("animate");
    expect(screen.getAllByTestId("stroke-number").map((n) => n.textContent)).toEqual(
      Array.from({ length: 11 }, (_, i) => String(i + 1)),
    );
    const first = screen.getAllByTestId("stroke")[0];
    await fireEvent.click(screen.getByRole("button", { name: /Phát lại/ }));
    expect(screen.getAllByTestId("stroke")[0]).not.toBe(first); // redrawn from stroke 1

    const mm = vi
      .spyOn(window, "matchMedia")
      .mockImplementation((q: string) => ({ matches: q.includes("reduce"), media: q }) as MediaQueryList);
    const { container } = render(KanjiStrokes, { paths: KANJI.stroke_paths, literal: "強" });
    const still = container.querySelector('[data-testid="kanji-strokes"]')!;
    expect(still).toHaveAttribute("data-animated", "false");
    expect(still.querySelectorAll(".animate")).toHaveLength(0);
    expect(within(still as HTMLElement).queryByRole("button", { name: /Phát lại/ })).toBeNull();
    mm.mockRestore();
  });
});

describe("SPEC-014 sentence analysis", () => {
  async function renderAnalyze(ai = AI_ON, initial = SENTENCE, over = {}) {
    backend(over);
    const r = render(AnalyzeTab, { initial, ai, onopen: vi.fn() });
    await screen.findByTestId("tokens");
    return r;
  }

  it("AC-014-17: AI streams translation, meanings in context and grammar, all labelled AI", async () => {
    await renderAnalyze();
    await fireEvent.click(await screen.findByTestId("ai-run")); // the AI runs only on the button (AC-014-30)
    await waitFor(() => expect(calls("dict_explain")[0][1]).toEqual({ target: "sentence", key: SENTENCE }));
    emit({ target: "sentence", key: SENTENCE, phase: "streaming", data: { translation: "Ngày nào" } });
    await waitFor(() => expect(screen.getByTestId("ai-translation")).toHaveTextContent("Ngày nào"));
    emit({
      target: "sentence",
      key: SENTENCE,
      phase: "done",
      data: {
        translation: "Ngày nào tôi cũng học tiếng Nhật.",
        words: [{ i: 3, meaning: "học" }],
        grammar: [{ pattern: "〜ています", explanation: "hành động đang diễn ra / thói quen" }],
        failed: [],
      },
    });
    await waitFor(() => expect(screen.getByTestId("ai-grammar")).toHaveTextContent("〜ています"));
    expect(screen.getByTestId("ai-translation")).toHaveTextContent("Ngày nào tôi cũng học tiếng Nhật.");
    const blocks = screen.getAllByTestId("ai-block");
    expect(blocks).toHaveLength(2);
    for (const b of blocks) expect(b.querySelector(".ai-label i")).toHaveTextContent("AI");
    expect(screen.getAllByTestId("ai-notice")[0]).toHaveAttribute("title", aiNotice());
    // Meaning in context appears on the word card.
    await fireEvent.click(screen.getAllByTestId("token")[3]);
    expect(screen.getByTestId("context-meaning")).toHaveTextContent("Trong câu này: học AI");
  });

  it("AC-014-18: a part the AI got wrong shows 'AI chưa trả lời được', data stays", async () => {
    await renderAnalyze();
    await fireEvent.click(await screen.findByTestId("ai-run")); // the AI runs only on the button (AC-014-30)
    emit({
      target: "sentence",
      key: SENTENCE,
      phase: "done",
      data: { translation: null, words: null, grammar: [], failed: ["translation", "words"] },
    });
    await waitFor(() =>
      expect(screen.getAllByTestId("ai-error")[0]).toHaveTextContent("AI chưa trả lời được"),
    );
    expect(screen.getAllByTestId("token")).toHaveLength(8);
  });

  it("AC-014-19: clicking a word shows its card: meaning in context, dictionary meaning, Hán Việt, details, star", async () => {
    const onopen = vi.fn();
    backend();
    render(AnalyzeTab, { initial: SENTENCE, ai: AI_ON, onopen });
    await screen.findByTestId("tokens");
    await fireEvent.click(await screen.findByTestId("ai-run")); // the AI runs only on the button (AC-014-30)
    emit({
      target: "sentence",
      key: SENTENCE,
      phase: "done",
      data: { words: [{ i: 3, meaning: "đang học" }] },
    });
    await fireEvent.click(screen.getAllByTestId("token")[3]);
    const card = screen.getByTestId("token-card");
    expect(card).toHaveTextContent("Trong câu này: đang học");
    expect(within(card).getByTestId("dict-meaning")).toHaveTextContent("study");
    expect(card).toHaveTextContent("MIỄN CƯỜNG");
    await fireEvent.click(within(card).getByRole("button", { name: "Xem chi tiết" }));
    expect(onopen).toHaveBeenCalledWith(103);
    await fireEvent.click(within(card).getByRole("button", { name: /Lưu/ }));
    expect(calls("dict_star_word")[0][1]).toEqual({ id: 103, on: true });
    await waitFor(() => expect(within(card).getByTestId("label")).toHaveTextContent("Đã lưu"));
  });

  it("AC-014-20: Furigana / Hán Việt / Romaji toggles act at once and are remembered", async () => {
    const { container, unmount } = await renderAnalyze(AI_OFF);
    expect(container.querySelectorAll(".tokens rt").length).toBeGreaterThan(0);
    expect(screen.getAllByTestId("token-hanviet").length).toBe(8);
    expect(screen.queryByTestId("token-romaji")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Furigana" }));
    await fireEvent.click(screen.getByRole("button", { name: "Hán Việt" }));
    await fireEvent.click(screen.getByRole("button", { name: "Romaji" }));
    expect(container.querySelectorAll(".tokens rt")).toHaveLength(0);
    expect(screen.queryByTestId("token-hanviet")).toBeNull();
    expect(screen.getAllByTestId("token-romaji")[3]).toHaveTextContent("benkyou");
    unmount();
    const again = await renderAnalyze(AI_OFF);
    expect(again.container.querySelectorAll(".tokens rt")).toHaveLength(0);
    expect(screen.getByRole("button", { name: "Romaji" })).toHaveAttribute("aria-pressed", "true");
  });

  it("AC-014-21: more than 2000 characters → limit notice, only the first 2000 analysed", async () => {
    const long = "あ".repeat(MAX_ANALYZE_CHARS + 300);
    backend();
    render(AnalyzeTab, { initial: long, ai: AI_OFF });
    expect(await screen.findByTestId("too-long")).toHaveTextContent("chỉ phân tích 2000 ký tự đầu");
    await waitFor(() => expect(calls("dict_analyze")).toHaveLength(1));
    expect((calls("dict_analyze")[0][1] as { text: string }).text).toHaveLength(MAX_ANALYZE_CHARS);
  });

  it("AC-014-22: leaving the analysis cancels the running AI request", async () => {
    const { unmount } = await renderAnalyze();
    await fireEvent.click(await screen.findByTestId("ai-run"));
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
    const before = calls("dict_cancel").length;
    unmount();
    expect(calls("dict_cancel").length).toBe(before + 1);
  });

  it("AC-014-11: no AI model → analysis still works, with a hint instead of AI parts", async () => {
    await renderAnalyze(AI_OFF);
    expect(screen.getAllByTestId("token")).toHaveLength(8);
    expect(screen.queryByTestId("ai-block")).toBeNull();
    expect(screen.getByTestId("ai-hint")).toHaveTextContent("Tải model AI");
    expect(calls("dict_explain")).toHaveLength(0);
  });
});
