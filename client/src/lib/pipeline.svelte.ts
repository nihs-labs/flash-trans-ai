// Translation pipeline store (SPEC-002 / SPEC-004 / SPEC-005).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { LangCode as Lang } from "./api";
import { busy } from "./busy.svelte";
import { runFeedbackStore } from "./run-feedback.svelte";
import { t, formatNumber } from "./i18n/index.svelte";
import type { DeviceInfo } from "./compute.svelte";

/** `held` = the translation is frozen: nothing is captured, the result stays (SPEC-039). */
export type Status = "idle" | "watching" | "ocr" | "translating" | "paused" | "held" | "error";

export interface PipelineState {
  status: Status;
  reason: string | null;
  message: string | null;
  last_change_ms: number | null;
  /** Capture loop active (an OCR error keeps it running). */
  running: boolean;
}

export interface StartError {
  reason: string;
  message: string;
}

/** Why the core refused to freeze (SPEC-039 AC-039-33, 34). */
export interface HoldError {
  reason: "not_running" | "nothing_to_hold";
}

/** State of the freeze button, the same rules in the toolbar, the floating window and the Translate page. */
export interface HoldControl {
  /** The pipeline is frozen: the button resumes (AC-039-51). */
  held: boolean;
  disabled: boolean;
  /** Visible name / `aria-label`, without keys. */
  label: string;
  /** Tooltip: the label plus keys, or why the button is disabled. */
  title: string;
}

/** Pure: the freeze button for the pipeline status and whether a result is on screen (AC-039-51). */
export function holdControl(status: Status, running: boolean, hasResult: boolean, keys = ""): HoldControl {
  const withKeys = (label: string) => (keys ? `${label} (${keys})` : label);
  if (status === "held") {
    const label = t("hold.resume");
    return { held: true, disabled: false, label, title: withKeys(label) };
  }
  const label = t("hold.freeze");
  if (!running) return { held: false, disabled: true, label, title: t("hold.not_running") };
  if (!hasResult) return { held: false, disabled: true, label, title: t("hold.nothing_to_hold") };
  return { held: false, disabled: false, label, title: withKeys(label) };
}

export interface OcrEvent {
  job_id: number;
  text: string;
  source: Lang | null;
  target: Lang;
  ms: number;
  /** "Read text only" (SPEC-040): `text` is the whole result, no translation follows. */
  ocr_only?: boolean;
  /** `text` with one \n per OCR line (AC-040-30); absent = same as `text`. */
  original?: string;
}

export interface ChunkEvent {
  job_id: number;
  text_so_far: string;
}

/** Parts of a result that were not sent to the model (SPEC-036). */
export interface KeptInfo {
  /** Every block was already in the target language. */
  all: boolean;
  /** Number of blocks kept as they are. */
  count: number;
  reason: "same_as_target" | "no_letters" | null;
  /** The target language: what the kept blocks already are. */
  lang: Lang;
  /** Result parts in order; empty when nothing was kept. */
  segments: { text: string; kept: boolean }[];
}

export const NO_KEPT: KeptInfo = { all: false, count: 0, reason: null, lang: "vi", segments: [] };

export interface DoneEvent {
  job_id: number;
  text: string;
  ms: number;
  cached: boolean;
  suspicious: boolean;
  note: string | null;
  /** Absent in events from an older core. */
  kept?: KeptInfo;
}

export interface JobErrorEvent {
  job_id: number;
  message: string;
}

export interface Result {
  jobId: number;
  original: string;
  source: Lang | null;
  target: Lang;
  translation: string;
  streaming: boolean;
  /** OCR + translation time in ms; null while streaming. */
  ms: number | null;
  cached: boolean;
  suspicious: boolean;
  note: string | null;
  /** SPEC-036: what was kept as is. */
  kept: KeptInfo;
  /** The translation split into lines; `kept` marks the ones not translated. */
  segments: { text: string; kept: boolean }[];
  error: string | null;
  /** Original text disappeared; translation is kept for `keep_result_ms`. */
  fading: boolean;
  /** "Read text only" (SPEC-040): `original` is the result, there is no translation. */
  ocrOnly: boolean;
}

export interface HistoryItem {
  original: string;
  translation: string;
  source: Lang | null;
  target: Lang;
}

export const EVENTS = {
  state: "pipeline://state",
  ocr: "pipeline://ocr",
  chunk: "translate://chunk",
  done: "translate://done",
  error: "translate://error",
  model: "translate://model",
  /** Overlay mode answers; only used to end the wait of the run feedback (SPEC-036 §4.4). */
  blockChunk: "translate://block_chunk",
  block: "translate://block",
} as const;

/** The translation model: loaded, loading or freed after idling (SPEC-021). */
export type ModelState = "unloaded" | "loading" | "ready";

/** Streaming text is drawn at most once per this many ms (SPEC-005 AC-005-32). */
export const STREAM_PAINT_MS = 50;

/** "tiếng Việt" / "tiếng Anh" / "tiếng Nhật" (SPEC-036 §6.6). */
export const LANG_NAMES: Record<Lang, string> = {
  get vi() {
    return t("pipeline.vietnamese");
  },
  get en() {
    return t("pipeline.english");
  },
  get ja() {
    return t("pipeline.japanese");
  },
};

/** Note for a result that needed no translation, or null (AC-036-17/19). */
export function keptNote(r: Pick<Result, "kept">): string | null {
  const k = r.kept;
  if (!k.all) return null;
  if (k.reason === "no_letters") return t("pipeline.no_text_to_translate");
  return t("pipeline.already_not_translated", { lang: LANG_NAMES[k.lang] });
}

/** "Giữ nguyên 1 đoạn đã là tiếng Việt" for a partly kept result (AC-036-18). */
export function keptCountNote(r: Pick<Result, "kept">): string | null {
  const k = r.kept;
  if (k.all || k.count <= 0) return null;
  return t("pipeline.kept_paragraphs_that_are_already", { count: k.count, lang: LANG_NAMES[k.lang] });
}

export const aiNotice = () => t("pipeline.ai_generated_content_is_for");
export const HISTORY_MAX = 50;

export const pipelineApi = {
  start: () => invoke<PipelineState>("pipeline_start"),
  pause: () => invoke<PipelineState>("pipeline_pause"),
  /** Freezes the translation (SPEC-039); rejects with a `HoldError`. */
  hold: () => invoke<PipelineState>("pipeline_hold"),
  /** "Dịch tiếp": back to watching; rejects with a `StartError`. */
  resume: () => invoke<PipelineState>("pipeline_resume"),
  state: () => invoke<PipelineState>("pipeline_state"),
  retranslate: () => invoke<boolean>("pipeline_retranslate"),
  /** The result on screen, for a window that opened after the events. */
  lastResult: () =>
    invoke<{ ocr: OcrEvent; done: DoneEvent | null; error?: string | null } | null>("pipeline_last_result"),
  permissionStatus: () => invoke<"granted" | "denied">("permission_status"),
  openPermissionSettings: () => invoke<void>("permission_open_settings"),
  /** Restarts the app so a newly granted permission applies (AC-002-14). */
  restartApp: () => invoke<void>("app_restart"),
  showFloat: () => invoke<void>("float_show"),
  hideFloat: () => invoke<void>("float_hide"),
};

export function isStartError(e: unknown): e is StartError {
  return !!e && typeof e === "object" && "reason" in e && "message" in e;
}

/**
 * Reasons the core gives when it refuses to start (preflight, `StartError`). The
 * refusal already has its own toast (AC-025-21 / 22), so entering `error` with one
 * of these is not a stopped loop and raises no "Dịch đã dừng" toast.
 */
export const START_REFUSAL_REASONS: readonly string[] = [
  "no_region",
  "missing_ocr_model",
  "missing_translate_model",
  "missing_translator_runtime",
  "permission_denied",
  "update_required",
  "ocr_unreadable_ja",
  "ocr_unreadable_en",
  "ocr_unreadable_vi",
];

/** "0.9 giây" / "từ bộ nhớ đệm" (AC-005-01). */
export function formatMs(r: Pick<Result, "ms" | "cached">): string {
  if (r.cached) return t("pipeline.from_cache");
  if (r.ms == null) return "";
  const s = r.ms / 1000;
  return t("pipeline.s", {
    v: s < 10 ? formatNumber(s, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) : Math.round(s),
  });
}

function createPipeline() {
  let state = $state<PipelineState>({
    status: "idle",
    reason: null,
    message: null,
    last_change_ms: null,
    running: false,
  });
  let result = $state<Result | null>(null);
  let modelState = $state<ModelState>("unloaded");
  /** Where the loaded model runs (SPEC-044 AC-044-43); null while not ready. */
  let modelDevice = $state<DeviceInfo | null>(null);
  let history = $state<HistoryItem[]>([]);
  let keepMs = 1500;
  let fadeTimer: ReturnType<typeof setTimeout> | null = null;
  let ocrMs = 0;
  /** The current `error` episode already raised its toast (survives page remounts). */
  let errorAnnounced = false;

  // Streaming coalescer (AC-005-31..35): the first chunk of a job is drawn at
  // once, later ones keep only the newest text and are drawn at most every 50 ms.
  let pendingChunk: ChunkEvent | null = null;
  let chunkTimer: ReturnType<typeof setTimeout> | null = null;

  function clearChunks() {
    if (chunkTimer) clearTimeout(chunkTimer);
    chunkTimer = null;
    pendingChunk = null;
  }

  function paintChunk(e: ChunkEvent) {
    if (!result || result.jobId !== e.job_id || !result.streaming) return;
    result = { ...result, translation: e.text_so_far, streaming: true, error: null };
  }

  function armChunkTimer() {
    chunkTimer = setTimeout(() => {
      chunkTimer = null;
      const next = pendingChunk;
      pendingChunk = null;
      if (!next) return;
      paintChunk(next);
      armChunkTimer();
    }, STREAM_PAINT_MS);
  }

  function clearFade() {
    if (fadeTimer) clearTimeout(fadeTimer);
    fadeTimer = null;
  }

  function applyState(s: PipelineState, initial = false) {
    state = s;
    runFeedbackStore.handle.state(s, initial); // SPEC-036 §4.4
    if (s.status === "held") {
      // SPEC-039 AC-039-35: a frozen result does not fade away.
      clearFade();
      if (result?.fading) result = { ...result, fading: false };
    }
    busy.handle.state(s.status); // SPEC-036: the busy indicator follows the same events
  }

  /** Bumped by every live event; `restore()` drops a replay that a live event overtook. */
  let liveSeq = 0;

  function onOcr(e: OcrEvent) {
    liveSeq++;
    busy.handle.ocr(e.job_id);
    runFeedbackStore.handle.ocr(e.job_id, !e.text, e.ocr_only === true); // before any early return
    if (!e.text) {
      // AC-005-14: keep the translation a little, then hide.
      if (!result) return;
      clearFade();
      if (keepMs <= 0) {
        result = null;
        return;
      }
      result = { ...result, fading: true };
      fadeTimer = setTimeout(() => {
        result = null;
        fadeTimer = null;
      }, keepMs);
      return;
    }
    // AC-005-15: new text replaces the old one at once.
    clearFade();
    clearChunks();
    ocrMs = e.ms;
    const ocrOnly = e.ocr_only === true;
    result = {
      jobId: e.job_id,
      original: e.original ?? e.text,
      source: e.source,
      target: e.target,
      translation: "",
      // SPEC-040 AC-040-20: no `done` follows, so nothing streams.
      streaming: !ocrOnly,
      ms: null,
      cached: false,
      suspicious: false,
      note: null,
      kept: NO_KEPT,
      segments: [],
      error: null,
      fading: false,
      ocrOnly,
    };
  }

  function onChunk(e: ChunkEvent) {
    busy.handle.chunk(e.job_id);
    runFeedbackStore.handle.answer(e.job_id);
    // Old job (AC-005-34) or already finished (AC-005-33): ignore.
    if (!result || result.jobId !== e.job_id || !result.streaming) return;
    if (chunkTimer) {
      pendingChunk = e;
      return;
    }
    // Nothing drawn in the last 50 ms (the first chunk of a job, or a pause): draw now.
    paintChunk(e);
    armChunkTimer();
  }

  function onDone(e: DoneEvent) {
    liveSeq++;
    runFeedbackStore.handle.answer(e.job_id);
    if (!result || result.jobId !== e.job_id) return;
    clearChunks();
    result = {
      ...result,
      translation: e.text,
      streaming: false,
      ms: e.cached ? e.ms : e.ms + ocrMs,
      cached: e.cached,
      suspicious: e.suspicious,
      note: e.note,
      kept: e.kept ?? NO_KEPT,
      segments: e.kept?.segments ?? [],
      error: null,
    };
    // A fully kept result is not a translation: no "Gần đây" entry (SPEC-009).
    if (e.text && !e.note && !e.kept?.all) {
      const item = {
        original: result.original,
        translation: e.text,
        source: result.source,
        target: result.target,
      };
      history = [item, ...history.filter((h) => h.original !== item.original)].slice(0, HISTORY_MAX);
    }
  }

  function onError(e: JobErrorEvent) {
    liveSeq++;
    runFeedbackStore.handle.answer(e.job_id);
    if (!result || result.jobId !== e.job_id) return;
    clearChunks();
    result = { ...result, streaming: false, error: e.message };
  }

  function onModel(e: { state: ModelState; device?: DeviceInfo }) {
    modelState = e.state;
    modelDevice = e.state === "ready" ? (e.device ?? null) : null;
  }

  const unlisten: UnlistenFn[] = [];

  return {
    get modelState() {
      return modelState;
    },
    get modelDevice() {
      return modelDevice;
    },
    get state() {
      return state;
    },
    get result() {
      return result;
    },
    get history() {
      return history;
    },
    get running() {
      return state.running;
    },
    get held() {
      return state.status === "held";
    },
    /** A result is on screen that can be frozen (SPEC-039 "Có thể giữ"). */
    get canHold() {
      return state.running && !!result;
    },
    /** The freeze button: freezes, or resumes when frozen (AC-039-52). */
    async toggleHold(): Promise<StartError | HoldError | null> {
      try {
        const next = state.status === "held" ? await pipelineApi.resume() : await pipelineApi.hold();
        if (next) applyState(next);
        return null;
      } catch (e) {
        // Refused: the core already routed a failed resume (permission guide / toast, AC-039-93);
        // a refused freeze leaves the state as it was. The caller gets the reason.
        if (e && typeof e === "object" && "reason" in e) return e as StartError | HoldError;
        return { reason: "unknown", message: String(e) };
      }
    },
    setKeepMs(ms: number) {
      keepMs = ms;
    },
    setState(s: PipelineState) {
      applyState(s);
    },
    /** Exposed for tests and for windows that receive events another way. */
    handle: { onOcr, onChunk, onDone, onError, onModel },
    async connect() {
      if (unlisten.length) return;
      unlisten.push(
        await listen<PipelineState>(EVENTS.state, ({ payload }) => applyState(payload)),
        await listen<OcrEvent>(EVENTS.ocr, ({ payload }) => onOcr(payload)),
        await listen<ChunkEvent>(EVENTS.chunk, ({ payload }) => onChunk(payload)),
        await listen<DoneEvent>(EVENTS.done, ({ payload }) => onDone(payload)),
        await listen<JobErrorEvent>(EVENTS.error, ({ payload }) => onError(payload)),
        await listen<{ job_id: number }>(EVENTS.blockChunk, ({ payload }) =>
          runFeedbackStore.handle.answer(payload.job_id),
        ),
        await listen<{ job_id: number }>(EVENTS.block, ({ payload }) =>
          runFeedbackStore.handle.answer(payload.job_id),
        ),
        await listen<{ state: ModelState; device?: DeviceInfo }>(EVENTS.model, ({ payload }) =>
          onModel(payload),
        ),
      );
      try {
        applyState(await pipelineApi.state(), true);
        // A window opened late with a result on screen: the wait is over (§6.8).
        await this.restore();
        if (state.running && result) runFeedbackStore.handle.ready();
      } catch {
        /* core not ready yet */
      }
    },
    /**
     * a window that opened or was shown again after the events shows the
     * current result at once, without waiting for a new frame. Does nothing when it
     * already shows a result.
     */
    async restore(): Promise<void> {
      if (result) return;
      const seq = liveSeq;
      try {
        const last = await pipelineApi.lastResult();
        // A live event (even an empty OCR, a `done` or an error) arrived meanwhile: newer.
        if (!last || result || seq !== liveSeq) return;
        onOcr(last.ocr);
        if (last.done) onDone(last.done);
        else if (last.error) onError({ job_id: last.ocr.job_id, message: last.error });
      } catch {
        /* core not ready yet */
      }
    },
    disconnect() {
      unlisten.splice(0).forEach((u) => u());
      clearFade();
      clearChunks();
      runFeedbackStore.reset(); // drops its timer (SPEC-036 §6.8)
    },
    /**
     * AC-025-24: true once per `error` episode, however often the Translate
     * page is mounted; leaving `error` re-arms it.
     */
    takeErrorAnnouncement(): boolean {
      if (state.status !== "error") {
        errorAnnounced = false;
        return false;
      }
      if (errorAnnounced) return false;
      errorAnnounced = true;
      // AC-025-24 is for a loop that stopped; a refused start has its own toast.
      return !START_REFUSAL_REASONS.includes(state.reason ?? "");
    },
    async toggle(): Promise<StartError | null> {
      try {
        applyState(this.running || this.held ? await pipelineApi.pause() : await pipelineApi.start());
        return null;
      } catch (e) {
        if (isStartError(e)) return e;
        return { reason: "unknown", message: String(e) };
      }
    },
    reset() {
      clearFade();
      clearChunks();
      result = null;
      history = [];
      modelState = "unloaded";
      modelDevice = null;
      errorAnnounced = false;
      busy.reset();
      runFeedbackStore.reset();
      state = { status: "idle", reason: null, message: null, last_change_ms: null, running: false };
    },
  };
}

export const pipeline = createPipeline();

/** Rust asks the Translate page to show the permission guide (AC-002-22). */
export const PERMISSION_REQUIRED_EVENT = "permission://required";

function createPermissionGuide() {
  let required = $state(false);
  let unlisten: UnlistenFn | null = null;
  return {
    get required() {
      return required;
    },
    /** The page took the request over. */
    consume() {
      required = false;
    },
    request() {
      required = true;
    },
    /** Called once by the layout, so it works on any page; idempotent. */
    async connect() {
      if (unlisten) return;
      unlisten = await listen(PERMISSION_REQUIRED_EVENT, () => (required = true));
    },
  };
}

export const permissionGuide = createPermissionGuide();
