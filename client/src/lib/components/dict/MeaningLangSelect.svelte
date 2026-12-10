<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // "Nghĩa" dropdown of the Dictionary page (SPEC-042 AC-042-01): Vietnamese or
  // English. Japanese has no source of meanings in Japanese (Q6).
  import type { MeaningLang } from "$lib/dictionary";

  let { value, onchange }: { value: MeaningLang; onchange?: (lang: MeaningLang) => void } = $props();
</script>

<label class="meaning-select">
  <span class="lbl" aria-hidden="true">{t("dict.meaning.label")}</span>
  <select
    aria-label={t("dict.meaning.label")}
    {value}
    onchange={(e) => onchange?.(e.currentTarget.value as MeaningLang)}
    data-testid="meaning-lang"
  >
    <option value="vi" selected={value === "vi"}>{t("dict.meaning.lang_vi")}</option>
    <option value="en" selected={value === "en"}>{t("dict.meaning.lang_en")}</option>
  </select>
</label>

<style>
  .meaning-select {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--ink-2);
    flex: none;
  }
  /* appearance: none, so WebKit also honours the 32px hit area; the arrow is drawn with two gradients. */
  select {
    appearance: none;
    -webkit-appearance: none;
    font: inherit;
    font-size: 13px;
    box-sizing: border-box;
    min-width: 32px;
    min-height: 32px;
    padding: 4px 28px 4px 10px;
    color: var(--ink);
    background-color: var(--surface);
    background-image:
      linear-gradient(45deg, transparent 50%, var(--muted) 50%),
      linear-gradient(135deg, var(--muted) 50%, transparent 50%);
    background-position:
      calc(100% - 15px) 50%,
      calc(100% - 10px) 50%;
    background-size:
      5px 5px,
      5px 5px;
    background-repeat: no-repeat;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    cursor: pointer;
  }
</style>
