import { cleanup, render, screen, waitFor, within } from "@testing-library/svelte";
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

import SettingsPage from "../../routes/settings/+page.svelte";
import DevSection from "./DevSection.svelte";
import { dev, DEV_DEFAULTS } from "./dev.svelte";
import { settings, type Settings } from "$lib/settings.svelte";

const SETTINGS: Settings = {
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
} as unknown as Settings;

let devBackend: (args: unknown) => unknown;

function backend() {
  invoke.mockImplementation(async (cmd: string, args: unknown) => {
    switch (cmd) {
      case "dev_settings_get":
        return { ...DEV_DEFAULTS };
      case "dev_settings_set":
        return devBackend(args);
      case "settings_get":
        return SETTINGS;
      case "settings_diagnostics":
        return { recovered: false, shortcut_issues: [] };
      case "app_info":
        return {
          name: "FlashTransAI",
          version: "1",
          languages: ["vi", "en", "ja"],
          os: "macos",
          cpu_cores: 8,
        };
      default:
        throw new Error(cmd);
    }
  });
}

const calls = (cmd: string) => invoke.mock.calls.filter(([c]) => c === cmd);

beforeEach(() => {
  invoke.mockReset();
  vi.unstubAllGlobals();
  devBackend = (a) => (a as { settings: unknown }).settings;
  dev.settings = { ...DEV_DEFAULTS };
  dev.error = null;
  backend();
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("Develop group (SPEC-043)", () => {
  it("AC-043-01: with the dev flag on, Settings ends with a Develop card", async () => {
    vi.stubGlobal("__FLASHTRANS_DEV_TOOLS__", true);
    settings.set(structuredClone(SETTINGS));
    render(SettingsPage);
    const group = await screen.findByTestId("dev-section");
    expect(within(group).getByRole("heading", { name: "Develop" })).toBeInTheDocument();
    const sections = Array.from(document.querySelectorAll("section"));
    expect(sections[sections.length - 1]).toBe(group);
  });

  it("AC-043-02: with the dev flag off there is no Develop group, no (dev) text and no dev command", async () => {
    vi.stubGlobal("__FLASHTRANS_DEV_TOOLS__", false);
    settings.set(structuredClone(SETTINGS));
    render(SettingsPage);
    await screen.findByRole("heading", { name: "Cài đặt" });
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.queryByTestId("dev-section")).toBeNull();
    expect(document.body.textContent).not.toContain("Develop");
    expect(document.body.textContent).not.toContain("(dev)");
    expect(calls("dev_settings_get")).toHaveLength(0);
    expect(calls("dev_settings_set")).toHaveLength(0);
  });

  it("AC-043-27: a failed save shows a generic alert and keeps the old value", async () => {
    devBackend = () => {
      throw { code: "dev_settings_io", raw: "EACCES /secret/path" };
    };
    render(DevSection);
    await waitFor(() => expect(calls("dev_settings_get")).toHaveLength(1));
    await dev.save({});
    expect(await screen.findByRole("alert")).toHaveTextContent("Không lưu được cài đặt Develop");
    expect(document.body.textContent).not.toContain("EACCES");
    expect(document.body.textContent).not.toContain("dev_settings_io");
  });
});

describe("SPEC-055: the Develop menu has no license or plan switch", () => {
  it("AC-055-14: no license check toggle, no simulated plan dropdown, no controls at all", async () => {
    render(DevSection);
    const group = await screen.findByTestId("dev-section");
    expect(within(group).queryAllByRole("checkbox")).toHaveLength(0);
    expect(within(group).queryAllByRole("combobox")).toHaveLength(0);
    const text = (group.textContent ?? "").toLowerCase();
    for (const word of ["license", "giả lập", "pro", "business", "free"]) {
      expect(text, word).not.toContain(word);
    }
    expect(dev.settings).toEqual({});
  });
});
