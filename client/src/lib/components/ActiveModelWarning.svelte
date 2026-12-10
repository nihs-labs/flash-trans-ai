<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Warning for an in-use model the machine cannot run properly (SPEC-026 AC-026-39).
  import { ACTIVE_BLOCKED_TEXT, activeBlockedModels, type ModelView } from "$lib/models";

  let { models }: { models: ModelView[] } = $props();
  const blocked = $derived(activeBlockedModels(models));
</script>

{#each blocked as m (m.id)}
  <p class="alert warn row" role="alert" data-testid="active-blocked">
    <span>{ACTIVE_BLOCKED_TEXT(m.name)}</span>
    <a class="btn" href="/models">{t("active_model_warning.open_library")}</a>
  </p>
{/each}

<style>
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
</style>
