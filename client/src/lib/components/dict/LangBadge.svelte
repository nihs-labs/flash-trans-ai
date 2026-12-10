<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // `EN` / `VI` label shown next to text whose language differs from the one
  // the learner chose (SPEC-042 AC-042-12, 17, 24, 27, 28).
  import type { MeaningLang } from "$lib/dictionary";

  let { lang }: { lang: MeaningLang } = $props();
</script>

<span
  class="lang-badge"
  title={lang === "en" ? t("dict.meaning.badge_en_title") : t("dict.meaning.badge_vi_title")}
  data-lang={lang}
>
  {lang === "en" ? "EN" : "VI"}
</span>

<style>
  .lang-badge {
    display: inline-block;
    flex: none;
    font-size: 9.5px;
    font-weight: 700;
    letter-spacing: 0.04em;
    line-height: 1;
    padding: 2px 4px;
    margin-right: 6px;
    border: 1px solid var(--line);
    border-radius: 4px;
    color: var(--muted);
    vertical-align: 1px;
  }
</style>
