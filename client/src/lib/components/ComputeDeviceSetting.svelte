<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  // Settings > Hiệu năng: which device runs the translation model (SPEC-044
  // AC-044-13..17). The whole row exists only when a usable GPU was found.
  import { onMount } from "svelte";
  import { compute, detectedLabel, noteLabel, speedLabel, type ComputeSetting } from "$lib/compute.svelte";

  let {
    value,
    error = "",
    onchange,
  }: {
    /** `performance.compute_device` */
    value: ComputeSetting;
    error?: string;
    onchange: (v: ComputeSetting) => void;
  } = $props();

  // Opening the page is what looks for the GPU (AC-044-05); never at app start.
  onMount(() => {
    void compute.refresh();
  });

  const status = $derived(compute.status);
  /** The GPU the model uses: the one it runs on, else the one with the most free memory. */
  const gpu = $derived.by(() => {
    const devices = status?.devices ?? [];
    if (devices.length === 0) return null;
    const used = status?.effective;
    const running = used && used.kind !== "cpu" ? devices.find((d) => d.name === used.name) : undefined;
    return running ?? devices.reduce((a, b) => (b.free_mib > a.free_mib ? b : a));
  });
  const note = $derived(status?.effective ? noteLabel(status.effective) : null);
</script>

{#if compute.visible && gpu}
  <div class="row" data-setting="performance.compute_device" data-testid="compute-device">
    <div>
      <div class="t">{t("settings.compute.title")}</div>
      <div class="d">{t("settings.compute.desc")}</div>
      <p class="d" data-testid="compute-detected">{detectedLabel(gpu)}</p>
      {#if value === "hybrid"}<p class="d" data-testid="compute-hybrid-hint">
          {t("settings.compute.hybrid_hint")}
        </p>{/if}
      {#if note}<p class="d" role="status" data-testid="compute-note">{note}</p>{/if}
      {#if status?.last_speed}
        <p class="d" data-testid="compute-speed">{speedLabel(status.last_speed)}</p>
      {/if}
      {#if error}<p class="err" role="alert">{error}</p>{/if}
      <div class="acts">
        <button
          class="btn"
          type="button"
          data-testid="compute-redetect"
          disabled={compute.busy}
          onclick={() => void compute.redetect()}
        >
          {t("settings.compute.redetect")}
        </button>
        {#if status?.gpu_disabled}
          <button
            class="btn"
            type="button"
            data-testid="compute-retry"
            disabled={compute.busy}
            onclick={() => void compute.retry()}
          >
            {t("settings.compute.retry_gpu")}
          </button>
        {/if}
      </div>
    </div>
    <select
      class="box"
      aria-label={t("settings.compute.title")}
      data-testid="compute-select"
      {value}
      onchange={(e) => onchange((e.currentTarget as HTMLSelectElement).value as ComputeSetting)}
    >
      <option value="auto">{t("settings.compute.auto")}</option>
      <option value="cpu">{t("settings.compute.cpu")}</option>
      <option value="gpu">{t("settings.compute.gpu")}</option>
      <option value="hybrid">{t("settings.compute.hybrid")}</option>
    </select>
  </div>
{/if}

<style>
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(220px, 280px);
    gap: 18px;
    padding: 12px 18px;
    border-top: 1px solid var(--line);
    align-items: center;
  }
  .row > * {
    min-width: 0;
  }
  .t {
    font-size: 13.5px;
    font-weight: 500;
  }
  .d {
    font-size: 12px;
    color: var(--muted);
    margin: 2px 0 0;
    line-height: 1.45;
  }
  .t,
  .d {
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .err {
    margin: 6px 0 0;
    font-size: 12px;
    color: var(--rose);
  }
  .box {
    font: inherit;
    font-size: 13px;
    padding: 7px 10px;
    border-radius: 8px;
    border: 1px solid var(--line);
    background: var(--surface);
    color: var(--ink);
    width: 100%;
    min-width: 0;
  }
  .acts {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 8px;
  }
  @media (max-width: 639.98px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
      gap: 8px;
    }
  }
</style>
