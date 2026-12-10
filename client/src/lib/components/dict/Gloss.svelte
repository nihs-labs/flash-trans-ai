<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // One meaning in a list or card: the text carries its own `lang`, a label
  // marks a language other than the chosen one, and a title names an AI /
  // machine-translated source (SPEC-042 AC-042-12, 14, 21).
  import type { GlossSrc, MeaningLang } from "$lib/dictionary";
  import LangBadge from "./LangBadge.svelte";

  let {
    text,
    lang,
    src = null,
    meaningLang,
    class: cls = "",
  }: {
    text: string;
    lang: MeaningLang;
    src?: GlossSrc | null;
    /** The language the learner chose (M). */
    meaningLang: MeaningLang;
    class?: string;
  } = $props();

  const title = $derived(
    src === "ai" ? t("dict.meaning.src_ai") : src === "mt" ? t("dict.meaning.src_mt") : undefined,
  );
</script>

<span class="gloss {cls}" data-testid="gloss">
  {#if lang !== meaningLang && src !== "saved"}<LangBadge {lang} />{/if}<span
    class="gloss-text"
    lang={src === "saved" ? undefined : lang}
    {title}
  >
    {text}
  </span>
</span>

<style>
  .gloss {
    min-width: 0;
  }
  .gloss-text[title] {
    text-decoration: underline dotted var(--line-2);
    text-underline-offset: 3px;
  }
</style>
