// On-device translation memory (SPEC-037): size, state and "Xoá bộ nhớ dịch".
// Everything stays on this machine.
import { invoke } from "@tauri-apps/api/core";
import { t, formatNumber } from "./i18n/index.svelte";

/** `off`: switched off; `unavailable`: the disk cannot be used now; `remote`: the AI server mode skips the disk. */
export type TcacheState = "ok" | "off" | "unavailable" | "remote";

export interface TcacheStats {
  enabled: boolean;
  state: TcacheState;
  bytes: number;
  limit_bytes: number;
}

export const tcacheApi = {
  stats: () => invoke<TcacheStats>("tcache_stats"),
  clear: () => invoke<void>("tcache_clear"),
};

const MB = 1024 * 1024;

/** "3,2": one decimal, decimal comma (SPEC-030 vi). */
export function formatMb(bytes: number): string {
  return formatNumber(Math.max(0, bytes) / MB, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
}

/** "Đang dùng 3,2 MB / 20 MB" (AC-037-54). */
export function usageLine(stats: Pick<TcacheStats, "bytes" | "limit_bytes">): string {
  return t("tcache.using_mb_mb", { v: formatMb(stats.bytes), v2: Math.round(stats.limit_bytes / MB) });
}
