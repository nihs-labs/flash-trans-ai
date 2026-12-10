import { render, screen, waitFor } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));
vi.mock("$app/state", () => ({ page: { url: new URL("http://localhost/") } }));

import Page from "./+page.svelte";
import { settings } from "$lib/settings.svelte";
import { unavailableMessage } from "$lib/sandbox";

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
    pinned_regions: true,
  },
  performance: { cpu_threads: 0, battery_saver: "auto", unload_after_min: 10, compute_device: "auto" },
  appearance: { theme: "system", frame_color: "" },
  onboarding: { completed: true },
  history: { enabled: false, retention_days: 90 },
  background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
  data: { auto_update: true },
  dictionary: { meaning_lang: "auto" },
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

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case "app_info":
        return {
          name: "FlashTransAI",
          version: "1",
          languages: ["vi", "en", "ja"],
          os: "macos",
          cpu_cores: 8,
        };
      case "models_list":
        return [];
      case "region_get":
        return { region: REGION, status: "valid", frame_visible: true, selecting: false };
      case "settings_get":
        return SETTINGS;
      case "settings_diagnostics":
        return { recovered: false, shortcut_issues: [] };
      default:
        throw new Error(`unexpected ${cmd}`);
    }
  });
});

describe("SPEC-027 AC-027-14 on the main page", () => {
  it("AC-027-14: a sandbox error says why and links to Settings › Bảo mật", async () => {
    settings.set(SETTINGS as never);
    render(Page);
    await screen.findByRole("heading", { level: 1 });
    await waitFor(() => expect(handlers["pipeline://state"]).toBeDefined());
    const message = unavailableMessage({
      detail: "macOS has no sandbox-exec",
      detail_code: "macos_no_sandbox_exec",
    });
    handlers["pipeline://state"]({
      payload: { status: "error", reason: "sandbox_unavailable", message, last_change_ms: 1, running: false },
    });
    const link = await screen.findByTestId("sandbox-details");
    expect(link).toHaveTextContent("Xem chi tiết");
    expect(link.getAttribute("href")).toBe("/settings#security");
    expect(message).toBe(
      "Không thể chạy model dịch ở chế độ cô lập: macOS không có sandbox-exec. Bản dịch tạm tắt để bảo vệ dữ liệu.",
    );
  });

  it("AC-027-14: no such link for other errors", async () => {
    settings.set(SETTINGS as never);
    render(Page);
    await screen.findByRole("heading", { level: 1 });
    await waitFor(() => expect(handlers["pipeline://state"]).toBeDefined());
    handlers["pipeline://state"]({
      payload: {
        status: "error",
        reason: "translator_crashed",
        message: "x",
        last_change_ms: 1,
        running: false,
      },
    });
    await screen.findByTestId("restart");
    expect(screen.queryByTestId("sandbox-details")).toBeNull();
  });
});
