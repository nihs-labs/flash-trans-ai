<script lang="ts">
  // SPEC-028 AC-028-06: shared tooltip. Shows 400ms after hover, immediately on keyboard focus,
  // hides on leave / blur / Esc. Placed to the right of the trigger and kept inside the window.
  import { onDestroy, type Snippet } from "svelte";

  let {
    text,
    delay = 400,
    children,
  }: {
    text: string;
    delay?: number;
    /** Receives the id to use as `aria-describedby` (undefined while hidden). */
    children: Snippet<[string | undefined]>;
  } = $props();

  const uid = $props.id();
  const id = `tip-${uid}`;
  let visible = $state(false);
  let wrap = $state<HTMLElement | null>(null);
  let pos = $state({ left: 0, top: 0, maxWidth: 280 });
  let timer: ReturnType<typeof setTimeout> | undefined;

  function place() {
    if (!wrap) return;
    const r = wrap.getBoundingClientRect();
    const vw = window.innerWidth || 320;
    const left = Math.min(r.right + 8, Math.max(8, vw - 120));
    const vh = window.innerHeight || 373;
    // Keep the (about 40px high) tooltip inside the window vertically too.
    const top = Math.min(Math.max(r.top + r.height / 2, 24), Math.max(24, vh - 24));
    pos = { left, top, maxWidth: Math.max(96, Math.min(280, vw - left - 8)) };
  }
  function show() {
    place();
    visible = true;
  }
  function hide() {
    clearTimeout(timer);
    visible = false;
  }
  function onEnter() {
    clearTimeout(timer);
    timer = setTimeout(show, delay);
  }
  function onKey(e: KeyboardEvent) {
    if (visible && e.key === "Escape") hide();
  }
  onDestroy(() => clearTimeout(timer));
</script>

<svelte:window onkeydown={onKey} />

<span
  class="tip-wrap"
  bind:this={wrap}
  role="presentation"
  onmouseenter={onEnter}
  onmouseleave={hide}
  onfocusin={show}
  onfocusout={hide}
>
  {@render children(visible ? id : undefined)}
  {#if visible}
    <span
      {id}
      role="tooltip"
      class="tip"
      style:left="{pos.left}px"
      style:top="{pos.top}px"
      style:max-width="{pos.maxWidth}px"
    >
      {text}
    </span>
  {/if}
</span>

<style>
  .tip-wrap {
    display: block;
    min-width: 0;
  }
  .tip {
    position: fixed;
    transform: translateY(-50%);
    z-index: 60;
    background: var(--ink);
    color: var(--paper);
    font-size: 12px;
    font-weight: 500;
    line-height: 1.4;
    padding: 6px 10px;
    border-radius: 8px;
    pointer-events: none;
    overflow-wrap: anywhere;
    word-break: break-word;
    box-shadow: var(--shadow);
  }
</style>
