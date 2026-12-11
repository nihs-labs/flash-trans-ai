import { invoke } from "@tauri-apps/api/core";
import { t } from "./i18n/index.svelte";

/** Opens Windows Settings → Language & region (no effect elsewhere; SPEC-003 AC-003-12). */
export const openWindowsLanguageSettings = () => invoke<void>("ocr_open_language_settings");

export type LangCode = "vi" | "en" | "ja";
export type OsName = "macos" | "windows" | "linux" | (string & {});

export interface AppInfo {
  name: string;
  version: string;
  languages: LangCode[];
  os: OsName;
  cpu_cores: number;
  /** Debug build outside a `.app`: macOS grants permissions to the terminal (AC-002-21). */
  dev_unbundled?: boolean;
}

/** Name of each language written in that language (the UI-language picker, AC-030-09). */
export const LANG_NATIVE: Record<LangCode, string> = {
  vi: "Tiếng Việt",
  en: "English",
  ja: "日本語",
};

/** Name of each language in the current UI language (AC-030-17). */
export const LANG_LABELS: Record<LangCode, string> = {
  get vi() {
    return t("lang.vi");
  },
  get en() {
    return t("lang.en");
  },
  get ja() {
    return t("lang.ja");
  },
};

export function getAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

export type PowerStatus = "ac" | "battery" | "no_battery" | "unknown";

/** Power source + whether battery saver is in effect (SPEC-021). */
export interface PowerInfo {
  status: PowerStatus;
  saver_active: boolean;
}

export function powerStatus(): Promise<PowerInfo> {
  return invoke<PowerInfo>("power_status");
}
