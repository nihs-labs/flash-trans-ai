import { describe, expect, it } from "vitest";
import { SCENE_COUNT, SCENE_STARTS, sceneAt, scrollProgress, typed } from "./demo";

const samples = Array.from({ length: 201 }, (_, i) => i / 200);

describe("scroll-driven demo", () => {
  it("AC-016-22: scrolling 0 → 100% plays all 7 scenes in order", () => {
    const scenes = samples.map((p) => sceneAt(p).scene);
    expect(scenes[0]).toBe(0);
    expect(scenes.at(-1)).toBe(SCENE_COUNT - 1);
    for (let i = 1; i < scenes.length; i++) expect(scenes[i]).toBeGreaterThanOrEqual(scenes[i - 1]);
    expect(new Set(scenes)).toEqual(new Set([0, 1, 2, 3, 4, 5, 6]));
    expect(SCENE_STARTS).toHaveLength(SCENE_COUNT);
  });

  it("AC-016-22: the story beats happen in the right order", () => {
    const first = (pred: (p: number) => boolean) => samples.find(pred) ?? 2;
    const tKeys = first((p) => sceneAt(p).keys > 0);
    const tSel = first((p) => sceneAt(p).sel > 0);
    const tScan = first((p) => sceneAt(p).scan > 0);
    const tRes = first((p) => sceneAt(p).res > 0);
    const tSwap = first((p) => sceneAt(p).swap > 0);
    const tCtx = first((p) => sceneAt(p).ctx > 0);
    expect([tKeys, tSel, tScan, tRes, tSwap, tCtx]).toEqual(
      [...[tKeys, tSel, tScan, tRes, tSwap, tCtx]].sort(),
    );
    expect(tKeys).toBeLessThan(tSel);
    expect(tCtx).toBeLessThan(1);
  });

  it("AC-016-22: scrolling back runs the scenes in reverse (state depends only on progress)", () => {
    const forward = samples.map(sceneAt);
    const backward = [...samples].reverse().map(sceneAt).reverse();
    expect(backward).toEqual(forward);
    expect(sceneAt(0.95).scene).toBe(6);
    expect(sceneAt(0.3).scene).toBe(2);
  });

  it("AC-016-22: progress is clamped to the demo section", () => {
    expect(scrollProgress(100, 4000, 800)).toBe(0);
    expect(scrollProgress(-1600, 4000, 800)).toBe(0.5);
    expect(scrollProgress(-9000, 4000, 800)).toBe(1);
    expect(sceneAt(Number.NaN).scene).toBe(0);
    expect(typed("今日はいい天気ですね", 0.5)).toBe("今日はいい");
  });
});
