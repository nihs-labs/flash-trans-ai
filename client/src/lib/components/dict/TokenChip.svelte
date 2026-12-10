<script lang="ts">
  // One word of an analysed sentence: furigana / Hán Việt / romaji layers,
  // underlined by part of speech (AC-014-16, 20).
  import type { Token, Toggles } from "$lib/dictionary";
  import RubyText from "./RubyText.svelte";

  let {
    token,
    toggles,
    selected = false,
    mark,
    onselect,
  }: {
    token: Token;
    toggles: Toggles;
    selected?: boolean;
    /** A change suggested by "Gợi ý cách nói" covers this word (SPEC-041 AC-041-36). */
    mark?: { note: string; id: string } | null;
    onselect?: () => void;
  } = $props();
  const symbol = $derived(token.pos === "symbol");
</script>

<button
  type="button"
  class="tok pos-{token.pos}"
  class:selected
  class:marked={!!mark}
  disabled={symbol}
  aria-pressed={selected}
  aria-describedby={mark?.note ? mark.id : undefined}
  title={mark?.note || token.pos_label}
  data-testid="token"
  onclick={() => onselect?.()}
>
  <RubyText segs={token.furigana} ruby={toggles.furigana} class="surface" />
  {#if toggles.hanviet}<span class="hv" data-testid="token-hanviet">{token.hanviet}</span>{/if}
  {#if toggles.romaji}<span class="ro" data-testid="token-romaji">{token.romaji}</span>{/if}
</button>

<style>
  .tok {
    font: inherit;
    background: none;
    border: none;
    color: var(--ink);
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    padding: 4px 3px 3px;
    border-radius: 8px;
    cursor: pointer;
    border-bottom: 3px solid transparent;
  }
  .tok :global(.surface) {
    font-size: 22px;
    line-height: 1.5;
  }
  .tok:hover:not(:disabled),
  .selected {
    background: var(--amber-soft);
  }
  .tok:disabled {
    cursor: default;
  }
  .marked :global(.surface) {
    text-decoration: underline wavy var(--amber-ink);
    text-underline-offset: 4px;
  }
  .pos-noun {
    border-bottom-color: var(--pos-noun);
  }
  .pos-verb,
  .pos-aux {
    border-bottom-color: var(--pos-verb);
  }
  .pos-adj {
    border-bottom-color: var(--pos-adj);
  }
  .pos-adv {
    border-bottom-color: var(--pos-adv);
  }
  .pos-particle {
    border-bottom-color: var(--pos-particle);
  }
  .hv,
  .ro {
    font-size: 10px;
    font-weight: 600;
    color: var(--muted);
    letter-spacing: 0.03em;
    min-height: 1em;
  }
</style>
