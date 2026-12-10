// ContextPanel on the Translate page stays in sync with the popup on the frame
// and takes "supported" from the backend (SPEC-038 AC-038-62, 63, 67, 93).
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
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

import ContextPanel from "./ContextPanel.svelte";

let ctx = { text: "Phim", recent: ["Game"] as string[] };
let support: { supported: boolean; reason: string | null } = { supported: true, reason: null };

const calls = (name: string) => invoke.mock.calls.filter(([c]) => c === name);
const box = () => screen.getByRole("textbox") as HTMLTextAreaElement;
const emit = (name: string, payload: unknown) => handlers[name]?.({ payload });

async function mount() {
  render(ContextPanel);
  await waitFor(() => expect(handlers["context://changed"]).toBeDefined());
  await waitFor(() => expect(box().value).toBe(ctx.text));
}

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  for (const k of Object.keys(handlers)) delete handlers[k];
  ctx = { text: "Phim", recent: ["Game"] };
  support = { supported: true, reason: null };
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string, args?: { text?: string }) => {
    if (cmd === "context_get") return ctx;
    if (cmd === "context_presets") return [{ id: "game", label: "Game", text: "Chữ trong game." }];
    if (cmd === "context_support") return support;
    if (cmd === "context_set") return { text: args?.text ?? "", recent: [] };
    return undefined;
  });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("context panel sync", () => {
  it("AC-038-62: an idle panel reloads the context when another window saves", async () => {
    await mount();
    expect(calls("context_get")).toHaveLength(1);
    ctx = { text: "Game nhập vai", recent: ["Phim", "Game"] };
    emit("context://changed", { has_text: true, supported: true, reason: null });
    await vi.advanceTimersByTimeAsync(100);
    await waitFor(() => expect(box().value).toBe("Game nhập vai"));
    expect(calls("context_get")).toHaveLength(2);
    await fireEvent.click(screen.getByText(/Ngữ cảnh gần đây \(2\)/));
    expect(screen.getByRole("button", { name: "Phim" })).toBeInTheDocument();
  });

  it("AC-038-63: a focused panel or a pending save is never overwritten", async () => {
    await mount();
    await fireEvent.focusIn(screen.getByTestId("context-panel"));
    ctx = { text: "từ popup", recent: [] };
    emit("context://changed", { has_text: true, supported: true, reason: null });
    await vi.advanceTimersByTimeAsync(100);
    expect(calls("context_get")).toHaveLength(1);
    expect(box().value).toBe("Phim");
    // Pending debounce (typing, then focus leaves before the 500 ms are over).
    await fireEvent.input(box(), { target: { value: "đang gõ" } });
    await fireEvent.focusOut(screen.getByTestId("context-panel"));
    emit("context://changed", { has_text: true, supported: true, reason: null });
    await vi.advanceTimersByTimeAsync(100);
    expect(calls("context_get")).toHaveLength(1);
    expect(box().value).toBe("đang gõ");
    // The next save of the panel wins.
    await vi.advanceTimersByTimeAsync(500);
    expect(calls("context_set")[0][1]).toEqual({ text: "đang gõ" });
  });

  it("AC-038-67: the unsupported warning follows context_support, not a model-name test", async () => {
    const table: [{ supported: boolean; reason: string | null }, boolean][] = [
      [{ supported: true, reason: null }, false],
      [{ supported: false, reason: "model" }, true],
      [{ supported: false, reason: "remote_prompt" }, true],
      [{ supported: false, reason: "remote_off" }, true],
    ];
    for (const [s, warns] of table) {
      cleanup();
      support = s;
      await mount();
      await waitFor(() => expect(screen.queryByTestId("context-unsupported") !== null).toBe(warns));
    }
    // And live, through the event.
    cleanup();
    support = { supported: true, reason: null };
    await mount();
    emit("context://changed", { has_text: false, supported: false, reason: "model" });
    await waitFor(() => expect(screen.getByTestId("context-unsupported")).toBeInTheDocument());
  });

  it("AC-038-93: a focus signal from the page puts the caret in the context box", async () => {
    render(ContextPanel, { focusSignal: 1 });
    await waitFor(() => expect(document.activeElement).toBe(box()));
    expect(box().id).toBe("ctx-input");
  });

  it("AC-038-63: a change missed while typing is read as soon as the focus leaves", async () => {
    await mount();
    await fireEvent.focusIn(screen.getByTestId("context-panel"));
    ctx = { text: "từ popup", recent: [] };
    emit("context://changed", { has_text: true, supported: true, reason: null });
    await vi.advanceTimersByTimeAsync(100);
    expect(calls("context_get")).toHaveLength(1);
    await fireEvent.focusOut(screen.getByTestId("context-panel"));
    await waitFor(() => expect(box().value).toBe("từ popup"));
    expect(calls("context_get")).toHaveLength(2);
  });
});
