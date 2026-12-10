// SPEC-039: read a long translation (cut flag, chip, scrolling float window) and
// freeze the translation (button states, overlay / frame / pill behaviour).
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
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
import FramePage from "./frame/+page.svelte";
import OverlayPage from "./overlay/+page.svelte";
import ToolbarPage from "./toolbar/+page.svelte";
import StatusPill from "$lib/components/StatusPill.svelte";
import { busy } from "$lib/busy.svelte";
import { ICONS } from "$lib/icons/paths";
import { fitBlock, originalFontPx, overlay, type Measure } from "$lib/overlay.svelte";
import { EVENTS, holdControl, pipeline, type PipelineState, type Status } from "$lib/pipeline.svelte";
import { settings, type Settings } from "$lib/settings.svelte";

const ROOT = process.cwd();
const read = (rel: string) => readFileSync(join(ROOT, rel), "utf8");
const CANARY = "GIU_BAN_DICH_MOI_日本語_839";

/** Every character is 0.6 × font size wide (AC-039-01). */
const measure: Measure = (t, px) => Array.from(t).length * px * 0.6;

const SETTINGS = {
  translate: { source: "auto", target: "vi", display: "overlay", disk_cache: true, ocr_only: false },
  realtime: { keep_result_ms: 1500 },
  overlay: {
    font_scale: 100,
    background_opacity: 85,
    float_window: true,
    float_show_original: false,
    bg_color: "",
    text_color: "",
  },
  shortcuts: {
    select_region: "CmdOrCtrl+Shift+E",
    toggle_translate: "CmdOrCtrl+Shift+T",
    hold_translation: "",
    toggle_ocr_only: "",
    copy_source: "",
    copy_translation: "",
  },
  appearance: { theme: "system", frame_color: "" },
} as unknown as Settings;

function emit(name: string, payload: unknown) {
  const h = handlers[name];
  if (!h) throw new Error(`no listener for ${name}`);
  h({ payload });
}
const st = (
  status: Status,
  running = status !== "paused" && status !== "idle" && status !== "held",
): PipelineState => ({
  status,
  reason: null,
  message: null,
  last_change_ms: null,
  running,
});
const RECT = { x: 10, y: 10, width: 200, height: 24 };
const ocrBlocks = (job: number, blocks = [{ text: "こんにちは", rect: RECT }]) =>
  overlay.handle.onOcr({
    job_id: job,
    text: blocks.map((b) => b.text).join("\n"),
    source: "ja",
    target: "vi",
    ms: 1,
    blocks,
  });
const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "settings_get") return SETTINGS;
    if (cmd === "pipeline_state") return st("idle");
    if (cmd === "overlay_snapshot") return null;
    if (cmd === "app_info") return { name: "x", version: "1", languages: [], os: "macos", cpu_cores: 4 };
    if (cmd === "overlay_truncated" || cmd === "pipeline_hold" || cmd === "pipeline_resume")
      return st("held", false);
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

// ------------------------------------------------------------------ 4.1

describe("SPEC-039 §4.1 overlay: no silent cut", () => {
  const rect = { x: 0, y: 0, width: 200, height: 24 };
  const base = { original: "こんにちは", rect, fontScale: 1, below: 24, measure };

  it("AC-039-01: fitBlock reports `truncated` exactly when more lines are needed than shown", () => {
    const short = fitBlock({ ...base, translation: "x".repeat(10) });
    const long = fitBlock({ ...base, translation: "x".repeat(400) });
    expect(short.truncated).toBe(false);
    expect(long.truncated).toBe(true);
    // The old fields keep their value for a block that does not stream.
    expect(short.height).toBe(24);
    expect(short.fontPx).toBeCloseTo(20);
    // A little too long for one line at 20 px: AC-007-03 shrinks it (not below 70 %), nothing is cut.
    const wide = fitBlock({ ...base, below: 500, translation: "x".repeat(17) });
    expect(wide.fontPx).toBeLessThan(20);
    expect(wide.fontPx).toBeGreaterThanOrEqual(14);
    expect(wide.truncated).toBe(false);
  });

  it("AC-039-02: a cut block carries data-truncated, a fitting one does not; the cut is a line clamp (…)", async () => {
    render(OverlayPage, { measure });
    ocrBlocks(1, [
      { text: "こんにちは", rect: { x: 0, y: 0, width: 200, height: 24 } },
      { text: "こんにちは", rect: { x: 0, y: 40, width: 200, height: 24 } },
    ]);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "x".repeat(900) });
    overlay.handle.onBlock({ job_id: 1, index: 1, text: "ngắn" });
    await waitFor(() => expect(screen.getAllByTestId("overlay-block")).toHaveLength(2));
    const [a, b] = screen.getAllByTestId("overlay-block");
    expect(a.getAttribute("data-truncated")).toBe("true");
    expect(b.hasAttribute("data-truncated")).toBe(false);
    const css = read("src/routes/overlay/+page.svelte");
    expect(css).toMatch(/overflow:\s*hidden/);
    expect(css).toMatch(/-webkit-box/);
    expect(a.getAttribute("style")).toMatch(/line-clamp:\s*\d+/);
  });

  it("AC-039-04: the chip shows at the bottom start with icon, text and keys; absent when nothing is cut or the block is kept", async () => {
    settings.set({
      ...structuredClone(SETTINGS),
      shortcuts: { ...SETTINGS.shortcuts, hold_translation: "CmdOrCtrl+Alt+G" },
    } as Settings);
    render(OverlayPage, { measure });
    ocrBlocks(1);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "ngắn" });
    await Promise.resolve();
    expect(screen.queryByTestId("overlay-truncated")).toBeNull();
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "x".repeat(900) });
    const chip = await screen.findByTestId("overlay-truncated");
    expect(chip.querySelector('[data-icon="alert"]')).not.toBeNull();
    await waitFor(() => expect(chip).toHaveTextContent("Bản dịch bị cắt · Đóng băng để đọc hết (⌘⌥G)"));
    // The chip is the first child of the notices row: the start edge (AC-039-05 handles overlap).
    expect(chip.parentElement?.firstElementChild).toBe(chip);
    // A kept block is not drawn, so it is never "cut".
    cleanup();
    overlay.reset();
    render(OverlayPage, { measure });
    ocrBlocks(2);
    overlay.handle.onBlock({ job_id: 2, index: 0, text: "x".repeat(900), kept: true });
    await Promise.resolve();
    expect(screen.queryByTestId("overlay-truncated")).toBeNull();
  });

  it("AC-039-07: overlay_truncated is called once per change of the flag, with flags only", async () => {
    render(OverlayPage, { measure });
    ocrBlocks(1);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "ngắn" });
    await new Promise((r) => setTimeout(r, 0));
    expect(calls("overlay_truncated")).toHaveLength(0); // a new job starts "not cut"
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "x".repeat(900) });
    await waitFor(() => expect(calls("overlay_truncated")).toHaveLength(1));
    expect(calls("overlay_truncated")[0][1]).toEqual({ jobId: 1, any: true });
    // Another paint with the same flag: no call.
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "y".repeat(901) });
    await new Promise((r) => setTimeout(r, 20));
    expect(calls("overlay_truncated")).toHaveLength(1);
    // The next job is short: the flag flips back, once.
    ocrBlocks(2);
    overlay.handle.onBlock({ job_id: 2, index: 0, text: "ngắn" });
    await new Promise((r) => setTimeout(r, 20));
    expect(calls("overlay_truncated")).toHaveLength(1); // reset by the new job, nothing to report
    // Nothing but ids and the flag ever travels (AC-039-90).
    for (const c of calls("overlay_truncated")) {
      expect(Object.keys(c[1] as object).sort()).toEqual(["any", "jobId"]);
    }
    expect(JSON.stringify(invoke.mock.calls)).not.toContain(CANARY);
  });

  it("AC-039-08: the chip creates no timer and no looping animation", async () => {
    render(OverlayPage, { measure });
    ocrBlocks(1);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "x".repeat(900) });
    await screen.findByTestId("overlay-truncated");
    vi.useFakeTimers();
    const before = vi.getTimerCount();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(vi.getTimerCount()).toBeLessThanOrEqual(before);
    const css = read("src/routes/overlay/+page.svelte");
    const cut = css.slice(css.indexOf(".cut {"), css.indexOf(".ai {"));
    expect(cut).not.toMatch(/animation/);
    expect(css).not.toMatch(/setInterval/);
  });
});

// ------------------------------------------------------------------ 4.2

describe("SPEC-039 §4.2 floating window: scroll", () => {
  it("AC-039-11: the body is a focusable, labelled region and not a drag area", async () => {
    render(FloatPage);
    const body = screen.getByTestId("float-body");
    expect(body.getAttribute("tabindex")).toBe("0");
    expect(body.getAttribute("role")).toBe("region");
    expect(body.getAttribute("aria-label")).toBe("Bản dịch");
    expect(body.closest("[data-tauri-drag-region]")).toBeNull();
    expect(body.querySelector("[data-tauri-drag-region]")).toBeNull();
    expect(body.hasAttribute("data-tauri-drag-region")).toBe(false);
  });

  it("AC-039-14: more-below follows scroll / resize events, the route has no setInterval", () => {
    const src = read("src/routes/float/+page.svelte");
    expect(src).not.toMatch(/setInterval/);
    expect(src).toMatch(/onscroll=/);
    expect(src).toMatch(/ResizeObserver/);
  });

  it("AC-039-27: new text scrolls into view only while the reader is at the bottom (state machine in the page)", () => {
    const src = read("src/routes/float/+page.svelte");
    expect(src).toMatch(/BOTTOM_SLACK\s*=\s*4/);
    expect(src).toMatch(/if \(stick\)/);
  });
});

// ------------------------------------------------------------------ 4.3b

describe("SPEC-039 §4.3b text that does not jump", () => {
  const rect = { x: 0, y: 0, width: 200, height: 24 };
  const opts = { original: "こんにちは", rect, fontScale: 1, below: 500, measure };

  it("AC-039-21: while streaming the size is the original's, whatever the length of the draft", () => {
    const sizes = [5, 50, 500].map(
      (n) => fitBlock({ ...opts, translation: "x".repeat(n), streaming: true }).fontPx,
    );
    expect(sizes[1]).toBe(sizes[0]);
    expect(sizes[2]).toBe(sizes[0]);
    expect(sizes[0]).toBeCloseTo(originalFontPx("こんにちは", rect, measure) * 1);
    const scaled = fitBlock({ ...opts, fontScale: 1.5, translation: "x".repeat(500), streaming: true });
    expect(scaled.fontPx).toBeCloseTo(originalFontPx("こんにちは", rect, measure) * 1.5);
  });

  it("AC-039-23: the block starts at the start edge and the top (no centring)", () => {
    const css = read("src/routes/overlay/+page.svelte");
    const block = css.slice(css.indexOf(".block {"), css.indexOf(".notes {"));
    expect(block).toMatch(/text-align:\s*start/);
    expect(block).not.toMatch(/text-align:\s*center/);
    expect(block).not.toMatch(/align-(items|content):\s*center/);
    expect(block).not.toMatch(/justify-content:\s*center/);
  });

  it("AC-039-24: the box height never shrinks within a translation and stays within the AC-007-03 limit", () => {
    let prev = 0;
    for (const n of [5, 30, 90, 200, 400, 120]) {
      const fit = fitBlock({
        ...opts,
        translation: "x".repeat(n),
        streaming: true,
        minHeight: prev,
        below: 100,
      });
      expect(fit.height).toBeGreaterThanOrEqual(prev);
      expect(fit.height).toBeLessThanOrEqual(100);
      prev = fit.height;
    }
    expect(prev).toBeGreaterThan(24);
  });

  it("AC-039-25: the final block keeps the size of the stream, only the text changes", async () => {
    vi.useFakeTimers();
    render(OverlayPage, { measure });
    ocrBlocks(1);
    overlay.handle.onBlockChunk({ job_id: 1, index: 0, text_so_far: "x".repeat(60) });
    await vi.advanceTimersByTimeAsync(0);
    const px = () => parseFloat(screen.getByTestId("overlay-block").style.fontSize);
    const streamed = px();
    expect(streamed).toBeCloseTo(20);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "x".repeat(61) });
    await vi.advanceTimersByTimeAsync(0);
    expect(px()).toBeCloseTo(streamed);
    expect(screen.getByTestId("overlay-block").textContent?.trim()).toBe("x".repeat(61));
  });

  it("AC-039-26: a block that arrives whole is sized once by AC-007-03 (it may shrink to 70 %)", async () => {
    vi.useFakeTimers();
    render(OverlayPage, { measure });
    ocrBlocks(1);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "x".repeat(25) });
    await vi.advanceTimersByTimeAsync(0);
    const expected = fitBlock({
      original: "こんにちは",
      translation: "x".repeat(25),
      rect: RECT,
      fontScale: 1,
      below: 1000,
      measure,
    }).fontPx;
    expect(expected).toBeLessThan(20); // it did shrink
    expect(parseFloat(screen.getByTestId("overlay-block").style.fontSize)).toBeCloseTo(expected);
  });

  it("AC-039-29: a chunk that does not extend the previous one is drawn at the same size", async () => {
    vi.useFakeTimers();
    render(OverlayPage, { measure });
    ocrBlocks(1);
    overlay.handle.onBlockChunk({ job_id: 1, index: 0, text_so_far: "「Xin chào các bạn" });
    await vi.advanceTimersByTimeAsync(0);
    const px = () => parseFloat(screen.getByTestId("overlay-block").style.fontSize);
    const before = px();
    overlay.handle.onBlockChunk({ job_id: 1, index: 0, text_so_far: "Xin chào các bạn, hôm nay" });
    await vi.advanceTimersByTimeAsync(60);
    expect(px()).toBeCloseTo(before);
    expect(screen.getByTestId("overlay-block").textContent?.trim()).toBe("Xin chào các bạn, hôm nay");
  });
});

// ------------------------------------------------------------------ 4.4 / 4.5 (UI side)

describe("SPEC-039 §4.5 what the windows show while frozen", () => {
  it("AC-039-35: freezing cancels the fade of a result that is going away (card store and overlay)", async () => {
    vi.useFakeTimers();
    pipeline.setKeepMs(1500);
    pipeline.handle.onOcr({ job_id: 1, text: "猫", source: "ja", target: "vi", ms: 1 });
    pipeline.handle.onDone({
      job_id: 1,
      text: "Mèo",
      ms: 1,
      cached: false,
      suspicious: false,
      note: null,
    });
    pipeline.handle.onOcr({ job_id: 2, text: "", source: null, target: "vi", ms: 1 });
    expect(pipeline.result?.fading).toBe(true);
    pipeline.setState(st("held", false));
    expect(pipeline.result?.fading).toBe(false);
    await vi.advanceTimersByTimeAsync(10 * 1500);
    expect(pipeline.result?.translation).toBe("Mèo");
    // Overlay store.
    overlay.setKeepMs(1500);
    ocrBlocks(3);
    overlay.handle.onBlock({ job_id: 3, index: 0, text: "Xin chào" });
    overlay.handle.onOcr({ job_id: 4, text: "", source: null, target: "vi", ms: 1 });
    expect(overlay.fading).toBe(true);
    overlay.handle.onState(st("held", false));
    expect(overlay.fading).toBe(false);
    await vi.advanceTimersByTimeAsync(10 * 1500);
    expect(overlay.blocks).toHaveLength(1);
  });

  it("AC-039-40: a held state keeps the blocks; a pause still clears them (AC-039-84)", () => {
    ocrBlocks(1);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "Xin chào" });
    overlay.handle.onState(st("held", false));
    expect(overlay.blocks).toHaveLength(1);
    expect(overlay.hasTranslation).toBe(true);
    overlay.handle.onState(st("paused", false));
    expect(overlay.blocks).toHaveLength(0);
  });

  it("AC-039-43: the reader shows exactly the text of done, like the result card", async () => {
    render(FloatPage);
    await waitFor(() => expect(handlers[EVENTS.done]).toBeDefined());
    pipeline.handle.onOcr({ job_id: 1, text: "猫\n犬", source: "ja", target: "vi", ms: 1 });
    const text = `Mèo\nChó ${CANARY}`;
    pipeline.handle.onDone({ job_id: 1, text, ms: 1, cached: false, suspicious: false, note: null });
    await waitFor(() => expect(screen.getByTestId("float-translation")).toBeInTheDocument());
    expect(screen.getByTestId("float-translation").textContent?.trim()).toBe(text);
    expect(pipeline.result?.translation).toBe(text);
  });

  it("AC-039-46: the frame has data-held with a dotted 2 px border and no animation", async () => {
    render(FramePage);
    await waitFor(() => expect(handlers[EVENTS.state]).toBeDefined());
    const frame = screen.getByTestId("region-frame");
    expect(frame.hasAttribute("data-held")).toBe(false);
    emit(EVENTS.state, st("held", false));
    await waitFor(() => expect(frame.getAttribute("data-held")).toBe("true"));
    const css = read("src/routes/frame/+page.svelte");
    expect(css).toMatch(/\[data-held="true"\]\s*\{[^}]*border:\s*2px dotted var\(--frame-color\)/s);
    expect(css).toMatch(/\[data-held="true"\] \.c\s*\{[^}]*animation:\s*none/s);
    emit(EVENTS.state, st("watching"));
    await waitFor(() => expect(frame.hasAttribute("data-held")).toBe(false));
  });

  it("AC-039-46: a frame opened while frozen shows the dotted border and loses it on resume; a late answer never overrides a newer event", async () => {
    invoke.mockImplementation(async (cmd: string) =>
      cmd === "pipeline_state" ? st("held", false) : cmd === "settings_get" ? SETTINGS : null,
    );
    render(FramePage);
    const frame = screen.getByTestId("region-frame");
    await waitFor(() => expect(frame.getAttribute("data-held")).toBe("true"));
    emit(EVENTS.state, st("watching"));
    await waitFor(() => expect(frame.hasAttribute("data-held")).toBe(false));
    cleanup();
    busy.reset();
    // The event comes first, the (older) answer of `pipeline_state` later.
    let answer: (v: unknown) => void = () => {};
    invoke.mockImplementation((cmd: string) =>
      cmd === "pipeline_state" ? new Promise((r) => (answer = r)) : Promise.resolve(SETTINGS),
    );
    render(FramePage);
    await waitFor(() => expect(handlers[EVENTS.state]).toBeDefined());
    emit(EVENTS.state, st("watching"));
    answer(st("held", false));
    await new Promise((r) => setTimeout(r, 10));
    expect(screen.getByTestId("region-frame").hasAttribute("data-held")).toBe(false);
  });

  it("AC-039-47: states other than paused / idle do not clear the result or add 'Gần đây'", () => {
    pipeline.handle.onOcr({ job_id: 1, text: "猫", source: "ja", target: "vi", ms: 1 });
    pipeline.handle.onDone({ job_id: 1, text: "Mèo", ms: 1, cached: false, suspicious: false, note: null });
    const history = pipeline.history.length;
    for (const s of ["held", "watching", "ocr", "translating"] as const) {
      pipeline.setState(st(s, s !== "held"));
      expect(pipeline.result?.translation).toBe("Mèo");
      expect(pipeline.history).toHaveLength(history);
    }
  });
});

// ------------------------------------------------------------------ 4.6

describe("SPEC-039 §4.6 controls", () => {
  it("AC-039-50: the snowflake icon exists and the bar keeps the order ▶/⏸ · Giữ · Chép gốc · Chép bản dịch · ✎ · ✕", () => {
    expect(Object.keys(ICONS)).toContain("snowflake");
    render(ToolbarPage);
    const ids = [...screen.getByRole("toolbar").querySelectorAll("button")].map((b) =>
      b.getAttribute("data-testid"),
    );
    expect(ids).toEqual([
      "toolbar-main",
      "toolbar-hold",
      "toolbar-copy-source",
      "toolbar-copy-translation",
      "toolbar-edit",
      "toolbar-dismiss",
    ]);
    const src = read("src/routes/toolbar/+page.svelte");
    expect(src).toMatch(/\.btn\s*\{[^}]*width:\s*28px;[^}]*height:\s*28px;[^}]*min-width:\s*24px/s);
    expect(read("src-tauri/src/region/toolbar.rs")).toMatch(/TOOLBAR_SIZE: \(f64, f64\) = \(204\.0, 36\.0\)/);
  });

  it("AC-039-51: holdControl gives the three states of the button", () => {
    expect(holdControl("watching", true, true, "⌥⌘G")).toMatchObject({
      held: false,
      disabled: false,
      label: "Đóng băng bản dịch",
      title: "Đóng băng bản dịch (⌥⌘G)",
    });
    expect(holdControl("held", false, true)).toMatchObject({
      held: true,
      disabled: false,
      label: "Dịch tiếp",
    });
    expect(holdControl("watching", true, false)).toMatchObject({
      disabled: true,
      title: "Chưa có bản dịch để đóng băng",
    });
    expect(holdControl("paused", false, true)).toMatchObject({
      disabled: true,
      title: "Chỉ đóng băng được khi đang dịch",
    });
  });

  it("AC-039-51 AC-039-52: the bar button states, one command per click, no window shown", async () => {
    render(ToolbarPage);
    await waitFor(() => expect(handlers[EVENTS.done]).toBeDefined());
    const btn = () => screen.getByTestId("toolbar-hold");
    // Running, nothing to freeze yet.
    emit(EVENTS.state, st("watching"));
    await waitFor(() => expect(btn()).toBeDisabled());
    expect(btn().getAttribute("title")).toBe("Chưa có bản dịch để đóng băng");
    // A result is on screen.
    emit(EVENTS.ocr, { job_id: 1, text: "猫", source: "ja", target: "vi", ms: 1 });
    await waitFor(() => expect(btn()).toBeEnabled());
    expect(btn().getAttribute("aria-pressed")).toBe("false");
    expect(btn().getAttribute("aria-label")).toBe("Đóng băng bản dịch");
    await fireEvent.click(btn());
    await waitFor(() => expect(calls("pipeline_hold")).toHaveLength(1));
    expect(calls("pipeline_resume")).toHaveLength(0);
    // Frozen: the same button resumes.
    emit(EVENTS.state, st("held", false));
    await waitFor(() => expect(btn().getAttribute("aria-pressed")).toBe("true"));
    expect(btn().getAttribute("aria-label")).toBe("Dịch tiếp");
    await fireEvent.click(btn());
    await waitFor(() => expect(calls("pipeline_resume")).toHaveLength(1));
    expect(calls("pipeline_hold")).toHaveLength(1);
    // Not running: disabled with the other reason.
    emit(EVENTS.state, st("paused", false));
    await waitFor(() => expect(btn()).toBeDisabled());
    expect(btn().getAttribute("title")).toBe("Chỉ đóng băng được khi đang dịch");
    // The click never shows the main window.
    expect(invoke.mock.calls.map((c) => c[0])).not.toContain("show_main");
  });

  it("AC-039-53: while frozen the main button reads ⏸ and pauses", async () => {
    render(ToolbarPage);
    await waitFor(() => expect(handlers[EVENTS.state]).toBeDefined());
    emit(EVENTS.state, st("held", false));
    const main = () => screen.getByTestId("toolbar-main");
    await waitFor(() => expect(main().getAttribute("data-state")).toBe("pause"));
    expect(main().getAttribute("aria-label")).toMatch(/^Tạm dừng/);
    invoke.mockImplementation(async (cmd: string) =>
      cmd === "pipeline_pause" ? st("paused", false) : st("idle"),
    );
    await fireEvent.click(main());
    await waitFor(() => expect(calls("pipeline_pause")).toHaveLength(1));
  });

  it("AC-039-54: the pill says it is frozen, with the frame colour dot and no spinner", () => {
    render(StatusPill, { state: st("held", false) });
    const pill = screen.getByTestId("status-pill");
    expect(pill).toHaveTextContent("Đang đóng băng bản dịch");
    expect(pill.classList.contains("held")).toBe(true);
    expect(screen.queryByTestId("status-spinner")).toBeNull();
    expect(read("src/lib/components/StatusPill.svelte")).toMatch(/\.held i\s*\{[^}]*var\(--frame-color/s);
  });

  it("AC-039-57: Settings has a row for the shortcut and the key is typed", () => {
    expect(read("src/routes/settings/+page.svelte")).toMatch(/shortcuts\.hold_translation/);
    expect(read("src/lib/settings.svelte.ts")).toMatch(/hold_translation: string/);
  });

  it("AC-039-60: the float bar has the freeze button between 'Chép bản dịch' and the hide button", async () => {
    render(FloatPage);
    const bar = screen.getByTestId("float").querySelector(".bar") as HTMLElement;
    const labels = [...bar.querySelectorAll("button")].map((b) => b.getAttribute("data-testid") ?? "");
    expect(labels.indexOf("float-hold")).toBe(labels.indexOf("float-copy-translation") + 1);
    const hold = screen.getByTestId("float-hold");
    expect(hold.querySelector('[data-icon="snowflake"]')).not.toBeNull();
    expect(hold.getAttribute("aria-pressed")).toBe("false");
    expect(hold.hasAttribute("data-tauri-drag-region")).toBe(false);
    expect(read("src/routes/float/+page.svelte")).toMatch(
      /\.icon\s*\{[^}]*min-width:\s*24px;[^}]*min-height:\s*24px/s,
    );
  });
});

// ------------------------------------------------------------------ 4.9

describe("SPEC-039 §4.9 privacy and idle cost", () => {
  const files = (dir: string): string[] =>
    readdirSync(join(ROOT, dir)).flatMap((f) => {
      const rel = `${dir}/${f}`;
      return statSync(join(ROOT, rel)).isDirectory() ? files(rel) : [rel];
    });

  it("AC-039-92: the new code adds no network access", () => {
    for (const f of [
      "src/routes/float/+page.svelte",
      "src/routes/overlay/+page.svelte",
      "src/routes/toolbar/+page.svelte",
      "src/routes/frame/+page.svelte",
      "src/lib/overlay.svelte.ts",
      "src-tauri/src/hold.rs",
    ]) {
      expect(read(f), f).not.toMatch(/\bfetch\(|reqwest|crate::net\b/);
    }
    const runner = read("src-tauri/src/pipeline/runner.rs");
    const prod = runner.slice(0, runner.indexOf("#[cfg(test)]\nmod tests"));
    expect(prod).not.toMatch(/reqwest|crate::net\b/);
  });

  it("AC-039-96: the four windows start no interval, and only the busy caret / spinner animate", () => {
    for (const f of [
      "src/routes/overlay/+page.svelte",
      "src/routes/float/+page.svelte",
      "src/routes/toolbar/+page.svelte",
      "src/routes/frame/+page.svelte",
    ]) {
      expect(read(f), f).not.toMatch(/setInterval/);
    }
    // The freeze adds no animation of its own.
    // SPEC-036 AC-036-103 gave the bar its one spinner: that is the only animation it may have.
    const bar = read("src/routes/toolbar/+page.svelte");
    expect([...bar.matchAll(/@keyframes\s+(\w+)/g)].map((m) => m[1])).toEqual(["spin"]);
    expect(bar.match(/animation:/g)).toHaveLength(2); // `.spin`, and `none` under reduced motion
    expect(read("src/routes/overlay/+page.svelte")).not.toMatch(/@keyframes|animation:/);
    expect(files("src/routes").some((f) => f.includes("hold") && f.endsWith(".svelte"))).toBe(false);
  });

  it("AC-039-90: the freeze button and chip never put text into events or titles", async () => {
    render(FloatPage);
    await waitFor(() => expect(handlers[EVENTS.done]).toBeDefined());
    emit(EVENTS.state, st("watching"));
    emit(EVENTS.ocr, { job_id: 1, text: CANARY, source: "ja", target: "vi", ms: 1 });
    emit(EVENTS.done, { job_id: 1, text: CANARY, ms: 1, cached: false, suspicious: false, note: null });
    await waitFor(() => expect(screen.getByTestId("float-hold")).toBeEnabled());
    expect(screen.getByTestId("float-hold").getAttribute("title")).not.toContain(CANARY);
    await fireEvent.click(screen.getByTestId("float-hold"));
    await waitFor(() => expect(calls("pipeline_hold")).toHaveLength(1));
    expect(JSON.stringify(calls("pipeline_hold"))).not.toContain(CANARY);
    expect(document.title).not.toContain(CANARY);
  });
});
