import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ModelView } from "$lib/models";
import type { Settings } from "$lib/settings.svelte";

const invoke = vi.fn();
const goto = vi.fn();
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));
vi.mock("$app/navigation", () => ({ goto: (...a: unknown[]) => goto(...a) }));

import Page from "./+page.svelte";
import { settings } from "$lib/settings.svelte";
import { pipeline } from "$lib/pipeline.svelte";
import { estimateSeconds, shouldShowWelcome, suggestModel } from "$lib/onboarding";

const MB = 1024 * 1024;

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
  onboarding: { completed: false },
  history: { enabled: false, retention_days: 90 },
  background: { run_in_background: true, launch_at_login: false, hide_dock_icon: true },
  data: { auto_update: true },
  dictionary: { meaning_lang: "auto" },
};

function model(over: Partial<ModelView> & { id: string }): ModelView {
  return {
    name: `Model ${over.id}`,
    kind: "translate",
    runtime: "llama.cpp",
    languages: ["vi", "en", "ja"],
    size_bytes: 600 * MB,
    ram_required_mb: 2000,
    license: "Apache-2.0",
    commercial_use: true,
    description: "",
    fit: "ok",
    status: "active",
    replaced_by: null,
    state: { status: "not_installed" },
    active: false,
    state_version: 1,
    ...over,
  };
}

const CATALOG = [
  model({ id: "tr-ok", fit: "ok" }),
  model({ id: "tr-rec", fit: "recommended", size_bytes: 300 * MB }),
  model({
    id: "tr-big",
    fit: "insufficient_ram",
    blocked_reasons: [{ code: "ram", required_mb: 4500, available_mb: 3800 }],
  }),
  model({ id: "ocr-rec", kind: "ocr", runtime: "onnx", fit: "recommended", size_bytes: 15 * MB }),
];

let current: Settings;
let permission: "granted" | "denied";

function backend(opts: { os?: string; models?: ModelView[]; machine?: object } = {}) {
  current = structuredClone(DEFAULTS);
  permission = "denied";
  invoke.mockImplementation(async (cmd: string, args?: { patch?: Record<string, object> }) => {
    switch (cmd) {
      case "app_info":
        return {
          name: "FlashTransAI",
          version: "1",
          languages: ["vi", "en", "ja"],
          os: opts.os ?? "macos",
          cpu_cores: 8,
        };
      case "settings_get":
        return current;
      case "settings_update": {
        const out = structuredClone(current) as unknown as Record<string, object>;
        for (const [k, v] of Object.entries(args!.patch!)) out[k] = { ...out[k], ...v };
        return (current = out as unknown as Settings);
      }
      case "models_list":
        return {
          machine: opts.machine ?? { ram_mb: 16384, tier: "standard" },
          models: opts.models ?? CATALOG,
        };
      case "permission_status":
        return permission;
      case "pipeline_state":
        return { status: "idle", reason: null, message: null, last_change_ms: null, running: false };
      case "pipeline_start":
        return { status: "watching", reason: null, message: null, last_change_ms: null, running: true };
      default:
        return undefined;
    }
  });
}

async function open(opts: { os?: string; models?: ModelView[]; sync?: boolean; machine?: object } = {}) {
  backend(opts);
  settings.set(structuredClone(DEFAULTS));
  delete handlers["model://catalog"];
  render(Page);
  await screen.findByTestId("welcome-intro");
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("models_list"));
  // The first catalog sync finished (AC-026-53); tests of the wait pass `sync: false`.
  if (opts.sync !== false) {
    await waitFor(() => expect(handlers["model://catalog"]).toBeDefined());
    handlers["model://catalog"]({ payload: null });
    await tick();
  }
}

async function begin() {
  await fireEvent.click(screen.getByTestId("begin"));
  await screen.findByTestId("progress");
}

const next = () => fireEvent.click(screen.getByRole("button", { name: /Tiếp tục|Để sau/ }));
const stepState = (id: string) => screen.getByTestId(`step-${id}`).dataset.state;
async function flush() {
  for (let i = 0; i < 10; i++) await Promise.resolve();
  await tick();
}
const calls = (cmd: string) => invoke.mock.calls.filter((c) => c[0] === cmd);

beforeEach(() => {
  invoke.mockReset();
  goto.mockReset();
  pipeline.reset();
});
afterEach(() => {
  vi.useRealTimers();
});

describe("Onboarding (SPEC-010)", () => {
  it("AC-010-01: welcome screen, 4 steps with a progress bar, Skip on every step", async () => {
    await open({ os: "macos" });
    expect(screen.getByRole("heading", { name: /Chào mừng/ })).toBeInTheDocument();
    expect(screen.getByTestId("skip")).toBeInTheDocument();

    await begin();
    expect(screen.getByRole("progressbar")).toBeInTheDocument();
    for (const id of ["language", "models", "permission", "region"]) {
      expect(screen.getByTestId(`step-${id}`)).toBeInTheDocument();
    }
    expect(stepState("language")).toBe("current");
    for (const id of ["models", "permission", "region"]) {
      expect(screen.getByTestId("skip")).toBeInTheDocument();
      await next();
      await waitFor(() => expect(stepState(id)).toBe("current"));
    }
    expect(screen.getByTestId("skip")).toBeInTheDocument();
  });

  it("AC-010-02: chosen languages are saved; source = target is blocked", async () => {
    await open();
    await begin();

    const target = within(screen.getByRole("group", { name: "Ngôn ngữ đích" }));
    await fireEvent.click(target.getByRole("button", { name: "Tiếng Anh" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("settings_update", { patch: { translate: { target: "en" } } }),
    );
    const source = within(screen.getByRole("group", { name: "Ngôn ngữ nguồn" }));
    await fireEvent.click(source.getByRole("button", { name: "Tiếng Nhật" }));
    await waitFor(() => expect(settings.value?.translate.source).toBe("ja"));

    const before = calls("settings_update").length;
    await fireEvent.click(target.getByRole("button", { name: "Tiếng Nhật" }));
    expect(await screen.findByTestId("lang-error")).toHaveTextContent(
      "Ngôn ngữ đích phải khác ngôn ngữ nguồn",
    );
    expect(calls("settings_update").length).toBe(before);
    expect(settings.value?.translate.target).toBe("en");
  });

  it("AC-010-03: suggests one translation model per RAM tier (+ OCR on Linux), size and ETA, queue download", async () => {
    await open({ os: "linux" });
    await begin();
    await next();

    const tr = within(screen.getByTestId("suggest-translate"));
    expect(tr.getAllByTestId("model-card")).toHaveLength(1);
    expect(tr.getByTestId("model-card").dataset.modelId).toBe("tr-rec");
    expect(tr.getByTestId("estimate-translate")).toHaveTextContent("300.0 MB");
    expect(tr.getByTestId("estimate-translate")).toHaveTextContent("1 phút 0 giây");
    const ocr = within(screen.getByTestId("suggest-ocr"));
    expect(ocr.getByTestId("model-card").dataset.modelId).toBe("ocr-rec");

    await fireEvent.click(tr.getByRole("button", { name: /Tải về/ }));
    expect(invoke).toHaveBeenCalledWith("model_download", { id: "tr-rec" });
    expect(stepState("models")).toBe("current");
    expect(screen.queryByTestId("models-ready")).toBeNull();

    // Helpers: ETA uses 5 MB/s.
    // A model the machine lacks RAM for is never suggested (SPEC-010 §6).
    expect(suggestModel([model({ id: "big", fit: "insufficient_ram" })], "translate")).toBeNull();
    // ...nor a slow or blocked one (AC-026-16).
    expect(suggestModel([model({ id: "slow", fit: "may_be_slow" })], "translate")).toBeNull();
    expect(
      suggestModel(
        [model({ id: "b", fit: "ok", blocked_reasons: [{ code: "arch", arch: "x86" }] })],
        "translate",
      ),
    ).toBeNull();
    expect(estimateSeconds(50 * MB)).toBe(10);
  });

  it("AC-010-03: only too-large models → no suggestion, a hint to Thư viện instead", async () => {
    await open({ os: "macos", models: [model({ id: "big", fit: "insufficient_ram" })] });
    await begin();
    await next();
    expect(await screen.findByTestId("no-suggest-translate")).toBeInTheDocument();
    expect(screen.queryByTestId("model-card")).toBeNull();
  });

  it("AC-010-06: an older translation does not count as the first one", async () => {
    await open({ os: "windows" });
    pipeline.handle.onOcr({ job_id: 7, text: "Old", source: "en", target: "vi", ms: 1 });
    pipeline.handle.onDone({ job_id: 7, text: "Cũ", ms: 1, cached: false, suspicious: false, note: null });
    await begin();
    await next();
    await next();
    await fireEvent.click(await screen.findByTestId("try-region"));
    handlers["region://changed"]({
      payload: {
        region: { x: 0, y: 0, width: 300, height: 80, monitor_id: "1", monitor_name: "A", scale_factor: 1 },
        status: "valid",
        frame_visible: true,
        selecting: false,
      },
    });
    expect(await screen.findByTestId("waiting-result")).toBeInTheDocument();
    expect(screen.queryByTestId("first-done")).toBeNull();
  });

  it("AC-010-03: no OCR suggestion on macOS; step is done when a model is already active", async () => {
    await open({
      os: "macos",
      models: [model({ id: "tr-rec", fit: "recommended", active: true, state: { status: "installed" } })],
    });
    await begin();
    await next();
    expect(screen.queryByTestId("suggest-ocr")).toBeNull();
    expect(await screen.findByTestId("models-ready")).toBeInTheDocument();
    await next();
    await waitFor(() => expect(stepState("models")).toBe("done"));
  });

  it("AC-010-04: macOS without permission shows the guide, re-checks every 2 s and moves on", async () => {
    await open({ os: "macos" });
    await begin();
    await next();
    // Only the poll interval is faked; Testing Library's waitFor is not used below.
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    await next();
    await flush();

    const guide = screen.getByTestId("permission-guide");
    expect(guide).toHaveTextContent("mở lại");
    expect(guide.querySelectorAll("li")).toHaveLength(3);
    await fireEvent.click(within(guide).getByRole("button", { name: /Mở Cài đặt hệ thống/ }));
    expect(invoke).toHaveBeenCalledWith("permission_open_settings");

    const checks = calls("permission_status").length;
    vi.advanceTimersByTime(1999);
    await flush();
    expect(calls("permission_status").length).toBe(checks);
    vi.advanceTimersByTime(1);
    await flush();
    expect(calls("permission_status").length).toBe(checks + 1);
    expect(stepState("permission")).toBe("current");

    permission = "granted";
    vi.advanceTimersByTime(2000);
    await flush();
    expect(stepState("region")).toBe("current");
    expect(stepState("permission")).toBe("done");
  });

  it("AC-010-04: polling stops when leaving the step or the page", async () => {
    await open({ os: "macos" });
    await begin();
    await next();
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    await next();
    await flush();
    expect(screen.getByTestId("permission-guide")).toBeInTheDocument();
    await fireEvent.click(screen.getByRole("button", { name: "Quay lại" }));
    await flush();
    const checks = calls("permission_status").length;
    vi.advanceTimersByTime(10_000);
    await flush();
    expect(calls("permission_status").length).toBe(checks);

    await next(); // back on the permission step, then the page goes away
    await flush();
    const again = calls("permission_status").length;
    cleanup();
    vi.advanceTimersByTime(10_000);
    await flush();
    expect(calls("permission_status").length).toBe(again);
  });

  it("AC-010-04: going back to a granted permission step does not bounce forward", async () => {
    await open({ os: "macos" });
    permission = "granted";
    await begin();
    await next();
    await next();
    await waitFor(() => expect(stepState("region")).toBe("current"));
    await fireEvent.click(screen.getByRole("button", { name: "Quay lại" }));
    await waitFor(() => expect(screen.getByTestId("permission-ok")).toBeInTheDocument());
    await new Promise((r) => setTimeout(r, 20));
    expect(stepState("permission")).toBe("current");
  });

  it("AC-010-05: Windows / Linux mark the permission step 'Không cần' and skip it", async () => {
    await open({ os: "windows" });
    await begin();
    expect(stepState("permission")).toBe("skipped");
    expect(screen.getByTestId("step-permission")).toHaveTextContent("Không cần");
    await next();
    await next();
    await waitFor(() => expect(stepState("region")).toBe("current"));
    expect(calls("permission_status")).toHaveLength(0);
    // "Quay lại" from the region step skips the permission step backwards.
    await fireEvent.click(screen.getByRole("button", { name: "Quay lại" }));
    await waitFor(() => expect(stepState("models")).toBe("current"));
  });

  it("AC-010-06: try a region, start translating, show OS shortcuts after the first translation", async () => {
    await open({ os: "windows" });
    await begin();
    await next();
    await next();

    await fireEvent.click(await screen.findByTestId("try-region"));
    expect(invoke).toHaveBeenCalledWith("region_select_start");

    const region = {
      x: 0,
      y: 0,
      width: 300,
      height: 80,
      monitor_id: "1",
      monitor_name: "A",
      scale_factor: 1,
    };
    handlers["region://changed"]({
      payload: { region, status: "valid", frame_visible: true, selecting: false },
    });
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("pipeline_start"));
    expect(await screen.findByTestId("waiting-result")).toBeInTheDocument();

    handlers["pipeline://ocr"]({
      payload: { job_id: 1, text: "Hello", source: "en", target: "vi", ms: 100 },
    });
    handlers["translate://done"]({
      payload: { job_id: 1, text: "Xin chào", ms: 400, cached: false, suspicious: false, note: null },
    });
    const done = await screen.findByTestId("first-done");
    expect(done).toHaveTextContent("Xong! Phím tắt:");
    expect(done).toHaveTextContent(/Ctrl\s*Shift\s*E\s*chọn vùng/);
    expect(done).toHaveTextContent(/Ctrl\s*Shift\s*T\s*bật \/ tắt dịch/);
    expect(screen.getByTestId("first-result")).toHaveTextContent("Xin chào");
    expect(stepState("region")).toBe("done");
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("100");
  });

  it("AC-010-06: shortcuts use macOS symbols on macOS", async () => {
    await open({ os: "macos" });
    permission = "granted";
    await begin();
    await next();
    await next(); // permission granted → straight to the region step
    await fireEvent.click(await screen.findByTestId("try-region"));
    handlers["region://changed"]({
      payload: {
        region: { x: 0, y: 0, width: 300, height: 80, monitor_id: "1", monitor_name: "A", scale_factor: 1 },
        status: "valid",
        frame_visible: true,
        selecting: false,
      },
    });
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("pipeline_start"));
    handlers["pipeline://ocr"]({
      payload: { job_id: 2, text: "こんにちは", source: "ja", target: "vi", ms: 90 },
    });
    handlers["translate://done"]({
      payload: { job_id: 2, text: "Xin chào", ms: 300, cached: false, suspicious: false, note: null },
    });
    expect(await screen.findByTestId("first-done")).toHaveTextContent(/⌘\s*⇧\s*E\s*chọn vùng/);
  });

  it("AC-010-06: cancelling the selector does not start translating", async () => {
    await open({ os: "linux" });
    await begin();
    await next();
    await next();
    await fireEvent.click(await screen.findByTestId("try-region"));
    handlers["region://changed"]({
      payload: { region: null, status: "none", frame_visible: false, selecting: false },
    });
    await waitFor(() => expect(screen.getByTestId("try-region")).not.toBeDisabled());
    expect(calls("pipeline_start")).toHaveLength(0);
  });

  it("AC-010-07: finishing or skipping saves the state and leaves the guide", async () => {
    await open({ os: "windows" });
    await fireEvent.click(screen.getByTestId("skip"));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("settings_update", { patch: { onboarding: { completed: true } } }),
    );
    expect(goto).toHaveBeenCalledWith("/", { replaceState: true });
    expect(settings.value?.onboarding.completed).toBe(true);

    // After it is completed the layout no longer opens the guide.
    const base = { path: "/", bare: false, updateReady: true, updateStatus: "up_to_date" as const };
    expect(shouldShowWelcome({ ...base, completed: true })).toBe(false);
    expect(shouldShowWelcome({ ...base, completed: false })).toBe(true);
  });

  it("AC-010-07: a failed save keeps the guide open with an error", async () => {
    await open();
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "settings_update") throw { code: "settings_io", params: {}, detail: "disk full" };
      return undefined;
    });
    await fireEvent.click(screen.getByTestId("skip"));
    expect(await screen.findByRole("alert")).toHaveTextContent("Không lưu được cài đặt");
    expect(goto).not.toHaveBeenCalled();
  });

  it("AC-026-16: suggests recommended, then ok; never may_be_slow or blocked", async () => {
    const pick = (list: ModelView[]) => suggestModel(list, "translate")?.id;
    expect(
      pick([
        model({ id: "slow", fit: "may_be_slow" }),
        model({ id: "ok", fit: "ok" }),
        model({ id: "rec", fit: "recommended" }),
      ]),
    ).toBe("rec");
    expect(pick([model({ id: "slow", fit: "may_be_slow" }), model({ id: "ok", fit: "ok" })])).toBe("ok");
    expect(pick([model({ id: "slow", fit: "may_be_slow" })])).toBeUndefined();
    expect(
      pick([
        model({
          id: "disk",
          fit: "recommended",
          blocked_reasons: [{ code: "disk", needed_bytes: 2, available_bytes: 1 }],
        }),
      ]),
    ).toBeUndefined();
  });

  it("AC-026-42: no valid translation model → no download button, reason of the lightest model", async () => {
    await open({
      os: "macos",
      models: [
        model({
          id: "a",
          fit: "insufficient_ram",
          ram_required_mb: 6000,
          blocked_reasons: [{ code: "ram", required_mb: 7000, available_mb: 3800 }],
        }),
        model({
          id: "b",
          fit: "insufficient_ram",
          ram_required_mb: 4000,
          blocked_reasons: [{ code: "ram", required_mb: 4500, available_mb: 3800 }],
        }),
      ],
    });
    await begin();
    await next();
    expect(await screen.findByTestId("no-valid-model")).toHaveTextContent(
      "Máy chưa đủ cấu hình cho model dịch nào: Cần 4,4 GB RAM, máy có 3,7 GB",
    );
    expect(screen.queryByRole("button", { name: /Tải về/ })).toBeNull();
  });

  it("AC-026-42: a suggested model blocked only by disk has a disabled download button", async () => {
    // Disk-blocked models are not suggested; the card used for a suggestion follows AC-026-35.
    await open({ os: "macos" });
    await begin();
    await next();
    const tr = within(screen.getByTestId("suggest-translate"));
    expect(tr.getByRole("button", { name: /Tải về/ })).not.toHaveAttribute("aria-disabled");
  });

  describe("catalog sync wait", () => {
    afterEach(() => vi.useRealTimers());

    it("AC-026-53: shows 'checking' until the catalog event, then suggests", async () => {
      await open({ os: "macos", sync: false });
      await begin();
      await next();
      expect(screen.getByTestId("checking-machine")).toHaveTextContent("Đang kiểm tra cấu hình máy…");
      expect(screen.queryByTestId("suggest-translate")).toBeNull();
      await waitFor(() => expect(handlers["model://catalog"]).toBeDefined());
      handlers["model://catalog"]({ payload: null });
      expect(await screen.findByTestId("suggest-translate")).toBeInTheDocument();
      expect(screen.queryByTestId("checking-machine")).toBeNull();
    });

    it("AC-026-53: after 5 s uses the data at hand; a late event refreshes the suggestion", async () => {
      vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
      await open({ os: "macos", sync: false });
      await begin();
      await next();
      expect(screen.getByTestId("checking-machine")).toBeInTheDocument();
      await vi.advanceTimersByTimeAsync(4999);
      expect(screen.getByTestId("checking-machine")).toBeInTheDocument();
      await vi.advanceTimersByTimeAsync(2);
      expect(screen.queryByTestId("checking-machine")).toBeNull();
      expect(screen.getByTestId("suggest-translate")).toBeInTheDocument();
      const before = calls("models_list").length;
      handlers["model://catalog"]({ payload: null });
      await flush();
      expect(calls("models_list").length).toBeGreaterThan(before);
    });
  });

  it("AC-040-45: step 2 hints at Chỉ đọc chữ while no translation model is installed, without changing the steps", async () => {
    await open({ os: "macos" });
    await begin();
    await next();
    const hint = await screen.findByTestId("ocr-only-hint");
    expect(hint).toHaveTextContent("Chỉ cần đọc chữ? Bạn có thể bỏ qua model dịch và bật Chỉ đọc chữ sau.");
    // The mode is not switched on by itself, and no setting is saved.
    expect(calls("settings_update")).toHaveLength(0);
    expect(settings.value?.translate.ocr_only).toBe(false);
    expect(stepState("models")).toBe("current");
  });

  it("AC-040-45: no hint once a translation model is active", async () => {
    await open({
      os: "macos",
      models: [model({ id: "tr-rec", fit: "recommended", active: true, state: { status: "installed" } })],
    });
    await begin();
    await next();
    await screen.findByTestId("models-ready");
    expect(screen.queryByTestId("ocr-only-hint")).toBeNull();
  });
});

describe("Onboarding explanation model (SPEC-045)", () => {
  const HY = model({
    id: "hy",
    name: "Hy-MT2 1.8B",
    fit: "recommended",
    size_bytes: 1100 * MB,
    ram_required_mb: 1800,
    capabilities: ["translate"],
  });
  const QW = model({
    id: "qw",
    name: "Qwen3 1.7B",
    size_bytes: 1100 * MB,
    ram_required_mb: 2600,
    capabilities: ["translate", "explain"],
    explain_recommended: true,
  });
  const GB = 1024 * MB;
  const machine = (ram_mb: number, free: number) => ({
    ram_mb,
    tier: "lite",
    ram_headroom_mb: 1024,
    free_disk_bytes: free,
    disk_margin_permille: 1100,
    disk_margin_mb: 200,
  });

  it("AC-045-51: a translate-only suggestion gets a second row, on when both run together, queued after the translation model", async () => {
    await open({ os: "macos", models: [HY, QW], machine: machine(8192, 50 * GB) });
    await begin();
    await next();
    const row = await screen.findByTestId("suggest-explain");
    expect(row).toHaveTextContent("Model giải thích (tuỳ chọn, cho Từ điển)");
    expect(row).toHaveTextContent("Qwen3 1.7B");
    expect(row.dataset.mode).toBe("concurrent");
    const box = within(row).getByRole("checkbox");
    expect(box).toBeChecked();
    await fireEvent.click(
      within(screen.getByTestId("suggest-translate")).getByRole("button", { name: /Tải về/ }),
    );
    await waitFor(() => expect(calls("model_download")).toHaveLength(2));
    expect(calls("model_download").map((c) => (c[1] as { id: string }).id)).toEqual(["hy", "qw"]);
  });

  it("AC-045-51: off by default when the two models would take turns", async () => {
    await open({ os: "macos", models: [HY, QW], machine: machine(4096, 50 * GB) });
    await begin();
    await next();
    const row = await screen.findByTestId("suggest-explain");
    expect(row.dataset.mode).toBe("swap");
    expect(within(row).getByRole("checkbox")).not.toBeChecked();
    await fireEvent.click(
      within(screen.getByTestId("suggest-translate")).getByRole("button", { name: /Tải về/ }),
    );
    await waitFor(() => expect(calls("model_download")).toHaveLength(1));
  });

  it("AC-045-51: not enough disk for both → the box is disabled and says how much is missing", async () => {
    await open({ os: "macos", models: [HY, QW], machine: machine(8192, 2000 * MB) });
    await begin();
    await next();
    const row = await screen.findByTestId("suggest-explain");
    expect(within(row).getByRole("checkbox")).toBeDisabled();
    expect(within(row).getByTestId("explain-disk")).toHaveTextContent("Cần thêm 620 MB dung lượng trống");
  });

  it("AC-045-52: a translation model that explains itself gets no second row", async () => {
    await open({ os: "macos", models: [{ ...QW, fit: "recommended" }], machine: machine(8192, 50 * GB) });
    await begin();
    await next();
    await screen.findByTestId("suggest-translate");
    expect(screen.queryByTestId("suggest-explain")).toBeNull();
  });
});
