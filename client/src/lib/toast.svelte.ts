// Toast store (SPEC-025): one shared list for the main window.
import { untrack } from "svelte";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { toastMessage, type AppErrorView } from "./errors";

export type ToastKind = "error" | "warn" | "success" | "info";

export interface ToastAction {
  label: string;
  run: () => unknown;
}

export interface ToastOptions {
  key?: string;
  action?: ToastAction;
  /** A second, quieter choice next to `action` (SPEC-040 AC-040-44). */
  secondaryAction?: ToastAction;
  /** `null` = never hides on its own. Defaults per kind. */
  durationMs?: number | null;
}

export interface ToastInput extends ToastOptions {
  kind: ToastKind;
  message: string;
  /** Error code of a `toast://show` toast: lets a page that mounts later add its buttons. */
  code?: string;
}

export interface ToastItem {
  readonly id: number;
  readonly kind: ToastKind;
  readonly message: string;
  readonly key: string;
  readonly code?: string;
  /** Times the same toast was raised (AC-025-07). */
  readonly count: number;
  readonly action?: ToastAction;
  readonly secondaryAction?: ToastAction;
  readonly durationMs: number | null;
}

/** Event Rust sends: `{ kind, code, params, key? }` (AC-030-25); the text is worded here, when shown. */
export const TOAST_EVENT = "toast://show";
export const MAX_TOASTS = 3;
export const DEFAULT_DURATION: Record<ToastKind, number | null> = {
  error: null,
  warn: 6000,
  success: 4000,
  info: 4000,
};

const KINDS: readonly string[] = ["error", "warn", "success", "info"];

interface Timing {
  timer: ReturnType<typeof setTimeout> | null;
  remaining: number;
  startedAt: number;
}

type EventActions = Pick<ToastOptions, "action" | "secondaryAction">;
type EventActionsProvider = (code: string) => EventActions | undefined;

function createToasts() {
  /** Builds the buttons for a `toast://show` toast from its code (AC-025-21); set by the Translate page. */
  let actionsFor: EventActionsProvider | null = null;
  let items = $state<ToastItem[]>([]);
  const timing: Record<number, Timing> = {};
  let nextId = 1;
  /** Toasts the pointer / focus is on: their clock must not restart (AC-025-05). */
  const held: Record<number, true> = {};
  let unlisten: UnlistenFn | null = null;
  /** Bumped by connect / disconnect so a late `listen` result can be dropped. */
  let generation = 0;
  let connecting = false;

  function clear(id: number) {
    const t = timing[id];
    if (t?.timer) clearTimeout(t.timer);
    delete timing[id];
    delete held[id];
  }

  function arm(id: number, ms: number | null) {
    const wasHeld = held[id] === true;
    clear(id);
    if (wasHeld) held[id] = true;
    if (ms === null) return;
    const t: Timing = { timer: null, remaining: ms, startedAt: Date.now() };
    // Still under the pointer / focus: the fresh time starts on release.
    if (!wasHeld) t.timer = setTimeout(() => dismiss(id), ms);
    timing[id] = t;
  }

  function dismiss(id: number) {
    clear(id);
    items = items.filter((i) => i.id !== id);
  }

  /** Callable from an `$effect` without subscribing it to the list (no loop). */
  function show(input: ToastInput): number {
    return untrack(() => add(input));
  }

  function add(input: ToastInput): number {
    const key = input.key ?? `${input.kind}${input.message}`;
    const durationMs = input.durationMs === undefined ? DEFAULT_DURATION[input.kind] : input.durationMs;
    const same = items.find((i) => i.key === key && i.kind === input.kind);
    if (same) {
      const merged: ToastItem = {
        ...same,
        message: input.message,
        code: input.code ?? same.code,
        action: input.action ?? same.action,
        secondaryAction: input.secondaryAction ?? same.secondaryAction,
        durationMs,
        count: same.count + 1,
      };
      items = [...items.filter((i) => i.id !== same.id), merged];
      arm(same.id, durationMs);
      return same.id;
    }
    const id = nextId++;
    items = [
      ...items,
      {
        id,
        kind: input.kind,
        message: input.message,
        key,
        code: input.code,
        count: 1,
        action: input.action,
        secondaryAction: input.secondaryAction,
        durationMs,
      },
    ];
    arm(id, durationMs);
    while (items.length > MAX_TOASTS) {
      // Oldest non-error first; only errors left: the oldest error (AC-025-06).
      const victim = items.slice(0, -1).find((i) => i.kind !== "error") ?? items[0];
      dismiss(victim.id);
    }
    return id;
  }

  /** Stops the auto-hide clock while the pointer / focus is on the toast (AC-025-05). */
  function pause(id: number) {
    held[id] = true;
    const t = timing[id];
    if (!t?.timer) return;
    clearTimeout(t.timer);
    t.timer = null;
    t.remaining = Math.max(0, t.remaining - (Date.now() - t.startedAt));
  }

  function resume(id: number) {
    delete held[id];
    const t = timing[id];
    if (!t || t.timer) return;
    t.startedAt = Date.now();
    t.timer = setTimeout(() => dismiss(id), t.remaining);
  }

  return {
    get items(): readonly ToastItem[] {
      return items;
    },
    show,
    dismiss,
    pause,
    resume,
    error: (message: string, o?: ToastOptions) => show({ ...o, kind: "error", message }),
    warn: (message: string, o?: ToastOptions) => show({ ...o, kind: "warn", message }),
    success: (message: string, o?: ToastOptions) => show({ ...o, kind: "success", message }),
    info: (message: string, o?: ToastOptions) => show({ ...o, kind: "info", message }),
    /** The page that knows how to act on a refused start registers its button builder here. */
    setEventActions(fn: EventActionsProvider | null) {
      actionsFor = fn;
      // the main window can be shown / navigated to the Translate page after the
      // toast arrived (▶ on the region bar): give the toasts already up their buttons.
      // untrack: this runs inside the page's $effect, which must not subscribe to the list.
      if (fn) {
        untrack(() => {
          items = items.map((i) => {
            if (!i.code || i.action || i.secondaryAction) return i;
            const a = fn(i.code);
            return a ? { ...i, ...a } : i;
          });
        });
      }
    },
    /** Listens to `toast://show` from Rust (AC-025-18); idempotent. */
    async connect() {
      if (unlisten || connecting) return;
      connecting = true;
      const mine = ++generation;
      let fn: UnlistenFn;
      try {
        fn = await listen<{ kind?: string; code?: string; params?: AppErrorView["params"]; key?: string }>(
          TOAST_EVENT,
          ({ payload }) => {
            if (!payload || typeof payload.code !== "string" || !KINDS.includes(payload.kind ?? "")) return;
            show({
              kind: payload.kind as ToastKind,
              message: toastMessage(payload.code, payload.params),
              key: payload.key,
              code: payload.code,
              ...actionsFor?.(payload.code),
            });
          },
        );
      } finally {
        connecting = false;
      }
      if (mine !== generation)
        fn(); // disconnected while listening: no leak
      else unlisten = fn;
    },
    disconnect() {
      generation++;
      unlisten?.();
      unlisten = null;
    },
    /** Tests: drop everything, including timers. */
    reset() {
      for (const id of Object.keys(timing)) clear(Number(id));
      for (const k of Object.keys(held)) delete held[Number(k)];
      items = [];
      actionsFor = null;
    },
  };
}

export const toast = createToasts();
