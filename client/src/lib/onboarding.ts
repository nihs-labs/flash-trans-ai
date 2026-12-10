// First-run guide (SPEC-010): pure helpers shared by `/welcome` and `+layout`.
import type { OsName } from "./api";
import {
  blockReasonText,
  canExplainModel,
  diskNeeded,
  isBlocked,
  pairMode,
  type MachineInfo,
  type ModelKind,
  type ModelView,
} from "./models";
import type { UpdateStatus } from "./update.svelte";
import { t } from "./i18n/index.svelte";

export const WELCOME_PATH = "/welcome";

/** Assumed download speed for the estimate shown in step 2 (SPEC-010 §6). */
export const ASSUMED_BYTES_PER_SEC = 5 * 1024 * 1024;

/** Longest wait for the first catalog sync before using the data at hand (AC-026-53). */
export const CATALOG_SYNC_WAIT_MS = 5000;

/** Interval between permission re-checks in step 3 (AC-010-04). */
export const PERMISSION_POLL_MS = 2000;

export type StepId = "language" | "models" | "permission" | "region";

export const STEPS: { id: StepId; label: string }[] = [
  {
    id: "language",
    get label() {
      return t("onboarding.language");
    },
  },
  {
    id: "models",
    get label() {
      return t("onboarding.model");
    },
  },
  {
    id: "permission",
    get label() {
      return t("onboarding.permission");
    },
  },
  {
    id: "region",
    get label() {
      return t("onboarding.region");
    },
  },
];

/** Only Linux has no OS OCR engine (SPEC-003 AC-003-01). */
export function needsOcrModel(os: OsName): boolean {
  return os !== "macos" && os !== "windows";
}

/** Screen Recording permission exists only on macOS (AC-010-04/05). */
export function needsPermission(os: OsName): boolean {
  return os === "macos";
}

/** Kinds the user must have an active model for on this OS. */
export function requiredKinds(os: OsName): ModelKind[] {
  return needsOcrModel(os) ? ["ocr", "translate"] : ["translate"];
}

/**
 * The model suggested for `kind` (AC-010-03): the first downloadable model that
 * matches this machine's RAM tier (AC-006-04), else the first one that fits.
 */
export function suggestModel(models: ModelView[], kind: ModelKind): ModelView | null {
  const usable = models.filter((m) => m.kind === kind && m.status === "active" && !isBlocked(m));
  // Never suggest a blocked or "may be slow" model (SPEC-010 §6, AC-026-16).
  return usable.find((m) => m.fit === "recommended") ?? usable.find((m) => m.fit === "ok") ?? null;
}

/**
 * The explanation model offered next to a translation model that only
 * translates (SPEC-045 AC-045-51): the one suggested to explain on this
 * machine. `null` when the translation model explains itself (AC-045-52),
 * or nothing suitable can be downloaded.
 */
export function suggestExplainer(models: ModelView[], translate: ModelView | null): ModelView | null {
  if (!translate || canExplainModel(translate)) return null;
  return (
    models.find(
      (m) => m.explain_recommended && canExplainModel(m) && m.status === "active" && !isBlocked(m),
    ) ?? null
  );
}

export interface ExplainerOffer {
  model: ModelView;
  mode: "concurrent" | "swap";
  /** The checkbox starts on: both fit in RAM together and on disk (AC-045-51). */
  defaultOn: boolean;
  /** MB of free disk still missing for both downloads; 0 when it fits. */
  missingMb: number;
}

/** The second row of step 2: its mode, default and disk check. */
export function explainerOffer(
  translate: ModelView,
  explain: ModelView,
  machine: MachineInfo | null,
): ExplainerOffer {
  const mode = pairMode(translate, explain, machine) === "concurrent" ? "concurrent" : "swap";
  const free = machine?.free_disk_bytes;
  // A model that is already on disk needs no space for its download.
  const toDownload = [translate, explain]
    .filter((m) => m.state.status !== "installed")
    .reduce((sum, m) => sum + m.size_bytes, 0);
  const need = diskNeeded(toDownload, machine);
  const missingMb = free === undefined ? 0 : Math.max(0, Math.ceil((need - free) / (1024 * 1024)));
  return { model: explain, mode, defaultOn: mode === "concurrent" && missingMb === 0, missingMb };
}

/**
 * Text for "no valid translation model" (AC-026-42): the lightest model's block
 * reasons. `null` when there is a model to suggest or no model is listed.
 */
export function noValidModelMessage(models: ModelView[], kind: ModelKind): string | null {
  if (kind !== "translate" || suggestModel(models, kind)) return null;
  const all = models.filter((m) => m.kind === kind && m.status === "active");
  const blocked = all.filter(isBlocked);
  if (blocked.length === 0) return null;
  const lightest = blocked.reduce((a, b) => (b.ram_required_mb < a.ram_required_mb ? b : a));
  const reasons = (lightest.blocked_reasons ?? []).map(blockReasonText).join("; ");
  return t("onboarding.this_computer_isn_t_powerful", { reasons });
}

/** Active, installed model of `kind` (the step is done when every required kind has one). */
export function hasActive(models: ModelView[], kind: ModelKind): boolean {
  return models.some((m) => m.kind === kind && m.active && m.state.status === "installed");
}

export function estimateSeconds(bytes: number): number {
  return bytes / ASSUMED_BYTES_PER_SEC;
}

/**
 * Whether the app should open the guide (AC-010-01/07/08): never for overlay
 * windows or the guide itself, never before the settings and the update status
 * are known, and never while a forced update is pending. The layout opens it at
 * most once per app start, so links out of the guide (Thư viện) still work.
 */
export function shouldShowWelcome(input: {
  path: string;
  bare: boolean;
  completed: boolean | undefined;
  updateReady: boolean;
  updateStatus: UpdateStatus | undefined;
}): boolean {
  const inGuide = input.path === WELCOME_PATH || input.path.startsWith(`${WELCOME_PATH}/`);
  if (input.bare || inGuide) return false;
  if (input.completed !== false || !input.updateReady) return false;
  return input.updateStatus !== "required";
}
