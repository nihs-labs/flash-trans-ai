<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Floating result window `result-float` (SPEC-005 AC-09..12, AC-16, AC-22..25, AC-29..35).
  import { onDestroy, onMount } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { COPIED_MS, createCopyFeedback, FAILED_MS } from "$lib/copy-feedback.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import AiNotice from "$lib/components/AiNotice.svelte";
  import { busy } from "$lib/busy.svelte";
  import { bindUserColors } from "$lib/design/user-colors";
  import { getAppInfo, type OsName } from "$lib/api";
  import { holdControl, keptNote, pipeline, pipelineApi } from "$lib/pipeline.svelte";
  import { runFeedbackStore } from "$lib/run-feedback.svelte";
  import { errorKey } from "$lib/errors";
  import { settings } from "$lib/settings.svelte";
  import { formatAccelerator } from "$lib/shortcut-format";
  import { bindTooltipOwner } from "$lib/tooltip/owner";

  const overlay = $derived(settings.value?.overlay);
  const fontScale = $derived((overlay?.font_scale ?? 100) / 100);
  const opacity = $derived((overlay?.background_opacity ?? 85) / 100);
  const showOriginal = $derived(overlay?.float_show_original ?? false);
  const r = $derived(pipeline.result);

  /** Rust tells this window how a copy by shortcut / tray went (AC-005-29/30). */
  const FEEDBACK_EVENT = "copy://feedback";
  const OUTCOME_TEXT: Record<string, string> = {
    get copied_source() {
      return t("float.copied_the_original_text");
    },
    get copied_translation() {
      return t("float.copied_the_translation");
    },
    get nothing_source() {
      return t("float.no_original_text_to_copy");
    },
    get nothing_translation() {
      return t("float.no_translation_to_copy_yet");
    },
    get not_done() {
      return t("float.the_translation_isn_t_finished");
    },
    get failed() {
      return t("toolbar.couldn_t_copy");
    },
    /** SPEC-040 AC-040-32: `copy_translation` while reading text only. */
    get ocr_only() {
      return t("toast.ocr_only_copy");
    },
  };

  const srcFb = createCopyFeedback();
  const trFb = createCopyFeedback();
  let message = $state<string | null>(null);
  let messageTimer: ReturnType<typeof setTimeout> | null = null;
  let unlistenFeedback: UnlistenFn | null = null;
  let unlistenShown: UnlistenFn | null = null;

  /** One status line at the top bar (the floating window has no toast, AC-025-15). */
  function flash(text: string, ms: number) {
    message = text;
    if (messageTimer) clearTimeout(messageTimer);
    messageTimer = setTimeout(() => {
      message = null;
      messageTimer = null;
    }, ms);
  }

  async function copy(kind: "source" | "translation") {
    if (!r) return;
    const ok = await (kind === "source" ? srcFb : trFb).copy(kind === "source" ? r.original : r.translation);
    if (ok) flash(OUTCOME_TEXT[kind === "source" ? "copied_source" : "copied_translation"], COPIED_MS);
    else flash(t("toolbar.couldn_t_copy"), FAILED_MS);
  }

  /** SPEC-040: the result is the original text (or no result yet and the mode is on). */
  const ocrOnly = $derived(r?.ocrOnly ?? !!settings.value?.translate?.ocr_only);
  const canCopyTranslation = $derived(!!r && !r.ocrOnly && !r.streaming && !!r.translation);
  const translationTitle = $derived(
    ocrOnly
      ? t("toast.ocr_only_copy")
      : r?.streaming
        ? t("result_card.translating")
        : t("result_card.copy_translation"),
  );

  // SPEC-036: "Đang đọc chữ…" / "Đang dịch…" once the work took 300 ms, until the
  // first chunk arrives (the caret takes over). A copy message wins (AC-036-43).
  const working = $derived(pipeline.state.status === "ocr" || pipeline.state.status === "translating");
  const busyLabel = $derived(
    pipeline.state.status === "ocr" ? t("status_pill.reading_text") : t("result_card.translating"),
  );
  // SPEC-036 §4.4b: errors of the loop, no-text, waiting. Never `state.message` (technical text).
  const phase = $derived(runFeedbackStore.phase);
  const errKey = $derived(runFeedbackStore.reason ? errorKey(runFeedbackStore.reason) : null);
  const errorText = $derived(errKey ? t(errKey) : t("run.error_generic"));
  const showErrorStatus = $derived(phase === "error" && !!r && message === null);
  const showBusy = $derived(working && busy.phase === "processing" && message === null && !showErrorStatus);
  const note = $derived(r ? keptNote(r) : null);

  // SPEC-039: freeze / resume button (AC-039-60).
  let os = $state<OsName>("macos");
  let osKnown = $state(false);
  const showPermissionHint = $derived(osKnown && os === "macos");
  const holdKeys = $derived.by(() => {
    const a = settings.value?.shortcuts?.hold_translation;
    return a ? formatAccelerator(a, os).join(os === "macos" ? "" : "+") : "";
  });
  const hold = $derived(holdControl(pipeline.state.status, pipeline.state.running, !!r, holdKeys));

  // SPEC-039 §4.2: the body scrolls (wheel, keys), says when more text is below, keeps
  // the reader's place while a translation streams, and starts at the top for a new job.
  /** Closer to the bottom than this counts as "at the bottom" (AC-039-27). */
  const BOTTOM_SLACK = 4;
  let body = $state<HTMLElement | null>(null);
  let moreBelow = $state(false);
  /** The reader is at the bottom: new text scrolls into view (AC-039-27); false once they scroll up (AC-039-15). */
  let stick = true;
  let lastJob: number | null = null;

  function measureBody() {
    if (!body) return;
    moreBelow = body.scrollTop + body.clientHeight < body.scrollHeight - 1;
  }
  function onBodyScroll() {
    if (!body) return;
    stick = body.scrollHeight - body.scrollTop - body.clientHeight <= BOTTOM_SLACK;
    measureBody();
  }
  $effect(() => {
    // Re-run on every change of what the body shows.
    void [r?.jobId, r?.translation, r?.original, r?.streaming, r?.error, showOriginal, fontScale];
    if (!body) return;
    if ((r?.jobId ?? null) !== lastJob) {
      lastJob = r?.jobId ?? null;
      body.scrollTop = 0; // AC-039-16
      stick = true;
    } else if (stick) {
      body.scrollTop = body.scrollHeight;
    }
    measureBody();
  });
  $effect(() => {
    const el = body;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => {
      if (stick) el.scrollTop = el.scrollHeight;
      measureBody();
    });
    ro.observe(el);
    return () => ro.disconnect();
  });

  $effect(() => bindUserColors(document.documentElement, settings.value));

  $effect(() => {
    pipeline.setKeepMs(settings.value?.realtime.keep_result_ms ?? 1500);
  });

  // While it is not the key window the native tooltip / hover do not work: drawn by us
  // (SPEC-001 AC-001-89, 95). Rust sends nothing while the window is key.
  onMount(() => bindTooltipOwner());
  onMount(() => {
    document.body.classList.add("transparent");
    void Promise.resolve(getAppInfo())
      .then((i) => {
        os = i.os;
        osKnown = true;
      })
      .catch(() => {});
    settings.start().catch(() => {});
    pipeline.connect().catch(() => {});
    // shown again (mode switch, cancelled selector): show the current result.
    const refresh = () => {
      if (document.visibilityState !== "hidden") void pipeline.restore();
    };
    document.addEventListener("visibilitychange", refresh);
    window.addEventListener("focus", refresh);
    removeRefresh = () => {
      document.removeEventListener("visibilitychange", refresh);
      window.removeEventListener("focus", refresh);
    };
    // Rust `show()` on an existing window: no dependence on visibilitychange.
    listen("float://shown", () => void pipeline.restore())
      .then((u) => (unlistenShown = u))
      .catch(() => {});
    listen<{ outcome: string }>(FEEDBACK_EVENT, ({ payload }) => {
      const text = OUTCOME_TEXT[payload.outcome];
      if (!text) return;
      if (payload.outcome === "copied_source") srcFb.show("copied", COPIED_MS);
      if (payload.outcome === "copied_translation") trFb.show("copied", COPIED_MS);
      flash(text, payload.outcome === "failed" ? FAILED_MS : COPIED_MS);
    })
      .then((u) => (unlistenFeedback = u))
      .catch(() => {});
  });
  let removeRefresh: (() => void) | null = null;
  onDestroy(() => {
    removeRefresh?.();
    pipeline.disconnect();
    unlistenFeedback?.();
    unlistenShown?.();
    srcFb.dispose();
    trFb.dispose();
    if (messageTimer) clearTimeout(messageTimer);
  });
</script>

<div
  class="float"
  style:--fs={fontScale}
  style:--bg-alpha={`${Math.round(opacity * 100)}%`}
  data-testid="float"
>
  <div class="bar" data-tauri-drag-region>
    <span class="grip" data-tauri-drag-region="deep"><Icon name="grip" size={14} /></span>
    <div class="mid">
      <div
        class="aibox"
        class:hidden={message !== null || showBusy || showErrorStatus || (!ocrOnly && !!r?.kept.all)}
      >
        {#if ocrOnly}
          <!-- SPEC-040 AC-040-21: the chip takes the place of the AI label. -->
          <span class="chip" data-testid="float-ocr-only">{t("tray.ocr_only")}</span>
        {:else}
          <AiNotice compact />
        {/if}
      </div>
      {#if message !== null}
        <p class="status" role="status" data-testid="float-status">{message}</p>
      {:else if showErrorStatus}
        <p class="status err" role="alert" data-testid="float-error-status">{errorText}</p>
      {:else if showBusy}
        <p class="status busy" role="status" data-testid="float-busy">
          <span class="spin"><Icon name="spinner" size={12} stroke={2} /></span>{busyLabel}
        </p>
      {/if}
    </div>
    <button
      class="icon"
      data-testid="float-copy-source"
      aria-label={srcFb.phase === "copied" ? t("result_card.copied") : t("result_card.copy_original_text")}
      title={t("result_card.copy_original_text")}
      disabled={!r}
      onclick={() => copy("source")}
    >
      <Icon name={srcFb.phase === "copied" ? "check" : "copy"} size={14} />
    </button>
    <button
      class="icon"
      data-testid="float-copy-translation"
      aria-label={trFb.phase === "copied" ? t("result_card.copied") : t("result_card.copy_translation")}
      title={translationTitle}
      disabled={!canCopyTranslation}
      onclick={() => copy("translation")}
    >
      <Icon name={trFb.phase === "copied" ? "check" : "copy"} size={14} />
    </button>
    <button
      class="icon"
      class:on={hold.held}
      data-testid="float-hold"
      aria-label={hold.label}
      aria-pressed={hold.held}
      title={hold.title}
      disabled={hold.disabled}
      onclick={() => void pipeline.toggleHold()}
    >
      <Icon name="snowflake" size={14} />
    </button>
    <button
      class="icon"
      aria-label={t("float.hide_the_floating_window")}
      onclick={() => pipelineApi.hideFloat()}
    >
      <Icon name="minus" size={14} />
    </button>
    <button
      class="icon"
      aria-label={t("float.close_the_floating_window")}
      onclick={() => pipelineApi.hideFloat()}
    >
      <Icon name="close" size={14} />
    </button>
  </div>
  <!-- A scrollable region must be reachable by keyboard (SPEC-039 AC-039-11, 12). -->
  <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
  <div
    class="body"
    class:fading={r?.fading}
    bind:this={body}
    tabindex="0"
    role="region"
    aria-label={t("float.translation_region")}
    data-testid="float-body"
    data-more-below={moreBelow ? "true" : undefined}
    onscroll={onBodyScroll}
  >
    {#if r?.ocrOnly}
      <p class="tr" lang={r.source ?? undefined} data-testid="float-original">{r.original}</p>
    {:else if r}
      {#if showOriginal}
        <p class="orig" lang={r.source ?? undefined} data-testid="float-original">{r.original}</p>
      {/if}
      {#if pipeline.modelState === "loading" && r.streaming && !r.translation}
        <p class="tr" role="status" data-testid="float-model-loading">
          {t("result_card.loading_the_translation_model")}
        </p>
      {:else}
        <p class="tr" lang={r.target} data-testid="float-translation">
          {r.translation}{#if r.streaming}<span class="caret" data-testid="float-caret"></span>{/if}
        </p>
      {/if}
      {#if note}
        <p class="note" data-testid="float-note" title={note}>
          <Icon name="info" size={12} /><span>{note}</span>
        </p>
      {/if}
      {#if r.suspicious}
        <p class="warn"><Icon name="alert" size={12} />{t("result_card.the_translation_may_be_wrong")}</p>
      {/if}
      {#if r.error}
        <p class="warn err" data-testid="float-job-error">
          <Icon name="alert" size={12} />{t("float.couldn_t_translate")}
        </p>
      {/if}
    {:else if phase === "waiting" || phase === "slow"}
      <p class="line" role="status" data-testid="float-waiting">
        <span class="spin"><Icon name="spinner" size={12} stroke={2} /></span>{phase === "slow"
          ? t("run.slow", { label: t("float.waiting") })
          : t("float.waiting")}
      </p>
    {:else if phase === "no_text"}
      <p class="line" role="status" data-testid="float-no-text">{t("float.no_text")}</p>
      {#if showPermissionHint}
        <p class="hint" data-testid="float-permission-hint">{t("float.permission_hint")}</p>
        <button
          type="button"
          class="perm"
          data-testid="float-open-permission"
          onclick={() => void Promise.resolve(pipelineApi.openPermissionSettings()).catch(() => {})}
        >
          {t("float.open_permission_settings")}
        </button>
      {/if}
    {:else if phase === "error"}
      <p class="line err" role="alert" data-testid="float-error">
        <Icon name="alert" size={12} />{errorText}
      </p>
    {:else}
      <p class="idle">
        {ocrOnly ? t("float.text_will_appear_here") : t("float.the_translation_will_appear_here")}
      </p>
    {/if}
    {#if moreBelow}<div class="fade" data-testid="float-more" aria-hidden="true"></div>{/if}
  </div>
</div>

<style>
  :global(body.transparent) {
    background: transparent;
  }
  .float {
    position: fixed;
    inset: 0;
    display: flex;
    flex-direction: column;
    border-radius: 12px;
    overflow: hidden;
    background: color-mix(in srgb, var(--overlay-bg) var(--bg-alpha), transparent);
    color: var(--overlay-fg);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 6px;
    cursor: grab;
    user-select: none;
  }
  .bar {
    flex-wrap: nowrap;
    min-width: 0;
  }
  .mid {
    flex: 1;
    min-width: 0;
    display: grid;
  }
  .mid > * {
    grid-area: 1 / 1;
    min-width: 0;
  }
  .aibox {
    overflow: hidden;
  }
  .aibox.hidden {
    visibility: hidden;
  }
  .chip {
    display: inline-block;
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    white-space: nowrap;
    background: var(--teal-soft);
    color: var(--teal-ink);
  }
  .tr:lang(ja) {
    font-family: var(--font-jp);
  }
  .status {
    margin: 0;
    align-self: center;
    padding: 2px 8px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    background: var(--teal-soft);
    color: var(--teal-ink);
  }
  .status.busy {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .spin {
    display: inline-flex;
    flex: none;
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .note {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    margin-top: 4px;
    font-size: 11px;
    opacity: 0.8;
  }
  .note span {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .grip {
    display: flex;
    opacity: 0.7;
  }
  .icon {
    background: none;
    border: 0;
    color: inherit;
    opacity: 0.75;
    padding: 3px;
    border-radius: 6px;
    cursor: pointer;
    display: flex;
    flex: none;
    align-items: center;
    justify-content: center;
    min-width: 24px;
    min-height: 24px;
  }
  .icon:disabled {
    opacity: 0.35;
    cursor: default;
  }
  .icon:hover:not(:disabled),
  .icon:global([data-hover]):not(:disabled) {
    opacity: 1;
    background: color-mix(in srgb, var(--overlay-fg) 15%, transparent);
  }
  .icon.on {
    opacity: 1;
    background: color-mix(in srgb, var(--overlay-fg) 22%, transparent);
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow-x: hidden;
    overflow-y: auto;
    padding: 2px 14px 10px;
    transition: opacity 0.4s;
  }
  .body:focus-visible {
    outline: 2px solid var(--frame-color, currentColor);
    outline-offset: -2px;
  }
  /* A 16 px fade at the bottom of the visible part while more text is below
     (AC-039-13). Sticky with a negative margin: it adds nothing to the height. */
  .fade {
    position: sticky;
    bottom: 0;
    height: 16px;
    margin-top: -16px;
    pointer-events: none;
    background: linear-gradient(
      to bottom,
      transparent,
      color-mix(in srgb, var(--overlay-bg) var(--bg-alpha), transparent)
    );
  }
  .fading {
    opacity: 0.4;
  }
  p {
    margin: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .orig {
    font-size: calc(12px * var(--fs));
    opacity: 0.75;
    margin-bottom: 2px;
  }
  .orig:lang(ja) {
    font-family: var(--font-jp);
  }
  .tr {
    font-size: calc(18px * var(--fs));
    font-weight: 600;
    line-height: 1.4;
    white-space: pre-wrap;
  }
  .idle {
    opacity: 0.6;
    font-size: 13px;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 13px;
  }
  .hint {
    margin-top: 4px;
    font-size: 11px;
    opacity: 0.8;
  }
  .perm {
    margin-top: 6px;
    min-width: 24px;
    min-height: 24px;
    padding: 2px 10px;
    border-radius: 6px;
    border: 1px solid color-mix(in srgb, var(--overlay-fg) 40%, transparent);
    background: none;
    color: inherit;
    font-size: 11px;
    cursor: pointer;
  }
  .perm:hover,
  .perm:global([data-hover]) {
    background: color-mix(in srgb, var(--overlay-fg) 15%, transparent);
  }
  .err {
    color: var(--rose);
  }
  .status.err {
    background: color-mix(in srgb, var(--rose) 18%, transparent);
  }
  .warn {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 11px;
    color: var(--amber);
    margin-top: 4px;
  }
  .caret {
    display: inline-block;
    width: 2px;
    height: 1em;
    margin-left: 2px;
    background: var(--amber);
    vertical-align: text-bottom;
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
    .spin {
      animation: none;
    }
    .body {
      transition: none;
    }
  }
</style>
