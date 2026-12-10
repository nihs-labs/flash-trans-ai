<script lang="ts">
  import { t, formatNumber, loadLocale, type Locale } from "$lib/i18n/index.svelte";
  import { errorMessage } from "$lib/errors";
  import { onMount, type Component } from "svelte";
  import ConfirmDialog from "$lib/components/ConfirmDialog.svelte";
  import NetworkSection from "$lib/components/NetworkSection.svelte";
  import PrivacySection from "$lib/components/PrivacySection.svelte";
  import TranslationCacheSetting from "$lib/components/TranslationCacheSetting.svelte";
  import SecuritySection from "$lib/components/SecuritySection.svelte";
  import BugReportDialog from "$lib/components/BugReportDialog.svelte";
  import ColorSetting from "$lib/components/ColorSetting.svelte";
  import ComputeDeviceSetting from "$lib/components/ComputeDeviceSetting.svelte";
  import Segmented from "$lib/components/Segmented.svelte";
  import StableLabel from "$lib/components/StableLabel.svelte";
  import ShortcutRecorder from "$lib/components/ShortcutRecorder.svelte";
  import Slider from "$lib/components/Slider.svelte";
  import Icon from "$lib/icons/Icon.svelte";
  import { FRAME_COLORS, OVERLAY_BG_COLORS, OVERLAY_PAIRS, OVERLAY_TEXT_COLORS } from "$lib/design/palette";
  import { contrastWarning, normalizeHex, tokenHex } from "$lib/design/user-colors";
  import { uiLanguageOptions } from "$lib/i18n/ui-language";
  import { getAppInfo, LANG_LABELS, type AppInfo, type LangCode } from "$lib/api";
  import { backgroundApi, type BackgroundStatus } from "$lib/background";
  import { compute } from "$lib/compute.svelte";
  import { distribution } from "$lib/distribution.svelte";
  import { overlayApi } from "$lib/overlay.svelte";
  import { power, powerLine } from "$lib/power.svelte";
  import {
    settings,
    settingsApi,
    settingsErrorMessage,
    type DeepPartial,
    type Settings,
    type ShortcutIssue,
    type SourceLang,
  } from "$lib/settings.svelte";
  import { formatAccelerator } from "$lib/shortcut-format";

  let info = $state<AppInfo | null>(null);
  let reportOpen = $state(false);
  let recovered = $state(false);
  let saved = $state(false);
  let errors = $state<Record<string, string>>({});
  let confirmReset = $state(false);
  let confirmHistoryOff = $state(false);
  /** SPEC-007 AC-007-08: false = the overlay is hidden around each capture (flicker). */
  let overlayExcluded = $state<boolean | null>(null);
  /** SPEC-020: tray availability and the OS autostart entry (the OS is the truth, AC-020-09). */
  let bgStatus = $state<BackgroundStatus | null>(null);
  /** Shortcuts the OS refused to register (AC-008-20). */
  let issues = $state<ShortcutIssue[]>([]);
  let savedTimer: ReturnType<typeof setTimeout> | null = null;

  const s = $derived(settings.value);

  // SPEC-036: colours being chosen but not saved yet drive the preview and the warning.
  let draft = $state<{ frame: string | null; bg: string | null; fg: string | null }>({
    frame: null,
    bg: null,
    fg: null,
  });
  // Theme defaults as codes; the theme is read so they follow a theme change.
  const defaults = $derived.by(() => {
    void s?.appearance.theme;
    return {
      frame: tokenHex("--amber"),
      bg: tokenHex("--ink"),
      fg: tokenHex("--on-ink"),
    };
  });
  const effBg = $derived(draft.bg ?? (normalizeHex(s?.overlay.bg_color ?? "") || null));
  const effFg = $derived(draft.fg ?? (normalizeHex(s?.overlay.text_color ?? "") || null));
  const contrastNote = $derived(
    contrastWarning(effBg ?? (tokenHex("--ink", "") || null), effFg ?? (tokenHex("--on-ink", "") || null)),
  );
  const LANGS: LangCode[] = ["vi", "en", "ja"];

  // SPEC-043: the Develop group is loaded only in debug builds (the build drops this branch).
  let DevSection = $state<Component | null>(null);
  onMount(() => {
    if (__FLASHTRANS_DEV_TOOLS__) {
      void import("$lib/dev/DevSection.svelte").then((m) => (DevSection = m.default));
    }
  });
  onMount(() => {
    power.connect().catch(() => {});
    return () => power.disconnect();
  });
  onMount(async () => {
    void distribution.load();
    settings.start().catch(() => {});
    const [i, d, o, b] = await Promise.allSettled([
      getAppInfo(),
      settingsApi.diagnostics(),
      overlayApi.captureSupport(),
      backgroundApi.status(),
    ]);
    if (b.status === "fulfilled") bgStatus = b.value;
    if (i.status === "fulfilled") info = i.value;
    if (d.status === "fulfilled") {
      recovered = d.value.recovered;
      issues = d.value.shortcut_issues;
    }
    if (o.status === "fulfilled" && o.value) overlayExcluded = o.value.excluded;
  });

  async function refreshIssues() {
    try {
      issues = (await settingsApi.diagnostics()).shortcut_issues;
    } catch {
      /* keep what we had */
    }
  }

  /** AC-008-20: "Phím ⌘⇧H đang bị app khác dùng" for the optional actions. */
  function takenWarning(
    action:
      | "toggle_frame"
      | "clear_region"
      | "copy_source"
      | "copy_translation"
      | "edit_context"
      | "hold_translation"
      | "toggle_ocr_only",
  ): string | null {
    const issue = issues.find((i) => i.action === action);
    if (!issue) return null;
    return t("settings.the_key_is_used_by", {
      v: formatAccelerator(issue.accelerator, info?.os ?? "macos").join(" "),
    });
  }

  async function save(key: string, patch: DeepPartial<Settings>): Promise<string | null> {
    try {
      await settings.update(patch);
      if (key.startsWith("shortcuts.")) refreshIssues();
      const { [key]: _, ...rest } = errors;
      errors = rest;
      saved = true;
      if (savedTimer) clearTimeout(savedTimer);
      savedTimer = setTimeout(() => (saved = false), 2000);
      return null;
    } catch (e) {
      const msg = settingsErrorMessage(e);
      errors = { ...errors, [key]: msg };
      return msg;
    }
  }

  // SPEC-030 AC-030-50: the set of the new language loads before the setting is saved, so the
  // settings never point at a language that cannot be shown.
  let uiLangSeq = 0;
  async function saveUiLanguage(v: Locale) {
    const seq = ++uiLangSeq;
    try {
      await loadLocale(v);
    } catch {
      if (seq !== uiLangSeq) return;
      errors = {
        ...errors,
        "appearance.ui_language": errorMessage({ code: "ui_language_load_failed", params: { lang: v } }),
      };
      return;
    }
    // A newer choice was made while this set was loading: only the newest one is saved.
    if (seq !== uiLangSeq) return;
    await save("appearance.ui_language", { appearance: { ui_language: v } });
  }

  function setTarget(target: LangCode) {
    if (s && s.translate.source !== "auto" && s.translate.source === target) {
      errors = { ...errors, "translate.target": t("settings.the_target_language_must_differ") };
      return;
    }
    save("translate.target", { translate: { target } });
  }

  function setSource(source: SourceLang) {
    if (s && source !== "auto" && source === s.translate.target) {
      errors = { ...errors, "translate.target": t("settings.the_target_language_must_differ") };
      return;
    }
    save("translate.source", { translate: { source } });
  }

  async function doReset() {
    confirmReset = false;
    try {
      await settings.reset();
      refreshIssues();
      errors = {};
      saved = true;
    } catch (e) {
      errors = { ...errors, reset: settingsErrorMessage(e) };
    }
  }

  // SPEC-009 AC-009-06: turning history off wipes it, so ask first.
  function setHistory(on: boolean) {
    if (on) save("history.enabled", { history: { enabled: true } });
    else confirmHistoryOff = true;
  }

  async function historyOff() {
    confirmHistoryOff = false;
    await save("history.enabled", { history: { enabled: false } });
  }

  // SPEC-020 AC-020-09: register / remove the OS autostart entry, show what the OS says.
  async function setLaunchAtLogin(on: boolean) {
    try {
      const actual = await backgroundApi.setLaunchAtLogin(on);
      if (bgStatus) bgStatus = { ...bgStatus, launch_at_login: actual };
      const { [LAUNCH_KEY]: _, ...rest } = errors;
      errors = rest;
      saved = true;
      if (savedTimer) clearTimeout(savedTimer);
      savedTimer = setTimeout(() => (saved = false), 2000);
    } catch {
      errors = { ...errors, [LAUNCH_KEY]: t("settings.couldn_t_change_the_launch") };
    }
  }
  const LAUNCH_KEY = "background.launch_at_login";
  const isMac = $derived((bgStatus?.platform ?? info?.os) === "macos");
  const onOff = [
    {
      value: "on",
      get label() {
        return t("translation_cache_setting.on");
      },
    },
    {
      value: "off",
      get label() {
        return t("translation_cache_setting.off");
      },
    },
  ];

  const RETENTION = [7, 30, 90, 180, 365];
  /** `performance.unload_after_min` choices (SPEC-021 AC-021-42); 0 = never. */
  const UNLOAD = [0, 3, 5, 10, 30, 60];

  const ms = (v: number) => `${v} ms`;
  const fps = (v: number) => t("settings.per_second", { v });
  const sec = (v: number) =>
    v === 0 ? t("settings.don_t_keep") : t("pipeline.s", { v: formatNumber(v / 1000) });
  const sent = (v: number) => (v === 0 ? t("settings.don_t_use") : t("settings.sentences", { count: v }));
  const pct = (v: number) => `${v} %`;
  const threads = (v: number) => (v === 0 ? t("settings.auto") : t("settings.threads", { count: v }));
</script>

<div class="page">
  <header class="head">
    <div>
      <h1>{t("app_shell.settings")}</h1>
      <p class="sub">{t("settings.tune_the_translation_speed_and")}</p>
    </div>
    <span class="saved" class:show={saved} aria-live="polite" data-testid="saved">
      {#if saved}<Icon name="check" size={16} stroke={2} />{t("network_section.saved")}{/if}
    </span>
  </header>

  {#if recovered}
    <div class="alert warn" data-testid="settings-recovered">
      {t("settings.the_settings_were_damaged_and")}
    </div>
  {/if}

  {#if s}
    <section class="set">
      <h2><Icon name="translate" size={18} />{t("models.translate")}</h2>
      <div class="row">
        <div>
          <div class="t">{t("settings.source_language")}</div>
          <div class="d">{t("settings.the_language_of_the_text")}</div>
        </div>
        <select
          class="box"
          aria-label={t("settings.source_language")}
          value={s.translate.source}
          onchange={(e) => setSource((e.currentTarget as HTMLSelectElement).value as SourceLang)}
        >
          <option value="auto">{t("settings.auto_detect")}</option>
          {#each LANGS as l (l)}<option value={l}>{LANG_LABELS[l]}</option>{/each}
        </select>
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.target_language")}</div>
          <div class="d">{t("settings.the_language_of_the_translation")}</div>
          {#if errors["translate.target"]}<p class="err" role="alert">{errors["translate.target"]}</p>{/if}
        </div>
        <select
          class="box"
          aria-label={t("settings.target_language")}
          value={s.translate.target}
          onchange={(e) => setTarget((e.currentTarget as HTMLSelectElement).value as LangCode)}
        >
          {#each LANGS as l (l)}<option value={l}>{LANG_LABELS[l]}</option>{/each}
        </select>
      </div>
      <div class="row">
        <div>
          <div class="t">{t("ocr_only.title")}</div>
          <div class="d">{t("ocr_only.desc")}</div>
          {#if errors["translate.ocr_only"]}<p class="err" role="alert">
              {errors["translate.ocr_only"]}
            </p>{/if}
        </div>
        <Segmented
          label={t("ocr_only.title")}
          value={s.translate.ocr_only ? "on" : "off"}
          options={[
            { value: "on", label: t("translation_cache_setting.on") },
            { value: "off", label: t("translation_cache_setting.off") },
          ]}
          onchange={(v) => save("translate.ocr_only", { translate: { ocr_only: v === "on" } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.display")}</div>
          <div class="d">{t("settings.show_in_the_app_s")}</div>
        </div>
        <Segmented
          label={t("settings.display")}
          value={s.translate.display}
          options={[
            { value: "panel", label: t("settings.result_panel") },
            { value: "overlay", label: t("settings.overlay") },
          ]}
          onchange={(v) => save("translate.display", { translate: { display: v } })}
        />
        {#if s.translate.ocr_only}
          <!-- SPEC-040 AC-040-23: the choice stays saved, it just does not apply meanwhile. -->
          <p class="note" role="status" data-testid="overlay-ocr-only-note">
            {t("ocr_only.not_overlay")}
          </p>
        {/if}
        {#if s.translate.display === "overlay" && overlayExcluded === false}
          <p class="warn" role="status" data-testid="overlay-flicker-warning">
            <Icon name="alert" size={14} />
            <span>
              {t("settings.overlay_mode_may_flicker_on")}
              <button
                type="button"
                class="link"
                onclick={() => save("translate.display", { translate: { display: "panel" } })}
              >
                {t("settings.use_the_result_panel")}
              </button>
            </span>
          </p>
        {/if}
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.floating_result_window")}</div>
          <div class="d">{t("settings.shows_the_translation_right_below")}</div>
        </div>
        <Segmented
          label={t("settings.floating_result_window")}
          value={s.overlay.float_window ? "on" : "off"}
          options={[
            { value: "on", label: t("translation_cache_setting.on") },
            { value: "off", label: t("translation_cache_setting.off") },
          ]}
          onchange={(v) => save("overlay.float_window", { overlay: { float_window: v === "on" } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.original_text_in_the_floating")}</div>
          <div class="d">{t("settings.also_shows_the_original_text")}</div>
        </div>
        <Segmented
          label={t("settings.original_text_in_the_floating")}
          value={s.overlay.float_show_original ? "on" : "off"}
          options={[
            { value: "on", label: t("settings.show") },
            { value: "off", label: t("settings.hide") },
          ]}
          onchange={(v) =>
            save("overlay.float_show_original", { overlay: { float_show_original: v === "on" } })}
        />
      </div>
    </section>

    <section class="set">
      <h2><Icon name="timer" size={18} />{t("settings.realtime_pacing")}</h2>
      <div class="row">
        <div>
          <div class="t">{t("settings.delay_before_translating")}</div>
          <div class="d">{t("settings.how_long_the_text_must")}</div>
        </div>
        <Slider
          label={t("settings.delay_before_translating")}
          value={s.realtime.debounce_ms}
          min={100}
          max={2000}
          step={50}
          format={ms}
          onsave={(v) => save("realtime.debounce_ms", { realtime: { debounce_ms: v } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.scan_rate")}</div>
          <div class="d">{t("settings.times_the_region_is_captured")}</div>
        </div>
        <Slider
          label={t("settings.scan_rate")}
          value={s.realtime.capture_fps}
          min={1}
          max={10}
          format={fps}
          onsave={(v) => save("realtime.capture_fps", { realtime: { capture_fps: v } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.change_detection_sensitivity")}</div>
          <div class="d">{t("settings.low_ignores_small_changes_such")}</div>
        </div>
        <Segmented
          label={t("settings.change_detection_sensitivity")}
          value={s.realtime.sensitivity}
          options={[
            { value: "low", label: t("settings.low") },
            { value: "medium", label: t("settings.medium") },
            { value: "high", label: t("settings.high") },
          ]}
          onchange={(v) => save("realtime.sensitivity", { realtime: { sensitivity: v } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.keep_translation")}</div>
          <div class="d">{t("settings.how_long_a_translation_stays")}</div>
        </div>
        <Slider
          label={t("settings.keep_translation")}
          value={s.realtime.keep_result_ms}
          min={0}
          max={5000}
          step={250}
          format={sec}
          onsave={(v) => save("realtime.keep_result_ms", { realtime: { keep_result_ms: v } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.context")}</div>
          <div class="d">{t("settings.number_of_earlier_sentences_sent")}</div>
        </div>
        <Slider
          label={t("settings.context")}
          value={s.realtime.context_sentences}
          min={0}
          max={3}
          format={sent}
          onsave={(v) => save("realtime.context_sentences", { realtime: { context_sentences: v } })}
        />
      </div>
    </section>

    <section class="set" class:muted={s.translate.display === "panel"} data-testid="overlay-group">
      <h2>
        <Icon name="overlay" size={18} />{t("settings.overlay_translation")}
        {#if s.translate.display === "panel"}<span class="note">
            {t("settings.only_used_when_showing_over")}
          </span>{/if}
      </h2>
      <div class="row">
        <div>
          <div class="t">{t("settings.font_size")}</div>
          <div class="d">{t("settings.relative_to_the_original_font")}</div>
        </div>
        <Slider
          label={t("settings.font_size")}
          value={s.overlay.font_scale}
          min={80}
          max={150}
          step={5}
          format={pct}
          onsave={(v) => save("overlay.font_scale", { overlay: { font_scale: v } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.background_opacity")}</div>
          <div class="d">{t("settings.the_background_behind_the_translation")}</div>
        </div>
        <Slider
          label={t("settings.background_opacity")}
          value={s.overlay.background_opacity}
          min={0}
          max={100}
          step={5}
          format={pct}
          onsave={(v) => save("overlay.background_opacity", { overlay: { background_opacity: v } })}
        />
      </div>
    </section>

    <section class="set">
      <h2><Icon name="keyboard" size={18} />{t("pinned_regions.shortcut")}</h2>
      <div class="row">
        <div>
          <div class="t">{t("home.select_region_2")}</div>
          <div class="d">{t("settings.works_even_when_the_app")}</div>
        </div>
        <ShortcutRecorder
          label={t("settings.shortcut_for_selecting_a_region")}
          value={s.shortcuts.select_region}
          os={info?.os ?? "macos"}
          onrecord={(a) => save("shortcuts.select_region", { shortcuts: { select_region: a } })}
        />
      </div>
      <div class="row">
        <div><div class="t">{t("settings.start_pause_translating")}</div></div>
        <ShortcutRecorder
          label={t("settings.shortcut_for_starting_pausing_translating")}
          value={s.shortcuts.toggle_translate}
          os={info?.os ?? "macos"}
          onrecord={(a) => save("shortcuts.toggle_translate", { shortcuts: { toggle_translate: a } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.hide_show_the_region_frame")}</div>
          <div class="d">{t("settings.only_hides_the_frame_outline")}</div>
          {#if takenWarning("toggle_frame")}<p class="warn" role="status">
              {takenWarning("toggle_frame")}
            </p>{/if}
        </div>
        <ShortcutRecorder
          label={t("settings.shortcut_for_hiding_showing_the")}
          value={s.shortcuts.toggle_frame}
          os={info?.os ?? "macos"}
          onrecord={(a) => save("shortcuts.toggle_frame", { shortcuts: { toggle_frame: a } })}
          onclear={() => save("shortcuts.toggle_frame", { shortcuts: { toggle_frame: "" } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.clear_region")}</div>
          <div class="d">{t("settings.clears_immediately_without_asking")}</div>
          {#if takenWarning("clear_region")}<p class="warn" role="status">
              {takenWarning("clear_region")}
            </p>{/if}
        </div>
        <ShortcutRecorder
          label={t("settings.shortcut_for_clearing_the_region")}
          value={s.shortcuts.clear_region}
          os={info?.os ?? "macos"}
          onrecord={(a) => save("shortcuts.clear_region", { shortcuts: { clear_region: a } })}
          onclear={() => save("shortcuts.clear_region", { shortcuts: { clear_region: "" } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("result_card.copy_original_text")}</div>
          <div class="d">{t("settings.copies_the_original_text_of")}</div>
          {#if takenWarning("copy_source")}<p class="warn" role="status">
              {takenWarning("copy_source")}
            </p>{/if}
        </div>
        <ShortcutRecorder
          label={t("settings.shortcut_for_copying_the_original")}
          value={s.shortcuts.copy_source}
          os={info?.os ?? "macos"}
          onrecord={(a) => save("shortcuts.copy_source", { shortcuts: { copy_source: a } })}
          onclear={() => save("shortcuts.copy_source", { shortcuts: { copy_source: "" } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("result_card.copy_translation")}</div>
          <div class="d">{t("settings.copies_the_translation_of_the")}</div>
          {#if takenWarning("copy_translation")}<p class="warn" role="status">
              {takenWarning("copy_translation")}
            </p>{/if}
        </div>
        <ShortcutRecorder
          label={t("settings.shortcut_for_copying_the_translation")}
          value={s.shortcuts.copy_translation}
          os={info?.os ?? "macos"}
          onrecord={(a) => save("shortcuts.copy_translation", { shortcuts: { copy_translation: a } })}
          onclear={() => save("shortcuts.copy_translation", { shortcuts: { copy_translation: "" } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.open_the_translation_context_box")}</div>
          <div class="d">{t("settings.opens_the_context_box_right")}</div>
          {#if takenWarning("edit_context")}<p class="warn" role="status">
              {takenWarning("edit_context")}
            </p>{/if}
        </div>
        <ShortcutRecorder
          label={t("settings.shortcut_for_opening_the_translation")}
          value={s.shortcuts.edit_context}
          os={info?.os ?? "macos"}
          onrecord={(a) => save("shortcuts.edit_context", { shortcuts: { edit_context: a } })}
          onclear={() => save("shortcuts.edit_context", { shortcuts: { edit_context: "" } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.hold_translation_shortcut")}</div>
          <div class="d">{t("settings.hold_translation_desc")}</div>
          {#if takenWarning("hold_translation")}<p class="warn" role="status">
              {takenWarning("hold_translation")}
            </p>{/if}
        </div>
        <ShortcutRecorder
          label={t("settings.hold_translation_shortcut")}
          value={s.shortcuts.hold_translation}
          os={info?.os ?? "macos"}
          onrecord={(a) => save("shortcuts.hold_translation", { shortcuts: { hold_translation: a } })}
          onclear={() => save("shortcuts.hold_translation", { shortcuts: { hold_translation: "" } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("ocr_only.shortcut")}</div>
          {#if takenWarning("toggle_ocr_only")}<p class="warn" role="status">
              {takenWarning("toggle_ocr_only")}
            </p>{/if}
        </div>
        <ShortcutRecorder
          label={t("ocr_only.shortcut")}
          value={s.shortcuts.toggle_ocr_only}
          os={info?.os ?? "macos"}
          onrecord={(a) => save("shortcuts.toggle_ocr_only", { shortcuts: { toggle_ocr_only: a } })}
          onclear={() => save("shortcuts.toggle_ocr_only", { shortcuts: { toggle_ocr_only: "" } })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.pinned_region_switch_keys")}</div>
          <div class="d">
            {t("settings.quickly_switches_to_a_pinned", {
              v: info?.os === "macos" || !info ? "⌘⌥1…9" : "Ctrl+Alt+1…9",
            })}
          </div>
          {#if errors["shortcuts.pinned_regions"]}<p class="err" role="alert">
              {errors["shortcuts.pinned_regions"]}
            </p>{/if}
        </div>
        <Segmented
          label={t("settings.pinned_region_switch_keys")}
          value={s.shortcuts.pinned_regions ? "on" : "off"}
          options={[
            { value: "on", label: t("translation_cache_setting.on") },
            { value: "off", label: t("translation_cache_setting.off") },
          ]}
          onchange={(v) => save("shortcuts.pinned_regions", { shortcuts: { pinned_regions: v === "on" } })}
        />
      </div>
    </section>

    <section class="set" data-testid="history-settings">
      <h2><Icon name="history" size={18} />{t("app_shell.history")}</h2>
      <div class="row">
        <div>
          <div class="t">{t("settings.save_translation_history_on_this")}</div>
          <div class="d">
            {t("settings.original_text_and_translations_are")}
          </div>
          {#if errors["history.enabled"]}<p class="err" role="alert">{errors["history.enabled"]}</p>{/if}
        </div>
        <Segmented
          label={t("settings.save_translation_history_on_this")}
          value={s.history.enabled ? "on" : "off"}
          options={[
            { value: "on", label: t("translation_cache_setting.on") },
            { value: "off", label: t("translation_cache_setting.off") },
          ]}
          onchange={(v) => setHistory(v === "on")}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.keep_history_for")}</div>
          <div class="d">{t("settings.older_entries_are_deleted_automatically")}</div>
        </div>
        <select
          class="box"
          aria-label={t("settings.keep_history_for")}
          value={s.history.retention_days}
          onchange={(e) =>
            save("history.retention_days", {
              history: { retention_days: Number((e.currentTarget as HTMLSelectElement).value) },
            })}
        >
          {#each RETENTION.includes(s.history.retention_days) ? RETENTION : [...RETENTION, s.history.retention_days].sort((a, b) => a - b) as d (d)}
            <option value={d}>{t("settings.days", { count: d })}</option>
          {/each}
        </select>
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.view_history")}</div>
          <div class="d">{t("settings.search_copy_or_delete_translated")}</div>
        </div>
        <a class="btn" href="/history" data-testid="open-history">{t("settings.open")}</a>
      </div>
    </section>

    <section class="set" data-testid="background-settings">
      <h2><Icon name="power" size={18} />{t("settings.run_in_background")}</h2>
      {#if bgStatus && !bgStatus.tray_available}
        <p class="warn" role="status" data-testid="tray-unavailable">
          {t("settings.this_computer_doesn_t_support")}
        </p>
      {/if}
      <div class="row">
        <div>
          <div class="t">{t("settings.run_in_the_background_when")}</div>
          <div class="d">
            {t("settings.background_hint", {
              where: isMac ? t("settings.menu_bar") : t("settings.system_tray"),
            })}
          </div>
          {#if errors["background.run_in_background"]}<p class="err" role="alert">
              {errors["background.run_in_background"]}
            </p>{/if}
        </div>
        <Segmented
          label={t("settings.run_in_the_background_when")}
          value={s.background.run_in_background ? "on" : "off"}
          options={onOff}
          onchange={(v) =>
            save("background.run_in_background", { background: { run_in_background: v === "on" } })}
        />
      </div>
      {#if distribution.isStore}
        <!-- SPEC-057 AC-057-16: the Microsoft Store build has no "open at login" switch. -->
        <p class="d" data-testid="autostart-unavailable">{t("store.autostart_unavailable")}</p>
      {:else}
        <div class="row">
          <div>
            <div class="t">{t("settings.open_flashtransai_at_startup")}</div>
            <div class="d">
              {t("settings.opens_hidden_in_the_tray")}
              <span data-testid="autostart-state">
                <StableLabel
                  text={bgStatus?.launch_at_login
                    ? t("settings.registered_with_the_system")
                    : t("settings.not_registered_with_the_system")}
                  options={[
                    t("settings.registered_with_the_system"),
                    t("settings.not_registered_with_the_system"),
                  ]}
                />
              </span>
            </div>
            {#if errors[LAUNCH_KEY]}<p class="err" role="alert">{errors[LAUNCH_KEY]}</p>{/if}
          </div>
          <Segmented
            label={t("settings.open_flashtransai_at_startup")}
            value={bgStatus?.launch_at_login ? "on" : "off"}
            options={onOff}
            onchange={(v) => setLaunchAtLogin(v === "on")}
          />
        </div>
      {/if}
      {#if isMac}
        <div class="row" data-testid="hide-dock-row">
          <div>
            <div class="t">{t("settings.hide_the_dock_icon_when")}</div>
            <div class="d">{t("settings.doesn_t_appear_in_the")}</div>
            {#if errors["background.hide_dock_icon"]}<p class="err" role="alert">
                {errors["background.hide_dock_icon"]}
              </p>{/if}
          </div>
          <Segmented
            label={t("settings.hide_the_dock_icon_when")}
            value={s.background.hide_dock_icon ? "on" : "off"}
            options={onOff}
            onchange={(v) =>
              save("background.hide_dock_icon", { background: { hide_dock_icon: v === "on" } })}
          />
        </div>
      {/if}
    </section>

    <section class="set" data-testid="data-settings">
      <h2><Icon name="refresh" size={18} />{t("settings.data")}</h2>
      <div class="row">
        <div>
          <div class="t">{t("settings.update_data_automatically")}</div>
          <div class="d">
            {t("settings.when_the_app_opens_and")}
          </div>
          {#if errors["data.auto_update"]}<p class="err" role="alert">{errors["data.auto_update"]}</p>{/if}
        </div>
        <Segmented
          label={t("settings.update_data_automatically")}
          value={s.data.auto_update ? "on" : "off"}
          options={[
            { value: "on", label: t("translation_cache_setting.on") },
            { value: "off", label: t("translation_cache_setting.off") },
          ]}
          onchange={(v) => save("data.auto_update", { data: { auto_update: v === "on" } })}
        />
      </div>
    </section>

    <PrivacySection>
      <TranslationCacheSetting
        enabled={s.translate.disk_cache}
        error={errors["translate.disk_cache"] ?? ""}
        onchange={(on) => save("translate.disk_cache", { translate: { disk_cache: on } })}
      />
    </PrivacySection>

    <SecuritySection />
    <NetworkSection os={info?.os ?? ""} />

    <section class="set" data-testid="report-settings">
      <h2><Icon name="info" size={18} />{t("report.section_title")}</h2>
      <p class="hint">{t("report.section_desc")}</p>
      <button type="button" class="btn" data-testid="report-open-dialog" onclick={() => (reportOpen = true)}>
        {t("report.open_dialog")}
      </button>
    </section>
    {#if reportOpen}
      <BugReportDialog
        appVersion={info?.version ?? ""}
        os={`${info?.os ?? ""}`}
        onclose={() => (reportOpen = false)}
      />
    {/if}

    <section class="set">
      <h2><Icon name="chip" size={18} />{t("settings.performance")}</h2>
      <ComputeDeviceSetting
        value={s.performance.compute_device}
        error={errors["performance.compute_device"] ?? ""}
        onchange={async (v) => {
          // The device the model uses and the note under the row follow the saved choice.
          if ((await save("performance.compute_device", { performance: { compute_device: v } })) === null)
            void compute.refresh();
        }}
      />
      <div class="row">
        <div>
          <div class="t">{t("settings.cpu_threads_for_the_model")}</div>
          <div class="d">{t("settings.automatically_uses_a_sensible_number")}</div>
          {#if compute.visible && compute.runsOnGpu}
            <div class="d" data-testid="threads-gpu-note">{t("settings.compute.threads_note")}</div>
          {/if}
        </div>
        <Slider
          label={t("settings.cpu_threads")}
          value={s.performance.cpu_threads}
          min={0}
          max={info?.cpu_cores ?? 8}
          format={threads}
          onsave={(v) => save("performance.cpu_threads", { performance: { cpu_threads: v } })}
        />
      </div>
      <div class="row" data-testid="battery-saver">
        <div>
          <div class="t">{t("home.battery_saver")}</div>
          <div class="d">
            {t("settings.when_on_the_app_captures")}
          </div>
          <p class="d" role="status" data-testid="power-line">{powerLine(power.info)}</p>
          {#if errors["performance.battery_saver"]}<p class="err" role="alert">
              {errors["performance.battery_saver"]}
            </p>{/if}
        </div>
        <Segmented
          label={t("home.battery_saver")}
          value={s.performance.battery_saver}
          options={[
            { value: "auto", label: t("settings.auto") },
            { value: "on", label: t("settings.always_on") },
            { value: "off", label: t("translation_cache_setting.off") },
          ]}
          onchange={(v) =>
            save("performance.battery_saver", {
              performance: { battery_saver: v as Settings["performance"]["battery_saver"] },
            })}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.free_the_model_after_being")}</div>
          <div class="d">
            {t("settings.gives_back_a_few_gb")}
          </div>
          {#if errors["performance.unload_after_min"]}<p class="err" role="alert">
              {errors["performance.unload_after_min"]}
            </p>{/if}
        </div>
        <select
          class="box"
          aria-label={t("settings.free_the_model_after_being")}
          value={s.performance.unload_after_min}
          onchange={(e) =>
            save("performance.unload_after_min", {
              performance: { unload_after_min: Number((e.currentTarget as HTMLSelectElement).value) },
            })}
        >
          {#each UNLOAD as m (m)}
            <option value={m}>{m === 0 ? t("settings.never") : t("settings.min", { m })}</option>
          {/each}
        </select>
      </div>
    </section>

    <section class="set">
      <h2><Icon name="sun" size={18} />{t("theme_switch.appearance")}</h2>
      <div class="row">
        <div>
          <div class="t">{t("settings.app_language")}</div>
          <div class="d">{t("settings.app_language_hint")}</div>
          {#if errors["appearance.ui_language"]}<p class="err" role="alert">
              {errors["appearance.ui_language"]}
            </p>{/if}
        </div>
        <Segmented
          label={t("settings.app_language")}
          value={s.appearance.ui_language}
          options={uiLanguageOptions()}
          onchange={(v) => void saveUiLanguage(v)}
        />
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.color_mode")}</div>
          <div class="d">{t("settings.you_can_also_change_it")}</div>
        </div>
        <Segmented
          label={t("settings.color_mode")}
          value={s.appearance.theme}
          options={[
            { value: "system", label: t("settings.system"), icon: "auto" },
            { value: "light", label: t("theme_switch.light"), icon: "sun" },
            { value: "dark", label: t("theme_switch.dark"), icon: "moon" },
          ]}
          onchange={(v) => save("appearance.theme", { appearance: { theme: v } })}
        />
      </div>
      <ColorSetting
        settingKey="appearance.frame_color"
        label={t("settings.region_frame_color")}
        description={t("settings.frame_outline_busy_indicator_and")}
        value={s.appearance.frame_color}
        defaultColor={defaults.frame}
        swatches={FRAME_COLORS}
        error={errors["appearance.frame_color"]}
        onsave={(v) => save("appearance.frame_color", { appearance: { frame_color: v } })}
        onpreview={(v) => (draft.frame = v)}
      />
      <ColorSetting
        settingKey="overlay.bg_color"
        label={t("settings.overlay_translation_background_color")}
        description={t("settings.the_background_of_the_translated")}
        value={s.overlay.bg_color}
        defaultColor={defaults.bg}
        swatches={OVERLAY_BG_COLORS}
        warning={contrastNote}
        error={errors["overlay.bg_color"]}
        onsave={(v) => save("overlay.bg_color", { overlay: { bg_color: v } })}
        onpreview={(v) => (draft.bg = v)}
      />
      <ColorSetting
        settingKey="overlay.text_color"
        label={t("settings.overlay_translation_text_color")}
        description={t("settings.the_translated_text_drawn_over")}
        value={s.overlay.text_color}
        defaultColor={defaults.fg}
        swatches={OVERLAY_TEXT_COLORS}
        warning={contrastNote}
        error={errors["overlay.text_color"]}
        onsave={(v) => save("overlay.text_color", { overlay: { text_color: v } })}
        onpreview={(v) => (draft.fg = v)}
      />
      <div class="row colors-extra">
        <div>
          <div class="t">{t("settings.suggested_background_and_text_color")}</div>
          <div class="d">{t("settings.pick_a_pair_to_set")}</div>
        </div>
        <div class="pairs" role="group" aria-label={t("settings.suggested_background_and_text_color")}>
          {#each OVERLAY_PAIRS as pair (pair.name)}
            <button
              type="button"
              class="pair"
              style:background={pair.bg}
              style:color={pair.fg}
              aria-label={pair.name}
              title={pair.name}
              aria-pressed={s.overlay.bg_color === pair.bg && s.overlay.text_color === pair.fg}
              data-testid="color-pair"
              onclick={() => save("overlay.colors", { overlay: { bg_color: pair.bg, text_color: pair.fg } })}
            >
              {t("settings.aa")}
            </button>
          {/each}
        </div>
      </div>
      <div class="row colors-extra">
        <div>
          <div class="t">{t("settings.preview")}</div>
          <div class="d">{t("settings.if_you_change_a_color")}</div>
        </div>
        <div
          class="preview"
          data-testid="color-preview"
          style:--pv-frame={draft.frame ?? (s.appearance.frame_color || "var(--frame-color)")}
          style:--pv-bg={draft.bg ?? (s.overlay.bg_color || "var(--overlay-bg)")}
          style:--pv-fg={draft.fg ?? (s.overlay.text_color || "var(--overlay-fg)")}
          style:--pv-alpha={`${s.overlay.background_opacity}%`}
        >
          <span>Xin chào · Hello · こんにちは</span>
        </div>
      </div>
    </section>

    <section class="set">
      <h2><Icon name="info" size={18} />{t("settings.about")}</h2>
      <div class="row">
        <div>
          <div class="t">{t("settings.data_sources_licenses")}</div>
          <div class="d">
            {t("settings.open_dictionary_data_jmdict_kanjidic2")}
          </div>
        </div>
        <a class="btn" href="/dictionary/sources" data-testid="about-sources">{t("settings.view")}</a>
      </div>
      <div class="row">
        <div>
          <div class="t">{t("settings.first_run_guide")}</div>
          <div class="d">{t("settings.choose_languages_download_a_suggested")}</div>
        </div>
        <a class="btn" href="/welcome" data-testid="replay-onboarding">
          <Icon name="replay" size={16} />{t("settings.view_the_guide_again")}
        </a>
      </div>
    </section>

    {#if DevSection}<DevSection />{/if}

    {#if errors.reset}<div class="alert error" role="alert">{errors.reset}</div>{/if}
    <div class="foot">
      <button class="btn" onclick={() => (confirmReset = true)}>
        <Icon name="refresh" size={16} />{t("settings.restore_defaults")}
      </button>
      <span>{t("settings.every_change_is_saved_automatically")}</span>
    </div>
  {/if}
</div>

{#if confirmHistoryOff}
  <ConfirmDialog
    title={t("settings.turn_off_saving_history")}
    confirmLabel={t("settings.turn_off_and_delete")}
    danger
    onconfirm={historyOff}
    oncancel={() => (confirmHistoryOff = false)}
  >
    {t("settings.all_saved_history_will_be")}
  </ConfirmDialog>
{/if}

{#if confirmReset}
  <ConfirmDialog
    title={t("settings.restore_default_settings")}
    confirmLabel={t("settings.restore")}
    onconfirm={doReset}
    oncancel={() => (confirmReset = false)}
  >
    {t("settings.every_setting_including_shortcuts_goes")}
  </ConfirmDialog>
{/if}

<style>
  .head {
    display: flex;
    justify-content: space-between;
    align-items: flex-end;
    flex-wrap: wrap;
    gap: 8px 16px;
  }
  .head > div {
    min-width: 0;
  }
  .saved {
    white-space: nowrap;
    font-size: 12px;
    color: var(--teal);
    display: inline-flex;
    gap: 6px;
    align-items: center;
    font-weight: 500;
    min-height: 18px;
  }
  .set {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
    transition: opacity 0.2s;
  }
  .set.muted {
    opacity: 0.55;
  }
  h2 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    display: flex;
    gap: 4px 10px;
    flex-wrap: wrap;
    align-items: center;
    padding: 14px 18px;
  }
  .note {
    margin-left: auto;
    min-width: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
    font-size: 11.5px;
    font-weight: 400;
    color: var(--muted);
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(220px, 280px);
    gap: 18px;
    padding: 12px 18px;
    border-top: 1px solid var(--line);
    align-items: center;
  }
  .t {
    font-size: 13.5px;
    font-weight: 500;
  }
  .d {
    font-size: 12px;
    color: var(--muted);
    margin-top: 2px;
    line-height: 1.45;
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .t {
    overflow-wrap: anywhere;
    word-break: break-word;
  }
  .row > * {
    min-width: 0;
  }
  @media (max-width: 639.98px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
      gap: 8px;
    }
    .note {
      margin-left: 0;
      flex-basis: 100%;
    }
  }
  .box {
    font: inherit;
    font-size: 13px;
    padding: 7px 10px;
    border-radius: 10px;
    border: 1px solid var(--line-2);
    background: var(--surface);
    color: var(--ink);
    width: 100%;
  }
  .warn {
    grid-column: 1 / -1;
    display: flex;
    gap: 6px;
    align-items: flex-start;
    margin: 0;
    padding: 8px 10px;
    border-radius: 8px;
    font-size: 12.5px;
    color: var(--amber-ink);
    background: var(--amber-soft);
  }
  .link {
    background: none;
    border: 0;
    padding: 0;
    margin-left: 4px;
    font: inherit;
    font-weight: 600;
    color: inherit;
    text-decoration: underline;
    cursor: pointer;
  }
  .pairs {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .pair {
    min-width: 36px;
    min-height: 28px;
    padding: 2px 8px;
    border: 2px solid var(--line-2);
    border-radius: 8px;
    font: inherit;
    font-weight: 700;
    cursor: pointer;
  }
  .pair[aria-pressed="true"] {
    outline: 2px solid var(--ink);
    outline-offset: 2px;
  }
  .preview {
    box-sizing: border-box;
    padding: 12px 14px;
    border: 3px solid var(--pv-frame);
    border-radius: 6px;
    background: color-mix(in srgb, var(--pv-bg) var(--pv-alpha), transparent);
    color: var(--pv-fg);
    font-weight: 600;
    text-align: center;
    overflow-wrap: anywhere;
  }
  .err {
    margin: 6px 0 0;
    font-size: 12px;
    color: var(--rose);
  }
  .foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 12px;
    color: var(--muted);
  }
</style>
