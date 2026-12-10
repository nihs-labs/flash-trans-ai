import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));

import Page from "./+page.svelte";
import {
  adjustChromeLayout,
  arrowDelta,
  clampRect,
  cursorFor,
  handlePoint,
  hitTest,
  isTooSmall,
  labelPlacement,
  moveRect,
  normalizeRect,
  physicalSize,
  resizeRect,
  type Handle,
} from "$lib/region/geometry";
import type { LogicalRect } from "$lib/region-api";

beforeEach(() => {
  invoke.mockReset();
  invoke.mockResolvedValue(undefined);
  Object.defineProperty(window, "innerWidth", { value: 1512, configurable: true });
  Object.defineProperty(window, "innerHeight", { value: 982, configurable: true });
  Object.defineProperty(window, "devicePixelRatio", { value: 2, configurable: true });
});

const confirmCalls = () =>
  invoke.mock.calls.filter(([c]) => c === "region_confirm" || c === "region_confirm_and_start");

const ptr = (x: number, y: number, button = 0) => ({ clientX: x, clientY: y, button, pointerId: 1 });

async function drag(el: HTMLElement, from: [number, number], to: [number, number]) {
  await fireEvent.pointerDown(el, ptr(...from));
  await fireEvent.pointerMove(el, ptr(...to));
  await fireEvent.pointerUp(el, ptr(...to));
}

describe("selection geometry", () => {
  it("AC-001-01: a drag in any direction gives a positive rect with top-left origin", () => {
    const expected = { x: 100, y: 50, width: 200, height: 80 };
    expect(normalizeRect({ x: 100, y: 50 }, { x: 300, y: 130 })).toEqual(expected);
    expect(normalizeRect({ x: 300, y: 130 }, { x: 100, y: 50 })).toEqual(expected);
    expect(normalizeRect({ x: 300, y: 50 }, { x: 100, y: 130 })).toEqual(expected);
    expect(normalizeRect({ x: 100, y: 130 }, { x: 300, y: 50 })).toEqual(expected);
  });

  it("AC-001-02: selections under 16×16 logical px are rejected", () => {
    expect(isTooSmall({ x: 0, y: 0, width: 15, height: 100 })).toBe(true);
    expect(isTooSmall({ x: 0, y: 0, width: 100, height: 15.9 })).toBe(true);
    expect(isTooSmall({ x: 0, y: 0, width: 16, height: 16 })).toBe(false);
  });

  it("AC-001-03: dragging past the screen edge is clipped to the monitor", () => {
    expect(clampRect({ x: -20, y: 900, width: 200, height: 200 }, 1512, 982)).toEqual({
      x: 0,
      y: 900,
      width: 180,
      height: 82,
    });
  });

  it("AC-001-08: size label uses physical pixels", () => {
    expect(physicalSize({ x: 0, y: 0, width: 560, height: 60 }, 2)).toEqual({ width: 1120, height: 120 });
    expect(physicalSize({ x: 0, y: 0, width: 101, height: 33 }, 1.5)).toEqual({ width: 152, height: 50 });
  });
});

describe("selector overlay", () => {
  it("AC-001-08: while dragging, the selection is shown with its physical size", async () => {
    render(Page);
    const overlay = screen.getByTestId("selector");
    await fireEvent.pointerDown(overlay, ptr(100, 400));
    await fireEvent.pointerMove(overlay, ptr(660, 460));
    const sel = screen.getByTestId("selection");
    expect(sel.style.width).toBe("560px");
    expect(screen.getByTestId("selection-size")).toHaveTextContent("1120 × 120");
    expect(overlay).toHaveClass("dragging");
  });

  it("AC-001-07: releasing the mouse only enters 'adjusting'; Enter confirms (logical coordinates)", async () => {
    render(Page);
    await drag(screen.getByTestId("selector"), [660, 460], [100, 400]);
    expect(screen.getByTestId("selector")).toHaveAttribute("data-phase", "adjusting");
    expect(confirmCalls()).toHaveLength(0);
    await fireEvent.keyDown(window, { key: "Enter" });
    expect(invoke).toHaveBeenCalledWith("region_confirm", {
      rect: { x: 100, y: 400, width: 560, height: 60 },
    });
  });

  it("AC-001-02: a stray click keeps the overlay open and confirms nothing", async () => {
    render(Page);
    await drag(screen.getByTestId("selector"), [100, 100], [105, 140]);
    expect(confirmCalls()).toHaveLength(0);
    expect(screen.getByTestId("selector")).toHaveAttribute("data-phase", "idle");
    expect(screen.getByTestId("selector")).toBeInTheDocument();
  });

  it("AC-001-06: Esc and right click cancel", async () => {
    render(Page);
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(invoke).toHaveBeenCalledWith("region_cancel");
    invoke.mockClear();
    await fireEvent.contextMenu(screen.getByTestId("selector"));
    expect(invoke).toHaveBeenCalledWith("region_cancel");
  });
});

// ---------------------------------------------------------------- adjusting: geometry

const R: LogicalRect = { x: 100, y: 100, width: 200, height: 80 };
const M = { width: 1440, height: 900 };

describe("adjusting geometry (AC-001-16..21)", () => {
  it("AC-001-16: hitTest returns the handle, move, or outside, each with its cursor", () => {
    const cases: [number, number, string, string][] = [
      [100, 100, "nw", "nwse-resize"],
      [200, 100, "n", "ns-resize"],
      [300, 100, "ne", "nesw-resize"],
      [300, 140, "e", "ew-resize"],
      [300, 180, "se", "nwse-resize"],
      [200, 180, "s", "ns-resize"],
      [100, 180, "sw", "nesw-resize"],
      [100, 140, "w", "ew-resize"],
      [200, 140, "move", "move"],
      [100, 200, "outside", "crosshair"], // 20 px below the corner area
      [320, 140, "outside", "crosshair"], // 20 px right of the east edge
    ];
    for (const [x, y, hit, cursor] of cases) {
      const h = hitTest(R, { x, y });
      expect(h, `${x},${y}`).toBe(hit);
      expect(cursorFor(h)).toBe(cursor);
    }
  });

  it("AC-001-16: the mouse target is 12×12 px around a handle (6 px reach)", () => {
    expect(hitTest(R, { x: 306, y: 146 })).toBe("e");
    expect(hitTest(R, { x: 307, y: 140 })).toBe("outside");
    expect(hitTest(R, { x: 106, y: 106 })).toBe("nw");
    expect(hitTest(R, { x: 94, y: 94 })).toBe("nw");
    expect(hitTest(R, { x: 93, y: 93 })).toBe("outside");
    expect(hitTest(R, { x: 150, y: 140 })).toBe("move");
  });

  it("AC-001-17: dragging a handle moves only the edges it touches (all 8)", () => {
    const table: [Handle, number, number, LogicalRect][] = [
      ["e", 50, 0, { x: 100, y: 100, width: 250, height: 80 }],
      ["w", 30, 0, { x: 130, y: 100, width: 170, height: 80 }],
      ["n", 0, 20, { x: 100, y: 120, width: 200, height: 60 }],
      ["s", 0, 25, { x: 100, y: 100, width: 200, height: 105 }],
      ["ne", 50, -10, { x: 100, y: 90, width: 250, height: 90 }],
      ["nw", -10, -10, { x: 90, y: 90, width: 210, height: 90 }],
      ["se", 15, 5, { x: 100, y: 100, width: 215, height: 85 }],
      ["sw", -20, 40, { x: 80, y: 100, width: 220, height: 120 }],
    ];
    for (const [h, dx, dy, want] of table) {
      expect(resizeRect(R, h, dx, dy, M), h).toEqual(want);
    }
  });

  it("AC-001-18: dragging past the opposite edge stops at 16 px without flipping", () => {
    expect(resizeRect(R, "e", -500, 0, M)).toEqual({ x: 100, y: 100, width: 16, height: 80 });
    expect(resizeRect(R, "w", 500, 0, M)).toEqual({ x: 284, y: 100, width: 16, height: 80 });
    expect(resizeRect(R, "s", 0, -500, M)).toEqual({ x: 100, y: 100, width: 200, height: 16 });
    expect(resizeRect(R, "nw", 500, 500, M)).toEqual({ x: 284, y: 164, width: 16, height: 16 });
  });

  it("AC-001-19: resizing is clipped at the screen edge", () => {
    const edge: LogicalRect = { x: 1300, y: 800, width: 130, height: 90 };
    expect(resizeRect(edge, "e", 200, 0, M)).toEqual({ x: 1300, y: 800, width: 140, height: 90 });
    const se = resizeRect(edge, "se", 200, 200, M);
    expect(se.x + se.width).toBe(1440);
    expect(se.y + se.height).toBe(900);
    const nw = resizeRect(edge, "nw", -2000, -2000, M);
    expect([nw.x, nw.y]).toEqual([0, 0]);
  });

  it("AC-001-20: moving keeps the size and keeps the whole region on screen", () => {
    expect(moveRect(R, 40, -20, M)).toEqual({ x: 140, y: 80, width: 200, height: 80 });
    expect(moveRect(R, 5000, 5000, M)).toEqual({ x: 1240, y: 820, width: 200, height: 80 });
    expect(moveRect(R, -5000, -5000, M)).toEqual({ x: 0, y: 0, width: 200, height: 80 });
  });

  it("AC-001-21: arrow keys step 1 px, Shift 10 px", () => {
    expect(arrowDelta("ArrowLeft", false)).toEqual({ x: -1, y: 0 });
    expect(arrowDelta("ArrowUp", true)).toEqual({ x: 0, y: -10 });
    expect(arrowDelta("ArrowRight", true)).toEqual({ x: 10, y: 0 });
    expect(arrowDelta("ArrowDown", false)).toEqual({ x: 0, y: 1 });
    expect(arrowDelta("a", false)).toBeNull();
  });

  it("AC-001-27: the ✓ / ✕ bar sits below, flips above, then goes inside; never off screen or on the label", () => {
    const bar = { width: 76, height: 40 };
    const label = { width: 120, height: 26 };
    const screen_ = { width: 1440, height: 900 };
    const inScreen = (p: { x: number; y: number }) =>
      p.x >= 8 && p.y >= 8 && p.x + bar.width <= 1432 && p.y + bar.height <= 892;
    const overlap = (
      a: { x: number; y: number; width: number; height: number },
      b: { x: number; y: number; width: number; height: number },
    ) => a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
    // Plenty of room: directly below the region, right-aligned.
    const mid = adjustChromeLayout(R, bar, label, screen_);
    expect(mid.bar).toEqual({ x: 300 - 76, y: 188 });
    // Near the bottom: flips above the region.
    const low: LogicalRect = { x: 200, y: 820, width: 300, height: 70 };
    expect(adjustChromeLayout(low, bar, label, screen_).bar.y).toBe(820 - 8 - 40);
    // No room above or below: inside the region, bottom-right.
    const tall: LogicalRect = { x: 100, y: 20, width: 400, height: 870 };
    const inside = adjustChromeLayout(tall, bar, label, screen_);
    expect(inside.bar.y).toBeGreaterThanOrEqual(8);
    expect(inside.bar.x + bar.width).toBeLessThanOrEqual(500);
    // Right edge of the screen.
    const right: LogicalRect = { x: 1300, y: 400, width: 140, height: 60 };
    const r = adjustChromeLayout(right, bar, label, screen_);
    expect(inScreen(r.bar)).toBe(true);
    // Sweep: bar always in the screen, and clear of the label.
    for (const rect of [R, low, tall, right, { x: 0, y: 0, width: 1440, height: 900 }]) {
      const l = adjustChromeLayout(rect, bar, label, screen_);
      expect(inScreen(l.bar), JSON.stringify(rect)).toBe(true);
      expect(overlap({ ...l.bar, ...bar }, { ...l.label, ...label }), JSON.stringify(rect)).toBe(false);
    }
    // Narrow region: label and bar would collide below, the label moves.
    const narrow: LogicalRect = { x: 600, y: 300, width: 40, height: 40 };
    const n = adjustChromeLayout(narrow, bar, label, screen_);
    expect(overlap({ ...n.bar, ...bar }, { ...n.label, ...label })).toBe(false);
    // While drawing there is only the label (below, else above).
    expect(labelPlacement(R, label, screen_)).toEqual({ x: 100, y: 188 });
  });

  it("AC-001-23: handlePoint gives the 8 handle centres", () => {
    expect(handlePoint(R, "nw")).toEqual({ x: 100, y: 100 });
    expect(handlePoint(R, "e")).toEqual({ x: 300, y: 140 });
    expect(handlePoint(R, "s")).toEqual({ x: 200, y: 180 });
  });
});

// ---------------------------------------------------------------- adjusting: overlay flow

async function adjusting() {
  render(Page);
  const overlay = screen.getByTestId("selector");
  await drag(overlay, [100, 100], [300, 180]); // 200 × 80 logical
  return overlay;
}

describe("selector adjusting flow (AC-001-22..26, 33, 61)", () => {
  it("AC-001-22: releasing a valid selection shows 8 handles 8×8 and ✓ / ✕ without confirming", async () => {
    await adjusting();
    expect(screen.getByTestId("selector")).toHaveAttribute("data-phase", "adjusting");
    for (const h of ["nw", "n", "ne", "e", "se", "s", "sw", "w"]) {
      const el = screen.getByTestId(`handle-${h}`);
      expect(el.style.width).toBe("8px");
      expect(el.style.height).toBe("8px");
    }
    expect(screen.getByRole("button", { name: "Xác nhận vùng (Enter)" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Huỷ (Esc)" })).toBeInTheDocument();
    expect(confirmCalls()).toHaveLength(0);
  });

  it("AC-001-23: the W × H label (physical px) follows every pointermove and key", async () => {
    const overlay = await adjusting();
    const label = () => screen.getByTestId("selection-size");
    expect(label()).toHaveTextContent("400 × 160"); // dpr 2
    // Drag the east handle +50.
    await fireEvent.pointerDown(overlay, ptr(300, 140));
    await fireEvent.pointerMove(overlay, ptr(325, 140));
    expect(screen.getByTestId("selection").style.width).toBe("225px");
    expect(label()).toHaveTextContent("450 × 160");
    await fireEvent.pointerMove(overlay, ptr(350, 140));
    expect(label()).toHaveTextContent("500 × 160");
    await fireEvent.pointerUp(overlay, ptr(350, 140));
    // Moving by key keeps the size; the box follows.
    await fireEvent.keyDown(window, { key: "ArrowRight", shiftKey: true });
    expect(screen.getByTestId("selection").style.left).toBe("110px");
    expect(label()).toHaveTextContent("500 × 160");
  });

  it("AC-001-21: arrow keys move 1 px, Shift 10 px, size unchanged", async () => {
    await adjusting();
    const box = () => screen.getByTestId("selection");
    await fireEvent.keyDown(window, { key: "ArrowDown" });
    expect(box().style.top).toBe("101px");
    await fireEvent.keyDown(window, { key: "ArrowLeft", shiftKey: true });
    expect(box().style.left).toBe("90px");
    expect(box().style.width).toBe("200px");
    expect(box().style.height).toBe("80px");
  });

  it("AC-001-20: dragging inside moves the region without resizing it", async () => {
    const overlay = await adjusting();
    await fireEvent.pointerDown(overlay, ptr(200, 140));
    await fireEvent.pointerMove(overlay, ptr(260, 170));
    await fireEvent.pointerUp(overlay, ptr(260, 170));
    const box = screen.getByTestId("selection");
    expect([box.style.left, box.style.top, box.style.width, box.style.height]).toEqual([
      "160px",
      "130px",
      "200px",
      "80px",
    ]);
  });

  it("AC-001-24: Enter confirms exactly once with the displayed rect; a second Enter while waiting does nothing", async () => {
    await adjusting();
    await fireEvent.keyDown(window, { key: "ArrowRight" }); // x = 101
    let release: (v?: unknown) => void = () => {};
    invoke.mockImplementation((cmd: string) =>
      cmd === "region_confirm" ? new Promise((r) => (release = r)) : Promise.resolve(),
    );
    await fireEvent.keyDown(window, { key: "Enter" });
    await fireEvent.keyDown(window, { key: "Enter" });
    await fireEvent.click(screen.getByRole("button", { name: "Xác nhận vùng (Enter)" }));
    expect(confirmCalls()).toHaveLength(1);
    expect(invoke).toHaveBeenCalledWith("region_confirm", {
      rect: { x: 101, y: 100, width: 200, height: 80 },
    });
    release();
  });

  it("AC-001-24: the ✓ button confirms", async () => {
    await adjusting();
    await fireEvent.click(screen.getByRole("button", { name: "Xác nhận vùng (Enter)" }));
    expect(invoke).toHaveBeenCalledWith("region_confirm", {
      rect: { x: 100, y: 100, width: 200, height: 80 },
    });
  });

  it("AC-001-24: a failed save keeps the overlay and lets the user retry", async () => {
    await adjusting();
    let fail = true;
    invoke.mockImplementation(async (cmd: string) => {
      if (cmd === "region_confirm" && fail) throw { code: "io", message: "disk" };
    });
    await fireEvent.keyDown(window, { key: "Enter" });
    expect(await screen.findByRole("alert")).toHaveTextContent("Không lưu được vùng");
    fail = false;
    await fireEvent.keyDown(window, { key: "Enter" });
    expect(confirmCalls()).toHaveLength(2);
  });

  it("AC-001-25: Esc, ✕ and right click cancel while adjusting; nothing is saved", async () => {
    const overlay = await adjusting();
    await fireEvent.keyDown(window, { key: "Escape" });
    expect(invoke).toHaveBeenCalledWith("region_cancel");
    invoke.mockClear();
    await fireEvent.click(screen.getByRole("button", { name: "Huỷ (Esc)" }));
    expect(invoke).toHaveBeenCalledWith("region_cancel");
    invoke.mockClear();
    await fireEvent.contextMenu(overlay);
    expect(invoke).toHaveBeenCalledWith("region_cancel");
    expect(confirmCalls()).toHaveLength(0);
  });

  it("AC-001-26: pressing outside the region drops it and draws a new one", async () => {
    const overlay = await adjusting();
    await fireEvent.pointerDown(overlay, ptr(600, 500)); // outside
    await fireEvent.pointerMove(overlay, ptr(760, 580));
    expect(overlay).toHaveAttribute("data-phase", "drawing");
    expect(screen.queryByTestId("handle-nw")).toBeNull();
    expect(screen.getByTestId("selection").style.left).toBe("600px");
    await fireEvent.pointerUp(overlay, ptr(760, 580));
    expect(overlay).toHaveAttribute("data-phase", "adjusting");
    await fireEvent.keyDown(window, { key: "Enter" });
    expect(invoke).toHaveBeenCalledWith("region_confirm", {
      rect: { x: 600, y: 500, width: 160, height: 80 },
    });
  });

  it("AC-001-26: a stray click outside keeps the region being adjusted", async () => {
    const overlay = await adjusting();
    await fireEvent.pointerDown(overlay, ptr(600, 500));
    await fireEvent.pointerUp(overlay, ptr(603, 502));
    expect(overlay).toHaveAttribute("data-phase", "adjusting");
    expect(screen.getByTestId("selection").style.left).toBe("100px");
  });

  it("AC-001-33: editing a region that sticks out of the screen starts clipped", async () => {
    invoke.mockImplementation(async (cmd: string) =>
      cmd === "region_selector_init" ? { edit: { x: 1400, y: 900, width: 300, height: 120 } } : undefined,
    );
    render(Page);
    await waitFor(() => expect(screen.getByTestId("selector")).toHaveAttribute("data-phase", "adjusting"));
    const box = screen.getByTestId("selection");
    // 1512 × 982 screen: clipped to x 1400..1512, y 900..982.
    expect([box.style.left, box.style.top, box.style.width, box.style.height]).toEqual([
      "1400px",
      "900px",
      "112px",
      "82px",
    ]);
    expect(confirmCalls()).toHaveLength(0);
  });

  it("AC-001-33: if less than 16×16 px remains on screen, drawing a new region starts instead", async () => {
    invoke.mockImplementation(async (cmd: string) =>
      cmd === "region_selector_init" ? { edit: { x: 1500, y: 100, width: 300, height: 120 } } : undefined,
    );
    render(Page);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("region_selector_init"));
    await new Promise((r) => setTimeout(r, 0));
    expect(screen.getByTestId("selector")).toHaveAttribute("data-phase", "idle");
    expect(screen.queryByTestId("selection")).toBeNull();
  });

  it("AC-001-28: 'Chỉnh vùng' opens straight in adjusting with the current region and handles", async () => {
    invoke.mockImplementation(async (cmd: string) =>
      cmd === "region_selector_init" ? { edit: { x: 100, y: 400, width: 560, height: 60 } } : undefined,
    );
    render(Page);
    await waitFor(() => expect(screen.getByTestId("selector")).toHaveAttribute("data-phase", "adjusting"));
    expect(screen.getByTestId("selection-size")).toHaveTextContent("1120 × 120");
    expect(screen.getByTestId("handle-se")).toBeInTheDocument();
    await fireEvent.keyDown(window, { key: "Enter" });
    expect(invoke).toHaveBeenCalledWith("region_confirm", {
      rect: { x: 100, y: 400, width: 560, height: 60 },
    });
  });

  it("AC-001-61: ⇧Enter confirms once and starts translating; plain Enter only confirms; ✓ tooltip lists both", async () => {
    await adjusting();
    const ok = screen.getByRole("button", { name: "Xác nhận vùng (Enter)" });
    expect(ok).toHaveAttribute("title", "Enter: xác nhận · ⇧Enter: xác nhận và bắt đầu dịch");
    let release: (v?: unknown) => void = () => {};
    invoke.mockImplementation((cmd: string) =>
      cmd === "region_confirm_and_start" ? new Promise((r) => (release = r)) : Promise.resolve(),
    );
    await fireEvent.keyDown(window, { key: "Enter", shiftKey: true });
    await fireEvent.keyDown(window, { key: "Enter", shiftKey: true });
    expect(invoke.mock.calls.filter(([c]) => c === "region_confirm_and_start")).toHaveLength(1);
    expect(invoke).toHaveBeenCalledWith("region_confirm_and_start", {
      rect: { x: 100, y: 100, width: 200, height: 80 },
    });
    expect(invoke.mock.calls.filter(([c]) => c === "region_confirm")).toHaveLength(0);
    release();
  });

  it("AC-001-61: plain Enter never starts translating", async () => {
    await adjusting();
    await fireEvent.keyDown(window, { key: "Enter" });
    expect(invoke.mock.calls.map(([c]) => c)).not.toContain("region_confirm_and_start");
    expect(invoke.mock.calls.map(([c]) => c)).not.toContain("pipeline_start");
  });
});
