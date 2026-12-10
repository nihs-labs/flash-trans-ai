// Feedback of a run (SPEC-036 §4.4): what the control bar and the floating window say
// between "▶ pressed" and "first result / no text / error". Pure state machine + a small
// store, shaped like `busy.svelte.ts`. It only follows events the core already emits.
import { HOLD_MS } from "./busy.svelte";

export type RunPhase = "off" | "starting" | "waiting" | "slow" | "ready" | "no_text" | "error";

/** `waiting` this long becomes `slow` (AC-036-89, Q21). */
export const SLOW_AFTER_MS = 10_000;
/** A spinner that was shown stays at least this long (AC-036-87; the `HOLD_MS` of §4.2). */
export const SPINNER_HOLD_MS = HOLD_MS;

export type RunEvent =
  | {
      t: number;
      type: "state";
      status: string;
      running: boolean;
      reason: string | null;
      /** The answer of `pipeline_state` in a window opened late (§6.8). */
      initial?: boolean;
    }
  /** `pipeline://ocr`; `empty` = no text was read. */
  | { t: number; type: "ocr"; jobId: number; empty: boolean; ocrOnly?: boolean }
  /** First chunk / block / done / translate error of a job. */
  | { t: number; type: "answer"; jobId: number }
  /** ▶ pressed on the bar. */
  | { t: number; type: "click" }
  /** `toolbar_start` answered. */
  | { t: number; type: "startResult"; started: boolean }
  /** A window opened late already has a result on screen. */
  | { t: number; type: "ready" };

export type Untimed<T> = T extends unknown ? Omit<T, "t"> : never;

export interface RunFeedback {
  phase: RunPhase;
  /** Error reason code while `phase = "error"`. Never the technical message. */
  reason: string | null;
  /** The spinner is showing (starting / waiting / slow, or still held for 400 ms). */
  spinner: boolean;
  /** The text was read and a translation is awaited: the label says "Đang dịch…". */
  translating: boolean;
}

export interface RunOptions {
  /** Mode before the first `pipeline://ocr` of the lap says which it is. */
  ocrOnly?: boolean;
}

interface Machine {
  lap: boolean;
  /** Start of the wait (for `slow`); null = unknown (window opened late). */
  waitSince: number | null;
  starting: boolean;
  /** A state event came in since the last click: it is newer than the `toolbar_start` answer. */
  stateSinceClick: boolean;
  error: string | null;
  isError: boolean;
  ocrCount: number;
  anyText: boolean;
  ocrOnly: boolean | null;
  textJob: number | null;
  answered: boolean;
  /** Since when a spinner has been showing; null = none (or its hold is over). */
  spinSince: number | null;
  spinPhase: "starting" | "waiting" | "slow";
}

const fresh = (): Machine => ({
  lap: false,
  waitSince: null,
  starting: false,
  stateSinceClick: false,
  error: null,
  isError: false,
  ocrCount: 0,
  anyText: false,
  ocrOnly: null,
  textJob: null,
  answered: false,
  spinSince: null,
  spinPhase: "waiting",
});

function openLap(m: Machine, t: number, initial = false) {
  m.lap = true;
  m.waitSince = initial ? null : t;
  m.ocrCount = 0;
  m.anyText = false;
  m.ocrOnly = null;
  m.textJob = null;
  m.answered = false;
}

function closeLap(m: Machine) {
  m.lap = false;
  m.waitSince = null;
  m.ocrCount = 0;
  m.anyText = false;
  m.textJob = null;
  m.answered = false;
}

const isSpin = (p: RunPhase) => p === "starting" || p === "waiting" || p === "slow";

/** The phase before the 400 ms spinner hold. */
function rawPhase(m: Machine, now: number): RunPhase {
  if (m.isError) return "error";
  if (m.starting) return "starting";
  if (!m.lap) return "off";
  if (m.answered) return "ready";
  if (m.ocrCount > 0 && !m.anyText) return "no_text";
  return m.waitSince !== null && now - m.waitSince >= SLOW_AFTER_MS ? "slow" : "waiting";
}

/** Keeps the spinner bookkeeping in line with time `now`. */
function settle(m: Machine, now: number) {
  const raw = rawPhase(m, now);
  if (isSpin(raw)) {
    if (m.spinSince === null) m.spinSince = now;
    m.spinPhase = raw as Machine["spinPhase"];
  } else if (raw === "off" || raw === "error") {
    m.spinSince = null; // no hold for a pause or an error (AC-036-93)
  } else if (m.spinSince !== null && now >= m.spinSince + SPINNER_HOLD_MS) {
    m.spinSince = null;
  }
}

function apply(m: Machine, e: RunEvent) {
  settle(m, e.t);
  switch (e.type) {
    case "click":
      m.starting = true;
      m.stateSinceClick = false;
      m.isError = false;
      m.error = null;
      break;
    case "startResult":
      m.starting = false;
      // The loop is on: a lap is open even before the state event arrives.
      // ...unless a state event already said how the run is (e.g. an error that stopped it).
      if (e.started && !m.lap && !m.stateSinceClick) openLap(m, e.t);
      break;
    case "state": {
      m.stateSinceClick = true;
      if (e.status === "error") {
        m.isError = true;
        m.error = e.reason;
      } else {
        m.isError = false;
        m.error = null;
      }
      if (e.running) {
        m.starting = false;
        if (!m.lap) openLap(m, e.t, e.initial === true);
      } else if (e.status === "error" || e.status === "paused" || e.status === "idle") {
        closeLap(m); // `held` keeps the lap (a freeze is not the end of a run)
      }
      break;
    }
    case "ocr":
      if (!m.lap) openLap(m, e.t);
      if (m.waitSince === null) m.waitSince = e.t;
      m.ocrCount += 1;
      if (e.ocrOnly !== undefined) m.ocrOnly = e.ocrOnly;
      if (!e.empty) {
        m.anyText = true;
        m.textJob = e.jobId;
        if (m.ocrOnly === true) m.answered = true; // the text is the result (AC-036-87)
      }
      break;
    case "answer":
      if (m.lap && m.textJob === e.jobId) m.answered = true; // not a stale job (AC-036-88)
      break;
    case "ready":
      if (m.lap) m.answered = true;
      break;
  }
  settle(m, e.t);
}

function view(m: Machine, now: number, opts: RunOptions): RunFeedback {
  settle(m, now);
  let phase = rawPhase(m, now);
  let spinner = isSpin(phase);
  if (!spinner && phase !== "off" && phase !== "error" && m.spinSince !== null) {
    // Result arrived before the spinner was on for 400 ms: it keeps turning.
    phase = m.spinPhase;
    spinner = true;
  }
  const ocrOnly = m.ocrOnly ?? opts.ocrOnly ?? false;
  return {
    phase,
    reason: phase === "error" ? m.error : null,
    spinner,
    translating: m.anyText && !ocrOnly,
  };
}

/** Next moment the view changes by itself (slow, end of the hold), or null. */
function nextWake(m: Machine, now: number): number | null {
  const raw = rawPhase(m, now);
  if (raw === "waiting" && m.waitSince !== null) return m.waitSince + SLOW_AFTER_MS;
  if (!isSpin(raw) && raw !== "off" && raw !== "error" && m.spinSince !== null) {
    return m.spinSince + SPINNER_HOLD_MS;
  }
  return null;
}

/** Phase at `nowMs` after replaying `events` (ordered by time). */
export function runFeedback(events: RunEvent[], nowMs: number, opts: RunOptions = {}): RunFeedback {
  const m = fresh();
  for (const e of events) apply(m, e);
  return view(m, nowMs, opts);
}

/** Event names the core already emits (see `busy.svelte.ts`). */
export interface StateLike {
  status: string;
  running: boolean;
  reason: string | null;
}

function createRunFeedback(now: () => number = () => Date.now()) {
  let snap = $state<RunFeedback>({ phase: "off", reason: null, spinner: false, translating: false });
  const m = fresh();
  let timer: ReturnType<typeof setTimeout> | null = null;

  function refresh() {
    if (timer) clearTimeout(timer);
    timer = null;
    const t = now();
    const v = view(m, t, {});
    if (
      v.phase !== snap.phase ||
      v.reason !== snap.reason ||
      v.spinner !== snap.spinner ||
      v.translating !== snap.translating
    ) {
      snap = v;
    }
    const wake = nextWake(m, t);
    if (wake !== null) timer = setTimeout(refresh, Math.max(0, wake - t));
  }

  function feed(e: Untimed<RunEvent>) {
    apply(m, { ...e, t: now() } as RunEvent);
    refresh();
  }

  return {
    get phase() {
      return snap.phase;
    },
    get reason() {
      return snap.reason;
    },
    get spinner() {
      return snap.spinner;
    },
    get translating() {
      return snap.translating;
    },
    handle: {
      state: (s: StateLike, initial = false) =>
        feed({ type: "state", status: s.status, running: s.running, reason: s.reason, initial }),
      ocr: (jobId: number, empty: boolean, ocrOnly?: boolean) => feed({ type: "ocr", jobId, empty, ocrOnly }),
      answer: (jobId: number) => feed({ type: "answer", jobId }),
      click: () => feed({ type: "click" }),
      startResult: (started: boolean) => feed({ type: "startResult", started }),
      ready: () => feed({ type: "ready" }),
    },
    reset() {
      if (timer) clearTimeout(timer);
      timer = null;
      Object.assign(m, fresh());
      snap = { phase: "off", reason: null, spinner: false, translating: false };
    },
  };
}

export const runFeedbackStore = createRunFeedback();
