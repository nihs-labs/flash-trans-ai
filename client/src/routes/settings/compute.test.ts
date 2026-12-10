import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: () => Promise.resolve(() => {}),
}));

import Page from "./+page.svelte";
import { compute, type ComputeStatus } from "$lib/compute.svelte";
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
  appearance: { theme: "system", ui_language: "vi", frame_color: "" },
  onboarding: { completed: true },
  history: { enabled: false, retention_days: 90 },
  background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
  data: { auto_update: true },
  dictionary: { meaning_lang: "auto" },
  network: {
    proxy: { mode: "system", kind: "http", host: "", port: 0, username: "", bypass: "" },
  },
} as unknown as Settings;

const M1 = { backend: "metal", id: "MTL0", name: "Apple M1", total_mib: 12124, free_mib: 12123 } as const;

function status(over: Partial<ComputeStatus> = {}): ComputeStatus {
  return {
    devices: [M1],
    selected: "auto",
    effective: {
      kind: "gpu",
      backend: "metal",
      name: "Apple M1",
      gpu_layers: 33,
      total_layers: 33,
      note: null,
    },
    detect_error: null,
    gpu_disabled: false,
    last_speed: null,
    ...over,
  };
}

let current: Settings;
let next: ComputeStatus;
let redetectNext: ComputeStatus;

function backend() {
  current = structuredClone(DEFAULTS);
  invoke.mockImplementation(
    async (cmd: string, args?: { patch?: Record<string, Record<string, unknown>> }) => {
      switch (cmd) {
        case "settings_get":
          return current;
        case "settings_update": {
          const out = structuredClone(current) as unknown as Record<string, Record<string, unknown>>;
          for (const [k, v] of Object.entries(args!.patch!)) out[k] = { ...out[k], ...v };
          return (current = out as unknown as Settings);
        }
        case "settings_diagnostics":
          return { recovered: false, shortcut_issues: [] };
        case "background_status":
          return { tray_available: true, platform: "macos", launch_at_login: false };
        case "app_info":
          return {
            name: "FlashTransAI",
            version: "1",
            languages: ["vi", "en", "ja"],
            os: "macos",
            cpu_cores: 8,
          };
        case "compute_devices":
          return next;
        case "compute_redetect":
          return redetectNext;
        default:
          throw new Error(cmd);
      }
    },
  );
}

async function renderSettings(s: ComputeStatus) {
  next = s;
  backend();
  settings.set(structuredClone(current));
  render(Page);
  await screen.findByRole("heading", { name: "Cài đặt" });
}

const calls = (name: string) => invoke.mock.calls.filter((c) => c[0] === name);
const rowEl = () => document.querySelector('[data-setting="performance.compute_device"]');

beforeEach(() => {
  invoke.mockReset();
  compute.reset();
});
afterEach(cleanup);

describe("Cài đặt › Hiệu năng › Thiết bị chạy model", () => {
  it("AC-044-13: no usable GPU = no row at all, whatever the reason", async () => {
    for (const s of [
      status({ devices: [], effective: null }),
      status({ devices: [], detect_error: "timeout", effective: null }),
      status({ devices: [], detect_error: "sandbox_unavailable", effective: null }),
    ]) {
      cleanup();
      compute.reset();
      await renderSettings(s);
      await waitFor(() => expect(calls("compute_devices")).not.toHaveLength(0));
      expect(rowEl()).toBeNull();
      expect(screen.queryByText("Thiết bị chạy model")).toBeNull();
      expect(screen.queryByText("Tự động (khuyến nghị)")).toBeNull();
      expect(screen.queryByText("Chỉ CPU")).toBeNull();
      expect(screen.queryByRole("button", { name: "Kiểm tra lại GPU" })).toBeNull();
      expect(screen.queryByText(/^GPU:/)).toBeNull();
      invoke.mockClear();
    }
  });

  it("AC-044-14: with a GPU there are four choices in order and the GPU is named", async () => {
    await renderSettings(status());
    const row = await screen.findByTestId("compute-device");
    const select = within(row).getByRole("combobox", { name: "Thiết bị chạy model" });
    expect([...select.querySelectorAll("option")].map((o) => o.textContent)).toEqual([
      "Tự động (khuyến nghị)",
      "Chỉ CPU",
      "Chỉ GPU",
      "CPU + GPU",
    ]);
    expect(within(row).getByText("GPU: Apple M1 (Metal)")).toBeInTheDocument();
    expect(calls("compute_devices")).toHaveLength(1);
  });

  it("AC-044-15: choosing GPU only saves once and says so", async () => {
    await renderSettings(status());
    const select = await screen.findByTestId("compute-select");
    await fireEvent.change(select, { target: { value: "gpu" } });
    await waitFor(() =>
      expect(calls("settings_update").map((c) => c[1].patch)).toEqual([
        { performance: { compute_device: "gpu" } },
      ]),
    );
    expect(await screen.findByTestId("saved")).toHaveTextContent("Đã lưu");
  });

  it("AC-044-10: re-checking runs once, disables the button meanwhile and refreshes the list", async () => {
    await renderSettings(status());
    let release: (s: ComputeStatus) => void = () => {};
    redetectNext = status();
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "compute_redetect") return new Promise<ComputeStatus>((r) => (release = r));
      if (cmd === "compute_devices") return next;
      return undefined;
    });
    const btn = await screen.findByRole("button", { name: "Kiểm tra lại GPU" });
    await fireEvent.click(btn);
    await waitFor(() => expect(btn).toBeDisabled());
    await fireEvent.click(btn);
    expect(calls("compute_redetect")).toHaveLength(1);
    // The second look finds no GPU: the whole row goes away.
    release(status({ devices: [], effective: null }));
    await waitFor(() => expect(rowEl()).toBeNull());
  });

  it("AC-044-16: a saved GPU choice with no GPU hides the row and keeps the value", async () => {
    next = status({ devices: [], selected: "gpu", effective: null });
    backend();
    current.performance.compute_device = "gpu";
    settings.set(structuredClone(current));
    render(Page);
    await screen.findByRole("heading", { name: "Cài đặt" });
    await waitFor(() => expect(calls("compute_devices")).not.toHaveLength(0));
    expect(rowEl()).toBeNull();
    expect(settings.value?.performance.compute_device).toBe("gpu");
    expect(calls("settings_update")).toEqual([]);
  });

  it("AC-044-57: the GPU comes back and the saved choice is selected without choosing again", async () => {
    next = status({ devices: [], selected: "hybrid", effective: null });
    backend();
    current.performance.compute_device = "hybrid";
    settings.set(structuredClone(current));
    render(Page);
    await screen.findByRole("heading", { name: "Cài đặt" });
    await waitFor(() => expect(calls("compute_devices")).not.toHaveLength(0));
    expect(rowEl()).toBeNull();
    await compute.redetect.call(null).catch(() => {});
    redetectNext = status({ selected: "hybrid" });
    await compute.redetect();
    const select = (await screen.findByTestId("compute-select")) as HTMLSelectElement;
    expect(select.value).toBe("hybrid");
    expect(calls("settings_update")).toEqual([]);
  });

  it("AC-044-17: the threads slider stays and says it is for the CPU part when the model runs on the GPU", async () => {
    await renderSettings(status());
    await screen.findByTestId("compute-device");
    expect(await screen.findByTestId("threads-gpu-note")).toHaveTextContent(
      "Chỉ áp dụng cho phần chạy trên CPU",
    );
    expect(screen.getByRole("slider", { name: "Số luồng CPU" })).not.toBeDisabled();
    cleanup();
    compute.reset();
    await renderSettings(
      status({
        effective: { kind: "cpu", backend: null, name: "", gpu_layers: 0, total_layers: 0, note: null },
      }),
    );
    await screen.findByTestId("compute-device");
    expect(screen.queryByTestId("threads-gpu-note")).toBeNull();
    expect(screen.getByRole("slider", { name: "Số luồng CPU" })).not.toBeDisabled();
  });

  it("AC-044-23: CPU + GPU on a model that fits says it runs like GPU only", async () => {
    await renderSettings(
      status({
        selected: "hybrid",
        effective: {
          kind: "gpu",
          backend: "metal",
          name: "Apple M1",
          gpu_layers: 33,
          total_layers: 33,
          note: "same_as_gpu",
        },
      }),
    );
    expect(await screen.findByTestId("compute-note")).toHaveTextContent(
      "Model vừa hết bộ nhớ GPU nên chạy giống Chỉ GPU",
    );
  });

  it("AC-044-24: GPU only that does not fit says how many layers run where", async () => {
    await renderSettings(
      status({
        selected: "gpu",
        effective: {
          kind: "hybrid",
          backend: "metal",
          name: "Apple M1",
          gpu_layers: 18,
          total_layers: 29,
          note: "partial_gpu",
        },
      }),
    );
    expect(await screen.findByTestId("compute-note")).toHaveTextContent(
      "GPU không đủ bộ nhớ cho cả model — đang chạy 18/29 lớp trên GPU, phần còn lại trên CPU",
    );
  });

  it("AC-044-46: the latest speed shows only once there is one", async () => {
    await renderSettings(status());
    await screen.findByTestId("compute-device");
    expect(screen.queryByTestId("compute-speed")).toBeNull();
    cleanup();
    compute.reset();
    await renderSettings(status({ last_speed: { tokens_per_s: 42.7, kind: "gpu" } }));
    expect(await screen.findByTestId("compute-speed")).toHaveTextContent("Tốc độ gần nhất: 43 token/s (GPU)");
  });

  it("AC-044-35: after a fallback the row offers 'Thử lại GPU'", async () => {
    await renderSettings(status({ gpu_disabled: true }));
    expect(await screen.findByRole("button", { name: "Thử lại GPU" })).toBeInTheDocument();
  });

  it("AC-044-15: after a successful save the device status is read again", async () => {
    await renderSettings(status());
    const select = await screen.findByTestId("compute-select");
    expect(calls("compute_devices")).toHaveLength(1);
    await fireEvent.change(select, { target: { value: "cpu" } });
    await waitFor(() => expect(calls("compute_devices")).toHaveLength(2));
  });

  it("AC-044-14: with two GPUs the row names the one the model uses, not the first in the list", async () => {
    const igpu = {
      backend: "vulkan",
      id: "Vulkan0",
      name: "Intel UHD",
      total_mib: 4000,
      free_mib: 2048,
    } as const;
    const dgpu = {
      backend: "vulkan",
      id: "Vulkan1",
      name: "NVIDIA RTX 3060",
      total_mib: 12000,
      free_mib: 7800,
    } as const;
    await renderSettings(
      status({
        devices: [igpu, dgpu],
        effective: {
          kind: "gpu",
          backend: "vulkan",
          name: "NVIDIA RTX 3060",
          gpu_layers: 33,
          total_layers: 33,
          note: null,
        },
      }),
    );
    expect(await screen.findByTestId("compute-detected")).toHaveTextContent("GPU: NVIDIA RTX 3060 (Vulkan)");
    cleanup();
    compute.reset();
    // Running on the CPU: the one with the most free memory.
    await renderSettings(
      status({
        devices: [igpu, dgpu],
        effective: { kind: "cpu", backend: null, name: "", gpu_layers: 0, total_layers: 0, note: null },
      }),
    );
    expect(await screen.findByTestId("compute-detected")).toHaveTextContent("GPU: NVIDIA RTX 3060 (Vulkan)");
  });
});
