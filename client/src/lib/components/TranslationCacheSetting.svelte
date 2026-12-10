<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Settings > Riêng tư: the on-device translation memory (SPEC-037 AC-037-54..59).
  // Reads the size once when it is shown and once after each clear (no polling).
  import { onMount } from "svelte";
  import ConfirmDialog from "$lib/components/ConfirmDialog.svelte";
  import Segmented from "$lib/components/Segmented.svelte";
  import { tcacheApi, usageLine, type TcacheStats } from "$lib/tcache";

  let {
    enabled,
    error = "",
    onchange,
  }: {
    /** `translate.disk_cache` */
    enabled: boolean;
    error?: string;
    onchange: (on: boolean) => void;
  } = $props();

  let stats = $state<TcacheStats | null>(null);
  let confirming = $state(false);
  let clearing = $state(false);

  async function load() {
    try {
      stats = (await tcacheApi.stats()) ?? null;
    } catch {
      stats = null;
    }
  }

  onMount(load);

  async function clear() {
    confirming = false;
    clearing = true;
    try {
      await tcacheApi.clear();
    } catch {
      /* the next read shows what is left */
    } finally {
      clearing = false;
    }
    await load();
  }
</script>

<div class="row" data-testid="tcache-toggle-row">
  <div>
    <div class="t">{t("translation_cache_setting.remember_translations_on_this_computer")}</div>
    <div class="d">
      {t("translation_cache_setting.translations_are_encrypted_and_stored")}
    </div>
    {#if error}<p class="err" role="alert">{error}</p>{/if}
    {#if enabled && stats?.state === "unavailable"}
      <p class="info" data-testid="tcache-unavailable">
        {t("translation_cache_setting.the_on_disk_translation_memory")}
      </p>
    {/if}
  </div>
  <Segmented
    label={t("translation_cache_setting.remember_translations_on_this_computer")}
    value={enabled ? "on" : "off"}
    options={[
      { value: "on", label: t("translation_cache_setting.on") },
      { value: "off", label: t("translation_cache_setting.off") },
    ]}
    onchange={(v) => onchange(v === "on")}
  />
</div>
<div class="row" data-testid="tcache-usage-row">
  <div class="t" data-testid="tcache-usage">
    {stats ? usageLine(stats) : t("translation_cache_setting.using_20_mb")}
  </div>
  <button
    class="btn"
    type="button"
    data-testid="tcache-clear"
    disabled={clearing}
    onclick={() => (confirming = true)}
  >
    {t("translation_cache_setting.clear_translation_memory")}
  </button>
</div>

{#if confirming}
  <ConfirmDialog
    title={t("translation_cache_setting.clear_translation_memory")}
    confirmLabel={t("model_card.delete")}
    cancelLabel={t("confirm_dialog.cancel")}
    danger
    onconfirm={clear}
    oncancel={() => (confirming = false)}
  >
    <p>{t("translation_cache_setting.delete_all_remembered_translations_on")}</p>
  </ConfirmDialog>
{/if}

<style>
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 18px;
    padding: 12px 18px;
    border-top: 1px solid var(--line);
    align-items: center;
  }
  .row > * {
    min-width: 0;
  }
  .t {
    font-size: 13.5px;
    font-weight: 500;
  }
  .d {
    font-size: 12px;
    color: var(--muted);
    margin: 2px 0 0;
    line-height: 1.45;
  }
  .t,
  .d,
  .info {
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .info {
    margin: 8px 0 0;
    font-size: 12.5px;
    color: var(--muted);
  }
  .err {
    margin: 6px 0 0;
    font-size: 12px;
    color: var(--rose);
  }
  @media (max-width: 639.98px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
      gap: 8px;
    }
  }
</style>
