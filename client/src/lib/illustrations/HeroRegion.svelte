<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
</script>

<!-- Hero illustration: a window whose Japanese line is framed and translated (SPEC-011). -->
<svg
  viewBox="0 0 320 190"
  width="100%"
  role="img"
  aria-label={t("hero_region.illustration_selecting_japanese_text_and")}
  data-testid="hero-illustration"
>
  <rect x="8" y="10" width="300" height="160" rx="12" class="win" />
  <circle cx="24" cy="24" r="3.2" class="dotc" />
  <circle cx="35" cy="24" r="3.2" class="dotc" />
  <circle cx="46" cy="24" r="3.2" class="dotc" />
  <rect x="24" y="44" width="150" height="8" rx="4" class="line" />
  <rect x="24" y="60" width="210" height="8" rx="4" class="line" />
  <rect x="24" y="76" width="120" height="8" rx="4" class="line" />
  <rect x="34" y="98" width="214" height="34" rx="6" class="paper" />
  <text x="141" y="121" text-anchor="middle" font-size="15" font-weight="700" class="jp ink">
    今日はいい天気ですね
  </text>
  <path
    d="M28 106v-12h12M242 94h12v12M254 124v12h-12M40 136H28v-12"
    fill="none"
    class="amber"
    stroke-width="3"
    stroke-linecap="round"
  />
  <path d="M200 148c18 0 24 6 30 14" fill="none" class="amber" stroke-width="1.6" stroke-dasharray="3 4" />
  <rect x="168" y="150" width="146" height="34" rx="9" class="bubble" />
  <text x="241" y="171.5" text-anchor="middle" font-size="11.5" font-weight="600" class="bubble-t">
    {t("hero_region.nice_weather_today_isn_t")}
  </text>
</svg>

<style>
  .win {
    fill: var(--surface-2);
    stroke: var(--line-2);
  }
  .dotc {
    fill: var(--line-2);
  }
  .line {
    fill: var(--line);
  }
  .paper {
    fill: var(--surface);
  }
  .ink {
    fill: var(--ink);
  }
  .amber {
    stroke: var(--amber);
  }
  .bubble {
    fill: var(--ink);
  }
  .bubble-t {
    fill: var(--paper);
  }
</style>
