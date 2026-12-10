<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import StableLabel from "./StableLabel.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import KindArt from "$lib/illustrations/KindArt.svelte";
  import {
    KIND_LABELS,
    activateBlockers,
    canExplainModel,
    blockReasonText,
    errorMessage,
    formatBytes,
    formatDuration,
    slowReasonText,
    stateProgress,
    type CardAction,
    type ModelView,
  } from "$lib/models";

  let {
    model,
    speed = 0,
    fallback = false,
    replacement = null,
    explainerId = null,
    runningOn = null,
    onaction,
  }: {
    model: ModelView;
    speed?: number;
    /** Downloading from a fallback source (SPEC-017 AC-17). */
    fallback?: boolean;
    /** Name of the model that replaces this one (SPEC-017 AC-18). */
    replacement?: string | null;
    /** Id of the model that explains in the Dictionary now (SPEC-045 AC-045-47). */
    explainerId?: string | null;
    /** Where the loaded model runs, for the model in use (SPEC-044 AC-044-45). */
    runningOn?: string | null;
    onaction: (action: CardAction, model: ModelView) => void;
  } = $props();

  const blockReasons = $derived(model.blocked_reasons ?? []);
  const blocked = $derived(blockReasons.length > 0);
  const slowReasons = $derived(model.slow_reasons ?? []);
  /** Installed models are only stopped by RAM / CPU / arch, not by disk (AC-026-38). */
  const activateReasons = $derived(activateBlockers(model));
  const needsDownload = $derived(model.state.status === "not_installed" || model.state.status === "broken");
  const shownReasons = $derived(
    needsDownload && model.status !== "retired"
      ? blockReasons
      : model.state.status === "installed" && !model.active
        ? activateReasons
        : [],
  );

  const retired = $derived(model.status === "retired");
  const explains = $derived(canExplainModel(model));
  const isExplainer = $derived(explainerId === model.id);
  /** Tag of what a translation model can do (AC-045-47). */
  const abilities = $derived(
    model.kind !== "translate" || (model.capabilities ?? []).length === 0
      ? null
      : explains
        ? `${t("models.translate")} · ${t("models.explain.label")}`
        : t("models.translate"),
  );

  const progress = $derived(stateProgress(model.state));
  const percent = $derived(progress && progress.total > 0 ? (progress.done / progress.total) * 100 : 0);
  const eta = $derived(progress && speed > 0 ? (progress.total - progress.done) / speed : NaN);
</script>

<article data-testid="model-card" data-model-id={model.id} class="card model" class:active={model.active}>
  <KindArt kind={model.kind} />
  <div class="body">
    <h3>
      <span class="name truncate-id" title={model.name}>{model.name}</span>
      {#if model.active}<span class="tag use">{t("model_card.in_use")}</span>{/if}
      {#if model.status === "deprecated"}
        <span class="tag neutral" data-testid="deprecated">
          {t("model_card.update_available")}{#if replacement}: {replacement}{/if}
        </span>
      {:else if retired}
        <span class="tag neutral" data-testid="retired">{t("model_card.retired")}</span>
      {/if}
      {#if abilities}<span class="tag neutral" data-testid="abilities">{abilities}</span>{/if}
      {#if model.explain_recommended}
        <span class="tag rec" data-testid="explain-recommended">{t("models.explain.recommended")}</span>
      {/if}
      {#if model.fit === "recommended"}
        <span class="tag rec">{t("model_card.recommended")}</span>
      {:else if model.fit === "may_be_slow"}
        <span class="tag warn" data-testid="slow-badge">{t("model_card.may_be_slow")}</span>
      {:else if model.fit === "insufficient_ram"}
        <span class="tag warn">{t("model_card.not_enough_ram")}</span>
      {/if}
      {#if model.kind === "translate" && model.evaluated === false}
        <span class="tag neutral" data-testid="unevaluated">{t("model_card.not_benchmarked")}</span>
      {/if}
      {#if model.needs_app_update}
        <span class="tag warn" data-testid="needs-app-update">{t("model_card.app_update_needed")}</span>
      {/if}
    </h3>
    <div class="meta">
      <span title={t("model_card.size")}><Icon name="disk" size={14} />{formatBytes(model.size_bytes)}</span>
      <span title={t("model_card.ram_needed")}>
        <Icon name="chip" size={14} />{t("model_card.ram", {
          v: formatBytes(model.ram_required_mb * 1024 * 1024),
        })}
      </span>
      {#each model.languages as l (l)}<span class="tag lang">{l.toUpperCase()}</span>{/each}
      <span class="kind">{KIND_LABELS[model.kind]}</span>
    </div>
    {#if model.description}
      <p class="desc">{model.description}</p>
    {/if}
    {#if runningOn}
      <p class="desc" data-testid="running-on">{t("models.running_on", { device: runningOn })}</p>
    {/if}
    <div class="license">
      {t("model_card.license", { license: model.license })}
      {#if !model.commercial_use}<span class="tag neutral">{t("model_card.non_commercial")}</span>{/if}
    </div>

    {#if progress}
      <div data-testid="progress" class="progress">
        <div
          class="bar"
          role="progressbar"
          aria-valuemin="0"
          aria-valuemax="100"
          aria-valuenow={Math.round(percent)}
        >
          <div style="width: {percent}%"></div>
        </div>
        <div class="row">
          <span>{percent.toFixed(1)}% · {formatBytes(progress.done)} / {formatBytes(progress.total)}</span>
          {#if model.state.status === "downloading" && fallback}
            <span data-testid="fallback">{t("model_card.downloading_from_the_backup_source")}</span>
          {/if}
          {#if model.state.status === "downloading" && speed > 0}
            <span>{t("model_card.s_left", { v: formatBytes(speed), v2: formatDuration(eta) })}</span>
          {:else if model.state.status === "paused"}
            <span>{t("model_card.paused")}</span>
          {/if}
        </div>
      </div>
    {/if}

    {#if model.fit === "may_be_slow" && slowReasons.length > 0}
      <ul class="slow" data-testid="slow-reasons">
        {#each slowReasons as r, i (i)}<li>{slowReasonText(r)}</li>{/each}
      </ul>
    {/if}

    {#if model.state.status === "failed"}
      <p class="err">{errorMessage(model.state.error)}</p>
    {:else if model.state.status === "broken"}
      <p class="err">{t("model_card.the_model_file_is_missing")}</p>
    {/if}

    <footer>
      {#if retired && model.state.status !== "installed" && model.state.status !== "broken"}
        {#if model.state.status !== "not_installed" && model.state.status !== "verifying"}
          <button class="btn" onclick={() => onaction("cancel", model)}>{t("confirm_dialog.cancel")}</button>
        {/if}
      {:else if model.state.status === "not_installed"}
        <button
          class="btn primary"
          disabled={blocked}
          aria-disabled={blocked ? "true" : undefined}
          onclick={() => onaction("download", model)}
        >
          <Icon name="download" size={16} />{t("model_card.download", { v: formatBytes(model.size_bytes) })}
        </button>
      {:else if model.state.status === "queued"}
        <span class="muted">{t("model_card.waiting")}</span>
        <button class="btn" onclick={() => onaction("cancel", model)}>{t("confirm_dialog.cancel")}</button>
      {:else if model.state.status === "downloading" || model.state.status === "paused"}
        {@const paused = model.state.status === "paused"}
        <button
          class="btn"
          class:primary={paused}
          onclick={() => onaction(paused ? "resume" : "pause", model)}
        >
          <Icon name={paused ? "play" : "pause"} size={16} />
          <StableLabel
            text={paused ? t("model_card.resume") : t("model_card.pause")}
            options={[t("model_card.pause"), t("model_card.resume")]}
          />
        </button>
        <button class="btn" onclick={() => onaction("cancel", model)}>{t("confirm_dialog.cancel")}</button>
      {:else if model.state.status === "verifying"}
        <span class="muted">{t("model_card.checking")}</span>
      {:else if model.state.status === "installed"}
        {#if !model.active}
          <button
            class="btn primary"
            disabled={activateReasons.length > 0 || model.needs_app_update}
            aria-disabled={activateReasons.length > 0 || model.needs_app_update ? "true" : undefined}
            onclick={() => onaction("activate", model)}
          >
            <Icon name="check" size={16} />{t("model_card.use_this_model")}
          </button>
        {/if}
        {#if explains}
          <button
            class="btn"
            data-testid="use-explain"
            disabled={isExplainer || activateReasons.length > 0 || model.needs_app_update}
            onclick={() => onaction("explain", model)}
          >
            {isExplainer ? t("models.explain.in_use") : t("models.explain.use")}
          </button>
        {/if}
        <button class="btn danger" onclick={() => onaction("delete", model)}>
          <Icon name="trash" size={16} />{t("model_card.delete")}
        </button>
      {:else if model.state.status === "failed"}
        <button class="btn primary" onclick={() => onaction("resume", model)}>
          <Icon name="refresh" size={16} />{t("common.try_again")}
        </button>
        <button class="btn" onclick={() => onaction("cancel", model)}>{t("confirm_dialog.cancel")}</button>
      {:else if model.state.status === "broken"}
        {#if !retired}
          <button
            class="btn primary"
            disabled={blocked}
            aria-disabled={blocked ? "true" : undefined}
            onclick={() => onaction("download", model)}
          >
            <Icon name="download" size={16} />{t("model_card.download_again")}
          </button>
        {/if}
        <button class="btn danger" onclick={() => onaction("delete", model)}>
          <Icon name="trash" size={16} />{t("model_card.delete")}
        </button>
      {/if}
    </footer>
    {#if shownReasons.length > 0}
      <ul class="blocked" data-testid="blocked-reasons">
        {#each shownReasons as r, i (i)}<li>{blockReasonText(r)}</li>{/each}
      </ul>
    {/if}
  </div>
</article>

<style>
  .model {
    padding: 16px;
    display: grid;
    grid-template-columns: 56px minmax(0, 1fr);
    gap: 14px;
  }
  .model.active {
    border-color: var(--amber);
    box-shadow: 0 0 0 1px var(--amber);
  }
  h3 {
    margin: 0;
    font-size: 15px;
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .name {
    flex: 0 1 auto;
  }
  h3 .tag {
    white-space: normal;
    overflow-wrap: anywhere;
    word-break: break-word;
    max-width: 100%;
  }
  .model {
    min-width: 0;
  }
  .body {
    min-width: 0;
  }
  .meta {
    display: flex;
    gap: 12px;
    font-size: 12px;
    color: var(--muted);
    margin: 8px 0;
    flex-wrap: wrap;
    align-items: center;
  }
  .meta span {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .kind {
    margin-left: auto;
  }
  .desc {
    font-size: 12.5px;
    color: var(--ink-2);
    margin: 0 0 8px;
    line-height: 1.5;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .license {
    font-size: 12px;
    color: var(--muted);
    display: flex;
    gap: 6px;
    align-items: center;
    margin-bottom: 10px;
  }
  .bar {
    height: 6px;
    border-radius: 99px;
    background: var(--line);
    overflow: hidden;
  }
  .bar > div {
    height: 100%;
    background: var(--amber);
    border-radius: 99px;
    transition: width 0.3s;
  }
  .row {
    display: flex;
    justify-content: space-between;
    gap: 8px;
    font-size: 12px;
    color: var(--ink-2);
    margin: 6px 0 10px;
    flex-wrap: wrap;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .err {
    font-size: 13px;
    color: var(--rose);
    margin: 0 0 10px;
  }
  .slow,
  .blocked {
    list-style: none;
    padding: 0;
    margin: 0 0 10px;
    font-size: 12.5px;
  }
  .slow {
    color: var(--amber-ink);
  }
  .blocked {
    margin: 8px 0 0;
    color: var(--rose);
  }
  .err,
  .slow,
  .blocked {
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  footer {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .muted {
    font-size: 13px;
    color: var(--muted);
  }
</style>
