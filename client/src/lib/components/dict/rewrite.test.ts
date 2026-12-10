// SPEC-041 — "Gợi ý cách nói" in the sentence analysis tab, and SPEC-045 AC-045-46 / AC-045-36 for it.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AiStatus, Analysis, RewriteEvent, RewriteResult, RewriteSupport } from "$lib/dictionary";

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
import RewritePanel from "./RewritePanel.svelte";
import { EVENT_EXPLAIN, EVENT_REWRITE, REGISTER_KEY } from "$lib/dictionary";
import { __resetExplainer, type ExplainSupport } from "$lib/explainer.svelte";
import { markOf, markRanges, nextRegister } from "$lib/rewrite.svelte";
import { setLocale } from "$lib/i18n/index.svelte";

const SENTENCE = "毎日日本語を勉強しています。";
const REWRITTEN = "毎日日本語を勉強しております。";
const AI: AiStatus = { available: true, model_id: "qwen3-4b-2507-q4km", explainer: true };
const AVAILABLE: ExplainSupport = {
  available: true,
  model: "qwen3-4b-2507-q4km",
  model_name: "Qwen3 4B",
  mode: "shared",
  translate_model: "qwen3-4b-2507-q4km",
};
const TRANSLATE_ONLY: ExplainSupport = {
  available: false,
  reason: "translate_only",
  translate_model: "hy-mt2-1.8b-q4km",
  translate_name: "Hy-MT2 1.8B",
};
const SUPPORTED: RewriteSupport = { supported: true, model: "qwen3-4b-2507-q4km" };
const RESULT: RewriteResult = {
  rewrite: REWRITTEN,
  explanation: "Dạng lịch sự hơn, dùng khi nói với cấp trên.",
  changes: [{ from: "しています", to: "しております", note: "Dạng khiêm nhường" }],
  unchanged: false,
  failed: [],
  model: "qwen3-4b-2507-q4km",
};

const token = (surface: string, start: number, ruby?: string) => ({
  surface,
  start,
  reading: surface,
  furigana: [ruby ? { text: surface, ruby } : { text: surface }],
  base: surface,
  pos: "noun" as const,
  pos_label: "Danh từ",
  hanviet: "",
  romaji: "",
  entry_id: null,
  gloss: null,
  gloss_lang: null,
  gloss_src: null,
});

const analysis = (text: string): Analysis => ({
  text,
  truncated: false,
  tokens: [token("毎日", 0), token("日本語", 2), token("を", 5), token("勉強", 6), token("しています", 8)],
  ms: 1,
  ai: null,
});

const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);

function emit(name: string, payload: unknown) {
  for (const h of handlers[name] ?? []) h({ payload });
}
const rewriteEvent = (ev: Partial<RewriteEvent>) =>
  emit(EVENT_REWRITE, { req: 7, key: SENTENCE, register: "colleague", lang: "vi", phase: "done", ...ev });
const done = (ev: Partial<RewriteEvent> = {}, data: Partial<RewriteResult> = {}) =>
  rewriteEvent({ phase: "done", data: { ...RESULT, ...data }, ...ev });

let lastReq = 6;
function backend(over: Record<string, (args: Record<string, unknown>) => unknown> = {}) {
  invoke.mockImplementation(async (cmd: string, args: Record<string, unknown> = {}) => {
    if (over[cmd]) return over[cmd](args);
    switch (cmd) {
      case "dict_rewrite_support":
        return SUPPORTED;
      case "dict_rewrite":
        return ++lastReq;
      case "dict_analyze":
        return String(args.text) === REWRITTEN
          ? { ...analysis(REWRITTEN), tokens: [token("毎日", 0, "まいにち"), token("勉強", 6, "べんきょう")] }
          : analysis(String(args.text));
      case "dict_explain":
        return 1;
      default:
        return undefined;
    }
  });
}

type PanelProps = Partial<{
  source: string;
  explaining: boolean;
  furigana: boolean;
  meaningLang: "vi" | "en";
}>;

async function renderPanel(props: PanelProps = {}) {
  const r = render(RewritePanel, {
    source: SENTENCE,
    explaining: false,
    furigana: true,
    meaningLang: "vi",
    ...props,
  });
  await waitFor(() => expect(handlers[EVENT_REWRITE]?.length).toBe(1));
  return r;
}

async function pressAndFinish(register = "colleague") {
  await fireEvent.click(await screen.findByTestId("rewrite-button"));
  await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
  await act(() => done({ register: register as RewriteEvent["register"] }));
}

async function renderAnalyze(support: ExplainSupport | null = AVAILABLE, ai: AiStatus = AI) {
  __resetExplainer(support);
  render(AnalyzeTab, { initial: SENTENCE, ai, meaningLang: "vi" });
  await waitFor(() => expect(screen.getByTestId("tokens")).toBeInTheDocument());
}

const finishExplanation = () =>
  act(() =>
    emit(EVENT_EXPLAIN, {
      req: 1,
      target: "sentence",
      key: SENTENCE,
      phase: "done",
      message: null,
      data: { translation: "Tôi học tiếng Nhật.", words: [], grammar: [], failed: [] },
    }),
  );

beforeEach(() => {
  lastReq = 6;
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

describe("SPEC-041 when the button is there", () => {
  it("AC-041-01: with a qualified model and a short Japanese sentence the button is on", async () => {
    backend();
    await renderPanel();
    const b = await screen.findByTestId("rewrite-button");
    expect(b).toHaveTextContent("Gợi ý cách nói");
    expect(b).toBeEnabled();
    expect(screen.queryByTestId("rewrite-why")).toBeNull();
  });

  it("AC-041-02: nothing is asked of the model until the learner presses the button", async () => {
    vi.useFakeTimers();
    backend();
    render(RewritePanel, { source: SENTENCE, explaining: false, furigana: true, meaningLang: "vi" });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(calls("dict_rewrite")).toHaveLength(0);
    expect(calls("dict_rewrite_cancel")).toHaveLength(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it("AC-041-03: while the sentence is explained the button is off with its reason, and on again after", async () => {
    backend();
    const { rerender } = await renderPanel({ explaining: true });
    const b = await screen.findByTestId("rewrite-button");
    expect(b).toBeDisabled();
    expect(screen.getByTestId("rewrite-why")).toHaveTextContent("Đang giải thích câu — đợi xong rồi bấm");
    await rerender({ explaining: false });
    expect(b).toBeEnabled();
    expect(screen.queryByTestId("rewrite-why")).toBeNull();
  });

  it("AC-041-04: without any AI model there is no button and no hint of its own", async () => {
    backend();
    await renderAnalyze(null, { available: false, model_id: null, explainer: false });
    expect(screen.queryByTestId("rewrite-panel")).toBeNull();
    expect(screen.queryByTestId("rewrite-button")).toBeNull();
    expect(document.body.textContent).not.toContain("Gợi ý cách nói");
    expect(calls("dict_rewrite_support")).toHaveLength(0);
  });

  it("AC-041-05: without a usable explanation model the block is hidden, not disabled", async () => {
    for (const reason of ["translate_only", "disabled", "blocked", "no_model"]) {
      invoke.mockReset();
      backend({ dict_rewrite_support: () => ({ supported: false, reason }) });
      const { unmount } = await renderPanel();
      await waitFor(() => expect(calls("dict_rewrite_support").length).toBeGreaterThan(0));
      expect(screen.queryByTestId("rewrite-panel"), reason).toBeNull();
      expect(screen.queryByTestId("rewrite-button"), reason).toBeNull();
      unmount();
      for (const k of Object.keys(handlers)) delete handlers[k];
    }
  });

  it("AC-041-06: a model that did not pass the eval gives a disabled button, the reason, the model to get and the Library link", async () => {
    backend({
      dict_rewrite_support: () => ({
        supported: false,
        reason: "model_not_qualified",
        model: "qwen3-1.7b-q4km",
        suggest: [{ id: "qwen3-4b-2507-q4km", name: "Qwen3 4B" }],
      }),
    });
    await renderPanel();
    const b = await screen.findByTestId("rewrite-button");
    expect(b).toBeDisabled();
    const why = screen.getByTestId("rewrite-why");
    expect(why).toHaveTextContent("Model hiện tại chưa đạt kiểm tra chất lượng cho tính năng này.");
    expect(why).toHaveTextContent("Qwen3 4B");
    expect(within(why).getByRole("link")).toHaveAttribute("href", "/models?filter=translate");
  });

  it("AC-041-07: a sentence without Japanese is refused with its reason", async () => {
    backend();
    await renderPanel({ source: "hello" });
    expect(await screen.findByTestId("rewrite-button")).toBeDisabled();
    expect(screen.getByTestId("rewrite-why")).toHaveTextContent("Chỉ hỗ trợ câu tiếng Nhật");
  });

  it("AC-041-08: 200 characters pass, 201 do not", async () => {
    backend();
    const { rerender } = await renderPanel({ source: "あ".repeat(200) });
    expect(await screen.findByTestId("rewrite-button")).toBeEnabled();
    await rerender({ source: "あ".repeat(201) });
    expect(screen.getByTestId("rewrite-button")).toBeDisabled();
    expect(screen.getByTestId("rewrite-why")).toHaveTextContent(
      "Gợi ý cách nói chỉ dùng cho câu tối đa 200 ký tự",
    );
  });
});

describe("SPEC-041 the five contexts", () => {
  it("AC-041-09: pressing the button shows five tabs in order", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    const list = screen.getByRole("tablist");
    const tabs = within(list).getAllByRole("tab");
    expect(tabs.map((t) => t.textContent?.trim())).toEqual([
      "Thân mật",
      "Đồng nghiệp",
      "Cấp trên",
      "Email công việc",
      "Chat công việc",
    ]);
  });

  it("AC-041-10: the first time the coworker tab is chosen, then the last one used, and it is remembered", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    expect(screen.getByTestId("rewrite-tab-colleague")).toHaveAttribute("aria-selected", "true");
    await fireEvent.click(screen.getByTestId("rewrite-tab-email"));
    expect(localStorage.getItem(REGISTER_KEY)).toBe("email");
    cleanup();
    for (const k of Object.keys(handlers)) delete handlers[k];
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    expect(screen.getByTestId("rewrite-tab-email")).toHaveAttribute("aria-selected", "true");
  });

  it("AC-041-11: pressing the button asks for the chosen tab only", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    expect(calls("dict_rewrite")[0][1]).toEqual({
      sentence: SENTENCE,
      register: "colleague",
      regenerate: false,
    });
  });

  it("AC-041-12: a tab is made when chosen; going back shows the old result without a new call", async () => {
    backend();
    await renderPanel();
    await pressAndFinish("colleague");
    await fireEvent.click(screen.getByTestId("rewrite-tab-superior"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(2));
    expect(calls("dict_rewrite")[1][1]).toMatchObject({ register: "superior", regenerate: false });
    await act(() => done({ req: 8, register: "superior" }));
    await fireEvent.click(screen.getByTestId("rewrite-tab-colleague"));
    expect(calls("dict_rewrite")).toHaveLength(2);
    expect(screen.getByTestId("rewrite-live")).toHaveTextContent(REWRITTEN);
  });
});

describe("SPEC-041 what is shown", () => {
  it("AC-041-25: an explanation that could not be made in the language says so", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await act(() => done({}, { explanation: null, failed: ["explanation"], changes: [] }));
    expect(screen.getByTestId("rewrite-text")).toBeInTheDocument();
    expect(screen.getByTestId("rewrite-explanation-missing")).toHaveTextContent(
      /Chưa tạo được giải thích bằng Tiếng Việt/i,
    );
  });

  it("AC-041-26: an error offers Try again, which asks with regenerate = true", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await act(() => rewriteEvent({ phase: "error", code: "rewrite_failed" }));
    const failure = screen.getByTestId("explain-failure");
    expect(failure).toHaveTextContent("AI chưa trả lời được");
    await fireEvent.click(screen.getByTestId("explain-retry"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(2));
    expect(calls("dict_rewrite")[1][1]).toEqual({
      sentence: SENTENCE,
      register: "colleague",
      regenerate: true,
    });
  });

  it("AC-041-31: a rewrite equal to the source says the original already fits, and keeps the explanation", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await act(() => done({}, { unchanged: true, changes: [] }));
    expect(screen.getByTestId("rewrite-unchanged")).toHaveTextContent("Câu gốc đã phù hợp với ngữ cảnh này");
    expect(screen.queryByTestId("rewrite-text")).toBeNull();
    expect(screen.getByTestId("rewrite-explanation")).toBeInTheDocument();
  });

  it("AC-041-32: while it streams only the rewrite shows, not the explanation or the changes", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await act(() => rewriteEvent({ phase: "streaming", data: { rewrite: "毎日日本語を" } }));
    expect(screen.getByTestId("rewrite-partial")).toHaveTextContent("毎日日本語を");
    expect(screen.queryByTestId("rewrite-explanation")).toBeNull();
    expect(screen.queryByTestId("rewrite-changes")).toBeNull();
    expect(screen.getByTestId("rewrite-live")).toHaveTextContent("");
    await act(() => done());
    expect(screen.getByTestId("rewrite-explanation")).toBeInTheDocument();
    expect(screen.getByTestId("rewrite-live")).toHaveTextContent(REWRITTEN);
  });

  it("AC-041-33: every suggestion carries the AI label and the model that made it", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await act(() => rewriteEvent({ phase: "streaming", data: { rewrite: "毎日" } }));
    expect(screen.getByTestId("ai-block")).toBeInTheDocument();
    expect(screen.getByTestId("ai-notice")).toBeInTheDocument();
    expect(screen.getByTestId("rewrite-model")).toHaveTextContent("qwen3-4b-2507-q4km");
    await act(() => done());
    expect(screen.getByTestId("rewrite-model")).toHaveTextContent("Model: qwen3-4b-2507-q4km");
  });

  it("AC-041-34: the rewrite shows furigana from the on-device tokenizer, and none when Furigana is off", async () => {
    backend();
    const { rerender } = await renderPanel();
    await pressAndFinish();
    await waitFor(() =>
      expect(screen.getByTestId("rewrite-text").querySelectorAll("rt").length).toBeGreaterThan(0),
    );
    expect(calls("dict_analyze").some((c) => (c[1] as { text: string }).text === REWRITTEN)).toBe(true);
    expect(screen.getByTestId("rewrite-text").querySelector("rt")).toHaveTextContent("まいにち");
    await rerender({ furigana: false });
    expect(screen.getByTestId("rewrite-text").querySelectorAll("rt")).toHaveLength(0);
  });

  it("AC-041-35: Copy writes the rewrite with its line breaks and answers Copied for 1500 ms", async () => {
    const email = "お疲れ様です。\n本日の進捗を報告します。\nよろしくお願いいたします。";
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await act(() => done({}, { rewrite: email, changes: [] }));
    vi.useFakeTimers();
    await fireEvent.click(screen.getByTestId("rewrite-copy"));
    await vi.advanceTimersByTimeAsync(0);
    expect(calls("clipboard_write_text").at(-1)?.[1]).toEqual({ text: email });
    const label = () => within(screen.getByTestId("rewrite-copy")).getByTestId("label");
    expect(label()).toHaveTextContent("Đã chép");
    await vi.advanceTimersByTimeAsync(1499);
    expect(label()).toHaveTextContent("Đã chép");
    await vi.advanceTimersByTimeAsync(1);
    expect(label()).toHaveTextContent(/^Chép$/);
  });

  it("AC-041-36: the words a change covers are marked on the source sentence, and the list explains them", async () => {
    backend();
    await renderAnalyze();
    await finishExplanation();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await act(() => done());
    const tokens = screen.getAllByTestId("token");
    const marked = tokens.filter((t) => t.classList.contains("marked"));
    expect(marked).toHaveLength(1);
    expect(marked[0]).toHaveTextContent("しています");
    expect(marked[0]).toHaveAttribute("title", "Dạng khiêm nhường");
    const id = marked[0].getAttribute("aria-describedby");
    expect(id).toBeTruthy();
    expect(document.getElementById(id as string)).toHaveTextContent("Dạng khiêm nhường");
    expect(screen.getByTestId("rewrite-changes")).toHaveTextContent(
      "しています → しております: Dạng khiêm nhường",
    );
    // Another tab: another set of marks (here none).
    await fireEvent.click(screen.getByTestId("rewrite-tab-chat"));
    await waitFor(() => expect(tokens.some((t) => t.classList.contains("marked"))).toBe(false));
  });

  it("AC-041-36: marks are code point ranges of the first match", () => {
    const marks = markRanges("🙂毎日勉強する", [
      { from: "勉強", to: "学習", note: "n" },
      { from: "ない", to: "x", note: "n" },
    ]);
    expect(marks).toEqual([{ start: 3, end: 5, note: "n" }]);
    const tok = (surface: string, start: number) => ({ ...token(surface, start) });
    expect(markOf(tok("毎日", 1), marks)).toBeNull();
    expect(markOf(tok("勉強", 3), marks)?.index).toBe(0);
    expect(markOf(tok("す", 5), marks)).toBeNull();
  });
});

describe("SPEC-041 timing and accessibility", () => {
  it("AC-041-38: the busy icon shows after 300 ms, stays 400 ms, and never shows for a fast answer", async () => {
    vi.useFakeTimers();
    backend();
    render(RewritePanel, { source: SENTENCE, explaining: false, furigana: true, meaningLang: "vi" });
    await vi.advanceTimersByTimeAsync(0);
    await vi.advanceTimersByTimeAsync(1);
    await fireEvent.click(screen.getByTestId("rewrite-button"));
    await vi.advanceTimersByTimeAsync(299);
    expect(screen.queryByTestId("rewrite-spinner")).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(screen.getByTestId("rewrite-spinner")).toBeInTheDocument();
    await vi.advanceTimersByTimeAsync(10);
    await act(() => done());
    await vi.advanceTimersByTimeAsync(389);
    expect(screen.getByTestId("rewrite-spinner")).toBeInTheDocument();
    await vi.advanceTimersByTimeAsync(1);
    expect(screen.queryByTestId("rewrite-spinner")).toBeNull();

    // A fast answer: the icon never appears.
    await fireEvent.click(screen.getByTestId("rewrite-regenerate"));
    await vi.advanceTimersByTimeAsync(100);
    await act(() => done({ req: 8 }));
    await vi.advanceTimersByTimeAsync(1000);
    expect(screen.queryByTestId("rewrite-spinner")).toBeNull();
  });

  it("AC-041-39: the busy icon does not turn when the learner asks for less motion", () => {
    const src = readFileSync(join(__dirname, "RewritePanel.svelte"), "utf8");
    const media = /@media \(prefers-reduced-motion: reduce\)\s*{[^}]*\.spin\s*{[^}]*animation:\s*none/.exec(
      src,
    );
    expect(media).not.toBeNull();
  });

  it("AC-041-40: the component has no colour literal, only tokens", () => {
    const src = readFileSync(join(__dirname, "RewritePanel.svelte"), "utf8");
    const style = /<style>([\s\S]*)<\/style>/.exec(src)?.[1] ?? "";
    const attrs = [...src.matchAll(/\sstyle=("[^"]*"|{[^}]*})/g)].map((m) => m[1]).join(" ");
    for (const css of [style, attrs]) {
      expect(css).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
      expect(css).not.toMatch(/rgba?\(|hsla?\(/);
    }
    expect(style).toContain("var(--");
    const chip = readFileSync(join(__dirname, "TokenChip.svelte"), "utf8");
    expect(/\.marked[^}]*}/.exec(chip)?.[0]).toMatch(/var\(--amber-ink\)/);
  });

  it("AC-041-41: tabs are tabs; arrows go round, Home and End jump, the result is a polite live region", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    const sel = () =>
      screen
        .getAllByRole("tab")
        .filter((t) => t.getAttribute("aria-selected") === "true")
        .map((t) => t.getAttribute("data-testid"));
    expect(sel()).toEqual(["rewrite-tab-colleague"]);
    const key = (k: string) => fireEvent.keyDown(document.activeElement ?? document.body, { key: k });
    screen.getByTestId("rewrite-tab-colleague").focus();
    await key("ArrowRight");
    expect(sel()).toEqual(["rewrite-tab-superior"]);
    await key("End");
    expect(sel()).toEqual(["rewrite-tab-chat"]);
    await key("ArrowRight");
    expect(sel()).toEqual(["rewrite-tab-casual"]);
    await key("ArrowLeft");
    expect(sel()).toEqual(["rewrite-tab-chat"]);
    await key("Home");
    expect(sel()).toEqual(["rewrite-tab-casual"]);
    expect(screen.getByTestId("rewrite-live")).toHaveAttribute("aria-live", "polite");
    expect(nextRegister("chat", "x")).toBeNull();
  });

  it("AC-041-42: with the pseudo-locale every word of the block goes through t()", async () => {
    setLocale("qps");
    backend();
    await renderPanel({ explaining: true });
    const why = await screen.findByTestId("rewrite-why");
    expect(screen.getByTestId("rewrite-button").textContent).toContain("⟦");
    expect(why.textContent).toContain("⟦");
    cleanup();
    for (const k of Object.keys(handlers)) delete handlers[k];
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    for (const tab of screen.getAllByRole("tab")) expect(tab.textContent, tab.id).toContain("⟦");
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await act(() => done());
    for (const id of ["rewrite-copy", "rewrite-regenerate", "rewrite-model"]) {
      expect(screen.getByTestId(id).textContent, id).toContain("⟦");
    }
    await act(() => rewriteEvent({ req: 7, phase: "error", code: "rewrite_failed" }));
    expect(screen.getByTestId("explain-retry").textContent).toContain("⟦");
  });

  it("AC-041-58: after it ends there is no timer, one listener, and none after the page is left", async () => {
    vi.useFakeTimers();
    backend();
    const { unmount } = render(RewritePanel, {
      source: SENTENCE,
      explaining: false,
      furigana: true,
      meaningLang: "vi",
    });
    await vi.advanceTimersByTimeAsync(1);
    expect(handlers[EVENT_REWRITE]).toHaveLength(1);
    await fireEvent.click(screen.getByTestId("rewrite-button"));
    await vi.advanceTimersByTimeAsync(500);
    await act(() => done());
    await fireEvent.click(screen.getByTestId("rewrite-copy"));
    await vi.advanceTimersByTimeAsync(10_000);
    expect(vi.getTimerCount()).toBe(0);
    unmount();
    await vi.advanceTimersByTimeAsync(1);
    expect(handlers[EVENT_REWRITE] ?? []).toHaveLength(0);
    expect(calls("dict_rewrite_cancel")).toHaveLength(0); // nothing was running
  });
});

describe("SPEC-041 cancelling, stale events and errors", () => {
  it("AC-041-43: typing another sentence cancels the running suggestion and the old events change nothing", async () => {
    backend();
    await renderAnalyze();
    await finishExplanation();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await fireEvent.input(screen.getByTestId("analyze-input"), { target: { value: "別の文です。" } });
    await waitFor(() => expect(calls("dict_rewrite_cancel")).toHaveLength(1));
    await waitFor(() => expect(screen.queryByTestId("rewrite-tabs")).toBeNull());
    await act(() => rewriteEvent({ phase: "streaming", data: { rewrite: "古い" } }));
    expect(screen.queryByTestId("rewrite-partial")).toBeNull();
    // The new sentence starts with the button not pressed.
    expect(screen.queryByTestId("rewrite-tabs")).toBeNull();
  });

  it("AC-041-44: leaving the page while it runs cancels once", async () => {
    backend();
    const { unmount } = await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    unmount();
    expect(calls("dict_rewrite_cancel")).toHaveLength(1);
  });

  it("AC-041-45: choosing another tab while one is being made leaves the first one not made", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await fireEvent.click(screen.getByTestId("rewrite-tab-superior"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(2));
    await fireEvent.click(screen.getByTestId("rewrite-tab-chat"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(3));
    expect(calls("dict_rewrite")[2][1]).toMatchObject({ register: "chat" });
    // The superior request died with the new one: its late events are ignored...
    await act(() =>
      rewriteEvent({ req: 8, register: "superior", phase: "streaming", data: { rewrite: "x" } }),
    );
    // ...and pressing the tab again makes it again.
    await act(() => done({ req: 9, register: "chat" }));
    await fireEvent.click(screen.getByTestId("rewrite-tab-superior"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(4));
    expect(calls("dict_rewrite")[3][1]).toMatchObject({ register: "superior", regenerate: false });
  });

  it("AC-041-45: A, B, A in quick succession: the cancelled event of the first A request does not leave the tab idle", async () => {
    let issued = 4;
    let release: () => void = () => {};
    backend({
      dict_rewrite: () => {
        issued += 1;
        const req = issued;
        // The third request answers late, after the backend's `cancelled` of the first one.
        return req === 7 ? new Promise<number>((res) => (release = () => res(7))) : req;
      },
    });
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button")); // colleague = req 5
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await fireEvent.click(screen.getByTestId("rewrite-tab-superior")); // req 6
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(2));
    await fireEvent.click(screen.getByTestId("rewrite-tab-colleague")); // req 7, not answered yet
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(3));
    await act(() => rewriteEvent({ req: 5, register: "colleague", phase: "cancelled" }));
    await act(() => release());
    await act(() => done({ req: 7, register: "colleague" }));
    expect(screen.getByTestId("rewrite-live")).toHaveTextContent(REWRITTEN);
    expect(calls("dict_rewrite")).toHaveLength(3);
  });

  it("AC-041-45: a plain cancelled event while the tab is still being started is ignored", async () => {
    let release: () => void = () => {};
    backend({ dict_rewrite: () => new Promise<number>((res) => (release = () => res(9))) });
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    // The id of the request is not known yet: nothing the page did cancelled it.
    await act(() => rewriteEvent({ req: 9, register: "colleague", phase: "cancelled" }));
    await act(() => release());
    await act(() => done({ req: 9, register: "colleague" }));
    expect(screen.getByTestId("rewrite-live")).toHaveTextContent(REWRITTEN);
    expect(calls("dict_rewrite")).toHaveLength(1);
  });

  it("AC-041-47: a model that did not start has its own sentence", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await act(() => rewriteEvent({ phase: "error", code: "model_start_failed" }));
    expect(screen.getByTestId("explain-failure")).toHaveTextContent("Không khởi động được model giải thích");
    expect(screen.getByTestId("explain-failure")).not.toHaveTextContent("AI chưa trả lời được");
  });

  it("AC-041-36: a change without a note marks the word but points at no note", async () => {
    backend();
    await renderAnalyze();
    await finishExplanation();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await act(() => done({}, { changes: [{ from: "しています", to: "しております", note: "" }] }));
    const marked = screen.getAllByTestId("token").filter((t) => t.classList.contains("marked"));
    expect(marked).toHaveLength(1);
    expect(marked[0]).not.toHaveAttribute("aria-describedby");
  });

  it("AC-041-25: the language name inside the sentence is written with a small letter in Vietnamese", async () => {
    backend();
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await act(() => done({}, { explanation: null, failed: ["explanation"], changes: [] }));
    expect(screen.getByTestId("rewrite-explanation-missing").textContent).toContain("bằng tiếng Việt");
  });

  it("AC-041-46: an event of an older request changes nothing", async () => {
    backend({ dict_rewrite: () => 7 });
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await act(() => rewriteEvent({ req: 7, phase: "streaming", data: { rewrite: "新しい" } }));
    await act(() => rewriteEvent({ req: 6, phase: "streaming", data: { rewrite: "古い" } }));
    await act(() => rewriteEvent({ req: 6, phase: "done", data: { ...RESULT, rewrite: "古いです。" } }));
    expect(screen.getByTestId("rewrite-partial")).toHaveTextContent("新しい");
    expect(screen.queryByTestId("rewrite-text")).toBeNull();
  });

  it("AC-041-47: the codes of the explanation host are worded, with the one action that helps", async () => {
    backend({ pipeline_pause: () => ({ status: "paused" }) });
    await renderPanel();
    await fireEvent.click(await screen.findByTestId("rewrite-button"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(1));
    await act(() => rewriteEvent({ phase: "error", code: "explainer_needs_pause" }));
    expect(screen.getByTestId("explain-failure")).toHaveAttribute("data-code", "explainer_needs_pause");
    await fireEvent.click(screen.getByTestId("explain-pause"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(2));
    expect(calls("pipeline_pause")).toHaveLength(1);
    expect(calls("dict_rewrite")[1][1]).toMatchObject({ regenerate: true });
    await act(() => rewriteEvent({ req: 8, phase: "error", code: "model_start_failed" }));
    expect(screen.getByTestId("explain-failure")).toHaveAttribute("data-code", "model_start_failed");
    expect(screen.getByTestId("explain-retry")).toBeInTheDocument();
    await act(() => rewriteEvent({ req: 8, phase: "cancelled", code: "preempted_by_translation" }));
    expect(screen.getByTestId("explain-failure")).toHaveAttribute("data-code", "preempted_by_translation");
  });

  it("AC-041-50: a saved suggestion opens with Regenerate, which asks again with regenerate = true", async () => {
    backend();
    await renderPanel();
    await pressAndFinish();
    await fireEvent.click(screen.getByTestId("rewrite-regenerate"));
    await waitFor(() => expect(calls("dict_rewrite")).toHaveLength(2));
    expect(calls("dict_rewrite")[1][1]).toEqual({
      sentence: SENTENCE,
      register: "colleague",
      regenerate: true,
    });
    expect(screen.queryByTestId("rewrite-text")).toBeNull(); // being made again
  });
});

describe("SPEC-045 the Gợi ý cách nói block follows the explanation model", () => {
  it("AC-045-46: a model that is not in the list is judged as the explanation model E, with the reason shown", async () => {
    backend({
      dict_rewrite_support: () => ({
        supported: false,
        reason: "model_not_qualified",
        model: "qwen3-1.7b-q4km",
        suggest: [{ id: "qwen3-4b-2507-q4km", name: "Qwen3 4B" }],
      }),
    });
    await renderAnalyze({ ...AVAILABLE, model: "qwen3-1.7b-q4km", translate_model: "hy-mt2-1.8b-q4km" });
    await finishExplanation();
    const b = await screen.findByTestId("rewrite-button");
    expect(b).toBeDisabled();
    expect(screen.getByTestId("rewrite-why")).toHaveTextContent("Qwen3 4B");
    // The button never asks for a rewrite while it is off.
    await fireEvent.click(b);
    expect(calls("dict_rewrite")).toHaveLength(0);
  });

  it("AC-045-36: with no explanation model (translation only) there is no Gợi ý cách nói block or button", async () => {
    backend({ dict_rewrite_support: () => ({ supported: false, reason: "translate_only" }) });
    await renderAnalyze(TRANSLATE_ONLY, { available: true, model_id: "hy-mt2-1.8b-q4km", explainer: false });
    expect(screen.queryByTestId("rewrite-panel")).toBeNull();
    expect(screen.queryByTestId("rewrite-button")).toBeNull();
    expect(screen.queryByTestId("ai-grammar")).toBeNull();
    expect(document.body.textContent).not.toContain("Gợi ý cách nói");
    // Even if the panel were mounted, the support says no and nothing shows.
    const { unmount } = await renderPanel();
    await waitFor(() => expect(calls("dict_rewrite_support").length).toBeGreaterThan(0));
    expect(screen.queryByTestId("rewrite-button")).toBeNull();
    unmount();
  });
});
