<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import HelpLink from "$lib/components/HelpLink.svelte";
  import { onDestroy, onMount } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import ConfirmDialog from "$lib/components/ConfirmDialog.svelte";
  import ActiveModelWarning from "$lib/components/ActiveModelWarning.svelte";
  import ContentStatus from "$lib/components/ContentStatus.svelte";
  import ModelCard from "$lib/components/ModelCard.svelte";
  import { explainer, startExplainer } from "$lib/explainer.svelte";
  import { deviceLabel } from "$lib/compute.svelte";
  import { pipeline } from "$lib/pipeline.svelte";
  import { toast } from "$lib/toast.svelte";
  import {
    EVENT_CATALOG,
    EVENT_PROGRESS,
    EVENT_STATE,
    errorMessage,
    formatBytes,
    machineLine,
    type MachineInfo,
    applyProgress,
    applyStateEvent,
    canExplainModel,
    formatGb,
    mergeSnapshot,
    modelsApi,
    type CardAction,
    type ModelKind,
    type ModelView,
    type ProgressEvent,
    type StateEvent,
  } from "$lib/models";

  type Filter = "all" | ModelKind | "installed" | "fit";
  const FILTERS: { value: Filter; label: string }[] = [
    {
      value: "all",
      get label() {
        return t("models.all");
      },
    },
    { value: "ocr", label: "OCR" },
    {
      value: "translate",
      get label() {
        return t("models.translate");
      },
    },
    {
      value: "dictionary",
      get label() {
        return t("models.dictionary");
      },
    },
    {
      value: "installed",
      get label() {
        return t("models.downloaded");
      },
    },
    {
      value: "fit",
      get label() {
        return t("models.fits_this_computer");
      },
    },
  ];

  /** `/models?role=explain`: only the models that can explain (AC-045-49). */
  let role = $state<"explain" | null>(null);
  let models = $state<ModelView[]>([]);
  let machine = $state<MachineInfo | null>(null);
  let filter = $state<Filter>("all");
  let loaded = $state(false);
  let pendingDelete = $state<ModelView | null>(null);
  /** Smoothed download speed per model (bytes/s). */
  let speeds = $state<Record<string, number>>({});
  /** Source index of the running download per model (SPEC-017 AC-17). */
  let sources = $state<Record<string, number>>({});
  const names = $derived(new Map(models.map((m) => [m.id, m.name])));

  const translateModel = $derived(models.find((m) => m.kind === "translate" && m.active) ?? null);
  const support = $derived(explainer.support);
  const explainable = $derived(
    models.filter((m) => canExplainModel(m) && m.state.status === "installed" && !isStopped(m)),
  );
  /** Installed models that RAM / CPU stop from running are not offered (AC-045-48). */
  function isStopped(m: ModelView): boolean {
    return (m.blocked_reasons ?? []).some((r) => r.code !== "disk");
  }
  const explainName = $derived.by(() => {
    if (!support) return t("models.explain.missing");
    if (support.choice === "none") return t("models.explain.none");
    if (support.available && support.mode === "shared") return t("models.explain.shared");
    if (support.available || support.reason === "blocked")
      return support.model_name ?? support.model ?? t("models.explain.missing");
    return t("models.explain.missing");
  });
  const swapNote = $derived(
    support?.available && support.mode === "swap" && machine
      ? t("models.explain.swap", {
          ram: formatGb(machine.ram_mb),
          model: support.translate_name ?? translateModel?.name ?? "",
        })
      : null,
  );

  /** The chosen model when it is installed but cannot run now: kept visible in the list. */
  const chosenButStopped = $derived(
    support?.choice && !["auto", "none"].includes(support.choice)
      ? (models.find((m) => m.id === support.choice && !explainable.includes(m)) ?? null)
      : null,
  );

  async function chooseExplainer(select: HTMLSelectElement) {
    try {
      await modelsApi.setExplainer(select.value);
    } catch (e) {
      // Nothing changed: the box shows the old choice again.
      select.value = support?.choice ?? "auto";
      toast.error(errorMessage(e), { key: "models-explainer" });
    }
  }

  const visible = $derived(
    models.filter((m) =>
      role === "explain"
        ? canExplainModel(m)
        : filter === "all"
          ? true
          : filter === "installed"
            ? m.state.status === "installed"
            : filter === "fit"
              ? m.fit === "recommended" || m.fit === "ok" // AC-026-15
              : m.kind === filter,
    ),
  );
  const missingKinds = $derived(
    (["translate", "ocr"] as ModelKind[]).filter((k) => !models.some((m) => m.kind === k && m.active)),
  );

  async function refresh() {
    try {
      const list = await modelsApi.list();
      machine = list.machine;
      models = mergeSnapshot(models, list.models);
      loaded = true;
    } catch (e) {
      toast.error(errorMessage(e), { key: "models-refresh" });
    }
  }

  function patch(id: string, update: (m: ModelView) => ModelView) {
    models = models.map((m) => (m.id === id ? update(m) : m));
  }

  const unlisteners: UnlistenFn[] = [];

  onMount(async () => {
    // Deep link from the dictionary page: /models?filter=dictionary (AC-014-01).
    const params = new URLSearchParams(window.location.search);
    const wanted = params.get("filter");
    if (FILTERS.some((f) => f.value === wanted)) filter = wanted as Filter;
    if (params.get("role") === "explain") role = "explain";
    void startExplainer();
    // Where the loaded model runs (SPEC-044 AC-044-45).
    void pipeline.connect().catch(() => {});
    unlisteners.push(
      await listen<StateEvent>(EVENT_STATE, ({ payload }) => {
        const before = models.find((m) => m.id === payload.id);
        const wasDownloading = before?.state.status === "downloading" || before?.state.status === "verifying";
        patch(payload.id, (m) => applyStateEvent(m, payload));
        if (payload.state.status === "installed" && wasDownloading) {
          // AC-025-26: installed means the checksum passed.
          toast.success(t("models.finished_downloading", { v: before?.name ?? payload.id }), {
            key: `model-done-${payload.id}`,
          });
        } else if (payload.state.status === "failed") {
          toast.error(errorMessage(payload.state.error), {
            key: `model-failed-${payload.id}`,
            action: {
              label: t("common.try_again"),
              run: () => run(() => modelsApi.download(payload.id)),
            },
          });
        }
        if (payload.state.status !== "downloading") delete sources[payload.id];
        // Active flags and free disk (blocked_reasons.disk) may have changed (AC-026-43).
        if (payload.state.status === "installed" || payload.state.status === "not_installed") void refresh();
      }),
      await listen<ProgressEvent>(EVENT_PROGRESS, ({ payload }) => {
        const prev = speeds[payload.id];
        speeds[payload.id] = prev ? prev * 0.7 + payload.bytes_per_sec * 0.3 : payload.bytes_per_sec;
        sources[payload.id] = payload.source_index ?? 0;
        patch(payload.id, (m) => applyProgress(m, payload));
      }),
      // A new catalog may add, retire or hide models (SPEC-017 AC-11).
      await listen(EVENT_CATALOG, () => void refresh()),
    );
    await refresh();
  });

  onDestroy(() => unlisteners.forEach((u) => u()));

  async function run(action: () => Promise<void>, retry?: () => Promise<void>) {
    try {
      await action();
    } catch (e) {
      toast.error(errorMessage(e), {
        key: `models-${errorMessage(e)}`,
        action: retry ? { label: t("common.try_again"), run: () => run(retry, retry) } : undefined,
      });
    }
    await refresh();
  }

  function onaction(action: CardAction, m: ModelView) {
    switch (action) {
      case "download": {
        const dl = () => modelsApi.download(m.id);
        return run(dl, dl);
      }
      case "pause":
        return run(() => modelsApi.pause(m.id));
      case "resume":
        return run(() => modelsApi.resume(m.id));
      case "cancel":
        return run(() => modelsApi.cancel(m.id));
      case "activate":
        return run(() => modelsApi.setActive(m.kind, m.id));
      case "explain":
        return run(() => modelsApi.setExplainer(m.id));
      case "delete":
        pendingDelete = m;
        return;
    }
  }

  function confirmDelete() {
    const m = pendingDelete;
    pendingDelete = null;
    if (m) void run(() => modelsApi.remove(m.id));
  }
</script>

<div class="page">
  <header class="head">
    <div>
      <h1>{t("app_shell.library")}</h1>
      <p class="sub">{t("models.models_run_entirely_on_your")} <HelpLink slug="choose-model" /></p>
    </div>
    <nav class="tabs" aria-label={t("models.filter_models")}>
      {#each FILTERS as f (f.value)}
        <button
          type="button"
          aria-pressed={role === null && filter === f.value}
          onclick={() => ((filter = f.value), (role = null))}
        >
          {f.label}
        </button>
      {/each}
    </nav>
  </header>

  {#if machine}
    <p class="sub" data-testid="machine-line">{machineLine(machine)}</p>
  {/if}

  <ActiveModelWarning {models} />

  {#if loaded && translateModel}
    <section class="picker" data-testid="explain-picker">
      <p class="sub" data-testid="explain-line">
        {t("models.explain.line", { translate: translateModel.name, explain: explainName })}
      </p>
      <label class="pick">
        <span>{t("models.explain.model")}</span>
        <select
          data-testid="explain-select"
          value={support?.choice ?? "auto"}
          onchange={(e) => chooseExplainer(e.currentTarget)}
        >
          <option value="auto">{t("models.explain.auto")}</option>
          <option value="none">{t("models.explain.none")}</option>
          {#each explainable as m (m.id)}<option value={m.id}>{m.name}</option>{/each}
          {#if chosenButStopped}<option value={chosenButStopped.id}>{chosenButStopped.name}</option>{/if}
        </select>
      </label>
      {#if swapNote}<p class="sub" data-testid="explain-swap">{swapNote}</p>{/if}
    </section>
  {/if}

  {#if loaded}
    {#each missingKinds as kind (kind)}
      <p data-testid="missing-{kind}" class="alert warn">
        {t("models.missing_model", { kind: kind === "translate" ? t("models.translation") : "OCR" })}
      </p>
    {/each}
  {/if}

  {#if filter === "all" || filter === "dictionary"}
    <ContentStatus />
  {/if}

  <section class="cards">
    {#each visible as m (m.id)}
      <ModelCard
        model={m}
        speed={speeds[m.id] ?? 0}
        fallback={(sources[m.id] ?? 0) > 0}
        replacement={m.replaced_by ? (names.get(m.replaced_by) ?? null) : null}
        explainerId={support?.available ? (support.model ?? null) : null}
        runningOn={m.kind === "translate" && m.active && pipeline.modelDevice
          ? deviceLabel(pipeline.modelDevice)
          : null}
        {onaction}
      />
    {:else}
      {#if loaded}
        <p class="sub">{t("models.no_models")}</p>
      {/if}
    {/each}
  </section>
</div>

{#if pendingDelete}
  <ConfirmDialog
    title={t("models.delete_the_model")}
    confirmLabel={t("model_card.delete")}
    danger
    onconfirm={confirmDelete}
    oncancel={() => (pendingDelete = null)}
  >
    {t("model_card.delete")} <strong>{pendingDelete.name}</strong>
    {t("models.will_free_you_can_download", { v: formatBytes(pendingDelete.size_bytes) })}
  </ConfirmDialog>
{/if}

<style>
  .head > div {
    min-width: 0;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: flex-end;
    gap: 16px;
    flex-wrap: wrap;
  }
  .tabs {
    display: flex;
    flex-wrap: wrap;
    max-width: 100%;
    gap: 4px;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 4px;
  }
  .tabs button {
    font: inherit;
    font-size: 13px;
    font-weight: 500;
    border: 0;
    background: transparent;
    color: var(--ink-2);
    padding: 7px 14px;
    border-radius: 9px;
    white-space: nowrap;
    cursor: pointer;
  }
  .tabs button[aria-pressed="true"] {
    background: var(--primary-bg);
    color: var(--primary-fg);
  }
  .picker {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 16px;
  }
  .picker p {
    margin: 0;
  }
  .pick {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--ink-2);
  }
  /* appearance: none, so WebKit also honours the 32px hit area; the arrow is drawn with two gradients. */
  .pick select {
    appearance: none;
    -webkit-appearance: none;
    box-sizing: border-box;
    min-height: 32px;
    min-width: 32px;
    font: inherit;
    font-size: 13px;
    max-width: 100%;
    color: var(--ink);
    background-color: var(--surface);
    background-image:
      linear-gradient(45deg, transparent 50%, var(--muted) 50%),
      linear-gradient(135deg, var(--muted) 50%, transparent 50%);
    background-position:
      calc(100% - 15px) 50%,
      calc(100% - 10px) 50%;
    background-size:
      5px 5px,
      5px 5px;
    background-repeat: no-repeat;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    padding: 4px 28px 4px 10px;
    cursor: pointer;
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(320px, 100%), 1fr));
    gap: 14px;
  }
</style>
