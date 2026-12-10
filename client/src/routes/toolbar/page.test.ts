import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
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

const clipboardWrite = vi.fn();
vi.mock("$lib/clipboard", async (orig) => ({
  ...(await orig<typeof import("$lib/clipboard")>()),
  clipboardWrite: (t: string) => clipboardWrite(t),
}));

import Page from "./+page.svelte";
import { ICONS } from "$lib/icons/paths";
import { EVENTS, pipeline, type Status } from "$lib/pipeline.svelte";
import { settings } from "$lib/settings.svelte";

let os = "macos";
let current: unknown;
const SRC = join(process.cwd(), "src/routes/toolbar/+page.svelte");

function setStatus(status: Status) {
  pipeline.setState({
    status,
    reason: null,
    message: null,
    last_change_ms: null,
    running: ["watching", "ocr", "translating"].includes(status),
  });
}

/** The first OCR result of a "read text only" run ends the wait (SPEC-036 AC-036-87). */
function readText() {
  pipeline.handle.onOcr({ job_id: 1, text: "猫", source: "ja", target: "vi", ms: 5, ocr_only: true });
}

const settingsValue = {
  translate: { source: "auto", target: "vi", display: "panel", disk_cache: true, ocr_only: false },
  shortcuts: {
    select_region: "CmdOrCtrl+Shift+E",
    toggle_translate: "CmdOrCtrl+Shift+T",
    copy_source: "CmdOrCtrl+Alt+Shift+O",
    copy_translation: "CmdOrCtrl+Alt+Shift+T",
    pinned_regions: true,
  },
  appearance: { theme: "system", frame_color: "" },
};

beforeEach(() => {
  clipboardWrite.mockReset();
  clipboardWrite.mockResolvedValue(undefined);
  pipeline.reset();
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "settings_get") return current;
    if (cmd === "app_info") return { name: "x", version: "1", languages: [], os, cpu_cores: 4 };
    if (cmd === "pipeline_state")
      return { status: "idle", reason: null, message: null, last_change_ms: null, running: false };
    return undefined;
  });
  os = "macos";
  setStatus("idle");
  current = structuredClone(settingsValue);
  settings.value = structuredClone(settingsValue) as never;
});

const calls = (name: string) => invoke.mock.calls.filter(([c]) => c === name);

describe("region toolbar", () => {
  it("AC-001-52: the main button is ▶ when idle / paused / error and ⏸ while running", async () => {
    render(Page);
    const btn = screen.getByTestId("toolbar-main");
    for (const s of ["idle", "paused", "error"] as const) {
      setStatus(s);
      await waitFor(() => expect(btn.dataset.state).toBe("play"));
      await waitFor(() => expect(btn.getAttribute("aria-label")).toContain("Bắt đầu dịch"));
    }
    for (const s of ["watching", "ocr", "translating"] as const) {
      setStatus(s);
      readText(); // SPEC-036 AC-036-85: until the first result the label says "Đang đọc chữ…"
      await waitFor(() => expect(btn.dataset.state).toBe("pause"));
      await waitFor(() => expect(btn.getAttribute("aria-label")).toContain("Tạm dừng"));
    }
  });

  it("AC-001-53: ▶ starts exactly once and ⏸ pauses exactly once; the page never shows the main window", async () => {
    render(Page);
    await fireEvent.click(screen.getByTestId("toolbar-main"));
    expect(calls("toolbar_start")).toHaveLength(1);
    expect(calls("pipeline_pause")).toHaveLength(0);
    setStatus("watching");
    await waitFor(() => expect(screen.getByTestId("toolbar-main").dataset.state).toBe("pause"));
    await fireEvent.click(screen.getByTestId("toolbar-main"));
    expect(calls("pipeline_pause")).toHaveLength(1);
    expect(calls("toolbar_start")).toHaveLength(1);
    // Nothing here touches windows: only the pipeline command is invoked.
    expect(invoke.mock.calls.map(([c]) => c).filter((c) => /show|window/.test(String(c)))).toEqual([]);
  });

  it("AC-001-54: ▶ without Screen Recording permission leaves the guide to the Rust start path", async () => {
    // The page has a single start command; Rust (`start_or_route`) opens the main window
    // with the permission guide, so a refusal must not break or double-handle in the page.
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "toolbar_start") throw { reason: "permission_denied", message: "denied" };
      return undefined;
    });
    render(Page);
    await fireEvent.click(screen.getByTestId("toolbar-main"));
    await waitFor(() => expect(calls("toolbar_start")).toHaveLength(1));
    expect(calls("pipeline_start")).toHaveLength(0);
    expect(calls("permission_open_settings")).toHaveLength(0);
    expect(screen.getByTestId("toolbar-main").dataset.state).toBe("play");
  });

  it("AC-001-55: ▶ refused for a missing model / region / required update goes through the routed start", async () => {
    for (const reason of ["missing_translate_model", "no_region", "update_required"]) {
      invoke.mockReset();
      invoke.mockImplementation(async (cmd: string) => {
        if (cmd === "toolbar_start") throw { reason, message: "lỗi" };
        return undefined;
      });
      const { unmount } = render(Page);
      await fireEvent.click(screen.getByTestId("toolbar-main"));
      await waitFor(() => expect(calls("toolbar_start")).toHaveLength(1));
      // No local error UI and no direct (unrouted) start command: Rust shows the window + toast.
      expect(calls("pipeline_start")).toHaveLength(0);
      expect(screen.queryByTestId("start-error")).toBeNull();
      unmount();
    }
  });

  it("AC-001-56: ✎ calls region_edit_start", async () => {
    render(Page);
    await fireEvent.click(screen.getByTestId("toolbar-edit"));
    expect(calls("region_edit_start")).toHaveLength(1);
  });

  it("AC-001-57: ✕ asks the core to hide the bar until the pointer comes near again", async () => {
    render(Page);
    await fireEvent.click(screen.getByTestId("toolbar-dismiss"));
    expect(calls("toolbar_dismiss")).toHaveLength(1);
    expect(calls("pipeline_pause")).toHaveLength(0);
    expect(calls("toolbar_start")).toHaveLength(0);
  });

  it("AC-001-59: toolbar role and label; every button has aria-label + title with the shortcut; ≥ 24×24", async () => {
    render(Page);
    const bar = screen.getByRole("toolbar", { name: "Điều khiển vùng dịch" });
    const buttons = bar.querySelectorAll("button");
    expect(buttons).toHaveLength(6); // SPEC-039 AC-039-50: + Đóng băng
    for (const b of buttons) {
      expect(b.getAttribute("aria-label")).toBeTruthy();
      expect(b.getAttribute("title")).toBeTruthy();
    }
    // Shortcut shown in the macOS format (AC-001-15) once the OS is known.
    await waitFor(() => expect(screen.getByTestId("toolbar-main").title).toBe("Bắt đầu dịch (⌘⇧T)"));
    expect(screen.getByTestId("toolbar-main").getAttribute("aria-label")).toBe("Bắt đầu dịch (⌘⇧T)");
    // Hit area: the stylesheet gives every button 28×28 (min 24×24).
    const src = readFileSync(SRC, "utf8");
    expect(src).toMatch(
      /\.btn\s*\{[^}]*width:\s*28px;[^}]*height:\s*28px;[^}]*min-width:\s*24px;[^}]*min-height:\s*24px/s,
    );
  });

  it("AC-001-59: tooltip follows the registered shortcut and the OS format", async () => {
    os = "windows";
    current = {
      ...structuredClone(settingsValue),
      shortcuts: { ...settingsValue.shortcuts, toggle_translate: "CmdOrCtrl+Alt+P" },
    };
    settings.value = current as never;
    render(Page);
    await waitFor(() => expect(screen.getByTestId("toolbar-main").title).toBe("Bắt đầu dịch (Ctrl+Alt+P)"));
    setStatus("watching");
    readText();
    await waitFor(() => expect(screen.getByTestId("toolbar-main").title).toBe("Tạm dừng (Ctrl+Alt+P)"));
  });

  it("AC-001-60: colours come from tokens, icons from paths.ts (play, pause, close, edit), no hex", () => {
    for (const name of ["play", "pause", "close", "edit", "snowflake"]) {
      expect(Object.keys(ICONS), name).toContain(name);
    }
    const src = readFileSync(SRC, "utf8");
    expect(src).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(src).toMatch(/var\(--paper\)/);
    expect(src).not.toMatch(/lucide|heroicons|phosphor/i);
    render(Page);
    const icons = [...document.querySelectorAll("[data-icon]")].map((e) => e.getAttribute("data-icon"));
    expect(icons).toEqual(["play", "snowflake", "copy", "copy", "edit", "close"]);
  });
});

// ---- SPEC-001 AC-001-70..74: Chép gốc / Chép bản dịch on the bar ----

const iconOf = (el: HTMLElement) => el.querySelector("svg")?.getAttribute("data-icon");
const emit = (name: string, payload: unknown) => handlers[name]?.({ payload });
const ocr = (job: number, text: string) =>
  emit(EVENTS.ocr, { job_id: job, text, source: "ja", target: "vi", ms: 1 });
const done = (job: number, text: string) =>
  emit(EVENTS.done, { job_id: job, text, ms: 1, cached: false, suspicious: false, note: null });

async function renderWithResult() {
  render(Page);
  await waitFor(() => expect(handlers[EVENTS.done]).toBeDefined());
  ocr(1, "猫が\n好きです");
  done(1, "Tôi thích mèo");
  await waitFor(() => expect(screen.getByTestId("toolbar-copy-translation")).toBeEnabled());
}

describe("region toolbar copy buttons", () => {
  it("AC-001-70: order is main, Đóng băng (SPEC-039), Chép gốc, Chép bản dịch (with language), edit, close; titles carry the shortcut", async () => {
    render(Page);
    const ids = [...screen.getByRole("toolbar").querySelectorAll("button")].map((b) =>
      b.getAttribute("data-testid"),
    );
    expect(ids).toEqual([
      "toolbar-main",
      "toolbar-hold",
      "toolbar-copy-source",
      "toolbar-copy-translation",
      "toolbar-edit",
      "toolbar-dismiss",
    ]);
    expect(screen.getByTestId("toolbar-copy-source")).toHaveAttribute("aria-label", "Chép chữ gốc");
    expect(screen.getByTestId("toolbar-copy-translation")).toHaveAttribute("aria-label", "Chép bản dịch");
    expect(screen.getByTestId("toolbar-copy-translation")).toHaveTextContent("VI"); // tells the two apart
    cleanup();
    await renderWithResult();
    await waitFor(() => expect(screen.getByTestId("toolbar-copy-source").title).toBe("Chép chữ gốc (⌘⌥⇧O)"));
    expect(screen.getByTestId("toolbar-copy-translation").title).toBe("Chép bản dịch (⌘⌥⇧T)");
    const src = readFileSync(SRC, "utf8");
    expect(src).toMatch(/\.btn\s*\{[^}]*width:\s*28px;[^}]*height:\s*28px;[^}]*min-width:\s*24px/s);
  });

  it("AC-001-70: Windows shows Ctrl+Alt+Shift+O in the title", async () => {
    os = "windows";
    await renderWithResult();
    await waitFor(() =>
      expect(screen.getByTestId("toolbar-copy-source").title).toBe("Chép chữ gốc (Ctrl+Alt+Shift+O)"),
    );
  });

  it("AC-001-71: copy writes once; the icon turns to check with label 'Đã chép' for 1500 ms (±50), size unchanged", async () => {
    await renderWithResult();
    vi.useFakeTimers();
    const src = screen.getByTestId("toolbar-copy-source");
    const bar = screen.getByTestId("region-toolbar");
    const before = bar.querySelectorAll("button").length;
    await fireEvent.click(src);
    await vi.advanceTimersByTimeAsync(0);
    expect(clipboardWrite).toHaveBeenCalledTimes(1);
    expect(clipboardWrite).toHaveBeenCalledWith("猫が\n好きです");
    expect(iconOf(src)).toBe("check");
    expect(src).toHaveAttribute("aria-label", "Đã chép");
    expect(bar.querySelectorAll("button").length).toBe(before);
    await vi.advanceTimersByTimeAsync(1450);
    expect(iconOf(src)).toBe("check");
    await vi.advanceTimersByTimeAsync(100);
    expect(iconOf(src)).toBe("copy");
    expect(src).toHaveAttribute("aria-label", "Chép chữ gốc");
    await fireEvent.click(screen.getByTestId("toolbar-copy-translation"));
    await vi.advanceTimersByTimeAsync(0);
    expect(clipboardWrite).toHaveBeenLastCalledWith("Tôi thích mèo");
    // Never shows the main window or takes focus: no window command is invoked.
    expect(invoke.mock.calls.map(([c]) => c).filter((c) => /show|window|focus/.test(String(c)))).toEqual([]);
    // The stylesheet keeps the buttons the same size in every phase (icon swap only).
    expect(readFileSync(SRC, "utf8")).not.toMatch(/\[data-phase/);
  });

  it("AC-001-72: disabled with no result and (translation only) while streaming; click calls nothing", async () => {
    render(Page);
    const src = screen.getByTestId("toolbar-copy-source");
    const tr = screen.getByTestId("toolbar-copy-translation");
    expect(src).toBeDisabled();
    expect(tr).toBeDisabled();
    expect(tr).toHaveAttribute("title", "Chưa có bản dịch");
    await fireEvent.click(src);
    await fireEvent.click(tr);
    expect(clipboardWrite).not.toHaveBeenCalled();
    await waitFor(() => expect(handlers[EVENTS.ocr]).toBeDefined());
    ocr(1, "猫");
    emit(EVENTS.chunk, { job_id: 1, text_so_far: "Mè" });
    await waitFor(() => expect(src).toBeEnabled());
    expect(tr).toBeDisabled();
    expect(tr).toHaveAttribute("title", "Đang dịch…");
    done(1, "Mèo");
    await waitFor(() => expect(tr).toBeEnabled());
    // Result hidden after keep_result_ms: disabled again.
    pipeline.setKeepMs(0);
    ocr(2, "");
    await waitFor(() => expect(src).toBeDisabled());
    expect(tr).toBeDisabled();
  });

  it("AC-001-73: a failed write shows the alert icon and 'Không chép được' for 3000 ms, no toast or window", async () => {
    clipboardWrite.mockRejectedValue("denied");
    await renderWithResult();
    vi.useFakeTimers();
    const src = screen.getByTestId("toolbar-copy-source");
    await fireEvent.click(src);
    await vi.advanceTimersByTimeAsync(0);
    expect(iconOf(src)).toBe("alert");
    expect(src).toHaveAttribute("aria-label", "Không chép được");
    expect(document.body.textContent).not.toContain("猫が");
    await vi.advanceTimersByTimeAsync(2950);
    expect(iconOf(src)).toBe("alert");
    await vi.advanceTimersByTimeAsync(100);
    expect(iconOf(src)).toBe("copy");
    expect(screen.queryByTestId("toast")).toBeNull();
  });

  it("AC-001-74: the page tells the core how long to keep the bar up (1500 ms on success, 3000 ms on failure)", async () => {
    await renderWithResult();
    await fireEvent.click(screen.getByTestId("toolbar-copy-source"));
    await waitFor(() => expect(calls("toolbar_copy_feedback")).toHaveLength(1));
    expect(calls("toolbar_copy_feedback")[0][1]).toEqual({ ms: 1500 });
    clipboardWrite.mockRejectedValue("denied");
    await fireEvent.click(screen.getByTestId("toolbar-copy-translation"));
    await waitFor(() => expect(calls("toolbar_copy_feedback")).toHaveLength(2));
    expect(calls("toolbar_copy_feedback")[1][1]).toEqual({ ms: 3000 });
  });
});

describe("self-drawn tooltip on the bar (SPEC-001 AC-001-75..98)", () => {
  const rectOf = { x: 6, y: 4, width: 28, height: 28 };

  it("AC-001-75: the pointer resting 500 ms on ▶ makes one tooltip_show with its title and rectangle", async () => {
    render(Page);
    const btn = screen.getByTestId("toolbar-main");
    await waitFor(() => expect(btn.getAttribute("title")).toContain("⌘⇧T"));
    await waitFor(() => expect(handlers["tooltip://pointer"]).toBeDefined());
    btn.getBoundingClientRect = () => ({ ...rectOf }) as DOMRect;
    document.elementFromPoint = () => btn;
    vi.useFakeTimers();
    try {
      handlers["tooltip://pointer"]({ payload: { x: 20, y: 18 } });
      await vi.advanceTimersByTimeAsync(499);
      expect(calls("tooltip_show")).toHaveLength(0);
      await vi.advanceTimersByTimeAsync(1);
      expect(calls("tooltip_show")).toHaveLength(1);
      expect(calls("tooltip_show")[0][1]).toEqual({ text: "Bắt đầu dịch (⌘⇧T)", anchor: rectOf });
      expect(btn.hasAttribute("data-hover")).toBe(true); // AC-001-95
    } finally {
      vi.useRealTimers();
    }
  });

  it("AC-001-97: every button keeps its title and aria-label for assistive technology", async () => {
    render(Page);
    await waitFor(() => expect(screen.getByTestId("toolbar-main").getAttribute("title")).toContain("⌘⇧T"));
    for (const id of ["main", "hold", "copy-source", "copy-translation", "edit", "dismiss"]) {
      const b = screen.getByTestId(`toolbar-${id}`);
      expect(b.getAttribute("title"), id).toBeTruthy();
      expect(b.getAttribute("aria-label"), id).toBeTruthy();
    }
    expect(screen.getByTestId("toolbar-main").getAttribute("title")).toBe("Bắt đầu dịch (⌘⇧T)");
  });

  it("AC-001-95: the hover background is declared for `:hover` and `[data-hover]` alike", () => {
    const css = readFileSync(SRC, "utf8");
    for (const sel of [".btn", ".btn.on", ".btn.primary"]) {
      const esc = sel.replace(/\./g, "\\.");
      expect(css, sel).toMatch(
        new RegExp(
          `${esc}:hover:not\\(:disabled\\),\\s*${esc}:global\\(\\[data-hover\\]\\):not\\(:disabled\\)`,
        ),
      );
    }
  });
});
