<script lang="ts">
  import { t } from "$lib/i18n/index.svelte";
  import { errorMessage, toastMessage, type AppErrorView } from "$lib/errors";
  import HelpLink from "$lib/components/HelpLink.svelte";
  import { onDestroy, onMount } from "svelte";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import Icon from "$lib/icons/Icon.svelte";
  import HeroRegion from "$lib/illustrations/HeroRegion.svelte";
  import ActiveModelWarning from "$lib/components/ActiveModelWarning.svelte";
  import PinnedRegions from "$lib/components/PinnedRegions.svelte";
  import { getAppInfo, LANG_NATIVE, openWindowsLanguageSettings, type AppInfo } from "$lib/api";
  import { modelsApi, type ModelView } from "$lib/models";
  import { REGION_EVENT, regionApi, type RegionState } from "$lib/region-api";
  import { settings, settingsApi, type ShortcutIssue } from "$lib/settings.svelte";
  import { formatAccelerator } from "$lib/shortcut-format";
  import ResultCard from "$lib/components/ResultCard.svelte";
  import { openAnalysis } from "$lib/nav";
  import StatusPill from "$lib/components/StatusPill.svelte";
  import ContextPanel from "$lib/components/ContextPanel.svelte";
  import AiNotice from "$lib/components/AiNotice.svelte";
  import { contextApi } from "$lib/translation-context";
  import StableLabel from "$lib/components/StableLabel.svelte";
  import Segmented from "$lib/components/Segmented.svelte";
  import {
    aiNotice,
    holdControl,
    permissionGuide,
    pipeline,
    pipelineApi,
    type StartError,
  } from "$lib/pipeline.svelte";
  import { power } from "$lib/power.svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { goto } from "$app/navigation";
  import { toast } from "$lib/toast.svelte";
  import { clipboardWrite, copyFailedMessage } from "$lib/clipboard";
  import { COPIED_MS } from "$lib/copy-feedback.svelte";

  const AI_BANNER_KEY = "flashtrans.ai-notice-dismissed";
  let permission = $state<"granted" | "denied">("granted");
  /** The user opened System Settings from the guide (memory only, AC-002-13). */
  let openedSettings = $state(false);
  let restarting = $state(false);
  let ramWarning = $state<AppErrorView | null>(null);
  let ocrWarning = $state<AppErrorView[] | null>(null);
  const ramText = $derived(ramWarning ? errorMessage(ramWarning) : null);
  const ocrText = $derived(ocrWarning?.length ? ocrWarning.map(errorMessage).join(" ") : null);
  let copied = $state<{ index: number; kind: "source" | "translation" } | null>(null);
  let copiedTimer: ReturnType<typeof setTimeout> | null = null;
  let aiBanner = $state(true);

  let info = $state<AppInfo | null>(null);
  let error = $state<string | null>(null);
  let models = $state<ModelView[]>([]);
  let region = $state<RegionState | null>(null);
  let issues = $state<ShortcutIssue[]>([]);

  const activeOcr = $derived(models.find((m) => m.kind === "ocr" && m.active) ?? null);
  const activeTranslate = $derived(models.find((m) => m.kind === "translate" && m.active) ?? null);
  const selectIssue = $derived(issues.find((i) => i.action === "select_region") ?? null);
  const toggleKeys = $derived(
    info && settings.value ? formatAccelerator(settings.value.shortcuts.toggle_translate, info.os) : [],
  );
  /** SPEC-040: reading text only never uses the overlay, so the floating window applies. */
  const ocrOnly = $derived(settings.value?.translate.ocr_only === true);
  const floatWanted = $derived(
    (settings.value?.translate.display === "panel" || ocrOnly) && settings.value?.overlay.float_window,
  );
  /** Dịch / Chỉ đọc chữ (SPEC-040 AC-040-02): one `settings_update`, the core does the rest. */
  async function setOcrOnly(on: boolean) {
    try {
      await settings.update({ translate: { ocr_only: on } });
    } catch {
      toast.error(t("home.that_didn_t_work_try"), { key: "action-error" });
    }
  }
  $effect(() => {
    pipeline.setKeepMs(settings.value?.realtime.keep_result_ms ?? 1500);
  });

  const PIPELINE_ERROR_KEY = "pipeline-error";
  // AC-025-24: one toast when the loop enters `error`, none while it stays there
  // (the "already announced" flag lives in the store: leaving the page and coming
  // back must not raise it again).
  $effect(() => {
    const st = pipeline.state;
    if (pipeline.takeErrorAnnouncement()) {
      toast.error(
        toastMessage(st.reason ? "pipeline_stopped" : "pipeline_stopped_plain", { reason: st.reason }),
        {
          key: PIPELINE_ERROR_KEY,
          action: st.running ? undefined : { label: t("home.start_again"), run: toggle },
        },
      );
    }
  });

  /** AC-025-21: the buttons of a refused-start toast, from the error code. */
  function startErrorActions(reason: string) {
    // SPEC-003 AC-003-12 / 13: Windows can't read the source. Vietnamese has no
    // PaddleOCR fallback, so it only gets the settings button.
    if (reason.startsWith("ocr_unreadable_")) {
      return {
        action: {
          label: t("home.open_windows_language_settings"),
          run: () => void openWindowsLanguageSettings().catch(() => {}),
        },
        secondaryAction:
          reason === "ocr_unreadable_vi"
            ? undefined
            : { label: t("home.download_a_model"), run: () => goto("/models") },
      };
    }
    const action =
      reason === "no_region"
        ? { label: t("home.select_region"), run: () => act(regionApi.start) }
        : reason.startsWith("missing_")
          ? { label: t("home.download_a_model"), run: () => goto("/models") }
          : undefined;
    // SPEC-040 AC-044: no translation model yet — reading text needs none.
    const secondaryAction =
      reason === "missing_translate_model" ? { label: t("ocr_only.use"), run: useOcrOnly } : undefined;
    return { action, secondaryAction };
  }

  /** AC-025-21: a refused start becomes a toast, with the matching action. */
  function showStartError(e: StartError) {
    toast.error(errorMessage({ code: e.reason }), {
      key: `start-${e.reason}`,
      ...startErrorActions(e.reason),
    });
  }

  // Same buttons for a refusal from the shortcut / tray (toast://show from Rust).
  $effect(() => {
    toast.setEventActions((code) => startErrorActions(code));
    return () => toast.setEventActions(null);
  });

  /** "Dùng Chỉ đọc chữ" on the refused-start toast: switch the mode on, then start once. */
  async function useOcrOnly() {
    try {
      await settings.update({ translate: { ocr_only: true } });
    } catch {
      toast.error(t("home.that_didn_t_work_try"), { key: "action-error" });
      return;
    }
    await begin();
  }

  // AC-002-22: a shortcut / tray start without permission opens the guide here.
  $effect(() => {
    if (permissionGuide.required) {
      permission = "denied";
      permissionGuide.consume();
    }
  });

  // The dev build's permission goes to the terminal: restarting would not help (AC-002-21).
  const canRestart = $derived(!info?.dev_unbundled);
  const showRestart = $derived(openedSettings && canRestart);

  async function openPermissionSettings() {
    await pipelineApi.openPermissionSettings();
    openedSettings = true;
  }

  /** AC-002-14: one restart request; the button waits. */
  async function restartApp() {
    if (restarting) return;
    restarting = true;
    try {
      await pipelineApi.restartApp();
    } catch {
      restarting = false;
      toast.error(t("home.couldn_t_restart_quit_and"), { key: "restart-failed" });
    }
  }

  /** AC-002-18 / 019: "Thử lại" checks the permission once. */
  async function retryPermission() {
    permission = await pipelineApi.permissionStatus().catch(() => "denied" as const);
    if (permission === "denied") {
      openedSettings = true;
      toast.error(t("home.screen_recording_permission_hasn_t"), {
        key: "permission-denied",
        action: canRestart ? { label: t("home.restart"), run: restartApp } : undefined,
      });
      return;
    }
    await begin();
  }

  /** Translating or frozen: the main button pauses (SPEC-039 AC-039-53, 61). */
  const active = $derived(pipeline.running || pipeline.held);
  const holdAccel = $derived(settings.value?.shortcuts?.hold_translation);
  const hold = $derived(
    holdControl(
      pipeline.state.status,
      pipeline.state.running,
      !!pipeline.result,
      info && holdAccel ? formatAccelerator(holdAccel, info.os).join(info.os === "macos" ? "" : "+") : "",
    ),
  );

  async function toggle() {
    if (!active && info?.os === "macos") {
      permission = await pipelineApi.permissionStatus().catch(() => "granted" as const);
      if (permission === "denied") {
        // The guide stays; the toast confirms that Retry still fails (AC-025-22).
        toast.error(t("home.no_screen_recording_permission_follow"), {
          key: "permission-denied",
        });
        return;
      }
    }
    await begin();
  }

  async function begin() {
    if (!active) {
      [ramWarning, ocrWarning] = await Promise.all([
        invoke<AppErrorView | null>("translate_ram_warning").catch(() => null),
        invoke<AppErrorView[] | null>("ocr_capability_warning").catch(() => null),
      ]);
    }
    const err = await pipeline.toggle();
    if (err) showStartError(err);
  }

  async function copyHistory(i: number, text: string, kind: "source" | "translation") {
    try {
      await clipboardWrite(text);
    } catch {
      toast.error(copyFailedMessage(), { key: "copy-failed" });
      return;
    }
    copied = { index: i, kind };
    if (copiedTimer) clearTimeout(copiedTimer);
    copiedTimer = setTimeout(() => (copied = null), COPIED_MS);
  }

  function dismissAiBanner() {
    aiBanner = false;
    try {
      localStorage.setItem(AI_BANNER_KEY, "1");
    } catch {
      /* storage unavailable */
    }
  }

  const shortcutKeys = $derived(
    info && settings.value ? formatAccelerator(settings.value.shortcuts.select_region, info.os) : [],
  );

  const unlisten: UnlistenFn[] = [];

  /** The `edit_context` shortcut without a region: show the context box and focus it (AC-038-93). */
  let showContext = $state(false);
  let focusSignal = $state(0);
  function wantContextFocus() {
    showContext = true;
    focusSignal += 1;
  }

  onMount(async () => {
    try {
      aiBanner = localStorage.getItem(AI_BANNER_KEY) !== "1";
    } catch {
      /* storage unavailable */
    }
    try {
      info = await getAppInfo();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      return;
    }
    unlisten.push(await listen<RegionState>(REGION_EVENT, ({ payload }) => (region = payload)));
    const [m, r, d] = await Promise.allSettled([
      modelsApi.list(),
      regionApi.get(),
      settingsApi.diagnostics(),
    ]);
    if (m.status === "fulfilled") models = m.value.models;
    if (r.status === "fulfilled") region = r.value;
    if (d.status === "fulfilled") issues = d.value.shortcut_issues;
    pipeline.connect().catch(() => {});
    power.connect().catch(() => {});
    // Page already open: the event; page just opened: the request Rust is holding (no timing guess).
    void contextApi
      .onFocusPanel(() => {
        wantContextFocus();
        void contextApi.takeFocusRequest().catch(() => {});
      })
      .then((u) => unlisten.push(u))
      .catch(() => {});
    void contextApi
      .takeFocusRequest()
      .then((asked) => asked && wantContextFocus())
      .catch(() => {});
  });
  onDestroy(() => {
    unlisten.forEach((u) => u());
    pipeline.disconnect();
    power.disconnect();
  });

  async function act(fn: () => Promise<unknown>) {
    try {
      const out = await fn();
      if (out && typeof out === "object" && "status" in out) region = out as RegionState;
    } catch {
      toast.error(t("home.that_didn_t_work_try"), { key: "action-error" });
    }
  }
</script>

<div class="page">
  {#if error}
    <div role="alert" class="alert error">{t("home.can_t_connect_to_the", { error })}</div>
  {:else}
    <div>
      {#if info}
        <span class="eyebrow" data-testid="languages">
          {info.languages.map((l) => LANG_NATIVE[l] ?? l).join(" · ")}
        </span>
      {/if}
      <h1>{region?.region ? t("onboarding.region") : t("home.translate_any_region_of_the")}</h1>
      <p class="sub">
        {region?.region ? t("home.the_orange_frame_marks_this") : t("home.select_a_region_subtitles_a")}
      </p>
      {#if settings.value}
        <div class="mode" data-testid="mode-switch">
          <Segmented
            radio
            label={t("home.translate_any_region_of_the")}
            value={ocrOnly ? "ocr" : "translate"}
            options={[
              { value: "translate", label: t("models.translate") },
              { value: "ocr", label: t("tray.ocr_only") },
            ]}
            onchange={(v) => void setOcrOnly(v === "ocr")}
          />
        </div>
      {/if}
    </div>

    {#if selectIssue}
      <div class="alert warn" data-testid="shortcut-issue">
        {t("pinned_regions.shortcut")}
        <span class="kbd">
          {#each shortcutKeys as k (k)}<kbd>{k}</kbd>{/each}
        </span>
        {t("home.is_being_used_by_another")}
        <a href="/settings">{t("app_shell.settings")}</a>.
      </div>
    {/if}
    {#if region?.status === "invalid"}
      <div class="alert warn" data-testid="region-invalid">
        {t("home.the_screen_that_held_the")}
      </div>
    {/if}
    <ActiveModelWarning {models} />
    {#if aiBanner}
      <div class="alert warn ai" data-testid="ai-banner">
        <Icon name="alert" size={16} />
        <span>
          <b>{aiNotice()}</b>
          {t("home.translations_and_analysis_come_from")}
        </span>
        <button class="x" aria-label={t("home.dismiss_the_reminder")} onclick={dismissAiBanner}>
          <Icon name="close" size={14} />
        </button>
      </div>
    {/if}
    {#if permission === "denied"}
      <div class="alert warn" data-testid="permission-guide">
        <b>{t("home.screen_recording_permission_is_needed")}</b>
        <ol>
          <li>{t("home.click")} <b>{t("home.open_system_settings")}</b> {t("home.below")}</li>
          <li>{t("home.go_to_privacy_amp_security")} <b>FlashTransAI</b>.</li>
          <li>
            {#if showRestart}
              {t("home.after_turning_on_flashtransai_click")} <b>{t("home.restart_flashtransai")}</b>.
            {:else}
              {t("home.reopen_flashtransai_macos_may_ask")}
            {/if}
          </li>
        </ol>
        <p class="help-line"><HelpLink slug="permissions" /></p>
        {#if info?.dev_unbundled}
          <p class="dev-note" data-testid="permission-dev-note">
            {t("home.dev_build_macos_grants_the")} <b>{t("home.terminal_app")}</b>
            {t("home.that_is_running")} <code>{t("home.pnpm_tauri_dev")}</code>
            {t("home.terminal_iterm_vs_code_turn")}
          </p>
        {/if}
        <button class="btn" onclick={openPermissionSettings}>{t("home.open_system_settings")}</button>
        {#if showRestart}
          <button class="btn primary" onclick={restartApp} disabled={restarting} data-testid="restart-app">
            {restarting ? t("home.restarting") : t("home.restart_flashtransai")}
          </button>
        {/if}
        <button class="btn" onclick={retryPermission}>{t("common.try_again")}</button>
      </div>
    {/if}
    {#if ocrText}
      <div class="alert warn" data-testid="ocr-warning">{ocrText}</div>
    {/if}
    {#if ramText}
      <div class="alert warn" data-testid="ram-warning">{ramText}</div>
    {/if}

    {#if region?.region}
      <section class="card region" data-testid="region-card">
        <div class="thumb" aria-hidden="true">
          <svg viewBox="0 0 150 90" width="100%" height="100%">
            <rect x="8" y="8" width="134" height="74" rx="6" class="t-screen" />
            <rect x="28" y="54" width="94" height="16" rx="3" class="t-sel" />
            <rect x="36" y="59" width="78" height="6" rx="3" class="t-text" />
          </svg>
        </div>
        <div class="info">
          <div class="size">{t("home.px", { width: region.region.width, height: region.region.height })}</div>
          <div class="chips">
            <span class="chip">
              <Icon name="monitor" size={14} /><span
                class="truncate-id"
                title={`${region.region.monitor_name} · ${region.region.scale_factor}×`}
              >
                {region.region.monitor_name} · {region.region.scale_factor}×
              </span>
            </span>
            <span class="chip">{t("home.position", { x: region.region.x, y: region.region.y })}</span>
          </div>
          <div class="run">
            <button
              class="btn primary"
              onclick={toggle}
              data-testid="toggle-translate"
              disabled={region.status !== "valid"}
            >
              <Icon name={active ? "pause" : "play"} size={16} />
              <StableLabel
                text={active ? t("model_card.pause") : t("home.start_translating")}
                options={[t("home.start_translating"), t("model_card.pause")]}
              />
              {#if toggleKeys.length}
                <span class="kbd light">
                  {#each toggleKeys as k (k)}<kbd>{k}</kbd>{/each}
                </span>
              {/if}
            </button>
            <!-- SPEC-039 AC-039-61: freeze / resume next to start / pause, same rules as the bar. -->
            <button
              class="btn"
              class:on={hold.held}
              onclick={() => void pipeline.toggleHold()}
              data-testid="hold-translate"
              aria-pressed={hold.held}
              title={hold.title}
              disabled={hold.disabled}
            >
              <Icon name="snowflake" size={15} />{hold.label}
            </button>
            {#if pipeline.state.status === "error" && !pipeline.running}
              <button class="btn" onclick={toggle} data-testid="restart">
                <Icon name="refresh" size={15} />{t("home.start_again")}
              </button>
            {/if}
            {#if pipeline.state.reason === "sandbox_unavailable"}
              <!-- SPEC-027 AC-027-14: the model cannot run isolated; say why in Settings. -->
              <a class="btn" href="/settings#security" data-testid="sandbox-details">
                {t("dict.view_details")}
              </a>
            {/if}
            {#if (pipeline.running || pipeline.held) && floatWanted}
              <button class="btn" onclick={() => pipelineApi.showFloat()} data-testid="show-float">
                <Icon name="overlay" size={15} />{t("home.show_floating_window")}
              </button>
            {/if}
            <StatusPill state={pipeline.state} {ocrOnly} device={pipeline.modelDevice} />
            {#if power.info?.saver_active}
              <span class="saver" data-testid="saver-badge" title={t("home.lower_the_capture_rate_and")}>
                <Icon name="power" size={13} />{t("home.battery_saver")}
              </span>
            {/if}
          </div>
        </div>
        <div class="btns">
          <button class="btn primary" onclick={() => act(regionApi.start)}>
            <Icon name="region" size={16} />{t("home.select_again")}
          </button>
          <button
            class="btn"
            data-testid="region-edit"
            disabled={region.status !== "valid"}
            title={region.status === "valid"
              ? t("home.drag_the_handles_move_the")
              : t("home.the_screen_that_held_the_2")}
            onclick={() => act(regionApi.edit)}
          >
            <Icon name="scan" size={16} />{t("home.adjust_region")}
          </button>
          {#if region.status !== "valid"}
            <span class="edit-note" data-testid="region-edit-note">
              {t("home.the_screen_that_held_the_2")}
            </span>
          {/if}
          <button
            class="btn"
            data-testid="frame-toggle"
            onclick={() => act(() => regionApi.setFrameVisible(!region?.frame_visible))}
          >
            <Icon name={region.frame_visible ? "eye-off" : "eye"} size={16} />
            <StableLabel
              text={region.frame_visible ? t("home.hide_frame") : t("home.show_frame")}
              options={[t("home.hide_frame"), t("home.show_frame")]}
            />
          </button>
          <button class="btn danger" onclick={() => act(regionApi.clear)}>
            <Icon name="trash" size={16} />{t("home.clear_region")}
          </button>
        </div>
      </section>
    {:else}
      <section class="card hero">
        <div>
          <button class="cta" onclick={() => act(regionApi.start)}>
            <Icon name="region" stroke={1.9} />
            {t("home.select_region_2")}
          </button>
          {#if shortcutKeys.length}
            <div class="hint" data-testid="shortcut-hint">
              {t("home.or_press")}
              <span class="kbd">
                {#each shortcutKeys as k (k)}<kbd>{k}</kbd>{/each}
              </span>
              {t("home.anywhere")}
            </div>
          {/if}
          <div class="steps">
            <span><i>1</i>{t("home.select_a_region")}</span><span><i>2</i>{t("home.read_text")}</span><span>
              <i>3</i>{t("home.show_translation")}
            </span>
          </div>
        </div>
        <HeroRegion />
      </section>
    {/if}

    {#if pipeline.result}
      <ResultCard
        result={pipeline.result}
        loadingModel={pipeline.modelState === "loading"}
        onretranslate={() => pipelineApi.retranslate()}
        onanalyze={pipeline.result.source === "ja" ? (t) => openAnalysis(t) : undefined}
      />
    {/if}

    <PinnedRegions
      current={region?.status === "valid" ? (region?.region ?? null) : null}
      canPin={region?.status === "valid" && !!region?.region}
      os={info?.os ?? "macos"}
      shortcuts={settings.value?.shortcuts.pinned_regions ?? true}
    />

    {#if region?.region || showContext}
      <ContextPanel {focusSignal} />
    {/if}

    {#if pipeline.history.length}
      <section class="card history" data-testid="history">
        <h2>{t("home.recent")}</h2>
        <AiNotice compact />
        <ul>
          {#each pipeline.history as h, i (h.original)}
            <li>
              <button
                class="src"
                data-testid="history-copy-source"
                aria-label={copied?.index === i && copied.kind === "source"
                  ? t("result_card.copied")
                  : t("result_card.copy_original_text")}
                title={t("result_card.copy_original_text")}
                onclick={() => copyHistory(i, h.original, "source")}
              >
                <Icon name={copied?.index === i && copied.kind === "source" ? "check" : "copy"} size={14} />
              </button>
              <button
                class="main"
                data-testid="history-copy-translation"
                onclick={() => copyHistory(i, h.translation, "translation")}
                title={t("home.click_to_copy_the_translation")}
              >
                <span class="o" lang={h.source ?? undefined}>{h.original}</span>
                <span class="t">{h.translation}</span>
                {#if copied?.index === i && copied.kind === "translation"}<span class="copied" role="status">
                    {t("result_card.copied")}
                  </span>{/if}
              </button>
            </li>
          {/each}
        </ul>
      </section>
    {/if}

    <div class="stats">
      {#each [{ label: t("home.ocr_model"), icon: "scan" as const, model: activeOcr }, { label: t("home.translation_model"), icon: "translate" as const, model: activeTranslate }] as s (s.label)}
        <div class="card stat" class:missing={!s.model} data-testid="status-card">
          <div class="ic"><Icon name={s.icon} /></div>
          <div class="txt">
            <div class="lbl">{s.label}</div>
            <div class="val truncate-id" title={s.model ? s.model.name : undefined}>
              {s.model ? s.model.name : t("home.none")}
            </div>
          </div>
          <a href="/models">
            {s.model ? t("home.change") : t("home.download_a_model")}<Icon
              name="arrow-right"
              size={14}
              stroke={2}
            />
          </a>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .saver {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 10px;
    border-radius: 999px;
    font-size: 12px;
    font-weight: 600;
    background: var(--teal-soft);
    color: var(--teal-ink);
  }
  .mode {
    margin-top: 12px;
    max-width: 360px;
  }
  /* A fixed line height: the page layout must not depend on the device scale (AC-028-37). */
  .mode :global(button) {
    line-height: 18px;
  }
  /* The border as an outline: a 1 px border snaps to device pixels and would shift the cards below. */
  .mode :global(.seg) {
    border: 0;
    outline: 1px solid var(--line);
    outline-offset: -1px;
  }
  .run {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-top: 10px;
  }
  .kbd.light kbd {
    background: color-mix(in srgb, var(--primary-fg) 18%, transparent);
    color: inherit;
    border-color: transparent;
  }
  .ai {
    display: flex;
    gap: 8px;
    align-items: flex-start;
  }
  .ai span {
    flex: 1;
  }
  .ai .x {
    background: none;
    border: 0;
    color: inherit;
    cursor: pointer;
    padding: 2px;
  }
  .history {
    padding: 16px 18px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .history h2 {
    margin: 0;
    font-size: 15px;
  }
  .history ul {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 280px;
    overflow: auto;
  }
  .history li {
    display: flex;
    align-items: stretch;
    border-bottom: 1px solid var(--line);
  }
  .history li .src {
    flex: none;
    width: 28px;
    min-width: 24px;
    min-height: 24px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    background: none;
    border: 0;
    color: var(--muted);
    cursor: pointer;
  }
  .history li .src:hover {
    background: var(--surface-2);
    color: var(--ink);
  }
  .history li .main {
    flex: 1;
    min-width: 0;
    text-align: left;
    font: inherit;
    background: none;
    border: 0;
    padding: 7px 4px;
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
    cursor: pointer;
    color: var(--ink);
  }
  .history li .main:hover {
    background: var(--surface-2);
  }
  .history .o {
    color: var(--ink-2);
    font-size: 13px;
  }
  .history .o:lang(ja) {
    font-family: var(--font-jp);
  }
  .history li .main {
    position: relative;
  }
  .history .copied {
    position: absolute;
    right: 6px;
    top: 50%;
    transform: translateY(-50%);
    font-size: 12px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--teal-soft);
    color: var(--teal-ink);
  }
  .history .t {
    font-size: 13.5px;
    font-weight: 600;
  }
  .eyebrow {
    font-size: 12px;
    font-weight: 600;
    color: var(--amber-ink);
    background: var(--amber-soft);
    padding: 3px 10px;
    border-radius: 999px;
    display: inline-block;
    margin-bottom: 8px;
  }
  .hero {
    display: grid;
    grid-template-columns: minmax(260px, 1.1fr) minmax(0, 1fr);
    gap: 24px;
    align-items: center;
    padding: 24px;
    box-shadow: var(--shadow);
  }
  .cta {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    background: var(--primary-bg);
    color: var(--primary-fg);
    font: inherit;
    font-weight: 600;
    font-size: 15px;
    border: 0;
    border-radius: 12px;
    padding: 13px 18px;
    cursor: pointer;
  }
  .cta:hover {
    filter: brightness(1.1);
  }
  .hint {
    font-size: 12px;
    color: var(--muted);
    margin-top: 12px;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }
  .steps {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 14px;
    margin-top: 18px;
    font-size: 12px;
    color: var(--ink-2);
  }
  .steps span {
    display: flex;
    gap: 6px;
    align-items: center;
  }
  .steps i {
    font-style: normal;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--amber-soft);
    color: var(--amber-ink);
    font-weight: 700;
    font-size: 11px;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 16px;
  }
  .stat {
    padding: 16px 18px;
    display: flex;
    gap: 14px;
    align-items: center;
    min-width: 0;
  }
  .stat .ic {
    width: 40px;
    height: 40px;
    border-radius: 11px;
    display: grid;
    place-items: center;
    background: var(--surface-2);
    border: 1px solid var(--line);
    flex: none;
  }
  .txt {
    min-width: 0;
  }
  .lbl {
    font-size: 12px;
    color: var(--muted);
  }
  .val {
    font-weight: 600;
    font-size: 14px;
  }
  .stat.missing .val {
    color: var(--rose);
  }
  .stat a {
    margin-left: auto;
    font-size: 12px;
    font-weight: 600;
    color: var(--amber-ink);
    text-decoration: none;
    display: inline-flex;
    gap: 4px;
    align-items: center;
    flex: none;
    white-space: nowrap;
  }
  .region {
    display: grid;
    grid-template-columns: 150px minmax(0, 1fr) auto;
    gap: 18px;
    align-items: center;
    padding: 18px;
    box-shadow: var(--shadow);
  }
  .thumb {
    height: 96px;
    border-radius: 10px;
    background: var(--surface-2);
    border: 1px solid var(--line);
  }
  .t-screen {
    fill: var(--line);
  }
  .t-sel {
    fill: none;
    stroke: var(--amber);
    stroke-width: 2.5;
  }
  .t-text {
    fill: var(--ink-2);
  }
  .size {
    font-weight: 600;
    font-size: 15px;
    font-variant-numeric: tabular-nums;
  }
  .chips {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    margin-top: 8px;
  }
  .chip {
    font-size: 12px;
    border-radius: 999px;
    padding: 3px 10px;
    background: var(--surface-2);
    border: 1px solid var(--line);
    color: var(--ink-2);
    display: inline-flex;
    gap: 6px;
    align-items: center;
  }
  .dev-note {
    margin: 8px 0;
    font-size: 13px;
    color: var(--ink-2);
  }
  .info {
    min-width: 0;
  }
  .chip {
    max-width: 100%;
    min-width: 0;
  }
  .btns {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .edit-note {
    font-size: 12px;
    color: var(--ink-2);
    max-width: 180px;
  }
  .ai {
    min-width: 0;
  }
  .alert ol {
    padding-left: 20px;
  }
  .run .btn.on {
    background: var(--teal-soft);
    color: var(--teal-ink);
  }
  .alert .btn {
    margin: 2px 6px 2px 0;
  }
  .history .o,
  .history .t {
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  /* SPEC-028: medium (640-899) */
  @media (max-width: 899.98px) {
    .region {
      grid-template-columns: 150px minmax(0, 1fr);
    }
    .btns {
      grid-column: 1 / -1;
      flex-direction: row;
      flex-wrap: wrap;
      align-items: center;
    }
  }
  /* SPEC-028: narrow (<640) */
  @media (max-width: 639.98px) {
    .region {
      grid-template-columns: minmax(0, 1fr);
    }
    .thumb {
      display: none;
    }
    .hero {
      grid-template-columns: minmax(0, 1fr);
      gap: 16px;
      padding: 16px;
    }
    .hero :global(svg) {
      max-height: 180px;
    }
    .stats {
      grid-template-columns: minmax(0, 1fr);
    }
    .history li .main {
      grid-template-columns: minmax(0, 1fr);
      gap: 2px;
    }
  }
  a {
    color: var(--amber-ink);
  }
</style>
