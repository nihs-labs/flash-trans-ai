// UI tests for the translation flow: SPEC-002 / 003 / 004 / 005.
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => delete handlers[name]);
  },
}));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/") } }));
const goto = vi.fn();
vi.mock("$app/navigation", () => ({ goto: (...a: unknown[]) => goto(...a) }));

const clipboardWrite = vi.fn();
vi.mock("$lib/clipboard", async (orig) => ({
  ...(await orig<typeof import("$lib/clipboard")>()),
  clipboardWrite: (t: string) => clipboardWrite(t),
}));

import Page from "./+page.svelte";
import Toaster from "$lib/components/Toaster.svelte";
import { toast } from "$lib/toast.svelte";
import { START_REFUSAL_REASONS } from "$lib/pipeline.svelte";
import FloatPage from "./float/+page.svelte";
import ResultCard from "$lib/components/ResultCard.svelte";
import StatusPill from "$lib/components/StatusPill.svelte";
import ContextPanel from "$lib/components/ContextPanel.svelte";
import GlossaryDialog from "$lib/components/GlossaryDialog.svelte";
import {
  aiNotice,
  EVENTS,
  HISTORY_MAX,
  NO_KEPT,
  formatMs,
  permissionGuide,
  pipeline,
  type Result,
} from "$lib/pipeline.svelte";
import { settings } from "$lib/settings.svelte";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const SETTINGS = {
  translate: { source: "auto", target: "vi", display: "panel", disk_cache: true, ocr_only: false },
  realtime: {
    debounce_ms: 300,
    capture_fps: 3,
    sensitivity: "medium",
    keep_result_ms: 1500,
    context_sentences: 1,
  },
  overlay: {
    font_scale: 120,
    background_opacity: 60,
    float_window: true,
    float_show_original: true,
    bg_color: "",
    text_color: "",
  },
  shortcuts: {
    select_region: "CmdOrCtrl+Shift+E",
    toggle_translate: "CmdOrCtrl+Shift+T",
    pinned_regions: true,
  },
  performance: { cpu_threads: 0, battery_saver: "auto", unload_after_min: 10, compute_device: "auto" },
  appearance: { theme: "system", frame_color: "" },
  onboarding: { completed: true },
  history: { enabled: false, retention_days: 90 },
  background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
};
const REGION = {
  x: 200,
  y: 800,
  width: 1120,
  height: 120,
  monitor_id: "m1",
  monitor_name: "Màn hình chính",
  scale_factor: 2,
};
const IDLE = { status: "idle", reason: null, message: null, last_change_ms: null, running: false };
const WATCHING = { ...IDLE, status: "watching", running: true };
const PAUSED = { ...IDLE, status: "paused" };

type Backend = Record<string, (args?: unknown) => unknown>;
function backend(over: Backend = {}) {
  const base: Backend = {
    app_info: () => ({
      name: "FlashTransAI",
      version: "1.2.3",
      languages: ["vi", "en", "ja"],
      os: "macos",
      cpu_cores: 8,
    }),
    models_list: () => [],
    region_get: () => ({ region: REGION, status: "valid", frame_visible: true, selecting: false }),
    settings_get: () => SETTINGS,
    settings_diagnostics: () => ({ recovered: false, shortcut_issues: [] }),
    pipeline_state: () => IDLE,
    pipeline_start: () => WATCHING,
    pipeline_pause: () => PAUSED,
    pipeline_retranslate: () => true,
    permission_status: () => "granted",
    permission_open_settings: () => undefined,
    translate_ram_warning: () => null,
    ocr_capability_warning: () => null,
    float_show: () => undefined,
    float_hide: () => undefined,
    context_get: () => ({ text: "", recent: ["Phim tình cảm"] }),
    context_presets: () => [
      { id: "subtitles", label: "Phụ đề phim", text: "Phụ đề phim / anime." },
      { id: "game", label: "Game", text: "Chữ trong game." },
      { id: "tech", label: "Tài liệu kỹ thuật / IT", text: "Tài liệu kỹ thuật." },
      { id: "uiux", label: "Thiết kế giao diện (UI/UX)", text: "Thiết kế giao diện." },
    ],
    context_set: (a) => ({ text: (a as { text: string }).text, recent: [] }),
    context_support: () => ({ supported: true, reason: null }),
    glossary_list: () => [],
  };
  invoke.mockImplementation(async (cmd: string, args?: unknown) => {
    const fn = over[cmd] ?? base[cmd];
    if (!fn) throw new Error(`unexpected ${cmd}`);
    return fn(args);
  });
}

function emit(name: string, payload: unknown) {
  const h = handlers[name];
  if (!h) throw new Error(`no listener for ${name}`);
  h({ payload });
}

async function renderPage(over: Backend = {}) {
  backend(over);
  settings.set(SETTINGS as never);
  render(Toaster);
  render(Page);
  await screen.findByTestId("toggle-translate");
  await waitFor(() => expect(handlers[EVENTS.done]).toBeDefined());
}

function ocr(job: number, text: string) {
  emit(EVENTS.ocr, { job_id: job, text, source: "ja", target: "vi", ms: 120 });
}

const RESULT: Result = {
  jobId: 1,
  original: "今日はいい天気ですね",
  source: "ja",
  target: "vi",
  translation: "Hôm nay trời đẹp nhỉ",
  streaming: false,
  ms: 900,
  cached: false,
  suspicious: false,
  note: null,
  kept: NO_KEPT,
  segments: [],
  error: null,
  fading: false,
  ocrOnly: false,
};

beforeEach(() => {
  clipboardWrite.mockReset();
  clipboardWrite.mockResolvedValue(undefined);
  toast.reset();
  permissionGuide.consume();
  goto.mockReset();
  invoke.mockReset();
  pipeline.disconnect();
  pipeline.reset();
  try {
    localStorage.clear();
  } catch {
    /* ignore */
  }
});
afterEach(() => {
  vi.useRealTimers();
});

describe("translate page (SPEC-002 / SPEC-005)", () => {
  it("AC-002-01 / AC-005-04: start / pause button calls the pipeline and shows the shortcut", async () => {
    await renderPage();
    const btn = screen.getByTestId("toggle-translate");
    expect(within(btn).getByTestId("label")).toHaveTextContent("Bắt đầu dịch");
    expect(btn).toHaveTextContent("⌘⇧T");
    await fireEvent.click(btn);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("pipeline_start"));
    await waitFor(() => expect(within(btn).getByTestId("label")).toHaveTextContent("Tạm dừng"));
    await fireEvent.click(btn);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("pipeline_pause"));
    await waitFor(() => expect(within(btn).getByTestId("label")).toHaveTextContent("Bắt đầu dịch"));
  });

  it("AC-002-02: refusal shows the reason with an action", async () => {
    await renderPage({
      pipeline_start: () => {
        throw { reason: "missing_translate_model", message: "Chưa có model dịch." };
      },
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const err = await screen.findByRole("alert");
    expect(err).toHaveTextContent("Chưa có model dịch.");
    expect(screen.queryByTestId("start-error")).toBeNull();
    await fireEvent.click(within(err).getByRole("button", { name: "Tải model" }));
    expect(goto).toHaveBeenCalledWith("/models");
  });

  it("AC-002-09: missing Screen Recording permission shows the 3-step guide", async () => {
    await renderPage({ permission_status: () => "denied" });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const guide = await screen.findByTestId("permission-guide");
    expect(guide.querySelectorAll("li")).toHaveLength(3);
    expect(guide).toHaveTextContent("mở lại");
    expect(invoke).not.toHaveBeenCalledWith("pipeline_start");
    await fireEvent.click(within(guide).getByRole("button", { name: "Mở Cài đặt hệ thống" }));
    expect(invoke).toHaveBeenCalledWith("permission_open_settings");
  });

  it("AC-002-13: opening System Settings reveals the Restart button and the new step 3", async () => {
    await renderPage({ permission_status: () => "denied" });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const guide = await screen.findByTestId("permission-guide");
    expect(within(guide).queryByRole("button", { name: "Khởi động lại FlashTransAI" })).toBeNull();
    await fireEvent.click(within(guide).getByRole("button", { name: "Mở Cài đặt hệ thống" }));
    expect(invoke.mock.calls.filter(([c]) => c === "permission_open_settings")).toHaveLength(1);
    expect(
      await within(guide).findByRole("button", { name: "Khởi động lại FlashTransAI" }),
    ).toBeInTheDocument();
    expect(guide.querySelectorAll("li")[2]).toHaveTextContent(
      "Bật FlashTransAI xong, bấm Khởi động lại FlashTransAI",
    );
  });

  it("AC-002-14: Restart calls app_restart once and waits", async () => {
    await renderPage({ permission_status: () => "denied", app_restart: () => new Promise(() => {}) });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const guide = await screen.findByTestId("permission-guide");
    await fireEvent.click(within(guide).getByRole("button", { name: "Mở Cài đặt hệ thống" }));
    const btn = await within(guide).findByTestId("restart-app");
    await fireEvent.click(btn);
    await fireEvent.click(btn);
    await waitFor(() => expect(btn).toBeDisabled());
    expect(btn).toHaveTextContent("Đang khởi động lại…");
    expect(invoke.mock.calls.filter(([c]) => c === "app_restart")).toHaveLength(1);
  });

  it("AC-002-18: Retry while denied calls permission_status once, keeps the guide, merges a toast with Restart", async () => {
    await renderPage({ permission_status: () => "denied", app_restart: () => undefined });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const guide = await screen.findByTestId("permission-guide");
    invoke.mockClear();
    await fireEvent.click(within(guide).getByRole("button", { name: "Thử lại" }));
    await waitFor(() => expect(screen.getByTestId("toast-action")).toBeInTheDocument());
    expect(invoke.mock.calls.filter(([c]) => c === "permission_status")).toHaveLength(1);
    const t = screen.getByRole("alert");
    expect(t).toHaveTextContent(
      "Chưa nhận được quyền ghi màn hình. macOS chỉ áp dụng quyền mới sau khi mở lại FlashTransAI.",
    );
    expect(screen.getByTestId("permission-guide")).toBeInTheDocument();
    expect(screen.getByTestId("restart-app")).toBeInTheDocument();
    await fireEvent.click(within(guide).getByRole("button", { name: "Thử lại" }));
    await waitFor(() => expect(screen.getByTestId("toast-count")).toHaveTextContent("×"));
    expect(screen.getAllByTestId("toast")).toHaveLength(1);
    await fireEvent.click(screen.getByTestId("toast-action"));
    expect(invoke).toHaveBeenCalledWith("app_restart");
  });

  it("AC-002-19: Retry with permission granted hides the guide and starts translating", async () => {
    let granted = false;
    await renderPage({ permission_status: () => (granted ? "granted" : "denied") });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const guide = await screen.findByTestId("permission-guide");
    granted = true;
    await fireEvent.click(within(guide).getByRole("button", { name: "Thử lại" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("pipeline_start"));
    await waitFor(() => expect(screen.queryByTestId("permission-guide")).toBeNull());
    await waitFor(() => expect(pipeline.state.status).toBe("watching"));
  });

  it("AC-002-21: unbundled dev build explains the terminal and hides Restart", async () => {
    await renderPage({
      permission_status: () => "denied",
      app_info: () => ({
        name: "FlashTransAI",
        version: "1.2.3",
        languages: ["vi", "en", "ja"],
        os: "macos",
        cpu_cores: 8,
        dev_unbundled: true,
      }),
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const guide = await screen.findByTestId("permission-guide");
    expect(within(guide).getByTestId("permission-dev-note")).toHaveTextContent(
      "Bản dev: macOS cấp quyền cho ứng dụng terminal đang chạy pnpm tauri dev",
    );
    await fireEvent.click(within(guide).getByRole("button", { name: "Mở Cài đặt hệ thống" }));
    await fireEvent.click(within(guide).getByRole("button", { name: "Thử lại" }));
    await screen.findByRole("alert");
    expect(screen.queryByTestId("restart-app")).toBeNull();
    expect(screen.queryByTestId("toast-action")).toBeNull();
  });

  it("AC-002-22: a start refused for permission (shortcut / tray) opens the guide, not start-error", async () => {
    await renderPage();
    expect(screen.queryByTestId("permission-guide")).toBeNull();
    permissionGuide.request(); // what the `permission://required` listener does
    expect(await screen.findByTestId("permission-guide")).toBeInTheDocument();
    expect(screen.queryByTestId("start-error")).toBeNull();
  });

  it("AC-003-02: shows the OCR capability warning without blocking", async () => {
    await renderPage({
      ocr_capability_warning: () => [{ code: "ocr_no_vietnamese", params: {} }],
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    expect(await screen.findByTestId("ocr-warning")).toHaveTextContent("chữ tiếng Việt có dấu");
    expect(invoke).toHaveBeenCalledWith("pipeline_start");
  });

  it("AC-004-05: low RAM warns but still starts", async () => {
    await renderPage({
      translate_ram_warning: () => ({ code: "ram_low", params: { needed: 6000, free: 2000 } }),
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    expect(await screen.findByTestId("ram-warning")).toHaveTextContent("chậm hoặc treo");
    expect(invoke).toHaveBeenCalledWith("pipeline_start");
  });

  it("AC-005-03: status pill follows pipeline://state", async () => {
    await renderPage();
    const pill = screen.getByTestId("status-pill");
    for (const [status, label] of [
      ["watching", "Đang theo dõi"],
      ["ocr", "Đang đọc chữ…"],
      ["translating", "Đang dịch…"],
      ["paused", "Tạm dừng"],
    ]) {
      emit(EVENTS.state, { ...IDLE, status, running: status !== "paused" });
      await waitFor(() => expect(pill).toHaveTextContent(label));
    }
    emit(EVENTS.state, { ...IDLE, status: "error", reason: "capture_failed", message: "screen off" });
    await waitFor(() => expect(pill).toHaveTextContent("Lỗi: Không chụp được vùng dịch."));
    // Stopped by the error: offer to start again.
    await fireEvent.click(screen.getByTestId("restart"));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("pipeline_start"));
  });

  it("AC-005-04: after an OCR error the loop still runs, so the button pauses", async () => {
    await renderPage();
    emit(EVENTS.state, { ...IDLE, status: "error", reason: "ocr_failed", message: "Vision", running: true });
    const btn = screen.getByTestId("toggle-translate");
    await waitFor(() => expect(within(btn).getByTestId("label")).toHaveTextContent("Tạm dừng"));
    expect(screen.queryByTestId("restart")).toBeNull();
    await fireEvent.click(btn);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("pipeline_pause"));
  });

  it("AC-005-07: Dịch lại updates the card with the re-translated text", async () => {
    await renderPage();
    ocr(1, "保存");
    emit(EVENTS.done, { job_id: 1, text: "", ms: 1, cached: false, suspicious: true, note: null });
    const card = await screen.findByTestId("result-card");
    await fireEvent.click(within(card).getByRole("button", { name: /Dịch lại/ }));
    expect(invoke).toHaveBeenCalledWith("pipeline_retranslate");
    // Backend announces the new job for the same text, then streams it.
    ocr(2, "保存");
    emit(EVENTS.chunk, { job_id: 2, text_so_far: "Lư" });
    emit(EVENTS.done, { job_id: 2, text: "Lưu", ms: 300, cached: false, suspicious: false, note: null });
    await waitFor(() => expect(screen.getByTestId("translation")).toHaveTextContent("Lưu"));
    expect(screen.queryByTestId("suspicious")).toBeNull();
  });

  it("AC-005-01 / AC-005-02: result card streams chunks then shows time and language pair", async () => {
    await renderPage();
    ocr(1, "今日はいい天気ですね");
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "Hôm nay" });
    const card = await screen.findByTestId("result-card");
    expect(within(card).getByTestId("original")).toHaveTextContent("今日はいい天気ですね");
    expect(within(card).getByTestId("translation")).toHaveTextContent("Hôm nay");
    expect(within(card).getByTestId("caret")).toBeInTheDocument();
    expect(within(card).getByTestId("lang-pair")).toHaveTextContent("JA → VI");
    emit(EVENTS.done, {
      job_id: 1,
      text: "Hôm nay trời đẹp nhỉ",
      ms: 780,
      cached: false,
      suspicious: false,
      note: null,
    });
    await waitFor(() => expect(within(card).queryByTestId("caret")).toBeNull());
    expect(within(card).getByTestId("translation")).toHaveTextContent("Hôm nay trời đẹp nhỉ");
    expect(within(card).getByTestId("result-time")).toHaveTextContent("0,9 giây");
    expect(formatMs({ ms: 5, cached: true })).toBe("từ bộ nhớ đệm");
  });

  it("AC-005-02: chunks of an older job are ignored", async () => {
    await renderPage();
    ocr(2, "新しい");
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "cũ" });
    const card = await screen.findByTestId("result-card");
    expect(within(card).getByTestId("translation")).toHaveTextContent("");
  });

  it("AC-005-06: session history keeps 50 newest first and copies on click", async () => {
    await renderPage();
    for (let i = 1; i <= HISTORY_MAX + 5; i++) {
      ocr(i, `文${i}`);
      emit(EVENTS.done, { job_id: i, text: `câu ${i}`, ms: 1, cached: false, suspicious: false, note: null });
    }
    const hist = await screen.findByTestId("history");
    const items = within(hist).getAllByTestId("history-copy-translation");
    expect(items).toHaveLength(HISTORY_MAX);
    expect(items[0]).toHaveTextContent("câu 55");
    await fireEvent.click(items[0]);
    expect(clipboardWrite).toHaveBeenCalledWith("câu 55");
  });

  it("AC-005-14: empty OCR keeps the result for keep_result_ms then hides it", async () => {
    await renderPage();
    vi.useFakeTimers();
    ocr(1, "字幕");
    emit(EVENTS.done, { job_id: 1, text: "Phụ đề", ms: 1, cached: false, suspicious: false, note: null });
    ocr(2, "");
    await vi.advanceTimersByTimeAsync(1000);
    expect(screen.getByTestId("result-card")).toHaveClass("fading");
    await vi.advanceTimersByTimeAsync(600);
    expect(screen.queryByTestId("result-card")).toBeNull();
    pipeline.setKeepMs(0);
    ocr(3, "字幕");
    ocr(4, "");
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.queryByTestId("result-card")).toBeNull();
  });

  it("AC-005-15: new text replaces the fading result at once", async () => {
    await renderPage();
    vi.useFakeTimers();
    ocr(1, "古い");
    emit(EVENTS.done, { job_id: 1, text: "cũ", ms: 1, cached: false, suspicious: false, note: null });
    ocr(2, "");
    await vi.advanceTimersByTimeAsync(100);
    ocr(3, "新しい");
    await vi.advanceTimersByTimeAsync(0);
    const card = screen.getByTestId("result-card");
    expect(card).not.toHaveClass("fading");
    expect(within(card).getByTestId("original")).toHaveTextContent("新しい");
    await vi.advanceTimersByTimeAsync(3000);
    expect(screen.getByTestId("result-card")).toBeInTheDocument();
  });

  it("AC-005-16: AI notice banner is shown and can be dismissed for good", async () => {
    await renderPage();
    const banner = screen.getByTestId("ai-banner");
    expect(banner).toHaveTextContent(aiNotice());
    await fireEvent.click(within(banner).getByRole("button", { name: "Đóng nhắc nhở" }));
    expect(screen.queryByTestId("ai-banner")).toBeNull();
    expect(localStorage.getItem("flashtrans.ai-notice-dismissed")).toBe("1");
  });
});

describe("stable button labels (SPEC-011)", () => {
  it("AC-011-12: a toggling label keeps every option's space; only the current one is read", async () => {
    render(ResultCard, { result: RESULT });
    const btn = screen.getByRole("button", { name: "Chép bản dịch" });
    const ghosts = () => [...btn.querySelectorAll(".ghost")].map((g) => g.textContent?.trim());
    expect(ghosts()).toEqual(["Đã chép"]);
    expect(btn.querySelector(".ghost")).toHaveAttribute("aria-hidden", "true");
    await fireEvent.click(btn);
    await waitFor(() => expect(within(btn).getByTestId("label")).toHaveTextContent("Đã chép"));
    expect(ghosts()).toEqual(["Chép bản dịch"]);
    expect(screen.getByRole("button", { name: "Đã chép" })).toBe(btn);
  });

  it("AC-011-12: start / pause is one button whose label swaps in place", async () => {
    await renderPage();
    const btn = screen.getByTestId("toggle-translate");
    expect(btn.querySelector(".ghost")).toHaveTextContent("Tạm dừng");
    await fireEvent.click(btn);
    await waitFor(() => expect(within(btn).getByTestId("label")).toHaveTextContent("Tạm dừng"));
    expect(screen.getByTestId("toggle-translate")).toBe(btn);
  });
});

describe("result card (SPEC-005)", () => {
  it("AC-005-05: Chép bản dịch puts the translation on the clipboard and says so for 1.5 s", async () => {
    render(ResultCard, { result: RESULT });
    vi.useFakeTimers();
    await fireEvent.click(screen.getByRole("button", { name: "Chép bản dịch" }));
    await vi.advanceTimersByTimeAsync(0);
    expect(clipboardWrite).toHaveBeenCalledWith("Hôm nay trời đẹp nhỉ");
    expect(screen.getByTestId("copy-translation")).toHaveTextContent("Đã chép");
    await vi.advanceTimersByTimeAsync(1500);
    expect(screen.getByRole("button", { name: "Chép bản dịch" })).toBeInTheDocument();
  });

  it("AC-005-07: suspicious result shows a label and a re-translate button", async () => {
    const onretranslate = vi.fn();
    render(ResultCard, { result: { ...RESULT, suspicious: true }, onretranslate });
    expect(screen.getByTestId("suspicious")).toHaveTextContent("Bản dịch có thể chưa đúng");
    await fireEvent.click(screen.getByRole("button", { name: /Dịch lại/ }));
    expect(onretranslate).toHaveBeenCalled();
  });

  it("AC-005-08: analyse button is hidden until the dictionary exists", () => {
    render(ResultCard, { result: RESULT });
    expect(screen.queryByRole("button", { name: /Phân tích/ })).toBeNull();
    const onanalyze = vi.fn();
    render(ResultCard, { result: RESULT, onanalyze });
    screen.getByRole("button", { name: /Phân tích/ }).click();
    expect(onanalyze).toHaveBeenCalledWith("今日はいい天気ですね");
  });

  it("AC-005-16: the AI notice is always on the result card", () => {
    render(ResultCard, { result: RESULT });
    expect(screen.getByTestId("ai-notice")).toHaveTextContent(aiNotice());
  });

  it("AC-005-03: error state uses the reason text", () => {
    render(StatusPill, { state: { ...IDLE, status: "error", reason: "ocr_failed", message: "out of RAM" } });
    expect(screen.getByTestId("status-pill")).toHaveTextContent("Lỗi: Không đọc được chữ trong vùng dịch.");
    expect(screen.getByTestId("status-pill")).not.toHaveTextContent("out of RAM");
  });
});

describe("floating window (SPEC-005)", () => {
  it("AC-005-11 / AC-005-16: uses overlay settings, shows original and a compact AI notice", async () => {
    backend();
    settings.set(SETTINGS as never);
    render(FloatPage);
    await waitFor(() => expect(handlers[EVENTS.ocr]).toBeDefined());
    const root = screen.getByTestId("float");
    expect(root.style.getPropertyValue("--fs")).toBe("1.2");
    expect(root.style.getPropertyValue("--bg-alpha")).toBe("60%");
    const notice = within(root).getByTestId("ai-notice");
    expect(notice).toHaveAttribute("title", aiNotice());
    ocr(1, "こんにちは");
    emit(EVENTS.done, { job_id: 1, text: "Xin chào", ms: 1, cached: false, suspicious: false, note: null });
    expect(await screen.findByTestId("float-translation")).toHaveTextContent("Xin chào");
    expect(screen.getByTestId("float-original")).toHaveTextContent("こんにちは");
  });

  it("AC-005-12: minimise / close hide the window without pausing", async () => {
    backend();
    settings.set(SETTINGS as never);
    render(FloatPage);
    await fireEvent.click(screen.getByRole("button", { name: "Ẩn cửa sổ nổi" }));
    await fireEvent.click(screen.getByRole("button", { name: "Đóng cửa sổ nổi" }));
    expect(invoke.mock.calls.filter(([c]) => c === "float_hide")).toHaveLength(2);
    expect(invoke).not.toHaveBeenCalledWith("pipeline_pause");
  });
});

describe("context and glossary (SPEC-004)", () => {
  it("AC-004-07: context box with counter, placeholder and four presets", async () => {
    backend();
    render(ContextPanel);
    const box = screen.getByRole("textbox", { name: /Ngữ cảnh dịch/ });
    expect(box).toHaveAttribute("placeholder");
    for (const l of ["Phụ đề phim", "Game", "Tài liệu kỹ thuật / IT", "Thiết kế giao diện (UI/UX)"]) {
      expect(await screen.findByRole("button", { name: l })).toBeInTheDocument();
    }
    await fireEvent.click(screen.getByRole("button", { name: "Game" }));
    expect(box).toHaveValue("Chữ trong game.");
    expect(screen.getByTestId("context-count")).toHaveTextContent("15/500");
    await fireEvent.input(box, { target: { value: "ạ".repeat(501) } });
    expect(screen.getByTestId("context-count")).toHaveClass("over");
  });

  it("AC-004-08: typing saves after 500 ms debounce (backend re-translates)", async () => {
    backend();
    render(ContextPanel);
    vi.useFakeTimers();
    const box = screen.getByRole("textbox", { name: /Ngữ cảnh dịch/ });
    await fireEvent.input(box, { target: { value: "Màn hình A" } });
    await vi.advanceTimersByTimeAsync(300);
    await fireEvent.input(box, { target: { value: "Màn hình A của app kho" } });
    await vi.advanceTimersByTimeAsync(499);
    expect(invoke).not.toHaveBeenCalledWith("context_set", expect.anything());
    await vi.advanceTimersByTimeAsync(1);
    expect(invoke).toHaveBeenCalledWith("context_set", { text: "Màn hình A của app kho" });
    expect(invoke.mock.calls.filter(([c]) => c === "context_set")).toHaveLength(1);
  });

  it("AC-004-06: the glossary says when the active model ignores it", async () => {
    backend();
    render(GlossaryDialog, { onclose: () => {}, supported: false });
    expect(screen.getByTestId("glossary-unsupported")).toHaveTextContent("TranslateGemma");
  });

  it("AC-004-09: recent contexts can be picked again", async () => {
    backend();
    render(ContextPanel);
    await fireEvent.click(await screen.findByRole("button", { name: "Phim tình cảm" }));
    expect(screen.getByRole("textbox", { name: /Ngữ cảnh dịch/ })).toHaveValue("Phim tình cảm");
  });

  it("AC-004-11: glossary add, toggle, delete and CSV import report", async () => {
    let rows = [{ id: 1, source: "在庫", target: "tồn kho", note: "", enabled: true }];
    backend({
      glossary_list: () => rows,
      glossary_upsert: (a) => {
        const e = (a as { entry: (typeof rows)[0] }).entry;
        rows = e.id ? rows.map((r) => (r.id === e.id ? e : r)) : [...rows, { ...e, id: 2 }];
        return e;
      },
      glossary_delete: (a) => {
        rows = rows.filter((r) => r.id !== (a as { id: number }).id);
      },
      glossary_import_csv: () => ({ added: 1, updated: 0, errors: [[3, "cần ít nhất 2 cột"]] }),
    });
    render(GlossaryDialog, { onclose: () => {} });
    expect(await screen.findAllByTestId("glossary-row")).toHaveLength(1);

    await fireEvent.input(screen.getByLabelText("Thuật ngữ gốc"), { target: { value: "保存" } });
    await fireEvent.input(screen.getByLabelText("Bản dịch"), { target: { value: "Lưu" } });
    await fireEvent.click(screen.getByRole("button", { name: "Thêm" }));
    await waitFor(() => expect(screen.getAllByTestId("glossary-row")).toHaveLength(2));

    await fireEvent.click(screen.getByLabelText("Bật 在庫"));
    await waitFor(() => expect(rows[0].enabled).toBe(false));

    await fireEvent.click(screen.getByRole("button", { name: "Sửa 保存" }));
    expect(screen.getByLabelText("Bản dịch")).toHaveValue("Lưu");
    await fireEvent.input(screen.getByLabelText("Bản dịch"), { target: { value: "Lưu lại" } });
    await fireEvent.click(screen.getByRole("button", { name: "Lưu" }));
    await waitFor(() => expect(rows.find((r) => r.source === "保存")?.target).toBe("Lưu lại"));
    expect(screen.getAllByTestId("glossary-row")).toHaveLength(2);

    await fireEvent.click(screen.getByRole("button", { name: "Xoá 保存" }));
    await waitFor(() => expect(screen.getAllByTestId("glossary-row")).toHaveLength(1));

    const file = new File(["nguồn,đích\n在庫,tồn kho\nsai"], "g.csv", { type: "text/csv" });
    await fireEvent.change(screen.getByTestId("csv-input"), { target: { files: [file] } });
    expect(await screen.findByTestId("import-report")).toHaveTextContent("dòng 3");
  });
});

describe("SPEC-021 model loading + battery saver label", () => {
  it("AC-021-21: result card shows 'Đang nạp model dịch…' while the model loads and hides it on ready", async () => {
    await renderPage();
    await waitFor(() => expect(handlers[EVENTS.model]).toBeDefined());
    ocr(1, "今日はいい天気ですね");
    await screen.findByTestId("result-card");
    emit(EVENTS.model, { state: "loading" });
    expect(await screen.findByTestId("model-loading")).toHaveTextContent("Đang nạp model dịch…");
    expect(screen.queryByTestId("translation")).toBeNull();
    emit(EVENTS.model, { state: "ready" });
    await waitFor(() => expect(screen.queryByTestId("model-loading")).toBeNull());
    expect(screen.getByTestId("translation")).toBeInTheDocument();
  });

  it("AC-021-21: a result that already has text is never replaced by the loading line", async () => {
    render(ResultCard, {
      result: { ...RESULT, streaming: true, translation: "Hôm nay" },
      loadingModel: true,
    });
    expect(screen.queryByTestId("model-loading")).toBeNull();
    expect(screen.getByTestId("translation")).toHaveTextContent("Hôm nay");
  });

  it("AC-021-45: the translate page shows a 'Tiết kiệm pin' label only while battery saver is active", async () => {
    await renderPage({ power_status: () => ({ status: "battery", saver_active: true }) });
    expect(await screen.findByTestId("saver-badge")).toHaveTextContent("Tiết kiệm pin");
    emit("power://changed", { status: "ac", saver_active: false });
    await waitFor(() => expect(screen.queryByTestId("saver-badge")).toBeNull());
    emit("power://changed", { status: "battery", saver_active: true });
    expect(await screen.findByTestId("saver-badge")).toBeInTheDocument();
  });
});

describe("translate page toasts (SPEC-025)", () => {
  const ERR = { ...IDLE, status: "error", reason: "capture_failed", message: "Không chụp được màn hình." };

  it("AC-025-21: no_region shows a toast with 'Chọn vùng' and no start-error block", async () => {
    await renderPage({
      pipeline_start: () => {
        throw { reason: "no_region", message: "no valid region" };
      },
      region_select_start: () => undefined,
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("Chưa có vùng dịch hợp lệ. Hãy chọn vùng trước.");
    expect(screen.queryByTestId("start-error")).toBeNull();
    await fireEvent.click(within(t).getByRole("button", { name: "Chọn vùng" }));
    expect(invoke).toHaveBeenCalledWith("region_select_start");
  });

  it("AC-025-21: missing_* offers 'Tải model' which opens /models", async () => {
    await renderPage({
      pipeline_start: () => {
        throw { reason: "missing_ocr_model", message: "no OCR model installed" };
      },
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const t = await screen.findByRole("alert");
    await fireEvent.click(within(t).getByRole("button", { name: "Tải model" }));
    expect(goto).toHaveBeenCalledWith("/models");
  });

  it("AC-003-12: ocr_unreadable_ja shows the pack message with 'Mở cài đặt ngôn ngữ Windows' and 'Tải model'", async () => {
    await renderPage({
      pipeline_start: () => {
        throw { reason: "ocr_unreadable_ja", message: "no OCR engine can read Japanese" };
      },
      ocr_open_language_settings: () => undefined,
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("tiếng Nhật");
    await fireEvent.click(within(t).getByRole("button", { name: "Mở cài đặt ngôn ngữ Windows" }));
    expect(invoke).toHaveBeenCalledWith("ocr_open_language_settings");
  });

  it("AC-003-12: ocr_unreadable_en offers 'Tải model' which opens /models", async () => {
    await renderPage({
      pipeline_start: () => {
        throw { reason: "ocr_unreadable_en", message: "no OCR engine can read English" };
      },
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const t = await screen.findByRole("alert");
    await fireEvent.click(within(t).getByRole("button", { name: "Tải model" }));
    expect(goto).toHaveBeenCalledWith("/models");
  });

  it("AC-003-13: ocr_unreadable_vi has only the Windows settings button", async () => {
    await renderPage({
      pipeline_start: () => {
        throw { reason: "ocr_unreadable_vi", message: "no OCR engine can read Vietnamese" };
      },
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("PaddleOCR không đọc được dấu tiếng Việt");
    expect(within(t).getByRole("button", { name: "Mở cài đặt ngôn ngữ Windows" })).toBeInTheDocument();
    expect(within(t).queryByRole("button", { name: "Tải model" })).toBeNull();
  });

  it("AC-003-12: the three reasons are start refusals (no 'Dịch đã dừng' toast)", () => {
    for (const r of ["ocr_unreadable_ja", "ocr_unreadable_en", "ocr_unreadable_vi"]) {
      expect(START_REFUSAL_REASONS).toContain(r);
    }
  });

  it("AC-025-22: permission guide stays and one toast appears, however often Thử lại is used", async () => {
    await renderPage({ permission_status: () => "denied" });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const guide = await screen.findByTestId("permission-guide");
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("Chưa có quyền ghi màn hình — làm theo hướng dẫn trên trang Dịch");
    expect(within(t).queryByTestId("toast-action")).toBeNull();
    await fireEvent.click(within(guide).getByRole("button", { name: "Thử lại" }));
    await fireEvent.click(within(guide).getByRole("button", { name: "Thử lại" }));
    await waitFor(() => expect(screen.getByTestId("toast-count")).toHaveTextContent("×3"));
    expect(screen.getAllByTestId("toast")).toHaveLength(1);
    expect(screen.getByTestId("permission-guide")).toBeInTheDocument();
  });

  it("AC-025-23: a failed region action shows a toast instead of the action-error block", async () => {
    await renderPage({
      region_clear: () => {
        throw new Error("boom");
      },
    });
    await fireEvent.click(await screen.findByRole("button", { name: /Xoá vùng/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Không thực hiện được. Hãy thử lại.");
    expect(screen.getAllByRole("alert")).toHaveLength(1);
  });

  it("AC-001-28: 'Chỉnh vùng' on the region card opens the adjust overlay", async () => {
    await renderPage({ region_edit_start: () => undefined });
    const btn = screen.getByTestId("region-edit");
    expect(btn).toBeEnabled();
    await fireEvent.click(btn);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("region_edit_start"));
    // 'Chọn lại' still opens the all-monitor selector (no regression).
    await fireEvent.click(screen.getByRole("button", { name: /Chọn lại/ }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("region_select_start"));
  });

  it("AC-001-28: a failed 'Chỉnh vùng' (overlay could not open) shows the error toast", async () => {
    await renderPage({
      region_edit_start: () => {
        throw { code: "window", message: "boom" };
      },
    });
    await fireEvent.click(screen.getByTestId("region-edit"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Không thực hiện được. Hãy thử lại.");
  });

  it("AC-001-29: invalid region disables 'Chỉnh vùng' with the reconnect note; no region hides it", async () => {
    await renderPage({
      region_get: () => ({ region: REGION, status: "invalid", frame_visible: true, selecting: false }),
    });
    const btn = await screen.findByTestId("region-edit");
    expect(btn).toBeDisabled();
    expect(screen.getByTestId("region-edit-note")).toHaveTextContent(
      "Màn hình chứa vùng không còn kết nối — hãy chọn lại",
    );
  });

  it("AC-001-29: without a region there is no 'Chỉnh vùng' button", async () => {
    backend({ region_get: () => ({ region: null, status: "none", frame_visible: true, selecting: false }) });
    render(Page);
    await screen.findByText(/Chọn vùng dịch/);
    expect(screen.queryByTestId("region-edit")).toBeNull();
  });

  it("AC-025-24: entering the error state raises one toast with 'Bắt đầu lại'; staying there adds none", async () => {
    await renderPage();
    emit(EVENTS.state, ERR);
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("Không chụp được vùng dịch.");
    expect(within(t).getByRole("button", { name: "Bắt đầu lại" })).toBeInTheDocument();
    emit(EVENTS.state, { ...ERR, last_change_ms: 5 });
    emit(EVENTS.state, { ...ERR, last_change_ms: 9 });
    await new Promise((r) => setTimeout(r, 10));
    expect(screen.getAllByTestId("toast")).toHaveLength(1);
    expect(screen.queryByTestId("toast-count")).toBeNull();
  });

  it("AC-025-21: a refused start (core also enters `error`) shows only the refusal toast, no 'Dịch đã dừng'", async () => {
    await renderPage({
      pipeline_start: () => {
        // The core sets `error` with the preflight reason before returning the refusal.
        emit(EVENTS.state, {
          ...IDLE,
          status: "error",
          reason: "missing_translate_model",
          message: "no translation model installed",
        });
        throw { reason: "missing_translate_model", message: "no translation model installed" };
      },
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const t = await screen.findByRole("alert");
    expect(within(t).getByRole("button", { name: "Tải model" })).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.getAllByTestId("toast")).toHaveLength(1);
    expect(screen.queryByText(/Dịch đã dừng/)).toBeNull();
    expect(within(t).queryByRole("button", { name: "Bắt đầu lại" })).toBeNull();
  });

  it("AC-025-24: every start-refusal reason is kept out of the stopped-loop toast; loop failures are not", async () => {
    await renderPage();
    for (const reason of START_REFUSAL_REASONS) {
      emit(EVENTS.state, { ...IDLE, status: "error", reason, message: reason });
      await new Promise((r) => setTimeout(r, 5));
      emit(EVENTS.state, IDLE);
      await new Promise((r) => setTimeout(r, 5));
    }
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryAllByTestId("toast")).toHaveLength(0);
    emit(EVENTS.state, ERR);
    expect(await screen.findByRole("alert")).toHaveTextContent("Không chụp được vùng dịch.");
  });

  it("AC-025-24: coming back to the page while still in error raises no new toast", async () => {
    await renderPage();
    emit(EVENTS.state, ERR);
    await screen.findByRole("alert");
    cleanup(); // leave the page; the store keeps the error
    toast.reset();
    backend({ pipeline_state: () => ERR });
    render(Toaster);
    render(Page);
    await screen.findByTestId("toggle-translate");
    await waitFor(() => expect(handlers[EVENTS.done]).toBeDefined());
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryAllByTestId("toast")).toHaveLength(0);
  });
});

// ---- SPEC-005 §3.4 copy source / translation (AC-005-17..26, 29, 30) ----

const iconOf = (el: HTMLElement) => el.querySelector("svg")?.getAttribute("data-icon");
const done = (job: number, text: string) =>
  emit(EVENTS.done, { job_id: job, text, ms: 1, cached: false, suspicious: false, note: null });
const floatSrc = () => readFileSync(join(process.cwd(), "src/routes/float/+page.svelte"), "utf8");

async function renderFloat(over: Backend = {}) {
  backend(over);
  settings.set(SETTINGS as never);
  render(FloatPage);
  await waitFor(() => expect(handlers[EVENTS.done]).toBeDefined());
  await waitFor(() => expect(handlers["copy://feedback"]).toBeDefined());
}

describe("copy buttons on the result card (SPEC-005)", () => {
  it("AC-005-17: two buttons Chép gốc / Chép bản dịch with the copy icon and a 24 px hit area", () => {
    render(ResultCard, { result: RESULT });
    const src = screen.getByRole("button", { name: "Chép chữ gốc" });
    const tr = screen.getByRole("button", { name: "Chép bản dịch" });
    expect(src).toHaveTextContent("Chép gốc");
    expect(iconOf(src)).toBe("copy");
    expect(iconOf(tr)).toBe("copy");
    expect(screen.queryByRole("button", { name: /Sao chép/ })).toBeNull();
    const css = readFileSync(join(process.cwd(), "src/lib/components/ResultCard.svelte"), "utf8");
    expect(css).toMatch(/\.copy\s*\{[^}]*min-width:\s*24px;[^}]*min-height:\s*24px/);
  });

  it("AC-005-18: Chép gốc writes the exact source once; label 'Đã chép' for 1500 ms (±50) and same size", async () => {
    render(ResultCard, { result: { ...RESULT, original: "猫が\n好きです" } });
    vi.useFakeTimers();
    const src = screen.getByTestId("copy-source");
    await fireEvent.click(src);
    await vi.advanceTimersByTimeAsync(0);
    expect(clipboardWrite).toHaveBeenCalledTimes(1);
    expect(clipboardWrite).toHaveBeenCalledWith("猫が\n好きです");
    expect(within(src).getByTestId("label")).toHaveTextContent("Đã chép");
    expect(src.querySelector(".ghost")).toHaveTextContent("Chép gốc"); // keeps its size
    await vi.advanceTimersByTimeAsync(1450);
    expect(within(src).getByTestId("label")).toHaveTextContent("Đã chép");
    await vi.advanceTimersByTimeAsync(100);
    expect(within(src).getByTestId("label")).toHaveTextContent("Chép gốc");
  });

  it("AC-005-19: while streaming Chép gốc works and Chép bản dịch is disabled until done", async () => {
    await renderPage();
    ocr(1, "今日は");
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "Hôm" });
    const card = await screen.findByTestId("result-card");
    const tr = within(card).getByTestId("copy-translation");
    expect(tr).toBeDisabled();
    expect(tr).toHaveAttribute("title", "Đang dịch…");
    const src = within(card).getByTestId("copy-source");
    expect(src).toBeEnabled();
    await fireEvent.click(src);
    expect(clipboardWrite).toHaveBeenCalledWith("今日は");
    done(1, "Hôm nay");
    await waitFor(() => expect(within(card).getByTestId("copy-translation")).toBeEnabled());
  });

  it("AC-005-20: no result -> no card on the page and both float buttons are disabled and inert", async () => {
    await renderPage();
    expect(screen.queryByTestId("result-card")).toBeNull();
    cleanup();
    await renderFloat();
    const src = screen.getByTestId("float-copy-source");
    const tr = screen.getByTestId("float-copy-translation");
    expect(src).toBeDisabled();
    expect(tr).toBeDisabled();
    await fireEvent.click(src);
    await fireEvent.click(tr);
    expect(clipboardWrite).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).toBeNull();
    // hidden after keep_result_ms: disabled again
    pipeline.setKeepMs(500);
    vi.useFakeTimers();
    ocr(1, "字幕");
    done(1, "Phụ đề");
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByTestId("float-copy-translation")).toBeEnabled();
    ocr(2, "");
    await vi.advanceTimersByTimeAsync(600);
    expect(screen.getByTestId("float-copy-source")).toBeDisabled();
    expect(screen.getByTestId("float-copy-translation")).toBeDisabled();
  });

  it("AC-005-21: a fading result can still be copied (not an empty string)", async () => {
    render(ResultCard, { result: { ...RESULT, fading: true } });
    await fireEvent.click(screen.getByTestId("copy-source"));
    await fireEvent.click(screen.getByTestId("copy-translation"));
    expect(clipboardWrite).toHaveBeenNthCalledWith(1, RESULT.original);
    expect(clipboardWrite).toHaveBeenNthCalledWith(2, RESULT.translation);
    cleanup();
    await renderFloat();
    vi.useFakeTimers();
    ocr(1, "字幕");
    done(1, "Phụ đề");
    ocr(2, "");
    await vi.advanceTimersByTimeAsync(100);
    clipboardWrite.mockClear();
    await fireEvent.click(screen.getByTestId("float-copy-translation"));
    expect(clipboardWrite).toHaveBeenCalledWith("Phụ đề");
  });

  it("AC-005-22: float window has two copy icon buttons outside the drag region, even without the original", async () => {
    await renderFloat();
    settings.set({ ...SETTINGS, overlay: { ...SETTINGS.overlay, float_show_original: false } } as never);
    ocr(1, "こんにちは");
    done(1, "Xin chào");
    const src = await screen.findByRole("button", { name: "Chép chữ gốc" });
    const tr = screen.getByRole("button", { name: "Chép bản dịch" });
    expect(src).toHaveAttribute("title", "Chép chữ gốc");
    expect(tr).toHaveAttribute("title", "Chép bản dịch");
    expect(src).toBeEnabled();
    expect(screen.queryByTestId("float-original")).toBeNull();
    for (const b of [src, tr]) {
      expect(b.closest("[data-tauri-drag-region]")?.getAttribute("data-tauri-drag-region")).not.toBeNull();
      expect(b.hasAttribute("data-tauri-drag-region")).toBe(false);
      expect(b.querySelector("[data-tauri-drag-region]")).toBeNull();
    }
    const labels = [...screen.getByTestId("float").querySelectorAll(".bar button")].map((b) =>
      b.getAttribute("aria-label"),
    );
    // SPEC-039 AC-039-60: the freeze button sits between "Chép bản dịch" and the hide button.
    expect(labels).toEqual([
      "Chép chữ gốc",
      "Chép bản dịch",
      "Đóng băng bản dịch",
      "Ẩn cửa sổ nổi",
      "Đóng cửa sổ nổi",
    ]);
  });

  it("AC-005-23: float copy writes once, shows check + 'Đã chép chữ gốc' for 1500 ms (±50), no toast", async () => {
    await renderFloat();
    ocr(1, "こんにちは");
    done(1, "Xin chào");
    const src = await screen.findByTestId("float-copy-source");
    vi.useFakeTimers();
    await fireEvent.click(src);
    await vi.advanceTimersByTimeAsync(0);
    expect(clipboardWrite).toHaveBeenCalledTimes(1);
    expect(clipboardWrite).toHaveBeenCalledWith("こんにちは");
    expect(iconOf(src)).toBe("check");
    expect(screen.getByRole("status")).toHaveTextContent("Đã chép chữ gốc");
    await vi.advanceTimersByTimeAsync(1450);
    expect(screen.getByRole("status")).toHaveTextContent("Đã chép chữ gốc");
    await vi.advanceTimersByTimeAsync(100);
    expect(screen.queryByTestId("float-status")).toBeNull();
    expect(iconOf(src)).toBe("copy");
    await fireEvent.click(screen.getByTestId("float-copy-translation"));
    await vi.advanceTimersByTimeAsync(0);
    expect(clipboardWrite).toHaveBeenLastCalledWith("Xin chào");
    expect(screen.getByTestId("float-status")).toHaveTextContent("Đã chép bản dịch");
    expect(screen.queryByTestId("toast")).toBeNull();
  });

  it("AC-005-24: top bar is one non-wrapping row with grip, compact AI notice, 2 copy buttons, freeze, minimise, close", async () => {
    await renderFloat();
    const bar = screen.getByTestId("float").querySelector(".bar") as HTMLElement;
    const kids = [...bar.children].map((c) => c.className.toString());
    expect(kids.filter((k) => k.includes("icon"))).toHaveLength(5);
    expect(bar.querySelector(".grip")).not.toBeNull();
    expect(within(bar).getByTestId("ai-notice")).toHaveAttribute("title", aiNotice());
    const css = floatSrc();
    expect(css).toMatch(/\.bar\s*\{[^}]*flex-wrap:\s*nowrap/);
    expect(css).toMatch(/\.mid\s*\{[^}]*min-width:\s*0/);
    expect(css).toMatch(/\.icon\s*\{[^}]*min-width:\s*24px;[^}]*min-height:\s*24px/);
    expect(css).toMatch(/\.icon\s*\{[^}]*flex:\s*none/);
  });

  it("AC-005-25: a failed copy shows the error toast on the card, 'Không chép được' for 3000 ms in the float", async () => {
    clipboardWrite.mockRejectedValue("denied by OS");
    render(Toaster);
    render(ResultCard, { result: RESULT });
    await fireEvent.click(screen.getByTestId("copy-source"));
    const t = await screen.findByRole("alert");
    expect(t).toHaveTextContent("Không chép được vào clipboard.");
    expect(t.textContent).not.toContain(RESULT.original);
    expect(screen.getByTestId("copy-source")).toHaveTextContent("Chép gốc");
    expect(iconOf(screen.getByTestId("copy-source"))).toBe("copy");
    cleanup();
    toast.reset();
    await renderFloat();
    ocr(1, "こんにちは");
    done(1, "Xin chào");
    const src = await screen.findByTestId("float-copy-source");
    vi.useFakeTimers();
    await fireEvent.click(src);
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByRole("status")).toHaveTextContent("Không chép được");
    expect(screen.getByRole("status").textContent).not.toContain("こんにちは");
    expect(iconOf(src)).not.toBe("check");
    await vi.advanceTimersByTimeAsync(2950);
    expect(screen.getByRole("status")).toHaveTextContent("Không chép được");
    await vi.advanceTimersByTimeAsync(100);
    expect(screen.queryByTestId("float-status")).toBeNull();
    expect(screen.queryByTestId("toast")).toBeNull();
  });

  it("AC-005-26: every 'Gần đây' item has its own Chép gốc; the translation part still copies the translation", async () => {
    await renderPage();
    ocr(1, "文1");
    done(1, "câu 1");
    ocr(2, "文2");
    done(2, "câu 2");
    const hist = await screen.findByTestId("history");
    const srcBtns = within(hist).getAllByTestId("history-copy-source");
    expect(srcBtns).toHaveLength(2);
    await fireEvent.click(srcBtns[1]);
    expect(clipboardWrite).toHaveBeenLastCalledWith("文1");
    expect(srcBtns[1]).toHaveAttribute("aria-label", "Đã chép");
    expect(iconOf(srcBtns[1])).toBe("check");
    await fireEvent.click(within(hist).getAllByTestId("history-copy-translation")[0]);
    expect(clipboardWrite).toHaveBeenLastCalledWith("câu 2");
    expect(within(hist).getAllByRole("listitem")).toHaveLength(2); // no layout jump: same items, same buttons
  });

  it("AC-005-29 / AC-005-30: copy://feedback shows the fixed message in the float top bar", async () => {
    await renderFloat();
    vi.useFakeTimers();
    const expected: Record<string, string> = {
      copied_source: "Đã chép chữ gốc",
      copied_translation: "Đã chép bản dịch",
      nothing_source: "Chưa có chữ gốc để chép",
      nothing_translation: "Chưa có bản dịch để chép",
      not_done: "Bản dịch chưa xong",
      failed: "Không chép được",
    };
    for (const [outcome, text] of Object.entries(expected)) {
      emit("copy://feedback", { outcome });
      await vi.advanceTimersByTimeAsync(0);
      expect(screen.getByRole("status")).toHaveTextContent(text);
      await vi.advanceTimersByTimeAsync(3100);
      expect(screen.queryByTestId("float-status")).toBeNull();
    }
    expect(clipboardWrite).not.toHaveBeenCalled();
  });

  it("AC-005-28: the clipboard text never goes to console or emit-able payloads (only invoke args to clipboard_write_text)", async () => {
    const spy = vi.spyOn(console, "log");
    const secret = "秘密".repeat(5000);
    render(ResultCard, { result: { ...RESULT, original: secret } });
    await fireEvent.click(screen.getByTestId("copy-source"));
    expect(spy).not.toHaveBeenCalled();
    expect(invoke.mock.calls.every(([c]) => c !== "emit")).toBe(true);
    spy.mockRestore();
  });
});

// ---- SPEC-005 §3.5 streaming display (AC-005-31..35) ----

/** Counts DOM text updates of an element. */
function countUpdates(el: HTMLElement) {
  let n = 0;
  const mo = new MutationObserver((records) => (n += records.length));
  mo.observe(el, { childList: true, characterData: true, subtree: true });
  return {
    get count() {
      n += mo.takeRecords().length;
      return n;
    },
    stop: () => mo.disconnect(),
  };
}

describe("streaming display (SPEC-005)", () => {
  it("AC-005-31: the float shows the first chunk at once with a caret, replacing the model-loading text", async () => {
    await renderFloat();
    emit(EVENTS.model, { state: "loading" });
    ocr(1, "猫が好き");
    expect(await screen.findByTestId("float-model-loading")).toBeInTheDocument();
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "Tôi thích" });
    await waitFor(() => expect(screen.getByTestId("float-translation")).toHaveTextContent("Tôi thích"));
    expect(screen.getByTestId("float-caret")).toBeInTheDocument();
    expect(screen.queryByTestId("float-model-loading")).toBeNull();
    expect(floatSrc()).toMatch(/prefers-reduced-motion: reduce\)\s*\{\s*\.caret\s*\{\s*animation:\s*none/);
  });

  it("AC-005-32: 100 chunks in 1000 ms -> <= 21 DOM updates per surface, first at once, latest text each tick", async () => {
    await renderPage();
    render(FloatPage);
    ocr(1, "猫が好き");
    const card = await screen.findByTestId("translation");
    const flt = await screen.findByTestId("float-translation");
    vi.useFakeTimers();
    const a = countUpdates(card);
    const b = countUpdates(flt);
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "c1" });
    await vi.advanceTimersByTimeAsync(0);
    expect(card).toHaveTextContent("c1");
    expect(flt).toHaveTextContent("c1");
    expect(a.count).toBe(1);
    for (let i = 2; i <= 100; i++) {
      await vi.advanceTimersByTimeAsync(10);
      emit(EVENTS.chunk, { job_id: 1, text_so_far: `c${i}` });
      if (i % 5 === 0) {
        // On a 50 ms tick the newest chunk that arrived before it is shown, never an older one.
        await vi.advanceTimersByTimeAsync(0);
        const shown = Number(/c(\d+)/.exec(card.textContent ?? "")?.[1]);
        expect(shown).toBeLessThanOrEqual(i);
        expect(shown).toBeGreaterThanOrEqual(i - 5);
      }
    }
    await vi.advanceTimersByTimeAsync(60);
    expect(card).toHaveTextContent("c100");
    expect(flt).toHaveTextContent("c100");
    expect(a.count).toBeLessThanOrEqual(21);
    expect(b.count).toBeLessThanOrEqual(21);
    a.stop();
    b.stop();
  });

  it("AC-005-33: done replaces at once with the final text, drops late chunks and the caret; warning only after done", async () => {
    await renderPage();
    render(FloatPage);
    ocr(1, "猫が好き");
    await screen.findByTestId("translation");
    vi.useFakeTimers();
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "Tôi thích" });
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "Tôi thích mèo." }); // pending inside the 50 ms window
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByTestId("translation")).toHaveTextContent("Tôi thích");
    expect(screen.queryByTestId("suspicious")).toBeNull();
    emit(EVENTS.done, {
      job_id: 1,
      text: "Tôi thích mèo",
      ms: 5,
      cached: false,
      suspicious: true,
      note: null,
    });
    await vi.advanceTimersByTimeAsync(0); // far less than 50 ms
    expect(screen.getByTestId("translation").textContent?.trim()).toBe("Tôi thích mèo");
    expect(screen.getByTestId("float-translation").textContent?.trim()).toBe("Tôi thích mèo");
    expect(screen.queryByTestId("caret")).toBeNull();
    expect(screen.queryByTestId("float-caret")).toBeNull();
    expect(screen.getAllByTestId("suspicious").length).toBeGreaterThan(0);
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "muộn" });
    await vi.advanceTimersByTimeAsync(200);
    expect(screen.getByTestId("translation").textContent?.trim()).toBe("Tôi thích mèo");
  });

  it("AC-005-34: chunks of an older job are ignored on the card and the float", async () => {
    await renderPage();
    render(FloatPage);
    ocr(2, "新しい");
    await screen.findByTestId("float-translation");
    emit(EVENTS.chunk, { job_id: 2, text_so_far: "mới" });
    await waitFor(() => expect(screen.getByTestId("translation")).toHaveTextContent("mới"));
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "cũ" });
    await new Promise((r) => setTimeout(r, 80));
    expect(screen.getByTestId("translation")).toHaveTextContent("mới");
    expect(screen.getByTestId("float-translation")).toHaveTextContent("mới");
  });

  it("AC-005-35: a cached result arrives in one render with no caret and shows 'từ bộ nhớ đệm'", async () => {
    await renderPage();
    ocr(1, "猫");
    const card = await screen.findByTestId("translation");
    // One render: the text goes from empty straight to the final text (the caret span is just removed).
    const texts: string[] = [];
    const mo = new MutationObserver(() => texts.push(card.textContent?.trim() ?? ""));
    mo.observe(card, { childList: true, characterData: true, subtree: true });
    emit(EVENTS.done, { job_id: 1, text: "Mèo", ms: 3, cached: true, suspicious: false, note: null });
    await waitFor(() => expect(card).toHaveTextContent("Mèo"));
    mo.disconnect();
    expect([...new Set(texts)]).toEqual(["Mèo"]);
    expect(screen.queryByTestId("caret")).toBeNull();
    expect(screen.getByTestId("result-time")).toHaveTextContent("từ bộ nhớ đệm");
  });

  // ------------------------------------------------------------ SPEC-040

  it("AC-040-02: the Translate page has a Dịch / Chỉ đọc chữ radiogroup that saves once", async () => {
    let saved = { ...SETTINGS.translate };
    await renderPage({
      settings_update: (a) => {
        saved = { ...saved, ...(a as { patch: { translate: object } }).patch.translate };
        return { ...SETTINGS, translate: saved };
      },
    });
    const group = screen.getByRole("radiogroup", { name: "Dịch bất kỳ vùng nào trên màn hình" });
    const [translate, readOnly] = within(group).getAllByRole("radio");
    expect(translate).toHaveTextContent("Dịch");
    expect(readOnly).toHaveTextContent("Chỉ đọc chữ");
    expect(translate).toHaveAttribute("aria-checked", "true");
    expect(readOnly).toHaveAttribute("aria-checked", "false");
    await fireEvent.click(readOnly);
    await waitFor(() => expect(readOnly).toHaveAttribute("aria-checked", "true"));
    const updates = invoke.mock.calls.filter((c) => c[0] === "settings_update");
    expect(updates).toHaveLength(1);
    expect(updates[0][1]).toEqual({ patch: { translate: { ocr_only: true } } });
    // Choosing the current one again saves nothing.
    await fireEvent.click(readOnly);
    expect(invoke.mock.calls.filter((c) => c[0] === "settings_update")).toHaveLength(1);
    settings.set(SETTINGS as never);
  });

  it("AC-040-27: the pill says 'Đang theo dõi · chỉ đọc chữ' / 'Đang đọc chữ…', never 'Đang dịch…'", async () => {
    const st = (status: string) => ({ ...IDLE, status, running: true }) as never;
    const { rerender } = render(StatusPill, { state: st("watching"), ocrOnly: true });
    expect(screen.getByTestId("status-pill")).toHaveTextContent("Đang theo dõi · chỉ đọc chữ");
    await rerender({ state: st("ocr"), ocrOnly: true });
    expect(screen.getByTestId("status-pill")).toHaveTextContent("Đang đọc chữ…");
    // Even a stray `translating` is worded as reading.
    await rerender({ state: st("translating"), ocrOnly: true });
    expect(screen.getByTestId("status-pill")).toHaveTextContent("Đang đọc chữ…");
    expect(screen.getByTestId("status-pill")).not.toHaveTextContent("Đang dịch");
    // The translate mode keeps its words.
    await rerender({ state: st("translating"), ocrOnly: false });
    expect(screen.getByTestId("status-pill")).toHaveTextContent("Đang dịch…");
  });

  it("AC-040-44: no translation model → the error has a second action 'Dùng Chỉ đọc chữ' that saves once and starts once", async () => {
    let started = 0;
    await renderPage({
      pipeline_start: () => {
        if (!settings.value?.translate.ocr_only) {
          throw { reason: "missing_translate_model", message: "Chưa có model dịch." };
        }
        started += 1;
        return WATCHING;
      },
      settings_update: () => ({ ...SETTINGS, translate: { ...SETTINGS.translate, ocr_only: true } }),
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    const err = await screen.findByRole("alert");
    expect(within(err).getByRole("button", { name: "Tải model" })).toBeInTheDocument();
    const before = invoke.mock.calls.filter((c) => c[0] === "pipeline_start").length;
    await fireEvent.click(within(err).getByTestId("toast-action-secondary"));
    await waitFor(() => expect(started).toBe(1));
    expect(invoke.mock.calls.filter((c) => c[0] === "settings_update")).toHaveLength(1);
    expect(invoke.mock.calls.filter((c) => c[0] === "pipeline_start")).toHaveLength(before + 1);
    expect(invoke).toHaveBeenCalledWith("settings_update", { patch: { translate: { ocr_only: true } } });
    settings.set(SETTINGS as never);
  });

  it("AC-040-44: other refusals do not offer 'Dùng Chỉ đọc chữ'", async () => {
    await renderPage({
      pipeline_start: () => {
        throw { reason: "no_region", message: "Chưa có vùng." };
      },
    });
    await fireEvent.click(screen.getByTestId("toggle-translate"));
    await screen.findByRole("alert");
    expect(screen.queryByTestId("toast-action-secondary")).toBeNull();
  });
});
