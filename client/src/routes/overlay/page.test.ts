// Overlay window (SPEC-007).
import { render, screen, waitFor } from "@testing-library/svelte";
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

import { readFileSync } from "node:fs";
import { join } from "node:path";
import OverlayPage from "./+page.svelte";

import {
  AI_NOTICE_FULL_MS,
  countLines,
  fitBlock,
  originalFontPx,
  overlay,
  spaceBelow,
  type Measure,
} from "$lib/overlay.svelte";
import { aiNotice, type PipelineState } from "$lib/pipeline.svelte";
import { settings, type Settings } from "$lib/settings.svelte";

/** Every character is 0.5 × font size wide. */
const measure: Measure = (t, px) => Array.from(t).length * px * 0.5;

const SETTINGS: Settings = {
  translate: { source: "auto", target: "vi", display: "overlay", disk_cache: true, ocr_only: false },
  realtime: {
    debounce_ms: 300,
    capture_fps: 3,
    sensitivity: "medium",
    keep_result_ms: 1500,
    context_sentences: 1,
  },
  overlay: {
    font_scale: 100,
    background_opacity: 60,
    float_window: true,
    float_show_original: false,
    bg_color: "",
    text_color: "",
  },
  shortcuts: {
    select_region: "CmdOrCtrl+Shift+E",
    toggle_translate: "CmdOrCtrl+Shift+T",
    toggle_frame: "CmdOrCtrl+Shift+H",
    clear_region: "",
    copy_source: "CmdOrCtrl+Alt+Shift+O",
    copy_translation: "CmdOrCtrl+Alt+Shift+T",
    edit_context: "",
    hold_translation: "",
    toggle_ocr_only: "",
    pinned_regions: true,
  },
  performance: { cpu_threads: 0, battery_saver: "auto", unload_after_min: 10, compute_device: "auto" },
  appearance: { theme: "system", frame_color: "", ui_language: "vi" },
  onboarding: { completed: true },
  history: { enabled: false, retention_days: 90 },
  background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
  data: { auto_update: true },
  dictionary: { meaning_lang: "auto" },
};
const RUNNING: PipelineState = {
  status: "watching",
  reason: null,
  message: null,
  last_change_ms: null,
  running: true,
};

function ocr(
  job: number,
  blocks: { text: string; rect: { x: number; y: number; width: number; height: number } }[],
) {
  overlay.handle.onOcr({
    job_id: job,
    text: blocks.map((b) => b.text).join("\n"),
    source: "ja",
    target: "vi",
    ms: 5,
    blocks,
  });
}

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "settings_get") return SETTINGS;
    throw new Error(cmd);
  });
  settings.set(structuredClone(SETTINGS));
  overlay.reset();
});
afterEach(() => {
  vi.useRealTimers();
});

describe("layout helpers", () => {
  it("AC-007-03: CJK wraps per character, spaced text per word", () => {
    expect(countLines("こんにちは世界", 20, 70, measure)).toBe(1); // 7 × 10 = 70
    expect(countLines("こんにちは世界!", 20, 70, measure)).toBe(2);
    expect(countLines("hello big world", 20, 60, measure)).toBe(3); // "hello big" = 90 > 60
    expect(countLines("", 20, 60, measure)).toBe(0);
    expect(countLines("x".repeat(25), 20, 200, measure)).toBe(2); // long word breaks
  });

  it("AC-007-03: base size follows the original text's line height", () => {
    // 2-line original in a 48px block → 20px font.
    const rect = { x: 0, y: 0, width: 100, height: 48 };
    expect(originalFontPx("あいうえおかきくけこさしすせ", rect, measure)).toBeCloseTo(20);
    expect(originalFontPx("あいう", rect, measure)).toBeCloseTo(40);
  });

  it("AC-007-03: a long translation shrinks down to 70% of the base size", () => {
    const rect = { x: 0, y: 0, width: 200, height: 24 }; // one 20px line
    const fit = fitBlock({
      original: "こんにちは",
      translation: "x".repeat(25),
      rect,
      fontScale: 1,
      below: 500,
      measure,
    });
    // 25 chars at 20px = 250 > 200; at 16px = 200 → fits in one line.
    expect(fit.fontPx).toBeCloseTo(16);
    expect(fit.height).toBe(24);
    expect(fit.fontPx).toBeGreaterThanOrEqual(20 * 0.7);
  });

  it("AC-007-03: still too long → grows down by at most 2 lines, never over the next block", () => {
    const rect = { x: 0, y: 0, width: 200, height: 24 };
    const long = Array.from({ length: 12 }, () => "word").join(" "); // needs > 3 lines at 14px
    const free = fitBlock({
      original: "こんにちは",
      translation: long,
      rect,
      fontScale: 1,
      below: 500,
      measure,
    });
    expect(free.fontPx).toBeCloseTo(14);
    // 3 lines at 14px = 50.4px: within block + 2 extra lines (24 + 2 × 16.8).
    expect(free.height).toBeCloseTo(3 * 14 * 1.2);
    expect(free.height).toBeLessThanOrEqual(24 + 2 * 14 * 1.2);
    expect(free.lines).toBe(3);
    const blocked = fitBlock({
      original: "こんにちは",
      translation: long,
      rect,
      fontScale: 1,
      below: 30,
      measure,
    });
    expect(blocked.height).toBe(30);
  });

  it("AC-007-03: font_scale scales the base size", () => {
    const rect = { x: 0, y: 0, width: 400, height: 24 };
    const base = fitBlock({ original: "あ", translation: "hi", rect, fontScale: 1, below: 500, measure });
    expect(base.fontPx).toBeCloseTo(20);
    // 150% → 30px does not fit the 24px block: shrinks, but never below 70% (21px).
    const big = fitBlock({ original: "あ", translation: "hi", rect, fontScale: 1.5, below: 500, measure });
    expect(big.fontPx).toBeCloseTo(30 * 0.7);
    expect(big.height).toBeCloseTo(21 * 1.2);
  });

  it("AC-007-03: the next block below limits growth, side-by-side blocks do not", () => {
    const rects = [
      { x: 0, y: 0, width: 100, height: 20 },
      { x: 300, y: 10, width: 100, height: 20 }, // beside, no horizontal overlap
      { x: 50, y: 60, width: 100, height: 20 }, // below, overlaps
    ];
    expect(spaceBelow(rects, 0, 400)).toBe(60);
    expect(spaceBelow(rects, 2, 400)).toBe(400);
  });
});

describe("overlay window", () => {
  it("AC-007-02: draws each translation at its block's position over a tinted background", async () => {
    render(OverlayPage, { measure });
    overlay.handle.onState(RUNNING);
    ocr(1, [
      { text: "名前", rect: { x: 10, y: 5, width: 120, height: 24 } },
      { text: "数量", rect: { x: 300, y: 5, width: 120, height: 24 } },
    ]);
    // Not translated yet: nothing covers the original.
    expect(screen.queryAllByTestId("overlay-block")).toHaveLength(0);
    overlay.handle.onBlock({ job_id: 1, index: 1, text: "Số lượng" });
    overlay.handle.onBlock({ job_id: 99, index: 0, text: "stale job" });
    const blocks = await screen.findAllByTestId("overlay-block");
    expect(blocks).toHaveLength(1);
    expect(blocks[0]).toHaveTextContent("Số lượng");
    expect(blocks[0].style.left).toBe("300px");
    expect(blocks[0].style.top).toBe("5px");
    expect(blocks[0].style.width).toBe("120px");
    expect(screen.getByTestId("overlay").style.getPropertyValue("--bg-alpha")).toBe("60%");
  });

  it("AC-007-05: empty OCR keeps the translation for keep_result_ms, then hides; new text replaces at once", async () => {
    vi.useFakeTimers();
    overlay.setKeepMs(1500);
    ocr(1, [{ text: "名前", rect: { x: 0, y: 0, width: 100, height: 24 } }]);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "Tên" });
    overlay.handle.onOcr({ job_id: 2, text: "", source: null, target: "vi", ms: 1 });
    expect(overlay.fading).toBe(true);
    vi.advanceTimersByTime(1499);
    expect(overlay.blocks).toHaveLength(1);
    vi.advanceTimersByTime(2);
    expect(overlay.blocks).toHaveLength(0);

    ocr(3, [{ text: "名前", rect: { x: 0, y: 0, width: 100, height: 24 } }]);
    overlay.handle.onOcr({ job_id: 4, text: "", source: null, target: "vi", ms: 1 });
    ocr(5, [{ text: "数量", rect: { x: 0, y: 0, width: 100, height: 24 } }]);
    expect(overlay.fading).toBe(false);
    expect(overlay.blocks.map((b) => b.text)).toEqual(["数量"]);
    vi.advanceTimersByTime(5000);
    expect(overlay.blocks).toHaveLength(1);

    overlay.setKeepMs(0);
    overlay.handle.onBlock({ job_id: 5, index: 0, text: "Số lượng" });
    overlay.handle.onOcr({ job_id: 6, text: "", source: null, target: "vi", ms: 1 });
    expect(overlay.blocks).toHaveLength(0);
  });

  it("AC-007-06: pipeline stop clears the overlay content", () => {
    ocr(1, [{ text: "名前", rect: { x: 0, y: 0, width: 100, height: 24 } }]);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "Tên" });
    overlay.handle.onState({ ...RUNNING, status: "paused" as const, running: false });
    expect(overlay.blocks).toHaveLength(0);
  });

  it("AC-007-07: AI notice shows in full, folds into an icon, never disappears", async () => {
    vi.useFakeTimers();
    render(OverlayPage, { measure });
    overlay.handle.onState(RUNNING);
    ocr(1, [{ text: "名前", rect: { x: 0, y: 0, width: 100, height: 24 } }]);
    expect(screen.queryByTestId("overlay-ai-notice")).toBeNull(); // nothing translated yet
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "Tên" });
    await vi.advanceTimersByTimeAsync(0);
    const notice = screen.getByTestId("overlay-ai-notice");
    expect(notice).toHaveTextContent("Do AI tạo · chỉ để tham khảo");
    expect(notice).toHaveAttribute("title", aiNotice());
    await vi.advanceTimersByTimeAsync(AI_NOTICE_FULL_MS + 10);
    const icon = screen.getByTestId("overlay-ai-notice");
    expect(icon).not.toHaveTextContent("Do AI tạo");
    expect(icon).toHaveAttribute("aria-label", aiNotice());
    // Next translation: still the icon (full text only once per opening).
    ocr(2, [{ text: "数量", rect: { x: 0, y: 0, width: 100, height: 24 } }]);
    overlay.handle.onBlock({ job_id: 2, index: 0, text: "Số lượng" });
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByTestId("overlay-ai-notice")).toBeInTheDocument();
  });

  it("AC-007-02: a page opened late starts from the core's snapshot", async () => {
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_get") return SETTINGS;
      if (cmd === "overlay_snapshot")
        return {
          job_id: 7,
          blocks: [{ text: "名前", rect: { x: 12, y: 3, width: 100, height: 24 } }],
          translations: ["Tên"],
        };
      throw new Error(cmd);
    });
    await overlay.connect();
    expect(overlay.blocks.map((b) => b.translation)).toEqual(["Tên"]);
    overlay.disconnect();
  });

  it("AC-007-02: text without blocks clears stale overlay content", () => {
    ocr(1, [{ text: "名前", rect: { x: 0, y: 0, width: 100, height: 24 } }]);
    overlay.handle.onOcr({ job_id: 2, text: "全体", source: "ja", target: "vi", ms: 1 });
    expect(overlay.blocks).toHaveLength(0);
  });
});

// ---- SPEC-007 AC-007-13..18: streaming blocks ----

const RECT = { x: 10, y: 10, width: 200, height: 24 };
const chunk = (job: number, index: number, text: string) =>
  overlay.handle.onBlockChunk({ job_id: job, index, text_so_far: text });
const blockEl = (i = 0) => screen.getAllByTestId("overlay-block")[i];

function countUpdates(el: HTMLElement) {
  let n = 0;
  const mo = new MutationObserver((r) => (n += r.length));
  mo.observe(el, { childList: true, characterData: true, subtree: true });
  return {
    get count() {
      n += mo.takeRecords().length;
      return n;
    },
    stop: () => mo.disconnect(),
  };
}

describe("overlay streaming (SPEC-007)", () => {
  it("AC-007-13: the page listens to translate://block_chunk and hands the payload to the store", async () => {
    render(OverlayPage, { measure });
    await waitFor(() => expect(handlers["translate://block_chunk"]).toBeDefined());
    ocr(1, [{ text: "名前", rect: RECT }]);
    handlers["translate://block_chunk"]({ payload: { job_id: 1, index: 0, text_so_far: "Tê" } });
    await waitFor(() => expect(blockEl()).toHaveTextContent("Tê"));
  });

  it("AC-007-14: a chunk draws the block in place with the cover background; unstarted blocks stay empty; AI notice appears", async () => {
    vi.useFakeTimers();
    render(OverlayPage, { measure });
    overlay.handle.onState(RUNNING);
    ocr(1, [
      { text: "A", rect: RECT },
      { text: "B", rect: { ...RECT, y: 60 } },
    ]);
    expect(screen.queryByTestId("overlay-ai-notice")).toBeNull();
    chunk(1, 1, "Tôi thích");
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getAllByTestId("overlay-block")).toHaveLength(1);
    const el = blockEl();
    expect(el).toHaveTextContent("Tôi thích");
    expect(el.style.left).toBe("10px");
    expect(el.style.top).toBe("60px");
    expect(el.style.width).toBe("200px");
    expect(screen.getByTestId("overlay-ai-notice")).toHaveTextContent("Do AI tạo"); // first chunk counts
    expect(screen.getByTestId("overlay").querySelector(".block")).not.toBeNull();
  });

  it("AC-007-15: 100 chunks in 1000 ms redraw the block <= 21 times; first at once; newest text each tick", async () => {
    vi.useFakeTimers();
    render(OverlayPage, { measure });
    ocr(1, [{ text: "名前", rect: RECT }]);
    chunk(1, 0, "c1");
    await vi.advanceTimersByTimeAsync(0);
    const el = blockEl();
    expect(el).toHaveTextContent("c1");
    const u = countUpdates(el);
    for (let i = 2; i <= 100; i++) {
      await vi.advanceTimersByTimeAsync(10);
      chunk(1, 0, `c${i}`);
      if (i % 5 === 0) {
        await vi.advanceTimersByTimeAsync(0);
        const shown = Number(/c(\d+)/.exec(el.textContent ?? "")?.[1]);
        expect(shown).toBeLessThanOrEqual(i);
        expect(shown).toBeGreaterThanOrEqual(i - 5);
      }
    }
    await vi.advanceTimersByTimeAsync(60);
    expect(el).toHaveTextContent("c100");
    expect(u.count).toBeLessThanOrEqual(20); // the first paint (c1) was before observing
    u.stop();
  });

  it("AC-007-15: each block has its own 50 ms window", async () => {
    vi.useFakeTimers();
    ocr(1, [
      { text: "A", rect: RECT },
      { text: "B", rect: { ...RECT, y: 60 } },
    ]);
    chunk(1, 0, "a1");
    chunk(1, 1, "b1"); // block 1's first chunk is drawn at once too
    expect(overlay.blocks.map((b) => b.translation)).toEqual(["a1", "b1"]);
    chunk(1, 0, "a2");
    chunk(1, 1, "b2");
    expect(overlay.blocks.map((b) => b.translation)).toEqual(["a1", "b1"]);
    await vi.advanceTimersByTimeAsync(50);
    expect(overlay.blocks.map((b) => b.translation)).toEqual(["a2", "b2"]);
  });

  it("AC-007-16: while streaming the font size is fixed for the whole translation, and stays when the final block arrives (SPEC-039 Q14)", async () => {
    vi.useFakeTimers();
    render(OverlayPage, { measure });
    // Original 24 px block -> 20 px base font; 200 px wide = 20 chars at 20 px.
    ocr(1, [{ text: "こんにちは", rect: RECT }]);
    const px = () => parseFloat(blockEl().style.fontSize);
    chunk(1, 0, "x".repeat(25)); // long: used to shrink to 16, now stays at the original size
    await vi.advanceTimersByTimeAsync(0);
    const first = px();
    expect(first).toBeCloseTo(20);
    for (const n of [5, 26, 3]) {
      chunk(1, 0, "x".repeat(n));
      await vi.advanceTimersByTimeAsync(60);
      expect(px()).toBeCloseTo(first);
    }
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "x".repeat(5) });
    await vi.advanceTimersByTimeAsync(0);
    expect(px()).toBeCloseTo(first); // AC-039-25: not recomputed on the final text
  });

  it("AC-007-17: translate://block replaces the partial text at once and drops later chunks of that block", async () => {
    vi.useFakeTimers();
    render(OverlayPage, { measure });
    ocr(1, [{ text: "名前", rect: RECT }]);
    chunk(1, 0, "Tôi thích");
    chunk(1, 0, "Tôi thích mèo."); // waiting inside the window
    await vi.advanceTimersByTimeAsync(0);
    overlay.handle.onBlock({ job_id: 1, index: 0, text: "Tôi thích mèo" });
    await vi.advanceTimersByTimeAsync(0); // < 50 ms
    expect(blockEl().textContent?.trim()).toBe("Tôi thích mèo");
    chunk(1, 0, "muộn");
    await vi.advanceTimersByTimeAsync(200);
    expect(blockEl().textContent?.trim()).toBe("Tôi thích mèo");
  });

  it("AC-007-18: chunks of an older job or with an index outside the list are ignored", async () => {
    vi.useFakeTimers();
    render(OverlayPage, { measure });
    ocr(2, [{ text: "名前", rect: RECT }]);
    const before = overlay.blocks;
    chunk(1, 0, "cũ");
    chunk(2, 5, "ngoài");
    chunk(2, -1, "âm");
    await vi.advanceTimersByTimeAsync(200);
    expect(overlay.blocks).toBe(before);
    expect(screen.queryAllByTestId("overlay-block")).toHaveLength(0);
    expect(screen.getByTestId("overlay").querySelector(".block")).toBeNull();
  });

  it("AC-007-14: the overlay has no button (click-through)", () => {
    render(OverlayPage, { measure });
    expect(screen.queryAllByRole("button")).toHaveLength(0);
    const src = readFileSync(join(process.cwd(), "src/routes/overlay/+page.svelte"), "utf8");
    expect(src).toMatch(/pointer-events:\s*none/);
    expect(src).not.toMatch(/<button/);
  });
});
