// Tooltip commands (SPEC-001 AC-001-75..98). Text is always a `title` string, never screen content.
import { invoke } from "@tauri-apps/api/core";
import type { TipRect } from "./machine";

export interface TooltipText {
  seq: number;
  text: string;
}

export const tooltipApi = {
  /** Owner page: the pointer rested on an element with this `title`. */
  show: (text: string, anchor: TipRect) => invoke<void>("tooltip_show", { text, anchor }),
  hide: () => invoke<void>("tooltip_hide"),
  /** Tooltip page, once on mount: the text to show, if a request is waiting. */
  ready: () => invoke<TooltipText | null>("tooltip_ready"),
  /** Tooltip page: size (CSS px) of the text of `seq`; Rust places and shows the window. */
  measured: (seq: number, w: number, h: number) => invoke<void>("tooltip_measured", { seq, w, h }),
};

export const TOOLTIP_POINTER_EVENT = "tooltip://pointer";
export const TOOLTIP_LEAVE_EVENT = "tooltip://leave";
export const TOOLTIP_TEXT_EVENT = "tooltip://text";
