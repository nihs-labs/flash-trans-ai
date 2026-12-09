// Scroll-driven demo (SPEC-016 AC-016-22). Pure function: scroll progress 0..1 → state of
// the 7 scenes. Scrolling back simply gives the earlier state (the scenes run in reverse).

export const SCENE_COUNT = 7;
/** Progress at which each scene starts: ① document ② hotkey ③ select ④ scan ⑤ result ⑥ next passage ⑦ context. */
export const SCENE_STARTS = [0, 0.12, 0.24, 0.4, 0.52, 0.7, 0.84] as const;

export const clamp = (v: number, a = 0, b = 1) => Math.min(b, Math.max(a, v));
/** 0..1 progress of `p` inside [a, b]. */
export const seg = (p: number, a: number, b: number) => clamp((p - a) / (b - a));
export const easeOut = (t: number) => 1 - Math.pow(1 - t, 3);

export interface SceneState {
  /** Index 0..6 of the current scene (drives the caption). */
  scene: number;
  keys: number;
  keysOut: number;
  sel: number;
  settled: number;
  scan: number;
  res: number;
  type1: number;
  swap: number;
  type2: number;
  ctx: number;
  cursorIn: number;
  cursorOut: number;
}

export function sceneAt(progress: number): SceneState {
  const p = clamp(Number.isFinite(progress) ? progress : 0);
  let scene = 0;
  SCENE_STARTS.forEach((s, i) => {
    if (p >= s) scene = i;
  });
  return {
    scene,
    keys: seg(p, 0.1, 0.18),
    keysOut: seg(p, 0.2, 0.26),
    sel: easeOut(seg(p, 0.24, 0.38)),
    settled: seg(p, 0.5, 0.56),
    scan: seg(p, 0.4, 0.52),
    res: easeOut(seg(p, 0.52, 0.58)),
    type1: seg(p, 0.56, 0.68),
    swap: seg(p, 0.7, 0.74),
    type2: seg(p, 0.74, 0.84),
    ctx: easeOut(seg(p, 0.84, 0.92)),
    cursorIn: seg(p, 0.22, 0.26),
    cursorOut: seg(p, 0.38, 0.44),
  };
}

/** How far the visitor has scrolled through the demo section: 0 at its top, 1 at its end. */
export function scrollProgress(sectionTop: number, sectionHeight: number, viewportHeight: number): number {
  const range = sectionHeight - viewportHeight;
  return range <= 0 ? 0 : clamp(-sectionTop / range);
}

/** Translation text typed so far. */
export function typed(text: string, t: number): string {
  return Array.from(text)
    .slice(0, Math.round(Array.from(text).length * clamp(t)))
    .join("");
}
