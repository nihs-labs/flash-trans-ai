// Context button next to the frame (SPEC-038 AC-038-11..22, 29, 35, 53, 61, 66, 80, 85).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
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
import { ICONS } from "$lib/icons/paths";
import { settings, type Settings } from "$lib/settings.svelte";

const SRC = join(process.cwd(), "src/routes/context-button/+page.svelte");
const BAIT = "NGU_CANH_MOI_日本語_838";

let ctx = { text: "", recent: [] as string[] };
let support: { supported: boolean; reason: string | null } = { supported: true, reason: null };
let os = "macos";

const SETTINGS = {
  appearance: { theme: "system", frame_color: "" },
  overlay: { bg_color: "", text_color: "", background_opacity: 85 },
  shortcuts: { edit_context: "" },
} as unknown as Settings;

function emit(name: string, payload: unknown) {
  const h = handlers[name];
  if (!h) throw new Error(`no listener for ${name}`);
  h({ payload });
}
const calls = (name: string) => invoke.mock.calls.filter(([c]) => c === name);
const btn = () => screen.getByTestId("context-button");

async function mount() {
  render(Page);
  // Fake timers only: let the mocked `invoke` / `listen` promises settle.
  for (let i = 0; i < 6; i++) await vi.advanceTimersByTimeAsync(0);
  expect(handlers["context://changed"]).toBeDefined();
}

beforeEach(() => {
  vi.useFakeTimers();
  for (const k of Object.keys(handlers)) if (k.startsWith("context://")) delete handlers[k];
  ctx = { text: "", recent: [] };
  support = { supported: true, reason: null };
  os = "macos";
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "settings_get") return SETTINGS;
    if (cmd === "app_info") return { name: "x", version: "1", languages: [], os, cpu_cores: 4 };
    if (cmd === "context_get") return ctx;
    if (cmd === "context_support") return support;
    if (cmd === "context_popup_open") return true;
    return undefined;
  });
  settings.set(structuredClone(SETTINGS));
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("context button", () => {
  it("AC-038-15: a button with the note icon, labels, popup hint and no dot when the context is empty", async () => {
    await mount();
    const b = btn();
    expect(b.tagName).toBe("BUTTON");
    expect(b.getAttribute("aria-label")).toBe("Ngữ cảnh dịch");
    expect(b.getAttribute("aria-haspopup")).toBe("dialog");
    expect(b.getAttribute("aria-expanded")).toBe("false");
    expect(b.getAttribute("title")).toBe("Ngữ cảnh dịch");
    expect(b.dataset.hasContext).toBeUndefined();
    const svg = b.querySelector("svg");
    expect(svg?.getAttribute("data-icon")).toBe("note");
    expect(svg?.getAttribute("width")).toBe("14");
    expect(ICONS.note).toBeDefined();
  });

  it("AC-038-15: the title carries the shortcut when one is assigned, per OS", async () => {
    settings.set({ ...structuredClone(SETTINGS), shortcuts: { edit_context: "CmdOrCtrl+Alt+K" } } as never);
    await mount();
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().getAttribute("title")).toMatch(/^Ngữ cảnh dịch \(.+\)$/);
    expect(btn().getAttribute("title")).toContain("⌘");
    cleanup();
    os = "windows";
    settings.set({ ...structuredClone(SETTINGS), shortcuts: { edit_context: "CmdOrCtrl+Alt+K" } } as never);
    await mount();
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().getAttribute("title")).toBe("Ngữ cảnh dịch (Ctrl+Alt+K)");
  });

  it("AC-038-16: a context in use shows a 6 px dot and never puts the text in the title", async () => {
    ctx = { text: BAIT, recent: [] };
    await mount();
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().dataset.hasContext).toBe("true");
    expect(btn().getAttribute("aria-label")).toBe("Ngữ cảnh dịch (đang dùng)");
    expect(btn().querySelector(".dot")).not.toBeNull();
    expect(btn().getAttribute("title")).not.toContain("NGU_CANH");
    expect(document.title).not.toContain("NGU_CANH");
    expect(readFileSync(SRC, "utf8")).toMatch(/width:\s*6px;[\s\S]*height:\s*6px/);
  });

  it("AC-038-17: the dot follows context://changed in the same tick without reading the context", async () => {
    await mount();
    const before = calls("context_get").length;
    emit("context://changed", { has_text: true, supported: true, reason: null });
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().dataset.hasContext).toBe("true");
    emit("context://changed", { has_text: false, supported: true, reason: null });
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().dataset.hasContext).toBeUndefined();
    expect(calls("context_get")).toHaveLength(before);
  });

  it("AC-038-18: a model without context disables the button and a click opens nothing", async () => {
    support = { supported: false, reason: "model" };
    await mount();
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().getAttribute("aria-disabled")).toBe("true");
    expect(btn().getAttribute("title")).toBe(
      "Model đang dùng (TranslateGemma) không nhận ngữ cảnh. Chọn model khác trong Thư viện để dùng.",
    );
    expect(readFileSync(SRC, "utf8")).toMatch(/opacity:\s*0\.4/);
    await fireEvent.click(btn());
    expect(calls("context_popup_open")).toHaveLength(0);
  });

  // SPEC-029 is not in the app yet: the two remote reasons come from the same table.
  it.skip("AC-038-19: remote reasons give their own title (chờ SPEC-029: máy chủ AI nội bộ chưa có trong app)", async () => {
    for (const [reason, title] of [
      ["remote_prompt", "Kiểu prompt của máy chủ AI nội bộ không dùng ngữ cảnh."],
      ["remote_off", "Đang tắt gửi ngữ cảnh tới máy chủ AI nội bộ (Cài đặt › Máy chủ AI nội bộ)."],
    ] as const) {
      cleanup();
      support = { supported: false, reason };
      await mount();
      expect(btn().getAttribute("title")).toBe(title);
      expect(btn().getAttribute("aria-disabled")).toBe("true");
    }
  });

  it("AC-038-66: context://changed with supported=false disables the open button without reopening it", async () => {
    await mount();
    expect(btn().getAttribute("aria-disabled")).toBeNull();
    emit("context://changed", { has_text: false, supported: false, reason: "model" });
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().getAttribute("aria-disabled")).toBe("true");
    emit("context://changed", { has_text: false, supported: true, reason: null });
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().getAttribute("aria-disabled")).toBeNull();
  });

  it("AC-038-29: a click calls context_popup_open once and the button reads expanded", async () => {
    await mount();
    await fireEvent.click(btn());
    expect(calls("context_popup_open")).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().getAttribute("aria-expanded")).toBe("true");
  });

  it("AC-038-35: a click right after the popup closed does not reopen it", async () => {
    await mount();
    await fireEvent.click(btn());
    emit("context://popup", { open: false }); // closed by the focus loss of this very click
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().getAttribute("aria-expanded")).toBe("false");
    await fireEvent.click(btn());
    expect(calls("context_popup_open")).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(300);
    await fireEvent.click(btn());
    expect(calls("context_popup_open")).toHaveLength(2);
  });

  it("AC-038-53: a failed save marks the button for 5000 ms and a click retries", async () => {
    await mount();
    emit("context://failed", { kind: "save" });
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().dataset.error).toBe("save");
    expect(btn().getAttribute("title")).toBe("Không lưu được ngữ cảnh — bấm để thử lại");
    await vi.advanceTimersByTimeAsync(4999);
    expect(btn().dataset.error).toBe("save");
    await vi.advanceTimersByTimeAsync(1);
    expect(btn().dataset.error).toBeUndefined();
    emit("context://failed", { kind: "save" });
    await vi.advanceTimersByTimeAsync(0);
    await fireEvent.click(btn());
    expect(calls("context_popup_open")).toHaveLength(1);
    expect(btn().dataset.error).toBeUndefined();
  });

  it("AC-038-85: a popup that could not be created marks the button for 5000 ms and tries again on click", async () => {
    await mount();
    emit("context://failed", { kind: "open" });
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().dataset.error).toBe("open");
    expect(btn().getAttribute("title")).toBe("Không mở được ô ngữ cảnh");
    await vi.advanceTimersByTimeAsync(5000);
    expect(btn().dataset.error).toBeUndefined();
    await fireEvent.click(btn());
    expect(calls("context_popup_open")).toHaveLength(1);
  });

  it("AC-038-85: an open command that throws shows the same error", async () => {
    await mount();
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "context_popup_open") throw new Error("boom with /secret/path");
      return undefined;
    });
    await fireEvent.click(btn());
    await vi.advanceTimersByTimeAsync(0);
    expect(btn().dataset.error).toBe("open");
    expect(btn().getAttribute("title")).not.toContain("secret");
  });

  it("AC-038-11: idle button has no repeating timer, no polling and no animation", async () => {
    const setI = vi.spyOn(globalThis, "setInterval");
    const setT = vi.spyOn(globalThis, "setTimeout");
    await mount();
    const startedIdle = setT.mock.calls.length;
    await vi.advanceTimersByTimeAsync(60_000);
    expect(setI).not.toHaveBeenCalled();
    expect(setT.mock.calls.length).toBe(startedIdle); // nothing re-arms itself
    expect(vi.getTimerCount()).toBe(0);
    const src = readFileSync(SRC, "utf8").replace(/<!--[\s\S]*?-->/g, "");
    expect(src).not.toMatch(/animation|@keyframes|setInterval|requestAnimationFrame/);
    const cmds = invoke.mock.calls.map(([c]) => c);
    expect(cmds.filter((c) => c === "context_get")).toHaveLength(1);
    setI.mockRestore();
    setT.mockRestore();
  });

  it("AC-038-20 / AC-036-68: colours come only from tokens, no hex, no icon library", () => {
    const src = readFileSync(SRC, "utf8").replace(/<!--[\s\S]*?-->/g, "");
    const style = src.slice(src.indexOf("<style>"));
    expect(style).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    for (const v of ["--paper", "--ink", "--frame-color", "--frame-halo", "--focus"]) {
      expect(style).toContain(`var(${v})`);
    }
    expect(style).not.toMatch(/var\(--amber\)/); // AC-036-68
    expect(src).not.toMatch(/data-busy|busy\./); // no busy indicator on this button
    expect(src).toContain('from "$lib/icons/Icon.svelte"');
    expect(src).not.toMatch(/lucide|heroicons|fontawesome/i);
  });

  it("AC-038-21 / AC-036-58: applies a new frame colour from settings://changed in the same tick", async () => {
    await mount();
    expect(handlers["settings://changed"]).toBeDefined();
    emit("settings://changed", { ...SETTINGS, appearance: { theme: "system", frame_color: "#00b7ff" } });
    await vi.advanceTimersByTimeAsync(100);
    expect(document.documentElement.style.getPropertyValue("--frame-color")).toBe("#00b7ff");
  });

  it("AC-038-22: the whole window is the click target, at least 24 x 24", () => {
    const style = readFileSync(SRC, "utf8");
    expect(style).toMatch(/width:\s*100vw/);
    expect(style).toMatch(/height:\s*100vh/);
    expect(style).toMatch(/min-width:\s*24px/);
    expect(style).toMatch(/min-height:\s*24px/);
  });

  it("AC-038-80: nothing logged or rendered contains the context text", async () => {
    const spies = (["log", "warn", "error", "info", "debug"] as const).map((k) =>
      vi.spyOn(console, k).mockImplementation(() => {}),
    );
    ctx = { text: BAIT, recent: [BAIT] };
    await mount();
    emit("context://failed", { kind: "save" });
    await vi.advanceTimersByTimeAsync(0);
    for (const s of spies) expect(JSON.stringify(s.mock.calls)).not.toContain("NGU_CANH");
    expect(document.body.innerHTML).not.toContain("NGU_CANH");
    spies.forEach((s) => s.mockRestore());
  });

  it("AC-038-81: the route never touches the network or reports", () => {
    for (const file of [SRC, join(process.cwd(), "src-tauri/src/region/context_button.rs")]) {
      expect(readFileSync(file, "utf8")).not.toMatch(
        /fetch\(|reqwest|crate::net|tauri_plugin_updater|reports?\b/,
      );
    }
  });
});
