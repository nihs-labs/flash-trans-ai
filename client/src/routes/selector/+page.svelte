<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Full-screen transparent overlay, one per monitor (SPEC-001 AC-05..08, 16..34, 61).
  // State machine: idle -> drawing -> adjusting; "Chỉnh vùng" opens straight in adjusting.
  import { onMount } from "svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import { regionApi, type LogicalRect } from "$lib/region-api";
  import { settings } from "$lib/settings.svelte";
  import {
    HANDLES,
    HANDLE_SIZE,
    adjustChromeLayout,
    arrowDelta,
    clampRect,
    cursorFor,
    handlePoint,
    hitTest,
    isTooSmall,
    labelPlacement,
    moveRect,
    normalizeRect,
    physicalSize,
    resizeRect,
    type Handle,
    type Hit,
    type Point,
  } from "$lib/region/geometry";

  type Phase = "idle" | "drawing" | "adjusting";
  interface Drag {
    mode: Handle | "move";
    origin: Point;
    startRect: LogicalRect;
  }

  /** Estimated box of the "W × H" label and the exact box of the ✓ / ✕ bar (CSS below). */
  const LABEL_BOX = { width: 120, height: 26 };
  const BAR_BOX = { width: 76, height: 40 };

  let phase = $state<Phase>("idle");
  let anchor = $state<Point | null>(null);
  let pointer = $state<Point | null>(null);
  let sel = $state<LogicalRect | null>(null);
  /** Region kept while the user starts a new drag outside it (AC-001-26). */
  let before: LogicalRect | null = null;
  let drag = $state<Drag | null>(null);
  let hover = $state<Hit>("outside");
  let saveError = $state(false);
  let busy = false;

  const bounds = () => ({ width: window.innerWidth, height: window.innerHeight });

  const rect = $derived<LogicalRect | null>(
    phase === "drawing" && anchor && pointer
      ? clampRect(normalizeRect(anchor, pointer), window.innerWidth, window.innerHeight)
      : phase === "adjusting"
        ? sel
        : null,
  );
  const size = $derived(rect ? physicalSize(rect, window.devicePixelRatio || 1) : null);
  const layout = $derived(
    rect && phase === "adjusting" ? adjustChromeLayout(rect, BAR_BOX, LABEL_BOX, bounds()) : null,
  );
  const labelAt = $derived(rect ? (layout ? layout.label : labelPlacement(rect, LABEL_BOX, bounds())) : null);
  const cursor = $derived(
    drag ? cursorFor(drag.mode) : phase === "adjusting" ? cursorFor(hover) : "crosshair",
  );

  onMount(async () => {
    settings.start().catch(() => {}); // follows a UI-language change (SPEC-030 AC-030-12)
    try {
      const init = await regionApi.selectorInit();
      if (init?.edit && phase === "idle") startEdit(init.edit);
    } catch {
      /* no initial region: draw a new one */
    }
  });

  /** "Chỉnh vùng": start from the saved region, clipped to this screen (AC-001-33). */
  function startEdit(r: LogicalRect) {
    const clipped = clampRect(r, window.innerWidth, window.innerHeight);
    if (isTooSmall(clipped)) return; // too little left on screen: draw a new one
    sel = clipped;
    phase = "adjusting";
  }

  function point(e: PointerEvent): Point {
    return { x: e.clientX, y: e.clientY };
  }

  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0) return;
    const p = point(e);
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    if (phase === "adjusting" && sel) {
      const hit = hitTest(sel, p);
      if (hit !== "outside") {
        drag = { mode: hit, origin: p, startRect: sel };
        return;
      }
      before = sel; // AC-001-26: drop it and draw a new one
    }
    phase = "drawing";
    anchor = pointer = p;
  }

  function onpointermove(e: PointerEvent) {
    const p = point(e);
    if (phase === "drawing") {
      pointer = p;
    } else if (phase === "adjusting" && sel) {
      if (drag) {
        const dx = p.x - drag.origin.x;
        const dy = p.y - drag.origin.y;
        sel =
          drag.mode === "move"
            ? moveRect(drag.startRect, dx, dy, bounds())
            : resizeRect(drag.startRect, drag.mode, dx, dy, bounds());
      } else {
        hover = hitTest(sel, p);
      }
    }
  }

  function onpointerup(e: PointerEvent) {
    if (phase === "drawing" && anchor) {
      const r = clampRect(normalizeRect(anchor, point(e)), window.innerWidth, window.innerHeight);
      anchor = pointer = null;
      if (isTooSmall(r)) {
        // Stray click (AC-001-02): keep the overlay open; a region being
        // adjusted before it is kept.
        sel = before;
        phase = before ? "adjusting" : "idle";
      } else {
        sel = r;
        phase = "adjusting"; // AC-001-22: nothing is saved until Enter / ✓
      }
      before = null;
    }
    drag = null;
  }

  /** Enter / ✓ saves once; ⇧Enter also starts translating (AC-001-24, AC-001-61). */
  async function confirm(thenStart: boolean) {
    if (phase !== "adjusting" || !sel || busy) return;
    busy = true; // stays set on success: the window is about to close
    saveError = false;
    try {
      await (thenStart ? regionApi.confirmAndStart(sel) : regionApi.confirm(sel));
    } catch {
      busy = false;
      saveError = true;
    }
  }

  function cancel() {
    anchor = pointer = null;
    drag = null;
    regionApi.cancel();
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") return cancel();
    if (phase !== "adjusting" || !sel) return;
    if (e.key === "Enter") {
      e.preventDefault();
      void confirm(e.shiftKey);
      return;
    }
    const d = arrowDelta(e.key, e.shiftKey);
    if (d) {
      e.preventDefault();
      sel = moveRect(sel, d.x, d.y, bounds());
    }
  }

  const stop = (e: Event) => e.stopPropagation();
</script>

<svelte:window {onkeydown} />

<div
  class="overlay"
  class:dragging={!!rect}
  data-testid="selector"
  data-phase={phase}
  role="application"
  aria-label={t("selector.drag_to_select_the_region")}
  style:cursor
  {onpointerdown}
  {onpointermove}
  {onpointerup}
  oncontextmenu={(e) => {
    e.preventDefault();
    cancel();
  }}
>
  <div class="hint">
    {#if phase === "adjusting"}
      <span><kbd>{t("selector.drag")}</kbd>{t("selector.handles_inside")}</span><span>
        <kbd>←↑↓→</kbd>{t("selector.1_px_10_px")}
      </span>
      <span><kbd>{t("selector.enter")}</kbd>{t("selector.confirm")}</span><span>
        <kbd>{t("selector.esc")}</kbd>{t("selector.cancel")}
      </span>
    {:else}
      <span><kbd>{t("selector.drag")}</kbd>{t("selector.to_select_a_region")}</span><span>
        <kbd>{t("selector.esc")}</kbd>{t("selector.cancel")}
      </span>
    {/if}
  </div>
  {#if rect && size && labelAt}
    <div
      class="sel"
      data-testid="selection"
      style="left:{rect.x}px;top:{rect.y}px;width:{rect.width}px;height:{rect.height}px"
    ></div>
    <span class="size" data-testid="selection-size" style="left:{labelAt.x}px;top:{labelAt.y}px">
      {size.width} × {size.height}
    </span>
  {/if}
  {#if rect && phase === "adjusting"}
    {#each HANDLES as h (h)}
      {@const c = handlePoint(rect, h)}
      <span
        class="handle"
        data-testid="handle-{h}"
        style="left:{c.x - HANDLE_SIZE / 2}px;top:{c.y -
          HANDLE_SIZE / 2}px;width:{HANDLE_SIZE}px;height:{HANDLE_SIZE}px"
      ></span>
    {/each}
  {/if}
  {#if layout}
    <div
      class="bar"
      data-testid="selector-toolbar"
      style="left:{layout.bar.x}px;top:{layout.bar.y}px;width:{BAR_BOX.width}px;height:{BAR_BOX.height}px"
      role="toolbar"
      aria-label={t("selector.confirm_region")}
      tabindex="-1"
      onpointerdown={stop}
      onpointermove={stop}
      onpointerup={stop}
    >
      <button
        class="ok"
        data-testid="selector-confirm"
        aria-label={t("selector.confirm_region_enter")}
        title={t("selector.enter_confirm_enter_confirm_and")}
        onclick={() => confirm(false)}
      >
        <Icon name="check" size={18} stroke={2.2} />
      </button>
      <button
        class="no"
        data-testid="selector-cancel"
        aria-label={t("selector.cancel_esc")}
        title={t("selector.cancel_esc")}
        onclick={cancel}
      >
        <Icon name="close" size={18} stroke={2.2} />
      </button>
    </div>
  {/if}
  {#if saveError}
    <div class="err" role="alert">{t("selector.couldn_t_save_the_region")}</div>
  {/if}
</div>

<style>
  .overlay {
    position: fixed;
    inset: 0;
    background: var(--dim);
    user-select: none;
  }
  .overlay.dragging {
    background: transparent;
  }
  .sel {
    position: absolute;
    box-sizing: border-box;
    border: 2px solid var(--amber);
    border-radius: 3px;
    box-shadow: 0 0 0 9999px var(--dim);
    pointer-events: none;
  }
  .handle {
    position: absolute;
    box-sizing: border-box;
    background: var(--surface);
    border: 2px solid var(--amber);
    border-radius: 2px;
    pointer-events: none;
  }
  .bar {
    position: absolute;
    box-sizing: border-box;
    display: flex;
    gap: 4px;
    padding: 4px;
    background: var(--surface);
    border: 1px solid var(--line-2);
    border-radius: 10px;
    cursor: default;
  }
  .bar button {
    flex: 1;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 7px;
    cursor: pointer;
    color: var(--ink);
    background: transparent;
  }
  .bar button:hover {
    background: var(--surface-2);
  }
  .bar button.ok {
    background: var(--primary-bg);
    color: var(--primary-fg);
  }
  .bar button:focus-visible {
    outline: none;
    box-shadow: var(--focus);
  }
  .err {
    position: absolute;
    left: 50%;
    bottom: 24px;
    transform: translateX(-50%);
    background: var(--surface);
    color: var(--ink);
    border: 1px solid var(--line-2);
    padding: 8px 14px;
    border-radius: 8px;
    font-size: 13px;
  }
  .size {
    position: absolute;
    pointer-events: none;
    background: var(--amber);
    color: var(--on-amber);
    font-size: 12px;
    font-weight: 700;
    padding: 3px 8px;
    border-radius: 6px;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .hint {
    position: absolute;
    left: 50%;
    top: 18px;
    transform: translateX(-50%);
    background: var(--side);
    color: var(--side-ink-strong);
    font-size: 13px;
    padding: 8px 14px;
    border-radius: 999px;
    display: flex;
    gap: 14px;
    align-items: center;
    pointer-events: none;
    z-index: 2;
  }
  kbd {
    font: inherit;
    font-size: 11px;
    border: 1px solid var(--side-line);
    border-radius: 5px;
    padding: 0 5px;
    margin-right: 4px;
  }
</style>
