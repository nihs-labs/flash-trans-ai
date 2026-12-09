// Default shortcuts shown on the site (SPEC-023). Data lives in shortcuts.json, the one source;
// the Rust test ac_023_50 keeps it equal to ShortcutSettings::default().

import data from "./shortcuts.json";

export interface ShortcutEntry {
  id: "select_region" | "toggle_translate" | "pinned_regions";
  accelerator: string;
  mac: string;
  other: string;
  default: { macos: boolean; windows: boolean; linux: boolean };
}

export const shortcuts = data.shortcuts as ShortcutEntry[];

export function shortcut(id: ShortcutEntry["id"]): ShortcutEntry {
  const s = shortcuts.find((x) => x.id === id);
  if (!s) throw new Error(`shortcut ${id} is not in shortcuts.json`);
  return s;
}

/** Every shortcut string of the default set, in both display forms. */
export const shortcutForms = (): string[] => shortcuts.flatMap((s) => [s.mac, s.other]);
