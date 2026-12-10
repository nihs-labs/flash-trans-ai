<script lang="ts">
  let { size = 34 }: { size?: number } = $props();
</script>

<!-- Logo: the four corners of a screen-capture frame around "A" and "あ" (SPEC-011 §3). -->
<svg width={size} height={size} viewBox="0 0 40 40" role="img" aria-label="FlashTransAI">
  <rect width="40" height="40" rx="10" class="bg" />
  <path
    d="M8 15V10a2 2 0 0 1 2-2h5M25 8h5a2 2 0 0 1 2 2v5M32 25v5a2 2 0 0 1-2 2h-5M15 32h-5a2 2 0 0 1-2-2v-5"
    fill="none"
    class="corners"
    stroke-width="2.6"
    stroke-linecap="round"
  />
  <path
    d="M12.5 26.5l4-11 4 11M13.9 22.6h5.2"
    fill="none"
    class="a"
    stroke-width="2.1"
    stroke-linecap="round"
    stroke-linejoin="round"
  />
  <text x="27.2" y="22.4" text-anchor="middle" font-size="9.5" font-weight="700" class="kana jp">あ</text>
</svg>

<style>
  .bg {
    fill: var(--side);
  }
  :global(:root[data-theme="dark"]) .bg {
    fill: var(--side-hover);
  }
  .corners {
    stroke: var(--amber);
  }
  .a {
    stroke: var(--side-ink-strong);
  }
  .kana {
    fill: var(--amber);
  }
</style>
