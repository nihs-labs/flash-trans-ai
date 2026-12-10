// Sandbox status of the model process (SPEC-027 AC-027-14, 15, 16, 18). Local only.
import { invoke } from "@tauri-apps/api/core";
import { hasKey, t } from "./i18n/index.svelte";

export type SandboxState = "active" | "partial" | "unavailable" | "disabled";

export interface SandboxStatus {
  state: SandboxState;
  /** `macos_seatbelt` | `windows_appcontainer` | `linux_seccomp_landlock` | `linux_seccomp` */
  mechanism: string | null;
  network: string;
  files: string;
  detail: string | null;
  /** What `detail` means as a code; worded with `sandbox.detail.<code>` (SPEC-030). */
  detail_code?: string | null;
  detail_params?: Record<string, string>;
  /** Windows: one UAC grant is needed first (AC-027-16). */
  needs_consent: boolean;
}

export const sandboxApi = {
  status: () => invoke<SandboxStatus>("sandbox_status"),
  grantLoopback: () => invoke<void>("sandbox_grant_loopback"),
};

const MECHANISMS: Record<string, string> = {
  macos_seatbelt: "macOS Seatbelt",
  windows_appcontainer: "Windows AppContainer",
  linux_seccomp_landlock: "Linux seccomp + Landlock",
  linux_seccomp: "Linux seccomp",
};

/** One line for Settings > Bảo mật (AC-027-18). */
export function sandboxLine(st: SandboxStatus): string {
  const head = t("sandbox.sandboxed_translation_model");
  const detail = sandboxDetail(st);
  switch (st.state) {
    case "active":
      return t("sandbox.on", { head, v: MECHANISMS[st.mechanism ?? ""] ?? "" });
    case "partial":
      return t("sandbox.partly_on", { head, detail });
    case "unavailable":
      return t("sandbox.unavailable", { head, detail });
    default:
      return t("sandbox.off_dev_build", { head });
  }
}

/** The explanation of a status in the UI language; the technical English text is the last resort. */
export function sandboxDetail(st: Pick<SandboxStatus, "detail" | "detail_code" | "detail_params">): string {
  const key = `sandbox.detail.${st.detail_code ?? ""}`;
  if (st.detail_code && hasKey(key)) return t(key, st.detail_params ?? {});
  return st.detail ?? "";
}

/** The message shown instead of a translation (AC-027-14). */
export function unavailableMessage(
  st: Pick<SandboxStatus, "detail" | "detail_code" | "detail_params">,
): string {
  return t("sandbox.can_t_run_the_translation", { v: sandboxDetail(st) });
}

export const consentText = () => t("sandbox.flashtransai_needs_administrator_permission_once");

/** The explanation dialog opens by itself once per app session (AC-027-16). */
let prompted = false;
export function shouldPromptConsent(st: SandboxStatus | null): boolean {
  if (!st || !st.needs_consent || prompted) return false;
  prompted = true;
  return true;
}
/** Tests only. */
export function resetConsentPrompt() {
  prompted = false;
}
