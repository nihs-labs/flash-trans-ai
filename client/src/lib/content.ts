// Online data updates for the dictionary pack (SPEC-015).
import { invoke } from "@tauri-apps/api/core";
import { formatBytes } from "./models";
import { t } from "./i18n/index.svelte";

export const EVENT_CONTENT = "content://state";

export type ContentPhase = "idle" | "checking" | "downloading" | "applying" | "failed";

export type ContentErrorView =
  | { code: "no_space"; needed: number; available: number }
  | { code: "network"; message: string }
  | { code: "verify"; message: string }
  | { code: "io"; message: string }
  | { code: "cancelled" };

export interface ContentView {
  channel: string;
  /** Online updates are configured in this build. */
  enabled: boolean;
  auto_update: boolean;
  /** A pack is installed (updates only apply to an installed pack). */
  installed: boolean;
  version: string | null;
  /** Unix seconds of the last online update. */
  updated_at: number | null;
  phase: ContentPhase;
  target_version: string | null;
  download_bytes: number | null;
  done_bytes: number;
  error: ContentErrorView | null;
}

export const contentApi = {
  status: () => invoke<ContentView>("content_status"),
  checkNow: () => invoke<ContentView>("content_check_now"),
};

/** "3 ngày trước", "hôm nay"… (AC-015-24). `now` in unix seconds. */
export function relativeDays(updatedAt: number, now: number): string {
  const days = Math.floor((now - updatedAt) / 86400);
  if (days <= 0) return t("content.today");
  if (days === 1) return t("content.yesterday");
  return t("content.days_ago", { count: days });
}

export const isBusy = (v: ContentView) =>
  v.phase === "checking" || v.phase === "downloading" || v.phase === "applying";

/** One line under the dictionary card. */
export function contentLine(v: ContentView, now: number): string {
  if (v.phase === "downloading" || v.phase === "applying") {
    return v.download_bytes
      ? t("content.updating_size", { size: formatBytes(v.download_bytes) })
      : t("content.updating");
  }
  if (v.phase === "checking") return t("content.checking_for_updates");
  const version = v.version ? t("content.data", { version: v.version }) : t("content.dictionary_data");
  return v.updated_at ? t("content.updated", { version, v: relativeDays(v.updated_at, now) }) : version;
}

/** Shown when the last update failed; the old data stays in use. */
export function contentError(e: ContentErrorView): string {
  switch (e.code) {
    case "no_space":
      return t("content.not_enough_disk_space_to");
    case "network":
      return t("content.can_t_reach_the_data");
    case "cancelled":
      return t("content.data_update_stopped_using_the");
    default:
      return t("content.couldn_t_update_the_dictionary");
  }
}

/** Percent downloaded, or `null` when the size is unknown. */
export function contentProgress(v: ContentView): number | null {
  if (v.phase === "applying") return 100;
  if (!v.download_bytes) return null;
  return Math.min(100, Math.round((v.done_bytes / v.download_bytes) * 100));
}
