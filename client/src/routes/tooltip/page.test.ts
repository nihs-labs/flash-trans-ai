// Self-drawn tooltip page (SPEC-001 AC-001-80, 82, 96, 97, 98).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { cleanup, render, screen, waitFor } from "@testing-library/svelte";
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

const SRC = readFileSync(join(process.cwd(), "src/routes/tooltip/+page.svelte"), "utf8");
const TOKENS = readFileSync(join(process.cwd(), "src/lib/design/tokens.css"), "utf8");

let readyHadListener = false;
let pending: { seq: number; text: string } | null = null;

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd !== "tooltip_ready") return undefined;
    readyHadListener = handlers["tooltip://text"] !== undefined;
    return pending;
  });
  pending = null;
  for (const k of Object.keys(handlers)) delete handlers[k];
  // happy-dom has no layout: pretend the text is 8 px per character, wrapped at 280 px.
  Element.prototype.getBoundingClientRect = function (this: Element) {
    const len = this.textContent?.length ?? 0;
    const w = Math.min(280, len * 8 + 16);
    const lines = Math.ceil((len * 8 + 16) / 280);
    return { x: 0, y: 0, width: w, height: lines * 16 + 8 } as DOMRect;
  };
});
afterEach(() => cleanup());

const measured = () => invoke.mock.calls.filter(([c]) => c === "tooltip_measured");

describe("tooltip page", () => {
  it("AC-001-96: renders the text of `tooltip://text`, measures it and answers with its sequence and size", async () => {
    render(Page);
    await waitFor(() => expect(handlers["tooltip://text"]).toBeDefined());
    handlers["tooltip://text"]({ payload: { seq: 7, text: "Chép bản dịch (⌘⌥⇧T)" } });
    await waitFor(() => expect(measured()).toHaveLength(1));
    expect(screen.getByTestId("tooltip-text").textContent).toBe("Chép bản dịch (⌘⌥⇧T)");
    expect(measured()[0][1]).toEqual({ seq: 7, w: 8 * 20 + 16, h: 24 });
    // A 120-character text: wraps at 280 px, whole text kept (never cut, no "…").
    const long = "từ ".repeat(40).slice(0, 120);
    handlers["tooltip://text"]({ payload: { seq: 8, text: long } });
    await waitFor(() => expect(measured()).toHaveLength(2));
    expect(screen.getByTestId("tooltip-text").textContent).toBe(long);
    expect(measured()[1][1].w).toBeLessThanOrEqual(280);
    expect(SRC).toMatch(/max-width:\s*280px/);
    expect(SRC).not.toMatch(/text-overflow|ellipsis|line-clamp/);
    expect(SRC).toMatch(/font-size:\s*12px/);
  });

  it("AC-001-91: a request made before the page was ready is pulled on mount and measured", async () => {
    pending = { seq: 3, text: "Bắt đầu dịch (⌘⇧T)" };
    render(Page);
    await waitFor(() => expect(measured()).toHaveLength(1));
    expect(measured()[0][1].seq).toBe(3);
    expect(invoke.mock.calls.some(([c]) => c === "tooltip_ready")).toBe(true);
    expect(readyHadListener, "listen is awaited before the pull").toBe(true);
  });

  it("AC-001-96: colours, radius, shadow and font come from tokens.css only; contrast >= 4.5 in both themes", () => {
    expect(SRC).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(SRC).not.toMatch(/\b(rgb|hsl)a?\(/);
    expect(SRC).toMatch(/background:\s*var\(--ink\)/);
    expect(SRC).toMatch(/color:\s*var\(--on-ink\)/);
    expect(SRC).toMatch(/box-shadow:\s*var\(--shadow\)/);
    expect(SRC).toMatch(/border-radius:\s*var\(--radius-xs\)/);
    expect(TOKENS).toMatch(/--radius-xs:\s*6px/);
    expect(SRC).toMatch(/font-family:\s*var\(--font-sans\)/);
    const lum = (hex: string) => {
      const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
      const f = (v: number) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
      return 0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2]);
    };
    const contrast = (a: string, b: string) => {
      const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
      return (hi + 0.05) / (lo + 0.05);
    };
    const block = (sel: string) =>
      TOKENS.slice(TOKENS.indexOf(sel), TOKENS.indexOf("}", TOKENS.indexOf(sel)));
    for (const sel of [":root {", ':root[data-theme="dark"] {']) {
      const b = block(sel);
      const ink = b.match(/--ink:\s*(#[0-9a-fA-F]{6})/)![1];
      const onInk = b.match(/--on-ink:\s*(#[0-9a-fA-F]{6})/)![1];
      expect(contrast(ink, onInk), sel).toBeGreaterThanOrEqual(4.5);
    }
    // The two themes swap the pair, so the tooltip inverts with the theme.
    expect(block(":root {")).not.toBe(block(':root[data-theme="dark"] {'));
  });

  it("AC-001-82: the page has no mouse / pointer / key handler, so clicks fall through to the window below", () => {
    expect(SRC).not.toMatch(/\bon(click|pointer\w*|mouse\w*|key\w*|focus|touch\w*)\b/i);
    expect(SRC).not.toMatch(/addEventListener/);
    expect(SRC).toMatch(/pointer-events:\s*none/);
    render(Page);
    const root = screen.getByTestId("tooltip-root");
    expect(root.getAttributeNames().filter((n) => n.startsWith("on"))).toEqual([]);
  });

  it("AC-001-97: the page root is hidden from the accessibility tree and takes no focus", () => {
    render(Page);
    expect(screen.getByTestId("tooltip-root").getAttribute("aria-hidden")).toBe("true");
    expect(document.querySelectorAll("[tabindex], button, a, input").length).toBe(0);
  });

  it("AC-001-98: the page shows exactly the text it was sent and logs nothing", async () => {
    const spy = vi.spyOn(console, "log").mockImplementation(() => {});
    render(Page);
    await waitFor(() => expect(handlers["tooltip://text"]).toBeDefined());
    handlers["tooltip://text"]({ payload: { seq: 1, text: "Chép chữ gốc" } });
    await waitFor(() => expect(measured()).toHaveLength(1));
    expect(screen.getByTestId("tooltip-text").textContent).toBe("Chép chữ gốc");
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });
});
