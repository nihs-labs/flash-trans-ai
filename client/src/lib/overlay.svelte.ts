// Overlay mode (SPEC-007): translations drawn over each OCR block.
// Pure layout helpers (`fitBlock`, `countLines`, `spaceBelow`) + the store used by
// the `/overlay` window.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { LangCode } from "./api";
import {
  EVENTS,
  STREAM_PAINT_MS,
  type DoneEvent,
  type OcrEvent,
  type PipelineState,
} from "./pipeline.svelte";

export interface LogicalRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface OverlayBlockEvent {
  text: string;
  rect: LogicalRect;
}

export interface BlockDoneEvent {
  job_id: number;
  index: number;
  text: string;
  /** Already in the target language: nothing is drawn (SPEC-036 AC-036-20). */
  kept?: boolean;
}

export interface BlockChunkEvent {
  job_id: number;
  index: number;
  text_so_far: string;
}

export interface OverlayBlock extends OverlayBlockEvent {
  /** null until the block has any text (a partial chunk counts, AC-007-14). */
  translation: string | null;
  /** Still receiving chunks: `translation` is partial (AC-007-14..17). */
  streaming: boolean;
  /** Kept as is (SPEC-036): the original text stays visible. */
  kept: boolean;
}

/** Last blocks + finished translations, for a page that opened late (AC-007-02). */
export interface OverlaySnapshot {
  job_id: number;
  blocks: OverlayBlockEvent[];
  translations: (string | null)[];
  kept?: boolean[];
}

export const BLOCK_EVENT = "translate://block";
/** Partial text of one block while the model writes it (AC-007-13). */
export const BLOCK_CHUNK_EVENT = "translate://block_chunk";
/** Line height relative to the font size. */
export const LINE_HEIGHT = 1.2;
/** AC-007-03: shrink down to 70% of the base size. */
export const MIN_FONT_RATIO = 0.7;
/** AC-007-03: at most two extra lines below the block. */
export const MAX_EXTRA_LINES = 2;
/** AC-007-07: the AI notice shows in full this long, then folds into an icon. */
export const AI_NOTICE_FULL_MS = 5000;
/** AC-036-21: the "Đã là …" chip stays this long when every block was kept. */
export const KEPT_CHIP_MS = 2000;

/** Width in px of `text` on one line at `fontPx`. */
export type Measure = (text: string, fontPx: number) => number;

const CJK = /[\u3000-\u30ff\u3400-\u9fff\uf900-\ufaff\uff00-\uffef]/;

/** Wrap units: words for spaced scripts, single characters for CJK. */
function tokens(text: string): string[] {
  const out: string[] = [];
  for (const word of text.split(/\s+/).filter(Boolean)) {
    if (CJK.test(word)) out.push(...Array.from(word));
    else out.push(word);
  }
  return out;
}

/** Lines `text` wraps into at `fontPx` within `maxWidth` (greedy; a word wider than
 * the box breaks between characters, like CSS `word-break: break-word`). */
export function countLines(text: string, fontPx: number, maxWidth: number, measure: Measure): number {
  const units: { t: string; glue: boolean }[] = [];
  for (const t of tokens(text)) {
    if (measure(t, fontPx) > maxWidth && Array.from(t).length > 1) {
      Array.from(t).forEach((c, i) => units.push({ t: c, glue: i > 0 }));
    } else {
      units.push({ t, glue: CJK.test(t) });
    }
  }
  if (!units.length) return 0;
  let lines = 1;
  let line = "";
  let prevGlue = false;
  for (const u of units) {
    const sep = line && !(u.glue && (prevGlue || CJK.test(line.slice(-1)))) ? " " : "";
    const next = line + sep + u.t;
    if (line && measure(next, fontPx) > maxWidth) {
      lines += 1;
      line = u.t;
    } else {
      line = next;
    }
    prevGlue = u.glue || CJK.test(u.t);
  }
  return lines;
}

/**
 * Font size of the original text: the block height split into n lines, for the
 * smallest n where the original actually wraps into ≤ n lines at that size.
 */
export function originalFontPx(original: string, rect: LogicalRect, measure: Measure): number {
  for (let n = 1; n <= 6; n++) {
    const px = rect.height / (n * LINE_HEIGHT);
    if (countLines(original, px, rect.width, measure) <= n) return px;
  }
  return rect.height / (6 * LINE_HEIGHT);
}

export interface Fit {
  fontPx: number;
  /** Box height, ≥ the block height when the text needed extra lines. */
  height: number;
  /** Lines shown (the rest is clipped). */
  lines: number;
  /** The translation needs more lines than are shown: the rest is cut (SPEC-039 AC-039-01). */
  truncated: boolean;
}

/**
 * AC-007-03: base size = original size × font scale; shrink to 70%; if it still
 * overflows, grow down by up to two lines, never past `below` (top of the next
 * block under this one, or the window bottom).
 *
 * SPEC-039: while the block streams (`streaming`) or once its size is fixed
 * (`fixedFontPx`) the size does not depend on the translation's length, so text
 * already drawn never changes size or place (AC-039-21, 25, 29); the box only
 * grows downward (`minHeight` = the box height of the previous paint).
 */
export function fitBlock(opts: {
  original: string;
  translation: string;
  rect: LogicalRect;
  fontScale: number;
  below: number;
  measure: Measure;
  /** The block is still receiving chunks: use the original's size, no shrinking (AC-039-21). */
  streaming?: boolean;
  /** Size chosen for this block earlier in the same translation: keep it (AC-039-25). */
  fixedFontPx?: number;
  /** Never return a box shorter than this (AC-039-24). */
  minHeight?: number;
}): Fit {
  const { original, translation, rect, fontScale, below, measure, streaming, fixedFontPx, minHeight } = opts;
  const full = originalFontPx(original, rect, measure) * fontScale;
  const min = full * MIN_FONT_RATIO;
  const needed = (px: number) => countLines(translation, px, rect.width, measure);
  const fits = (px: number) => needed(px) * px * LINE_HEIGHT <= rect.height + 0.5;
  let px: number;
  if (fixedFontPx !== undefined) {
    px = fixedFontPx;
  } else if (streaming) {
    px = full;
  } else {
    px = full;
    while (px > min && !fits(px)) px = Math.max(min, px - 0.5);
  }
  const lines = needed(px);
  const room = Math.max(rect.height, below - rect.y);
  const maxHeight = Math.min(rect.height + MAX_EXTRA_LINES * px * LINE_HEIGHT, room);
  const natural = Math.max(rect.height, lines * px * LINE_HEIGHT, minHeight ?? 0);
  const height = Math.min(natural, maxHeight);
  const shown = Math.max(1, Math.floor(height / (px * LINE_HEIGHT) + 0.01));
  return { fontPx: px, height, lines: shown, truncated: lines > shown };
}

/** Top of the nearest block below `i` that overlaps it horizontally, else `bottom`. */
export function spaceBelow(rects: LogicalRect[], i: number, bottom: number): number {
  const r = rects[i];
  let limit = bottom;
  rects.forEach((o, j) => {
    if (j === i) return;
    const overlaps = o.x < r.x + r.width && r.x < o.x + o.width;
    if (overlaps && o.y >= r.y + r.height - 0.5 && o.y < limit) limit = o.y;
  });
  return limit;
}

export const overlayApi = {
  captureSupport: () => invoke<{ excluded: boolean }>("overlay_capture_support"),
  snapshot: () => invoke<OverlaySnapshot | null>("overlay_snapshot"),
  /** Tells the core whether any block of `jobId` is cut: flags only, never text (AC-039-07). */
  truncated: (jobId: number, any: boolean) => invoke<void>("overlay_truncated", { jobId, any }),
};

function createOverlay() {
  let jobId = $state<number | null>(null);
  // Per-block coalescer (AC-007-15): the first chunk of a block is drawn at once,
  // later ones keep the newest text and are drawn at most every 50 ms.
  const chunkTimers: Record<number, ReturnType<typeof setTimeout>> = {};
  const pendingChunks: Record<number, string> = {};
  let blocks = $state<OverlayBlock[]>([]);
  let fading = $state(false);
  let aiFull = $state(false);
  let keepMs = 1500;
  let fadeTimer: ReturnType<typeof setTimeout> | null = null;
  let aiTimer: ReturnType<typeof setTimeout> | null = null;
  let keptChip = $state<LangCode | null>(null);
  let chipTimer: ReturnType<typeof setTimeout> | null = null;
  /** The full AI notice was shown since the overlay opened. */
  let aiShown = false;

  function clearFade() {
    if (fadeTimer) clearTimeout(fadeTimer);
    fadeTimer = null;
    fading = false;
  }

  function clearChunks(index?: number) {
    const indexes = index === undefined ? Object.keys(chunkTimers).map(Number) : [index];
    for (const i of indexes) {
      if (i in chunkTimers) clearTimeout(chunkTimers[i]);
      delete chunkTimers[i];
      delete pendingChunks[i];
    }
    if (index === undefined) for (const k of Object.keys(pendingChunks)) delete pendingChunks[Number(k)];
  }

  function clear() {
    clearFade();
    clearChunks();
    blocks = [];
    jobId = null;
  }

  function onOcr(e: OcrEvent & { blocks?: OverlayBlockEvent[] }) {
    if (!e.text) {
      // AC-007-05: keep the translation `keep_result_ms`, then hide.
      if (!blocks.length || fadeTimer) return;
      if (keepMs <= 0) return clear();
      fading = true;
      fadeTimer = setTimeout(clear, keepMs);
      return;
    }
    const next = e.blocks ?? [];
    if (!next.length) {
      // Text without blocks (panel-mode job): whatever is drawn is stale.
      clear();
      return;
    }
    clearFade();
    clearChunks();
    jobId = e.job_id;
    blocks = next.map((b) => ({ ...b, translation: null, streaming: false, kept: false }));
  }

  function paintChunk(index: number, text: string) {
    const b = blocks[index];
    if (!b || (b.translation !== null && !b.streaming)) return;
    blocks = blocks.map((x, i) => (i === index ? { ...x, translation: text, streaming: true } : x));
    markFirstTranslation();
  }

  function armChunkTimer(index: number) {
    chunkTimers[index] = setTimeout(() => {
      delete chunkTimers[index];
      const next = pendingChunks[index];
      delete pendingChunks[index];
      if (next === undefined) return;
      paintChunk(index, next);
      armChunkTimer(index);
    }, STREAM_PAINT_MS);
  }

  /** AC-007-14..18: partial text of one block. */
  function onBlockChunk(e: BlockChunkEvent) {
    const b = blocks[e.index];
    // Old job / index out of range (AC-007-18), or the block already finished (AC-007-17).
    if (e.job_id !== jobId || !b || (b.translation !== null && !b.streaming)) return;
    if (e.index in chunkTimers) {
      pendingChunks[e.index] = e.text_so_far;
      return;
    }
    paintChunk(e.index, e.text_so_far);
    armChunkTimer(e.index);
  }

  function onBlock(e: BlockDoneEvent) {
    if (e.job_id !== jobId || !blocks[e.index]) return;
    clearChunks(e.index); // AC-007-17: the final text replaces the partial one at once
    const kept = !!e.kept;
    blocks = blocks.map((b, i) =>
      i === e.index ? { ...b, translation: e.text, streaming: false, kept } : b,
    );
    if (!kept) markFirstTranslation();
  }

  /** AC-036-21: nothing was drawn because every block was already in the target language. */
  function onDone(e: Pick<DoneEvent, "job_id" | "kept">) {
    if (e.job_id !== jobId || !e.kept?.all) return;
    keptChip = e.kept.lang;
    if (chipTimer) clearTimeout(chipTimer);
    chipTimer = setTimeout(() => {
      keptChip = null;
      chipTimer = null;
    }, KEPT_CHIP_MS);
  }

  function markFirstTranslation() {
    // AC-007-07: full notice for a few seconds after the first translation (a first chunk counts).
    if (!aiShown) {
      aiShown = true;
      aiFull = true;
      if (aiTimer) clearTimeout(aiTimer);
      aiTimer = setTimeout(() => {
        aiFull = false;
        aiTimer = null;
      }, AI_NOTICE_FULL_MS);
    }
  }

  function onState(s: PipelineState) {
    if (s.status === "held") {
      // SPEC-039 AC-039-35, 40: a frozen translation stays; a fading one stops fading.
      clearFade();
      return;
    }
    if (!s.running) {
      // AC-007-06: the window is hidden; start fresh next time.
      clear();
      aiShown = false;
      aiFull = false;
      if (aiTimer) clearTimeout(aiTimer);
      aiTimer = null;
    }
  }

  const unlisten: UnlistenFn[] = [];

  return {
    get blocks() {
      return blocks;
    },
    get fading() {
      return fading;
    },
    /** Some translation is on screen (the AI notice must be visible). */
    get hasTranslation() {
      return blocks.some((b) => b.translation && !b.kept);
    },
    /** Language of the "Đã là …" chip while it shows, else null (AC-036-21). */
    get keptChip() {
      return keptChip;
    },
    get aiFull() {
      return aiFull;
    },
    setKeepMs(ms: number) {
      keepMs = ms;
    },
    /** Job whose blocks are on screen (keys per-block state in the page). */
    get jobId() {
      return jobId;
    },
    handle: { onOcr, onBlock, onBlockChunk, onState, onDone },
    async connect() {
      if (unlisten.length) return;
      unlisten.push(
        await listen<OcrEvent & { blocks?: OverlayBlockEvent[] }>(EVENTS.ocr, ({ payload }) =>
          onOcr(payload),
        ),
        await listen<BlockDoneEvent>(BLOCK_EVENT, ({ payload }) => onBlock(payload)),
        await listen<BlockChunkEvent>(BLOCK_CHUNK_EVENT, ({ payload }) => onBlockChunk(payload)),
        await listen<PipelineState>(EVENTS.state, ({ payload }) => onState(payload)),
        await listen<DoneEvent>(EVENTS.done, ({ payload }) => onDone(payload)),
      );
      // The window may open after the blocks were announced (static screen → no
      // new OCR): start from the core's snapshot.
      try {
        const snap = await overlayApi.snapshot();
        if (snap && snap.job_id !== jobId && snap.blocks.length) {
          const text = snap.blocks.map((b) => b.text).join("\n");
          onOcr({ job_id: snap.job_id, text, source: null, target: "vi", ms: 0, blocks: snap.blocks });
          snap.translations.forEach((t, index) => {
            if (t != null) onBlock({ job_id: snap.job_id, index, text: t, kept: snap.kept?.[index] });
          });
        }
      } catch {
        /* core not ready */
      }
    },
    disconnect() {
      unlisten.splice(0).forEach((u) => u());
      reset();
    },
    reset,
  };

  function reset() {
    clear();
    keptChip = null;
    if (chipTimer) clearTimeout(chipTimer);
    chipTimer = null;
    aiShown = false;
    aiFull = false;
    if (aiTimer) clearTimeout(aiTimer);
    aiTimer = null;
  }
}

export const overlay = createOverlay();
