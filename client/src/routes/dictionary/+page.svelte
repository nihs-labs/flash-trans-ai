<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Từ điển (SPEC-014): Tra từ / Phân tích câu / Sổ từ.
  import { onMount, tick, untrack } from "svelte";
  import { layout } from "$lib/layout.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import AnalyzeTab from "$lib/components/dict/AnalyzeTab.svelte";
  import Gloss from "$lib/components/dict/Gloss.svelte";
  import KanjiPanel from "$lib/components/dict/KanjiPanel.svelte";
  import MeaningLangSelect from "$lib/components/dict/MeaningLangSelect.svelte";
  import WordDetail from "$lib/components/dict/WordDetail.svelte";
  import DictEmptyArt from "$lib/illustrations/DictEmptyArt.svelte";
  import { formatBytes } from "$lib/models";
  import { settings, settingsErrorMessage } from "$lib/settings.svelte";
  import {
    dictApi,
    errorText,
    resolveMeaningLang,
    type DictStatus,
    type Entry,
    type KanjiDetail,
    type MeaningLang,
    type MeaningSetting,
    type SearchResult,
    type Star,
  } from "$lib/dictionary";

  type Tab = "lookup" | "analyze" | "notebook";
  const TABS: { value: Tab; label: string }[] = [
    {
      value: "lookup",
      get label() {
        return t("dictionary.look_up");
      },
    },
    {
      value: "analyze",
      get label() {
        return t("dictionary.analyze_a_sentence");
      },
    },
    {
      value: "notebook",
      get label() {
        return t("dictionary.word_list");
      },
    },
  ];

  let status = $state<DictStatus | null>(null);
  let tab = $state<Tab>("lookup");
  let analyzeText = $state("");
  let analyzeKey = $state(0);
  let query = $state("");
  let result = $state<SearchResult | null>(null);
  let entry = $state<Entry | null>(null);
  let kanji = $state<KanjiDetail | null>(null);
  let history = $state<string[]>([]);
  let stars = $state<Star[]>([]);
  let error = $state<string | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;
  let seq = 0;

  const ai = $derived(status?.ai ?? { available: false, model_id: null, explainer: false });

  // Language of the meanings (SPEC-042): the stored choice, `auto` resolved from the UI language.
  let chosen = $state<MeaningSetting | null>(null); // set at once when the learner picks, until the store confirms
  const meaningSetting = $derived<MeaningSetting>(
    chosen ?? settings.value?.dictionary?.meaning_lang ?? "auto",
  );
  const meaningLang = $derived<MeaningLang>(
    resolveMeaningLang(
      meaningSetting,
      settings.value?.appearance?.ui_language,
      settings.value?.translate?.target,
    ),
  );
  const langName = (m: MeaningLang) => (m === "en" ? t("dict.meaning.lang_en") : t("dict.meaning.lang_vi"));
  const otherLang = $derived<MeaningLang>(meaningLang === "en" ? "vi" : "en");

  async function chooseMeaning(m: MeaningLang) {
    if (m === meaningLang && meaningSetting === m) return;
    chosen = m;
    try {
      await settings.update({ dictionary: { meaning_lang: m } });
    } catch (e) {
      error = settingsErrorMessage(e);
    } finally {
      chosen = null;
    }
  }

  // Changing the language fetches again what depends on it; the word detail keeps its data
  // (an entry carries every language) so it costs no `dict_entry` call (AC-042-07).
  let shownLang: MeaningLang | null = null;
  $effect(() => {
    const m = meaningLang;
    if (shownLang === null) {
      shownLang = m;
      return;
    }
    if (m === shownLang) return;
    shownLang = m;
    untrack(() => {
      if (query.trim()) void search(query);
      if (kanji) void reloadKanji(kanji.literal);
      if (tab === "notebook") void loadStars();
    });
  });

  async function loadStars() {
    try {
      stars = await dictApi.stars(meaningLang);
    } catch (e) {
      error = errorText(e);
    }
  }

  onMount(async () => {
    settings.start().catch(() => {});
    const params = new URLSearchParams(window.location.search);
    // From a translation result: "Phân tích" (AC-014-23).
    if (params.get("tab") === "analyze") {
      tab = "analyze";
      analyzeText = params.get("text") ?? "";
    }
    try {
      status = await dictApi.status();
      if (status.installed) history = await dictApi.history();
    } catch (e) {
      error = errorText(e);
    }
  });

  async function search(q: string) {
    const n = ++seq;
    if (!q.trim()) {
      result = null;
      return;
    }
    try {
      const r = await dictApi.search(q, meaningLang);
      if (n === seq) result = r;
    } catch (e) {
      error = errorText(e);
    }
  }

  function onInput() {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => search(query), 120);
  }

  let entrySeq = 0;
  let detailEl = $state<HTMLElement | null>(null);

  /** Narrow layout stacks results above the detail: bring the detail into view (AC-028-29). */
  async function revealDetail() {
    if (layout.mode !== "narrow") return;
    await tick();
    detailEl?.scrollIntoView?.({ block: "nearest" });
  }

  /** `fromElsewhere`: opened from the analysis / a kanji, not from the search box. */
  async function openEntry(id: number, remember = true, fromElsewhere = false) {
    const n = ++entrySeq;
    try {
      const e = await dictApi.entry(id);
      if (n !== entrySeq) return; // a later click won
      kanji = null;
      entry = e;
      error = null;
      tab = "lookup";
      void revealDetail();
      if (remember) {
        // History records what was looked up: the typed query, or the word itself.
        await dictApi.historyAdd(fromElsewhere ? e.headword : query.trim() || e.headword);
        history = await dictApi.history();
      }
    } catch (e) {
      error = errorText(e);
    }
  }

  async function openKanji(literal: string) {
    try {
      kanji = await dictApi.kanji(literal, meaningLang);
      tab = "lookup";
      void revealDetail();
    } catch (e) {
      error = errorText(e);
    }
  }

  /** The language changed: fetch the open kanji again without moving to the lookup tab. */
  async function reloadKanji(literal: string) {
    try {
      const k = await dictApi.kanji(literal, meaningLang);
      if (kanji?.literal === literal) kanji = k;
    } catch (e) {
      error = errorText(e);
    }
  }

  async function useHistory(q: string) {
    query = q;
    await search(q);
    if (result?.hits[0]) await openEntry(result.hits[0].id, false);
  }

  async function removeHistory(q: string) {
    await dictApi.historyRemove(q);
    history = history.filter((h) => h !== q);
  }

  async function clearHistory() {
    await dictApi.historyClear();
    history = [];
  }

  async function starEntry(on: boolean) {
    if (!entry) return;
    await dictApi.starWord(entry.id, on);
    entry = { ...entry, starred: on };
  }

  async function starKanji(on: boolean) {
    if (!kanji) return;
    await dictApi.starKanji(kanji.literal, on);
    kanji = { ...kanji, starred: on };
  }

  async function showTab(t: Tab) {
    tab = t;
    if (t === "notebook") await loadStars();
  }

  function analyzeQuery() {
    analyzeText = query;
    analyzeKey++;
    tab = "analyze";
  }

  async function unstar(s: Star) {
    if (s.kind === "word") await dictApi.starWord(Number(s.key), false);
    else await dictApi.starKanji(s.key, false);
    stars = stars.filter((x) => !(x.kind === s.kind && x.key === s.key));
  }
</script>

<div class="page dict">
  <div class="top">
    <h1>{t("models.dictionary")}</h1>
    {#if status?.installed}
      <div class="tabs" role="tablist" aria-label={t("models.dictionary")}>
        {#each TABS as t (t.value)}
          <button type="button" role="tab" aria-selected={tab === t.value} onclick={() => showTab(t.value)}>
            {t.label}
          </button>
        {/each}
      </div>
      <MeaningLangSelect value={meaningLang} onchange={chooseMeaning} />
    {/if}
  </div>

  {#if error}<p class="alert error" role="alert">{error}</p>{/if}

  {#if status && !status.installed}
    <section class="empty card" data-testid="dict-empty">
      <DictEmptyArt />
      <h2>{t("dictionary.no_dictionary_pack_yet")}</h2>
      <p class="sub">
        {t("dictionary.the_dictionary_pack_holds_vocabulary")}
      </p>
      {#if status.error}<p class="alert error">{status.error}</p>{/if}
      <a class="btn primary" href="/models?filter=dictionary" data-testid="get-pack">
        <Icon name="download" size={16} />{status.pack_size_bytes
          ? t("dictionary.download_the_dictionary_pack_size", { size: formatBytes(status.pack_size_bytes) })
          : t("dictionary.download_the_dictionary_pack")}
      </a>
    </section>
  {:else if status?.installed}
    {#if tab === "lookup"}
      <label class="search card">
        <Icon name="search" />
        <input
          bind:value={query}
          oninput={onInput}
          placeholder={t("dictionary.type_kanji_kana_romaji_or")}
          aria-label={t("dictionary.look_up")}
          data-testid="dict-search"
        />
        {#if result?.kana}<span class="kana jp" data-testid="romaji-hint">
            {t("dictionary.romaji", { kana: result.kana })}
          </span>{/if}
      </label>

      <div class="grid">
        <div class="results card">
          {#if result && query.trim()}
            {#if result.base_form}
              <p class="base" data-testid="base-form">
                {t("dictionary.base_form")} <b class="jp">{result.base_form}</b>
              </p>
            {/if}
            {#if result.hits.length === 0}
              <div class="none" data-testid="no-result">
                <b>{t("dictionary.not_found")}</b>
                <span>{t("dictionary.try_typing_the_reading_kana")}</span>
                {#if meaningLang === "en" && !result.en_search_supported}
                  {@const parts = t("dict.meaning.en_unsupported", { library: "\u2063" }).split("\u2063")}
                  <span data-testid="en-unsupported">
                    {parts[0]}<a href="/models?filter=dictionary">{t("app_shell.library")}</a>{parts[1] ?? ""}
                  </span>
                {:else if result.other_lang_hits > 0}
                  <span data-testid="other-lang">
                    {t("dict.meaning.no_match", { from: langName(meaningLang), to: langName(otherLang) })}
                  </span>
                  <button class="btn" type="button" onclick={() => chooseMeaning(otherLang)}>
                    {t("dict.meaning.search_in", { lang: langName(otherLang) })}
                  </button>
                {/if}
                {#if result.multi_word}
                  <button class="btn" type="button" onclick={analyzeQuery}>
                    <Icon name="book" size={15} />{t("dictionary.analyze_a_sentence")}
                  </button>
                {/if}
              </div>
            {/if}
            <ul>
              {#each result.hits as h (h.id)}
                <li>
                  <button
                    type="button"
                    class:on={entry?.id === h.id}
                    onclick={() => openEntry(h.id)}
                    data-testid="hit"
                  >
                    <span class="w jp" lang="ja">{h.headword}</span>
                    {#if h.reading !== h.headword}<span class="r jp">{h.reading}</span>{/if}
                    <Gloss class="m" text={h.gloss} lang={h.gloss_lang} src={h.gloss_src} {meaningLang} />
                  </button>
                </li>
              {/each}
            </ul>
          {:else}
            <div class="history" data-testid="history">
              <div class="h-head">
                <b>{t("dictionary.recent_lookups")}</b>
                {#if history.length}<button class="btn ghost" type="button" onclick={clearHistory}>
                    {t("dictionary.clear_history")}
                  </button>{/if}
              </div>
              {#if history.length === 0}<span class="muted">{t("dictionary.no_lookups_yet")}</span>{/if}
              <ul>
                {#each history as q (q)}
                  <li class="h-row">
                    <button type="button" onclick={() => useHistory(q)}>{q}</button>
                    <button
                      type="button"
                      class="x"
                      aria-label={t("dictionary.remove_from_history", { q })}
                      onclick={() => removeHistory(q)}
                    >
                      <Icon name="close" size={14} />
                    </button>
                  </li>
                {/each}
              </ul>
            </div>
          {/if}
        </div>

        <div class="detail" bind:this={detailEl}>
          {#if kanji}
            <KanjiPanel
              {kanji}
              {meaningLang}
              onword={(id) => openEntry(id)}
              onstar={starKanji}
              onclose={() => (kanji = null)}
            />
          {/if}
          {#if entry}
            <div class="card pad">
              <WordDetail {entry} {ai} {meaningLang} onkanji={openKanji} onstar={starEntry} />
            </div>
          {:else if !kanji}
            <p class="muted pad">{t("dictionary.pick_a_word_to_see")}</p>
          {/if}
        </div>
      </div>
    {:else if tab === "analyze"}
      {#key analyzeKey}
        <AnalyzeTab
          initial={analyzeText}
          {ai}
          {meaningLang}
          onopen={(id) => openEntry(id, true, true)}
          ontext={(t) => (analyzeText = t)}
        />
      {/key}
    {:else}
      <section class="notebook card" data-testid="notebook">
        {#if stars.length === 0}
          <p class="muted pad">{t("dictionary.no_words_saved_yet_click")}</p>
        {/if}
        <ul>
          {#each stars as s (s.kind + s.key)}
            <li>
              <button
                type="button"
                class="open"
                onclick={() => (s.kind === "word" ? openEntry(Number(s.key), false) : openKanji(s.key))}
              >
                <span class="w jp" lang="ja">{s.headword}</span>
                <span class="r jp">{s.reading}</span>
                <Gloss class="m" text={s.gloss} lang={s.gloss_lang} src={s.gloss_src} {meaningLang} />
              </button>
              <button
                class="btn ghost"
                type="button"
                aria-label={t("dictionary.remove_from_the_word_list", { headword: s.headword })}
                onclick={() => unstar(s)}
              >
                <Icon name="starFilled" size={16} />
              </button>
            </li>
          {/each}
        </ul>
      </section>
    {/if}

    <footer class="credits">
      <span>
        {t("dictionary.data_jmdict_kanjidic2_edrdg_wiktionary")}
      </span>
      <a href="/dictionary/sources" data-testid="sources-link">{t("settings.data_sources_licenses")}</a>
    </footer>
  {/if}
</div>

<style>
  .dict {
    max-width: 1180px;
  }
  .top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px 16px;
  }
  .tabs {
    display: inline-flex;
    flex-wrap: wrap;
    max-width: 100%;
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: 999px;
    padding: 3px;
  }
  .tabs button {
    font: inherit;
    font-size: 13px;
    border: none;
    background: none;
    color: var(--ink-2);
    padding: 6px 14px;
    border-radius: 999px;
    cursor: pointer;
  }
  .tabs button[aria-selected="true"] {
    background: var(--surface);
    color: var(--ink);
    font-weight: 600;
    box-shadow: var(--shadow);
  }
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 10px;
    padding: 40px 24px;
  }
  .empty h2 {
    margin: 0;
    font-size: 18px;
  }
  .empty .paper {
    fill: var(--surface-2);
    stroke: var(--line-2);
  }
  .empty .dark {
    fill: var(--ink);
  }
  .empty .inkt {
    fill: var(--ink);
  }
  .empty .ambert {
    fill: var(--amber);
  }
  .empty a {
    text-decoration: none;
  }
  .search {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 14px;
    color: var(--muted);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: none;
    outline: none;
    background: transparent;
    font: inherit;
    font-size: 17px;
    color: var(--ink);
  }
  .kana {
    font-size: 12px;
  }
  .grid {
    display: grid;
    grid-template-columns: minmax(min(220px, 100%), 300px) minmax(0, 1fr);
    gap: 16px;
    align-items: start;
  }
  .results {
    padding: 6px;
    max-height: calc(100vh - 260px);
    overflow: auto;
    min-width: 0;
  }
  @media (max-width: 639.98px) {
    .grid {
      grid-template-columns: minmax(0, 1fr);
    }
    .results {
      max-height: 240px;
    }
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .results li button,
  .notebook .open {
    font: inherit;
    width: 100%;
    text-align: left;
    background: none;
    border: none;
    border-radius: 8px;
    padding: 8px 10px;
    cursor: pointer;
    color: var(--ink);
    display: flex;
    flex-wrap: wrap;
    gap: 2px 8px;
    align-items: baseline;
  }
  .results li button:hover,
  .results li button.on,
  .notebook .open:hover {
    background: var(--surface-2);
  }
  .w {
    font-size: 17px;
    font-weight: 600;
  }
  .r {
    font-size: 12px;
    color: var(--muted);
  }
  .results :global(.m),
  .notebook :global(.m) {
    flex-basis: 100%;
    font-size: 12.5px;
    color: var(--ink-2);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .base {
    margin: 6px 10px;
    font-size: 13px;
    color: var(--ink-2);
  }
  .none {
    display: flex;
    flex-direction: column;
    gap: 6px;
    align-items: flex-start;
    padding: 10px;
    font-size: 13px;
    color: var(--ink-2);
  }
  .history {
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .h-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 13px;
  }
  .h-row {
    display: flex;
    align-items: center;
  }
  .h-row button:first-child {
    flex: 1;
    font-size: 15px;
  }
  .x {
    width: auto !important;
    color: var(--muted) !important;
  }
  .detail {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
  }
  .pad {
    padding: 18px 20px;
  }
  .muted {
    color: var(--muted);
    font-size: 13px;
  }
  .notebook li {
    display: flex;
    align-items: center;
    border-bottom: 1px solid var(--line);
  }
  .notebook li:last-child {
    border-bottom: none;
  }
  .credits {
    font-size: 11px;
    color: var(--muted);
    display: flex;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }
  .credits a {
    color: var(--amber-ink);
  }
</style>
