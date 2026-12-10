// SPEC-014 §4.5 — the sentence tab runs the AI only when the user presses "Phân tích bằng AI".
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AiStatus, Analysis, ExplainEvent, SentenceExplanation } from "$lib/dictionary";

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
import { EVENT_EXPLAIN } from "$lib/dictionary";
import { EVENT_SUPPORT, __resetExplainer, type ExplainSupport } from "$lib/explainer.svelte";
import { setLocale } from "$lib/i18n/index.svelte";

const SENTENCE = "毎日日本語を勉強しています。";
const OTHER = "昨日は雨が降りました。";
const AI: AiStatus = { available: true, model_id: "qwen3-1.7b-q4km", explainer: true };
const AVAILABLE: ExplainSupport = {
  available: true,
  model: "qwen3-1.7b-q4km",
  model_name: "Qwen3 1.7B",
  mode: "concurrent",
  translate_model: "hy-mt2-1.8b-q4km",
};
const TRANSLATE_ONLY: ExplainSupport = {
  available: false,
  reason: "translate_only",
  translate_model: "hy-mt2-1.8b-q4km",
  translate_name: "Hy-MT2 1.8B",
  suggest: null,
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
const analysis = (text: string, ai: SentenceExplanation | null = null): Analysis => ({
  text,
  truncated: false,
  tokens: [token("毎日", 0), token("勉強", 2)],
  ms: 1,
  ai,
});

const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);
const order = (cmd: string, pick?: (args: Record<string, unknown>) => boolean) =>
  invoke.mock.calls
    .map((c, i) => ({ c, o: invoke.mock.invocationCallOrder[i] }))
    .filter((x) => x.c[0] === cmd && (!pick || pick(x.c[1] ?? {})))
    .map((x) => x.o);

function emit(name: string, payload: unknown) {
  for (const h of handlers[name] ?? []) h({ payload });
}
const explainEvent = (ev: Partial<ExplainEvent>, key = SENTENCE) =>
  emit(EVENT_EXPLAIN, { req: 1, message: null, data: null, target: "sentence", key, ...ev });
const done = (data: Partial<SentenceExplanation> = {}, key = SENTENCE, req = 1) =>
  explainEvent(
    {
      phase: "done",
      req,
      data: {
        translation: "Ngày nào tôi cũng học tiếng Nhật.",
        words: [{ i: 0, meaning: "mỗi ngày (ngữ cảnh)" }],
        grammar: [{ pattern: "〜ています", explanation: "Hành động đang diễn ra" }],
        failed: [],
        ...data,
      },
    },
    key,
  );

let nextReq = 1;
function backend(over: Record<string, (args: Record<string, unknown>) => unknown> = {}) {
  nextReq = 1;
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown> = {}) => {
    if (over[cmd]) return over[cmd](args);
    switch (cmd) {
      case "dict_analyze":
        return analysis(String(args.text));
      case "dict_explain":
        return nextReq++;
      case "dict_rewrite_support":
        return { supported: true, model: "qwen3-1.7b-q4km" };
      case "dict_rewrite":
        return 7;
      default:
        return undefined;
    }
  });
}

const input = (v: string) => fireEvent.input(screen.getByTestId("analyze-input"), { target: { value: v } });
const runBtn = () => screen.getByTestId("ai-run");
const hasRun = () => screen.queryByTestId("ai-run") !== null;

async function renderAnalyze({
  initial = SENTENCE,
  support = AVAILABLE,
  ai = AI,
}: { initial?: string; support?: ExplainSupport | null; ai?: AiStatus } = {}) {
  __resetExplainer(support);
  const r = render(AnalyzeTab, { initial, ai, meaningLang: "vi" });
  if (initial) await waitFor(() => expect(screen.getByTestId("tokens")).toBeInTheDocument());
  return r;
}
async function press() {
  await fireEvent.click(await screen.findByTestId("ai-run"));
  await waitFor(() => expect(calls("dict_explain").length).toBeGreaterThan(0));
}
const idle = async (ms: number) => {
  vi.useFakeTimers();
  await vi.advanceTimersByTimeAsync(ms);
  vi.useRealTimers();
};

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

describe("SPEC-014 §4.5 AI runs on the button", () => {
  it("AC-014-29: typing analyses after 250 ms, calls dict_explain 0 times in 10 s, shows one enabled button", async () => {
    backend();
    await renderAnalyze({ initial: "" });
    vi.useFakeTimers();
    await input(SENTENCE);
    await vi.advanceTimersByTimeAsync(249);
    expect(calls("dict_analyze")).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    expect(calls("dict_analyze")).toHaveLength(1);
    expect(calls("dict_analyze")[0][1]).toMatchObject({ text: SENTENCE });
    await vi.advanceTimersByTimeAsync(10_000);
    expect(screen.getByTestId("tokens")).toBeInTheDocument();
    expect(calls("dict_explain")).toHaveLength(0);
    expect(screen.queryByTestId("ai-translation")).toBeNull();
    expect(screen.queryByTestId("ai-grammar")).toBeNull();
    expect(screen.queryByTestId("context-meaning")).toBeNull();
    expect(screen.getAllByTestId("ai-run")).toHaveLength(1);
    expect(runBtn()).toBeEnabled();
  });

  it("AC-014-29: a text pre-filled when the tab opens behaves the same", async () => {
    backend();
    await renderAnalyze();
    await idle(10_000);
    expect(calls("dict_analyze")).toHaveLength(1);
    expect(calls("dict_explain")).toHaveLength(0);
    expect(screen.queryByTestId("ai-translation")).toBeNull();
    expect(screen.getAllByTestId("ai-run")).toHaveLength(1);
    expect(runBtn()).toBeEnabled();
  });

  it("AC-014-30: pressing calls dict_explain exactly once and the blocks fill in from the events", async () => {
    backend();
    await renderAnalyze();
    await press();
    expect(calls("dict_explain")).toEqual([["dict_explain", { target: "sentence", key: SENTENCE }]]);
    explainEvent({ phase: "streaming", data: { translation: "Mỗi ngày", failed: [] } });
    await waitFor(() => expect(screen.getByTestId("ai-translation")).toHaveTextContent("Mỗi ngày"));
    done();
    await waitFor(() => expect(screen.getByTestId("ai-grammar")).toHaveTextContent("〜ています"));
    expect(calls("dict_explain")).toHaveLength(1);
  });

  it("AC-014-31: while running the button stays, disabled, busy, labelled, and extra presses do nothing", async () => {
    backend();
    await renderAnalyze();
    await press();
    for (let i = 0; i < 2; i++) await fireEvent.click(runBtn());
    const b = runBtn();
    expect(b).toBeDisabled();
    expect(b).toHaveAttribute("aria-busy", "true");
    expect(b).toHaveTextContent("Đang phân tích…");
    expect(calls("dict_explain")).toHaveLength(1);
  });

  it("AC-014-32: done with no failed part removes the button at once and keeps the blocks", async () => {
    backend();
    await renderAnalyze();
    await press();
    done();
    await tick();
    expect(hasRun()).toBe(false);
    expect(screen.getByTestId("ai-translation")).toHaveTextContent("Ngày nào tôi cũng học tiếng Nhật.");
    expect(screen.getByTestId("ai-grammar")).toBeInTheDocument();
  });

  it("AC-014-33: done with failed parts brings the button back; pressing again makes the second call", async () => {
    backend();
    await renderAnalyze();
    await press();
    done({ failed: ["grammar"], grammar: [] });
    const b = await screen.findByTestId("ai-run");
    expect(b).toBeEnabled();
    expect(b).toHaveTextContent("Phân tích bằng AI");
    expect(screen.getByTestId("ai-translation")).toHaveTextContent("Ngày nào tôi cũng học tiếng Nhật.");
    await fireEvent.click(b);
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(2));
  });

  it("AC-014-33: a rejected dict_explain brings the button back; pressing again makes the second call", async () => {
    backend({
      dict_explain: () => {
        throw new Error("boom");
      },
    });
    await renderAnalyze();
    await press();
    await waitFor(() => expect(runBtn()).toBeEnabled());
    expect(runBtn()).toHaveTextContent("Phân tích bằng AI");
    await fireEvent.click(runBtn());
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(2));
  });

  it("AC-014-33: pressing again, the event of the NEW request may arrive before dict_explain returns its id; an old late event is dropped", async () => {
    let resolveSecond: (n: number) => void = () => {};
    let n = 0;
    backend({
      dict_explain: () => {
        n++;
        return n === 1 ? 1 : new Promise<number>((r) => (resolveSecond = r));
      },
    });
    await renderAnalyze();
    await press();
    done({ failed: ["grammar"], grammar: [] }, SENTENCE, 1);
    await fireEvent.click(await screen.findByTestId("ai-run"));
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(2));
    expect(runBtn()).toHaveTextContent("Đang phân tích…");
    // A late event of the first request is ignored.
    explainEvent({ phase: "streaming", req: 1, data: { translation: "CŨ", failed: [] } });
    await tick();
    expect(screen.getByTestId("ai-translation")).not.toHaveTextContent("CŨ");
    // The new request speaks before its id came back: accepted.
    explainEvent({ phase: "streaming", req: 2, data: { translation: "MỚI", failed: [] } });
    await waitFor(() => expect(screen.getByTestId("ai-translation")).toHaveTextContent("MỚI"));
    resolveSecond(2);
    await tick();
    explainEvent({ phase: "streaming", req: 1, data: { translation: "CŨ", failed: [] } });
    await tick();
    expect(screen.getByTestId("ai-translation")).toHaveTextContent("MỚI");
    done({ translation: "MỚI", failed: [] }, SENTENCE, 2);
    await tick();
    expect(hasRun()).toBe(false); // not stuck on "Đang phân tích…"
  });

  it("AC-014-34: changing the sentence clears the AI at once, cancels A before analysing B, ignores A's late events, no auto run", async () => {
    backend();
    await renderAnalyze();
    await press();
    explainEvent({
      phase: "streaming",
      data: { translation: "BẢN DỊCH CỦA A", words: [{ i: 0, meaning: "NGHĨA A" }], grammar: [], failed: [] },
    });
    await waitFor(() => expect(screen.getByTestId("ai-translation")).toBeInTheDocument());
    await fireEvent.click(screen.getAllByTestId("token")[0]);
    expect(screen.getByTestId("context-meaning")).toBeInTheDocument();
    const cancelsBefore = calls("dict_cancel").length;
    vi.useFakeTimers();
    await input(OTHER);
    await tick();
    // (1) before the debounce
    expect(calls("dict_analyze")).toHaveLength(1);
    expect(screen.queryByTestId("ai-translation")).toBeNull();
    expect(screen.queryByTestId("ai-grammar")).toBeNull();
    expect(screen.queryByTestId("context-meaning")).toBeNull();
    expect(document.body.textContent).not.toContain("BẢN DỊCH CỦA A");
    // (3) late events of A
    explainEvent({ phase: "streaming", data: { translation: "BẢN DỊCH CỦA A", failed: [] } });
    done();
    await tick();
    expect(screen.queryByTestId("ai-translation")).toBeNull();
    expect(screen.queryByTestId("ai-grammar")).toBeNull();
    expect(document.body.textContent).not.toContain("BẢN DỊCH CỦA A");
    await vi.advanceTimersByTimeAsync(250);
    // (2) cancel before analyse(B)
    expect(calls("dict_cancel").length).toBeGreaterThan(cancelsBefore);
    const cancelAt = order("dict_cancel").slice(cancelsBefore)[0];
    const analyseB = order("dict_analyze", (a) => a.text === OTHER)[0];
    expect(cancelAt).toBeLessThan(analyseB);
    // (4) a button, nothing run
    await vi.advanceTimersByTimeAsync(10_000);
    expect(runBtn()).toBeEnabled();
    expect(calls("dict_explain")).toHaveLength(1);
  });

  it("AC-014-35: a change that leaves S the same keeps the AI, the button gone, and no cancel / explain / analyse", async () => {
    backend();
    await renderAnalyze();
    await press();
    done();
    await tick();
    const before = [calls("dict_cancel").length, calls("dict_explain").length, calls("dict_analyze").length];
    await input(`  ${SENTENCE}  `);
    await idle(10_000);
    expect(screen.getByTestId("ai-translation")).toBeInTheDocument();
    expect(hasRun()).toBe(false);
    expect([calls("dict_cancel").length, calls("dict_explain").length, calls("dict_analyze").length]).toEqual(
      before,
    );
  });

  it("AC-014-35: editing only past character 2000 keeps the AI", async () => {
    backend();
    const long = "あ".repeat(2000);
    await renderAnalyze({ initial: long });
    await press();
    explainEvent({ phase: "done", data: { translation: "dài", words: [], grammar: [], failed: [] } }, long);
    await tick();
    expect(hasRun()).toBe(false);
    const before = [calls("dict_cancel").length, calls("dict_explain").length];
    await input(long + "い");
    await idle(10_000);
    expect(screen.getByTestId("ai-translation")).toHaveTextContent("dài");
    expect(hasRun()).toBe(false);
    expect([calls("dict_cancel").length, calls("dict_explain").length]).toEqual(before);
  });

  it("AC-014-36: a saved answer does not show by itself; pressing calls dict_explain once and the blocks show", async () => {
    const saved: SentenceExplanation = {
      translation: "ĐÃ LƯU",
      words: [],
      grammar: [{ pattern: "〜ています", explanation: "đã lưu" }],
      failed: [],
    };
    backend({ dict_analyze: (a) => analysis(String(a.text), saved) });
    await renderAnalyze();
    await idle(10_000);
    expect(screen.queryByTestId("ai-translation")).toBeNull();
    expect(screen.queryByTestId("ai-grammar")).toBeNull();
    expect(document.body.textContent).not.toContain("ĐÃ LƯU");
    expect(runBtn()).toBeEnabled();
    expect(calls("dict_explain")).toHaveLength(0);
    await press();
    expect(calls("dict_explain")).toHaveLength(1);
    explainEvent({ phase: "done", data: saved });
    await waitFor(() => expect(screen.getByTestId("ai-translation")).toHaveTextContent("ĐÃ LƯU"));
    expect(screen.getByTestId("ai-grammar")).toBeInTheDocument();
  });

  it("AC-014-37: when the explanation model becomes available nothing runs; the button offers the analysis and one press runs it", async () => {
    backend();
    await renderAnalyze({ support: TRANSLATE_ONLY, ai: { ...AI, explainer: false } });
    await press();
    explainEvent({
      phase: "done",
      data: { translation: "Chỉ dịch", failed: [], explainer_missing: true },
    });
    await waitFor(() => expect(screen.getByTestId("ai-translation")).toBeInTheDocument());
    expect(calls("dict_explain")).toHaveLength(1);
    emit(EVENT_SUPPORT, AVAILABLE);
    await idle(10_000);
    expect(calls("dict_explain")).toHaveLength(1);
    const b = await screen.findByTestId("ai-run");
    expect(b).toBeEnabled();
    expect(b).toHaveTextContent("Phân tích bằng AI");
    expect(screen.queryByTestId("ai-grammar")).toBeNull();
    await fireEvent.click(b);
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(2));
    expect(calls("dict_explain")[1][1]).toEqual({ target: "sentence", key: SENTENCE });
  });

  it("AC-014-38: with no AI model at all there is no button and no dict_explain", async () => {
    backend();
    await renderAnalyze({ support: null, ai: { available: false, model_id: null, explainer: false } });
    await idle(10_000);
    expect(screen.getByTestId("ai-hint")).toBeInTheDocument();
    expect(hasRun()).toBe(false);
    expect(calls("dict_explain")).toHaveLength(0);
    cleanup();
    __resetExplainer();
    await renderAnalyze({
      support: { available: false, reason: "no_model" },
      ai: { available: false, model_id: null, explainer: false },
    });
    await idle(10_000);
    expect(screen.getByTestId("explainer-notice")).toBeInTheDocument();
    expect(hasRun()).toBe(false);
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-014-39: an empty or blank input has no tokens, no button, no analyse and no explain", async () => {
    backend();
    await renderAnalyze({ initial: "" });
    vi.useFakeTimers();
    await vi.advanceTimersByTimeAsync(10_000);
    expect(hasRun()).toBe(false);
    await input("   \n ");
    await vi.advanceTimersByTimeAsync(10_000);
    expect(screen.queryByTestId("tokens")).toBeNull();
    expect(hasRun()).toBe(false);
    expect(calls("dict_analyze")).toHaveLength(0);
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-014-40: with only a translation model the notice stays, the label says translate, only the translation shows", async () => {
    backend();
    await renderAnalyze({ support: TRANSLATE_ONLY, ai: { ...AI, explainer: false } });
    expect(screen.getByTestId("explainer-notice")).toBeInTheDocument();
    expect(screen.queryByTestId("ai-grammar")).toBeNull();
    expect(runBtn()).toHaveTextContent("Dịch câu bằng AI");
    await press();
    expect(calls("dict_explain")).toHaveLength(1);
    done({ words: undefined, grammar: undefined });
    await waitFor(() => expect(screen.getByTestId("ai-translation")).toBeInTheDocument());
    expect(screen.getByTestId("explainer-notice")).toBeInTheDocument();
    expect(screen.queryByTestId("ai-grammar")).toBeNull();
  });

  it("AC-014-41: changing the meaning language keeps the AI, runs nothing, does not bring the button back", async () => {
    backend();
    const { rerender } = await renderAnalyze();
    await press();
    done();
    await tick();
    await rerender({ initial: SENTENCE, ai: AI, meaningLang: "en" });
    await waitFor(() => expect(calls("dict_analyze").length).toBeGreaterThanOrEqual(2));
    await idle(10_000);
    expect(screen.getByTestId("ai-translation")).toHaveTextContent("Ngày nào tôi cũng học tiếng Nhật.");
    expect(hasRun()).toBe(false);
    expect(calls("dict_explain")).toHaveLength(1);
  });

  it("AC-014-42: an error with a code shows ExplainFailure without the button; Thử lại calls once more", async () => {
    backend();
    await renderAnalyze();
    await press();
    explainEvent({ phase: "error", message: "model_start_failed", code: "model_start_failed" });
    expect(await screen.findByTestId("explain-failure")).toBeInTheDocument();
    expect(hasRun()).toBe(false);
    await fireEvent.click(screen.getByTestId("explain-retry"));
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(2));
    expect(calls("dict_explain")[1][1]).toEqual({ target: "sentence", key: SENTENCE });
  });

  it("AC-014-42: needs-pause pauses the pipeline, then explains exactly once more", async () => {
    backend({ pipeline_pause: () => ({}) });
    await renderAnalyze();
    await press();
    explainEvent({ phase: "error", req: 1, message: "explainer_needs_pause", code: "explainer_needs_pause" });
    await tick();
    expect(hasRun()).toBe(false);
    await fireEvent.click(await screen.findByTestId("explain-pause"));
    await waitFor(() => expect(calls("dict_explain")).toHaveLength(2));
    expect(calls("pipeline_pause")).toHaveLength(1);
    expect(order("pipeline_pause")[0]).toBeLessThan(order("dict_explain")[1]);
  });

  it("AC-014-43: the rewrite button is not locked before the AI runs, locked while it runs, and the AI button is locked while rewriting", async () => {
    backend();
    await renderAnalyze();
    await waitFor(() => expect(screen.getByTestId("rewrite-button")).toBeEnabled()); // (a)
    await press();
    await waitFor(() => expect(screen.getByTestId("rewrite-button")).toBeDisabled()); // (b)
    cleanup();
    for (const k of Object.keys(handlers)) delete handlers[k];
    invoke.mockClear();
    backend();
    await renderAnalyze();
    await fireEvent.click(await waitFor(() => screen.getByTestId("rewrite-button")));
    await waitFor(() => expect(runBtn()).toBeDisabled()); // (c)
    expect(screen.getByTestId("ai-run-why")).toHaveTextContent("Đang tạo gợi ý cách nói — đợi xong rồi bấm");
    expect(calls("dict_explain")).toHaveLength(0);
  });

  it("AC-014-44: the labels come from the four dict.ai_run keys in every language", async () => {
    const keys = ["analyze", "translate", "running", "busy_rewrite"].map((k) => `dict.ai_run.${k}`);
    for (const l of ["vi", "en", "ja"]) {
      const j = JSON.parse(readFileSync(join(__dirname, `../../i18n/locales/${l}.json`), "utf8"));
      for (const k of keys) expect(typeof j[k] === "string" && j[k].length > 0, `${l}:${k}`).toBe(true);
    }
    const label = (l: "vi" | "en" | "ja", k: string) => {
      const j = JSON.parse(readFileSync(join(__dirname, `../../i18n/locales/${l}.json`), "utf8"));
      return j[`dict.ai_run.${k}`] as string;
    };
    for (const l of ["en", "ja"] as const) {
      cleanup();
      backend();
      setLocale(l);
      await renderAnalyze();
      expect(runBtn()).toHaveTextContent(label(l, "analyze"));
      await press();
      expect(runBtn()).toHaveTextContent(label(l, "running"));
      expect(label(l, "analyze")).not.toBe(label("vi", "analyze"));
    }
    cleanup();
    backend();
    setLocale("en");
    await renderAnalyze({ support: TRANSLATE_ONLY, ai: { ...AI, explainer: false } });
    expect(runBtn()).toHaveTextContent(label("en", "translate"));
    setLocale("qps");
    await tick();
    expect(runBtn().textContent).toContain("⟦");
  });

  it("AC-014-45: the button follows the tokens and the open token card, and precedes the notice / rewrite / translation", async () => {
    backend();
    await renderAnalyze();
    await fireEvent.click(screen.getAllByTestId("token")[0]);
    const follows = (a: Element, b: Element) =>
      !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
    const b = runBtn();
    expect(follows(screen.getByTestId("tokens"), b)).toBe(true);
    expect(follows(screen.getByTestId("token-card"), b)).toBe(true);
    await waitFor(() => expect(screen.getByTestId("rewrite-panel")).toBeInTheDocument());
    expect(follows(b, screen.getByTestId("rewrite-panel"))).toBe(true);
    await press();
    explainEvent({ phase: "streaming", data: { translation: "x", failed: [] } });
    await waitFor(() => expect(screen.getByTestId("ai-translation")).toBeInTheDocument());
    expect(follows(runBtn(), screen.getByTestId("ai-translation"))).toBe(true);
    cleanup();
    backend();
    await renderAnalyze({ support: TRANSLATE_ONLY, ai: { ...AI, explainer: false } });
    expect(follows(screen.getByTestId("tokens"), runBtn())).toBe(true);
    expect(follows(runBtn(), screen.getByTestId("explainer-notice"))).toBe(true);
  });

  const key = (init: KeyboardEventInit) => {
    const ev = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, key: "Enter", ...init });
    screen.getByTestId("analyze-input").dispatchEvent(ev);
    return ev;
  };

  it("AC-014-46: Ctrl+Enter and Cmd+Enter with the button on run the AI once, like a press, without a new line", async () => {
    for (const mod of [{ ctrlKey: true }, { metaKey: true }]) {
      cleanup();
      invoke.mockReset();
      backend();
      await renderAnalyze();
      const ev = key(mod);
      expect(ev.defaultPrevented).toBe(true);
      await waitFor(() => expect(calls("dict_explain")).toHaveLength(1));
      expect(calls("dict_explain")[0][1]).toEqual({ target: "sentence", key: SENTENCE });
      expect(screen.getByTestId("analyze-input")).toHaveValue(SENTENCE);
    }
  });

  it("AC-014-46: with the button disabled or gone Ctrl/Cmd+Enter does nothing", async () => {
    backend();
    await renderAnalyze();
    await press(); // disabled while running
    key({ ctrlKey: true });
    key({ metaKey: true });
    await tick();
    expect(calls("dict_explain")).toHaveLength(1);
    done(); // button gone
    await tick();
    expect(hasRun()).toBe(false);
    key({ ctrlKey: true });
    key({ metaKey: true });
    await tick();
    expect(calls("dict_explain")).toHaveLength(1);
  });

  it("AC-014-46: a plain Enter is left alone and runs nothing", async () => {
    backend();
    await renderAnalyze();
    const ev = key({});
    await tick();
    expect(ev.defaultPrevented).toBe(false);
    expect(calls("dict_explain")).toHaveLength(0);
  });
});
