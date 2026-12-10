// Settings store (SPEC-008) shared by the settings page and the theme switch.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { LangCode } from "./api";
import type { MeaningSetting } from "./dictionary";
import { applyUiLanguage, t, type Locale } from "./i18n/index.svelte";
import { errorMessage, isAppError } from "./errors";

export type SourceLang = "auto" | LangCode;
export type DisplayMode = "panel" | "overlay";
export type Sensitivity = "low" | "medium" | "high";
export type ThemeMode = "system" | "light" | "dark";

export interface Settings {
  translate: {
    source: SourceLang;
    target: LangCode;
    display: DisplayMode;
    /** Keep finished translations, encrypted, on this machine (SPEC-037). */
    disk_cache: boolean;
    /** Read the text only, never translate (SPEC-040). */
    ocr_only: boolean;
  };
  realtime: {
    debounce_ms: number;
    capture_fps: number;
    sensitivity: Sensitivity;
    keep_result_ms: number;
    context_sentences: number;
  };
  overlay: {
    font_scale: number;
    background_opacity: number;
    float_window: boolean;
    float_show_original: boolean;
    /** Overlay + floating window background: "" = theme default, else a lower case #rrggbb (SPEC-036). */
    bg_color: string;
    /** Overlay + floating window text colour: "" = theme default, else #rrggbb (SPEC-036). */
    text_color: string;
  };
  shortcuts: {
    select_region: string;
    toggle_translate: string;
    /** Hide / show the region frame (SPEC-008 AC-008-14); "" = unassigned. */
    toggle_frame: string;
    /** Clear the region (AC-008-14); "" = unassigned (default). */
    clear_region: string;
    /** Copy the source text of the latest result (SPEC-008 AC-008-21); "" = unassigned. */
    copy_source: string;
    /** Copy the translation of the latest result (AC-008-21); "" = unassigned. */
    copy_translation: string;
    /** Open the context popup on the frame (SPEC-038 AC-038-90); "" = unassigned (default). */
    edit_context: string;
    /** Freeze / resume the translation (SPEC-039); `""` = unassigned. */
    hold_translation: string;
    /** Turn "read text only" on / off (SPEC-040); `""` = unassigned. */
    toggle_ocr_only: string;
    pinned_regions: boolean;
  };
  performance: {
    cpu_threads: number;
    /** SPEC-021: "auto" = on while running on battery. */
    battery_saver: "auto" | "on" | "off";
    /** Free the model after this many idle minutes; 0 = never. */
    unload_after_min: number;
    /** Which device runs the model (SPEC-044); the row only shows with a usable GPU. */
    compute_device: "auto" | "cpu" | "gpu" | "hybrid";
  };
  /** `frame_color`: region frame + busy indicator + control bar; "" = theme default (SPEC-036). */
  appearance: { theme: ThemeMode; frame_color: string; ui_language: Locale };
  /** First-run guide finished or skipped (SPEC-010). */
  onboarding: { completed: boolean };
  history: { enabled: boolean; retention_days: number };
  /** Background run + tray icon (SPEC-020). */
  background: { run_in_background: boolean; launch_at_login: boolean; hide_dock_icon: boolean };
  /** Online data updates (SPEC-015). */
  data: { auto_update: boolean };
  /** Dictionary page (SPEC-042): language of the meanings; `auto` follows the UI language. */
  dictionary: { meaning_lang: MeaningSetting };
}

export interface ShortcutIssue {
  action:
    | "select_region"
    | "toggle_translate"
    | "toggle_frame"
    | "clear_region"
    | "copy_source"
    | "copy_translation"
    | "edit_context"
    | "hold_translation"
    | "toggle_ocr_only"
    | `switch_region_${number}`;
  accelerator: string;
  error: string;
}

export interface SettingsDiagnostics {
  recovered: boolean;
  shortcut_issues: ShortcutIssue[];
}

export interface SettingsErrorView {
  code: string;
  key?: string;
  reason?: string;
  message?: string;
}

export type DeepPartial<T> = { [K in keyof T]?: T[K] extends object ? DeepPartial<T[K]> : T[K] };

export const settingsApi = {
  get: () => invoke<Settings>("settings_get"),
  update: (patch: DeepPartial<Settings>) => invoke<Settings>("settings_update", { patch }),
  reset: () => invoke<Settings>("settings_reset"),
  diagnostics: () => invoke<SettingsDiagnostics>("settings_diagnostics"),
  suspendShortcuts: (suspend: boolean) => invoke<void>("settings_suspend_shortcuts", { suspend }),
};

export const SETTINGS_EVENT = "settings://changed";

/** Applies the colour mode to <html data-theme> (AC-011-11, AC-008-10). */
let mediaCleanup: (() => void) | null = null;
export function applyTheme(mode: ThemeMode) {
  mediaCleanup?.();
  mediaCleanup = null;
  const root = document.documentElement;
  if (mode !== "system") {
    root.dataset.theme = mode;
    return;
  }
  const media = typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: dark)") : null;
  const set = () => (root.dataset.theme = media?.matches ? "dark" : "light");
  set();
  media?.addEventListener?.("change", set);
  mediaCleanup = () => media?.removeEventListener?.("change", set);
}

class SettingsState {
  value = $state<Settings | null>(null);
  private started = false;

  async start() {
    if (this.started) return;
    this.started = true;
    try {
      await this.init();
    } catch (e) {
      this.started = false; // allow a retry on the next mount
      throw e;
    }
  }

  private async init() {
    await listen<Settings>(SETTINGS_EVENT, ({ payload }) => this.set(payload));
    this.set(await settingsApi.get());
  }

  set(s: Settings) {
    this.value = s;
    applyTheme(s.appearance.theme);
    applyUiLanguage(s.appearance.ui_language);
  }

  async update(patch: DeepPartial<Settings>) {
    const s = await settingsApi.update(patch);
    this.set(s);
    return s;
  }

  async reset() {
    const s = await settingsApi.reset();
    this.set(s);
    return s;
  }
}

export const settings = new SettingsState();

/** Text for a rejected settings update: `{ code, params: { key, … } }` from Rust (AC-030-21). */
export function settingsErrorMessage(err: unknown): string {
  if (isAppError(err)) return errorMessage(err);
  return t("settings.couldn_t_save_settings");
}
