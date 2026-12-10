// SPEC-040: "Chỉ đọc chữ" — how the result card, the floating window, the control bar,
// the busy indicator, the context button and the pipeline store show and copy the
// original text when nothing is translated.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));
const clipboardWrite = vi.fn();
vi.mock("$lib/clipboard", async (orig) => ({
  ...(await orig<typeof import("$lib/clipboard")>()),
  clipboardWrite: (t: string) => clipboardWrite(t),
}));

import Segmented from "$lib/components/Segmented.svelte";
import ContextButtonPage from "./context-button/+page.svelte";
import FloatPage from "./float/+page.svelte";
import ToolbarPage from "./toolbar/+page.svelte";
import ResultCard from "$lib/components/ResultCard.svelte";
import Toaster from "$lib/components/Toaster.svelte";
import { busy, busyPhase } from "$lib/busy.svelte";
import { EVENTS, NO_KEPT, pipeline, type OcrEvent, type Result } from "$lib/pipeline.svelte";
import { settings, type Settings } from "$lib/settings.svelte";
import { toast } from "$lib/toast.svelte";

const ROOT = process.cwd();
const read = (rel: string) => readFileSync(join(ROOT, rel), "utf8");
const BAIT = "CHI_DOC_CHU_MOI_日本語_840";
const TEXT = "猫が\n好きです";

const SETTINGS = {
  translate: { source: "auto", target: "vi", display: "panel", disk_cache: true, ocr_only: true },
  realtime: { keep_result_ms: 1500 },
  overlay: {
    font_scale: 120,
    background_opacity: 85,
    float_window: true,
    float_show_original: true,
    bg_color: "",
    text_color: "",
  },
  shortcuts: {
    select_region: "CmdOrCtrl+Shift+E",
    toggle_translate: "CmdOrCtrl+Shift+T",
    hold_translation: "",
    toggle_ocr_only: "",
    copy_source: "CmdOrCtrl+Alt+Shift+O",
    copy_translation: "CmdOrCtrl+Alt+Shift+T",
    edit_context: "",
    pinned_regions: true,
  },
  appearance: { theme: "system", frame_color: "" },
} as unknown as Settings;

function emit(name: string, payload: unknown) {
  const h = handlers[name];
  if (!h) throw new Error(`no listener for ${name}`);
  h({ payload });
}
const ocrEvent = (job: number, text: string, over: Record<string, unknown> = {}): OcrEvent => ({
  job_id: job,
  text,
  source: "ja",
  target: "vi",
  ms: 5,
  ocr_only: true,
  ...over,
});
const running = (status: string) => ({
  status,
  reason: null,
  message: null,
  last_change_ms: null,
  running: true,
});

function resultOf(over: Partial<Result> = {}): Result {
  return {
    jobId: 1,
    original: TEXT,
    source: "ja",
    target: "vi",
    translation: "",
    streaming: false,
    ms: null,
    cached: false,
    suspicious: false,
    note: null,
    kept: NO_KEPT,
    segments: [],
    error: null,
    fading: false,
    ocrOnly: true,
    ...over,
  };
}

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "settings_get") return SETTINGS;
    if (cmd === "pipeline_state") return running("watching");
    if (cmd === "app_info") return { name: "x", version: "1", languages: [], os: "macos", cpu_cores: 4 };
    return undefined;
  });
  clipboardWrite.mockReset();
  clipboardWrite.mockResolvedValue(undefined);
  settings.set(structuredClone(SETTINGS));
  pipeline.disconnect();
  pipeline.reset();
  busy.reset();
  toast.reset();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("pipeline store (SPEC-040)", () => {
  it("AC-040-20: an `ocr_only` event is a finished result: no streaming, no wait for `done`", () => {
    pipeline.handle.onOcr(ocrEvent(1, TEXT));
    const r = pipeline.result;
    expect(r?.ocrOnly).toBe(true);
    expect(r?.streaming).toBe(false);
    expect(r?.original).toBe(TEXT);
    expect(r?.translation).toBe("");
    // A late chunk or `done` of an old translation changes nothing.
    pipeline.handle.onChunk({ job_id: 1, text_so_far: "x" });
    expect(pipeline.result?.translation).toBe("");
    // An event without the flag is the translate mode as before.
    pipeline.handle.onOcr({ job_id: 2, text: "犬", source: "ja", target: "vi", ms: 1 });
    expect(pipeline.result?.ocrOnly).toBe(false);
    expect(pipeline.result?.streaming).toBe(true);
  });

  it("AC-040-25: when the text disappears the original is kept keep_result_ms, then hidden", () => {
    vi.useFakeTimers();
    pipeline.setKeepMs(1500);
    pipeline.handle.onOcr(ocrEvent(1, TEXT));
    pipeline.handle.onOcr(ocrEvent(2, ""));
    expect(pipeline.result?.fading).toBe(true);
    expect(pipeline.result?.original).toBe(TEXT);
    vi.advanceTimersByTime(1499);
    expect(pipeline.result).not.toBeNull();
    vi.advanceTimersByTime(2);
    expect(pipeline.result).toBeNull();
  });

  it("AC-040-41: a frozen original stays: the freeze flag keeps it from fading", () => {
    vi.useFakeTimers();
    pipeline.setKeepMs(1500);
    pipeline.handle.onOcr(ocrEvent(1, TEXT));
    pipeline.handle.onOcr(ocrEvent(2, ""));
    pipeline.setState({ ...running("held"), status: "held", running: false });
    expect(pipeline.result?.fading).toBe(false);
    vi.advanceTimersByTime(10_000);
    expect(pipeline.result?.original).toBe(TEXT);
    expect(pipeline.canHold || pipeline.held).toBe(true);
  });
});

describe("result card (SPEC-040)", () => {
  it("AC-040-20: the original takes the place of the translation: 19 px, lang = source, \\n kept, no AI label", () => {
    render(ResultCard, { result: resultOf() });
    const text = screen.getByTestId("original");
    expect(text).toHaveTextContent("猫が 好きです"); // whitespace collapses in textContent matching
    expect(text.textContent?.trim()).toBe(TEXT);
    expect(text.getAttribute("lang")).toBe("ja");
    expect(text.className).toContain("translation"); // the translation's style: 19 px, pre-wrap
    const css = read("src/lib/components/ResultCard.svelte");
    expect(css).toMatch(/\.translation\s*\{[^}]*font-size:\s*19px/);
    expect(css).toMatch(/\.translation\s*\{[^}]*white-space:\s*pre-wrap/);
    // No separate translation area, caret, AI label or doubt note.
    expect(screen.queryByTestId("translation")).toBeNull();
    expect(screen.queryByTestId("caret")).toBeNull();
    expect(screen.queryByText("Do AI tạo", { exact: false })).toBeNull();
    expect(screen.queryByTestId("suspicious")).toBeNull();
    expect(screen.queryByText("Bản dịch có thể chưa đúng", { exact: false })).toBeNull();
    // The language pair is replaced by the chip.
    expect(screen.getByTestId("lang-pair")).toHaveTextContent("Chỉ đọc chữ · JA");
  });

  it("AC-040-43: no 'Dịch lại' button", () => {
    render(ResultCard, { result: resultOf(), onretranslate: () => {} });
    expect(screen.queryByRole("button", { name: /Dịch lại/ })).toBeNull();
  });

  it("AC-040-26: the Phân tích button is there and opens the analysis with the original", async () => {
    const onanalyze = vi.fn();
    render(ResultCard, { result: resultOf(), onanalyze });
    await fireEvent.click(screen.getByRole("button", { name: /Phân tích/ }));
    expect(onanalyze).toHaveBeenCalledWith(TEXT);
  });

  it("AC-040-30: Chép gốc works, Chép bản dịch is disabled with the reason", async () => {
    render(ResultCard, { result: resultOf() });
    const tr = screen.getByTestId("copy-translation");
    expect(tr).toBeDisabled();
    expect(tr.getAttribute("title")).toBe("Chế độ chỉ đọc chữ — dùng Chép gốc");
    expect(screen.getByTestId("copy-source")).toBeEnabled();
  });

  it("AC-040-31: Chép gốc writes the original once, every character and line break as read", async () => {
    render(ResultCard, { result: resultOf() });
    await fireEvent.click(screen.getByTestId("copy-source"));
    await waitFor(() => expect(clipboardWrite).toHaveBeenCalledTimes(1));
    expect(clipboardWrite).toHaveBeenCalledWith(TEXT);
  });
});

describe("floating window (SPEC-040)", () => {
  async function open() {
    render(FloatPage);
    await waitFor(() => expect(handlers[EVENTS.ocr]).toBeDefined());
  }

  it("AC-040-21: the body shows the original at 18 px × font scale, \\n kept, with the chip instead of the AI label", async () => {
    await open();
    emit(EVENTS.ocr, ocrEvent(1, TEXT));
    const body = await screen.findByTestId("float-original");
    expect(body.textContent?.trim()).toBe(TEXT);
    expect(body.getAttribute("lang")).toBe("ja");
    const css = read("src/routes/float/+page.svelte");
    expect(css).toMatch(/\.tr\s*\{[^}]*font-size:\s*calc\(18px \* var\(--fs\)\)/);
    expect(css).toMatch(/\.tr\s*\{[^}]*white-space:\s*pre-wrap/);
    expect(screen.getByTestId("float-ocr-only")).toHaveTextContent("Chỉ đọc chữ");
    expect(screen.queryByText("Do AI tạo", { exact: false })).toBeNull();
    expect(screen.queryByTestId("float-translation")).toBeNull();
    // The original is not drawn twice, even with "show original" on.
    expect(screen.getAllByText("猫が", { exact: false })).toHaveLength(1);
  });

  it("AC-040-21: the body scrolls like SPEC-039 §4.2 (a keyboard-reachable region)", async () => {
    await open();
    emit(EVENTS.ocr, ocrEvent(1, TEXT));
    const region = await screen.findByTestId("float-body");
    expect(region.getAttribute("tabindex")).toBe("0");
    expect(region.getAttribute("role")).toBe("region");
  });

  it("AC-040-30: a 2-line OCR result copies with its line break (event `original`), the joined text stays for translation", async () => {
    await open();
    emit(
      EVENTS.ocr,
      ocrEvent(1, "今日はとても暑いですね明日は雨が降るでしょう", {
        original: "今日はとても暑いですね\n明日は雨が降るでしょう",
      }),
    );
    await screen.findByTestId("float-original");
    await fireEvent.click(screen.getByTestId("float-copy-source"));
    await waitFor(() => expect(clipboardWrite).toHaveBeenCalledTimes(1));
    expect(clipboardWrite).toHaveBeenCalledWith("今日はとても暑いですね\n明日は雨が降るでしょう");
  });

  it("AC-040-30: in the floating window Chép gốc works and Chép bản dịch is disabled with the reason", async () => {
    await open();
    emit(EVENTS.ocr, ocrEvent(1, TEXT));
    await screen.findByTestId("float-original");
    expect(screen.getByTestId("float-copy-translation")).toBeDisabled();
    expect(screen.getByTestId("float-copy-translation").getAttribute("title")).toBe(
      "Chế độ chỉ đọc chữ — dùng Chép gốc",
    );
    await fireEvent.click(screen.getByTestId("float-copy-source"));
    await waitFor(() => expect(clipboardWrite).toHaveBeenCalledTimes(1));
    expect(clipboardWrite).toHaveBeenCalledWith(TEXT);
  });

  it("AC-040-32: the core tells this window `ocr_only` when copy_translation was pressed", async () => {
    await open();
    await waitFor(() => expect(handlers["copy://feedback"]).toBeDefined());
    emit("copy://feedback", { outcome: "ocr_only" });
    expect(await screen.findByTestId("float-status")).toHaveTextContent("Chế độ chỉ đọc chữ — dùng Chép gốc");
  });

  it("AC-040-28: a slow read shows only 'Đang đọc chữ…', never a receiving phase", async () => {
    vi.useFakeTimers();
    await open();
    for (let i = 0; i < 6; i++) await vi.advanceTimersByTimeAsync(0);
    emit(EVENTS.state, running("ocr"));
    emit(EVENTS.ocr, ocrEvent(1, TEXT));
    await vi.advanceTimersByTimeAsync(320);
    expect(busy.phase).toBe("processing");
    expect(screen.getByTestId("float-busy")).toHaveTextContent("Đang đọc chữ…");
    emit(EVENTS.state, running("watching"));
    await vi.advanceTimersByTimeAsync(500);
    expect(busy.phase).toBe("off");
  });

  it("AC-040-28: the busy machine fed with an OCR-only run never reaches `receiving`", () => {
    // state ocr → ocr event → state watching: no chunk ever arrives in this mode.
    const events = [
      { t: 0, type: "state", status: "watching" },
      { t: 100, type: "state", status: "ocr" },
      { t: 150, type: "ocr", jobId: 1 },
    ] as const;
    expect(busyPhase([...events], 300)).toBe("off");
    expect(busyPhase([...events], 420)).toBe("processing");
    const done = [...events, { t: 500, type: "state", status: "watching" }] as const;
    expect(busyPhase([...done], 600)).toBe("processing"); // kept 400 ms once shown
    expect(busyPhase([...done], 1000)).toBe("off");
  });
});

describe("control bar (SPEC-040)", () => {
  it("AC-040-30: on the bar Chép gốc works and Chép bản dịch is disabled with the reason", async () => {
    render(ToolbarPage);
    await waitFor(() => expect(handlers[EVENTS.ocr]).toBeDefined());
    emit(EVENTS.ocr, ocrEvent(1, TEXT));
    const tr = await screen.findByTestId("toolbar-copy-translation");
    await waitFor(() => expect(screen.getByTestId("toolbar-copy-source")).toBeEnabled());
    expect(tr).toBeDisabled();
    expect(tr.getAttribute("title")).toBe("Chế độ chỉ đọc chữ — dùng Chép gốc");
    await fireEvent.click(screen.getByTestId("toolbar-copy-source"));
    await waitFor(() => expect(clipboardWrite).toHaveBeenCalledTimes(1));
    expect(clipboardWrite).toHaveBeenCalledWith(TEXT);
  });
});

describe("context button (SPEC-040)", () => {
  it("AC-040-40: reason `ocr_only` disables the button with its title; the switch is announced by `context://changed`", async () => {
    vi.useFakeTimers();
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_get") return SETTINGS;
      if (cmd === "app_info") return { name: "x", version: "1", languages: [], os: "macos", cpu_cores: 4 };
      if (cmd === "context_get") return { text: "", recent: [] };
      if (cmd === "context_support") return { supported: false, reason: "ocr_only" };
      return undefined;
    });
    render(ContextButtonPage);
    for (let i = 0; i < 6; i++) await vi.advanceTimersByTimeAsync(0);
    const b = screen.getByTestId("context-button");
    expect(b.getAttribute("title")).toBe("Chế độ chỉ đọc chữ không dùng ngữ cảnh.");
    expect(b.getAttribute("aria-disabled") === "true" || b.hasAttribute("disabled")).toBe(true);
    // Back to translating: the core announces it and the button is usable again.
    emit("context://changed", { has_text: false, supported: true, reason: null });
    await vi.advanceTimersByTimeAsync(0);
    expect(b.getAttribute("title")).not.toBe("Chế độ chỉ đọc chữ không dùng ngữ cảnh.");
  });
});

describe("privacy and network (SPEC-040)", () => {
  it("AC-040-50: the original never reaches a toast, a title or the invoke arguments except the clipboard", async () => {
    render(Toaster);
    render(ResultCard, { result: resultOf({ original: BAIT }) });
    await fireEvent.click(screen.getByTestId("copy-source"));
    await waitFor(() => expect(clipboardWrite).toHaveBeenCalledWith(BAIT));
    expect(document.title).not.toContain(BAIT);
    expect(JSON.stringify(toast.items)).not.toContain(BAIT);
    expect(JSON.stringify(invoke.mock.calls)).not.toContain(BAIT);
    const card = screen.getByTestId("result-card");
    expect(within(card).getByTestId("original").getAttribute("title")).toBeNull();
  });

  it("AC-040-52: the new UI code adds no fetch, reqwest or crate::net on the OCR-only path", () => {
    const front = [
      "src/lib/components/ResultCard.svelte",
      "src/lib/components/StatusPill.svelte",
      "src/lib/components/Segmented.svelte",
      "src/routes/float/+page.svelte",
      "src/routes/toolbar/+page.svelte",
      "src/lib/pipeline.svelte.ts",
    ];
    for (const f of front) {
      expect(read(f), f).not.toMatch(/\bfetch\s*\(|XMLHttpRequest|WebSocket/);
    }
    const rust = [
      "src-tauri/src/pipeline/runner.rs",
      "src-tauri/src/copy.rs",
      "src-tauri/src/hold.rs",
      "src-tauri/src/tray/mod.rs",
      "src-tauri/src/translate/context_service.rs",
    ];
    for (const f of rust) {
      const src = read(f);
      const prod = src.slice(0, src.includes("#[cfg(test)]") ? src.indexOf("#[cfg(test)]") : src.length);
      expect(prod, f).not.toMatch(/reqwest|crate::net/);
    }
  });
});

describe("radiogroup keys (SPEC-040 AC-040-02)", () => {
  it("AC-040-02: only the checked radio is a tab stop; arrows and Home / End move and select", async () => {
    const onchange = vi.fn();
    render(Segmented, {
      radio: true,
      label: "Mode",
      value: "a",
      onchange,
      options: [
        { value: "a", label: "A" },
        { value: "b", label: "B" },
        { value: "c", label: "C" },
      ],
    });
    const [a, b, c] = screen.getAllByRole("radio");
    expect(a.getAttribute("tabindex")).toBeNull();
    expect(b.getAttribute("tabindex")).toBe("-1");
    expect(c.getAttribute("tabindex")).toBe("-1");
    a.focus();
    await fireEvent.keyDown(a, { key: "ArrowRight" });
    expect(onchange).toHaveBeenLastCalledWith("b");
    expect(document.activeElement).toBe(b);
    await fireEvent.keyDown(a, { key: "ArrowLeft" });
    expect(onchange).toHaveBeenLastCalledWith("c"); // wraps
    await fireEvent.keyDown(a, { key: "End" });
    expect(onchange).toHaveBeenLastCalledWith("c");
    await fireEvent.keyDown(c, { key: "Home" });
    expect(document.activeElement).toBe(a);
    // The group of toggle buttons (no `radio`) keeps its old behaviour.
    cleanup();
    render(Segmented, {
      label: "x",
      value: "a",
      onchange,
      options: [
        { value: "a", label: "A" },
        { value: "b", label: "B" },
      ],
    });
    expect(screen.getAllByRole("button")[1].getAttribute("tabindex")).toBeNull();
  });
});
