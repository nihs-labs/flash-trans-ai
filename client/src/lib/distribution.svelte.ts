// How this copy was installed (SPEC-057): `store` = the Microsoft Store (MSIX) build, which the Store updates, so the app
// shows no update UI and no "open at login"; `direct` = everything else.
import { invoke } from "@tauri-apps/api/core";

export type Distribution = "direct" | "store";

class DistributionState {
  value = $state<Distribution>("direct");
  private loading: Promise<void> | null = null;

  get isStore(): boolean {
    return this.value === "store";
  }

  /** Asks the core once (the answer cannot change during a session); any failure keeps `direct`. */
  load(): Promise<void> {
    this.loading ??= (async () => {
      try {
        this.value = (await invoke<string>("app_distribution")) === "store" ? "store" : "direct";
      } catch {
        this.value = "direct";
      }
    })();
    return this.loading;
  }

  /** For tests: forget the cached answer. */
  reset() {
    this.loading = null;
    this.value = "direct";
  }
}

export const distribution = new DistributionState();
