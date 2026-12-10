// Background run + tray icon (SPEC-020): status the Settings page needs from the core.
import { invoke } from "@tauri-apps/api/core";

export interface BackgroundStatus {
  /** False when the system has no tray icon (AC-020-13): closing the window quits. */
  tray_available: boolean;
  platform: "macos" | "windows" | "linux";
  /** Autostart entry as the OS reports it (AC-020-09). */
  launch_at_login: boolean;
}

export const backgroundApi = {
  status: () => invoke<BackgroundStatus>("background_status"),
  /** Registers / removes the OS autostart entry; resolves with what the OS now says. */
  setLaunchAtLogin: (enabled: boolean) => invoke<boolean>("background_set_launch_at_login", { enabled }),
};

/** Event the tray menu sends to the main window to switch page. */
export const NAVIGATE_EVENT = "tray://navigate";
