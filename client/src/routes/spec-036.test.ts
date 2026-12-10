// SPEC-036: kept blocks and busy indicators in the result card, floating window,
// overlay and status pill.
import { cleanup, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));

import FloatPage from "./float/+page.svelte";
import OverlayPage from "./overlay/+page.svelte";
import ResultCard from "$lib/components/ResultCard.svelte";
import StatusPill from "$lib/components/StatusPill.svelte";
import { busy } from "$lib/busy.svelte";
import { COPIED_MS } from "$lib/copy-feedback.svelte";
import { KEPT_CHIP_MS, overlay } from "$lib/overlay.svelte";
import { EVENTS, NO_KEPT, pipeline, type KeptInfo, type Result } from "$lib/pipeline.svelte";
import { settings, type Settings } from "$lib/settings.svelte";

const SETTINGS = {
  translate: { source: "auto", target: "vi", display: "panel", disk_cache: true, ocr_only: false },
  realtime: { keep_result_ms: 1500 },
  overlay: {
    font_scale: 100,
    background_opacity: 85,
    float_window: true,
    float_show_original: false,
    bg_color: "",
    text_color: "",
  },
  appearance: { theme: "system", frame_color: "" },
} as unknown as Settings;

function emit(name: string, payload: unknown) {
  const h = handlers[name];
  if (!h) throw new Error(`no listener for ${name}`);
  h({ payload });
}

const kept = (over: Partial<KeptInfo>): KeptInfo => ({ ...NO_KEPT, ...over });

function result(over: Partial<Result>): Result {
  return {
    jobId: 1,
    original: "Tôi chưa bao giờ nghĩ",
    source: "vi",
    target: "vi",
    translation: "Tôi chưa bao giờ nghĩ",
    streaming: false,
    ms: 10,
    cached: false,
    suspicious: false,
    note: null,
    kept: NO_KEPT,
    segments: [],
    error: null,
    fading: false,
    ocrOnly: false,
    ...over,
  };
}

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "settings_get") return SETTINGS;
    if (cmd === "pipeline_state") return { status: "idle", running: false };
    if (cmd === "overlay_snapshot") return null;
    throw new Error(cmd);
  });
  settings.set(structuredClone(SETTINGS));
  pipeline.reset();
  busy.reset();
  overlay.reset();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("SPEC-036 result card", () => {
  it("AC-036-17: a result already in the target language shows a calm note, not an AI warning", () => {
    render(ResultCard, {
      result: result({
        note: "Đã là tiếng Việt",
        kept: kept({
          all: true,
          count: 1,
          reason: "same_as_target",
          lang: "vi",
          segments: [{ text: "Tôi chưa bao giờ nghĩ", kept: true }],
        }),
      }),
    });
    expect(screen.getByTestId("translation")).toHaveTextContent("Tôi chưa bao giờ nghĩ");
    const note = screen.getByTestId("result-note");
    expect(note).toHaveTextContent("Đã là tiếng Việt — không dịch");
    expect(note.querySelector('[data-icon="info"]')).not.toBeNull();
    expect(note.getAttribute("role")).toBeNull();
    expect(note.className).not.toMatch(/err|warn/);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByTestId("suspicious")).toBeNull();
    expect(screen.queryByText("Bản dịch có thể chưa đúng")).toBeNull();
    expect(screen.queryByTestId("ai-notice")).toBeNull();
    expect(screen.getByTestId("lang-pair")).toHaveTextContent(/^VI$/);
  });

  it("AC-036-17: a block without letters says there is nothing to translate", () => {
    render(ResultCard, {
      result: result({
        original: "12:30",
        translation: "12:30",
        kept: kept({ all: true, count: 1, reason: "no_letters", lang: "vi" }),
      }),
    });
    expect(screen.getByTestId("result-note")).toHaveTextContent("Không có chữ cần dịch");
    expect(screen.queryByTestId("ai-notice")).toBeNull();
  });

  it("AC-036-18: kept lines are dimmed and marked, the count is noted, the AI line stays", () => {
    render(ResultCard, {
      result: result({
        source: "ja",
        translation: "Hôm nay\nXin chào\nLưu",
        kept: kept({
          count: 1,
          reason: "same_as_target",
          lang: "vi",
          segments: [
            { text: "Hôm nay", kept: false },
            { text: "Xin chào", kept: true },
            { text: "Lưu", kept: false },
          ],
        }),
        segments: [
          { text: "Hôm nay", kept: false },
          { text: "Xin chào", kept: true },
          { text: "Lưu", kept: false },
        ],
      }),
    });
    const tr = screen.getByTestId("translation");
    const keptLines = tr.querySelectorAll('[data-kept="true"]');
    expect(keptLines).toHaveLength(1);
    expect(keptLines[0]).toHaveTextContent("Xin chào");
    expect([...tr.querySelectorAll(".line")].map((e) => e.textContent)).toEqual([
      "Hôm nay",
      "Xin chào",
      "Lưu",
    ]);
    expect(screen.getByTestId("result-note")).toHaveTextContent("Giữ nguyên 1 đoạn đã là tiếng Việt");
    expect(screen.getByTestId("ai-notice")).toBeInTheDocument();
    expect(screen.getByTestId("lang-pair")).toHaveTextContent("JA → VI");
  });

  it("AC-036-44: the status pill has a turning icon while reading / translating, none otherwise", () => {
    const base = { reason: null, message: null, last_change_ms: null, running: true };
    const { rerender } = render(StatusPill, { state: { ...base, status: "ocr" } });
    expect(screen.getByTestId("status-pill")).toHaveTextContent("Đang đọc chữ…");
    const icon = screen.getByTestId("status-spinner").querySelector("svg");
    expect(icon?.getAttribute("data-icon")).toBe("spinner");
    expect(icon?.getAttribute("width")).toBe("14");
    void rerender({ state: { ...base, status: "translating" } });
    expect(screen.getByTestId("status-pill")).toHaveTextContent("Đang dịch…");
    void rerender({ state: { ...base, status: "watching" } });
    expect(screen.queryByTestId("status-spinner")).toBeNull();
  });
});

describe("SPEC-036 floating window", () => {
  async function mountFloat() {
    render(FloatPage);
    await vi.advanceTimersByTimeAsync(0);
  }

  it("AC-036-19: shows the note for a result that needed no translation, truncated with a title", async () => {
    vi.useFakeTimers();
    await mountFloat();
    emit(EVENTS.ocr, { job_id: 1, text: "今日は", source: "ja", target: "ja", ms: 1 });
    emit(EVENTS.done, {
      job_id: 1,
      text: "今日は",
      ms: 0,
      cached: false,
      suspicious: false,
      note: "Đã là tiếng Nhật",
      kept: kept({ all: true, count: 1, reason: "same_as_target", lang: "ja" }),
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByTestId("float-translation")).toHaveTextContent("今日は");
    const note = screen.getByTestId("float-note");
    expect(note).toHaveTextContent("Đã là tiếng Nhật — không dịch");
    expect(note.getAttribute("title")).toBe("Đã là tiếng Nhật — không dịch");
    expect(note.querySelector("span")).not.toBeNull();
  });

  it("AC-036-42: busy cell after 300 ms: 'Đang đọc chữ…', then 'Đang dịch…', gone at the first chunk", async () => {
    vi.useFakeTimers();
    await mountFloat();
    emit(EVENTS.state, { status: "ocr", running: true });
    await vi.advanceTimersByTimeAsync(299);
    expect(screen.queryByTestId("float-busy")).toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    const cell = screen.getByTestId("float-busy");
    expect(cell.getAttribute("role")).toBe("status");
    expect(cell).toHaveTextContent("Đang đọc chữ…");
    const icon = cell.querySelector("svg");
    expect(icon?.getAttribute("data-icon")).toBe("spinner");
    expect(icon?.getAttribute("width")).toBe("12");
    emit(EVENTS.ocr, { job_id: 4, text: "字幕", source: "ja", target: "vi", ms: 1 });
    emit(EVENTS.state, { status: "translating", running: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByTestId("float-busy")).toHaveTextContent("Đang dịch…");
    emit(EVENTS.chunk, { job_id: 4, text_so_far: "Phụ" });
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.queryByTestId("float-busy")).toBeNull();
  });

  it("AC-036-43: a copy message wins over 'Đang dịch…', which returns when it ends", async () => {
    vi.useFakeTimers();
    await mountFloat();
    emit(EVENTS.state, { status: "translating", running: true });
    await vi.advanceTimersByTimeAsync(300);
    expect(screen.getByTestId("float-busy")).toBeInTheDocument();
    emit("copy://feedback", { outcome: "copied_translation" });
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.queryByTestId("float-busy")).toBeNull();
    expect(screen.getByTestId("float-status")).toHaveTextContent("Đã chép bản dịch");
    await vi.advanceTimersByTimeAsync(COPIED_MS);
    expect(screen.queryByTestId("float-status")).toBeNull();
    expect(screen.getByTestId("float-busy")).toHaveTextContent("Đang dịch…");
  });

  it("AC-036-19: the note line is cut with an ellipsis instead of overflowing", async () => {
    const { readFileSync } = await import("node:fs");
    const { join } = await import("node:path");
    const src = readFileSync(join(__dirname, "float/+page.svelte"), "utf8");
    expect(src).toMatch(/\.note span\s*\{[^}]*text-overflow:\s*ellipsis/);
    expect(src).toMatch(/white-space:\s*nowrap/);
  });
});

describe("SPEC-036 overlay", () => {
  const rect = (x: number) => ({ x, y: 10, width: 120, height: 30 });
  function blocks(...texts: string[]) {
    return texts.map((text, i) => ({ text, rect: rect(10 + 150 * i) }));
  }

  it("AC-036-20: a kept block draws nothing, so the original stays visible", async () => {
    vi.useFakeTimers();
    render(OverlayPage);
    await vi.advanceTimersByTimeAsync(0);
    const b = blocks("今日", "Xin chào", "Press A");
    emit(EVENTS.ocr, {
      job_id: 1,
      text: b.map((x) => x.text).join("\n"),
      source: "ja",
      target: "vi",
      ms: 1,
      blocks: b,
    });
    emit("translate://block", { job_id: 1, index: 0, text: "Hôm nay", kept: false });
    emit("translate://block", { job_id: 1, index: 1, text: "Xin chào", kept: true });
    emit("translate://block", { job_id: 1, index: 2, text: "Bấm A", kept: false });
    await vi.advanceTimersByTimeAsync(0);
    const drawn = screen.getAllByTestId("overlay-block").map((e) => e.textContent?.trim());
    expect(drawn).toEqual(["Hôm nay", "Bấm A"]);
  });

  it("AC-036-21: when every block is kept: nothing drawn, no AI notice, a chip for 2000 ms", async () => {
    vi.useFakeTimers();
    render(OverlayPage);
    await vi.advanceTimersByTimeAsync(0);
    const b = blocks("Xin chào", "Tôi đi học");
    emit(EVENTS.ocr, {
      job_id: 2,
      text: "Xin chào\nTôi đi học",
      source: "vi",
      target: "vi",
      ms: 1,
      blocks: b,
    });
    emit("translate://block", { job_id: 2, index: 0, text: "Xin chào", kept: true });
    emit("translate://block", { job_id: 2, index: 1, text: "Tôi đi học", kept: true });
    emit(EVENTS.done, {
      job_id: 2,
      text: "Xin chào\nTôi đi học",
      ms: 0,
      cached: false,
      suspicious: false,
      note: "Đã là tiếng Việt",
      kept: kept({ all: true, count: 2, reason: "same_as_target", lang: "vi" }),
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.queryAllByTestId("overlay-block")).toHaveLength(0);
    expect(screen.queryByTestId("overlay-ai-notice")).toBeNull();
    const chip = screen.getByTestId("overlay-kept");
    expect(chip).toHaveTextContent("Đã là tiếng Việt");
    await vi.advanceTimersByTimeAsync(KEPT_CHIP_MS - 1);
    expect(screen.getByTestId("overlay-kept")).toBeInTheDocument();
    await vi.advanceTimersByTimeAsync(1);
    expect(screen.queryByTestId("overlay-kept")).toBeNull();
    // Same maximum size as the compact AI notice (<= 20 px tall).
    const { readFileSync } = await import("node:fs");
    const { join } = await import("node:path");
    const src = readFileSync(join(__dirname, "overlay/+page.svelte"), "utf8");
    expect(src).toMatch(/\.kept-chip\s*\{[^}]*max-height:\s*20px/);
  });
});

describe("SPEC-036 plumbing", () => {
  it("a result that was kept as a whole is not added to the recent list", () => {
    pipeline.handle.onOcr({ job_id: 1, text: "Tôi đi học", source: "vi", target: "vi", ms: 1 });
    pipeline.handle.onDone({
      job_id: 1,
      text: "Tôi đi học",
      ms: 0,
      cached: false,
      suspicious: false,
      note: "Đã là tiếng Việt",
      kept: kept({ all: true, count: 1, reason: "same_as_target", lang: "vi" }),
    });
    expect(pipeline.history).toHaveLength(0);
    expect(within(document.body).queryByTestId("result-note")).toBeNull();
  });
});
