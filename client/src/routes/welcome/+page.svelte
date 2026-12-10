<script lang="ts">
  import { t, loadLocale } from "$lib/i18n/index.svelte";
  import { errorMessage as appErrorMessage } from "$lib/errors";
  import HelpLink from "$lib/components/HelpLink.svelte";
  // First-run guide (SPEC-010): language → model → permission → first region.
  import { onDestroy, onMount } from "svelte";
  import { goto } from "$app/navigation";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import Icon from "$lib/icons/Icon.svelte";
  import Logo from "$lib/components/Logo.svelte";
  import ModelCard from "$lib/components/ModelCard.svelte";
  import Segmented from "$lib/components/Segmented.svelte";
  import StableLabel from "$lib/components/StableLabel.svelte";
  import { getAppInfo, LANG_LABELS, type AppInfo, type LangCode } from "$lib/api";
  import {
    EVENT_CATALOG,
    EVENT_PROGRESS,
    EVENT_STATE,
    applyProgress,
    applyStateEvent,
    errorMessage,
    formatBytes,
    formatDuration,
    mergeSnapshot,
    modelsApi,
    type CardAction,
    type MachineInfo,
    type ModelView,
    type ProgressEvent,
    type StateEvent,
  } from "$lib/models";
  import {
    CATALOG_SYNC_WAIT_MS,
    PERMISSION_POLL_MS,
    noValidModelMessage,
    STEPS,
    estimateSeconds,
    explainerOffer,
    hasActive,
    needsPermission,
    requiredKinds,
    suggestExplainer,
    suggestModel,
    type StepId,
  } from "$lib/onboarding";
  import { uiLanguageOptions } from "$lib/i18n/ui-language";
  import { pipeline, pipelineApi } from "$lib/pipeline.svelte";
  import { REGION_EVENT, regionApi, type RegionState } from "$lib/region-api";
  import { settings, settingsErrorMessage, type SourceLang } from "$lib/settings.svelte";
  import { formatAccelerator } from "$lib/shortcut-format";

  const LANGS: LangCode[] = ["vi", "en", "ja"];
  const SAME_LANG = $derived(t("settings.the_target_language_must_differ"));

  let info = $state<AppInfo | null>(null);
  let started = $state(false);
  let step = $state(0);
  let error = $state<string | null>(null);

  // Step 1
  let langError = $state<string | null>(null);
  let uiLangError = $state<string | null>(null);
  const s = $derived(settings.value);

  // Step 2
  let models = $state<ModelView[]>([]);
  let machine = $state<MachineInfo | null>(null);
  let modelsLoaded = $state(false);
  let modelError = $state<string | null>(null);
  let speeds = $state<Record<string, number>>({});
  /** Waiting (max 5 s) for the first catalog sync before suggesting (AC-026-53). */
  let syncing = $state(true);
  let syncTimer: ReturnType<typeof setTimeout> | null = null;
  const kinds = $derived(info ? requiredKinds(info.os) : []);
  const suggestions = $derived(kinds.map((k) => ({ kind: k, model: suggestModel(models, k) })));
  /** SPEC-045: a translation model that only translates comes with a model that explains (AC-045-51). */
  const translateSuggestion = $derived(suggestions.find((x) => x.kind === "translate")?.model ?? null);
  const explainerSuggestion = $derived(suggestExplainer(models, translateSuggestion));
  const offer = $derived(
    translateSuggestion && explainerSuggestion
      ? explainerOffer(translateSuggestion, explainerSuggestion, machine)
      : null,
  );
  let wantExplainer = $state<boolean | null>(null);
  const explainerOn = $derived(offer ? offer.missingMb === 0 && (wantExplainer ?? offer.defaultOn) : false);
  const modelsReady = $derived(modelsLoaded && kinds.length > 0 && kinds.every((k) => hasActive(models, k)));

  // Step 3
  const permissionNeeded = $derived(info ? needsPermission(info.os) : true);
  let permission = $state<"granted" | "denied" | null>(null);
  let pollTimer: ReturnType<typeof setInterval> | null = null;

  // Step 4
  let region = $state<RegionState | null>(null);
  let waitingRegion = $state(false);
  let translating = $state(false);
  /** Last job id seen before this region was chosen; older results are ignored. */
  let jobBefore = $state(-1);
  let regionError = $state<string | null>(null);
  const firstResult = $derived(
    translating &&
      pipeline.result &&
      pipeline.result.jobId > jobBefore &&
      !pipeline.result.streaming &&
      !pipeline.result.error
      ? pipeline.result.translation
      : "",
  );
  const selectKeys = $derived(info && s ? formatAccelerator(s.shortcuts.select_region, info.os) : []);
  const toggleKeys = $derived(info && s ? formatAccelerator(s.shortcuts.toggle_translate, info.os) : []);

  type StepState = "done" | "current" | "skipped" | "later" | "todo";
  function stepState(i: number, id: StepId): StepState {
    if (id === "permission" && info && !permissionNeeded) return "skipped";
    if (id === "region" && firstResult) return "done";
    if (i === step) return "current";
    const done =
      id === "models"
        ? modelsReady
        : id === "permission"
          ? permission === "granted"
          : id === "region"
            ? !!firstResult
            : i < step;
    if (done) return "done";
    return i < step ? "later" : "todo"; // passed with "Để sau"
  }
  const STATE_LABELS: Record<StepState, string> = {
    get done() {
      return t("welcome.done");
    },
    get current() {
      return t("welcome.in_progress");
    },
    get skipped() {
      return t("welcome.not_needed");
    },
    get later() {
      return t("release_notes_dialog.later");
    },
    todo: "",
  };
  /** Current step out of 4; the bar fills completely once the first translation arrived. */
  const percent = $derived(firstResult ? 100 : Math.round(((step + 0.5) / STEPS.length) * 100));

  const unlisten: UnlistenFn[] = [];

  async function refreshModels() {
    try {
      const list = await modelsApi.list();
      machine = list.machine;
      models = mergeSnapshot(models, list.models);
      modelsLoaded = true;
    } catch (e) {
      modelError = errorMessage(e);
    }
  }

  function endSync() {
    syncing = false;
    if (syncTimer) clearTimeout(syncTimer);
    syncTimer = null;
  }

  onMount(async () => {
    syncTimer = setTimeout(endSync, CATALOG_SYNC_WAIT_MS);
    settings.start().catch(() => {});
    try {
      info = await getAppInfo();
    } catch (e) {
      error = t("welcome.can_t_connect_to_the", { v: e instanceof Error ? e.message : String(e) });
    }
    unlisten.push(
      await listen<StateEvent>(EVENT_STATE, ({ payload }) => {
        models = models.map((m) => (m.id === payload.id ? applyStateEvent(m, payload) : m));
        if (payload.state.status === "installed" || payload.state.status === "not_installed") {
          void refreshModels(); // active flags change on install (AC-006-27)
        }
      }),
      await listen<ProgressEvent>(EVENT_PROGRESS, ({ payload }) => {
        const prev = speeds[payload.id];
        speeds[payload.id] = prev ? prev * 0.7 + payload.bytes_per_sec * 0.3 : payload.bytes_per_sec;
        models = models.map((m) => (m.id === payload.id ? applyProgress(m, payload) : m));
      }),
      // Sync done (also a late one): recompute the suggestions with the new policy.
      await listen(EVENT_CATALOG, () => {
        endSync();
        void refreshModels();
      }),
      await listen<RegionState>(REGION_EVENT, ({ payload }) => onRegion(payload)),
    );
    await refreshModels();
  });

  onDestroy(() => {
    destroyed = true;
    if (syncTimer) clearTimeout(syncTimer);
    stopPolling();
    unlisten.forEach((u) => u());
  });

  // ---- navigation -------------------------------------------------------

  function go(i: number) {
    stopPolling();
    const dir = i >= step ? 1 : -1;
    // Windows / Linux: the permission step is not needed (AC-010-05).
    if (STEPS[i]?.id === "permission" && !permissionNeeded) i += dir;
    step = Math.max(0, Math.min(i, STEPS.length - 1));
    if (STEPS[step].id === "permission") void enterPermission(dir > 0);
  }

  async function finish() {
    error = null;
    try {
      await settings.update({ onboarding: { completed: true } });
    } catch (e) {
      error = settingsErrorMessage(e);
      return;
    }
    await goto("/", { replaceState: true });
  }

  // ---- step 1: languages (AC-010-02) ------------------------------------

  let uiLangSeq = 0;
  async function saveUiLanguage(v: "vi" | "en" | "ja") {
    const seq = ++uiLangSeq;
    try {
      await loadLocale(v);
    } catch {
      if (seq !== uiLangSeq) return;
      uiLangError = appErrorMessage({ code: "ui_language_load_failed", params: { lang: v } });
      return;
    }
    // A newer choice was made while this set was loading: only the newest one is saved.
    if (seq !== uiLangSeq) return;
    uiLangError = null;
    try {
      await settings.update({ appearance: { ui_language: v } });
    } catch (e) {
      langError = settingsErrorMessage(e);
    }
  }

  async function saveLang(patch: { source?: SourceLang; target?: LangCode }) {
    if (!s) return;
    const source = patch.source ?? s.translate.source;
    const target = patch.target ?? s.translate.target;
    if (source !== "auto" && source === target) {
      langError = SAME_LANG;
      return;
    }
    langError = null;
    try {
      await settings.update({ translate: patch });
    } catch (e) {
      langError = settingsErrorMessage(e);
    }
  }

  // ---- step 2: models (AC-010-03) ---------------------------------------

  async function onaction(action: CardAction, m: ModelView) {
    modelError = null;
    const calls: Partial<Record<CardAction, () => Promise<void>>> = {
      download: () => modelsApi.download(m.id), // the SPEC-006 queue
      pause: () => modelsApi.pause(m.id),
      resume: () => modelsApi.resume(m.id),
      cancel: () => modelsApi.cancel(m.id),
      activate: () => modelsApi.setActive(m.kind, m.id),
    };
    const call = calls[action];
    if (!call) return; // deleting is done in Thư viện
    try {
      await call();
      // The queue of SPEC-006 takes the translation model first, then the explainer.
      if (action === "download" && m.id === translateSuggestion?.id && offer && explainerOn) {
        await modelsApi.download(offer.model.id);
      }
    } catch (e) {
      modelError = errorMessage(e);
    }
    await refreshModels();
  }

  // ---- step 3: permission (AC-010-04/05) --------------------------------

  /** Bumped on every step change / destroy so a pending check cannot act late. */
  let pollGen = 0;
  let destroyed = false;

  async function checkPermission(gen: number, advance: boolean) {
    const p = await pipelineApi.permissionStatus().catch(() => "denied" as const);
    if (destroyed || gen !== pollGen) return;
    permission = p;
    if (p === "granted" && advance && STEPS[step].id === "permission") go(step + 1);
  }

  /** `forward`: arriving with "Tiếp tục" — skip on if already granted; "Quay lại" stays. */
  async function enterPermission(forward: boolean) {
    const gen = pollGen;
    await checkPermission(gen, forward);
    if (destroyed || gen !== pollGen || permission === "granted") return;
    stopPolling();
    const g = pollGen;
    pollTimer = setInterval(() => void checkPermission(g, true), PERMISSION_POLL_MS);
  }

  function stopPolling() {
    pollGen += 1;
    if (pollTimer) clearInterval(pollTimer);
    pollTimer = null;
  }

  // ---- step 4: first region (AC-010-06) ---------------------------------

  async function tryRegion() {
    regionError = null;
    waitingRegion = true;
    try {
      await regionApi.start();
    } catch {
      waitingRegion = false;
      regionError = t("welcome.couldn_t_open_the_region");
    }
  }

  async function onRegion(r: RegionState) {
    region = r;
    if (!waitingRegion || r.selecting) return;
    if (r.status !== "valid") {
      waitingRegion = false; // cancelled
      return;
    }
    waitingRegion = false;
    jobBefore = pipeline.result?.jobId ?? -1;
    await pipeline.connect().catch(() => {});
    if (pipeline.running || pipeline.held) {
      translating = true;
      return;
    }
    const err = await pipeline.toggle();
    if (err) {
      regionError = err.message;
      return;
    }
    translating = true;
  }
</script>

<div class="wrap">
  <header class="top">
    <div class="brand"><Logo /> <b>FlashTransAI</b></div>
    <button class="btn ghost" data-testid="skip" onclick={finish}>{t("welcome.skip")}</button>
  </header>

  {#if error}<div role="alert" class="alert error">{error}</div>{/if}

  {#if s}
    <div class="ui-lang" data-testid="ui-language">
      <span class="t">{t("settings.app_language")}</span>
      <Segmented
        label={t("settings.app_language")}
        value={s.appearance.ui_language}
        options={uiLanguageOptions()}
        onchange={saveUiLanguage}
      />
      {#if uiLangError}<p class="alert error" role="alert" data-testid="ui-lang-error">{uiLangError}</p>{/if}
    </div>
  {/if}

  {#if !started}
    <section class="card hero" data-testid="welcome-intro">
      <h1>{t("welcome.welcome_to_flashtransai")}</h1>
      <p class="sub">
        {t("welcome.4_short_steps_to_translate")}
      </p>
      <ol class="intro-steps">
        {#each STEPS as st, i (st.id)}<li><span class="num">{i + 1}</span>{st.label}</li>{/each}
      </ol>
      <button class="btn primary" data-testid="begin" onclick={() => ((started = true), go(0))}>
        {t("welcome.get_started")}
        <Icon name="play" size={14} />
      </button>
    </section>
  {:else}
    <nav class="progress" aria-label={t("welcome.guide_progress")} data-testid="progress">
      <div
        class="bar"
        role="progressbar"
        aria-valuemin="0"
        aria-valuemax="100"
        aria-valuenow={percent}
        aria-label={t("welcome.finish")}
      >
        <span style:width="{percent}%"></span>
      </div>
      <ol>
        {#each STEPS as st, i (st.id)}
          {@const state = stepState(i, st.id)}
          <li
            class={state}
            data-testid="step-{st.id}"
            data-state={state}
            aria-current={i === step ? "step" : undefined}
          >
            <span class="num">
              {#if state === "done"}<Icon name="check" size={13} />{:else}{i + 1}{/if}
            </span>
            <span class="lbl">
              {st.label}
              {#if STATE_LABELS[state]}<small>{STATE_LABELS[state]}</small>{/if}
            </span>
          </li>
        {/each}
      </ol>
    </nav>

    <section class="card body">
      {#if STEPS[step].id === "language"}
        <h2>{t("welcome.which_language_do_you_want")}</h2>
        {#if s}
          <div class="field">
            <span class="t">{t("settings.source_language")}</span>
            <Segmented
              label={t("settings.source_language")}
              value={s.translate.source}
              options={[
                { value: "auto" as SourceLang, label: t("settings.auto_detect") },
                ...LANGS.map((l) => ({ value: l as SourceLang, label: LANG_LABELS[l] })),
              ]}
              onchange={(v) => saveLang({ source: v })}
            />
          </div>
          <div class="field">
            <span class="t">{t("settings.target_language")}</span>
            <Segmented
              label={t("settings.target_language")}
              value={s.translate.target}
              options={LANGS.map((l) => ({ value: l, label: LANG_LABELS[l] }))}
              onchange={(v) => saveLang({ target: v })}
            />
          </div>
        {/if}
        {#if langError}<p class="alert error" role="alert" data-testid="lang-error">{langError}</p>{/if}
        <div class="actions">
          <button class="btn primary" onclick={() => go(step + 1)}>{t("welcome.continue")}</button>
        </div>
      {:else if STEPS[step].id === "models"}
        <h2>{t("welcome.download_a_model_that_runs")}</h2>
        <p class="sub">
          {t("welcome.suggested_for_your_computer_s")}
        </p>
        {#if modelsReady}
          <p class="alert ok" data-testid="models-ready">
            <Icon name="check" size={16} />
            {t("welcome.the_required_models_are_already")}
          </p>
        {/if}
        {#if modelError}<div role="alert" class="alert error">{modelError}</div>{/if}
        {#if syncing}
          <p class="sub" data-testid="checking-machine" role="status">
            {t("welcome.checking_your_computer_s_specs")}
          </p>
        {/if}
        <div class="suggest">
          {#each syncing ? [] : suggestions as sg (sg.kind)}
            {#if sg.model}
              <div class="suggestion" data-testid="suggest-{sg.kind}">
                <p class="meta" data-testid="estimate-{sg.kind}">
                  {t("welcome.size_download_about_estimated_at", {
                    v: formatBytes(sg.model.size_bytes),
                    v2: formatDuration(estimateSeconds(sg.model.size_bytes)),
                  })}
                </p>
                <ModelCard model={sg.model} speed={speeds[sg.model.id] ?? 0} {onaction} />
                {#if sg.kind === "translate" && offer}
                  <label class="explainer" data-testid="suggest-explain" data-mode={offer.mode}>
                    <input
                      type="checkbox"
                      checked={explainerOn}
                      disabled={offer.missingMb > 0}
                      onchange={(e) => (wantExplainer = e.currentTarget.checked)}
                    />
                    <span>
                      {t("onboarding.explain.row")}: <b>{offer.model.name}</b>
                      · {formatBytes(offer.model.size_bytes)}
                    </span>
                    {#if offer.missingMb > 0}
                      <span class="hint" data-testid="explain-disk">
                        {t("models.needs_mb_more_free_disk", { v: offer.missingMb })}
                      </span>
                    {/if}
                  </label>
                {/if}
              </div>
            {:else if modelsLoaded}
              {@const none = noValidModelMessage(models, sg.kind)}
              {#if none}
                <p class="alert warn" data-testid="no-valid-model">{none}</p>
              {:else}
                <p class="alert warn" data-testid="no-suggest-{sg.kind}">
                  {t("welcome.no_suitable_model_found_open")} <a href="/models">{t("app_shell.library")}</a>.
                </p>
              {/if}
            {/if}
          {/each}
        </div>
        {#if modelsLoaded && !hasActive(models, "translate")}
          <!-- SPEC-040 AC-040-45: a hint only; the steps and the mode stay as they are. -->
          <p class="sub" data-testid="ocr-only-hint">{t("ocr_only.hint")}</p>
        {/if}
        <div class="actions">
          <button class="btn" onclick={() => go(step - 1)}>{t("welcome.back")}</button>
          <button class="btn primary" onclick={() => go(step + 1)}>
            <StableLabel
              text={modelsReady ? t("model_card.resume") : t("release_notes_dialog.later")}
              options={[t("model_card.resume"), t("release_notes_dialog.later")]}
            />
          </button>
        </div>
      {:else if STEPS[step].id === "permission"}
        <h2>{t("welcome.allow_screen_recording")}</h2>
        {#if permission === "granted"}
          <p class="alert ok" data-testid="permission-ok">
            <Icon name="check" size={16} />
            {t("welcome.permission_granted")}
          </p>
        {:else}
          <div class="alert warn" data-testid="permission-guide">
            <b>{t("welcome.macos_needs_screen_recording_permission")}</b>
            <ol>
              <li>{t("home.click")} <b>{t("home.open_system_settings")}</b> {t("home.below")}</li>
              <li>{t("home.go_to_privacy_amp_security")} <b>FlashTransAI</b>.</li>
              <li>
                {t("welcome.come_back_here_the_app")}
              </li>
            </ol>
            <p class="help-line"><HelpLink slug="permissions" /></p>
            <button class="btn" onclick={() => pipelineApi.openPermissionSettings().catch(() => {})}>
              <Icon name="external" size={15} />{t("home.open_system_settings")}
            </button>
          </div>
        {/if}
        <div class="actions">
          <button class="btn" onclick={() => go(step - 1)}>{t("welcome.back")}</button>
          <button class="btn primary" onclick={() => go(step + 1)}>{t("model_card.resume")}</button>
        </div>
      {:else}
        <h2>{t("welcome.select_your_first_region_and")}</h2>
        <p class="sub">
          {t("welcome.drag_the_mouse_around_the")}
        </p>
        {#if regionError}<div role="alert" class="alert error" data-testid="region-error">
            {regionError}
          </div>{/if}
        {#if firstResult}
          <div class="alert ok done" data-testid="first-done">
            <b>{t("welcome.done_shortcuts")}</b>
            <span class="kbd">
              {#each selectKeys as k, i (i)}<kbd>{k}</kbd>{/each}
            </span>
            {t("welcome.select_a_region")}
            <span class="kbd">
              {#each toggleKeys as k, i (i)}<kbd>{k}</kbd>{/each}
            </span>
            {t("welcome.start_pause_translating")}
          </div>
          <p class="result" data-testid="first-result">{firstResult}</p>
        {:else if translating}
          <p class="sub" data-testid="waiting-result">{t("welcome.reading_and_translating_the_selected")}</p>
        {/if}
        <div class="actions">
          <button class="btn" onclick={() => go(step - 1)}>{t("welcome.back")}</button>
          {#if firstResult}
            <button class="btn primary" data-testid="finish" onclick={finish}>
              {t("release_notes_dialog.get_started")}
            </button>
          {:else}
            <button class="btn primary" data-testid="try-region" disabled={waitingRegion} onclick={tryRegion}>
              <Icon name="region" size={15} />
              <StableLabel
                text={region?.region
                  ? t("welcome.select_another_region")
                  : t("welcome.select_a_region_to_try")}
                options={[t("welcome.select_a_region_to_try"), t("welcome.select_another_region")]}
              />
            </button>
          {/if}
        </div>
      {/if}
    </section>
  {/if}
</div>

<style>
  .wrap {
    max-width: 760px;
    margin: 0 auto;
    padding: 24px 24px 40px;
    display: flex;
    flex-direction: column;
    gap: 18px;
  }
  .top {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 15px;
  }
  .hero {
    padding: 32px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    align-items: flex-start;
  }
  .hero h1 {
    margin: 0;
    font-size: 24px;
  }
  .intro-steps {
    list-style: none;
    padding: 0;
    margin: 4px 0 8px;
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
    gap: 10px;
    width: 100%;
  }
  .intro-steps li {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--ink-2);
  }
  .num {
    display: inline-grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: var(--surface-2);
    border: 1px solid var(--line);
    font-size: 12px;
    font-weight: 600;
    color: var(--ink-2);
    flex: none;
  }
  .ui-lang {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px 12px;
    margin-bottom: 12px;
    max-width: 420px;
  }
  .progress {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .bar {
    height: 6px;
    border-radius: 3px;
    background: var(--surface-2);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--amber);
    transition: width 0.3s ease;
  }
  .progress ol {
    list-style: none;
    padding: 0;
    margin: 0;
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
  }
  .progress li {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--muted);
    font-size: 13px;
  }
  .lbl {
    display: flex;
    flex-direction: column;
    line-height: 1.2;
  }
  .lbl small {
    font-size: 11px;
    color: var(--muted);
  }
  .progress li.current {
    color: var(--ink);
    font-weight: 600;
  }
  .progress li.current .num {
    background: var(--primary-bg);
    color: var(--primary-fg);
    border-color: var(--primary-bg);
  }
  .progress li.done .num {
    background: var(--teal-soft);
    color: var(--teal-ink);
    border-color: var(--teal-soft);
  }
  .alert ol {
    margin: 6px 0 10px;
    padding-left: 20px;
    list-style: decimal;
  }
  .progress li.skipped {
    opacity: 0.7;
  }
  .body {
    padding: 24px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .body h2 {
    margin: 0;
    font-size: 18px;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .t {
    font-weight: 600;
    font-size: 13px;
  }
  .suggest {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .explainer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 10px;
    margin-top: 8px;
    min-height: 32px;
    font-size: 13px;
    color: var(--ink-2);
  }
  .explainer input {
    min-width: 18px;
    min-height: 18px;
  }
  .meta {
    margin: 0 0 6px;
    font-size: 12.5px;
    color: var(--ink-2);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 6px;
  }
  .alert.ok {
    background: var(--teal-soft);
    color: var(--teal-ink);
    border-color: color-mix(in srgb, var(--teal) 40%, transparent);
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .result {
    margin: 0;
    padding: 12px 14px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    color: var(--ink);
  }
  @media (max-width: 639.98px) {
    .progress ol {
      grid-template-columns: repeat(2, 1fr);
    }
  }
</style>
