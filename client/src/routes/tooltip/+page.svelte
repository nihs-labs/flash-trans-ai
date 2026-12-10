<!-- Self-drawn tooltip (SPEC-001 AC-001-75..98). Window: `region-tooltip` — click-through, never
     focused, hidden from the accessibility tree: the buttons keep their own `title` / `aria-label`.
     No pointer or keyboard handler on purpose (AC-001-82): clicks go to the window below. -->
<script lang="ts">
  import { onMount, tick } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { settings } from "$lib/settings.svelte";
  import { tooltipApi, TOOLTIP_TEXT_EVENT, type TooltipText } from "$lib/tooltip/api";

  let text = $state("");
  let box = $state<HTMLElement | null>(null);

  /** Renders `t`, measures the box and tells Rust the size of the text of `seq`. */
  async function render({ seq, text: t }: TooltipText) {
    text = t;
    await tick();
    if (!box) return;
    const r = box.getBoundingClientRect();
    await Promise.resolve(tooltipApi.measured(seq, Math.ceil(r.width), Math.ceil(r.height))).catch(() => {});
  }

  onMount(() => {
    document.body.classList.add("transparent");
    void Promise.resolve(settings.start()).catch(() => {}); // theme (appearance.theme)
    let off: UnlistenFn | null = null;
    let gone = false;
    void (async () => {
      // Listen first, then pull: a text sent in between must not be missed.
      try {
        off = await listen<TooltipText>(TOOLTIP_TEXT_EVENT, (e) => void render(e.payload));
      } catch {
        /* no event bridge: the pull below still works */
      }
      if (gone) {
        off?.();
        return;
      }
      // The text may have been asked for before this page was ready: pull it (window ready).
      try {
        const t = await tooltipApi.ready();
        if (t) await render(t);
      } catch {
        /* nothing to show */
      }
    })();
    return () => {
      gone = true;
      off?.();
    };
  });
</script>

<div class="root" aria-hidden="true" data-testid="tooltip-root">
  <div class="tip" bind:this={box} data-testid="tooltip-text">{text}</div>
</div>

<style>
  .root {
    position: fixed;
    inset: 0;
    pointer-events: none;
    user-select: none;
  }
  .tip {
    position: fixed;
    left: 0;
    top: 0;
    box-sizing: border-box;
    width: max-content;
    max-width: 280px; /* TOOLTIP_MAX_WIDTH */
    padding: 4px 8px;
    background: var(--ink);
    color: var(--on-ink);
    border-radius: var(--radius-xs);
    box-shadow: var(--shadow);
    font-family: var(--font-sans);
    font-size: 12px;
    line-height: 1.35;
    white-space: normal;
    overflow-wrap: break-word; /* long text wraps by word; never cut or ended with "…" */
  }
</style>
