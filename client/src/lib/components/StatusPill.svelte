<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { errorMessage } from "$lib/errors";
  // AC-005-03: pipeline status indicator.
  import Icon from "$lib/icons/Icon.svelte";
  import type { PipelineState } from "$lib/pipeline.svelte";
  import { deviceLabel, type DeviceInfo } from "$lib/compute.svelte";

  let {
    state,
    ocrOnly = false,
    device = null,
  }: {
    state: PipelineState;
    ocrOnly?: boolean;
    /** Where the loaded model runs (SPEC-044 AC-044-44); null = not loaded. */
    device?: DeviceInfo | null;
  } = $props();
  const where = $derived(device ? deviceLabel(device) : undefined);

  const LABELS: Record<PipelineState["status"], string> = {
    get idle() {
      return t("status_pill.not_started");
    },
    get watching() {
      return t("status_pill.watching");
    },
    get ocr() {
      return t("status_pill.reading_text");
    },
    get translating() {
      return t("result_card.translating");
    },
    get paused() {
      return t("model_card.pause");
    },
    get held() {
      return t("status_pill.held");
    },
    get error() {
      return t("status_pill.error");
    },
  };
  /** SPEC-036 AC-036-44: a turning icon while reading / translating. */
  const working = $derived(state.status === "ocr" || state.status === "translating");
  /** SPEC-040 AC-040-27: reading text only never says "translating". */
  function ocrOnlyLabel(status: PipelineState["status"]): string | null {
    if (status === "watching") return `${t("status_pill.watching")}${t("tray.status.ocr_only")}`;
    if (status === "translating") return t("status_pill.reading_text");
    return null;
  }
  const label = $derived(
    (ocrOnly ? ocrOnlyLabel(state.status) : null) ??
      (state.status === "error"
        ? t("status_pill.error_2", {
            v: state.reason ? errorMessage({ code: state.reason }) : t("status_pill.unknown"),
          })
        : LABELS[state.status]),
  );
</script>

<span
  class="pill {state.status}"
  role="status"
  data-testid="status-pill"
  title={where}
  data-device={device?.kind}
>
  {#if working}
    <span class="spin" data-testid="status-spinner"><Icon name="spinner" size={14} stroke={2} /></span>
  {:else}
    <i aria-hidden="true"></i>
  {/if}{label}
</span>

<style>
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 4px 11px;
    border-radius: 999px;
    font-size: 12.5px;
    font-weight: 600;
    background: var(--surface-2);
    color: var(--muted);
    max-width: 100%;
  }
  i {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--dim);
    flex: none;
  }
  .watching {
    background: var(--teal-soft);
    color: var(--teal-ink);
  }
  .watching i {
    background: var(--teal);
  }
  .ocr,
  .translating {
    background: var(--amber-soft);
    color: var(--amber-ink);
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
  /* SPEC-039 AC-039-54: frozen = a dot in the frame colour, nothing turning. */
  .held i {
    background: var(--frame-color, var(--teal));
  }
  .error {
    background: var(--rose-soft);
    color: var(--rose-ink);
  }
  .error i {
    background: var(--rose);
  }
  @media (prefers-reduced-motion: reduce) {
    .spin {
      animation: none !important;
    }
  }
</style>
