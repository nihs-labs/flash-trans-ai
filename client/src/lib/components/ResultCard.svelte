<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // AC-005-01, 02, 05, 07, 08, 16: the result of the latest translation.
  import Icon from "$lib/icons/Icon.svelte";
  import AiNotice from "./AiNotice.svelte";
  import StableLabel from "./StableLabel.svelte";
  import { formatMs, keptCountNote, keptNote, type Result } from "$lib/pipeline.svelte";
  import { onDestroy } from "svelte";
  import { copyFailedMessage } from "$lib/clipboard";
  import { createCopyFeedback } from "$lib/copy-feedback.svelte";
  import { toast } from "$lib/toast.svelte";

  let {
    result,
    onretranslate,
    onanalyze,
    loadingModel = false,
  }: {
    result: Result;
    /** The model is being (re)loaded: say so instead of showing an empty translation (AC-021-21). */
    loadingModel?: boolean;
    onretranslate?: () => void;
    /** Opens the dictionary's sentence analysis (SPEC-014 AC-014-23); Japanese sources only. */
    onanalyze?: (text: string) => void;
  } = $props();

  const fail = () => toast.error(copyFailedMessage(), { key: "copy-failed" });
  const srcFb = createCopyFeedback(fail);
  const trFb = createCopyFeedback(fail);
  onDestroy(() => {
    srcFb.dispose();
    trFb.dispose();
  });
  const ocrOnly = $derived(result.ocrOnly);
  const noTranslation = $derived(ocrOnly || !result.translation || result.streaming);

  // SPEC-036: a result that needed no translation shows the language only ("VI").
  const pair = $derived(
    ocrOnly
      ? `${t("tray.ocr_only")} · ${(result.source ?? "?").toUpperCase()}` // SPEC-040 AC-040-20
      : result.kept.all
        ? result.target.toUpperCase()
        : `${(result.source ?? "?").toUpperCase()} → ${result.target.toUpperCase()}`,
  );
  const note = $derived(keptNote(result) ?? keptCountNote(result) ?? result.note);
  // Lines are drawn one by one only for a partly kept result (AC-036-18).
  const lines = $derived(
    !result.streaming && !result.kept.all && result.kept.count > 0 ? result.segments : [],
  );
</script>

<section class="card result" class:fading={result.fading} data-testid="result-card">
  <header>
    <span class="pair" data-testid="lang-pair">{pair}</span>
    <span class="time" data-testid="result-time">{formatMs(result)}</span>
  </header>
  {#if ocrOnly}
    <!-- SPEC-040 AC-040-20: the original takes the place of the translation, nothing streams. -->
    <p class="translation ocr-text" lang={result.source ?? undefined} data-testid="original">
      {result.original}
    </p>
  {:else}
    <p class="original" lang={result.source ?? undefined} data-testid="original">
      {result.original}
    </p>
  {/if}
  {#if ocrOnly}
    <!-- no translation area -->
  {:else if loadingModel && result.streaming && !result.translation}
    <p class="translation loading" role="status" data-testid="model-loading">
      {t("result_card.loading_the_translation_model")}
    </p>
  {:else}
    <p class="translation" lang={result.target} data-testid="translation">
      {#if lines.length}{#each lines as line, i (i)}<span
            class="line"
            class:kept={line.kept}
            data-kept={line.kept ? "true" : undefined}
          >
            {line.text}
          </span>{/each}{:else}{result.translation}{/if}{#if result.streaming}<span
          class="caret"
          data-testid="caret"
        ></span>{/if}
    </p>
  {/if}
  {#if note}
    <p class="meta" data-testid="result-note"><Icon name="info" size={14} />{note}</p>
  {/if}
  {#if result.error}
    <p class="meta err" role="alert">{result.error}</p>
  {/if}
  {#if result.suspicious}
    <p class="meta warn" data-testid="suspicious">
      <Icon name="alert" size={14} />{t("result_card.the_translation_may_be_wrong")}
    </p>
  {/if}
  {#if !result.note && !result.kept.all && !ocrOnly}
    <AiNotice />
  {/if}
  <footer>
    <button
      class="btn copy"
      data-testid="copy-source"
      aria-label={srcFb.phase === "copied" ? t("result_card.copied") : t("result_card.copy_original_text")}
      onclick={() => srcFb.copy(result.original)}
    >
      <Icon name={srcFb.phase === "copied" ? "check" : "copy"} size={15} /><StableLabel
        text={srcFb.phase === "copied" ? t("result_card.copied") : t("result_card.copy_original")}
        options={[t("result_card.copy_original"), t("result_card.copied")]}
      />
    </button>
    <button
      class="btn copy"
      data-testid="copy-translation"
      aria-label={trFb.phase === "copied" ? t("result_card.copied") : t("result_card.copy_translation")}
      title={ocrOnly
        ? t("toast.ocr_only_copy")
        : result.streaming
          ? t("result_card.translating")
          : noTranslation
            ? t("result_card.no_translation_yet")
            : undefined}
      disabled={noTranslation}
      onclick={() => trFb.copy(result.translation)}
    >
      <Icon name={trFb.phase === "copied" ? "check" : "copy"} size={15} /><StableLabel
        text={trFb.phase === "copied" ? t("result_card.copied") : t("result_card.copy_translation")}
        options={[t("result_card.copy_translation"), t("result_card.copied")]}
      />
    </button>
    {#if result.suspicious || result.error}
      <button class="btn" onclick={() => onretranslate?.()}>
        <Icon name="refresh" size={15} />{t("result_card.translate_again")}
      </button>
    {/if}
    {#if onanalyze}
      <button class="btn" onclick={() => onanalyze?.(result.original)}>
        <Icon name="book" size={15} />{t("result_card.analyze")}
      </button>
    {/if}
  </footer>
</section>

<style>
  .result {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 18px 20px;
    transition: opacity 0.4s;
  }
  .fading {
    opacity: 0.45;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 12px;
    color: var(--muted);
  }
  .pair {
    font-weight: 700;
    letter-spacing: 0.04em;
    color: var(--teal-ink);
    background: var(--teal-soft);
    padding: 2px 8px;
    border-radius: 999px;
  }
  .original {
    margin: 0;
    color: var(--ink-2);
    font-size: 14px;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .original:lang(ja),
  .ocr-text:lang(ja) {
    font-family: var(--font-jp);
  }
  .translation {
    margin: 0;
    color: var(--ink);
    font-size: 19px;
    font-weight: 600;
    line-height: 1.45;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    word-break: break-word;
    min-height: 1.45em;
  }
  .line {
    display: block;
  }
  .line.kept {
    color: var(--muted);
    font-weight: 500;
  }
  .caret {
    display: inline-block;
    width: 2px;
    height: 1.1em;
    margin-left: 2px;
    vertical-align: text-bottom;
    background: var(--amber);
    animation: blink 1s steps(2) infinite;
  }
  @keyframes blink {
    50% {
      opacity: 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .caret {
      animation: none;
    }
    .result {
      transition: none;
    }
  }
  .meta {
    display: flex;
    gap: 6px;
    align-items: center;
    margin: 0;
    font-size: 12.5px;
    color: var(--muted);
  }
  .warn {
    color: var(--amber-ink);
    font-weight: 600;
  }
  .err {
    color: var(--rose-ink);
  }
  footer {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .copy {
    min-width: 24px;
    min-height: 24px;
  }
</style>
