import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: () => Promise.resolve(() => {}) }));

import Page from "./+page.svelte";
import { pipeline, type Status } from "$lib/pipeline.svelte";
import { settings } from "$lib/settings.svelte";

const BAIT = "MOI_LOI_RIENG_TU_日本語_927";
const KEYS = "(⌘⇧T)";

const settingsValue = {
  translate: { source: "auto", target: "vi", display: "panel", disk_cache: true, ocr_only: true },
  shortcuts: { toggle_translate: "CmdOrCtrl+Shift+T", copy_source: "", copy_translation: "" },
  appearance: { theme: "system", frame_color: "" },
};

function setState(
  status: Status,
  running: boolean,
  reason: string | null = null,
  message: string | null = null,
) {
  pipeline.setState({ status, reason, message, last_change_ms: null, running });
}
const ocr = (text: string, ocr_only = true) =>
  pipeline.handle.onOcr({ job_id: 1, text, source: "ja", target: "vi", ms: 5, ocr_only });

let startResult: Promise<unknown> = new Promise(() => {});
beforeEach(() => {
  pipeline.reset();
  invoke.mockReset();
  startResult = new Promise(() => {}); // `toolbar_start` has not answered
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "toolbar_start") return startResult;
    if (cmd === "settings_get") return structuredClone(settingsValue);
    if (cmd === "app_info") return { name: "x", version: "1", languages: [], os: "macos", cpu_cores: 4 };
    if (cmd === "pipeline_state")
      return { status: "idle", reason: null, message: null, last_change_ms: null, running: false };
    return undefined;
  });
  settings.value = structuredClone(settingsValue) as never;
});
afterEach(() => cleanup());

const calls = (name: string) => invoke.mock.calls.filter(([c]) => c === name);
const main = () => screen.getByTestId("toolbar-main");
const icon = () => main().querySelector("svg")?.getAttribute("data-icon");

describe("SPEC-036 §4.4a: main button of the bar", () => {
  it("AC-036-81: ▶ becomes a spinner in the click tick and calls toolbar_start once", async () => {
    render(Page);
    expect(main().dataset.state).toBe("play");
    await fireEvent.click(main());
    expect(main().dataset.state).toBe("starting");
    expect(main().dataset.busy).toBe("starting");
    expect(main().getAttribute("aria-busy")).toBe("true");
    expect(icon()).toBe("spinner");
    expect(main().getAttribute("aria-label")).toContain("Đang bắt đầu…");
    expect(main().title).toContain("Đang bắt đầu…");
    expect(main().querySelector("svg")?.getAttribute("width")).toBe("16");
    expect(calls("toolbar_start")).toHaveLength(1);
  });

  it("AC-036-82: more clicks while starting are ignored and the button stays enabled", async () => {
    render(Page);
    for (let i = 0; i < 4; i++) await fireEvent.click(main());
    expect(calls("toolbar_start")).toHaveLength(1);
    expect(calls("pipeline_pause")).toHaveLength(0);
    expect((main() as HTMLButtonElement).disabled).toBe(false);
  });

  it("AC-036-83: a refused start returns the button to ▶ with no badge", async () => {
    startResult = Promise.resolve({ started: false, reason: "no_region" });
    render(Page);
    await fireEvent.click(main());
    await waitFor(() => expect(main().dataset.state).toBe("play"));
    expect(main().dataset.busy).toBeUndefined();
    expect(main().getAttribute("aria-busy")).toBeNull();
    expect(screen.queryByTestId("toolbar-notice")).toBeNull();
    expect(calls("toolbar_start")).toHaveLength(1);
  });

  it("AC-036-85: a run started elsewhere (shortcut, tray) also shows the waiting spinner", async () => {
    render(Page);
    setState("watching", true);
    await waitFor(() => expect(main().dataset.busy).toBe("waiting"));
    expect(main().getAttribute("aria-busy")).toBe("true");
    expect(icon()).toBe("spinner");
    expect(main().title).toBe(`Đang đọc chữ… — bấm để tạm dừng ${KEYS}`);
  });

  it("AC-036-85: translation mode says Đang dịch… once the text was read", async () => {
    render(Page);
    setState("watching", true);
    ocr("猫", false);
    await waitFor(() => expect(main().title).toBe(`Đang dịch… — bấm để tạm dừng ${KEYS}`));
  });

  it("AC-036-86: a click while waiting pauses, it does not start", async () => {
    render(Page);
    setState("watching", true);
    await waitFor(() => expect(main().dataset.busy).toBe("waiting"));
    await fireEvent.click(main());
    expect(calls("pipeline_pause")).toHaveLength(1);
    expect(calls("toolbar_start")).toHaveLength(0);
  });

  it("AC-036-87: the first read-text result turns the spinner into ⏸", async () => {
    render(Page);
    setState("watching", true);
    ocr("猫");
    await waitFor(() => expect(main().dataset.state).toBe("pause"));
    await waitFor(() => expect(icon()).toBe("pause"));
    expect(main().dataset.busy).toBeUndefined();
    expect(main().getAttribute("aria-busy")).toBeNull();
  });

  it("AC-036-90: an empty OCR shows ⏸ with the amber no-text badge", async () => {
    render(Page);
    setState("watching", true);
    ocr("");
    await waitFor(() => expect(screen.getByTestId("toolbar-notice").dataset.notice).toBe("no_text"));
    await waitFor(() => expect(icon()).toBe("pause"));
    expect(main().title).toBe(`Không thấy chữ trong vùng ${KEYS}`);
    expect(main().getAttribute("aria-label")).toContain("Không thấy chữ trong vùng");
  });

  it("AC-036-91: text after no-text removes the badge", async () => {
    render(Page);
    setState("watching", true);
    ocr("");
    await waitFor(() => expect(screen.getByTestId("toolbar-notice")).toBeTruthy());
    ocr("猫");
    await waitFor(() => expect(screen.queryByTestId("toolbar-notice")).toBeNull());
  });

  it("AC-036-92: after pausing the badge is gone and ▶ is back", async () => {
    render(Page);
    setState("watching", true);
    ocr("");
    await waitFor(() => expect(screen.getByTestId("toolbar-notice")).toBeTruthy());
    setState("paused", false);
    await waitFor(() => expect(screen.queryByTestId("toolbar-notice")).toBeNull());
    expect(main().dataset.state).toBe("play");
    expect(main().dataset.busy).toBeUndefined();
  });

  it("AC-036-93: an error that stops the loop shows ▶, a red badge and the retry line at once", async () => {
    render(Page);
    setState("error", false, "capture_failed", BAIT);
    await waitFor(() => expect(screen.getByTestId("toolbar-notice").dataset.notice).toBe("error"));
    expect(icon()).toBe("play");
    expect(main().dataset.busy).toBeUndefined();
    expect(main().title).toBe(`Không chụp được vùng dịch. Bấm để thử lại. ${KEYS}`);
    await fireEvent.click(main());
    expect(calls("toolbar_start")).toHaveLength(1);
    expect(main().dataset.state).toBe("starting");
  });

  it("AC-036-94: an error while the loop still runs is ⏸ + badge and a click pauses", async () => {
    render(Page);
    setState("error", true, "ocr_failed");
    await waitFor(() => expect(screen.getByTestId("toolbar-notice").dataset.notice).toBe("error"));
    expect(main().dataset.state).toBe("pause");
    expect(main().title).toBe(`Không đọc được chữ trong vùng dịch. — bấm để tạm dừng ${KEYS}`);
    await fireEvent.click(main());
    expect(calls("pipeline_pause")).toHaveLength(1);
    expect(calls("toolbar_start")).toHaveLength(0);
    setState("watching", true);
    await waitFor(() => expect(screen.queryByTestId("toolbar-notice")).toBeNull());
  });

  it("AC-036-95: a reason without a string gets the generic line", async () => {
    render(Page);
    setState("error", false, "xyz");
    await waitFor(() => expect(main().title).toBe(`Có lỗi — mở cửa sổ chính để xem chi tiết. ${KEYS}`));
  });

  it("AC-036-96: attention(5000) is asked once per entry into no-text / error", async () => {
    render(Page);
    setState("watching", true);
    ocr("");
    await waitFor(() => expect(calls("toolbar_attention")).toHaveLength(1));
    expect(calls("toolbar_attention")[0][1]).toEqual({ ms: 5000 });
    ocr(""); // same phase again: no new call
    await new Promise((r) => setTimeout(r, 30));
    expect(calls("toolbar_attention")).toHaveLength(1);
    ocr("猫");
    await waitFor(() => expect(screen.queryByTestId("toolbar-notice")).toBeNull());
    setState("error", true, "ocr_failed");
    await waitFor(() => expect(calls("toolbar_attention")).toHaveLength(2));
  });

  it("AC-036-101: the technical message never reaches the DOM or the console", async () => {
    const spies = (["log", "warn", "error", "info", "debug"] as const).map((k) =>
      vi.spyOn(console, k).mockImplementation(() => {}),
    );
    render(Page);
    setState("watching", true);
    ocr("");
    setState("error", true, "ocr_failed", BAIT);
    await waitFor(() => expect(screen.getByTestId("toolbar-notice").dataset.notice).toBe("error"));
    setState("error", false, "capture_failed", BAIT);
    await waitFor(() => expect(main().dataset.state).toBe("play"));
    expect(document.body.innerHTML).not.toContain("MOI_LOI");
    expect(JSON.stringify(spies.map((s) => s.mock.calls))).not.toContain("MOI_LOI");
    expect(JSON.stringify(invoke.mock.calls)).not.toContain("MOI_LOI");
    spies.forEach((s) => s.mockRestore());
  });

  it("AC-036-106: the phase does not move the window (no placement call)", async () => {
    render(Page);
    setState("watching", true);
    ocr("");
    await waitFor(() => expect(screen.getByTestId("toolbar-notice")).toBeTruthy());
    expect(invoke.mock.calls.map(([c]) => String(c)).filter((c) => /placement|position/.test(c))).toEqual([]);
  });
});

describe("SPEC-036 AC-036-88: translation mode, real events through pipeline.handle", () => {
  const ocrJob = (job_id: number, text = "猫") =>
    pipeline.handle.onOcr({ job_id, text, source: "ja", target: "vi", ms: 5, ocr_only: false });
  const answers: Record<string, (job: number) => void> = {
    "translate://chunk": (job_id) => pipeline.handle.onChunk({ job_id, text_so_far: "mèo" }),
    "translate://done": (job_id) =>
      pipeline.handle.onDone({ job_id, text: "mèo", ms: 9, cached: false, suspicious: false, note: null }),
    "translate://error": (job_id) => pipeline.handle.onError({ job_id, message: BAIT }),
  };

  beforeEach(() => vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "Date"] }));
  afterEach(() => vi.useRealTimers());

  it.each(Object.keys(answers))(
    "AC-036-88: the spinner stays after pipeline://ocr and ends on %s of the same job",
    async (ev) => {
      vi.setSystemTime(0);
      render(Page);
      setState("watching", true); // pipeline://state running
      await vi.advanceTimersByTimeAsync(0);
      ocrJob(7);
      await vi.advanceTimersByTimeAsync(2000);
      expect(main().dataset.busy).toBe("waiting"); // data-state is already `pause`: a click pauses
      expect(icon()).toBe("spinner");
      expect(main().title).toContain("Đang dịch…");
      answers[ev](7);
      await vi.advanceTimersByTimeAsync(20);
      expect(main().dataset.state).toBe("pause");
      expect(main().dataset.busy).toBeUndefined();
      expect(icon()).toBe("pause");
    },
  );

  it("AC-036-88: a chunk of job N − 1 does not end the wait", async () => {
    vi.setSystemTime(0);
    render(Page);
    setState("watching", true);
    await vi.advanceTimersByTimeAsync(0);
    ocrJob(7);
    await vi.advanceTimersByTimeAsync(2000);
    answers["translate://chunk"](6);
    answers["translate://done"](6);
    answers["translate://error"](6);
    await vi.advanceTimersByTimeAsync(50);
    expect(main().dataset.busy).toBeTruthy();
    expect(icon()).toBe("spinner");
    answers["translate://chunk"](7);
    await vi.advanceTimersByTimeAsync(20);
    expect(icon()).toBe("pause");
  });
});
