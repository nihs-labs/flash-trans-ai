// Model store API, types and formatting helpers (SPEC-006).
import { invoke } from "@tauri-apps/api/core";
import type { LangCode } from "./api";
import { t, formatNumber } from "./i18n/index.svelte";

export type ModelKind = "ocr" | "translate" | "dictionary";
export type Fit = "recommended" | "ok" | "may_be_slow" | "insufficient_ram";
export type Tier = "tiny" | "lite" | "standard" | "plus" | "max";

export interface MachineInfo {
  ram_mb: number;
  tier: Tier;
  /** RAM kept free on top of the models' needs (SPEC-045 run mode). */
  ram_headroom_mb?: number;
  /** Free disk and the margins of the download check (SPEC-045 AC-045-51). */
  free_disk_bytes?: number;
  disk_margin_permille?: number;
  disk_margin_mb?: number;
}

/** Free disk a download of `bytes` needs (AC-006-10): the margin ratio plus a fixed margin. */
export function diskNeeded(bytes: number, machine: MachineInfo | null): number {
  const permille = machine?.disk_margin_permille ?? 1100;
  const marginMb = machine?.disk_margin_mb ?? 200;
  return Math.round((bytes * permille) / 1000) + marginMb * 1024 * 1024;
}

/** Why a model cannot be downloaded / used on this machine (SPEC-026 §4.7). */
export type BlockReason =
  | { code: "ram"; required_mb: number; available_mb: number }
  | { code: "disk"; needed_bytes: number; available_bytes: number }
  | { code: "cpu_feature"; feature: string }
  | { code: "arch"; arch: string };

/** Why a model may run slowly (SPEC-026 §4.2). */
export type SlowReason =
  | { code: "tier"; machine: Tier; model: Tier }
  | { code: "ram"; required_mb: number; total_mb: number }
  | { code: "no_cpu_feature"; feature: string }
  | { code: "few_cores"; cores: number };

export interface ModelList {
  machine: MachineInfo | null;
  models: ModelView[];
}
/** Catalog lifecycle (SPEC-017 §4.5). */
export type ModelStatus = "active" | "deprecated" | "retired";

export interface ModelErrorView {
  code: string;
  [field: string]: unknown;
}

export type ModelState =
  | { status: "not_installed" }
  | { status: "queued" }
  | { status: "downloading"; downloaded_bytes: number; total_bytes: number }
  | { status: "paused"; downloaded_bytes: number; total_bytes: number }
  | { status: "verifying" }
  | { status: "installed" }
  | { status: "failed"; error: ModelErrorView }
  | { status: "broken" };

export interface ModelView {
  id: string;
  name: string;
  kind: ModelKind;
  runtime: string;
  languages: LangCode[];
  size_bytes: number;
  ram_required_mb: number;
  license: string;
  commercial_use: boolean;
  description: string;
  fit: Fit;
  status: ModelStatus;
  /** Id of the suggested replacement (deprecated models). */
  replaced_by: string | null;
  state: ModelState;
  /** Increases with every state change; newer wins (AC-006-29). */
  state_version: number;
  active: boolean;
  blocked_reasons?: BlockReason[];
  slow_reasons?: SlowReason[];
  /** `false` = translate model without a benchmark (SPEC-026 AC-026-14). */
  evaluated?: boolean;
  needs_app_update?: boolean;
  /** `translate`, `explain` for translation models (SPEC-045). */
  capabilities?: string[];
  /** Suggested to explain on this machine and allowed to run (AC-045-49). */
  explain_recommended?: boolean;
}

/** The model follows the Dictionary's explanation prompts (AC-045-47). */
export const canExplainModel = (m: ModelView): boolean =>
  m.kind === "translate" && (m.capabilities ?? []).includes("explain");

/**
 * How the explanation model runs next to the translation model: both at once
 * when RAM covers both plus the headroom, else one replaces the other
 * (SPEC-045 AC-045-18).
 */
export function pairMode(
  translate: ModelView,
  explain: ModelView,
  machine: MachineInfo | null,
): "shared" | "concurrent" | "swap" {
  if (translate.id === explain.id) return "shared";
  const headroom = machine?.ram_headroom_mb ?? 1024;
  const need = translate.ram_required_mb + explain.ram_required_mb + headroom;
  return machine && machine.ram_mb >= need ? "concurrent" : "swap";
}

export interface ProgressEvent {
  id: string;
  downloaded_bytes: number;
  total_bytes: number;
  bytes_per_sec: number;
  /** Index of the source in use; > 0 = fallback (SPEC-017 AC-17). */
  source_index: number;
}

export interface StateEvent {
  id: string;
  state: ModelState;
  version: number;
}

/**
 * Merges a fresh `models_list` snapshot into what the page shows. A model whose
 * state we already know at a newer version (from an event that overtook the
 * list response) keeps that state (AC-006-29).
 */
export function mergeSnapshot(current: ModelView[], snapshot: ModelView[]): ModelView[] {
  const known = new Map(current.map((m) => [m.id, m]));
  return snapshot.map((m) => {
    const prev = known.get(m.id);
    return prev && prev.state_version > m.state_version
      ? { ...m, state: prev.state, state_version: prev.state_version }
      : m;
  });
}

/** Applies a state event unless it is older than what is shown. */
export function applyStateEvent(m: ModelView, ev: StateEvent): ModelView {
  return ev.version >= m.state_version ? { ...m, state: ev.state, state_version: ev.version } : m;
}

/** Progress only moves a model that is currently downloading. */
export function applyProgress(m: ModelView, p: ProgressEvent): ModelView {
  if (m.state.status !== "downloading") return m;
  return {
    ...m,
    state: { status: "downloading", downloaded_bytes: p.downloaded_bytes, total_bytes: p.total_bytes },
  };
}

export type CardAction = "download" | "pause" | "resume" | "cancel" | "delete" | "activate" | "explain";

export const EVENT_STATE = "model://state";
export const EVENT_PROGRESS = "model://progress";
/** The catalog was replaced; reload the list (SPEC-017 AC-11). */
export const EVENT_CATALOG = "model://catalog";

export const KIND_LABELS: Record<ModelKind, string> = {
  ocr: "OCR",
  get translate() {
    return t("models.translate");
  },
  get dictionary() {
    return t("models.dictionary");
  },
};

export const modelsApi = {
  list: async (): Promise<ModelList> => normalizeList(await invoke<unknown>("models_list")),
  download: (id: string) => invoke<void>("model_download", { id }),
  pause: (id: string) => invoke<void>("model_pause", { id }),
  resume: (id: string) => invoke<void>("model_resume", { id }),
  cancel: (id: string) => invoke<void>("model_cancel", { id }),
  remove: (id: string) => invoke<void>("model_delete", { id }),
  setActive: (kind: ModelKind, id: string) => invoke<void>("model_set_active", { kind, id }),
  /** Chooses the Dictionary's explanation model (SPEC-045): `auto`, `none` or an id. */
  setExplainer: (value: string) => invoke<void>("model_set_explainer", { value }),
};

const MB = 1024 * 1024;

/** Accepts `{ machine, models }` (also a bare array) and fills optional fields. */
export function normalizeList(raw: unknown): ModelList {
  const obj = (Array.isArray(raw) ? { machine: null, models: raw } : (raw ?? {})) as Partial<ModelList>;
  const models = (obj.models ?? []).map((m) => ({
    ...m,
    blocked_reasons: m.blocked_reasons ?? [],
    slow_reasons: m.slow_reasons ?? [],
    evaluated: m.evaluated ?? true,
    needs_app_update: m.needs_app_update ?? false,
    capabilities: m.capabilities ?? [],
    explain_recommended: m.explain_recommended ?? false,
  }));
  return { machine: obj.machine ?? null, models };
}

const TIER_NAMES: Record<Tier, string> = {
  tiny: "Tiny",
  lite: "Lite",
  standard: "Standard",
  plus: "Plus",
  max: "Max",
};
export const tierName = (t: Tier): string => TIER_NAMES[t] ?? String(t);

/** MB -> "4,4 GB" (1 decimal, decimal comma). */
export function formatGb(mb: number): string {
  return `${formatNumber(mb / 1024, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} GB`;
}

/** "Máy của bạn: 3,8 GB RAM · hạng Lite" (AC-026-02). */
export function machineLine(machine: MachineInfo): string {
  return t("models.your_computer_ram_tier", { v: formatGb(machine.ram_mb), v2: tierName(machine.tier) });
}

function groupThousands(n: number): string {
  return String(n).replace(/\B(?=(\d{3})+(?!\d))/g, " ");
}

/** One line per block reason (AC-026-35). */
export function blockReasonText(r: BlockReason): string {
  switch (r.code) {
    case "ram":
      return t("models.needs_ram_this_computer_has", {
        v: formatGb(r.required_mb),
        v2: formatGb(r.available_mb),
      });
    case "disk": {
      const mb = Math.ceil(Math.max(0, r.needed_bytes - r.available_bytes) / MB);
      return t("models.needs_mb_more_free_disk", { v: groupThousands(mb) });
    }
    case "cpu_feature":
      return t("models.the_cpu_doesn_t_support", { feature: r.feature });
    case "arch":
      return t("models.the_model_doesn_t_support", { arch: r.arch });
  }
}

export function slowReasonText(r: SlowReason): string {
  switch (r.code) {
    case "no_cpu_feature":
      return t("models.the_cpu_doesn_t_have", { feature: r.feature });
    case "few_cores":
      return t("models.the_cpu_has_only_cores", { count: r.cores });
    case "ram":
      return t("models.the_model_uses_a_lot", { v: formatGb(r.required_mb), v2: formatGb(r.total_mb) });
    case "tier":
      return t("models.the_model_is_for_tier", { v: tierName(r.model), v2: tierName(r.machine) });
  }
}

export const isBlocked = (m: ModelView): boolean => (m.blocked_reasons ?? []).length > 0;

/** Reasons that stop an installed model from being activated (AC-026-38): not disk. */
export const activateBlockers = (m: ModelView): BlockReason[] =>
  (m.blocked_reasons ?? []).filter((r) => r.code !== "disk");

/** The model in use that this machine cannot run properly (AC-026-39). */
export function activeBlockedModels(models: ModelView[]): ModelView[] {
  return models.filter((m) => m.active && activateBlockers(m).length > 0);
}

export const ACTIVE_BLOCKED_TEXT = (name: string): string => t("models.this_computer_may_not_be", { name });

export function formatBytes(n: number): string {
  if (n >= 1024 * MB) return `${(n / (1024 * MB)).toFixed(1)} GB`;
  if (n >= MB) return `${(n / MB).toFixed(1)} MB`;
  if (n >= 1024) return `${Math.round(n / 1024)} KB`;
  return `${n} B`;
}

export function formatDuration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "—";
  const s = Math.ceil(seconds);
  if (s < 60) return t("models.s", { s });
  const m = Math.floor(s / 60);
  if (m < 60) return t("models.min_s", { m, v: s % 60 });
  return t("models.h_min", { v: Math.floor(m / 60), v2: m % 60 });
}

/** Bytes already on disk for a state, if it has a progress notion. */
export function stateProgress(state: ModelState): { done: number; total: number } | null {
  if (state.status === "downloading" || state.status === "paused") {
    return { done: state.downloaded_bytes, total: state.total_bytes };
  }
  return null;
}

/** Vietnamese message for a model store error (as rejected by `invoke`). */
export function errorMessage(err: unknown): string {
  const e = (typeof err === "object" && err !== null ? err : { code: String(err) }) as ModelErrorView;
  switch (e.code) {
    case "insufficient_disk": {
      const missing = Number(e.needed) - Number(e.available);
      return t("models.not_enough_disk_space_short", {
        v: formatBytes(missing),
        v2: formatBytes(Number(e.needed)),
        v3: formatBytes(Number(e.available)),
      });
    }
    case "checksum_mismatch":
      return t("models.the_downloaded_file_is_damaged", { v: String(e.file) });
    case "network":
      return t("models.network_error", { v: String(e.message ?? "") });
    case "host_not_allowed":
      return t("models.the_download_source_isn_t", { v: String(e.host) });
    case "not_installed":
      return t("models.the_model_hasn_t_been");
    case "kind_mismatch":
      return t("models.wrong_model_type");
    case "not_found":
      return t("models.model_not_found");
    case "hardware_insufficient": {
      const reasons = (Array.isArray(e.reasons) ? e.reasons : []) as BlockReason[];
      return reasons.map(blockReasonText).join("; ") || t("models.this_computer_can_t_run");
    }
    case "app_too_old":
      return t("models.this_model_needs_a_newer");
    case "retired":
      return t("models.this_model_has_been_retired");
    case "update_required":
      return t("models.update_the_app_before_downloading");
    case "invalid_state":
      return t("models.this_can_t_be_done");
    case "io":
      return t("models.file_read_write_error", { v: String(e.message ?? "") });
    default:
      return t("models.error", { code: e.code });
  }
}
