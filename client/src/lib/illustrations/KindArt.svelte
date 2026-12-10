<script lang="ts">
  import type { ModelKind } from "$lib/models";

  let { kind }: { kind: ModelKind } = $props();
</script>

<div class="art" data-testid="kind-art" data-kind={kind}>
  {#if kind === "ocr"}
    <svg width="40" height="40" viewBox="0 0 40 40" aria-hidden="true">
      <rect x="7" y="9" width="26" height="22" rx="4" class="paper" />
      <rect x="12" y="15" width="16" height="3" rx="1.5" class="ink" />
      <rect x="12" y="21" width="11" height="3" rx="1.5" class="ink" />
      <path
        d="M4 12V6h6M30 6h6v6M36 28v6h-6M10 34H4v-6"
        fill="none"
        class="amber"
        stroke-width="2.4"
        stroke-linecap="round"
      />
    </svg>
  {:else if kind === "dictionary"}
    <svg width="40" height="40" viewBox="0 0 40 40" aria-hidden="true">
      <path d="M6 9c4.5-1.8 9-1.6 14 1v22c-5-2.6-9.5-2.8-14-1z" class="paper" />
      <path d="M34 9c-4.5-1.8-9-1.6-14 1v22c5-2.6 9.5-2.8 14-1z" class="dark" />
      <text x="13" y="24" text-anchor="middle" font-size="10" font-weight="700" class="jp inkt">字</text>
      <text x="27" y="24" text-anchor="middle" font-size="9" font-weight="700" class="ambert">Ă</text>
    </svg>
  {:else}
    <svg width="40" height="40" viewBox="0 0 40 40" aria-hidden="true">
      <rect x="5" y="7" width="19" height="17" rx="4" class="paper" />
      <text x="14.5" y="20.5" text-anchor="middle" font-size="11" font-weight="700" class="jp inkt">あ</text>
      <rect x="16" y="16" width="19" height="17" rx="4" class="dark" />
      <text x="25.5" y="29" text-anchor="middle" font-size="11" font-weight="700" class="ambert">Ă</text>
    </svg>
  {/if}
</div>

<style>
  .art {
    width: 56px;
    height: 56px;
    border-radius: 12px;
    background: var(--surface-2);
    border: 1px solid var(--line);
    display: grid;
    place-items: center;
    flex: none;
  }
  .paper {
    fill: var(--surface);
    stroke: var(--line-2);
  }
  .ink {
    fill: var(--ink-2);
  }
  .inkt {
    fill: var(--ink);
  }
  .dark {
    fill: var(--ink);
  }
  .amber {
    stroke: var(--amber);
  }
  .ambert {
    fill: var(--amber);
  }
</style>
