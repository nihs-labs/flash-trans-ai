<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Status next to "Phiên bản x.y.z" in the sidebar footer (AC-013-01).
  import { distribution } from "$lib/distribution.svelte";
  import { update } from "$lib/update.svelte";

  const v = $derived(update.view);
</script>

{#if distribution.isStore}
  <!-- SPEC-057 AC-057-14: the Store updates this build. -->
  <span class="store" data-testid="store-managed">{t("store.managed_by_store")}</span>
{:else if v?.status === "up_to_date"}
  <button class="vb ok" title={t("app_shell.version_history")} onclick={() => (update.dialog = "all")}>
    {t("update_gate.latest")}
  </button>
{:else if (v?.status === "available" || v?.status === "required") && v.latest}
  <button
    class="vb new"
    title={t("version_badge.view_the_update")}
    onclick={() => (update.dialog = "before")}
  >
    {t("version_badge.available", { latest: v.latest })}
  </button>
{/if}

<style>
  .vb {
    font: inherit;
    font-size: 10.5px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 999px;
    border: 0;
    white-space: nowrap;
    cursor: pointer;
  }
  .store {
    font-size: 10.5px;
    color: var(--side-ink-strong);
    opacity: 0.85;
    white-space: normal;
  }
  .ok {
    background: color-mix(in srgb, var(--teal) 25%, var(--side));
    color: var(--side-ink-strong);
  }
  .new {
    background: var(--amber);
    color: var(--on-amber);
  }
</style>
