<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // "Phân tích câu" (AC-014-16..22): instant split from the pack, then the
  // local AI fills in translation, meanings in context and grammar.
  import { onDestroy, onMount, untrack } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import Icon from "$lib/icons/Icon.svelte";
  import StableLabel from "$lib/components/StableLabel.svelte";
  import { canExplain as explainerOn, explainer, startExplainer } from "$lib/explainer.svelte";
  import { pipelineApi } from "$lib/pipeline.svelte";
  import {
    EVENT_EXPLAIN,
    MAX_ANALYZE_CHARS,
    dictApi,
    errorText,
    loadToggles,
    saveToggles,
    type AiStatus,
    type Analysis,
    type ExplainEvent,
    type MeaningLang,
    type SentenceExplanation,
    type Toggles,
  } from "$lib/dictionary";
  import AiBlock from "./AiBlock.svelte";
  import ExplainerNotice from "./ExplainerNotice.svelte";
  import ExplainFailure from "./ExplainFailure.svelte";
  import Gloss from "./Gloss.svelte";
  import RewritePanel from "./RewritePanel.svelte";
  import TokenChip from "./TokenChip.svelte";
  import { markOf, type Mark } from "$lib/rewrite.svelte";

  let {
    initial = "",
    ai,
    meaningLang = "vi",
    onopen,
    ontext,
  }: {
    initial?: string;
    ai: AiStatus;
    /** The language of the dictionary meaning on each word (M, SPEC-042 AC-042-35). */
    meaningLang?: MeaningLang;
    onopen?: (entryId: number) => void;
    /** Keeps the sentence on the page while this tab is not shown. */
    ontext?: (text: string) => void;
  } = $props();

  let text = $state("");
  let analysis = $state<Analysis | null>(null);
  let explanation = $state<SentenceExplanation | null>(null);
  let streaming = $state(false);
  let aiError = $state<string | null>(null);
  /** Host code of the last failure (SPEC-045): needs a pause, preempted, did not start. */
  let aiCode = $state<string | null>(null);
  let error = $state<string | null>(null);
  let selected = $state<number | null>(null);
  let starred = $state<Record<number, boolean>>({});
  let toggles = $state<Toggles>(loadToggles());
  /** Parts of the sentence the suggestion on screen changes (SPEC-041 AC-041-36). */
  let marks = $state<Mark[]>([]);
  let rewriteBusy = $state(false);
  /** The sentence S that `explanation` / `streaming` / `aiError` / `aiCode` belong to (AC-014-34). */
  let aiFor = $state<string | null>(null);
  /** The last event for `aiFor` was `done` (AC-014-32). */
  let aiDone = $state(false);
  /** The sentence the last `run()` started for (AC-014-35). */
  let lastRun: string | null = null;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let unlisten: UnlistenFn | null = null;
  let req: number | null = null;
  /** Highest request id any `dict_explain` returned; ids grow, so events at or below the mark when a new request starts are from older requests. */
  let maxReq = -1;
  let staleBelow = -1;

  const tooLong = $derived([...text].length > MAX_ANALYZE_CHARS);
  const meaningOf = (i: number) => explanation?.words?.find((w) => w.i === i)?.meaning ?? null;
  const failed = (part: string) => explanation?.failed?.includes(part) ?? false;
  const token = $derived(selected != null ? analysis?.tokens[selected] : null);
  /** Something explains words and grammar (AC-045-36); the old `AiStatus` until Rust answers. */
  const canExplain = $derived(explainerOn(ai));
  const support = $derived(explainer.support);
  /** A model that at least translates the sentence is there. */
  const hasAi = $derived(support ? support.available || !!support.translate_model : ai.available);

  /** The AI blocks belong to the sentence on screen (AC-014-34). */
  const aiShown = $derived(analysis != null && aiFor === analysis.text);
  /** The AI finished the sentence on screen with every part (AC-014-32, 33, 37). */
  const aiComplete = $derived(
    aiShown &&
      aiDone &&
      !aiError &&
      !(explanation?.failed?.length ?? 0) &&
      !(explanation?.explainer_missing && canExplain),
  );
  /** The button exists (§6.1): a model, a sentence, no failure code, not finished. */
  const showRun = $derived(hasAi && analysis != null && !aiCode && !aiComplete);
  const runBusy = $derived(aiShown && streaming);
  /** The sentence the input holds: first 2000 characters, trimmed (what `dict_analyze` returns as `text`). */
  const sentenceOf = (v: string) => [...v].slice(0, MAX_ANALYZE_CHARS).join("").trim();
  /** The tokens on screen are for what the input holds now (not waiting on the 250 ms debounce): never run the AI for a sentence the user already changed. */
  const upToDate = $derived(analysis != null && sentenceOf(text) === analysis.text);
  const runEnabled = $derived(showRun && upToDate && !runBusy && !rewriteBusy);

  function clearAi() {
    aiFor = null;
    aiDone = false;
    explanation = null;
    aiError = null;
    aiCode = null;
    streaming = false;
    req = null;
  }

  async function ask(sentence: string) {
    aiFor = sentence;
    aiDone = false;
    aiError = null;
    aiCode = null;
    streaming = true;
    // A new request: drop the old id, ignore every event of an earlier request (even one whose id is still on its way).
    req = null;
    staleBelow = maxReq;
    try {
      const r = (await dictApi.explain("sentence", sentence)) ?? null;
      if (r != null) maxReq = Math.max(maxReq, r);
      if (aiFor === sentence) req = r;
    } catch {
      if (aiFor !== sentence) return;
      streaming = false;
      aiError = t("dict.the_ai_couldn_t_answer");
    }
  }

  /** The "AI" button: the only thing that starts the AI (AC-014-30). */
  function runAi() {
    if (runEnabled && analysis) void ask(analysis.text);
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key !== "Enter" || !(e.ctrlKey || e.metaKey) || e.isComposing) return;
    if (
      !runEnabled ||
      !analysis ||
      sentenceOf((e.currentTarget as HTMLTextAreaElement).value) !== analysis.text
    )
      return;
    e.preventDefault();
    runAi();
  }

  async function pauseAndAsk() {
    await pipelineApi.pause().catch(() => {});
    if (analysis) await ask(analysis.text);
  }

  const TOGGLES: { key: keyof Toggles; label: string }[] = [
    { key: "furigana", label: "Furigana" },
    {
      key: "hanviet",
      get label() {
        return t("dict.sino_vietnamese");
      },
    },
    { key: "romaji", label: "Romaji" },
  ];

  function toggle(k: keyof Toggles) {
    toggles = { ...toggles, [k]: !toggles[k] };
    saveToggles(toggles);
  }

  async function run(input: string) {
    const capped = [...input].slice(0, MAX_ANALYZE_CHARS).join("").trim();
    selected = null;
    lastRun = capped;
    clearAi();
    // A new sentence cancels the AI still working on the old one (AC-014-22, AC-041-43).
    dictApi.cancel().catch(() => {});
    if (rewriteBusy) dictApi.rewriteCancel().catch(() => {});
    marks = [];
    if (!capped) {
      analysis = null;
      return;
    }
    try {
      error = null;
      const a = await dictApi.analyze(capped, meaningLang);
      if (capped !== sentenceOf(text)) return; // superseded
      // The saved answer (`a.ai`) shows only after the button is pressed (AC-014-36).
      analysis = a;
    } catch (e) {
      error = errorText(e);
      streaming = false;
    }
  }

  /** M changed: fetch the word meanings again; the sentence, the AI answer and the selection stay. */
  let shownLang = untrack(() => meaningLang);
  $effect(() => {
    const m = meaningLang;
    if (m === shownLang) return;
    shownLang = m;
    const current = analysis?.text;
    if (!current) return;
    dictApi
      .analyze(current, m)
      .then((a) => {
        if (analysis?.text === current && m === meaningLang) analysis = { ...a, ai: analysis.ai };
      })
      .catch((e) => (error = errorText(e)));
  });

  function onInput(e: Event) {
    const value = (e.currentTarget as HTMLTextAreaElement).value;
    ontext?.(value);
    if (timer) clearTimeout(timer);
    timer = null;
    const s = sentenceOf(value);
    if (aiFor !== null && s !== aiFor) {
      // Another sentence: the old AI result goes now, before the debounce (AC-014-34).
      if (streaming) dictApi.cancel().catch(() => {});
      clearAi();
    }
    if (s !== "" && s === analysis?.text && s === lastRun) return; // same sentence (AC-014-35)
    timer = setTimeout(() => run(value), 250);
  }

  onMount(async () => {
    void startExplainer();
    unlisten = await listen<ExplainEvent>(EVENT_EXPLAIN, ({ payload }) => {
      if (payload.target !== "sentence" || aiFor === null || payload.key !== aiFor) return;
      if (payload.req != null && payload.req <= staleBelow) return; // a request before the last press
      if (req != null && payload.req !== req) return; // an older request
      if (payload.phase === "error") {
        streaming = false;
        aiError = t("dict.the_ai_couldn_t_answer");
        aiCode = payload.code ?? payload.message ?? "error";
        return;
      }
      if (payload.phase === "cancelled") {
        streaming = false;
        if (payload.code) aiCode = payload.code;
        return;
      }
      explanation = payload.data as SentenceExplanation;
      streaming = payload.phase === "streaming";
      aiDone = payload.phase === "done";
    });
    if (initial) {
      text = initial;
      await run(initial);
    }
  });

  onDestroy(() => {
    if (timer) clearTimeout(timer);
    unlisten?.();
    // Leaving the page stops the AI (AC-014-22).
    dictApi.cancel().catch(() => {});
  });

  async function star(id: number, on: boolean) {
    await dictApi.starWord(id, on);
    starred = { ...starred, [id]: on };
  }
</script>

<div class="analyze">
  <label class="input card">
    <span class="sr">{t("dict.japanese_sentence")}</span>
    <textarea
      bind:value={text}
      oninput={onInput}
      onkeydown={onKeydown}
      rows="3"
      lang="ja"
      class="jp"
      placeholder={t("dict.paste_a_japanese_sentence_e")}
      data-testid="analyze-input"></textarea>
  </label>
  {#if tooLong}
    <p class="alert warn" role="status" data-testid="too-long">
      {t("dict.the_sentence_is_longer_than", { MAX_ANALYZE_CHARS })}
    </p>
  {/if}
  {#if error}<p class="alert error" role="alert">{error}</p>{/if}

  <div class="bar">
    <div class="toggles" role="group" aria-label={t("dict.annotation_layer")}>
      {#each TOGGLES as t (t.key)}
        <button type="button" class="chip" aria-pressed={toggles[t.key]} onclick={() => toggle(t.key)}>
          {t.label}
        </button>
      {/each}
    </div>
    <div class="legend" aria-hidden="true">
      <span><i class="noun"></i>{t("dictionary.noun")}</span><span>
        <i class="verb"></i>{t("dict.verb")}
      </span><span>
        <i class="adj"></i>{t("dict.adjective")}
      </span><span><i class="particle"></i>{t("dictionary.particle")}</span>
    </div>
  </div>

  {#if analysis}
    <div class="tokens jp" data-testid="tokens">
      {#each analysis.tokens as t, i (i)}
        {@const m = markOf(t, marks)}
        <TokenChip
          token={t}
          {toggles}
          mark={m ? { note: m.note, id: `rewrite-note-${m.index}` } : null}
          selected={selected === i}
          onselect={() => (selected = selected === i ? null : i)}
        />
      {/each}
    </div>

    {#if token && selected != null}
      <div class="pop card" data-testid="token-card">
        <div class="pop-head">
          <b class="jp" lang="ja">{token.base}</b>
          <span class="muted">{t("dict.base_form", { pos_label: token.pos_label })}</span>
        </div>
        {#if token.hanviet}<span class="hanviet">{token.hanviet}</span>{/if}
        {#if aiShown && canExplain && meaningOf(selected)}
          <p data-testid="context-meaning">
            {t("dict.in_this_sentence")} <b>{meaningOf(selected)}</b>
            <span class="src">{t("app_shell.ai")}</span>
          </p>
        {/if}
        {#if token.gloss}<p class="muted" data-testid="dict-meaning">
            {t("dict.dictionary", { gloss: "" })}<Gloss
              text={token.gloss}
              lang={token.gloss_lang ?? meaningLang}
              src={token.gloss_src}
              {meaningLang}
            />
          </p>{/if}
        {#if token.entry_id != null}
          {@const id = token.entry_id}
          <div class="pop-actions">
            <button class="btn" type="button" onclick={() => onopen?.(id)}>{t("dict.view_details")}</button>
            <button
              class="btn"
              type="button"
              aria-pressed={!!starred[id]}
              onclick={() => star(id, !starred[id])}
            >
              <Icon name={starred[id] ? "starFilled" : "star"} size={16} /><StableLabel
                text={starred[id] ? t("network_section.saved") : t("glossary_dialog.save")}
                options={[t("glossary_dialog.save"), t("network_section.saved")]}
              />
            </button>
          </div>
        {/if}
      </div>
    {/if}

    {#if hasAi}
      {#if showRun}
        <div class="run">
          <button
            class="btn"
            type="button"
            data-testid="ai-run"
            disabled={!runEnabled}
            aria-busy={runBusy}
            onclick={runAi}
          >
            <Icon name={runBusy ? "spinner" : "chip"} size={16} />{runBusy
              ? t("dict.ai_run.running")
              : canExplain
                ? t("dict.ai_run.analyze")
                : t("dict.ai_run.translate")}
          </button>
          {#if rewriteBusy && !runBusy}
            <span class="muted" data-testid="ai-run-why">{t("dict.ai_run.busy_rewrite")}</span>
          {/if}
        </div>
      {/if}
      {#if aiShown}
        <AiBlock
          label={t("dict.translation_ai_on_this_computer")}
          streaming={streaming && !explanation?.translation}
          error={aiError ?? (failed("translation") ? t("dict.the_ai_couldn_t_answer") : null)}
        >
          <p class="transl" data-testid="ai-translation">{explanation?.translation ?? ""}</p>
        </AiBlock>
      {/if}
      {#if aiShown && aiCode}
        <ExplainFailure code={aiCode} onretry={() => analysis && ask(analysis.text)} onpause={pauseAndAsk} />
      {:else if !canExplain}
        <!-- Nothing explains: no grammar block, one notice with the action (AC-045-36, 38). -->
        <ExplainerNotice scope="sentence" />
      {:else if aiShown && !aiError && !explanation?.explainer_missing}
        <AiBlock
          label={t("dict.grammar_in_the_sentence_may")}
          streaming={streaming && !!explanation?.translation}
          error={failed("grammar") ? t("dict.the_ai_couldn_t_answer") : null}
        >
          <dl class="gram" data-testid="ai-grammar">
            {#each explanation?.grammar ?? [] as g, i (i)}
              <dt class="jp" lang="ja">{g.pattern}</dt>
              <dd>{g.explanation}</dd>
            {/each}
          </dl>
          {#if failed("words")}<p class="muted">{t("dict.word_meanings_the_ai_couldn")}</p>{/if}
        </AiBlock>
      {/if}
    {:else if support}
      <ExplainerNotice scope="sentence" />
    {:else}
      <p class="hint" data-testid="ai-hint">
        <Icon name="info" size={14} />{t("dict.download_an_ai_model_in")}
        <a href="/models?filter=translate">{t("app_shell.library")}</a>
        {t("dict.to_see_the_translation_and")}
      </p>
    {/if}
    <!-- Only with an explanation model: without one the block and button do not exist (AC-045-36, AC-041-05). -->
    {#if canExplain}
      <RewritePanel
        source={analysis.text}
        explaining={streaming && aiShown}
        furigana={toggles.furigana}
        {meaningLang}
        bind:busy={rewriteBusy}
        onmarks={(m) => (marks = m)}
      />
    {/if}
  {/if}
</div>

<style>
  .analyze {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip: rect(0 0 0 0);
  }
  .input {
    display: block;
    padding: 4px;
  }
  textarea {
    width: 100%;
    box-sizing: border-box;
    border: none;
    resize: vertical;
    background: transparent;
    color: var(--ink);
    font-size: 17px;
    padding: 10px 12px;
    outline: none;
  }
  .bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .toggles {
    display: flex;
    gap: 6px;
  }
  .chip {
    font: inherit;
    font-size: 12.5px;
    padding: 5px 11px;
    border-radius: 999px;
    border: 1px solid var(--line-2);
    background: var(--surface);
    color: var(--ink-2);
    cursor: pointer;
  }
  .chip[aria-pressed="true"] {
    background: var(--ink);
    color: var(--on-ink);
    border-color: var(--ink);
  }
  .legend {
    display: flex;
    gap: 12px;
    font-size: 11.5px;
    color: var(--muted);
  }
  .legend span {
    display: inline-flex;
    gap: 5px;
    align-items: center;
  }
  .legend i {
    width: 12px;
    height: 3px;
    border-radius: 2px;
  }
  .legend .noun {
    background: var(--pos-noun);
  }
  .legend .verb {
    background: var(--pos-verb);
  }
  .legend .adj {
    background: var(--pos-adj);
  }
  .legend .particle {
    background: var(--pos-particle);
  }
  .tokens {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 2px;
    align-items: flex-end;
  }
  .pop {
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    box-shadow: var(--shadow);
  }
  .pop p {
    margin: 0;
    font-size: 14px;
  }
  .pop-head {
    display: flex;
    gap: 10px;
    align-items: baseline;
  }
  .pop-head b {
    font-size: 20px;
  }
  .pop-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 4px;
  }
  .transl,
  .pop p {
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .muted {
    color: var(--muted);
    font-size: 12.5px;
  }
  .hanviet {
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.06em;
    color: var(--amber-ink);
  }
  .src {
    font-size: 10px;
    font-weight: 700;
    color: var(--amber-ink);
  }
  .transl {
    margin: 0;
    font-size: 16px;
  }
  .gram {
    margin: 0;
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 6px 14px;
  }
  .gram dd {
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .gram dt {
    font-weight: 700;
  }
  .gram dd {
    margin: 0;
  }
  .run {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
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
</style>
