import { cleanup, render, screen } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const invoke = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));

import StatusPill from "$lib/components/StatusPill.svelte";
import { compute, deviceLabel, speedLabel, type DeviceInfo } from "$lib/compute.svelte";
import { pipeline, type PipelineState } from "$lib/pipeline.svelte";
import { toast } from "$lib/toast.svelte";
import { toastMessage } from "$lib/errors";

const M1: DeviceInfo = {
  kind: "gpu",
  backend: "metal",
  name: "Apple M1",
  gpu_layers: 33,
  total_layers: 33,
  threads: 7,
};
const CPU: DeviceInfo = { kind: "cpu", backend: null, name: "", gpu_layers: 0, total_layers: 0, threads: 7 };
const HYBRID: DeviceInfo = {
  kind: "hybrid",
  backend: "metal",
  name: "Apple M1",
  gpu_layers: 20,
  total_layers: 28,
  threads: 7,
};

const WATCHING: PipelineState = {
  status: "watching",
  reason: null,
  message: null,
  last_change_ms: null,
  running: true,
};

beforeEach(() => {
  invoke.mockReset();
  compute.disconnect();
  compute.reset();
  toast.reset();
  for (const k of Object.keys(handlers)) delete handlers[k];
});
afterEach(cleanup);

describe("SPEC-044 hiển thị thiết bị", () => {
  it("AC-044-44: the device is worded as GPU / CPU / CPU + GPU", () => {
    expect(deviceLabel(M1)).toBe("GPU · Apple M1 (Metal)");
    expect(deviceLabel(CPU)).toBe("CPU · 7 luồng");
    expect(deviceLabel(HYBRID)).toBe("CPU + GPU · 20/28 lớp trên GPU");
  });

  it("AC-044-44: the status pill shows the device as its tooltip, and none when not loaded", () => {
    const { rerender } = render(StatusPill, { state: WATCHING, device: M1 });
    expect(screen.getByTestId("status-pill")).toHaveAttribute("title", "GPU · Apple M1 (Metal)");
    rerender({ state: WATCHING, device: CPU });
    expect(screen.getByTestId("status-pill")).toHaveAttribute("title", "CPU · 7 luồng");
    rerender({ state: WATCHING, device: null });
    expect(screen.getByTestId("status-pill")).not.toHaveAttribute("title");
  });

  it("AC-044-43: translate://model keeps the device only while the model is ready", () => {
    pipeline.handle.onModel({ state: "ready", device: M1 });
    expect(pipeline.modelDevice).toEqual(M1);
    pipeline.handle.onModel({ state: "loading" });
    expect(pipeline.modelDevice).toBeNull();
    pipeline.handle.onModel({ state: "ready", device: CPU });
    pipeline.handle.onModel({ state: "unloaded" });
    expect(pipeline.modelDevice).toBeNull();
  });

  it("AC-044-46: the latest speed is rounded and names the device", () => {
    expect(speedLabel({ tokens_per_s: 42.7, kind: "gpu" })).toBe("Tốc độ gần nhất: 43 token/s (GPU)");
    expect(speedLabel({ tokens_per_s: 11.2, kind: "cpu" })).toBe("Tốc độ gần nhất: 11 token/s (CPU)");
    expect(speedLabel({ tokens_per_s: 20, kind: "hybrid" })).toBe("Tốc độ gần nhất: 20 token/s (CPU + GPU)");
  });
});

describe("SPEC-044 toast khi GPU lỗi", () => {
  it("AC-044-37: one warning with a retry action; the same reason does not come back", async () => {
    await compute.connect();
    handlers["compute://fallback"]({ payload: { reason: "gpu_oom", from: "gpu" } });
    expect(toast.items).toHaveLength(1);
    const item = toast.items[0];
    expect(item.kind).toBe("warn");
    expect(item.message).toBe(
      "Không chạy được model trên GPU (thiếu bộ nhớ GPU). Đã chuyển sang CPU — vẫn dịch được nhưng chậm hơn.",
    );
    expect(item.action?.label).toBe("Thử lại GPU");
    // The same reason in the same session: no second toast, no count bump.
    handlers["compute://fallback"]({ payload: { reason: "gpu_oom", from: "gpu" } });
    expect(toast.items).toHaveLength(1);
    expect(toast.items[0].count).toBe(1);
    // Another reason is news.
    handlers["compute://fallback"]({ payload: { reason: "gpu_driver", from: "gpu" } });
    expect(toast.items.some((i) => i.message.includes("lỗi driver GPU"))).toBe(true);
  });

  it("AC-044-37: the action asks Rust to try the GPU again", async () => {
    invoke.mockResolvedValue({
      devices: [],
      selected: "auto",
      effective: null,
      detect_error: null,
      gpu_disabled: false,
      last_speed: null,
    });
    await compute.connect();
    handlers["compute://fallback"]({ payload: { reason: "gpu_unknown" } });
    await toast.items[0].action!.run();
    expect(invoke).toHaveBeenCalledWith("compute_retry_gpu");
  });

  it("AC-044-56: the no-GPU notice from Rust is an info toast with the fixed text", () => {
    expect(toastMessage("compute_no_gpu")).toBe("Không tìm thấy GPU — model đang chạy bằng CPU.");
  });
});

describe("SPEC-044 chuỗi giao diện", () => {
  it("AC-044-18: every new string exists in vi, en and ja with the same placeholders", () => {
    const dir = join(process.cwd(), "src/lib/i18n/locales");
    const load = (l: string): Record<string, string> =>
      JSON.parse(readFileSync(join(dir, `${l}.json`), "utf8"));
    const [vi, en, ja] = [load("vi"), load("en"), load("ja")];
    const keys = Object.keys(vi).filter(
      (k) =>
        k.startsWith("settings.compute.") ||
        k.startsWith("compute.") ||
        k === "toast.compute_no_gpu" ||
        k === "models.running_on",
    );
    expect(keys.length).toBeGreaterThanOrEqual(25);
    const params = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
    for (const k of keys) {
      expect(en[k], k).toBeTruthy();
      expect(ja[k], k).toBeTruthy();
      expect(params(en[k]), k).toEqual(params(vi[k]));
      expect(params(ja[k]), k).toEqual(params(vi[k]));
    }
  });
});
