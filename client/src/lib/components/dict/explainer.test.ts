// SPEC-045 — the Dictionary without an explanation model: one notice, no empty blocks.
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AiStatus, Analysis, Entry, ExplainEvent } from "$lib/dictionary";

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

import AnalyzeTab from "./AnalyzeTab.svelte";
import ExplainerNotice from "./ExplainerNotice.svelte";
import WordDetail from "./WordDetail.svelte";
import { EVENT_EXPLAIN } from "$lib/dictionary";
import {
  EVENT_SUPPORT,
  HIDDEN_KEY,
  __resetExplainer,
  startExplainer,
  type ExplainSupport,
} from "$lib/explainer.svelte";
import { setLocale } from "$lib/i18n/index.svelte";

const AI: AiStatus = { available: true, model_id: "hy-mt2-1.8b-q4km", explainer: false };
const SENTENCE = "毎日日本語を勉強しています。";

const TRANSLATE_ONLY: ExplainSupport = {
  available: false,
  reason: "translate_only",
  translate_model: "hy-mt2-1.8b-q4km",
  translate_name: "Hy-MT2 1.8B",
  suggest: {
    id: "qwen3-1.7b-q4km",
    name: "Qwen3 1.7B",
    size_bytes: 1_107_409_472,
    installed: false,
    blocked_reasons: [],
  },
};
const AVAILABLE: ExplainSupport = {
  available: true,
  model: "qwen3-1.7b-q4km",
  model_name: "Qwen3 1.7B",
  mode: "concurrent",
  translate_model: "hy-mt2-1.8b-q4km",
};

const token = (surface: string, i: number) => ({
  surface,
  start: i,
  reading: surface,
  furigana: [{ text: surface }],
  base: surface,
  pos: "noun" as const,
  pos_label: "Danh từ",
  hanviet: "",
  romaji: "",
  entry_id: 100 + i,
  gloss: null,
  gloss_lang: null,
  gloss_src: null,
});

const analysis = (text: string): Analysis => ({
  text,
  truncated: false,
  tokens: [token("毎日", 0), token("勉強", 2)],
  ms: 1,
  ai: null,
});

function entry(over: Partial<Entry> = {}): Entry {
  return {
    id: 7,
    headword: "勉強",
    reading: "べんきょう",
    furigana: [{ text: "勉強", ruby: "べんきょう" }],
    kanji_forms: ["勉強"],
    readings: ["べんきょう"],
    hanviet: "",
    common: true,
    senses: [{ pos: ["n"], misc: [], glosses: ["study"] }],
    vi: [],
    mt: [],
    ai: null,
    examples: [],
    kanji: [],
    jlpt: null,
    starred: false,
    ...over,
  } as Entry;
}

const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);

function emit(name: string, payload: unknown) {
  for (const h of handlers[name] ?? []) h({ payload });
}
const explainEvent = (ev: Partial<ExplainEvent>) =>
  emit(EVENT_EXPLAIN, { req: 1, message: null, data: null, target: "sentence", key: SENTENCE, ...ev });

function backend(over: Record<string, (args: Record<string, unknown>) => unknown> = {}) {
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown> = {}) => {
    if (over[cmd]) return over[cmd](args);
    if (cmd === "dict_analyze") return analysis(String(args.text));
    if (cmd === "dict_explain") return 1;
    return undefined;
  });
}

async function renderAnalyze(ai = AI) {
  render(AnalyzeTab, { initial: SENTENCE, ai, meaningLang: "vi" });
  await waitFor(() => expect(screen.getByTestId("tokens")).toBeInTheDocument());
}

beforeEach(() => {
  invoke.mockReset();
  for (const k of Object.keys(handlers)) delete handlers[k];
  localStorage.clear();
  __resetExplainer();
  setLocale("vi");
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  __resetExplainer();
});

const notices = () => document.querySelectorAll('[data-testid="explainer-notice"]');

describe("SPEC-045 the Dictionary without an explanation model", () => {
  it("AC-045-17: the support is read once and follows the event, with no timer", async () => {
    vi.useFakeTimers();
    backend({ explain_support: () => TRANSLATE_ONLY });
    await startExplainer();
    expect(calls("explain_support")).toHaveLength(1);
    render(ExplainerNotice);
    await act(() => emit(EVENT_SUPPORT, AVAILABLE));
    expect(notices()).toHaveLength(0);
    await act(() => emit(EVENT_SUPPORT, { ...TRANSLATE_ONLY, reason: "disabled" }));
    expect(screen.getByText("Giải thích AI đang tắt.")).toBeInTheDocument();
    expect(calls("explain_support")).toHaveLength(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("AC-045-36: a translation-only model still translates the sentence; no grammar, no word meanings", async () => {
    __resetExplainer(TRANSLATE_ONLY);
    backend();
    await renderAnalyze();
    await fireEvent.click(await screen.findByTestId("ai-run")); // the AI runs only on the button (AC-014-30)
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
    explainEvent({ phase: "done", data: { translation: "Ngày nào tôi cũng học.", failed: [] } });
    await waitFor(() =>
      expect(screen.getByTestId("ai-translation")).toHaveTextContent("Ngày nào tôi cũng học."),
    );
    expect(screen.queryByTestId("ai-grammar")).toBeNull();
    expect(screen.queryByTestId("context-meaning")).toBeNull();
    expect(screen.queryByText(/Nghĩa từng từ/)).toBeNull();
    expect(screen.queryByTestId("explainer-hint")).toBeNull();
    await fireEvent.click(screen.getAllByTestId("token")[0]);
    expect(screen.queryByTestId("context-meaning")).toBeNull();
    expect(notices()).toHaveLength(1);
  });

  it("AC-045-37: a word with no Vietnamese meaning gets the notice, never an AI block or a call", async () => {
    vi.useFakeTimers();
    __resetExplainer(TRANSLATE_ONLY);
    backend();
    render(WordDetail, { entry: entry(), ai: AI, meaningLang: "vi" });
    await vi.advanceTimersByTimeAsync(10_000);
    expect(screen.queryByTestId("ai-meaning")).toBeNull();
    expect(screen.queryByRole("button", { name: "Giải thích bằng AI" })).toBeNull();
    expect(calls("dict_explain")).toHaveLength(0);
    expect(notices()).toHaveLength(1);
    cleanup();
    // A machine translation exists: no AI button, and no notice either.
    render(WordDetail, { entry: entry({ mt: [{ ord: 0, gloss: "học" }] }), ai: AI, meaningLang: "vi" });
    await vi.advanceTimersByTimeAsync(10_000);
    expect(screen.queryByRole("button", { name: "Giải thích bằng AI" })).toBeNull();
    expect(notices()).toHaveLength(0);
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-045-38: never more than one notice, even with the analysis and a word open together", async () => {
    __resetExplainer(TRANSLATE_ONLY);
    backend();
    await renderAnalyze();
    expect(notices()).toHaveLength(1);
    render(WordDetail, { entry: entry(), ai: AI, meaningLang: "vi" });
    expect(notices()).toHaveLength(1);
    cleanup();
    // The old sentences are gone from the code.
    const walk = (dir: string): string[] =>
      readdirSync(dir).flatMap((f) => {
        const p = join(dir, f);
        return statSync(p).isDirectory() ? walk(p) : [p];
      });
    const src = join(__dirname, "../../..");
    for (const f of walk(src).filter((p) => /\.(svelte|ts)$/.test(p) && !p.endsWith(".test.ts"))) {
      expect(readFileSync(f, "utf8"), f).not.toContain("chỉ chuyên dịch");
      expect(readFileSync(f, "utf8"), f).not.toContain("the_selected_model_only_translates");
    }
  });

  it("AC-045-39: each reason has its sentence and its action", async () => {
    const link = (name: string) => screen.getByRole("link", { name });
    __resetExplainer(TRANSLATE_ONLY);
    render(ExplainerNotice);
    expect(
      await screen.findByText("Hy-MT2 1.8B chỉ dịch, không giải thích nghĩa từ và ngữ pháp."),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Tải Qwen3 1.7B (1,1 GB)" })).toBeInTheDocument();
    expect(link("Chọn model giải thích")).toHaveAttribute("href", "/models?role=explain");
    cleanup();

    __resetExplainer({ ...TRANSLATE_ONLY, suggest: null });
    render(ExplainerNotice);
    expect(screen.queryByRole("button", { name: /Tải/ })).toBeNull();
    expect(link("Chọn model giải thích")).toBeInTheDocument();
    cleanup();

    __resetExplainer({ available: false, reason: "disabled", translate_model: "x" });
    backend();
    render(ExplainerNotice);
    expect(screen.getByText("Giải thích AI đang tắt.")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Bật lại" }));
    expect(calls("model_set_explainer")).toEqual([["model_set_explainer", { value: "auto" }]]);
    cleanup();

    __resetExplainer({
      available: false,
      reason: "blocked",
      model: "q",
      model_name: "Qwen3 4B",
      blocked_reasons: [{ code: "ram", required_mb: 4608, available_mb: 4096 }],
    });
    render(ExplainerNotice);
    expect(screen.getByText(/Máy không đủ cấu hình cho Qwen3 4B: /)).toBeInTheDocument();
    expect(link("Chọn model giải thích")).toBeInTheDocument();
    cleanup();

    __resetExplainer({ available: false, reason: "no_model" });
    render(ExplainerNotice);
    expect(link("Thư viện")).toHaveAttribute("href", "/models?filter=translate");
  });

  it("AC-045-40: download from the notice, follow its progress, then explain the sentence again", async () => {
    __resetExplainer(TRANSLATE_ONLY);
    backend({ explain_support: () => TRANSLATE_ONLY });
    await renderAnalyze();
    await fireEvent.click(await screen.findByTestId("ai-run")); // the AI runs only on the button (AC-014-30)
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
    explainEvent({
      phase: "done",
      data: { translation: "Ngày nào tôi cũng học.", failed: [], explainer_missing: true },
    });
    await fireEvent.click(screen.getByRole("button", { name: /Tải Qwen3 1,7B|Tải Qwen3 1.7B/ }));
    expect(calls("model_download")).toEqual([["model_download", { id: "qwen3-1.7b-q4km" }]]);
    await act(() =>
      emit("model://progress", {
        id: "qwen3-1.7b-q4km",
        downloaded_bytes: 50,
        total_bytes: 100,
        bytes_per_sec: 1,
        source_index: 0,
      }),
    );
    expect(screen.getByTestId("explainer-progress")).toHaveTextContent("Đang tải Qwen3 1.7B — 50 %");
    await act(() => emit(EVENT_SUPPORT, AVAILABLE));
    await waitFor(() => expect(notices()).toHaveLength(0));
    // Nothing runs by itself (AC-014-37); the button now offers the full analysis.
    expect(calls("dict_explain")).toHaveLength(1);
    await fireEvent.click(await screen.findByRole("button", { name: "Phân tích bằng AI" }));
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(2));
    expect(calls("dict_explain")[1][1]).toEqual({ target: "sentence", key: SENTENCE });
  });

  it("AC-045-41: hiding keeps the reason, a new reason shows it again, availability forgets it", async () => {
    __resetExplainer(TRANSLATE_ONLY);
    render(ExplainerNotice);
    await fireEvent.click(screen.getByRole("button", { name: "Ẩn thông báo" }));
    expect(localStorage.getItem(HIDDEN_KEY)).toBe("translate_only");
    expect(notices()).toHaveLength(0);
    cleanup();
    __resetExplainer(TRANSLATE_ONLY);
    render(ExplainerNotice);
    expect(notices()).toHaveLength(0);
    backend();
    await startExplainer();
    await act(() => emit(EVENT_SUPPORT, { ...TRANSLATE_ONLY, reason: "disabled" }));
    expect(notices()).toHaveLength(1);
    await act(() => emit(EVENT_SUPPORT, AVAILABLE));
    expect(localStorage.getItem(HIDDEN_KEY)).toBeNull();
  });

  it("AC-045-41: after another reason, the same reason shows the notice again", async () => {
    backend();
    __resetExplainer(TRANSLATE_ONLY);
    render(ExplainerNotice);
    await fireEvent.click(screen.getByRole("button", { name: "Ẩn thông báo" }));
    expect(notices()).toHaveLength(0);
    await startExplainer();
    await act(() => emit(EVENT_SUPPORT, { ...TRANSLATE_ONLY, reason: "disabled" }));
    expect(notices()).toHaveLength(1);
    await act(() => emit(EVENT_SUPPORT, TRANSLATE_ONLY));
    expect(notices()).toHaveLength(1);
    expect(localStorage.getItem(HIDDEN_KEY)).toBeNull();
  });

  it("AC-045-42: every notice string goes through t()", () => {
    setLocale("qps");
    const supports: ExplainSupport[] = [
      TRANSLATE_ONLY,
      { available: false, reason: "disabled" },
      { available: false, reason: "blocked", model_name: "Q", blocked_reasons: [] },
      { available: false, reason: "no_model" },
    ];
    for (const s of supports) {
      __resetExplainer(s);
      const { container, unmount } = render(ExplainerNotice);
      const text = container.textContent ?? "";
      expect(text, String(s.reason)).toContain("⟦");
      expect(container.querySelector("button")?.textContent ?? "⟦").toContain("⟦");
      unmount();
    }
  });

  it("AC-045-44: the new components use only design tokens for colours", () => {
    const files = ["ExplainerNotice.svelte", "ExplainFailure.svelte"];
    for (const f of files) {
      const src = readFileSync(join(__dirname, f), "utf8");
      const style =
        (src.match(/<style>[\s\S]*<\/style>/)?.[0] ?? "") + (src.match(/style="[^"]*"/g) ?? []).join("");
      expect(style, f).not.toMatch(/#[0-9a-fA-F]{3,8}\b|rgb\(|hsl\(/);
    }
  });

  it("AC-045-45: the notice is a polite status, readable by keyboard", async () => {
    __resetExplainer(TRANSLATE_ONLY);
    render(ExplainerNotice);
    const n = screen.getByTestId("explainer-notice");
    expect(n).toHaveAttribute("role", "status");
    expect(n).toHaveAttribute("aria-live", "polite");
    expect(screen.queryByRole("alert")).toBeNull();
    for (const b of screen.getAllByRole("button")) expect(b.tagName).toBe("BUTTON");
  });

  it("AC-045-23: when the machine cannot hold two models the user can pause and explain", async () => {
    __resetExplainer(AVAILABLE);
    backend({ pipeline_pause: () => ({}) });
    render(AnalyzeTab, { initial: SENTENCE, ai: { ...AI, explainer: true }, meaningLang: "vi" });
    await fireEvent.click(await screen.findByTestId("ai-run")); // the AI runs only on the button (AC-014-30)
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
    explainEvent({ phase: "error", message: "explainer_needs_pause", code: "explainer_needs_pause" });
    const f = await screen.findByTestId("explain-failure");
    expect(f).toHaveTextContent("Đang dịch vùng màn hình.");
    await fireEvent.click(screen.getByRole("button", { name: "Tạm dừng dịch và giải thích" }));
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(2));
    expect(calls("pipeline_pause")).toHaveLength(1);
  });

  it("AC-045-24: an explanation stopped for a translation says so and can be retried", async () => {
    __resetExplainer(AVAILABLE);
    backend();
    render(AnalyzeTab, { initial: SENTENCE, ai: { ...AI, explainer: true }, meaningLang: "vi" });
    await fireEvent.click(await screen.findByTestId("ai-run")); // the AI runs only on the button (AC-014-30)
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
    explainEvent({
      phase: "cancelled",
      message: "preempted_by_translation",
      code: "preempted_by_translation",
    });
    expect(await screen.findByText("Đã dừng giải thích AI để dịch vùng màn hình.")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Thử lại" }));
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(2));
  });

  it("AC-045-28: a model that did not start shows an error with Thử lại", async () => {
    __resetExplainer(AVAILABLE);
    backend();
    render(AnalyzeTab, { initial: SENTENCE, ai: { ...AI, explainer: true }, meaningLang: "vi" });
    await fireEvent.click(await screen.findByTestId("ai-run")); // the AI runs only on the button (AC-014-30)
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
    explainEvent({ phase: "error", message: "model_start_failed", code: "model_start_failed" });
    expect(await screen.findByTestId("explain-retry")).toBeInTheDocument();
  });
});
