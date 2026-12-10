<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Word details (AC-014-08..12, 24): everything from the pack shows at once;
  // a Vietnamese meaning from the local AI streams in when the pack has none.
  // The meaning language is the learner's choice (SPEC-042).
  import { onDestroy, untrack } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import Icon from "$lib/icons/Icon.svelte";
  import StableLabel from "$lib/components/StableLabel.svelte";
  import { canExplain as explainerOn, explainer, startExplainer } from "$lib/explainer.svelte";
  import { pipelineApi } from "$lib/pipeline.svelte";
  import {
    aiLabel,
    EVENT_EXPLAIN,
    dictApi,
    pickSenses,
    posLabels,
    tatoebaUrl,
    type AiStatus,
    type Entry,
    type Example,
    type ExplainEvent,
    type KanjiBrief,
    type MeaningLang,
    type WordExplanation,
  } from "$lib/dictionary";
  import AiBlock from "./AiBlock.svelte";
  import ExplainerNotice from "./ExplainerNotice.svelte";
  import ExplainFailure from "./ExplainFailure.svelte";
  import ExtLink from "./ExtLink.svelte";
  import LangBadge from "./LangBadge.svelte";
  import RubyText from "./RubyText.svelte";

  let {
    entry,
    ai,
    meaningLang = "vi",
    onkanji,
    onstar,
  }: {
    entry: Entry;
    ai: AiStatus;
    /** The language of the meanings shown (M, SPEC-042). */
    meaningLang?: MeaningLang;
    onkanji?: (literal: string) => void;
    onstar?: (on: boolean) => void;
  } = $props();

  let explanation = $state<Partial<WordExplanation> | null>(null);
  let streaming = $state(false);
  let aiError = $state<string | null>(null);
  /** Host code of the last failure (SPEC-045). */
  let aiCode = $state<string | null>(null);
  let unlisten: UnlistenFn | null = null;

  const en = $derived(meaningLang === "en");
  const lines = $derived(pickSenses(entry, meaningLang));
  // The AI writes Vietnamese, so it only has a place when Vietnamese is shown (AC-042-20).
  const hasWiktionary = $derived(entry.vi.length > 0);
  const hasMt = $derived(entry.mt.length > 0);
  const needsAi = $derived(!en && !hasWiktionary);
  /** Nothing in the pack in Vietnamese: the AI runs by itself (AC-014-10, AC-042-17). */
  const autoAi = $derived(needsAi && !hasMt);
  /** The explanation model of SPEC-045 (the old `AiStatus` until Rust has answered). */
  const canExplain = $derived(explainerOn(ai));
  const support = $derived(explainer.support);
  /** Machine translation exists but no Wiktionary: the learner asks for the AI (AC-042-18). */
  const askAi = $derived(
    needsAi && hasMt && canExplain && !explanation?.meaning_vi && !streaming && !aiError,
  );
  const tags = $derived(posLabels(entry.senses[0]?.pos ?? []));

  let req: number | null = null;
  let started = false;
  let startedFor: number | null = null;
  let openedId: number | null = null;

  /** Opening a word: show a saved AI meaning; start the AI by itself only when the pack has no Vietnamese. */
  function openWord(e: Entry, auto: boolean) {
    if (openedId !== e.id) {
      openedId = e.id;
      startedFor = null;
      explanation = e.ai;
      aiError = null;
      streaming = false;
      req = null;
    }
    if (e.ai || !auto || !canExplain || startedFor === e.id) return;
    void startExplain(e);
  }

  async function pauseAndExplain() {
    await pipelineApi.pause().catch(() => {});
    await startExplain(entry);
  }

  async function startExplain(e: Entry) {
    startedFor = e.id;
    explanation = e.ai;
    aiError = null;
    aiCode = null;
    streaming = true;
    unlisten?.();
    unlisten = await listen<ExplainEvent>(EVENT_EXPLAIN, ({ payload }) => {
      if (payload.target !== "word" || payload.key !== String(e.id)) return;
      if (req != null && payload.req !== req) return; // an older request for this word
      if (payload.phase === "error") {
        streaming = false;
        aiError = t("dict.the_ai_couldn_t_answer");
        aiCode = payload.code ?? payload.message ?? "error";
      } else if (payload.phase === "cancelled") {
        streaming = false;
        if (payload.code) aiCode = payload.code;
      } else {
        explanation = payload.data as Partial<WordExplanation>;
        streaming = payload.phase === "streaming";
      }
    });
    started = true;
    try {
      req = (await dictApi.explain("word", String(e.id))) ?? null;
    } catch {
      streaming = false;
      aiError = t("dict.the_ai_couldn_t_answer");
    }
  }

  // Only a different word (or choosing Vietnamese for it) starts the AI; starring replaces `entry` too.
  // Choosing English while the AI streams stops it: its answer would not be shown (AC-042-20).
  $effect(() => {
    if (en && streaming) {
      streaming = false;
      dictApi.cancel().catch(() => {});
    }
  });

  void startExplainer();

  const entryId = $derived(entry.id);
  $effect(() => {
    void entryId;
    const auto = autoAi;
    untrack(() => openWord(entry, auto));
  });

  /** The sentence to show for M, else the other language (labelled by the caller). */
  function exampleText(x: Example, m: MeaningLang) {
    const [first, second]: MeaningLang[] = m === "vi" ? ["vi", "en"] : ["en", "vi"];
    const a = x[first];
    if (a) return { ...a, lang: first };
    const b = x[second];
    return b ? { ...b, lang: second } : null;
  }

  /** One kanji meaning for M: Vietnamese (Wiktionary, machine translation), else English. */
  function kanjiMeaning(k: KanjiBrief, m: MeaningLang) {
    if (m === "vi" && k.meaning_vi) return { ...k.meaning_vi, lang: "vi" as MeaningLang };
    return k.meaning_en ? { text: k.meaning_en, src: "jmdict", lang: "en" as MeaningLang } : null;
  }

  onDestroy(() => {
    unlisten?.();
    // Leaving the word stops its explanation (no CPU spent for nothing).
    if (started && streaming) dictApi.cancel().catch(() => {});
  });
</script>

<article class="entry" data-testid="word-detail">
  <header>
    <div>
      <RubyText segs={entry.furigana} class="head-word" />
      <div class="tags">
        {#if entry.hanviet}<span class="hanviet" data-testid="hanviet">{entry.hanviet}</span>{/if}
        {#if entry.common}<span class="tag rec">{t("dict.common")}</span>{/if}
        {#each tags as t (t)}<span class="tag lang" data-testid="pos-tag">{t}</span>{/each}
        {#if entry.jlpt != null}<span class="tag neutral" data-testid="jlpt">
            {t("dict.jlpt_n", { jlpt: entry.jlpt })}
          </span>{/if}
      </div>
      {#if entry.readings.length > 1 || entry.kanji_forms.length > 1}
        <p class="alt jp" lang="ja">{[...entry.kanji_forms, ...entry.readings].join("、")}</p>
      {/if}
    </div>
    <button
      class="btn"
      type="button"
      aria-pressed={entry.starred}
      aria-label={entry.starred ? t("dict.remove_from_word_list") : t("dict.save_to_word_list")}
      onclick={() => onstar?.(!entry.starred)}
    >
      <Icon name={entry.starred ? "starFilled" : "star"} size={16} /><StableLabel
        text={entry.starred ? t("network_section.saved") : t("glossary_dialog.save")}
        options={[t("glossary_dialog.save"), t("network_section.saved")]}
      />
    </button>
  </header>

  <ol class="senses">
    {#each lines as l, i (i)}
      <li data-testid="sense" data-src={l.src}>
        {#if l.pos}<span class="pos">{l.pos}</span>{/if}{#if l.lang !== meaningLang}<LangBadge
            lang={l.lang}
          />{/if}<span class="sense-text" class:en={l.lang === "en"} lang={l.lang}>{l.text}</span>
        {#if l.src === "wiktionary" && l.url}
          <ExtLink href={l.url} class="src">{t("dict.wiktionary")}</ExtLink>
        {:else if l.src === "mt"}
          <a class="src" href="/dictionary/sources#src-jmdict_vi_mt" data-testid="mt-source">
            {t("dict.meaning.src_mt")}
          </a>
        {:else if l.src === "jmdict"}
          <span class="src">{t("dict.meaning.src_jmdict")}</span>
        {/if}
      </li>
    {/each}
  </ol>

  {#if needsAi}
    {#if askAi}
      <button class="btn" type="button" data-testid="ask-ai" onclick={() => void startExplain(entry)}>
        <Icon name="chip" size={16} />{t("dict.meaning.explain_with_ai")}
      </button>
    {/if}
    {#if aiCode}
      <ExplainFailure code={aiCode} onretry={() => startExplain(entry)} onpause={pauseAndExplain} />
    {:else if explanation?.meaning_vi || streaming || aiError}
      <AiBlock label={aiLabel()} {streaming} error={aiError}>
        <p class="ai-meaning" data-testid="ai-meaning">{explanation?.meaning_vi ?? ""}</p>
        {#if explanation?.example_ja}
          <p class="ai-ex">
            <span class="jp" lang="ja">{explanation.example_ja}</span> — {explanation.example_vi ?? ""}
          </p>
        {/if}
      </AiBlock>
    {:else if !autoAi}
      <!-- A Vietnamese meaning is already there: no warning about the AI (AC-042-18). -->
    {:else if canExplain}
      <!-- The AI starts by itself (AC-014-10). -->
    {:else if support}
      <ExplainerNotice scope="word" />
    {:else if !ai.available}
      <p class="hint" data-testid="ai-hint">
        <Icon name="info" size={14} />{t("dict.download_an_ai_model_in")}
        <a href="/models?filter=translate">{t("app_shell.library")}</a>
        {t("dict.to_see_the_explanation_in")}
      </p>
    {/if}
  {/if}

  {#if entry.examples.length}
    <section class="examples" aria-label={t("dict.example_sentences")}>
      {#each entry.examples as x (x.id)}
        {@const shown = exampleText(x, meaningLang)}
        <div class="ex" data-testid="example">
          <div class="ja">
            {#each x.furigana as segs, i (i)}<RubyText {segs} />{/each}
          </div>
          {#if shown}
            <div class="tr">
              {#if shown.lang !== meaningLang}<LangBadge lang={shown.lang} />{/if}<span lang={shown.lang}>
                {shown.text}
              </span>
              <ExtLink href={tatoebaUrl(shown.id)} class="src">{t("dict.tatoeba", { id: shown.id })}</ExtLink>
            </div>
          {/if}
        </div>
      {/each}
    </section>
  {/if}

  {#if entry.kanji.length}
    <div class="kanjis">
      {#each entry.kanji as k (k.literal)}
        {@const km = kanjiMeaning(k, meaningLang)}
        <button class="kcard" type="button" onclick={() => onkanji?.(k.literal)} data-testid="kanji-card">
          <span class="k jp" lang="ja">{k.literal}</span>
          <b>{k.hanviet}</b>
          <span>
            {t("dict.strokes_2", { count: k.strokes ?? "?" })}{#if k.grade}
              {t("dict.grade_3", { grade: k.grade })}{/if}{#if km}
              · {#if km.lang !== meaningLang}<LangBadge lang={km.lang} />{/if}<span
                lang={km.lang}
                title={km.src === "mt" ? t("dict.meaning.src_mt") : undefined}
              >
                {km.text}
              </span>{/if}
          </span>
        </button>
      {/each}
      <button class="btn" type="button" onclick={() => onkanji?.(entry.kanji[0].literal)}>
        <Icon name="brush" size={16} />{t("dict.see_how_to_write_it")}
      </button>
    </div>
  {/if}
</article>

<style>
  .entry {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 10px;
  }
  header > div {
    min-width: 0;
  }
  header > .btn {
    flex: none;
  }
  header :global(.head-word) {
    font-size: 40px;
    font-weight: 600;
    line-height: 1.4;
  }
  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
    margin-top: 6px;
  }
  .hanviet {
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.06em;
    color: var(--amber-ink);
  }
  .alt {
    margin: 6px 0 0;
    color: var(--muted);
    font-size: 13px;
  }
  .senses {
    margin: 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 14.5px;
  }
  .pos {
    font-size: 11px;
    color: var(--muted);
    margin-right: 8px;
  }
  .en {
    color: var(--ink-2);
  }
  .senses :global(.src),
  .tr :global(.src),
  span.src {
    font-size: 10.5px;
    margin-left: 8px;
    color: var(--muted);
    font-weight: 600;
  }
  .ai-meaning {
    margin: 0;
    white-space: pre-line;
  }
  .ai-ex {
    margin: 0;
    font-size: 13px;
    color: var(--ink-2);
  }
  .hint {
    display: flex;
    gap: 6px;
    align-items: center;
    margin: 0;
    font-size: 13px;
    color: var(--ink-2);
  }
  .hint a {
    color: var(--amber-ink);
  }
  .examples {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .ex {
    border-left: 3px solid var(--line-2);
    padding-left: 10px;
  }
  .ja {
    font-size: 16px;
    line-height: 1.9;
  }
  .tr {
    font-size: 13px;
    color: var(--ink-2);
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
  }
  .kanjis {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    align-items: center;
  }
  .kcard {
    max-width: 100%;
    min-width: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .kcard {
    font: inherit;
    text-align: left;
    background: var(--surface-2);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    padding: 8px 12px;
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    column-gap: 10px;
    align-items: center;
    cursor: pointer;
    color: var(--ink);
  }
  .kcard .k {
    grid-row: span 2;
    font-size: 30px;
  }
  .kcard span:last-child {
    font-size: 11.5px;
    color: var(--muted);
  }
</style>
