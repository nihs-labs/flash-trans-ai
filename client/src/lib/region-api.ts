// Region selection API (SPEC-001).
import { invoke } from "@tauri-apps/api/core";

export interface PhysicalRegion {
  x: number;
  y: number;
  width: number;
  height: number;
  monitor_id: string;
  monitor_name: string;
  scale_factor: number;
}

export interface RegionState {
  region: PhysicalRegion | null;
  status: "none" | "valid" | "invalid";
  frame_visible: boolean;
  selecting: boolean;
}

export interface LogicalRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** What a selector window starts from (`edit` = adjust the current region). */
export interface SelectorInit {
  edit: LogicalRect | null;
}

export const REGION_EVENT = "region://changed";

export const regionApi = {
  get: () => invoke<RegionState>("region_get"),
  start: () => invoke<void>("region_select_start"),
  /** "Chỉnh vùng": overlay only on the monitor holding the region (AC-001-28). */
  edit: () => invoke<void>("region_edit_start"),
  selectorInit: () => invoke<SelectorInit | null | undefined>("region_selector_init"),
  cancel: () => invoke<void>("region_cancel"),
  confirm: (rect: LogicalRect) => invoke<RegionState>("region_confirm", { rect }),
  /** ⇧Enter: confirm, then start translating like `toggle_translate` (AC-001-61). */
  confirmAndStart: (rect: LogicalRect) => invoke<RegionState>("region_confirm_and_start", { rect }),
  clear: () => invoke<RegionState>("region_clear"),
  setFrameVisible: (visible: boolean) => invoke<RegionState>("region_frame_visible", { visible }),
};

/** Answer of `toolbar_start` (SPEC-036 AC-036-84): the reason code only, never a message. */
export interface StartOutcome {
  started: boolean;
  reason?: string;
}

/** Control bar attached to the region (AC-001-52..57). */
export const toolbarApi = {
  /** ▶: starts like `toggle_translate`; Rust shows the main window on refusal (AC-001-54/55). */
  start: () => invoke<StartOutcome | undefined>("toolbar_start"),
  /** A `no_text` / error badge needs to be seen: Rust shows the bar for `ms` (≤ 5000, SPEC-036 AC-036-96). */
  attention: (ms: number) => invoke<void>("toolbar_attention", { ms }),
  /** ✕ Ẩn: hidden until the pointer next comes near (AC-001-57). */
  dismiss: () => invoke<void>("toolbar_dismiss"),
  /**
   * A copy button is showing "Đã chép" / "Không chép được" for `ms`: Rust keeps the
   * bar visible that long even if the pointer leaves (AC-001-74). Carries no text.
   */
  copyFeedback: (ms: number) => invoke<void>("toolbar_copy_feedback", { ms }),
};
