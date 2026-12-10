import { describe, expect, it } from "vitest";
import {
  initialTipState,
  TOOLTIP_DELAY_MS,
  tooltipMachine,
  type TipEvent,
  type TipHit,
  type TipState,
} from "./machine";

const rect = { x: 6, y: 4, width: 28, height: 28 };
const hit = (id: number, text = `t${id}`): TipHit => ({ id, text, anchor: rect });

/** Runs events as `[time, event]`; returns the actions that were not `none`. */
function run(events: Array<[number, TipEvent]>, from: TipState = initialTipState) {
  let state = from;
  const actions: Array<{ at: number; type: string; text?: string }> = [];
  for (const [at, ev] of events) {
    const out = tooltipMachine(state, ev, at);
    state = out.state;
    if (out.action.type !== "none") {
      actions.push({
        at,
        type: out.action.type,
        text: out.action.type === "show" ? out.action.text : undefined,
      });
    }
  }
  return { state, actions };
}

describe("tooltip machine", () => {
  it("AC-001-75: shows once, after TOOLTIP_DELAY_MS on the same element, with its title and rectangle", () => {
    expect(TOOLTIP_DELAY_MS).toBe(500);
    const a = hit(1, "Bắt đầu dịch (⌘⇧T)");
    const early = run([
      [0, { type: "pointer", hit: a }],
      [100, { type: "pointer", hit: a }],
      [499, { type: "tick" }],
    ]);
    expect(early.actions).toEqual([]);
    const { actions } = run([
      [0, { type: "pointer", hit: a }],
      [500, { type: "tick" }],
      [600, { type: "pointer", hit: a }],
      [700, { type: "tick" }],
    ]);
    expect(actions).toEqual([{ at: 500, type: "show", text: "Bắt đầu dịch (⌘⇧T)" }]);
  });

  it("AC-001-76: sweeping 6 buttons faster than the delay shows nothing", () => {
    const events: Array<[number, TipEvent]> = [];
    for (let i = 0; i < 6; i++) {
      events.push([i * 300, { type: "pointer", hit: hit(i + 1) }]);
      events.push([i * 300 + 299, { type: "tick" }]);
    }
    events.push([6 * 300, { type: "leave" }]);
    const { actions } = run(events);
    expect(actions.filter((a) => a.type === "show")).toEqual([]);
  });

  it("AC-001-77: moving to another titled element switches at once, without a hide or a new delay", () => {
    const { actions } = run([
      [0, { type: "pointer", hit: hit(1, "A") }],
      [500, { type: "tick" }],
      [600, { type: "pointer", hit: hit(2, "B") }],
    ]);
    expect(actions).toEqual([
      { at: 500, type: "show", text: "A" },
      { at: 600, type: "show", text: "B" },
    ]);
  });

  it("AC-001-79: a changed title updates the text; an emptied title hides", () => {
    const { actions } = run([
      [0, { type: "pointer", hit: hit(1, "Bắt đầu dịch (⌘⇧T)") }],
      [500, { type: "tick" }],
      [550, { type: "titleChanged", hit: hit(1, "Tạm dừng (⌘⇧T)") }],
      [600, { type: "titleChanged", hit: null }],
    ]);
    expect(actions).toEqual([
      { at: 500, type: "show", text: "Bắt đầu dịch (⌘⇧T)" },
      { at: 550, type: "show", text: "Tạm dừng (⌘⇧T)" },
      { at: 600, type: "hide" },
    ]);
  });

  it("AC-001-85: leaving, or moving to an element without a title, hides — also while only counting", () => {
    for (const away of [{ type: "leave" } as TipEvent, { type: "pointer", hit: null } as TipEvent]) {
      const shown = run([
        [0, { type: "pointer", hit: hit(1) }],
        [500, { type: "tick" }],
        [550, away],
      ]);
      expect(shown.actions.map((a) => a.type)).toEqual(["show", "hide"]);
      const counting = run([
        [0, { type: "pointer", hit: hit(1) }],
        [200, away],
        [700, { type: "tick" }],
      ]);
      expect(counting.actions.map((a) => a.type)).toEqual(["hide"]); // and never a late show
    }
  });

  it("AC-001-86: a press hides at once and the element stays quiet until the pointer was elsewhere", () => {
    const a = hit(1);
    const { actions, state } = run([
      [0, { type: "pointer", hit: a }],
      [500, { type: "tick" }],
      [520, { type: "pointerdown" }],
      [600, { type: "pointer", hit: a }],
      [2000, { type: "tick" }],
      [2100, { type: "pointer", hit: a }],
    ]);
    expect(actions.map((x) => x.type)).toEqual(["show", "hide"]);
    expect(state.phase).toBe("idle");
    // Out and back in: counts the delay again and shows after it.
    const again = run(
      [
        [3000, { type: "pointer", hit: null }],
        [3100, { type: "pointer", hit: a }],
        [3600, { type: "tick" }],
      ],
      state,
    );
    expect(again.actions).toEqual([{ at: 3600, type: "show", text: "t1" }]);
  });
});
