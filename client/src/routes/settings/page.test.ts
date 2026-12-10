import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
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

import Page from "./+page.svelte";
import ThemeSwitch from "$lib/components/ThemeSwitch.svelte";
import { distribution } from "$lib/distribution.svelte";
import { settings, type Settings } from "$lib/settings.svelte";
import { acceleratorFromEvent, formatAccelerator } from "$lib/shortcut-format";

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

type Patch = Record<string, Record<string, unknown>>;
function merge(base: Settings, patch: Patch): Settings {
  const out = structuredClone(base) as unknown as Record<string, Record<string, unknown>>;
  for (const [k, v] of Object.entries(patch)) out[k] = { ...out[k], ...v };
  return out as unknown as Settings;
}

let current: Settings;
let updateImpl: (patch: Patch) => Settings;

function backend(
  opts: {
    recovered?: boolean;
    os?: string;
    cores?: number;
    overlayExcluded?: boolean;
    tray?: boolean;
    autostart?: boolean;
    autostartFails?: boolean;
    distribution?: "store" | "direct";
    power?: { status: string; saver_active: boolean };
    issues?: { action: string; accelerator: string; error: string }[];
  } = {},
) {
  let autostart = opts.autostart ?? false;
  current = structuredClone(DEFAULTS);
  updateImpl = (patch) => (current = merge(current, patch));
  invoke.mockImplementation(async (cmd: string, args?: { patch?: Patch }) => {
    switch (cmd) {
      case "settings_get":
        return current;
      case "settings_update":
        return updateImpl(args!.patch!);
      case "settings_reset":
        return (current = structuredClone(DEFAULTS));
      case "settings_diagnostics":
        return { recovered: opts.recovered ?? false, shortcut_issues: opts.issues ?? [] };
      case "settings_suspend_shortcuts":
        return undefined;
      case "background_status":
        return {
          tray_available: opts.tray ?? true,
          platform: opts.os ?? "macos",
          launch_at_login: autostart,
        };
      case "background_set_launch_at_login":
        if (opts.autostartFails) throw "denied";
        autostart = (args as unknown as { enabled: boolean }).enabled;
        return autostart;
      case "power_status":
        if (!opts.power) throw new Error(cmd);
        return opts.power;
      case "overlay_capture_support":
        if (opts.overlayExcluded === undefined) throw new Error(cmd);
        return { excluded: opts.overlayExcluded };
      case "app_distribution":
        return opts.distribution ?? "direct";
      case "app_info":
        return {
          name: "FlashTransAI",
          version: "1",
          languages: ["vi", "en", "ja"],
          os: opts.os ?? "macos",
          cpu_cores: opts.cores ?? 8,
        };
      default:
        throw new Error(cmd);
    }
  });
}

async function renderSettings(opts = {}) {
  backend(opts);
  settings.set(structuredClone(DEFAULTS));
  render(Page);
  await screen.findByRole("heading", { name: "Cài đặt" });
}

const updates = () => invoke.mock.calls.filter((c) => c[0] === "settings_update").map((c) => c[1].patch);

beforeEach(() => {
  invoke.mockReset();
  distribution.reset();
});
afterEach(() => {
  vi.useRealTimers();
});

describe("Cài đặt", () => {
  it("AC-010-07: Settings has 'Xem lại hướng dẫn' opening the guide without resetting it", async () => {
    await renderSettings();
    const link = screen.getByTestId("replay-onboarding");
    expect(link).toHaveTextContent("Xem lại hướng dẫn");
    expect(link.getAttribute("href")).toBe("/welcome");
    expect(updates()).toEqual([]);
  });

  it("AC-008-06: controls show values with units and save automatically", async () => {
    await renderSettings();
    expect(screen.getByText("300 ms")).toBeInTheDocument();
    expect(screen.getByText("3 lần/giây")).toBeInTheDocument();
    expect(screen.getByText("1,5 giây")).toBeInTheDocument();
    expect(screen.getAllByText("100 %").length + screen.getAllByText("85 %").length).toBe(2);
    expect(screen.getByText("Tự động", { selector: "output" })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole("button", { name: "Cao" }));
    expect(updates()).toContainEqual({ realtime: { sensitivity: "high" } });
    expect(await screen.findByTestId("saved")).toHaveTextContent("Đã lưu");
  });

  it("AC-008-06: slider saves on release and debounces while dragging (NFR-008-02)", async () => {
    vi.useFakeTimers();
    await renderSettings();
    const slider = screen.getByRole("slider", { name: "Độ trễ trước khi dịch" });
    for (const v of [350, 400, 450, 500]) await fireEvent.input(slider, { target: { value: String(v) } });
    expect(screen.getByText("500 ms")).toBeInTheDocument();
    expect(updates()).toEqual([]);
    await vi.advanceTimersByTimeAsync(300);
    expect(updates()).toEqual([{ realtime: { debounce_ms: 500 } }]);

    await fireEvent.input(slider, { target: { value: "800" } });
    await fireEvent.change(slider);
    expect(updates()).toEqual([{ realtime: { debounce_ms: 500 } }, { realtime: { debounce_ms: 800 } }]);
  });

  it("AC-008-04: shows a notice when corrupt settings were reset", async () => {
    await renderSettings({ recovered: true });
    expect(await screen.findByTestId("settings-recovered")).toHaveTextContent(
      "Cài đặt bị lỗi, đã khôi phục mặc định",
    );
  });

  it("AC-008-07: target equal to an explicit source is refused", async () => {
    await renderSettings();
    await fireEvent.change(screen.getByRole("combobox", { name: "Ngôn ngữ nguồn" }), {
      target: { value: "en" },
    });
    await waitFor(() => expect(updates()).toContainEqual({ translate: { source: "en" } }));
    await fireEvent.change(screen.getByRole("combobox", { name: "Ngôn ngữ đích" }), {
      target: { value: "en" },
    });
    expect(await screen.findByRole("alert")).toHaveTextContent("Ngôn ngữ đích phải khác ngôn ngữ nguồn");
    expect(updates()).not.toContainEqual({ translate: { target: "en" } });
  });

  it("AC-008-08: records a new shortcut; invalid or taken keeps the old one", async () => {
    await renderSettings();
    const rec = screen.getByRole("button", { name: "Phím tắt chọn vùng dịch" });

    await fireEvent.click(rec);
    await fireEvent.keyDown(window, { code: "KeyR" });
    expect(await screen.findByRole("alert")).toHaveTextContent("Cần ít nhất một phím bổ trợ");

    await fireEvent.keyDown(window, { code: "KeyR", altKey: true, shiftKey: true });
    await waitFor(() => expect(updates()).toContainEqual({ shortcuts: { select_region: "Alt+Shift+R" } }));
    expect(await within(rec).findByText("⌥")).toBeInTheDocument();

    updateImpl = () => {
      throw {
        code: "shortcut_taken",
        params: { key: "shortcuts.select_region", accelerator: "CmdOrCtrl+Shift+E" },
      };
    };
    await fireEvent.click(rec);
    await fireEvent.keyDown(window, { code: "KeyK", metaKey: true });
    expect(await screen.findByRole("alert")).toHaveTextContent("đang bị app khác dùng");
    expect(current.shortcuts.select_region).toBe("Alt+Shift+R");
  });

  it("AC-008-08: global shortcuts are suspended while recording", async () => {
    await renderSettings();
    invoke.mockClear();
    backend();
    await fireEvent.click(screen.getByRole("button", { name: "Phím tắt chọn vùng dịch" }));
    expect(invoke).toHaveBeenCalledWith("settings_suspend_shortcuts", { suspend: true });
    await fireEvent.keyDown(window, { code: "Escape" });
    expect(invoke).toHaveBeenCalledWith("settings_suspend_shortcuts", { suspend: false });
  });

  it("AC-008-08: Esc cancels recording", async () => {
    await renderSettings();
    const rec = screen.getByRole("button", { name: "Phím tắt chọn vùng dịch" });
    await fireEvent.click(rec);
    expect(rec).toHaveTextContent("Nhấn tổ hợp phím");
    await fireEvent.keyDown(window, { code: "Escape" });
    expect(rec).toHaveTextContent("Bấm để đổi");
    expect(updates()).toEqual([]);
  });

  it("AC-008-17: new rows show keys per OS and 'Chưa gán' for an empty value", async () => {
    await renderSettings({ os: "windows" });
    expect(screen.getByRole("button", { name: "Phím tắt ẩn / hiện khung vùng dịch" })).toHaveTextContent(
      "CtrlShiftH",
    );
    expect(screen.getByRole("button", { name: "Phím tắt xoá vùng dịch" })).toHaveTextContent("Chưa gán");
    cleanup();
    await renderSettings({ os: "macos" });
    expect(screen.getByRole("button", { name: "Phím tắt ẩn / hiện khung vùng dịch" })).toHaveTextContent(
      "⌘⇧H",
    );
    // Recording works like the other rows (AC-008-08).
    await fireEvent.click(screen.getByRole("button", { name: "Phím tắt xoá vùng dịch" }));
    await fireEvent.keyDown(window, { code: "KeyX", altKey: true, shiftKey: true });
    await waitFor(() => expect(updates()).toContainEqual({ shortcuts: { clear_region: "Alt+Shift+X" } }));
  });

  it("AC-008-18: Bỏ gán saves an empty key only on the optional rows", async () => {
    await renderSettings();
    expect(screen.queryByRole("button", { name: "Bỏ gán: Phím tắt chọn vùng dịch" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Bỏ gán: Phím tắt bật / tạm dừng dịch" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Bỏ gán: Phím tắt xoá vùng dịch" })).toBeNull(); // already empty
    await fireEvent.click(screen.getByRole("button", { name: "Bỏ gán: Phím tắt ẩn / hiện khung vùng dịch" }));
    await waitFor(() => expect(updates()).toContainEqual({ shortcuts: { toggle_frame: "" } }));
    const row = screen.getByRole("button", { name: "Phím tắt ẩn / hiện khung vùng dịch" });
    await waitFor(() => expect(row).toHaveTextContent("Chưa gán"));
    expect(screen.queryByRole("button", { name: "Bỏ gán: Phím tắt ẩn / hiện khung vùng dịch" })).toBeNull();
  });

  it("AC-008-19: a duplicate key shows the backend error under the row and keeps the old key", async () => {
    await renderSettings();
    updateImpl = () => {
      throw {
        code: "setting_shortcut_conflict",
        params: { key: "shortcuts.clear_region", other: "select_region" },
      };
    };
    await fireEvent.click(screen.getByRole("button", { name: "Phím tắt xoá vùng dịch" }));
    await fireEvent.keyDown(window, { code: "KeyE", metaKey: true, shiftKey: true });
    expect(await screen.findByRole("alert")).toHaveTextContent("Trùng với phím chọn vùng dịch");
    expect(current.shortcuts.clear_region).toBe("");
  });

  it("AC-008-20: a key taken by another app is warned about in Settings only", async () => {
    await renderSettings({
      issues: [{ action: "toggle_frame", accelerator: "CmdOrCtrl+Shift+H", error: "taken" }],
    });
    expect(await screen.findByText(/Phím ⌘ ⇧ H đang bị app khác dùng/)).toBeInTheDocument();
    expect(screen.getAllByText(/đang bị app khác dùng/)).toHaveLength(1);
  });

  it("AC-008-27: Phím tắt has a 'Mở ô ngữ cảnh dịch' row: Chưa gán, per-OS keys, unassign, taken warning", async () => {
    await renderSettings({ os: "windows" });
    expect(screen.getByText("Mở ô ngữ cảnh dịch")).toBeInTheDocument();
    const rec = screen.getByRole("button", { name: "Phím tắt mở ô ngữ cảnh dịch" });
    expect(rec).toHaveTextContent("Chưa gán");
    expect(screen.queryByRole("button", { name: "Bỏ gán: Phím tắt mở ô ngữ cảnh dịch" })).toBeNull();
    await fireEvent.click(rec);
    await fireEvent.keyDown(window, { code: "KeyK", ctrlKey: true, altKey: true });
    await waitFor(() => expect(updates()).toContainEqual({ shortcuts: { edit_context: "CmdOrCtrl+Alt+K" } }));
    await waitFor(() => expect(rec).toHaveTextContent("CtrlAltK"));
    await fireEvent.click(screen.getByRole("button", { name: "Bỏ gán: Phím tắt mở ô ngữ cảnh dịch" }));
    await waitFor(() => expect(updates()).toContainEqual({ shortcuts: { edit_context: "" } }));
    cleanup();
    await renderSettings({
      os: "macos",
      issues: [{ action: "edit_context", accelerator: "CmdOrCtrl+Alt+K", error: "taken" }],
    });
    expect(await screen.findByText(/Phím ⌘ ⌥ K đang bị app khác dùng/)).toBeInTheDocument();
  });

  it("AC-008-23: the new action shows the backend duplicate error under its row and keeps the old key", async () => {
    await renderSettings();
    updateImpl = () => {
      throw {
        code: "setting_shortcut_conflict",
        params: { key: "shortcuts.edit_context", other: "select_region" },
      };
    };
    await fireEvent.click(screen.getByRole("button", { name: "Phím tắt mở ô ngữ cảnh dịch" }));
    await fireEvent.keyDown(window, { code: "KeyE", metaKey: true, shiftKey: true });
    expect(await screen.findByRole("alert")).toHaveTextContent("Trùng với phím chọn vùng dịch");
    expect(current.shortcuts.edit_context).toBe("");
  });

  it("AC-008-22: Phím tắt group has Chép chữ gốc / Chép bản dịch rows per OS, record and unassign", async () => {
    await renderSettings({ os: "windows" });
    expect(screen.getByText("Chép chữ gốc")).toBeInTheDocument();
    expect(screen.getByText("Chép bản dịch")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Phím tắt chép chữ gốc" })).toHaveTextContent("CtrlAltShiftO");
    expect(screen.getByRole("button", { name: "Phím tắt chép bản dịch" })).toHaveTextContent("CtrlAltShiftT");
    cleanup();
    await renderSettings({ os: "macos" });
    expect(screen.getByRole("button", { name: "Phím tắt chép chữ gốc" })).toHaveTextContent("⌘⌥⇧O");
    expect(screen.getByRole("button", { name: "Phím tắt chép bản dịch" })).toHaveTextContent("⌘⌥⇧T");
    await fireEvent.click(screen.getByRole("button", { name: "Bỏ gán: Phím tắt chép chữ gốc" }));
    await waitFor(() => expect(updates()).toContainEqual({ shortcuts: { copy_source: "" } }));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Phím tắt chép chữ gốc" })).toHaveTextContent("Chưa gán"),
    );
    await fireEvent.click(screen.getByRole("button", { name: "Phím tắt chép bản dịch" }));
    await fireEvent.keyDown(window, { code: "KeyY", altKey: true, shiftKey: true });
    await waitFor(() => expect(updates()).toContainEqual({ shortcuts: { copy_translation: "Alt+Shift+Y" } }));
  });

  it("AC-008-25: a copy key taken by another app is warned about in Settings", async () => {
    await renderSettings({
      issues: [
        { action: "copy_source", accelerator: "CmdOrCtrl+Alt+Shift+O", error: "taken" },
        { action: "copy_translation", accelerator: "CmdOrCtrl+Alt+Shift+T", error: "taken" },
      ],
    });
    expect(await screen.findAllByText(/đang bị app khác dùng/)).toHaveLength(2);
  });

  it("AC-008-23: a copy key that duplicates another action shows the backend error under its row", async () => {
    await renderSettings();
    updateImpl = () => {
      throw {
        code: "setting_shortcut_conflict",
        params: { key: "shortcuts.copy_source", other: "copy_translation" },
      };
    };
    await fireEvent.click(screen.getByRole("button", { name: "Phím tắt chép chữ gốc" }));
    await fireEvent.keyDown(window, { code: "KeyT", metaKey: true, altKey: true, shiftKey: true });
    expect(await screen.findByRole("alert")).toHaveTextContent("Trùng với phím chép bản dịch");
    expect(current.shortcuts.copy_source).toBe("CmdOrCtrl+Alt+Shift+O");
  });

  it("AC-008-09: shortcut display follows the OS", async () => {
    expect(formatAccelerator("CmdOrCtrl+Shift+E", "macos")).toEqual(["⌘", "⇧", "E"]);
    expect(formatAccelerator("CmdOrCtrl+Shift+E", "windows")).toEqual(["Ctrl", "Shift", "E"]);
    expect(formatAccelerator("CmdOrCtrl+Shift+E", "linux")).toEqual(["Ctrl", "Shift", "E"]);
    expect(formatAccelerator("Alt+Space", "macos")).toEqual(["⌥", "Space"]);
    expect(
      acceleratorFromEvent(
        { code: "KeyE", metaKey: true, ctrlKey: false, altKey: false, shiftKey: true },
        "macos",
      ),
    ).toEqual({
      kind: "ok",
      accelerator: "CmdOrCtrl+Shift+E",
    });
    expect(
      acceleratorFromEvent(
        { code: "KeyE", metaKey: false, ctrlKey: true, altKey: false, shiftKey: true },
        "windows",
      ),
    ).toEqual({
      kind: "ok",
      accelerator: "CmdOrCtrl+Shift+E",
    });

    await renderSettings({ os: "windows" });
    const rec = screen.getByRole("button", { name: "Phím tắt chọn vùng dịch" });
    expect(rec).toHaveTextContent("CtrlShiftE");
  });

  it("AC-008-10: theme from settings page and sidebar switch stay in sync", async () => {
    await renderSettings();
    render(ThemeSwitch);
    const group = screen.getByRole("group", { name: "Chế độ màu" });
    await fireEvent.click(within(group).getByRole("button", { name: /Tối/ }));
    expect(updates()).toContainEqual({ appearance: { theme: "dark" } });
    expect(document.documentElement.dataset.theme).toBe("dark");
    const sidebar = screen.getByRole("group", { name: "Giao diện" });
    expect(await within(sidebar).findByRole("button", { name: "Tối", pressed: true })).toBeInTheDocument();

    // A change made elsewhere arrives as an event.
    handlers["settings://changed"]?.({ payload: { ...current, appearance: { theme: "light" } } });
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe("light"));
  });

  it("AC-008-11: reset asks for confirmation; cancel changes nothing", async () => {
    await renderSettings();
    await fireEvent.click(screen.getByRole("button", { name: /Khôi phục mặc định/ }));
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Huỷ" }));
    expect(invoke).not.toHaveBeenCalledWith("settings_reset");

    await fireEvent.click(screen.getByRole("button", { name: /Khôi phục mặc định/ }));
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Khôi phục" }));
    expect(invoke).toHaveBeenCalledWith("settings_reset");
  });

  it("AC-008-12: overlay group is muted in panel mode", async () => {
    await renderSettings();
    const group = screen.getByTestId("overlay-group");
    expect(group).toHaveClass("muted");
    expect(group).toHaveTextContent("Chỉ dùng khi hiển thị đè lên chữ gốc");
    await fireEvent.click(screen.getByRole("button", { name: "Đè lên chữ" }));
    await waitFor(() => expect(screen.getByTestId("overlay-group")).not.toHaveClass("muted"));
  });

  it("AC-008-13: CPU threads slider is bounded by the real core count", async () => {
    await renderSettings({ cores: 6 });
    await waitFor(() =>
      expect(screen.getByRole("slider", { name: "Số luồng CPU" })).toHaveAttribute("max", "6"),
    );
    expect(screen.getByText("Tự động", { selector: "output" })).toBeInTheDocument();
  });

  it("AC-009-01: history saving is off by default and explains it stays on this machine", async () => {
    await renderSettings();
    const group = screen.getByTestId("history-settings");
    const seg = within(group).getByRole("group", { name: "Lưu lịch sử dịch trên máy này" });
    expect(within(seg).getByRole("button", { name: "Tắt" })).toHaveAttribute("aria-pressed", "true");
    expect(group).toHaveTextContent("chỉ được lưu trên máy này, không bao giờ gửi đi");
    expect(group).toHaveTextContent("không lưu ảnh chụp màn hình");
    expect(within(group).getByRole("combobox", { name: "Giữ lịch sử trong" })).toHaveValue("90");

    await fireEvent.click(within(seg).getByRole("button", { name: "Bật" }));
    await waitFor(() => expect(updates()).toContainEqual({ history: { enabled: true } }));
  });

  it("AC-015-23: 'Tự động cập nhật dữ liệu' is on by default and can be switched off", async () => {
    await renderSettings();
    const group = screen.getByTestId("data-settings");
    expect(group).toHaveTextContent("Tự động cập nhật dữ liệu");
    expect(group).toHaveTextContent("Không gửi thông tin gì về bạn hay máy của bạn");
    const seg = within(group).getByRole("group", { name: "Tự động cập nhật dữ liệu" });
    expect(within(seg).getByRole("button", { name: "Bật" })).toHaveAttribute("aria-pressed", "true");

    await fireEvent.click(within(seg).getByRole("button", { name: "Tắt" }));
    await waitFor(() => expect(updates()).toContainEqual({ data: { auto_update: false } }));
  });

  it("AC-009-06: turning history off asks first because it wipes the saved history", async () => {
    await renderSettings();
    current = merge(current, { history: { enabled: true } });
    settings.set(structuredClone(current));
    const seg = await screen.findByRole("group", { name: "Lưu lịch sử dịch trên máy này" });
    await waitFor(() =>
      expect(within(seg).getByRole("button", { name: "Bật" })).toHaveAttribute("aria-pressed", "true"),
    );
    await fireEvent.click(within(seg).getByRole("button", { name: "Tắt" }));
    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveTextContent("Toàn bộ lịch sử đã lưu sẽ bị xoá khỏi máy");
    await fireEvent.click(within(dialog).getByRole("button", { name: "Huỷ" }));
    expect(updates()).toEqual([]);

    await fireEvent.click(within(seg).getByRole("button", { name: "Tắt" }));
    await fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Tắt và xoá" }));
    await waitFor(() => expect(updates()).toContainEqual({ history: { enabled: false } }));
  });

  it("AC-009-10: pinned-region keys can be switched off as a group", async () => {
    await renderSettings({ os: "windows" });
    const seg = screen.getByRole("group", { name: "Phím chuyển vùng đã ghim" });
    expect(within(seg).getByRole("button", { name: "Bật" })).toHaveAttribute("aria-pressed", "true");
    await waitFor(() => expect(screen.getByText(/Ctrl\+Alt\+1…9/)).toBeInTheDocument());
    await fireEvent.click(within(seg).getByRole("button", { name: "Tắt" }));
    await waitFor(() => expect(updates()).toContainEqual({ shortcuts: { pinned_regions: false } }));

    // A key taken by another app: the error is shown, the switch stays off.
    updateImpl = () => {
      throw {
        code: "shortcut_taken",
        params: { key: "shortcuts.pinned_regions", accelerator: "CmdOrCtrl+Alt+4" },
      };
    };
    await fireEvent.click(within(seg).getByRole("button", { name: "Bật" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Phím CmdOrCtrl+Alt+4 đang bị app khác dùng");
    expect(current.shortcuts.pinned_regions).toBe(false);
  });
});

describe("overlay capture warning (SPEC-007)", () => {
  it("AC-007-08: warns about flicker when the overlay cannot be excluded from captures", async () => {
    await renderSettings({ overlayExcluded: false });
    expect(screen.queryByTestId("overlay-flicker-warning")).toBeNull(); // panel mode
    await fireEvent.click(screen.getByRole("button", { name: "Đè lên chữ" }));
    const warn = await screen.findByTestId("overlay-flicker-warning");
    expect(warn).toHaveTextContent("Chế độ đè có thể nhấp nháy trên máy này");
    // Suggests the result panel, one click away.
    await fireEvent.click(within(warn).getByRole("button", { name: "Dùng khung kết quả" }));
    await waitFor(() => expect(current.translate.display).toBe("panel"));
    expect(screen.queryByTestId("overlay-flicker-warning")).toBeNull();
  });

  it("AC-007-08: no warning where the OS leaves the overlay out of captures", async () => {
    await renderSettings({ overlayExcluded: true });
    await fireEvent.click(screen.getByRole("button", { name: "Đè lên chữ" }));
    await waitFor(() => expect(current.translate.display).toBe("overlay"));
    expect(screen.queryByTestId("overlay-flicker-warning")).toBeNull();
  });

  // ------------------------------------------------------------ SPEC-020
  it("AC-020-14: 'Chạy nền' group has the options and saves immediately", async () => {
    await renderSettings({ os: "macos" });
    const group = screen.getByTestId("background-settings");
    expect(within(group).getByRole("heading", { name: /Chạy nền/ })).toBeInTheDocument();
    const run = within(group).getByRole("group", { name: "Chạy nền khi đóng cửa sổ" });
    expect(within(run).getByRole("button", { name: "Bật" })).toHaveAttribute("aria-pressed", "true");
    within(group).getByRole("group", { name: "Mở FlashTransAI khi khởi động máy" });
    const dock = within(group).getByRole("group", { name: "Ẩn biểu tượng Dock khi chạy nền" });
    expect(within(dock).getByRole("button", { name: "Bật" })).toHaveAttribute("aria-pressed", "true");

    await fireEvent.click(within(run).getByRole("button", { name: "Tắt" }));
    await waitFor(() => expect(updates()).toContainEqual({ background: { run_in_background: false } }));
    expect(await screen.findByTestId("saved")).toHaveTextContent("Đã lưu");
    await fireEvent.click(within(dock).getByRole("button", { name: "Tắt" }));
    await waitFor(() => expect(updates()).toContainEqual({ background: { hide_dock_icon: false } }));
  });

  it("AC-020-14: the Dock option is macOS only", async () => {
    await renderSettings({ os: "windows" });
    expect(screen.queryByRole("group", { name: "Ẩn biểu tượng Dock khi chạy nền" })).toBeNull();
    expect(screen.getByRole("group", { name: "Chạy nền khi đóng cửa sổ" })).toBeInTheDocument();
  });

  it("AC-020-09: launch-at-login shows the OS state and registers / removes the entry", async () => {
    await renderSettings({ autostart: false });
    const seg = screen.getByRole("group", { name: "Mở FlashTransAI khi khởi động máy" });
    expect(within(seg).getByRole("button", { name: "Tắt" })).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByTestId("autostart-state")).toHaveTextContent("Hệ thống chưa đăng ký.");

    await fireEvent.click(within(seg).getByRole("button", { name: "Bật" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("background_set_launch_at_login", { enabled: true }),
    );
    await waitFor(() =>
      expect(within(seg).getByRole("button", { name: "Bật" })).toHaveAttribute("aria-pressed", "true"),
    );
    expect(screen.getByTestId("autostart-state")).toHaveTextContent("Hệ thống đã đăng ký.");

    await fireEvent.click(within(seg).getByRole("button", { name: "Tắt" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("background_set_launch_at_login", { enabled: false }),
    );
  });

  it("AC-057-16: the Microsoft Store build has no 'open at startup' switch and never calls the command", async () => {
    await renderSettings({ distribution: "store" });
    await screen.findByTestId("autostart-unavailable");
    expect(screen.queryByTestId("autostart-state")).toBeNull();
    expect(screen.queryByRole("group", { name: "Mở FlashTransAI khi khởi động máy" })).toBeNull();
    expect(invoke).not.toHaveBeenCalledWith("background_set_launch_at_login", expect.anything());
  });

  it("AC-057-16: the direct build keeps the switch", async () => {
    await renderSettings({ distribution: "direct" });
    expect(screen.getByRole("group", { name: "Mở FlashTransAI khi khởi động máy" })).toBeInTheDocument();
    expect(screen.queryByTestId("autostart-unavailable")).toBeNull();
  });

  it("AC-020-09: the switch follows the OS, not the settings file", async () => {
    // The OS entry exists even though the file says false.
    await renderSettings({ autostart: true });
    const seg = screen.getByRole("group", { name: "Mở FlashTransAI khi khởi động máy" });
    await waitFor(() =>
      expect(within(seg).getByRole("button", { name: "Bật" })).toHaveAttribute("aria-pressed", "true"),
    );
  });

  it("AC-020-09: a failed registration is reported and the switch stays as the OS has it", async () => {
    await renderSettings({ autostartFails: true });
    const seg = screen.getByRole("group", { name: "Mở FlashTransAI khi khởi động máy" });
    await fireEvent.click(within(seg).getByRole("button", { name: "Bật" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Không đổi được cài đặt khởi động cùng máy");
    expect(within(seg).getByRole("button", { name: "Tắt" })).toHaveAttribute("aria-pressed", "true");
  });

  it("AC-020-13: without a tray the page explains how to get one", async () => {
    await renderSettings({ os: "linux", tray: false });
    expect(await screen.findByTestId("tray-unavailable")).toHaveTextContent(
      "Máy này chưa hỗ trợ biểu tượng khay — cài extension AppIndicator để chạy nền",
    );
  });

  it("AC-020-13: with a tray there is no such note", async () => {
    await renderSettings({ os: "linux", tray: true });
    await screen.findByTestId("background-settings");
    expect(screen.queryByTestId("tray-unavailable")).toBeNull();
  });

  it("AC-021-40: battery saver has 3 levels, Tự động by default, and saves with 'Đã lưu'", async () => {
    await renderSettings();
    const row = within(screen.getByTestId("battery-saver"));
    expect(row.getByRole("button", { name: "Tự động" })).toHaveAttribute("aria-pressed", "true");
    expect(row.getByRole("button", { name: "Luôn bật" })).toBeInTheDocument();
    expect(row.getByRole("button", { name: "Tắt" })).toBeInTheDocument();
    await fireEvent.click(row.getByRole("button", { name: "Luôn bật" }));
    await waitFor(() => expect(updates()).toContainEqual({ performance: { battery_saver: "on" } }));
    expect(await screen.findByTestId("saved")).toHaveTextContent("Đã lưu");
    await fireEvent.click(row.getByRole("button", { name: "Tắt" }));
    await waitFor(() => expect(updates()).toContainEqual({ performance: { battery_saver: "off" } }));
  });

  it("AC-021-41: the line under 'Tiết kiệm pin' follows the power source and power://changed", async () => {
    const cases: [{ status: string; saver_active: boolean }, string][] = [
      [{ status: "battery", saver_active: true }, "Đang dùng pin — đang tiết kiệm pin"],
      [{ status: "ac", saver_active: false }, "Đang cắm sạc"],
      [{ status: "no_battery", saver_active: false }, "Máy không dùng pin"],
      [
        { status: "unknown", saver_active: false },
        "Không đọc được trạng thái nguồn điện — mức Tự động sẽ không bật",
      ],
    ];
    for (const [power, text] of cases) {
      await renderSettings({ power });
      await waitFor(() => expect(screen.getByTestId("power-line")).toHaveTextContent(text));
      cleanup();
    }
    await renderSettings({ power: { status: "ac", saver_active: false } });
    await waitFor(() => expect(screen.getByTestId("power-line")).toHaveTextContent("Đang cắm sạc"));
    handlers["power://changed"]({ payload: { status: "battery", saver_active: true } });
    await waitFor(() =>
      expect(screen.getByTestId("power-line")).toHaveTextContent("Đang dùng pin — đang tiết kiệm pin"),
    );
  });

  it("AC-021-42: unload-after choices are Không bao giờ / 3 / 5 / 10 / 30 / 60 minutes", async () => {
    await renderSettings();
    const sel = screen.getByRole("combobox", { name: "Giải phóng model khi không dùng sau" });
    expect(sel).toHaveValue("10");
    const labels = within(sel)
      .getAllByRole("option")
      .map((o) => o.textContent);
    expect(labels).toEqual(["Không bao giờ", "3 phút", "5 phút", "10 phút", "30 phút", "60 phút"]);
    await fireEvent.change(sel, { target: { value: "0" } });
    await waitFor(() => expect(updates()).toContainEqual({ performance: { unload_after_min: 0 } }));
    await fireEvent.change(sel, { target: { value: "30" } });
    await waitFor(() => expect(updates()).toContainEqual({ performance: { unload_after_min: 30 } }));
  });

  // ------------------------------------------------------------ SPEC-040

  it("AC-040-03: Cài đặt › Dịch has the 'Chỉ đọc chữ (không dịch)' switch with its description, and the shortcut row", async () => {
    await renderSettings();
    expect(screen.getByText("Chỉ đọc chữ (không dịch)")).toBeInTheDocument();
    expect(screen.getByText("Chỉ nhận dạng chữ trong vùng, không chạy model dịch.")).toBeInTheDocument();
    const sw = screen.getByRole("group", { name: "Chỉ đọc chữ (không dịch)" });
    expect(within(sw).getByRole("button", { name: "Tắt" })).toHaveAttribute("aria-pressed", "true");
    await fireEvent.click(within(sw).getByRole("button", { name: "Bật" }));
    await waitFor(() => expect(updates()).toContainEqual({ translate: { ocr_only: true } }));
    expect(screen.getAllByText("Bật / tắt chỉ đọc chữ").length).toBeGreaterThan(0);
    expect(screen.getByRole("button", { name: /Bật \/ tắt chỉ đọc chữ/ })).toBeInTheDocument();
  });

  it("AC-040-03: the shortcut row records and clears `toggle_ocr_only`", async () => {
    await renderSettings();
    const rec = screen.getByRole("button", { name: /Bật \/ tắt chỉ đọc chữ/ });
    await fireEvent.click(rec);
    await fireEvent.keyDown(window, { code: "KeyJ", altKey: true, shiftKey: true });
    await waitFor(() => expect(updates()).toContainEqual({ shortcuts: { toggle_ocr_only: "Alt+Shift+J" } }));
  });

  it("AC-040-23: with Chỉ đọc chữ on, the overlay choice says it is not used; the saved display stays", async () => {
    await renderSettings();
    expect(screen.queryByTestId("overlay-ocr-only-note")).toBeNull();
    settings.set({ ...structuredClone(DEFAULTS), translate: { ...DEFAULTS.translate, ocr_only: true } });
    expect(await screen.findByTestId("overlay-ocr-only-note")).toHaveTextContent(
      "Không dùng khi Chỉ đọc chữ",
    );
    expect(settings.value?.translate.display).toBe("panel");
    expect(updates().filter((u) => u.translate && "display" in u.translate)).toEqual([]);
  });
});
const EXPECTED_GROUPS = [
  "Dịch",
  "Nhịp realtime",
  "Bản dịch đè lên chữ Chỉ dùng khi hiển thị đè lên chữ gốc",
  "Phím tắt",
  "Lịch sử",
  "Chạy nền",
  "Dữ liệu",
  "Riêng tư",
  "Bảo mật",
  "Mạng",
  "Báo lỗi",
  "Hiệu năng",
  "Giao diện",
  "Giới thiệu",
];

describe("SPEC-055 Cài đặt không có license", () => {
  it("AC-055-13: no License / Giấy phép sử dụng / Thiết bị đã kích hoạt group; other groups keep their order", async () => {
    await renderSettings();
    const titles = Array.from(document.querySelectorAll("section.set > h2")).map((h) =>
      (h.textContent ?? "").trim(),
    );
    expect(titles.join("|")).not.toMatch(/license|giấy phép sử dụng|thiết bị đã kích hoạt/i);
    expect(titles).toEqual(EXPECTED_GROUPS);
  });
});
