<script lang="ts">
  // Furigana as <ruby> (AC-014-08, 16); kana-only segments render as text.
  import type { Seg } from "$lib/dictionary";

  let { segs, ruby = true, class: cls = "" }: { segs: Seg[]; ruby?: boolean; class?: string } = $props();
</script>

<span class="jp {cls}" lang="ja">
  {#each segs as s, i (i)}{#if ruby && s.ruby}<ruby>
        {s.text}<rt>{s.ruby}</rt>
      </ruby>{:else}{s.text}{/if}{/each}
</span>

<style>
  rt {
    font-size: 0.5em;
    color: var(--ink-2);
    font-weight: 500;
  }
</style>
