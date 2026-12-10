// Power source / battery saver store (SPEC-021 AC-021-41, AC-021-45).
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { powerStatus, type PowerInfo } from "./api";
import { t } from "./i18n/index.svelte";

export const POWER_EVENT = "power://changed";

/** The line under "Tiết kiệm pin" in Settings (AC-021-41). */
export function powerLine(i: PowerInfo | null): string {
  if (!i) return "";
  switch (i.status) {
    case "battery":
      return i.saver_active ? t("power.on_battery_saving_power") : t("power.on_battery");
    case "ac":
      return t("power.plugged_in");
    case "no_battery":
      return t("power.no_battery");
    default:
      return t("power.can_t_read_the_power");
  }
}

function createPower() {
  let info = $state<PowerInfo | null>(null);
  const unlisten: UnlistenFn[] = [];
  return {
    get info() {
      return info;
    },
    set(i: PowerInfo | null) {
      info = i;
    },
    async connect() {
      if (unlisten.length) return;
      unlisten.push(await listen<PowerInfo>(POWER_EVENT, ({ payload }) => (info = payload)));
      try {
        info = await powerStatus();
      } catch {
        /* core not ready yet */
      }
    },
    disconnect() {
      unlisten.splice(0).forEach((u) => u());
    },
  };
}

export const power = createPower();
