<script lang="ts">
  // A label that switches between a few texts without changing size
  // (SPEC-011 AC-011-12): every option is laid out in the same grid cell, only
  // the current one is visible; the others keep the space and are hidden from
  // screen readers.
  let { text, options }: { text: string; options: string[] } = $props();
  const others = $derived(options.filter((o) => o !== text));
</script>

<span class="stable">
  <span class="cur" data-testid="label">{text}</span>{#each others as o (o)}<span
      class="ghost"
      aria-hidden="true"
    >
      {o}
    </span>{/each}
</span>

<style>
  .stable {
    display: inline-grid;
    justify-items: center;
  }
  .stable > span {
    grid-area: 1 / 1;
    white-space: nowrap;
  }
  .ghost {
    visibility: hidden;
  }
</style>
