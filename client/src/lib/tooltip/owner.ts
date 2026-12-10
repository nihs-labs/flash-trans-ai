// Owner pages (`/toolbar`, `/float`, `/context-button`): the DOM side of the self-drawn tooltip
// (SPEC-001 AC-001-75..79, 85, 86, 95). Rust sends the pointer position (px CSS in this window)
// because WKWebView gives no `:hover` / native tooltip to a window that is not the key window.
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { tooltipApi, TOOLTIP_LEAVE_EVENT, TOOLTIP_POINTER_EVENT } from "./api";
import {
  initialTipState,
  TOOLTIP_DELAY_MS,
  tooltipMachine,
  type TipAction,
  type TipEvent,
  type TipHit,
  type TipState,
} from "./machine";

export interface OwnerOptions {
  doc?: Document;
  api?: Pick<typeof tooltipApi, "show" | "hide">;
  now?: () => number;
  /** This window's label; read from Tauri when not given (null outside Tauri, e.g. in tests). */
  label?: string | null;
}

function ownLabel(): string | null {
  try {
    return getCurrentWebviewWindow().label;
  } catch {
    return null;
  }
}

const TITLED = '[title]:not([title=""])';

/** Starts following the pointer events of Rust; returns what stops it. */
export function bindTooltipOwner(opts: OwnerOptions = {}): () => void {
  const doc = opts.doc ?? document;
  const api = opts.api ?? tooltipApi;
  const now = opts.now ?? (() => Date.now());
  const label = opts.label === undefined ? ownLabel() : opts.label;
  const ids = new WeakMap<Element, number>();
  let nextId = 1;
  let state: TipState = initialTipState;
  let last: { x: number; y: number } | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let hovered: Element | null = null;
  let stopped = false;
  const unlisten: UnlistenFn[] = [];

  const idOf = (el: Element) => {
    let id = ids.get(el);
    if (id === undefined) ids.set(el, (id = nextId++));
    return id;
  };

  function hitAt(x: number, y: number): TipHit | null {
    const el = doc.elementFromPoint(x, y)?.closest(TITLED);
    const text = el?.getAttribute("title") ?? "";
    if (!el || !text.trim()) return null;
    const r = el.getBoundingClientRect();
    return { id: idOf(el), text, anchor: { x: r.x, y: r.y, width: r.width, height: r.height } };
  }

  /** `:hover` does not update in a window that is not key: the page marks the button itself (AC-001-95). */
  function markHover(x: number | null, y: number | null) {
    let next: Element | null = null;
    if (x !== null && y !== null) {
      const b = doc.elementFromPoint(x, y)?.closest("button, [role='button']") ?? null;
      const off = b && (b.hasAttribute("disabled") || b.getAttribute("aria-disabled") === "true");
      next = b && !off ? b : null;
    }
    if (next === hovered) return;
    hovered?.removeAttribute("data-hover");
    next?.setAttribute("data-hover", "");
    hovered = next;
  }

  function run(action: TipAction) {
    if (action.type === "show") void Promise.resolve(api.show(action.text, action.anchor)).catch(() => {});
    else if (action.type === "hide") void Promise.resolve(api.hide()).catch(() => {});
  }

  function dispatch(ev: TipEvent) {
    const t = now();
    const out = tooltipMachine(state, ev, t);
    state = out.state;
    if (timer) clearTimeout(timer);
    timer = null;
    // The delay is a timer, not only the next sample: the tooltip appears at 500 ms sharp.
    if (state.phase === "waiting") {
      timer = setTimeout(() => dispatch({ type: "tick" }), Math.max(0, TOOLTIP_DELAY_MS - (t - state.since)));
    }
    run(out.action);
  }

  function onPointerEvent(x: number, y: number) {
    last = { x, y };
    markHover(x, y);
    dispatch({ type: "pointer", hit: hitAt(x, y) });
  }

  function onLeave() {
    last = null;
    markHover(null, null);
    dispatch({ type: "leave" });
  }

  const onDown = () => dispatch({ type: "pointerdown" });

  // `title` changes while a tooltip is up or counting: update or hide (AC-001-79).
  const observer =
    typeof MutationObserver === "function"
      ? new MutationObserver(() => {
          if (last && state.phase !== "idle") dispatch({ type: "titleChanged", hit: hitAt(last.x, last.y) });
        })
      : null;
  observer?.observe(doc.body, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ["title"],
  });
  doc.addEventListener("pointerdown", onDown, true);

  const keep = (p: Promise<UnlistenFn>) =>
    void p.then((u) => (stopped ? u() : unlisten.push(u))).catch(() => {});
  // A `listen` without a target gets every `emit_to`, whatever window it was meant for (Tauri
  // `match_any_or_filter`): the context button then answered the bar's pointer events.
  // So listen for this window only, and drop an event that names another owner.
  const target = label ? { target: label } : undefined;
  const mine = (owner?: string) => !label || !owner || owner === label;
  keep(
    listen<{ owner?: string; x: number; y: number }>(
      TOOLTIP_POINTER_EVENT,
      (e) => mine(e.payload.owner) && onPointerEvent(e.payload.x, e.payload.y),
      target,
    ),
  );
  keep(
    listen<{ owner?: string } | null>(
      TOOLTIP_LEAVE_EVENT,
      (e) => mine(e.payload?.owner) && onLeave(),
      target,
    ),
  );

  return () => {
    stopped = true;
    if (timer) clearTimeout(timer);
    observer?.disconnect();
    doc.removeEventListener("pointerdown", onDown, true);
    hovered?.removeAttribute("data-hover");
    for (const u of unlisten) u();
  };
}
