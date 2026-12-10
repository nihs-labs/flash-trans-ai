// Developer settings (SPEC-043): only loaded in debug builds. No switch is left since SPEC-055.
import { invoke } from "@tauri-apps/api/core";

// eslint-disable-next-line @typescript-eslint/no-empty-object-type
export interface DevSettings {}

export const DEV_DEFAULTS: DevSettings = {};

export const devApi = {
  get: () => invoke<DevSettings>("dev_settings_get"),
  set: (settings: DevSettings) => invoke<DevSettings>("dev_settings_set", { settings }),
};

class DevStore {
  settings = $state<DevSettings>({ ...DEV_DEFAULTS });
  error = $state<string | null>(null);

  async load() {
    try {
      this.settings = await devApi.get();
    } catch {
      this.settings = { ...DEV_DEFAULTS };
    }
  }

  /** Saves the whole object; on failure the controls go back (AC-043-27). */
  async save(next: DevSettings) {
    const prev = this.settings;
    this.settings = next;
    this.error = null;
    try {
      this.settings = await devApi.set(next);
    } catch {
      this.settings = prev;
      this.error = "Không lưu được cài đặt Develop";
    }
  }
}

export const dev = new DevStore();
