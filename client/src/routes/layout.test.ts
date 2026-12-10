import { render, screen, waitFor } from "@testing-library/svelte";
import { createRawSnippet } from "svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "$lib/settings.svelte";
import type { UpdateView } from "$lib/update.svelte";

const invoke = vi.fn();
const goto = vi.fn();
const nav = vi.hoisted(() => ({ path: "/" }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
const listeners = vi.hoisted(() => ({}) as Record<string, (e: { payload: unknown }) => void>);
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    listeners[name] = cb;
    return Promise.resolve(() => {});
  },
}));
vi.mock("$app/navigation", () => ({ goto: (...a: unknown[]) => goto(...a) }));
vi.mock("$app/state", () => ({
  page: {
    get url() {
      return new URL(`http://localhost${nav.path}`);
    },
  },
}));

import Layout from "./+layout.svelte";
import { settings } from "$lib/settings.svelte";
import { permissionGuide } from "$lib/pipeline.svelte";
import { update } from "$lib/update.svelte";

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
  onboarding: { completed: false },
  history: { enabled: false, retention_days: 90 },
  background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
  data: { auto_update: true },
  dictionary: { meaning_lang: "auto" },
};

function view(status: UpdateView["status"]): UpdateView {
  return {
    current: "1.0.0",
    status,
    latest: status === "required" ? "2.0.0" : null,
    min_supported: status === "required" ? "2.0.0" : null,
    message: null,
    release_notes: null,
    dismissed: false,
    just_updated_from: null,
    last_checked_ok_at: null,
    server_unreachable: false,
    download_url: null,
  };
}

let s: Settings;
let u: UpdateView;

function setup(completed: boolean, status: UpdateView["status"], path = "/") {
  nav.path = path;
  s = { ...structuredClone(SETTINGS), onboarding: { completed } };
  u = view(status);
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "settings_get") return s;
    if (cmd === "update_status") return u;
    if (cmd === "app_info")
      return { name: "FlashTransAI", version: "1.0.0", languages: [], os: "macos", cpu_cores: 8 };
    return undefined;
  });
  settings.set(s);
  update.view = u;
}

const children = createRawSnippet(() => ({ render: () => "<p>content</p>" }));

beforeEach(() => {
  invoke.mockReset();
  goto.mockReset();
});

describe("Layout → onboarding redirect (SPEC-010)", () => {
  it("AC-010-01: a new user is sent to the guide on start", async () => {
    setup(false, "up_to_date");
    render(Layout, { children });
    await waitFor(() => expect(goto).toHaveBeenCalledWith("/welcome", { replaceState: true }));
  });

  it("AC-010-01: the guide renders without the sidebar", async () => {
    setup(false, "up_to_date", "/welcome");
    render(Layout, { children });
    expect(await screen.findByTestId("welcome-shell")).toBeInTheDocument();
    expect(screen.queryByTestId("app-shell")).toBeNull();
    await new Promise((r) => setTimeout(r, 10));
    expect(goto).not.toHaveBeenCalled();
  });

  it("AC-010-07: a completed guide is not shown again", async () => {
    setup(true, "up_to_date");
    render(Layout, { children });
    expect(await screen.findByTestId("app-shell")).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 10));
    expect(goto).not.toHaveBeenCalled();
  });

  it("AC-010-08: a forced update is shown first; the guide waits until it is resolved", async () => {
    setup(false, "required");
    render(Layout, { children });
    expect(await screen.findByTestId("update-gate")).toBeInTheDocument();
    await new Promise((r) => setTimeout(r, 10));
    expect(goto).not.toHaveBeenCalled();

    update.view = view("up_to_date");
    await waitFor(() => expect(goto).toHaveBeenCalledWith("/welcome", { replaceState: true }));
  });

  it("AC-010-01: the guide is opened once; leaving it through a link is not bounced back", async () => {
    setup(false, "up_to_date");
    render(Layout, { children });
    await waitFor(() => expect(goto).toHaveBeenCalledTimes(1));
    nav.path = "/models";
    settings.set({ ...s }); // re-run the effect on a later route
    await new Promise((r) => setTimeout(r, 10));
    expect(goto).toHaveBeenCalledTimes(1);
  });

  it("AC-020-04: the tray's 'Cài đặt…' switches the main window to /settings", async () => {
    setup(true, "up_to_date");
    render(Layout, { children });
    await screen.findByTestId("app-shell");
    await waitFor(() => expect(listeners["tray://navigate"]).toBeTypeOf("function"));
    listeners["tray://navigate"]({ payload: "/settings" });
    expect(goto).toHaveBeenCalledWith("/settings");
    goto.mockReset();
    listeners["tray://navigate"]({ payload: "https://evil.example" }); // only app routes
    expect(goto).not.toHaveBeenCalled();
  });
});

describe("Layout → permission guide (SPEC-002)", () => {
  it("AC-002-22: the layout turns permission://required into a guide request on any page", async () => {
    setup(true, "up_to_date", "/settings");
    render(Layout, { children });
    await screen.findByTestId("app-shell");
    await waitFor(() => expect(listeners["permission://required"]).toBeTypeOf("function"));
    expect(permissionGuide.required).toBe(false);
    listeners["permission://required"]({ payload: null });
    expect(permissionGuide.required).toBe(true);
    permissionGuide.consume();
  });
});

describe("Layout → toaster (SPEC-025)", () => {
  it("AC-025-15: the main window routes mount the toaster once", async () => {
    for (const path of ["/", "/models", "/settings", "/welcome"]) {
      setup(true, "up_to_date", path);
      const r = render(Layout, { children });
      await screen.findByText("content");
      expect(screen.getAllByTestId("toaster")).toHaveLength(1);
      r.unmount();
    }
  });

  it("AC-025-15: selector / frame / toolbar / float / overlay routes have no toaster", async () => {
    for (const path of ["/selector", "/selector/2", "/frame", "/toolbar", "/float", "/overlay"]) {
      setup(true, "up_to_date", path);
      const r = render(Layout, { children });
      await screen.findByText("content");
      expect(screen.queryByTestId("toaster")).toBeNull();
      r.unmount();
    }
  });
});
