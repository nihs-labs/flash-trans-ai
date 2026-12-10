<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import type { ToastItem } from "$lib/toast.svelte";

  const MAX_CHARS = 240;

  let {
    item,
    animationMs,
    onclose,
    onhold,
    onrelease,
  }: {
    item: ToastItem;
    /** 0 when the system asks for reduced motion (AC-025-16). */
    animationMs: number;
    onclose: () => void;
    onhold: () => void;
    onrelease: () => void;
  } = $props();

  let hovered = false;
  let focused = false;
  let acted = false;

  const text = $derived(
    item.message.length > MAX_CHARS ? `${item.message.slice(0, MAX_CHARS)}…` : item.message,
  );
  const icon = $derived(item.kind === "success" ? "check" : item.kind === "info" ? "info" : "alert");

  function hold(which: "hover" | "focus", on: boolean) {
    if (which === "hover") hovered = on;
    else focused = on;
    if (hovered || focused) onhold();
    else onrelease();
  }

  async function runAction(which: "primary" | "secondary" = "primary") {
    const action = which === "primary" ? item.action : item.secondaryAction;
    if (acted || !action) return;
    acted = true;
    const run = action.run;
    onclose();
    try {
      await run();
    } catch (e) {
      console.error("[toast] action failed", e);
    }
  }
</script>

<div
  class="toast toast-{item.kind}"
  class:stacked={!!item.action && !!item.secondaryAction}
  role={item.kind === "error" ? "alert" : undefined}
  data-testid="toast"
  data-key={item.key}
  style:animation-duration="{animationMs}ms"
  onmouseenter={() => hold("hover", true)}
  onmouseleave={() => hold("hover", false)}
  onfocusin={() => hold("focus", true)}
  onfocusout={() => hold("focus", false)}
>
  <span class="ic"><Icon name={icon} size={16} /></span>
  <span class="msg" title={item.message}>{text}</span>
  {#if item.count > 1}<span class="count" data-testid="toast-count">×{item.count}</span>{/if}
  {#if item.action || item.secondaryAction}
    <div class="acts" data-testid="toast-actions">
      {#if item.action}
        <button type="button" class="act" data-testid="toast-action" onclick={() => runAction()}>
          {item.action.label}
        </button>
      {/if}
      {#if item.secondaryAction}
        <button
          type="button"
          class="act"
          data-testid="toast-action-secondary"
          onclick={() => runAction("secondary")}
        >
          {item.secondaryAction.label}
        </button>
      {/if}
    </div>
  {/if}
  <button type="button" class="x" aria-label={t("toast.dismiss_notification")} onclick={onclose}>
    <Icon name="close" size={14} />
  </button>
</div>

<style>
  .toast {
    pointer-events: auto;
    display: flex;
    align-items: flex-start;
    gap: 8px;
    max-width: min(360px, calc(100vw - 32px));
    box-sizing: border-box;
    padding: 10px 10px 10px 12px;
    border-radius: var(--radius-sm);
    border: 1px solid;
    font-size: 13px;
    line-height: 1.4;
    box-shadow: var(--shadow);
    overflow: hidden;
    animation: toast-in 160ms ease-out both;
  }
  .toast-error {
    background: var(--rose-soft);
    color: var(--rose-ink);
    border-color: color-mix(in srgb, var(--rose) 40%, transparent);
  }
  .toast-warn {
    background: var(--amber-soft);
    color: var(--amber-ink);
    border-color: color-mix(in srgb, var(--amber) 45%, transparent);
  }
  .toast-success {
    background: var(--teal-soft);
    color: var(--teal-ink);
    border-color: color-mix(in srgb, var(--teal) 40%, transparent);
  }
  .toast-info {
    background: var(--surface);
    color: var(--ink);
    border-color: var(--line-2);
  }
  .ic {
    flex: none;
    margin-top: 1px;
    display: inline-flex;
  }
  .msg {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .count {
    flex: none;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .acts {
    flex: none;
    order: 2;
    display: flex;
    gap: 8px;
  }
  /* two buttons never squeeze the text — they take their own row under it. */
  .stacked {
    flex-wrap: wrap;
  }
  .stacked .acts {
    order: 3;
    flex: 1 1 100%;
    justify-content: flex-end;
  }
  .x {
    order: 2;
  }
  .act,
  .x {
    flex: none;
    font: inherit;
    color: inherit;
    cursor: pointer;
    border-radius: 6px;
  }
  .act {
    font-weight: 600;
    padding: 2px 8px;
    background: transparent;
    border: 1px solid currentColor;
  }
  .x {
    display: inline-flex;
    padding: 3px;
    background: transparent;
    border: 0;
  }
  .act:hover,
  .x:hover {
    background: color-mix(in srgb, currentColor 12%, transparent);
  }
  .act:focus-visible,
  .x:focus-visible {
    outline: none;
    box-shadow: var(--focus);
  }
  @keyframes toast-in {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
    to {
      opacity: 1;
      transform: none;
    }
  }
</style>
