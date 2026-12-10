<script lang="ts">
  import { t, formatNumber } from "$lib/i18n/index.svelte";
  // The one notice that says why the Dictionary shows no AI explanation, with the action that
  // fixes it (SPEC-045 AC-045-36..41, 45). Hidden blocks are not rendered by their owners.
  import { onDestroy, onMount } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import Icon from "$lib/icons/Icon.svelte";
  import { explainer, hideReason, noticeSlot, setExplainer, type ExplainReason } from "$lib/explainer.svelte";
  import { EVENT_PROGRESS, blockReasonText, errorMessage, modelsApi, type ProgressEvent } from "$lib/models";

  let {
    scope = "sentence",
  }: {
    /** Where it sits: only the wording of "no model at all" differs. */
    scope?: "word" | "sentence";
  } = $props();

  const id = Symbol("explainer-notice");
  const support = $derived(explainer.support);
  const reason = $derived<ExplainReason | null>(
    support && !support.available ? (support.reason ?? "no_model") : null,
  );
  // Hiding is stored per reason; a new reason shows the notice again (AC-045-41).
  const wants = $derived(reason !== null && !(reason === "translate_only" && explainer.hidden === reason));
  const mine = $derived(noticeSlot.holder === id);
  let percent = $state<number | null>(null);
  let failure = $state<string | null>(null);
  let unlisten: UnlistenFn | null = null;

  $effect(() => {
    if (wants) noticeSlot.claim(id);
    else noticeSlot.release(id);
  });

  onMount(async () => {
    unlisten = await listen<ProgressEvent>(EVENT_PROGRESS, ({ payload }) => {
      if (payload.id !== support?.suggest?.id || payload.total_bytes <= 0) return;
      percent = Math.min(100, Math.round((payload.downloaded_bytes / payload.total_bytes) * 100));
    });
  });

  onDestroy(() => {
    unlisten?.();
    noticeSlot.release(id);
  });

  const gb = (bytes: number) =>
    formatNumber(bytes / 1e9, { minimumFractionDigits: 1, maximumFractionDigits: 1 });

  async function download(model: string) {
    failure = null;
    percent = 0;
    try {
      await modelsApi.download(model);
    } catch (e) {
      percent = null;
      failure = errorMessage(e);
    }
  }

  async function turnOn() {
    failure = null;
    try {
      await setExplainer("auto");
    } catch (e) {
      failure = errorMessage(e);
    }
  }

  function hide() {
    if (!reason) return;
    hideReason(reason);
  }
</script>

{#if wants && mine && support && reason}
  <div class="notice" role="status" aria-live="polite" data-testid="explainer-notice" data-reason={reason}>
    <Icon name="info" size={14} />
    <div class="text">
      {#if reason === "translate_only"}
        <span>
          {t("dict.explainer.translate_only", {
            model: support.translate_name ?? support.translate_model ?? "",
          })}
        </span>
        {#if support.suggest && percent !== null}
          <span data-testid="explainer-progress">
            {t("dict.explainer.downloading", { model: support.suggest.name, percent })}
          </span>
        {:else if support.suggest}
          {@const s = support.suggest}
          <button class="btn" type="button" data-testid="explainer-download" onclick={() => download(s.id)}>
            {t("dict.explainer.download", { model: s.name, size: gb(s.size_bytes) })}
          </button>
        {/if}
        <a class="link" href="/models?role=explain">{t("dict.explainer.choose")}</a>
      {:else if reason === "disabled"}
        <span>{t("dict.explainer.disabled")}</span>
        <button class="btn" type="button" data-testid="explainer-enable" onclick={turnOn}>
          {t("dict.explainer.enable")}
        </button>
      {:else if reason === "blocked"}
        <span>
          {t("dict.explainer.blocked", {
            model: support.model_name ?? support.model ?? "",
            why: (support.blocked_reasons ?? []).map(blockReasonText).join("; "),
          })}
        </span>
        <a class="link" href="/models?role=explain">{t("dict.explainer.choose")}</a>
      {:else}
        <span>
          {t("dict.download_an_ai_model_in")}
          <a class="link" href="/models?filter=translate">{t("app_shell.library")}</a>
          {scope === "word" ? t("dict.to_see_the_explanation_in") : t("dict.to_see_the_translation_and")}
        </span>
      {/if}
      {#if failure}<span class="err">{failure}</span>{/if}
    </div>
    {#if reason === "translate_only"}
      <button
        class="close"
        type="button"
        aria-label={t("dict.explainer.hide")}
        data-testid="explainer-hide"
        onclick={hide}
      >
        <Icon name="close" size={14} />
      </button>
    {/if}
  </div>
{/if}

<style>
  .notice {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    margin: 0;
    padding: 10px 12px;
    font-size: 13px;
    color: var(--ink-2);
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 10px;
    min-width: 0;
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    gap: 6px 12px;
    align-items: center;
    overflow-wrap: anywhere;
  }
  .btn,
  .close {
    min-height: 32px;
    min-width: 32px;
  }
  .close {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
    border-radius: 8px;
  }
  .link {
    color: var(--amber-ink);
    display: inline-flex;
    align-items: center;
    min-height: 32px;
  }
  .err {
    color: var(--amber-ink);
    flex-basis: 100%;
  }
</style>
