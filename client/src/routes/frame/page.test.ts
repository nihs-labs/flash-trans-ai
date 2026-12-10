// Region frame window: busy indicator (SPEC-036 §4.2) and colours (§4.3).
import { cleanup, render, screen, waitFor } from "@testing-library/svelte";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
const handlers: Record<string, (e: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb;
    return Promise.resolve(() => {});
  },
}));

import FramePage from "./+page.svelte";
import { busy, busyPhase, HOLD_MS, SHOW_AFTER_MS, type BusyEvent } from "$lib/busy.svelte";
import { settings, type Settings } from "$lib/settings.svelte";

const SETTINGS = {
  appearance: { theme: "system", frame_color: "" },
  overlay: { bg_color: "", text_color: "", background_opacity: 85 },
} as unknown as Settings;

function emit(name: string, payload: unknown) {
  const h = handlers[name];
  if (!h) throw new Error(`no listener for ${name}`);
  h({ payload });
}
const state = (status: string) => emit("pipeline://state", { status, running: true });
const frame = () => screen.getByTestId("region-frame");

async function mount() {
  render(FramePage);
  await vi.advanceTimersByTimeAsync(0); // let the mocked `listen` calls resolve
  expect(handlers["translate://block_chunk"]).toBeDefined();
}

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "settings_get") return SETTINGS;
    throw new Error(cmd);
  });
  settings.set(structuredClone(SETTINGS));
  busy.reset();
  vi.useFakeTimers();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("SPEC-036 busy indicator on the frame", () => {
  it("AC-036-30: work shorter than 300 ms never sets data-busy", async () => {
    await mount();
    const seen: (string | null)[] = [];
    const watch = new MutationObserver(() => seen.push(frame().getAttribute("data-busy")));
    watch.observe(frame(), { attributes: true });
    state("ocr");
    vi.advanceTimersByTime(299);
    state("watching");
    vi.advanceTimersByTime(1000);
    await Promise.resolve();
    expect(frame().hasAttribute("data-busy")).toBe(false);
    expect(seen.filter(Boolean)).toEqual([]);
    watch.disconnect();
  });

  it("AC-036-31: after 300 ms of ocr the frame is `processing`", async () => {
    await mount();
    state("ocr");
    vi.advanceTimersByTime(SHOW_AFTER_MS - 1);
    await Promise.resolve();
    expect(frame().hasAttribute("data-busy")).toBe(false);
    vi.advanceTimersByTime(1);
    await waitFor(() => expect(frame()).toHaveAttribute("data-busy", "processing"));
  });

  it("AC-036-32: ocr then translating does not restart the 300 ms clock", async () => {
    await mount();
    state("ocr");
    vi.advanceTimersByTime(200);
    state("translating");
    vi.advanceTimersByTime(99);
    await Promise.resolve();
    expect(frame().hasAttribute("data-busy")).toBe(false);
    vi.advanceTimersByTime(1);
    await waitFor(() => expect(frame()).toHaveAttribute("data-busy", "processing"));
  });

  it("AC-036-33: the first chunk (or block_chunk) of the current job switches to `receiving` at once", async () => {
    await mount();
    state("ocr");
    emit("pipeline://ocr", { job_id: 7 });
    state("translating");
    vi.advanceTimersByTime(300);
    await waitFor(() => expect(frame()).toHaveAttribute("data-busy", "processing"));
    emit("translate://chunk", { job_id: 7, text_so_far: "Xin" });
    await waitFor(() => expect(frame()).toHaveAttribute("data-busy", "receiving"));

    busy.reset();
    state("ocr");
    emit("pipeline://ocr", { job_id: 8 });
    state("translating");
    vi.advanceTimersByTime(300);
    await waitFor(() => expect(frame()).toHaveAttribute("data-busy", "processing"));
    emit("translate://block_chunk", { job_id: 8, index: 0, text_so_far: "Xin" });
    await waitFor(() => expect(frame()).toHaveAttribute("data-busy", "receiving"));
  });

  it("AC-036-34: a chunk of an older job keeps `processing`", async () => {
    await mount();
    state("ocr");
    emit("pipeline://ocr", { job_id: 9 });
    state("translating");
    vi.advanceTimersByTime(300);
    await waitFor(() => expect(frame()).toHaveAttribute("data-busy", "processing"));
    emit("translate://chunk", { job_id: 8, text_so_far: "cũ" });
    await Promise.resolve();
    expect(frame()).toHaveAttribute("data-busy", "processing");
  });

  it("AC-036-35: after a long enough show, each of the four resting states removes it within 100 ms", async () => {
    for (const rest of ["watching", "paused", "idle", "error"]) {
      cleanup();
      busy.reset();
      await mount();
      state("ocr");
      vi.advanceTimersByTime(300 + HOLD_MS + 50);
      await waitFor(() => expect(frame()).toHaveAttribute("data-busy"));
      state(rest);
      vi.advanceTimersByTime(100);
      await waitFor(() => expect(frame().hasAttribute("data-busy"), rest).toBe(false));
    }
  });

  it("AC-036-36: shown for only 100 ms, it stays to 400 ms; coming back busy keeps it", async () => {
    await mount();
    state("ocr");
    vi.advanceTimersByTime(300);
    await waitFor(() => expect(frame()).toHaveAttribute("data-busy"));
    vi.advanceTimersByTime(100);
    state("watching");
    vi.advanceTimersByTime(HOLD_MS - 100 - 1);
    await Promise.resolve();
    expect(frame()).toHaveAttribute("data-busy");
    vi.advanceTimersByTime(1);
    await waitFor(() => expect(frame().hasAttribute("data-busy")).toBe(false));

    // Busy again inside the hold: never removed.
    state("ocr");
    vi.advanceTimersByTime(300);
    await waitFor(() => expect(frame()).toHaveAttribute("data-busy"));
    vi.advanceTimersByTime(100);
    state("watching");
    vi.advanceTimersByTime(150);
    state("ocr");
    vi.advanceTimersByTime(1000);
    await Promise.resolve();
    expect(frame()).toHaveAttribute("data-busy");
  });

  it("busyPhase is a pure replay of the events", () => {
    const ev: BusyEvent[] = [
      { t: 0, type: "state", status: "ocr" },
      { t: 100, type: "ocr", jobId: 3 },
      { t: 150, type: "state", status: "translating" },
    ];
    expect(busyPhase(ev, 299)).toBe("off");
    expect(busyPhase(ev, 300)).toBe("processing");
    expect(busyPhase([...ev, { t: 500, type: "chunk", jobId: 3 }], 500)).toBe("receiving");
    expect(busyPhase([...ev, { t: 500, type: "chunk", jobId: 2 }], 500)).toBe("processing");
    expect(busyPhase([...ev, { t: 800, type: "state", status: "watching" }], 800)).toBe("off");
    expect(busyPhase([...ev, { t: 350, type: "state", status: "watching" }], 360)).toBe("processing");
    expect(busyPhase([...ev, { t: 350, type: "state", status: "watching" }], 700)).toBe("off");
  });
});

describe("SPEC-036 colours on the frame", () => {
  it("AC-036-58: the frame window applies a changed colour in the same tick", async () => {
    await mount();
    await waitFor(() => expect(handlers["settings://changed"]).toBeDefined());
    emit("settings://changed", {
      ...SETTINGS,
      appearance: { theme: "system", frame_color: "#00b7ff" },
    });
    await waitFor(() =>
      expect(document.documentElement.style.getPropertyValue("--frame-color")).toBe("#00b7ff"),
    );
    // AC-036-72: the halo follows (light blue -> black), in the same effect.
    expect(document.documentElement.style.getPropertyValue("--frame-halo")).toBe("#000000");
    emit("settings://changed", {
      ...SETTINGS,
      appearance: { theme: "system", frame_color: "#0b2545" },
    });
    await waitFor(() =>
      expect(document.documentElement.style.getPropertyValue("--frame-halo")).toBe("#ffffff"),
    );
    emit("settings://changed", SETTINGS);
    await waitFor(() => expect(document.documentElement.style.getPropertyValue("--frame-color")).toBe(""));
  });

  it("AC-036-72: the frame draws a 1 px halo inside the border and nothing animates while idle", () => {
    const src = readFileSync(join(__dirname, "+page.svelte"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    expect(src).toMatch(/box-shadow:\s*inset 0 0 0 1px var\(--frame-halo\)/);
    expect(src).toMatch(/border:\s*2px solid/);
    // Animation only under a data-busy selector; the halo never animates.
    const animated = [...src.matchAll(/([^{}]+)\{[^{}]*animation:\s*breathe/g)].map((m) => m[1].trim());
    expect(animated).toEqual(['.frame[data-busy="processing"] .c']);
  });
});
