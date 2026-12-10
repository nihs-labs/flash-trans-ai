// "Busy" indicator state (SPEC-036 §4.2). Pure state machine + a small store.
// It only listens to events the core already emits; nothing new is sent from Rust.
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { PipelineState } from "./pipeline.svelte";

export type BusyPhase = "off" | "processing" | "receiving";

/** The indicator shows after this long of uninterrupted work (AC-036-30/31). */
export const SHOW_AFTER_MS = 300;
/** Once shown it stays at least this long, so it never flickers (AC-036-35/36). */
export const HOLD_MS = 400;

export type BusyEvent =
  | { t: number; type: "state"; status: PipelineState["status"] }
  /** `pipeline://ocr`: the id of the job now being worked on. */
  | { t: number; type: "ocr"; jobId: number }
  /** `translate://chunk` or `translate://block_chunk`. */
  | { t: number; type: "chunk"; jobId: number };

type Untimed<T> = T extends unknown ? Omit<T, "t"> : never;

interface Machine {
  busy: boolean;
  since: number;
  shownAt: number | null;
  receiving: boolean;
  job: number | null;
}

const fresh = (): Machine => ({ busy: false, since: 0, shownAt: null, receiving: false, job: null });

/** Lets time pass up to `t`: the indicator appears / disappears when its time comes. */
function advance(m: Machine, t: number) {
  if (m.busy && m.shownAt === null && t - m.since >= SHOW_AFTER_MS) m.shownAt = m.since + SHOW_AFTER_MS;
  if (!m.busy && m.shownAt !== null && t >= m.shownAt + HOLD_MS) {
    m.shownAt = null;
    m.receiving = false;
  }
}

function apply(m: Machine, e: BusyEvent) {
  advance(m, e.t);
  if (e.type === "state") {
    const working = e.status === "ocr" || e.status === "translating";
    if (working) {
      if (!m.busy) {
        // Also right after the indicator was released while still held: it stays shown.
        m.busy = true;
        m.since = e.t;
        m.receiving = false;
      }
      if (e.status === "ocr") {
        // A new job starts at `ocr` (also when a newer job replaced a running one);
        // its id arrives on the next `pipeline://ocr`. A re-translate skips `ocr`
        // and keeps the id of its own `pipeline://ocr`, which came just before.
        m.receiving = false;
        m.job = null;
      }
    } else {
      m.busy = false;
    }
    advance(m, e.t);
  } else if (e.type === "ocr") {
    m.job = e.jobId;
  } else if (m.busy && m.job === e.jobId) {
    m.receiving = true;
  }
}

function phaseOf(m: Machine): BusyPhase {
  if (m.shownAt === null) return "off";
  return m.receiving ? "receiving" : "processing";
}

/** Next moment `m` changes by itself (appear or release), or null. */
function nextWake(m: Machine): number | null {
  if (m.busy && m.shownAt === null) return m.since + SHOW_AFTER_MS;
  if (!m.busy && m.shownAt !== null) return m.shownAt + HOLD_MS;
  return null;
}

/** Phase at `nowMs` after replaying `events` (ordered by time). */
export function busyPhase(events: BusyEvent[], nowMs: number): BusyPhase {
  const m = fresh();
  for (const e of events) apply(m, e);
  advance(m, nowMs);
  return phaseOf(m);
}

/** The events the core already emits (names as in `pipeline.svelte.ts` / `overlay.svelte.ts`;
 * not imported from there so the pipeline store can feed this one without a cycle). */
export const BUSY_EVENTS = {
  state: "pipeline://state",
  ocr: "pipeline://ocr",
  chunk: "translate://chunk",
  blockChunk: "translate://block_chunk",
} as const;

function createBusy(now: () => number = () => Date.now()) {
  let phase = $state<BusyPhase>("off");
  /** The translation is frozen (SPEC-039 AC-039-46): the frame shows a dotted border. */
  let held = $state(false);
  /** A state event arrived: an older answer of `pipeline_state` must not override it. */
  let heldKnown = false;
  const m = fresh();
  let timer: ReturnType<typeof setTimeout> | null = null;
  const unlisten: UnlistenFn[] = [];

  function refresh() {
    if (timer) clearTimeout(timer);
    timer = null;
    const t = now();
    advance(m, t);
    phase = phaseOf(m);
    const wake = nextWake(m);
    if (wake !== null) {
      timer = setTimeout(refresh, Math.max(0, wake - t));
    }
  }

  function feed(e: Untimed<BusyEvent>) {
    apply(m, { ...e, t: now() } as BusyEvent);
    refresh();
  }

  return {
    get phase() {
      return phase;
    },
    get held() {
      return held;
    },
    /** Initial state of a window opened late; ignored once an event has been seen. */
    initHeld(h: boolean) {
      if (!heldKnown) held = h;
    },
    handle: {
      state: (status: PipelineState["status"]) => {
        held = status === "held";
        heldKnown = true;
        feed({ type: "state", status });
      },
      ocr: (jobId: number) => feed({ type: "ocr", jobId }),
      chunk: (jobId: number) => feed({ type: "chunk", jobId }),
    },
    async connect() {
      if (unlisten.length) return;
      unlisten.push(
        await listen<PipelineState>(BUSY_EVENTS.state, ({ payload }) => this.handle.state(payload.status)),
        await listen<{ job_id: number }>(BUSY_EVENTS.ocr, ({ payload }) => this.handle.ocr(payload.job_id)),
        await listen<{ job_id: number }>(BUSY_EVENTS.chunk, ({ payload }) =>
          this.handle.chunk(payload.job_id),
        ),
        await listen<{ job_id: number }>(BUSY_EVENTS.blockChunk, ({ payload }) =>
          this.handle.chunk(payload.job_id),
        ),
      );
    },
    disconnect() {
      unlisten.splice(0).forEach((u) => u());
      this.reset();
    },
    reset() {
      if (timer) clearTimeout(timer);
      timer = null;
      Object.assign(m, fresh());
      phase = "off";
      held = false;
      heldKnown = false;
    },
  };
}

export const busy = createBusy();
