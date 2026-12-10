import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
const listeners = vi.hoisted(() => new Map<string, (e: { payload: unknown }) => void>());
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    listeners.set(name, cb);
    return Promise.resolve(() => {});
  },
}));

import { COPIED_MS } from "$lib/copy-feedback.svelte";
import Page from "./+page.svelte";
import { pipeline, type PipelineState, type Status } from "$lib/pipeline.svelte";
import { settings } from "$lib/settings.svelte";

const BAIT = "MOI_LOI_RIENG_TU_日本語_927";
let os = "macos";
let ocrOnlyMode = true;

const settingsValue = () => ({
  translate: { source: "auto", target: "vi", display: "panel", disk_cache: true, ocr_only: ocrOnlyMode },
  overlay: { font_scale: 100, background_opacity: 85, float_show_original: false },
  realtime: { keep_result_ms: 1500 },
  shortcuts: { hold_translation: "" },
  appearance: { theme: "system", frame_color: "" },
});

const IDLE: PipelineState = {
  status: "idle",
  reason: null,
  message: null,
  last_change_ms: null,
  running: false,
};
let current: PipelineState = IDLE;
function setState(
  status: Status,
  running: boolean,
  reason: string | null = null,
  message: string | null = null,
) {
  current = { status, reason, message, last_change_ms: null, running };
  pipeline.setState(current);
}
const ocr = (text: string, ocr_only = true) =>
  pipeline.handle.onOcr({ job_id: 1, text, source: "ja", target: "vi", ms: 5, ocr_only });

beforeEach(() => {
  os = "macos";
  ocrOnlyMode = true;
  current = IDLE;
  pipeline.reset();
  listeners.clear();
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "settings_get") return settingsValue();
    if (cmd === "app_info") return { name: "x", version: "1", languages: [], os, cpu_cores: 4 };
    if (cmd === "pipeline_state") return current; // what the core says when the window connects
    return undefined;
  });
  settings.value = settingsValue() as never;
});
afterEach(() => cleanup());

describe("floating window shows the current result when it opens", () => {
  it("AC-040-20: last result exists -> window mounts -> shows the text, not the reading placeholder", async () => {
    const original = "原文のテキスト_212";
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_get") return settingsValue();
      if (cmd === "app_info") return { name: "x", version: "1", languages: [], os, cpu_cores: 4 };
      if (cmd === "pipeline_state") return { ...current, status: "watching", running: true };
      if (cmd === "pipeline_last_result")
        return {
          ocr: { job_id: 7, text: original, source: "ja", target: "vi", ms: 5, ocr_only: true },
          done: null,
        };
      return undefined;
    });
    render(Page);
    await waitFor(() => expect(body().textContent).toContain(original));
    expect(body().textContent).not.toContain("Đang đọc chữ trong vùng…");
    expect(screen.queryByTestId("float-waiting")).toBeNull();
  });

  /** `pipeline_last_result` answers only when the test says so. */
  function pendingReplay(value: unknown) {
    let release: () => void = () => {};
    const gate = new Promise<void>((r) => (release = r));
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_get") return settingsValue();
      if (cmd === "app_info") return { name: "x", version: "1", languages: [], os, cpu_cores: 4 };
      if (cmd === "pipeline_state") return current;
      if (cmd === "pipeline_last_result") {
        await gate;
        return value;
      }
      return undefined;
    });
    return release;
  }
  const replayOf = (extra: Record<string, unknown> = {}) => ({
    ocr: { job_id: 7, text: "旧い結果", source: "ja", target: "vi", ms: 5, ocr_only: false },
    done: null,
    ...extra,
  });

  it("AC-040-20: an empty OCR event while the replay is pending drops the replay", async () => {
    const release = pendingReplay(replayOf());
    const p = pipeline.restore();
    pipeline.handle.onOcr({ job_id: 8, text: "", source: null, target: "vi", ms: 1 });
    release();
    await p;
    expect(pipeline.result).toBeNull();
  });

  it("AC-040-20: a done of the job arriving while the replay is pending is not undone", async () => {
    const release = pendingReplay(replayOf());
    const p = pipeline.restore();
    pipeline.handle.onOcr({ job_id: 7, text: "旧い結果", source: "ja", target: "vi", ms: 5 });
    pipeline.handle.onDone({ job_id: 7, text: "mới", ms: 1, cached: false, suspicious: false, note: null });
    release();
    await p;
    expect(pipeline.result?.translation).toBe("mới");
    expect(pipeline.result?.streaming).toBe(false);
  });

  it("AC-040-20: a done of a different job does not end the streaming of the replayed one", async () => {
    const release = pendingReplay(
      replayOf({ done: { job_id: 6, text: "khác", ms: 1, cached: false, suspicious: false, note: null } }),
    );
    const p = pipeline.restore();
    release();
    await p;
    expect(pipeline.result?.jobId).toBe(7);
    expect(pipeline.result?.translation).toBe("");
    expect(pipeline.result?.streaming).toBe(true);
  });

  it("AC-040-20: the float://shown event makes the window restore the current result", async () => {
    pendingReplay(replayOf())();
    render(Page);
    await waitFor(() => expect(listeners.has("float://shown")).toBe(true));
    await waitFor(() => expect(pipeline.result?.jobId).toBe(7));
    pipeline.reset();
    expect(pipeline.result).toBeNull();
    const calls = () => invoke.mock.calls.filter(([c]) => c === "pipeline_last_result").length;
    const before = calls();
    listeners.get("float://shown")?.({ payload: null });
    await waitFor(() => expect(calls()).toBe(before + 1));
    await waitFor(() => expect(pipeline.result?.jobId).toBe(7));
  });

  it("AC-040-20: a replay with a translation error ends the streaming", async () => {
    const release = pendingReplay(replayOf({ error: "boom" }));
    const p = pipeline.restore();
    release();
    await p;
    expect(pipeline.result?.streaming).toBe(false);
    expect(pipeline.result?.error).toBe("boom");
  });
});

const body = () => screen.getByTestId("float-body");
const lines = () => body().querySelectorAll("p").length;

describe("SPEC-036 §4.4b: floating window", () => {
  it("AC-036-97: one line for waiting, slow, no text and error; never the old placeholder", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] });
    vi.setSystemTime(0);
    try {
      render(Page);
      setState("watching", true);
      await vi.advanceTimersByTimeAsync(0);
      const w = screen.getByTestId("float-waiting");
      expect(w.getAttribute("role")).toBe("status");
      expect(w.textContent).toContain("Đang đọc chữ trong vùng…");
      expect(w.querySelector("[data-icon=spinner]")).toBeTruthy();
      expect(lines()).toBe(1);
      expect(body().textContent).not.toContain("Bản dịch sẽ hiện ở đây");

      await vi.advanceTimersByTimeAsync(10_000);
      expect(screen.getByTestId("float-waiting").textContent).toContain(
        "Đang đọc chữ trong vùng… — lâu hơn bình thường",
      );

      ocr("");
      await vi.advanceTimersByTimeAsync(0);
      const nt = screen.getByTestId("float-no-text");
      expect(nt.getAttribute("role")).toBe("status");
      expect(nt.textContent).toBe("Không thấy chữ trong vùng.");
      expect(body().textContent).not.toContain("Bản dịch sẽ hiện ở đây");

      setState("error", false, "capture_failed");
      await vi.advanceTimersByTimeAsync(0);
      const er = screen.getByTestId("float-error");
      expect(er.getAttribute("role")).toBe("alert");
      expect(er.textContent).toContain("Không chụp được vùng dịch.");
      expect(er.querySelector("[data-icon=alert]")).toBeTruthy();
      expect(body().textContent).not.toContain("Bản dịch sẽ hiện ở đây");
    } finally {
      vi.useRealTimers();
    }
  });

  for (const [name, hint] of [
    ["macos", true],
    ["windows", false],
    ["linux", false],
  ] as const) {
    it(`AC-036-98: no-text on ${name} ${hint ? "has" : "has no"} the permission hint and button`, async () => {
      os = name;
      render(Page);
      setState("watching", true);
      ocr("");
      await screen.findByTestId("float-no-text");
      await new Promise((r) => setTimeout(r, 20)); // app_info answered
      if (!hint) {
        expect(screen.queryByTestId("float-permission-hint")).toBeNull();
        expect(screen.queryByTestId("float-open-permission")).toBeNull();
        return;
      }
      const h = await screen.findByTestId("float-permission-hint");
      expect(h.textContent).toContain("quyền Ghi màn hình của FlashTransAI");
      const btn = screen.getByTestId("float-open-permission");
      expect(btn.textContent?.trim()).toBe("Mở cài đặt quyền");
      await fireEvent.click(btn);
      expect(invoke.mock.calls.filter(([c]) => c === "permission_open_settings")).toHaveLength(1);
      expect(invoke.mock.calls.some(([c]) => /show_main|window/.test(String(c)))).toBe(false);
    });
  }

  it("AC-036-99: an error with a result on screen goes to the top bar and leaves the result", async () => {
    render(Page);
    setState("watching", true);
    pipeline.handle.onOcr({ job_id: 1, text: "猫", source: "ja", target: "vi", ms: 5, ocr_only: false });
    pipeline.handle.onDone({ job_id: 1, text: "mèo", ms: 5, cached: false, suspicious: false, note: null });
    setState("error", true, "ocr_failed");
    const st = await screen.findByTestId("float-error-status");
    expect(st.getAttribute("role")).toBe("alert");
    expect(st.textContent).toBe("Không đọc được chữ trong vùng dịch.");
    expect(screen.getByTestId("float-translation").textContent).toContain("mèo");
    setState("watching", true);
    await waitFor(() => expect(screen.queryByTestId("float-error-status")).toBeNull());
  });

  it("AC-036-99: a job error shows a fixed line, not the raw message", async () => {
    render(Page);
    setState("watching", true);
    pipeline.handle.onOcr({ job_id: 1, text: "猫", source: "ja", target: "vi", ms: 5, ocr_only: false });
    pipeline.handle.onError({ job_id: 1, message: BAIT });
    const e = await screen.findByTestId("float-job-error");
    expect(e.textContent).toContain("Không dịch được đoạn này.");
    expect(e.textContent).not.toContain("MOI_LOI");
  });

  it("AC-036-100: the placeholder follows the read-text-only setting", async () => {
    ocrOnlyMode = true;
    settings.value = settingsValue() as never;
    render(Page);
    await waitFor(() => expect(body().textContent).toContain("Chữ đọc được sẽ hiện ở đây."));
    ocrOnlyMode = false;
    settings.value = settingsValue() as never;
    await waitFor(() => expect(body().textContent).toContain("Bản dịch sẽ hiện ở đây."));
  });

  it("AC-036-101: the technical message is nowhere in the window's status lines", async () => {
    render(Page);
    setState("watching", true);
    ocr("");
    setState("error", false, "capture_failed", BAIT);
    await screen.findByTestId("float-error");
    expect(document.body.innerHTML).not.toContain("MOI_LOI");
    setState("error", true, "ocr_failed", BAIT);
    expect(document.body.innerHTML).not.toContain("MOI_LOI");
  });

  it("AC-036-101: bait text read by OCR is only in the original text, never in a status or error line, nor the console", async () => {
    const OCR_BAIT = "CHI_DOC_CHU_MOI_日本語_840";
    const spies = (["log", "warn", "error", "info", "debug"] as const).map((k) =>
      vi.spyOn(console, k).mockImplementation(() => {}),
    );
    render(Page);
    setState("watching", true);
    ocr(OCR_BAIT);
    setState("error", true, "ocr_failed", BAIT);
    const st = await screen.findByTestId("float-error-status");
    expect(st.textContent).not.toContain("CHI_DOC_CHU_MOI");
    expect(st.textContent).not.toContain("MOI_LOI");
    expect(screen.getByTestId("float-original").textContent).toContain(OCR_BAIT);
    pipeline.handle.onError({ job_id: 1, message: BAIT });
    expect(document.body.innerHTML).not.toContain("MOI_LOI");
    expect(JSON.stringify(spies.map((s) => s.mock.calls))).not.toContain("MOI_LOI");
    expect(JSON.stringify(spies.map((s) => s.mock.calls))).not.toContain("CHI_DOC_CHU_MOI");
    spies.forEach((s) => s.mockRestore());
  });
});

describe("SPEC-005 AC-005-31 / SPEC-036 AC-036-99: priority of the top-bar status line", () => {
  const aibox = () => screen.getByTestId("float-ocr-only").closest(".aibox") as HTMLElement;
  const copied = () => listeners.get("copy://feedback")!({ payload: { outcome: "copied_translation" } });
  const present = (id: string) => screen.queryByTestId(id) !== null;

  beforeEach(() => vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] }));
  afterEach(() => vi.useRealTimers());

  it("AC-036-99: copy notice > error > Đang đọc chữ… > chip / AI label, and the error returns when the notice expires", async () => {
    vi.setSystemTime(0);
    render(Page);
    await vi.advanceTimersByTimeAsync(0);
    // Lowest: the chip (read-text-only) shows, no status line.
    setState("watching", true);
    ocr("猫");
    await vi.advanceTimersByTimeAsync(0);
    expect(aibox().classList.contains("hidden")).toBe(false);
    expect(present("float-status") || present("float-error-status") || present("float-busy")).toBe(false);

    // "Đang đọc chữ…" beats the chip.
    setState("ocr", true);
    await vi.advanceTimersByTimeAsync(350);
    expect(screen.getByTestId("float-busy").textContent).toContain("Đang đọc chữ");
    expect(aibox().classList.contains("hidden")).toBe(true);

    // The error beats "Đang đọc chữ…" (and the chip).
    setState("error", true, "ocr_failed");
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByTestId("float-error-status").textContent).toBe("Không đọc được chữ trong vùng dịch.");
    expect(present("float-busy")).toBe(false);
    expect(aibox().classList.contains("hidden")).toBe(true);

    // The copy notice beats the error.
    copied();
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByTestId("float-status").textContent).toBe("Đã chép bản dịch");
    expect(present("float-error-status")).toBe(false);
    expect(present("float-busy")).toBe(false);

    // Notice expired: the error line is back.
    await vi.advanceTimersByTimeAsync(COPIED_MS + 50);
    expect(present("float-status")).toBe(false);
    expect(screen.getByTestId("float-error-status")).toBeTruthy();
  });

  it("AC-005-31: the copy notice also beats 'Đang đọc chữ…' and the chip returns when everything is gone", async () => {
    vi.setSystemTime(0);
    render(Page);
    await vi.advanceTimersByTimeAsync(0);
    setState("watching", true);
    ocr("猫");
    setState("ocr", true);
    await vi.advanceTimersByTimeAsync(350);
    expect(present("float-busy")).toBe(true);
    copied();
    await vi.advanceTimersByTimeAsync(0);
    expect(present("float-status")).toBe(true);
    expect(present("float-busy")).toBe(false);
    await vi.advanceTimersByTimeAsync(COPIED_MS + 50);
    expect(present("float-busy")).toBe(true); // still reading: busy line is back
    setState("watching", true);
    await vi.advanceTimersByTimeAsync(500);
    expect(present("float-busy")).toBe(false);
    expect(aibox().classList.contains("hidden")).toBe(false);
  });
});

// Mirrors Tauri 2.12 `window/scripts/drag.js`: walk from the click target upwards; a bare
// `data-tauri-drag-region` only counts when it is on the clicked element itself, "deep" covers
// the whole subtree, and an interactive element without the attribute stops the walk.
function startsWindowDrag(target: Element): boolean {
  const clickableTags = new Set(["A", "BUTTON", "INPUT", "SELECT", "TEXTAREA", "LABEL", "SUMMARY"]);
  const roles = new Set(["button", "link", "menuitem", "tab", "checkbox", "radio", "switch", "option"]);
  const clickable = (el: Element) =>
    clickableTags.has(el.tagName) ||
    (el.hasAttribute("contenteditable") && el.getAttribute("contenteditable") !== "false") ||
    (el.hasAttribute("tabindex") && el.getAttribute("tabindex") !== "-1") ||
    roles.has(el.getAttribute("role") ?? "");
  // Tauri walks composedPath() but skips non-HTMLElement nodes (svg / path); the first HTML
  // element is then compared with the real target, so an svg target never matches a bare attr.
  for (let el: Element | null = target; el; el = el.parentElement) {
    if (!(el instanceof HTMLElement)) continue;
    const attr = el.getAttribute("data-tauri-drag-region");
    if (clickable(el) && attr === null) return false;
    if (attr === null) continue;
    if (attr === "false") return false;
    if (attr === "deep") return true;
    return el === target;
  }
  return false;
}

describe("floating window drag handle", () => {
  it("AC-005-10: pressing the grip icon (svg inside the handle) starts a window drag; the bar background still does; buttons do not", async () => {
    const { container } = render(Page);
    await waitFor(() => expect(container.querySelector(".grip svg")).not.toBeNull());
    const svg = container.querySelector(".grip svg") as Element;
    const bar = container.querySelector(".bar") as Element;
    expect(startsWindowDrag(svg)).toBe(true);
    for (const part of Array.from(svg.children)) expect(startsWindowDrag(part)).toBe(true);
    expect(startsWindowDrag(container.querySelector(".grip") as Element)).toBe(true);
    expect(startsWindowDrag(bar)).toBe(true);
    for (const b of Array.from(bar.querySelectorAll("button"))) expect(startsWindowDrag(b)).toBe(false);
  });
});

describe("self-drawn tooltip on the floating window (SPEC-001 AC-001-89)", () => {
  it("AC-001-89: with the window not key, a disabled Chép bản dịch (read-text-only) still gets its tooltip", async () => {
    render(Page);
    setState("watching", true);
    ocr("猫が好き");
    const btn = await screen.findByTestId("float-copy-translation");
    expect(btn).toBeDisabled();
    await waitFor(() => expect(listeners.get("tooltip://pointer")).toBeDefined());
    const box = { x: 300, y: 8, width: 28, height: 28 };
    btn.getBoundingClientRect = () => ({ ...box }) as DOMRect;
    document.elementFromPoint = () => btn;
    vi.useFakeTimers();
    try {
      listeners.get("tooltip://pointer")!({ payload: { x: 310, y: 20 } });
      await vi.advanceTimersByTimeAsync(500);
      const shows = invoke.mock.calls.filter(([c]) => c === "tooltip_show");
      expect(shows).toHaveLength(1);
      expect(shows[0][1]).toEqual({ text: "Chế độ chỉ đọc chữ — dùng Chép gốc", anchor: box });
      // A disabled button gets no hover background (AC-001-95).
      expect(btn.hasAttribute("data-hover")).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("AC-001-95: the icon buttons declare the hover background for `:hover` and `[data-hover]`", () => {
    const css = readFileSync(join(process.cwd(), "src/routes/float/+page.svelte"), "utf8");
    expect(css).toMatch(/\.icon:hover:not\(:disabled\),\s*\.icon:global\(\[data-hover\]\):not\(:disabled\)/);
  });
});
