<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Overlay window `region-overlay` (SPEC-007): click-through, covers the region,
  // draws each block's translation over the original text.
  import { onDestroy, onMount } from "svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import { bindUserColors } from "$lib/design/user-colors";
  import { aiNotice, LANG_NAMES } from "$lib/pipeline.svelte";
  import { fitBlock, overlay, overlayApi, spaceBelow, type Measure } from "$lib/overlay.svelte";
  import { getAppInfo, type OsName } from "$lib/api";
  import { settings } from "$lib/settings.svelte";
  import { formatAccelerator } from "$lib/shortcut-format";

  // `measure` chỉ để test truyền hàm đo chữ giả (AC-007-03); SvelteKit không truyền prop này.
  // eslint-disable-next-line svelte/valid-prop-names-in-kit-pages
  let { measure: measureProp }: { measure?: Measure } = $props();

  const fontScale = $derived((settings.value?.overlay.font_scale ?? 100) / 100);
  const opacity = $derived(settings.value?.overlay.background_opacity ?? 85);
  let height = $state(typeof window === "undefined" ? 0 : window.innerHeight);
  let width = $state(typeof window === "undefined" ? 0 : window.innerWidth);
  /** Narrower than this the cut chip keeps only its icon (SPEC-039 AC-039-05). */
  const NARROW_PX = 240;

  // Text width via canvas (AC-007-03); a rough estimate where canvas is missing.
  let ctx: CanvasRenderingContext2D | null = null;
  let family: string | null = null;
  const canvasMeasure: Measure = (text, px) => {
    if (!ctx && typeof document !== "undefined") {
      try {
        ctx = document.createElement("canvas").getContext("2d");
      } catch {
        ctx = null;
      }
    }
    if (!ctx) return Array.from(text).length * px * 0.6;
    family ??= getComputedStyle(document.body).fontFamily || "sans-serif";
    ctx.font = `600 ${px}px ${family}`;
    return ctx.measureText(text).width;
  };
  const measure = $derived(measureProp ?? canvasMeasure);

  // SPEC-039 AC-039-21, 25: the font size of a block is chosen once per translation
  // (the first paint of that block) and kept, so text already drawn never changes
  // size; the box only grows downward (AC-039-24). Plain maps, not reactive, keyed
  // by `job:index`; they are emptied when the job changes.
  let sizedJob: number | null = null;
  const fixedFont: Record<string, number> = {};
  const boxHeight: Record<string, number> = {};

  const laid = $derived.by(() => {
    const rects = overlay.blocks.map((b) => b.rect);
    const job = overlay.jobId;
    if (job !== sizedJob) {
      sizedJob = job;
      for (const k of Object.keys(fixedFont)) delete fixedFont[k];
      for (const k of Object.keys(boxHeight)) delete boxHeight[k];
    }
    return overlay.blocks.map((b, i) => {
      if (!b.translation) return { block: b, fit: null };
      const key = `${job}:${i}`;
      const fit = fitBlock({
        original: b.text,
        translation: b.translation,
        rect: b.rect,
        fontScale,
        below: spaceBelow(rects, i, height || b.rect.y + b.rect.height),
        measure,
        streaming: b.streaming,
        fixedFontPx: fixedFont[key],
        minHeight: boxHeight[key],
      });
      fixedFont[key] ??= fit.fontPx;
      boxHeight[key] = Math.max(boxHeight[key] ?? 0, fit.height);
      return { block: b, fit };
    });
  });

  // SPEC-039 AC-039-04, 07: some drawn block is cut → chip + one report to the core
  // per change (flags only, never text).
  const anyTruncated = $derived(laid.some((l) => l.fit?.truncated && !l.block.kept));
  let os = $state<OsName>("macos");
  const holdKeys = $derived.by(() => {
    const a = settings.value?.shortcuts?.hold_translation;
    return a ? formatAccelerator(a, os).join(os === "macos" ? "" : "+") : "";
  });
  const chipText = $derived(t("hold.truncated_chip"));
  const chipLabel = $derived(holdKeys ? `${chipText} (${holdKeys})` : chipText);
  let reportedJob: number | null = null;
  let reportedAny = false;
  $effect(() => {
    const job = overlay.jobId;
    const any = anyTruncated;
    if (job !== reportedJob) {
      reportedJob = job;
      reportedAny = false; // the core starts every job with "not cut"
    }
    if (job === null || any === reportedAny) return;
    reportedAny = any;
    void Promise.resolve(overlayApi.truncated(job, any)).catch(() => {});
  });

  $effect(() => bindUserColors(document.documentElement, settings.value));

  $effect(() => {
    overlay.setKeepMs(settings.value?.realtime.keep_result_ms ?? 1500);
  });

  const onResize = () => {
    height = window.innerHeight;
    width = window.innerWidth;
  };
  onMount(() => {
    document.body.classList.add("transparent");
    window.addEventListener("resize", onResize);
    void Promise.resolve(getAppInfo())
      .then((i) => (os = i.os))
      .catch(() => {});
    settings.start().catch(() => {});
    overlay.connect().catch(() => {});
  });
  onDestroy(() => {
    if (typeof window !== "undefined") window.removeEventListener("resize", onResize);
    overlay.disconnect();
  });
</script>

<div class="overlay" class:fading={overlay.fading} style:--bg-alpha={`${opacity}%`} data-testid="overlay">
  {#each laid as { block, fit }, i (i)}
    {#if fit && !block.kept}
      <p
        class="block"
        data-testid="overlay-block"
        style:left={`${block.rect.x}px`}
        style:top={`${block.rect.y}px`}
        style:width={`${block.rect.width}px`}
        style:height={`${fit.height}px`}
        style:font-size={`${fit.fontPx}px`}
        style:-webkit-line-clamp={fit.lines}
        style:line-clamp={fit.lines}
        data-truncated={fit.truncated ? "true" : undefined}
      >
        {block.translation}
      </p>
    {/if}
  {/each}
  <div class="notes">
    {#if anyTruncated}
      <p
        class="cut"
        class:narrow={width < NARROW_PX}
        data-testid="overlay-truncated"
        title={chipLabel}
        aria-label={chipLabel}
      >
        <Icon name="alert" size={12} stroke={2} /><span class="cut-text">{chipLabel}</span>
      </p>
    {/if}
    {#if overlay.hasTranslation}
      <p
        class="ai"
        class:full={overlay.aiFull}
        title={aiNotice()}
        aria-label={aiNotice()}
        data-testid="overlay-ai-notice"
      >
        <Icon name="alert" size={12} stroke={2} />
        {#if overlay.aiFull}<span class="ai-text">{t("ai_notice.ai_generated_for_reference_only")}</span>{/if}
      </p>
    {/if}
    {#if overlay.keptChip}
      <p class="kept-chip" data-testid="overlay-kept">
        <Icon name="info" size={12} stroke={2} /><span>
          {t("overlay.already", { keptChip: LANG_NAMES[overlay.keptChip] })}
        </span>
      </p>
    {/if}
  </div>
</div>

<style>
  :global(body.transparent) {
    background: transparent;
  }
  .overlay {
    position: fixed;
    inset: 0;
    pointer-events: none;
    transition: opacity 0.4s;
  }
  .fading {
    opacity: 0.4;
  }
  .block {
    position: absolute;
    margin: 0;
    box-sizing: border-box;
    overflow: hidden;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    padding: 0 2px;
    border-radius: 3px;
    background: color-mix(in srgb, var(--overlay-bg) var(--bg-alpha), transparent);
    color: var(--overlay-fg);
    font-weight: 600;
    line-height: 1.2;
    /* SPEC-039 AC-039-23: text starts at the start edge and the top, so a word added
       at the end never moves the words already drawn. */
    text-align: start;
    word-break: break-word;
  }
  /* The notices sit in one row at the bottom (AC-039-05): the cut chip at the start
     edge, the AI / kept notices at the end; when they do not fit side by side the
     row wraps upward, so they never overlap. */
  .notes {
    position: absolute;
    left: 4px;
    right: 4px;
    bottom: 4px;
    display: flex;
    flex-wrap: wrap-reverse;
    justify-content: space-between;
    align-items: flex-end;
    gap: 4px;
  }
  .notes > * {
    min-width: 0;
    max-width: 100%;
  }
  .cut {
    margin: 0 auto 0 0;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 2px 6px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    color: var(--amber-ink);
    background: var(--amber-soft);
    white-space: nowrap;
    overflow: hidden;
  }
  .cut-text,
  .ai-text {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* A narrow overlay (< 240 px) keeps only the icon, 16 × 16 (AC-039-05). */
  .cut.narrow {
    width: 16px;
    height: 16px;
    padding: 0;
    justify-content: center;
    box-sizing: border-box;
  }
  .cut.narrow .cut-text {
    display: none;
  }
  .ai {
    margin: 0 0 0 auto;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 2px 6px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    color: var(--amber-ink);
    background: var(--amber-soft);
    white-space: nowrap;
    overflow: hidden;
  }
  .kept-chip {
    margin: 0 0 0 auto;
    display: flex;
    align-items: center;
    gap: 4px;
    max-height: 20px;
    padding: 2px 6px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    background: var(--teal-soft);
    color: var(--teal-ink);
    white-space: nowrap;
  }
  @media (prefers-reduced-motion: reduce) {
    .overlay {
      transition: none;
    }
  }
</style>
