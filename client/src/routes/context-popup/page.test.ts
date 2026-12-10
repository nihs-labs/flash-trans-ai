// Popup to edit the translation context (SPEC-038 AC-038-31..54, 64, 80).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import userEvent from "@testing-library/user-event";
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
import { settings, type Settings } from "$lib/settings.svelte";

const SRC = join(process.cwd(), "src/routes/context-popup/+page.svelte");
const EDITOR = join(process.cwd(), "src/lib/components/ContextEditor.svelte");
const BAIT = "NGU_CANH_MOI_日本語_838";

const SETTINGS = {
  appearance: { theme: "system", frame_color: "" },
  overlay: { bg_color: "", text_color: "", background_opacity: 85 },
} as unknown as Settings;

const PRESETS = [
  { id: "subtitles", label: "Phụ đề phim", text: "Phụ đề phim / anime." },
  { id: "game", label: "Game", text: "Chữ trong game." },
  { id: "tech", label: "Tài liệu kỹ thuật / IT", text: "Tài liệu kỹ thuật." },
  { id: "uiux", label: "Thiết kế giao diện (UI/UX)", text: "Thiết kế giao diện." },
];

let ctx = { text: "Phim tình cảm", recent: ["Game nhập vai", "Tài liệu IT"] as string[] };
let draft: string | null = null;
let setError: unknown = null;

function emit(name: string, payload: unknown) {
  const h = handlers[name];
  if (!h) throw new Error(`no listener for ${name}`);
  h({ payload });
}
const calls = (name: string) => invoke.mock.calls.filter(([c]) => c === name);
const box = () => screen.getByRole("textbox") as HTMLTextAreaElement;

async function mount() {
  render(Page);
  await vi.waitFor(() => expect(handlers["context://popup-flush"]).toBeDefined());
  await vi.advanceTimersByTimeAsync(0);
}

beforeEach(() => {
  vi.useFakeTimers();
  for (const k of Object.keys(handlers)) if (k.startsWith("context://")) delete handlers[k];
  ctx = { text: "Phim tình cảm", recent: ["Game nhập vai", "Tài liệu IT"] };
  draft = null;
  setError = null;
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string, args?: { text?: string }) => {
    if (cmd === "settings_get") return SETTINGS;
    if (cmd === "context_get") return ctx;
    if (cmd === "context_presets") return PRESETS;
    if (cmd === "context_draft_get") return draft;
    if (cmd === "context_set") {
      if (setError) throw setError;
      return { text: args?.text ?? "", recent: [] };
    }
    return undefined;
  });
  settings.set(structuredClone(SETTINGS));
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("context popup", () => {
  it("AC-038-31: opens with the saved context, caret at the end, box focused", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).toBe("Phim tình cảm"));
    await vi.waitFor(() => expect(document.activeElement).toBe(box()));
    expect(box().selectionStart).toBe("Phim tình cảm".length);
    expect(box().selectionEnd).toBe("Phim tình cảm".length);
  });

  it("AC-038-36: a dialog with a title, a counter for the box and a closed Tab cycle", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    const dlg = screen.getByRole("dialog");
    const title = document.getElementById(dlg.getAttribute("aria-labelledby") ?? "");
    expect(title?.textContent).toBe("Ngữ cảnh dịch");
    const counter = document.getElementById(box().getAttribute("aria-describedby") ?? "");
    expect(counter?.textContent?.trim()).toBe(`${[..."Phim tình cảm"].length}/500`);
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    await vi.waitFor(() => expect(document.activeElement).toBe(box()));
    const order: string[] = [];
    for (let i = 0; i < 9; i++) {
      await user.tab();
      const el = document.activeElement as HTMLElement;
      order.push(el.tagName === "TEXTAREA" ? "box" : (el.textContent ?? "").trim());
    }
    expect(order.slice(0, 7)).toEqual([
      "Phụ đề phim",
      "Game",
      "Tài liệu kỹ thuật / IT",
      "Thiết kế giao diện (UI/UX)",
      "Gần đây (2)",
      "Huỷ",
      "Lưu",
    ]);
    expect(order[7]).toBe("box"); // wraps around: never leaves the popup
    expect(order[8]).toBe("Phụ đề phim");
  });

  it("AC-038-40: title, 3-row box with placeholder, counter, presets, recent list, Huỷ / Lưu, privacy line", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    expect(box().getAttribute("rows")).toBe("3");
    expect(box().getAttribute("placeholder")).toMatch(/^Ví dụ: Đây là tài liệu thiết kế màn hình A/);
    for (const p of PRESETS) expect(screen.getByRole("button", { name: p.label })).toBeInTheDocument();
    const recent = screen.getByRole("button", { name: "Gần đây (2)" });
    await fireEvent.click(recent);
    expect(screen.getByRole("button", { name: "Game nhập vai" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Huỷ" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Lưu" })).toBeInTheDocument();
    expect(screen.getByText("Chỉ lưu trên máy này")).toBeInTheDocument();
  });

  it("AC-038-40: the recent button is hidden when there are no recent entries", async () => {
    ctx = { text: "", recent: [] };
    await mount();
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Game" })).toBeInTheDocument());
    expect(screen.queryByRole("button", { name: /^Gần đây/ })).toBeNull();
  });

  it("AC-038-41: typing for 10 s saves nothing", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    for (const v of ["G", "Ga", "Gam", "Game"]) {
      await fireEvent.input(box(), { target: { value: v } });
      await vi.advanceTimersByTimeAsync(2500);
    }
    expect(calls("context_set")).toHaveLength(0);
  });

  it("AC-038-42: Enter saves once, then closes the popup", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "Game nhập vai" } });
    await fireEvent.keyDown(box(), { key: "Enter" });
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
    expect(calls("context_set")).toHaveLength(1);
    expect(calls("context_set")[0][1]).toEqual({ text: "Game nhập vai" });
    // saved first, closed second
    const order = invoke.mock.calls
      .map(([c]) => c)
      .filter((c) => c === "context_set" || c === "context_popup_close");
    expect(order).toEqual(["context_set", "context_popup_close"]);
    expect(calls("context_popup_close")[0][1]).toEqual({ saveText: null });
  });

  it("AC-038-43: Enter while an IME composes neither saves nor closes", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "にほん" } });
    await fireEvent.compositionStart(box());
    await fireEvent.keyDown(box(), { key: "Enter" });
    await fireEvent.keyDown(box(), { key: "Enter", isComposing: true });
    expect(calls("context_set")).toHaveLength(0);
    expect(calls("context_popup_close")).toHaveLength(0);
    await fireEvent.compositionEnd(box());
    await vi.advanceTimersByTimeAsync(0); // the Enter of the IME is over
    await fireEvent.keyDown(box(), { key: "Enter" });
    await vi.waitFor(() => expect(calls("context_set")).toHaveLength(1));
  });

  it("AC-038-44: a focus-loss request saves like Enter (one context_set) and closes", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "Game nhập vai" } });
    emit("context://popup-flush", null);
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
    expect(calls("context_set")).toHaveLength(1);
    expect(calls("context_popup_close")[0][1]).toEqual({ saveText: null });
  });

  it("AC-038-45: Esc and Huỷ close without saving", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "bỏ" } });
    await fireEvent.keyDown(box(), { key: "Escape" });
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
    await fireEvent.click(screen.getByRole("button", { name: "Huỷ" }));
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(2));
    expect(calls("context_set")).toHaveLength(0);
  });

  it("AC-038-46: Esc while composing does not close the popup", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.compositionStart(box());
    await fireEvent.keyDown(box(), { key: "Escape" });
    await fireEvent.keyDown(box(), { key: "Escape", isComposing: true });
    expect(calls("context_popup_close")).toHaveLength(0);
  });

  it("AC-038-47: unchanged text (after trim) is never saved, the popup still closes", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "  Phim tình cảm  " } });
    await fireEvent.keyDown(box(), { key: "Enter" });
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
    await fireEvent.click(screen.getByRole("button", { name: "Lưu" }));
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(2));
    emit("context://popup-flush", null);
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(3));
    expect(calls("context_set")).toHaveLength(0);
  });

  it("AC-038-48: Shift+Enter is a new line: nothing saved, nothing closed", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.keyDown(box(), { key: "Enter", shiftKey: true });
    expect(calls("context_set")).toHaveLength(0);
    expect(calls("context_popup_close")).toHaveLength(0);
  });

  it("AC-038-49: a 520-code-point paste with emoji is cut to 500 and says so for 3000 ms", async () => {
    ctx = { text: "", recent: [] };
    await mount();
    await vi.waitFor(() => expect(screen.getByRole("button", { name: "Game" })).toBeInTheDocument());
    const pasted = "😀".repeat(20) + "a".repeat(500);
    await fireEvent.input(box(), { target: { value: pasted } });
    expect([...box().value]).toHaveLength(500);
    expect(box().value.startsWith("😀".repeat(20))).toBe(true);
    expect(screen.getByText("Đã cắt còn 500 ký tự")).toBeInTheDocument();
    await vi.advanceTimersByTimeAsync(2999);
    expect(screen.queryByText("Đã cắt còn 500 ký tự")).not.toBeNull();
    await vi.advanceTimersByTimeAsync(1);
    expect(screen.queryByText("Đã cắt còn 500 ký tự")).toBeNull();
    await fireEvent.input(box(), { target: { value: box().value + "zzz" } });
    expect([...box().value]).toHaveLength(500);
  });

  it("AC-038-50: a preset or a recent entry fills the box, focuses it, and saves nothing yet", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.click(screen.getByRole("button", { name: "Game" }));
    expect(box().value).toBe("Chữ trong game.");
    await vi.waitFor(() => expect(document.activeElement).toBe(box()));
    expect(box().selectionStart).toBe(box().value.length);
    await fireEvent.click(screen.getByRole("button", { name: "Gần đây (2)" }));
    await fireEvent.click(screen.getByRole("button", { name: "Tài liệu IT" }));
    expect(box().value).toBe("Tài liệu IT");
    expect(calls("context_set")).toHaveLength(0);
  });

  it("AC-038-51: an empty box clears the context", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "" } });
    await fireEvent.keyDown(box(), { key: "Enter" });
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
    expect(calls("context_set")[0][1]).toEqual({ text: "" });
  });

  it("AC-038-52: a failed save keeps the popup open with a fixed message and the text", async () => {
    setError = "đường dẫn /opt/x/secret.json: permission denied";
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "Game nhập vai" } });
    await fireEvent.keyDown(box(), { key: "Enter" });
    const alert = await vi.waitFor(() => screen.getByRole("alert"));
    expect(alert.textContent).toBe("Không lưu được ngữ cảnh. Thử lại.");
    expect(document.body.innerHTML).not.toContain("secret.json");
    expect(box().value).toBe("Game nhập vai");
    expect(calls("context_popup_close")).toHaveLength(0);
    // Retry works once the file is writable again.
    setError = null;
    await fireEvent.click(screen.getByRole("button", { name: "Lưu" }));
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
  });

  it("AC-038-53: when the save on focus loss fails the text goes to Rust as a draft and the popup closes", async () => {
    setError = "boom";
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: BAIT } });
    emit("context://popup-flush", null);
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
    expect(calls("context_popup_close")[0][1]).toEqual({ saveText: BAIT });
  });

  it("AC-038-53: reopening shows the unsaved draft instead of the saved text", async () => {
    draft = "Bản nháp chưa lưu";
    await mount();
    await vi.waitFor(() => expect(box().value).toBe("Bản nháp chưa lưu"));
  });

  it("AC-038-64: a change made elsewhere does not touch what is being edited", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "đang sửa" } });
    ctx = { text: "do ContextPanel", recent: [] };
    // The popup does not subscribe to context://changed at all, so it cannot be overwritten.
    expect(handlers["context://changed"]).toBeUndefined();
    const reads = calls("context_get").length;
    await vi.advanceTimersByTimeAsync(100);
    expect(calls("context_get")).toHaveLength(reads);
    expect(box().value).toBe("đang sửa");
    await fireEvent.keyDown(box(), { key: "Enter" });
    await vi.waitFor(() => expect(calls("context_set")).toHaveLength(1)); // this save wins
    expect(calls("context_set")[0][1]).toEqual({ text: "đang sửa" });
  });

  it("AC-038-20 / AC-036-68 / AC-038-21 / AC-036-58: tokens only, no hex, no icon library; the frame colour follows settings (AC-038-21)", async () => {
    for (const file of [SRC, EDITOR]) {
      const src = readFileSync(file, "utf8").replace(/<!--[\s\S]*?-->/g, "");
      expect(src.slice(src.indexOf("<style>"))).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
      expect(src).not.toMatch(/lucide|heroicons|fontawesome/i);
    }
    const style = readFileSync(SRC, "utf8");
    for (const v of ["--paper", "--ink", "--frame-color", "--frame-halo", "--focus"]) {
      expect(style).toContain(`var(${v})`);
    }
    expect(style.slice(style.indexOf("<style>"))).not.toMatch(/var\(--amber\)/); // AC-036-68
    await mount();
    await vi.waitFor(() => expect(handlers["settings://changed"]).toBeDefined());
    emit("settings://changed", { ...SETTINGS, appearance: { theme: "system", frame_color: "#00b7ff" } });
    await vi.advanceTimersByTimeAsync(100);
    expect(document.documentElement.style.getPropertyValue("--frame-color")).toBe("#00b7ff");
  });

  it("AC-038-80: neither logs nor errors shown contain the context text", async () => {
    const spies = (["log", "warn", "error", "info", "debug"] as const).map((k) =>
      vi.spyOn(console, k).mockImplementation(() => {}),
    );
    setError = `fail ${BAIT}`;
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: BAIT } });
    await fireEvent.keyDown(box(), { key: "Enter" });
    await vi.waitFor(() => screen.getByRole("alert"));
    expect(screen.getByRole("alert").textContent).not.toContain("NGU_CANH");
    for (const s of spies) expect(JSON.stringify(s.mock.calls)).not.toContain("NGU_CANH");
    spies.forEach((s) => s.mockRestore());
  });

  it("AC-038-81: the popup route never touches the network or reports", () => {
    for (const file of [SRC, EDITOR, join(process.cwd(), "src-tauri/src/region/context_button.rs")]) {
      expect(readFileSync(file, "utf8")).not.toMatch(
        /fetch\(|reqwest|crate::net|tauri_plugin_updater|reports?\b/,
      );
    }
  });
});

describe("context popup robustness", () => {
  it("AC-038-43: WebKit order (compositionend, then Enter with keyCode 229) does not save", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "にほん" } });
    await fireEvent.compositionStart(box());
    await fireEvent.compositionEnd(box()); // WebKit ends the composition first ...
    await fireEvent.keyDown(box(), { key: "Enter", keyCode: 229 }); // ... then reports the Enter
    await fireEvent.keyDown(box(), { key: "Enter" }); // same tick: still the IME's Enter
    expect(calls("context_set")).toHaveLength(0);
    expect(calls("context_popup_close")).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(0);
    await fireEvent.keyDown(box(), { key: "Enter" }); // the user's own Enter
    await vi.waitFor(() => expect(calls("context_set")).toHaveLength(1));
  });

  it("AC-038-46: Esc right after compositionend does not close the popup either", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.compositionStart(box());
    await fireEvent.compositionEnd(box());
    await fireEvent.keyDown(box(), { key: "Escape", keyCode: 229 });
    expect(calls("context_popup_close")).toHaveLength(0);
  });

  it("AC-038-44: a save-and-close request during a running save is done right after, never dropped", async () => {
    let release: (v: unknown) => void = () => {};
    invoke.mockImplementation(async (cmd: string, args?: { text?: string }) => {
      if (cmd === "context_get") return ctx;
      if (cmd === "context_presets") return PRESETS;
      if (cmd === "context_draft_get") return draft;
      if (cmd === "context_set")
        return new Promise((r) => (release = () => r({ text: args?.text ?? "", recent: [] })));
      return undefined;
    });
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: "Game nhập vai" } });
    await fireEvent.keyDown(box(), { key: "Enter" }); // save running
    emit("context://popup-flush", null); // focus lost meanwhile
    expect(calls("context_popup_close")).toHaveLength(0);
    release(null);
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
    expect(calls("context_set")).toHaveLength(1); // saved once, not twice
    expect(calls("context_popup_close")[0][1]).toEqual({ saveText: null });
  });

  it("AC-038-44: a save that fails while a flush is waiting hands the text to Rust as a draft", async () => {
    let fail: (e: unknown) => void = () => {};
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "context_get") return ctx;
      if (cmd === "context_presets") return PRESETS;
      if (cmd === "context_draft_get") return draft;
      if (cmd === "context_set") return new Promise((_, rej) => (fail = rej));
      return undefined;
    });
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.input(box(), { target: { value: BAIT } });
    await fireEvent.keyDown(box(), { key: "Enter" });
    emit("context://popup-flush", null);
    fail("disk full");
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
    expect(calls("context_popup_close")[0][1]).toEqual({ saveText: BAIT });
  });

  it("AC-038-45: Esc on a preset button (outside the box) cancels too", async () => {
    await mount();
    await vi.waitFor(() => expect(box().value).not.toBe(""));
    await fireEvent.keyDown(screen.getByRole("button", { name: "Game" }), { key: "Escape" });
    await vi.waitFor(() => expect(calls("context_popup_close")).toHaveLength(1));
    expect(calls("context_set")).toHaveLength(0);
  });
});
