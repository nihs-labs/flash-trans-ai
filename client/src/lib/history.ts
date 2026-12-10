// Translation history and pinned regions (SPEC-009). Everything stays on this
// machine (ADR-004): these calls only reach the local Rust core.
import { invoke } from "@tauri-apps/api/core";
import type { LangCode } from "./api";
import type { PhysicalRegion, RegionState } from "./region-api";
import { t } from "./i18n/index.svelte";

export interface HistoryEntry {
  id: number;
  at_ms: number;
  source_text: string;
  translation: string;
  source_lang: LangCode;
  target_lang: LangCode;
  model: string;
  region: string | null;
}

export interface HistoryQuery {
  text?: string;
  from_ms?: number | null;
  to_ms?: number | null;
  source_lang?: LangCode | null;
  target_lang?: LangCode | null;
  limit?: number;
  before_id?: number | null;
}

export interface HistoryPage {
  entries: HistoryEntry[];
  has_more: boolean;
}

export interface PinnedRegion {
  id: number;
  name: string;
  region: PhysicalRegion;
}

export interface PinnedErrorView {
  code: string;
  max?: number;
  reason?: string;
  monitor_name?: string;
  message?: string;
}

export const PINNED_EVENT = "pinned://changed";
/** A pinned-region shortcut failed; payload is the message (AC-009-09). */
export const PINNED_ERROR_EVENT = "pinned://error";
export const MAX_PINNED = 9;

export const historyApi = {
  search: (query: HistoryQuery) => invoke<HistoryPage>("history_search", { query }),
  remove: (id: number) => invoke<void>("history_delete", { id }),
  clear: () => invoke<void>("history_clear"),
};

export const pinnedApi = {
  list: () => invoke<PinnedRegion[]>("pinned_list"),
  add: (name: string) => invoke<PinnedRegion[]>("pinned_add", { name }),
  remove: (id: number) => invoke<PinnedRegion[]>("pinned_remove", { id }),
  select: (id: number) => invoke<RegionState>("pinned_select", { id }),
};

/** User-facing text for a pinned-region error (AC-009-07, AC-009-09). */
export function pinnedErrorMessage(err: unknown): string {
  const e = (typeof err === "object" && err !== null ? err : {}) as PinnedErrorView;
  switch (e.code) {
    case "full":
      return t("history.you_can_pin_up_to", { v: e.max ?? MAX_PINNED });
    case "no_region":
      return t("history.there_is_no_valid_region");
    case "invalid_name":
      return pinnedNameReason(e.reason);
    case "not_found":
      return t("history.pinned_region_not_found");
    case "monitor_disconnected":
      return t("history.the_screen_that_held_this");
    case "blocked":
      return t("history.update_the_app_before_switching");
    default:
      return typeof err === "string" ? err : t("history.couldn_t_switch_regions");
  }
}

/** "gốc ⏎ dịch" (AC-009-05). */
export function bothText(e: Pick<HistoryEntry, "source_text" | "translation">): string {
  return `${e.source_text}\n${e.translation}`;
}

const DAY_MS = 24 * 3600 * 1000;
export type DateRange = "all" | "today" | "7d" | "30d";

/** Lower bound (epoch ms) of a date filter, relative to `now`. */
export function rangeStart(range: DateRange, now = new Date()): number | null {
  if (range === "all") return null;
  const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  if (range === "today") return midnight;
  return midnight - (range === "7d" ? 6 : 29) * DAY_MS;
}

/** "Region name {reason}." for the reason code Rust sends (`empty` or `too_long:<max>`). */
function pinnedNameReason(reason: string | undefined): string {
  if (reason === "empty") return t("history.region_name", { v: t("history.name_empty") });
  const m = /^too_long:(\d+)$/.exec(reason ?? "");
  if (m) return t("history.region_name", { v: t("history.name_too_long", { max: Number(m[1]) }) });
  return t("history.region_name", { v: t("history.invalid_reason") });
}
