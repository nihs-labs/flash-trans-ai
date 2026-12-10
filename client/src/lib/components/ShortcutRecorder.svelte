<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import type { OsName } from "$lib/api";
  import { settingsApi } from "$lib/settings.svelte";
  import { acceleratorFromEvent, formatAccelerator } from "$lib/shortcut-format";

  let {
    value,
    os,
    label,
    onrecord,
    onclear,
  }: {
    value: string;
    os: OsName;
    label: string;
    /** Returns an error message to show, or null on success. */
    onrecord: (accelerator: string) => Promise<string | null>;
    /** Only for actions that may stay unassigned (AC-008-18): shows "Bỏ gán". */
    onclear?: () => Promise<string | null>;
  } = $props();

  let recording = $state(false);
  let error = $state<string | null>(null);

  const keys = $derived(formatAccelerator(value, os));
  const unassigned = $derived(value === "");

  // Global shortcuts are released while recording so pressing the current
  // combination records it instead of triggering it (review fix).
  function setRecording(on: boolean) {
    recording = on;
    settingsApi.suspendShortcuts(on).catch(() => {});
  }

  function start() {
    error = null;
    setRecording(true);
  }

  async function clear() {
    if (onclear) error = await onclear();
  }

  async function onkeydown(e: KeyboardEvent) {
    if (!recording) return;
    e.preventDefault();
    e.stopPropagation();
    const r = acceleratorFromEvent(e, os);
    if (r.kind === "pending") return;
    if (r.kind === "cancel") {
      setRecording(false);
      return;
    }
    if (r.kind === "invalid") {
      error = r.reason;
      return;
    }
    setRecording(false);
    error = await onrecord(r.accelerator);
  }
</script>

<svelte:window {onkeydown} />

<div class="wrap">
  <div class="line">
    <button
      type="button"
      class="rec"
      class:on={recording}
      aria-label={label}
      onclick={start}
      data-testid="shortcut-recorder"
    >
      {#if recording}
        <span class="hint">{t("shortcut_recorder.press_a_key_combination_esc")}</span>
      {:else}
        <span class="kbd">
          {#if unassigned}<span class="none">{t("shortcut_recorder.not_set")}</span>{:else}
            {#each keys as k (k)}<kbd>{k}</kbd>{/each}
          {/if}
        </span>
        <span class="hint">
          {unassigned ? t("shortcut_recorder.click_to_set") : t("shortcut_recorder.click_to_change")}
        </span>
      {/if}
    </button>
    {#if onclear && !unassigned && !recording}
      <button
        type="button"
        class="unassign"
        onclick={clear}
        aria-label={t("shortcut_recorder.clear_shortcut", { label })}
      >
        {t("shortcut_recorder.clear")}
      </button>
    {/if}
  </div>
  {#if error}<p class="err" role="alert">{error}</p>{/if}
</div>

<style>
  .line {
    display: flex;
    gap: 8px;
    align-items: center;
  }
  .none {
    font-size: 13px;
    color: var(--muted);
  }
  .unassign {
    border: 1px solid var(--line-2);
    border-radius: 10px;
    padding: 6px 10px;
    background: transparent;
    font: inherit;
    font-size: 12px;
    color: var(--muted);
    cursor: pointer;
    white-space: nowrap;
  }
  .unassign:hover {
    color: var(--rose);
    border-color: var(--rose);
  }
  .rec {
    flex: 1;
    min-width: 0;
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    border: 1px dashed var(--line-2);
    border-radius: 10px;
    padding: 6px 10px;
    background: transparent;
    font: inherit;
    cursor: pointer;
    color: inherit;
  }
  .rec.on {
    border-style: solid;
    border-color: var(--amber);
    background: var(--amber-soft);
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
  }
  .err {
    margin: 6px 0 0;
    font-size: 12px;
    color: var(--rose);
  }
</style>
