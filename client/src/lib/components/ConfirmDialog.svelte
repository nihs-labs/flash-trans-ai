<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import type { Snippet } from "svelte";

  let {
    title,
    confirmLabel,
    cancelLabel,
    danger = false,
    children,
    onconfirm,
    oncancel,
  }: {
    title: string;
    confirmLabel?: string;
    cancelLabel?: string;
    danger?: boolean;
    children?: Snippet;
    onconfirm: () => void;
    oncancel: () => void;
  } = $props();

  const confirmText = $derived(confirmLabel ?? t("confirm_dialog.confirm"));
  const cancelText = $derived(cancelLabel ?? t("confirm_dialog.cancel"));

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") oncancel();
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim">
  <div role="dialog" aria-modal="true" aria-labelledby="confirm-title" class="dialog">
    <h2 id="confirm-title">{title}</h2>
    <div class="body">{@render children?.()}</div>
    <div class="actions">
      <button type="button" class="btn" onclick={oncancel}>{cancelText}</button>
      <button type="button" class="btn {danger ? 'danger-fill' : 'primary'}" onclick={onconfirm}>
        {confirmText}
      </button>
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 50;
    display: grid;
    place-items: center;
    padding: 16px;
    background: var(--scrim);
  }
  .dialog {
    width: min(400px, 100%);
    max-height: calc(100vh - 32px);
    display: flex;
    flex-direction: column;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 16px;
    padding: 20px;
    box-shadow: var(--shadow-lg);
  }
  h2 {
    margin: 0;
    font-size: 16px;
  }
  .body {
    margin-top: 8px;
    font-size: 13.5px;
    color: var(--ink-2);
    line-height: 1.5;
    overflow-y: auto;
    min-height: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .actions {
    margin-top: 18px;
    display: flex;
    flex: none;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
  }
  .danger-fill {
    background: var(--rose);
    border-color: var(--rose);
    color: var(--surface);
  }
</style>
