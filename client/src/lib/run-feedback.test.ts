import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));

import { mainButton } from "./run-button";
import { runFeedback, runFeedbackStore, type RunEvent } from "./run-feedback.svelte";

type E = RunEvent;
const run = (t: number, running = true, status = "watching"): E => ({
  t,
  type: "state",
  status,
  running,
  reason: null,
});
const ocr = (t: number, text: boolean, jobId = 1, ocrOnly = true): E => ({
  t,
  type: "ocr",
  jobId,
  empty: !text,
  ocrOnly,
});
const answer = (t: number, jobId: number): E => ({ t, type: "answer", jobId });
const phase = (events: E[], now: number, ocrOnly = true) => runFeedback(events, now, { ocrOnly }).phase;

describe("run feedback (pure)", () => {
  it("AC-036-85: a run that just started is waiting, with a spinner, before any OCR", () => {
    const f = runFeedback([run(0)], 10);
    expect(f).toMatchObject({ phase: "waiting", spinner: true, translating: false });
  });

  it("AC-036-87: read-text-only result at 150 ms keeps the spinner until 400 ms, one at 600 ms is at once", () => {
    const ev = [run(0), ocr(150, true)];
    expect(phase(ev, 150)).toBe("waiting");
    expect(phase(ev, 399)).toBe("waiting");
    expect(phase(ev, 400)).toBe("ready");
    expect(runFeedback(ev, 400).spinner).toBe(false);
    const late = [run(0), ocr(600, true)];
    expect(phase([run(0)], 599)).toBe("waiting");
    expect(phase(late, 600)).toBe("ready");
  });

  it("AC-036-88: translation mode ends the wait on the first chunk / done / error of the OCR job only", () => {
    const base = [run(0), ocr(10, true, 7, false)];
    expect(runFeedback(base, 2000).translating).toBe(true);
    expect(phase(base, 2000, false)).toBe("waiting");
    expect(phase([...base, answer(2010, 7)], 2020, false)).toBe("ready");
    expect(phase([...base, answer(2010, 6)], 2020, false)).toBe("waiting"); // job N − 1
    expect(phase([...base, answer(2010, 7)], 2010, false)).toBe("ready");
  });

  it("AC-036-89: slow after 10 000 ms of waiting, not before", () => {
    expect(phase([run(0)], 9999)).toBe("waiting");
    expect(phase([run(0)], 10_000)).toBe("slow");
    expect(runFeedback([run(0)], 10_000).spinner).toBe(true);
    expect(phase([run(0), ocr(12_000, true)], 12_000)).toBe("ready");
  });

  it("AC-036-90: an empty OCR is no_text once the spinner has been up for 400 ms", () => {
    const ev = [run(0), ocr(100, false)];
    expect(phase(ev, 300)).toBe("waiting");
    expect(phase(ev, 400)).toBe("no_text");
    expect(runFeedback(ev, 400).spinner).toBe(false);
  });

  it("AC-036-91: text after no_text is ready; an empty OCR after text is not no_text", () => {
    const ev = [run(0), ocr(100, false), ocr(1000, true)];
    expect(phase(ev, 1000)).toBe("ready");
    expect(phase([...ev, ocr(2000, false)], 2100)).toBe("ready");
  });

  it("AC-036-92: pausing ends the lap; the next one starts from scratch", () => {
    const ev = [run(0), ocr(100, false)];
    const paused = [...ev, run(1000, false, "paused")];
    expect(phase(paused, 1000)).toBe("off");
    const again = [...paused, run(2000), ocr(2100, false)];
    expect(phase(again, 2200)).toBe("waiting");
    expect(phase(again, 2500)).toBe("no_text");
  });

  it("AC-036-93: an error wins at once, without the 400 ms hold, and never exposes the message", () => {
    const err: E = { t: 50, type: "state", status: "error", running: false, reason: "capture_failed" };
    const f = runFeedback([run(0), err], 60);
    expect(f).toMatchObject({ phase: "error", reason: "capture_failed", spinner: false });
    expect(JSON.stringify(f)).not.toContain("MOI_LOI");
  });

  it("AC-036-94: error while the loop runs keeps the lap and returns to waiting when it ends", () => {
    const err: E = { t: 50, type: "state", status: "error", running: true, reason: "ocr_failed" };
    expect(phase([run(0), err], 60)).toBe("error");
    expect(phase([run(0), err, run(500, true, "ocr")], 1000)).toBe("waiting");
  });

  it("AC-036-85: clicking ▶ is starting until toolbar_start answers; refused goes back to off", () => {
    const click: E = { t: 0, type: "click" };
    expect(phase([click], 5)).toBe("starting");
    expect(phase([click, { t: 20, type: "startResult", started: false }], 30)).toBe("off");
    expect(phase([click, { t: 20, type: "startResult", started: true }], 30)).toBe("waiting");
  });

  it("AC-036-83: a state received before toolbar_start resolves wins", () => {
    const click: E = { t: 0, type: "click" };
    const err: E = { t: 10, type: "state", status: "error", running: false, reason: "capture_failed" };
    const ev: E[] = [click, err, { t: 20, type: "startResult", started: true }];
    expect(phase(ev, 30)).toBe("error");
    // The error goes away without a new run: no lap was opened by the late answer.
    expect(phase([...ev, run(40, false, "paused")], 50)).toBe("off");
  });

  it("AC-036-85: freezing keeps the lap (held is not the end of a run, no new lap)", () => {
    const ev = [run(0), ocr(10, true), run(900, false, "held"), run(1500, true, "watching")];
    expect(phase(ev, 1600)).toBe("ready");
  });
});

describe("main button from the phase", () => {
  const f = (phase: Parameters<typeof mainButton>[0]["phase"], extra = {}) => ({
    phase,
    reason: null,
    spinner: false,
    translating: false,
    ...extra,
  });
  it("AC-036-89: slow adds the longer-than-usual note, in both labels", () => {
    expect(mainButton(f("slow"), "watching", true).label).toBe(
      "Đang đọc chữ… — lâu hơn bình thường — bấm để tạm dừng",
    );
    expect(mainButton(f("slow", { translating: true }), "watching", true).label).toContain("Đang dịch…");
  });
  it("AC-036-95: an unknown reason gets the generic line, a known one the retry line", () => {
    expect(mainButton(f("error", { reason: "xyz" }), "error", false).label).toBe(
      "Có lỗi — mở cửa sổ chính để xem chi tiết.",
    );
    expect(mainButton(f("error", { reason: "capture_failed" }), "error", false).label).toBe(
      "Không chụp được vùng dịch. Bấm để thử lại.",
    );
  });
  it("AC-036-94: error with the loop running is ⏸ and pauses", () => {
    const b = mainButton(f("error", { reason: "ocr_failed" }), "error", true);
    expect(b).toMatchObject({ icon: "pause", action: "pause", notice: "error" });
    expect(b.label).toBe("Không đọc được chữ trong vùng dịch. — bấm để tạm dừng");
  });
});

describe("run feedback store (timers)", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    runFeedbackStore.reset();
  });
  afterEach(() => {
    runFeedbackStore.reset();
    vi.useRealTimers();
  });
  const state = (running: boolean, status = "watching") =>
    runFeedbackStore.handle.state({ status, running, reason: null });

  it("AC-036-89: becomes slow at 10 000 ms by itself", () => {
    state(true);
    vi.advanceTimersByTime(9999);
    expect(runFeedbackStore.phase).toBe("waiting");
    vi.advanceTimersByTime(1);
    expect(runFeedbackStore.phase).toBe("slow");
  });

  it("AC-036-87: the 400 ms spinner hold ends by itself", () => {
    state(true);
    vi.advanceTimersByTime(150);
    runFeedbackStore.handle.ocr(1, false, true);
    runFeedbackStore.handle.ocr(1, true, true);
    expect(runFeedbackStore.spinner).toBe(true);
    vi.advanceTimersByTime(249);
    expect(runFeedbackStore.spinner).toBe(true);
    vi.advanceTimersByTime(1);
    expect(runFeedbackStore.spinner).toBe(false);
    expect(runFeedbackStore.phase).toBe("ready");
  });

  it("NFR-036-09: at most one timer, none outside the waiting phases", () => {
    expect(vi.getTimerCount()).toBe(0);
    state(true);
    expect(vi.getTimerCount()).toBe(1);
    vi.advanceTimersByTime(10_000);
    expect(vi.getTimerCount()).toBe(0); // slow: nothing left to wait for
    state(false, "paused");
    expect(vi.getTimerCount()).toBe(0);
    state(true);
    runFeedbackStore.handle.ocr(2, true, true);
    vi.advanceTimersByTime(400);
    expect(vi.getTimerCount()).toBe(0);
  });
});
