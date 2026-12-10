<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Why an AI explanation did not run, in words, with the one action that helps
  // (SPEC-045 AC-045-23, 24, 28).
  import Icon from "$lib/icons/Icon.svelte";

  let {
    code,
    onretry,
    onpause,
  }: {
    /** `explainer_needs_pause`, `preempted_by_translation`, `model_start_failed` or another. */
    code: string;
    onretry: () => void;
    /** Pause the translation of the screen region, then ask again (AC-045-23). */
    onpause: () => void;
  } = $props();
</script>

<p class="failure" role="status" data-testid="explain-failure" data-code={code}>
  <Icon name="info" size={14} />
  {#if code === "explainer_needs_pause"}
    <span>{t("dict.explainer.needs_pause")}</span>
    <button class="btn" type="button" data-testid="explain-pause" onclick={onpause}>
      {t("dict.explainer.pause_and_explain")}
    </button>
  {:else}
    <span>
      {#if code === "preempted_by_translation"}
        {t("dict.explainer.preempted")}
      {:else if code === "model_start_failed"}
        {t("dict.explainer.start_failed")}
      {:else}
        {t("dict.the_ai_couldn_t_answer")}
      {/if}
    </span>
    <button class="btn" type="button" data-testid="explain-retry" onclick={onretry}>
      {t("common.try_again")}
    </button>
  {/if}
</p>

<style>
  .failure {
    display: flex;
    flex-wrap: wrap;
    gap: 6px 10px;
    align-items: center;
    margin: 0;
    font-size: 13px;
    color: var(--ink-2);
    overflow-wrap: anywhere;
  }
  .btn {
    min-height: 32px;
  }
</style>
