import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const handlers: Record<string, (e: { payload: unknown }) => void> = {};
const targets: Record<string, unknown> = {};
vi.mock("@tauri-apps/api/event", () => ({
  listen: (name: string, cb: (e: { payload: unknown }) => void, opts?: unknown) => {
    handlers[name] = cb;
    targets[name] = opts;
    return Promise.resolve(() => {
      delete handlers[name];
    });
  },
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import { bindTooltipOwner } from "./owner";

const show = vi.fn();
const hide = vi.fn();
let stop: () => void = () => {};

const BUTTONS = [
  { id: "play", title: "Bắt đầu dịch (⌘⇧T)", x: 6 },
  { id: "hold", title: "Đóng băng bản dịch", x: 38 },
  { id: "src", title: "Chép chữ gốc", x: 70 },
  { id: "tr", title: "Chép bản dịch", x: 102 },
  { id: "edit", title: "Chỉnh vùng dịch", x: 134 },
  { id: "close", title: "Ẩn thanh điều khiển", x: 166 },
];

function mountBar() {
  document.body.innerHTML = `<div role="toolbar">${BUTTONS.map(
    (b) => `<button id="${b.id}" title="${b.title}" aria-label="${b.title}">x</button>`,
  ).join("")}</div>`;
  for (const b of BUTTONS) {
    const el = document.getElementById(b.id)!;
    el.getBoundingClientRect = () => ({ x: b.x, y: 4, width: 28, height: 28 }) as DOMRect;
  }
  // The pointer at x ∈ [6 + 32 i, 34 + 32 i) is on button i; elsewhere on the bar itself.
  document.elementFromPoint = (x: number) => {
    const i = Math.floor((x - 6) / 32);
    return i >= 0 && i < BUTTONS.length && x < BUTTONS[i].x + 28
      ? document.getElementById(BUTTONS[i].id)
      : document.querySelector("[role=toolbar]");
  };
}

const move = (x: number, y = 18) => handlers["tooltip://pointer"]({ payload: { x, y } });
const flush = () => vi.advanceTimersByTimeAsync(0);

beforeEach(async () => {
  vi.useFakeTimers();
  show.mockReset();
  hide.mockReset();
  mountBar();
  stop = bindTooltipOwner({ api: { show, hide } });
  await flush();
});
afterEach(() => {
  stop();
  vi.useRealTimers();
  document.body.innerHTML = "";
});

describe("tooltip owner page", () => {
  it("AC-001-75: one tooltip_show with the title and the button's rectangle after 500 ms, none before", async () => {
    move(20);
    await vi.advanceTimersByTimeAsync(499);
    expect(show).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(show).toHaveBeenCalledTimes(1);
    expect(show).toHaveBeenCalledWith("Bắt đầu dịch (⌘⇧T)", { x: 6, y: 4, width: 28, height: 28 });
    // Samples keep coming every 100 ms while it rests: still exactly one call.
    for (let i = 0; i < 5; i++) {
      move(21);
      await vi.advanceTimersByTimeAsync(100);
    }
    expect(show).toHaveBeenCalledTimes(1);
  });

  it("AC-001-76: passing over the 6 buttons at 300 ms each and leaving never calls tooltip_show", async () => {
    for (let i = 0; i < 6; i++) {
      move(20 + 32 * i);
      await vi.advanceTimersByTimeAsync(300);
    }
    handlers["tooltip://leave"]({ payload: null });
    await vi.advanceTimersByTimeAsync(2000);
    expect(show).not.toHaveBeenCalled();
  });

  it("AC-001-77: going to the next button swaps the tooltip on that sample, with no hide", async () => {
    move(20);
    await vi.advanceTimersByTimeAsync(500);
    move(52);
    await flush();
    expect(show).toHaveBeenCalledTimes(2);
    expect(show.mock.calls[1][0]).toBe("Đóng băng bản dịch");
    expect(show.mock.calls[1][1].x).toBe(38);
    expect(hide).not.toHaveBeenCalled();
  });

  it("AC-001-79: a title that changes while shown updates the text without a hide", async () => {
    move(20);
    await vi.advanceTimersByTimeAsync(500);
    document.getElementById("play")!.setAttribute("title", "Tạm dừng (⌘⇧T)");
    await vi.advanceTimersByTimeAsync(50);
    expect(show).toHaveBeenLastCalledWith("Tạm dừng (⌘⇧T)", expect.anything());
    expect(hide).not.toHaveBeenCalled();
    document.getElementById("play")!.setAttribute("title", "");
    await vi.advanceTimersByTimeAsync(50);
    expect(hide).toHaveBeenCalledTimes(1);
  });

  it("AC-001-79: a disabled button with a title still gets its tooltip", async () => {
    document.getElementById("tr")!.setAttribute("disabled", "");
    document.getElementById("tr")!.setAttribute("title", "Đang dịch…");
    move(20 + 32 * 3);
    await vi.advanceTimersByTimeAsync(500);
    expect(show).toHaveBeenCalledWith("Đang dịch…", expect.anything());
  });

  it("AC-001-85: leaving the window, or an element without a title, hides and cancels the counter", async () => {
    move(20);
    await vi.advanceTimersByTimeAsync(500);
    move(300); // the bar itself: no title
    await flush();
    expect(hide).toHaveBeenCalledTimes(1);
    move(20);
    await vi.advanceTimersByTimeAsync(300);
    handlers["tooltip://leave"]({ payload: null });
    await vi.advanceTimersByTimeAsync(1000);
    expect(show).toHaveBeenCalledTimes(1); // no late show
    expect(hide).toHaveBeenCalledTimes(2);
  });

  it("AC-001-86: pointerdown hides in the handler; the click still reaches the button; no re-show until re-entered", async () => {
    const click = vi.fn();
    document.getElementById("play")!.addEventListener("click", click);
    move(20);
    await vi.advanceTimersByTimeAsync(500);
    const down = new Event("pointerdown", { bubbles: true, cancelable: true });
    document.getElementById("play")!.dispatchEvent(down);
    expect(hide).toHaveBeenCalledTimes(1); // synchronous
    expect(down.defaultPrevented).toBe(false);
    document.getElementById("play")!.click();
    expect(click).toHaveBeenCalledTimes(1);
    move(21);
    await vi.advanceTimersByTimeAsync(2000);
    expect(show).toHaveBeenCalledTimes(1);
    move(300);
    move(20);
    await vi.advanceTimersByTimeAsync(500);
    expect(show).toHaveBeenCalledTimes(2);
  });

  it("AC-001-95: the button under the pointer gets data-hover within a sample; at most one; never a disabled one", async () => {
    const attr = () => [...document.querySelectorAll("[data-hover]")].map((e) => e.id);
    move(20);
    expect(attr()).toEqual(["play"]);
    move(52);
    expect(attr()).toEqual(["hold"]);
    move(300); // off the buttons
    expect(attr()).toEqual([]);
    document.getElementById("src")!.setAttribute("disabled", "");
    move(84);
    expect(attr()).toEqual([]);
    move(20);
    handlers["tooltip://leave"]({ payload: null });
    expect(attr()).toEqual([]);
  });

  it("AC-001-98: only the title text is ever passed on, never other text on the page", async () => {
    const decoy = "MỒI-BÍ-MẬT-9f3a";
    const p = document.createElement("p");
    p.textContent = decoy;
    document.body.appendChild(p);
    document.elementFromPoint = () => p;
    move(20);
    await vi.advanceTimersByTimeAsync(2000);
    expect(show).not.toHaveBeenCalled(); // an element without a title has no tooltip
    mountBar();
    move(20);
    await vi.advanceTimersByTimeAsync(500);
    expect(JSON.stringify(show.mock.calls)).not.toContain(decoy);
  });

  it("AC-001-75: the context button never answers the bar's pointer events", async () => {
    stop();
    stop = bindTooltipOwner({ api: { show, hide }, label: "region-context-button" });
    await flush();
    // Listens for its own window only (a listener without a target gets every `emit_to`).
    expect(targets["tooltip://pointer"]).toEqual({ target: "region-context-button" });
    expect(targets["tooltip://leave"]).toEqual({ target: "region-context-button" });
    // An event that names the bar is dropped even if it did arrive: bar-local (21, 18) is
    // inside this 24 px window and would have hit its own button.
    document.elementFromPoint = () => document.getElementById("play");
    handlers["tooltip://pointer"]({ payload: { owner: "region-toolbar", x: 21, y: 18 } });
    await vi.advanceTimersByTimeAsync(2000);
    expect(show).not.toHaveBeenCalled();
    handlers["tooltip://pointer"]({ payload: { owner: "region-context-button", x: 12, y: 12 } });
    await vi.advanceTimersByTimeAsync(500);
    expect(show).toHaveBeenCalledTimes(1);
    handlers["tooltip://leave"]({ payload: { owner: "region-toolbar" } });
    await vi.advanceTimersByTimeAsync(10);
    expect(hide).not.toHaveBeenCalled(); // the bar's leave is not ours
  });

  it("AC-001-75: one single pointer event from outside is enough: tooltip at 500 ms", async () => {
    handlers["tooltip://pointer"]({ payload: { owner: "region-toolbar", x: 20, y: 18 } });
    await vi.advanceTimersByTimeAsync(499);
    expect(show).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(show).toHaveBeenCalledTimes(1);
  });
});
