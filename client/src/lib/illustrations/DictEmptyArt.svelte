<script lang="ts">
  // Decorative book for the empty dictionary page. The sample letter drawn on the right page is
  // picture content, not UI text (allow-listed in hardcoded-allow.json, SPEC-030).
</script>

<svg width="96" height="80" viewBox="0 0 96 80" aria-hidden="true">
  <path d="M8 14c12-5 24-4 40 3v52c-16-7-28-8-40-3z" class="paper" />
  <path d="M88 14c-12-5-24-4-40 3v52c16-7 28-8 40-3z" class="dark" />
  <text x="28" y="47" text-anchor="middle" font-size="20" font-weight="700" class="jp inkt">字</text>
  <text x="68" y="47" text-anchor="middle" font-size="18" font-weight="700" class="ambert">Ă</text>
</svg>

<style>
  .paper {
    fill: var(--surface-2);
    stroke: var(--line-2);
  }
  .dark,
  .inkt {
    fill: var(--ink);
  }
  .ambert {
    fill: var(--amber);
  }
</style>
