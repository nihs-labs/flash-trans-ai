<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // AC-005-16: always-visible reminder that translations are AI generated.
  import Icon from "$lib/icons/Icon.svelte";
  import { aiNotice } from "$lib/pipeline.svelte";

  let { compact = false }: { compact?: boolean } = $props();
</script>

<p class="notice" class:compact title={aiNotice()} data-testid="ai-notice">
  <Icon name="alert" size={compact ? 12 : 14} stroke={2} />
  <span>{compact ? t("ai_notice.ai_generated_for_reference_only") : aiNotice()}</span>
</p>

<style>
  .notice {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0;
    padding: 6px 10px;
    border-radius: var(--radius-sm);
    background: var(--amber-soft);
    color: var(--amber-ink);
    font-size: 12.5px;
    font-weight: 600;
    line-height: 1.35;
  }
  .notice :global(svg) {
    flex: none;
  }
  .compact {
    padding: 2px 8px;
    font-size: 11px;
    white-space: nowrap;
    overflow: hidden;
  }
  .compact span {
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
