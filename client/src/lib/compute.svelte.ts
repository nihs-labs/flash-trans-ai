// Which device runs the translation model (SPEC-044). Rust finds the GPU,
// picks the effective device and announces a fallback; this file only keeps
// the answer and words it. Nothing here leaves the machine.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { t } from "$lib/i18n/index.svelte";
import { toast } from "$lib/toast.svelte";

export type ComputeSetting = "auto" | "cpu" | "gpu" | "hybrid";
export type DeviceKind = "cpu" | "gpu" | "hybrid";
export type GpuBackend = "metal" | "vulkan";
export type DeviceNote = "same_as_gpu" | "partial_gpu" | "gpu_oom";
export type FallbackReason = "gpu_oom" | "gpu_driver" | "gpu_unstable" | "gpu_unknown";

export interface GpuDevice {
  backend: GpuBackend;
  id: string;
  name: string;
  total_mib: number;
  free_mib: number;
}

/** What `translate://model` says about the running process (AC-044-43). */
export interface DeviceInfo {
  kind: DeviceKind;
  backend: GpuBackend | null;
  name: string;
  gpu_layers: number;
  total_layers: number;
  threads: number;
}

export interface EffectiveView {
  kind: DeviceKind;
  backend: GpuBackend | null;
  name: string;
  gpu_layers: number;
  total_layers: number;
  note: DeviceNote | null;
}

export interface ComputeStatus {
  devices: GpuDevice[];
  selected: ComputeSetting;
  effective: EffectiveView | null;
  detect_error: "timeout" | "failed" | "sandbox_unavailable" | null;
  gpu_disabled: boolean;
  last_speed: { tokens_per_s: number; kind: DeviceKind } | null;
}

export const FALLBACK_EVENT = "compute://fallback";

export const computeApi = {
  devices: () => invoke<ComputeStatus>("compute_devices"),
  redetect: () => invoke<ComputeStatus>("compute_redetect"),
  retryGpu: () => invoke<ComputeStatus>("compute_retry_gpu"),
};

const backendName = (b: GpuBackend | null): string =>
  b === "vulkan" ? "Vulkan" : b === "metal" ? "Metal" : "";

/** "GPU: Apple M1 (Metal)" (AC-044-14). */
export function detectedLabel(d: GpuDevice): string {
  return t("settings.compute.detected", { name: d.name, backend: backendName(d.backend) });
}

/** "GPU · Apple M1 (Metal)" / "CPU · 7 luồng" / "CPU + GPU · 20/28 lớp trên GPU" (AC-044-44). */
export function deviceLabel(
  d: Pick<DeviceInfo, "kind" | "backend" | "name" | "gpu_layers" | "total_layers" | "threads">,
): string {
  if (d.kind === "gpu") return t("compute.device.gpu", { name: d.name, backend: backendName(d.backend) });
  if (d.kind === "hybrid") return t("compute.device.hybrid", { gpu: d.gpu_layers, total: d.total_layers });
  return t("compute.device.cpu", { threads: d.threads });
}

/** Short device name used in the speed line: "GPU" / "CPU" / "CPU + GPU". */
export function kindLabel(k: DeviceKind): string {
  return k === "gpu"
    ? t("compute.kind.gpu")
    : k === "hybrid"
      ? t("compute.kind.hybrid")
      : t("compute.kind.cpu");
}

/** "Tốc độ gần nhất: 43 token/s (GPU)" (AC-044-46). */
export function speedLabel(s: NonNullable<ComputeStatus["last_speed"]>): string {
  return t("settings.compute.speed", { n: Math.round(s.tokens_per_s), device: kindLabel(s.kind) });
}

/** Why the running device is not what the user picked (AC-044-23 / 24). */
export function noteLabel(e: EffectiveView): string | null {
  if (e.note === "same_as_gpu") return t("settings.compute.note.same_as_gpu");
  if (e.note === "partial_gpu")
    return t("settings.compute.note.partial", { x: e.gpu_layers, n: e.total_layers });
  if (e.note === "gpu_oom") return t("settings.compute.note.gpu_oom");
  return null;
}

function reasonLabel(r: FallbackReason): string {
  return t(`compute.fallback.${r}`);
}

function createCompute() {
  let status = $state<ComputeStatus | null>(null);
  let busy = $state(false);
  /** Reasons already announced in this session (AC-044-37). */
  const announced: Record<string, true> = {};
  let unlisten: UnlistenFn | null = null;
  let connecting = false;

  async function run(call: () => Promise<ComputeStatus>) {
    busy = true;
    try {
      status = await call();
    } catch {
      /* the row stays as it was; the next open asks again */
    } finally {
      busy = false;
    }
  }

  function onFallback(reason: string) {
    if (announced[reason]) return;
    announced[reason] = true;
    const r = (
      ["gpu_oom", "gpu_driver", "gpu_unstable"].includes(reason) ? reason : "gpu_unknown"
    ) as FallbackReason;
    toast.warn(t("compute.fallback.toast", { reason: reasonLabel(r) }), {
      key: "compute-fallback",
      action: { label: t("settings.compute.retry_gpu"), run: () => void compute.retry() },
    });
  }

  const compute = {
    get status(): ComputeStatus | null {
      return status;
    },
    get busy(): boolean {
      return busy;
    },
    /** The whole setting row exists only with a usable GPU (AC-044-13). */
    get visible(): boolean {
      return (status?.devices.length ?? 0) > 0;
    },
    /** Device the model runs on now, for the threads note (AC-044-17). */
    get runsOnGpu(): boolean {
      const k = status?.effective?.kind;
      return k === "gpu" || k === "hybrid";
    },
    refresh: () => run(computeApi.devices),
    redetect: () => run(computeApi.redetect),
    retry: () => run(computeApi.retryGpu),
    /** Follows `compute://fallback` (AC-044-37); idempotent. */
    async connect() {
      if (unlisten || connecting) return;
      connecting = true;
      try {
        unlisten = await listen<{ reason?: string }>(FALLBACK_EVENT, ({ payload }) =>
          onFallback(String(payload?.reason ?? "gpu_unknown")),
        );
      } finally {
        connecting = false;
      }
    },
    disconnect() {
      unlisten?.();
      unlisten = null;
    },
    /** Tests. */
    reset() {
      status = null;
      busy = false;
      for (const k of Object.keys(announced)) delete announced[k];
    },
    handle: { onFallback },
  };
  return compute;
}

export const compute = createCompute();
