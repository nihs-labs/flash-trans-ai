<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Everything written by the local AI carries an "AI" label (AC-014-10, 17).
  import type { Snippet } from "svelte";
  import AiNotice from "$lib/components/AiNotice.svelte";

  let {
    label,
    streaming = false,
    error = null,
    children,
  }: { label: string; streaming?: boolean; error?: string | null; children?: Snippet } = $props();
</script>

<div class="ai" data-testid="ai-block" aria-busy={streaming}>
  <span class="ai-label"><i>{t("app_shell.ai")}</i>{label}</span>
  {#if error}
    <p class="err" data-testid="ai-error">{error}</p>
  {:else}
    <div class="body">
      {@render children?.()}{#if streaming}<span class="caret" data-testid="ai-caret"></span>{/if}
    </div>
  {/if}
  <AiNotice compact />
</div>

<style>
  .ai {
    border: 1px dashed color-mix(in srgb, var(--amber) 55%, transparent);
    background: color-mix(in srgb, var(--amber-soft) 55%, var(--surface));
    border-radius: var(--radius-sm);
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 14px;
  }
  .ai-label {
    display: inline-flex;
    gap: 6px;
    align-items: center;
    font-size: 11.5px;
    font-weight: 600;
    color: var(--amber-ink);
  }
  .ai-label i {
    font-style: normal;
    background: var(--brand-ai);
    color: var(--on-brand-ai);
    border-radius: 4px;
    padding: 1px 4px;
    font-size: 10px;
  }
  .ai :global([data-testid="ai-notice"]) {
    align-self: flex-start;
  }
  .err {
    margin: 0;
    color: var(--muted);
    font-size: 13px;
  }
  .caret {
    display: inline-block;
    width: 7px;
    height: 1em;
    margin-left: 2px;
    vertical-align: -2px;
    background: var(--amber);
    animation: blink 1s steps(2) infinite;
  }
  @keyframes blink {
    50% {
      opacity: 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .caret {
      animation: none;
    }
  }
</style>
