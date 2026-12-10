<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Kanji details (AC-014-13, 14); meanings in the chosen language (SPEC-042 AC-042-24).
  import Icon from "$lib/icons/Icon.svelte";
  import StableLabel from "$lib/components/StableLabel.svelte";
  import type { KanjiDetail, MeaningLang } from "$lib/dictionary";
  import Gloss from "./Gloss.svelte";
  import KanjiStrokes from "./KanjiStrokes.svelte";
  import LangBadge from "./LangBadge.svelte";

  let {
    kanji,
    meaningLang = "vi",
    onword,
    onstar,
    onclose,
  }: {
    kanji: KanjiDetail;
    /** The language of the meanings shown (M). */
    meaningLang?: MeaningLang;
    onword?: (id: number) => void;
    onstar?: (on: boolean) => void;
    onclose?: () => void;
  } = $props();

  let showStrokes = $state(false);
  /**
   * One list in one language, never the two joined (AC-042-24): Vietnamese is
   * Wiktionary, else machine translation, else the English marked as such.
   */
  const shown = $derived.by(() => {
    if (meaningLang === "en") return { items: kanji.meanings, lang: "en" as MeaningLang, mt: false };
    if (kanji.meanings_vi.length) return { items: kanji.meanings_vi, lang: "vi" as MeaningLang, mt: false };
    if (kanji.mt.length) return { items: kanji.mt, lang: "vi" as MeaningLang, mt: true };
    return { items: kanji.meanings, lang: "en" as MeaningLang, mt: false };
  });
</script>

<section class="kanji card" data-testid="kanji-detail" aria-label="Kanji {kanji.literal}">
  <header>
    <span class="big jp" lang="ja">{kanji.literal}</span>
    <div class="head">
      <b class="hv" data-testid="kanji-hanviet">{kanji.hanviet}</b>
      <span class="meaning" data-testid="kanji-meaning">
        {#if shown.lang !== meaningLang}<LangBadge lang={shown.lang} />{/if}<span
          lang={shown.lang}
          title={shown.mt ? t("dict.meaning.src_mt") : undefined}
        >
          {shown.items.slice(0, 4).join(", ")}
        </span>
      </span>
    </div>
    <div class="actions">
      <button class="btn" type="button" aria-pressed={kanji.starred} onclick={() => onstar?.(!kanji.starred)}>
        <Icon name={kanji.starred ? "starFilled" : "star"} size={16} /><StableLabel
          text={kanji.starred ? t("network_section.saved") : t("glossary_dialog.save")}
          options={[t("glossary_dialog.save"), t("network_section.saved")]}
        />
      </button>
      {#if onclose}
        <button class="btn ghost" type="button" aria-label={t("common.close")} onclick={() => onclose?.()}>
          <Icon name="close" size={16} />
        </button>
      {/if}
    </div>
  </header>

  <dl>
    <dt>{t("dict.on")}</dt>
    <dd class="jp" lang="ja" data-testid="kanji-on">{kanji.on.join("、") || "—"}</dd>
    <dt>{t("dict.kun")}</dt>
    <dd class="jp" lang="ja" data-testid="kanji-kun">{kanji.kun.join("、") || "—"}</dd>
    <dt>{t("dict.strokes")}</dt>
    <dd data-testid="kanji-strokes-count">{kanji.strokes ?? "—"}</dd>
    <dt>{t("dict.radical")}</dt>
    <dd>{kanji.radical != null ? t("dict.no", { radical: kanji.radical }) : "—"}</dd>
    <dt>{t("dict.grade")}</dt>
    <dd data-testid="kanji-grade">{kanji.grade != null ? t("dict.grade_2", { grade: kanji.grade }) : "—"}</dd>
    <dt>{t("dict.jlpt_old")}</dt>
    <dd data-testid="kanji-jlpt">
      {kanji.jlpt_old != null ? t("dict.level", { jlpt_old: kanji.jlpt_old }) : "—"}
    </dd>
  </dl>

  {#if kanji.stroke_paths.length}
    {#if showStrokes}
      <KanjiStrokes paths={kanji.stroke_paths} literal={kanji.literal} />
    {:else}
      <button class="btn" type="button" onclick={() => (showStrokes = true)}>
        <Icon name="brush" size={16} />{t("dict.see_how_to_write_it")}
      </button>
    {/if}
  {/if}

  {#if kanji.words.length}
    <div class="words">
      <b>{t("dict.common_words_containing", { literal: kanji.literal })}</b>
      <ul data-testid="kanji-words">
        {#each kanji.words as w (w.id)}
          <li>
            <button type="button" onclick={() => onword?.(w.id)}>
              <span class="jp" lang="ja">{w.headword}</span><span class="r jp">{w.reading}</span>
              <Gloss class="g" text={w.gloss} lang={w.gloss_lang} src={w.gloss_src} {meaningLang} />
            </button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}
</section>

<style>
  .kanji {
    padding: 16px 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  header {
    display: flex;
    gap: 14px;
    align-items: center;
  }
  .big {
    font-size: 56px;
    line-height: 1;
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: 4px;
    flex: 1;
    min-width: 0;
  }
  .hv {
    letter-spacing: 0.06em;
    color: var(--amber-ink);
  }
  .meaning {
    color: var(--ink-2);
    font-size: 13px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  @media (max-width: 639.98px) {
    dl {
      grid-template-columns: auto minmax(0, 1fr);
    }
  }
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto minmax(0, 1fr);
    gap: 6px 14px;
    margin: 0;
    font-size: 13.5px;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
  }
  .words ul {
    list-style: none;
    padding: 0;
    margin: 6px 0 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(200px, 100%), 1fr));
    gap: 4px;
  }
  .words button {
    font: inherit;
    width: 100%;
    text-align: left;
    background: none;
    border: none;
    padding: 4px 6px;
    border-radius: 6px;
    display: flex;
    gap: 8px;
    align-items: baseline;
    cursor: pointer;
    color: var(--ink);
  }
  .words button:hover {
    background: var(--surface-2);
  }
  .r,
  .words :global(.g) {
    font-size: 12px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
