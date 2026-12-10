import { cleanup, fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: () => Promise.resolve(() => {}),
}));

import Page from "./+page.svelte";
import { settings, type Settings } from "$lib/settings.svelte";

const DEFAULTS: Settings = {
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

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string, args?: { patch?: { translate?: object } }) => {
    switch (cmd) {
      case "settings_get":
        return DEFAULTS;
      case "settings_update":
        return { ...DEFAULTS, translate: { ...DEFAULTS.translate, ...args?.patch?.translate } };
      case "settings_diagnostics":
        return { recovered: false, shortcut_issues: [] };
      case "tcache_stats":
        return { enabled: true, state: "ok", bytes: 3.2 * 1024 * 1024, limit_bytes: 20 * 1024 * 1024 };
      default:
        throw new Error(cmd);
    }
  });
});
afterEach(cleanup);

describe("SPEC-037 Cài đặt: nhóm Riêng tư", () => {
  it("AC-037-54: the Riêng tư card holds the switch, the usage line and the clear button", async () => {
    settings.set(structuredClone(DEFAULTS));
    render(Page);
    const card = await screen.findByTestId("privacy-settings");
    expect(within(card).getByRole("heading", { name: "Riêng tư" })).toBeTruthy();
    expect(within(card).getByText("Nhớ bản dịch trên máy này", { selector: ".t" })).toBeTruthy();
    expect((await within(card).findByTestId("tcache-usage")).textContent).toBe("Đang dùng 3,2 MB / 20 MB");
    expect(within(card).getByRole("button", { name: "Xoá bộ nhớ dịch" })).toBeTruthy();
  });

  it("AC-037-50: the switch is on by default and turning it off saves translate.disk_cache", async () => {
    settings.set(structuredClone(DEFAULTS));
    render(Page);
    const card = await screen.findByTestId("privacy-settings");
    expect(within(card).getByRole("button", { name: "Bật", pressed: true })).toBeTruthy();
    await fireEvent.click(within(card).getByRole("button", { name: "Tắt" }));
    const patches = invoke.mock.calls.filter((c) => c[0] === "settings_update").map((c) => c[1].patch);
    expect(patches).toContainEqual({ translate: { disk_cache: false } });
  });
});
