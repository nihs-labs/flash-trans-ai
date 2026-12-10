import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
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
import Layout from "./+layout.svelte";
import { settings } from "$lib/settings.svelte";
import { createRawSnippet } from "svelte";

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
    region_get: () => ({ region: null, status: "none", frame_visible: true, selecting: false }),
    settings_get: () => SETTINGS,
    settings_diagnostics: () => ({ recovered: false, shortcut_issues: [] }),
    region_select_start: () => undefined,
    region_clear: () => ({ region: null, status: "none", frame_visible: true, selecting: false }),
    region_frame_visible: () => ({ region: REGION, status: "valid", frame_visible: false, selecting: false }),
  };
  invoke.mockImplementation(async (cmd: string, args?: unknown) => {
    const fn = over[cmd] ?? base[cmd];
    if (!fn) throw new Error(`unexpected ${cmd}`);
    return fn(args);
  });
}

async function renderHome(over: Backend = {}) {
  backend(over);
  settings.set(SETTINGS as never);
  render(Page);
  await screen.findByRole("heading", { level: 1 });
}

beforeEach(() => {
  invoke.mockReset();
});

describe("main page", () => {
  it("AC-000-13: shows version (sidebar) and the three languages from app_info", async () => {
    backend();
    render(Layout, { children: createRawSnippet(() => ({ render: () => "<p>child</p>" })) });
    await waitFor(() => expect(screen.getByTestId("app-version")).toHaveTextContent("Phiên bản 1.2.3"));

    await renderHome();
    expect(await screen.findByTestId("languages")).toHaveTextContent("Tiếng Việt · English · 日本語");
  });

  it("AC-000-14: shows an error message when app_info fails", async () => {
    backend({
      app_info: () => {
        throw new Error("ipc down");
      },
    });
    render(Page);
    expect(await screen.findByRole("alert")).toHaveTextContent("ipc down");
  });

  it("AC-011-04: hero illustration, CTA with shortcut hint and model status cards", async () => {
    await renderHome({
      models_list: () => [
        {
          id: "o",
          kind: "ocr",
          name: "PaddleOCR — Nhật / Anh",
          active: true,
          state: { status: "installed" },
        },
      ],
    });

    expect(screen.getByTestId("hero-illustration")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Chọn vùng dịch/ })).toBeInTheDocument();
    expect(await screen.findByTestId("shortcut-hint")).toHaveTextContent("⌘⇧E");
    const cards = await screen.findAllByTestId("status-card");
    await waitFor(() => expect(cards[0]).toHaveTextContent("PaddleOCR — Nhật / Anh"));
    expect(cards[1]).toHaveTextContent("Chưa có");
    expect(within(cards[1]).getByRole("link", { name: /Tải model/ })).toHaveAttribute("href", "/models");
  });

  it("AC-001-05: the CTA starts region selection", async () => {
    await renderHome();
    await fireEvent.click(screen.getByRole("button", { name: /Chọn vùng dịch/ }));
    expect(invoke).toHaveBeenCalledWith("region_select_start");
  });

  it("AC-001-15: shortcut hint follows the OS (Windows)", async () => {
    await renderHome({
      app_info: () => ({
        name: "FlashTransAI",
        version: "1",
        languages: ["vi"],
        os: "windows",
        cpu_cores: 4,
      }),
    });
    expect(await screen.findByTestId("shortcut-hint")).toHaveTextContent("CtrlShiftE");
  });

  it("AC-001-14: region card shows size, monitor and actions", async () => {
    await renderHome({
      region_get: () => ({ region: REGION, status: "valid", frame_visible: true, selecting: false }),
    });
    const card = await screen.findByTestId("region-card");
    expect(card).toHaveTextContent("1120 × 120 px");
    expect(card).toHaveTextContent("Màn hình chính · 2×");
    for (const name of [/Chọn lại/, /Ẩn khung/, /Xoá vùng/]) {
      expect(within(card).getByRole("button", { name })).toBeInTheDocument();
    }
    await fireEvent.click(within(card).getByRole("button", { name: /Ẩn khung/ }));
    expect(invoke).toHaveBeenCalledWith("region_frame_visible", { visible: false });
    expect(await within(card).findByRole("button", { name: /Hiện khung/ })).toBeInTheDocument();
    // AC-011-12: same button element, label swapped in place (no size jump).
    const frameBtn = within(card).getByTestId("frame-toggle");
    expect(within(frameBtn).getByTestId("label")).toHaveTextContent("Hiện khung");
    expect(frameBtn.querySelector(".ghost")).toHaveTextContent("Ẩn khung");
  });

  it("AC-001-12: clearing the region returns to the empty state", async () => {
    await renderHome({
      region_get: () => ({ region: REGION, status: "valid", frame_visible: true, selecting: false }),
    });
    await fireEvent.click(await screen.findByRole("button", { name: /Xoá vùng/ }));
    expect(invoke).toHaveBeenCalledWith("region_clear");
    expect(await screen.findByRole("button", { name: /Chọn vùng dịch/ })).toBeInTheDocument();
    expect(screen.queryByTestId("region-card")).toBeNull();
  });

  it("AC-001-07: a region://changed event updates the page", async () => {
    await renderHome();
    await waitFor(() => expect(handlers["region://changed"]).toBeDefined());
    handlers["region://changed"]({
      payload: { region: REGION, status: "valid", frame_visible: true, selecting: false },
    });
    expect(await screen.findByTestId("region-card")).toBeInTheDocument();
  });

  it("AC-001-10: invalid saved region asks to reselect", async () => {
    await renderHome({
      region_get: () => ({ region: REGION, status: "invalid", frame_visible: true, selecting: false }),
    });
    expect(await screen.findByTestId("region-invalid")).toHaveTextContent("không còn kết nối — hãy chọn lại");
  });

  it("AC-001-13: shows a warning when the shortcut could not be registered", async () => {
    await renderHome({
      settings_diagnostics: () => ({
        recovered: false,
        shortcut_issues: [{ action: "select_region", accelerator: "CmdOrCtrl+Shift+E", error: "taken" }],
      }),
    });
    expect(await screen.findByTestId("shortcut-issue")).toHaveTextContent("đang bị ứng dụng khác dùng");
    expect(screen.getByRole("button", { name: /Chọn vùng dịch/ })).toBeEnabled();
  });

  it("AC-008-20: no warning on the Translate page for the toggle_frame / clear_region keys", async () => {
    await renderHome({
      settings_diagnostics: () => ({
        recovered: false,
        shortcut_issues: [
          { action: "toggle_frame", accelerator: "CmdOrCtrl+Shift+H", error: "taken" },
          { action: "clear_region", accelerator: "Alt+Shift+X", error: "taken" },
        ],
      }),
    });
    await screen.findByRole("button", { name: /Chọn vùng dịch/ });
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByTestId("shortcut-issue")).toBeNull();
  });
});

describe("context box on request (SPEC-038 AC-038-93)", () => {
  const ctx: Backend = {
    context_get: () => ({ text: "", recent: [] }),
    context_presets: () => [],
    context_support: () => ({ supported: true, reason: null }),
  };

  it("AC-038-93: without a region, a request Rust is holding shows the context box and focuses it", async () => {
    await renderHome({ ...ctx, context_take_focus_request: () => true });
    await waitFor(() => expect(screen.getByTestId("context-panel")).toBeInTheDocument());
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("textbox")));
    expect((document.activeElement as HTMLElement).id).toBe("ctx-input");
  });

  it("AC-038-93: the event does the same on a page that is already open", async () => {
    await renderHome({ ...ctx, context_take_focus_request: () => false });
    expect(screen.queryByTestId("context-panel")).toBeNull();
    await waitFor(() => expect(handlers["context://focus-panel"]).toBeDefined());
    handlers["context://focus-panel"]({ payload: null });
    await waitFor(() => expect(screen.getByTestId("context-panel")).toBeInTheDocument());
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("textbox")));
  });

  it("AC-038-93: with no request the layout is unchanged (no context box without a region)", async () => {
    await renderHome({ ...ctx, context_take_focus_request: () => false });
    expect(screen.queryByTestId("context-panel")).toBeNull();
  });
});
