<!-- Control bar attached to the region (SPEC-001 AC-001-52..60). Window: `region-toolbar`. -->
<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { onDestroy, onMount } from "svelte";
  import { COPIED_MS, createCopyFeedback, FAILED_MS } from "$lib/copy-feedback.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import { getAppInfo, type OsName } from "$lib/api";
  import { holdControl, pipeline, pipelineApi } from "$lib/pipeline.svelte";
  import { regionApi, toolbarApi } from "$lib/region-api";
  import { mainButton } from "$lib/run-button";
  import { runFeedbackStore } from "$lib/run-feedback.svelte";
  import { bindUserColors } from "$lib/design/user-colors";
  import { settings } from "$lib/settings.svelte";
  import { formatAccelerator } from "$lib/shortcut-format";
  import { bindTooltipOwner } from "$lib/tooltip/owner";

  let os = $state<OsName>("macos");

  // ▶ for idle / paused / error, ⏸ while the loop is running (AC-001-52) or frozen (AC-039-53);
  // a spinner while starting / waiting for the first result, a badge for "no text" / error
  // (SPEC-036 §4.4a).
  const main_ = $derived(mainButton(runFeedbackStore, pipeline.state.status, pipeline.state.running));

  /** "⌘⇧T" on macOS, "Ctrl+Shift+T" elsewhere (AC-001-15 format). */
  function keysText(accelerator: string | undefined): string {
    if (!accelerator) return "";
    return formatAccelerator(accelerator, os).join(os === "macos" ? "" : "+");
  }
  const toggleKeys = $derived(keysText(settings.value?.shortcuts.toggle_translate));
  const withKeys = (label: string, keys: string) => (keys ? `${label} (${keys})` : label);
  const mainTitle = $derived(withKeys(main_.label, toggleKeys));
  // Freeze / resume (SPEC-039 AC-039-50..52).
  const hold = $derived(
    holdControl(
      pipeline.state.status,
      pipeline.state.running,
      !!pipeline.result,
      keysText(settings.value?.shortcuts?.hold_translation),
    ),
  );

  async function main() {
    if (main_.action === "ignore") return; // a start is under way (AC-036-82)
    if (main_.action === "pause") {
      void Promise.resolve(pipelineApi.pause()).catch(() => {});
      return;
    }
    // Spinner at once (AC-036-81); Rust routes a refused start to the main window (AC-001-54/55).
    runFeedbackStore.handle.click();
    try {
      const res = await toolbarApi.start();
      runFeedbackStore.handle.startResult(res?.started !== false);
    } catch {
      runFeedbackStore.handle.startResult(false);
    }
  }

  // The bar may be hidden when "no text" / an error shows up: Rust brings it back for 5 s
  // unless AC-001-49 says no bar (AC-036-96). Once per entry into the phase.
  let lastNotice: string | null = null;
  $effect(() => {
    const n = main_.notice;
    if (n && n !== lastNotice) void Promise.resolve(toolbarApi.attention(5000)).catch(() => {});
    lastNotice = n;
  });
  // Copy buttons (AC-001-70..74): same rules as the result card, feedback on the button.
  const r = $derived(pipeline.result);
  const srcFb = createCopyFeedback();
  const trFb = createCopyFeedback();
  const srcKeys = $derived(keysText(settings.value?.shortcuts.copy_source));
  const trKeys = $derived(keysText(settings.value?.shortcuts.copy_translation));
  const trLang = $derived((r?.target ?? settings.value?.translate?.target ?? "vi").toUpperCase());
  const canCopySource = $derived(!!r && !!r.original);
  const canCopyTranslation = $derived(!!r && !r.ocrOnly && !r.streaming && !!r.translation);
  const srcTitle = $derived(
    srcFb.phase === "copied"
      ? t("result_card.copied")
      : srcFb.phase === "failed"
        ? t("toolbar.couldn_t_copy")
        : canCopySource
          ? withKeys(t("result_card.copy_original_text"), srcKeys)
          : t("result_card.no_translation_yet"),
  );
  const trTitle = $derived(
    trFb.phase === "copied"
      ? t("result_card.copied")
      : trFb.phase === "failed"
        ? t("toolbar.couldn_t_copy")
        : canCopyTranslation
          ? withKeys(t("result_card.copy_translation"), trKeys)
          : r?.ocrOnly
            ? t("toast.ocr_only_copy") // SPEC-040 AC-040-30
            : r?.streaming
              ? t("result_card.translating")
              : t("result_card.no_translation_yet"),
  );
  const labelOf = (phase: string, idle: string) =>
    phase === "copied" ? t("result_card.copied") : phase === "failed" ? t("toolbar.couldn_t_copy") : idle;
  const iconOf = (phase: string) => (phase === "copied" ? "check" : phase === "failed" ? "alert" : "copy");

  async function copy(kind: "source" | "translation") {
    if (!r) return;
    const fb = kind === "source" ? srcFb : trFb;
    const ok = await fb.copy(kind === "source" ? r.original : r.translation);
    // Keep the bar up until the feedback ends (AC-001-74).
    void Promise.resolve(toolbarApi.copyFeedback(ok ? COPIED_MS : FAILED_MS)).catch(() => {});
  }
  onDestroy(() => {
    srcFb.dispose();
    trFb.dispose();
  });

  const edit = () => void Promise.resolve(regionApi.edit()).catch(() => {});
  const dismiss = () => void Promise.resolve(toolbarApi.dismiss()).catch(() => {});

  $effect(() => bindUserColors(document.documentElement, settings.value));

  // The bar is never the key window: tooltip and hover are drawn by us (SPEC-001 AC-001-75..98).
  onMount(() => bindTooltipOwner());
  onMount(() => {
    document.body.classList.add("transparent");
    void Promise.resolve(settings.start()).catch(() => {});
    void Promise.resolve(pipeline.connect()).catch(() => {});
    void Promise.resolve(getAppInfo())
      .then((i) => (os = i.os))
      .catch(() => {});
  });
</script>

<div class="bar" role="toolbar" aria-label={t("toolbar.region_controls")} data-testid="region-toolbar">
  <button
    type="button"
    class="btn primary"
    data-testid="toolbar-main"
    data-state={main_.state}
    data-phase={runFeedbackStore.phase}
    data-busy={main_.busy ?? undefined}
    aria-busy={main_.busy ? "true" : undefined}
    aria-label={mainTitle}
    title={mainTitle}
    onclick={main}
  >
    {#if main_.icon === "spinner"}
      <span class="spin"><Icon name="spinner" size={16} stroke={2} /></span>
    {:else}
      <Icon name={main_.icon} size={16} stroke={2} />
    {/if}
    {#if main_.notice}
      <span class="notice" data-testid="toolbar-notice" data-notice={main_.notice} aria-hidden="true"></span>
    {/if}
  </button>
  <button
    type="button"
    class="btn"
    class:on={hold.held}
    data-testid="toolbar-hold"
    aria-label={hold.label}
    aria-pressed={hold.held}
    title={hold.title}
    disabled={hold.disabled}
    onclick={() => void pipeline.toggleHold()}
  >
    <Icon name="snowflake" size={16} stroke={2} />
  </button>
  <button
    type="button"
    class="btn"
    data-testid="toolbar-copy-source"
    data-phase={srcFb.phase}
    aria-label={labelOf(srcFb.phase, t("result_card.copy_original_text"))}
    title={srcTitle}
    disabled={!canCopySource}
    onclick={() => copy("source")}
  >
    <Icon name={iconOf(srcFb.phase)} size={16} stroke={2} />
  </button>
  <button
    type="button"
    class="btn"
    data-testid="toolbar-copy-translation"
    data-phase={trFb.phase}
    aria-label={labelOf(trFb.phase, t("result_card.copy_translation"))}
    title={trTitle}
    disabled={!canCopyTranslation}
    onclick={() => copy("translation")}
  >
    <Icon name={iconOf(trFb.phase)} size={16} stroke={2} />
    <span class="lang" aria-hidden="true">{trLang}</span>
  </button>
  <button
    type="button"
    class="btn"
    data-testid="toolbar-edit"
    aria-label={t("home.adjust_region")}
    title={t("home.adjust_region")}
    onclick={edit}
  >
    <Icon name="edit" size={16} stroke={2} />
  </button>
  <button
    type="button"
    class="btn"
    data-testid="toolbar-dismiss"
    aria-label={t("toolbar.hide_the_control_bar")}
    title={t("toolbar.hide_the_control_bar")}
    onclick={dismiss}
  >
    <Icon name="close" size={16} stroke={2} />
  </button>
</div>

<style>
  .bar {
    box-sizing: border-box;
    display: flex;
    align-items: center;
    gap: 4px;
    width: 100vw;
    height: 100vh;
    padding: 4px 6px;
    background: var(--paper);
    color: var(--ink);
    border: 1px solid var(--frame-color);
    border-radius: 10px;
    box-shadow: 0 2px 8px color-mix(in srgb, var(--ink) 25%, transparent);
    user-select: none;
  }
  .btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    min-width: 24px;
    min-height: 24px;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: inherit;
    cursor: pointer;
  }
  .btn {
    position: relative;
  }
  .btn:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .lang {
    position: absolute;
    right: 1px;
    bottom: 1px;
    font-size: 8px;
    font-weight: 700;
    line-height: 1;
    letter-spacing: 0.02em;
    pointer-events: none;
  }
  .btn {
    /* The global `.btn` of app.css (transition, gap) must not leak into this bar:
       its 150 ms background fade blended the main button into grey. */
    transition: none;
  }
  /* `[data-hover]`: the page marks the button under the pointer itself, because a window that
     is not key gets no `:hover` (SPEC-001 AC-001-95). */
  .btn:hover:not(:disabled),
  .btn:global([data-hover]):not(:disabled) {
    background: color-mix(in srgb, var(--ink) 10%, transparent);
  }
  .btn:focus-visible {
    outline: 2px solid var(--frame-color);
    outline-offset: 1px;
  }
  /* State colors come after the generic hover and carry the same specificity, so a
     hovered ▶/⏸ keeps `--frame-color` and a pressed Đóng băng keeps its tint
     (AC-001-60, AC-039-51). */
  .btn.on {
    background: color-mix(in srgb, var(--frame-color) 28%, transparent);
  }
  .btn.on:hover:not(:disabled),
  .btn.on:global([data-hover]):not(:disabled) {
    background: color-mix(in srgb, var(--frame-color) 40%, transparent);
  }
  .btn.primary {
    background: var(--frame-color);
    color: var(--frame-halo);
  }
  .btn.primary:hover:not(:disabled),
  .btn.primary:global([data-hover]):not(:disabled) {
    background: color-mix(in srgb, var(--frame-color) 85%, var(--ink));
    filter: none; /* app.css brightens `.btn.primary:hover` */
  }
  /* SPEC-036 §4.4: spinner (900 ms like the floating window) and the 8 px badge inside the button. */
  .spin {
    display: inline-flex;
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .notice {
    position: absolute;
    top: 2px;
    right: 2px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    box-shadow: 0 0 0 1px var(--paper);
    pointer-events: none;
  }
  .notice[data-notice="no_text"] {
    background: var(--amber);
  }
  .notice[data-notice="error"] {
    background: var(--rose);
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none;
    }
  }
</style>
