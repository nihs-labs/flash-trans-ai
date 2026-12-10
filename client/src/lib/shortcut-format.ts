// Shortcut display per OS (SPEC-001 AC-15, SPEC-008 AC-09) and key recording (AC-008-08).
import type { OsName } from "./api";
import { t } from "./i18n/index.svelte";

const MAC: Record<string, string> = {
  CMDORCTRL: "⌘",
  COMMANDORCONTROL: "⌘",
  SUPER: "⌘",
  CMD: "⌘",
  COMMAND: "⌘",
  CTRL: "⌃",
  CONTROL: "⌃",
  ALT: "⌥",
  OPTION: "⌥",
  SHIFT: "⇧",
};
const PC: Record<string, string> = {
  CMDORCTRL: "Ctrl",
  COMMANDORCONTROL: "Ctrl",
  CTRL: "Ctrl",
  CONTROL: "Ctrl",
  SUPER: "Win",
  CMD: "Win",
  COMMAND: "Win",
  ALT: "Alt",
  OPTION: "Alt",
  SHIFT: "Shift",
};
const KEY_LABELS: Record<string, string> = {
  SPACE: "Space",
  ENTER: "Enter",
  TAB: "Tab",
  UP: "↑",
  DOWN: "↓",
  LEFT: "←",
  RIGHT: "→",
};

/** "CmdOrCtrl+Shift+E" → ["⌘","⇧","E"] on macOS, ["Ctrl","Shift","E"] elsewhere. */
export function formatAccelerator(accelerator: string, os: OsName): string[] {
  const table = os === "macos" ? MAC : PC;
  return accelerator
    .split("+")
    .map((t) => t.trim())
    .filter(Boolean)
    .map((t) => {
      const u = t.toUpperCase();
      return table[u] ?? KEY_LABELS[u] ?? (u.length === 1 ? u : t);
    });
}

const MODIFIER_CODES = new Set([
  "ShiftLeft",
  "ShiftRight",
  "ControlLeft",
  "ControlRight",
  "AltLeft",
  "AltRight",
  "MetaLeft",
  "MetaRight",
]);

function keyFromCode(code: string): string | null {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
  const named: Record<string, string> = {
    Space: "Space",
    Enter: "Enter",
    Tab: "Tab",
    ArrowUp: "Up",
    ArrowDown: "Down",
    ArrowLeft: "Left",
    ArrowRight: "Right",
    Minus: "Minus",
    Equal: "Equal",
    Comma: "Comma",
    Period: "Period",
    Slash: "Slash",
  };
  return named[code] ?? null;
}

export type RecordResult =
  | { kind: "pending" } // only modifiers so far
  | { kind: "cancel" }
  | { kind: "invalid"; reason: string }
  | { kind: "ok"; accelerator: string };

/**
 * Turns a keydown into an accelerator. On macOS ⌘ maps to CmdOrCtrl, elsewhere
 * Ctrl does, so a recorded shortcut stays portable.
 */
export function acceleratorFromEvent(
  e: Pick<KeyboardEvent, "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">,
  os: OsName,
): RecordResult {
  if (e.code === "Escape") return { kind: "cancel" };
  if (MODIFIER_CODES.has(e.code)) return { kind: "pending" };
  const key = keyFromCode(e.code);
  if (!key) return { kind: "invalid", reason: t("shortcut_format.this_key_can_t_be") };
  const mods: string[] = [];
  const primary = os === "macos" ? e.metaKey : e.ctrlKey;
  if (primary) mods.push("CmdOrCtrl");
  if (os === "macos" && e.ctrlKey) mods.push("Ctrl");
  if (os !== "macos" && e.metaKey) mods.push("Super");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (mods.length === 0) return { kind: "invalid", reason: t("shortcut_format.at_least_one_modifier_key") };
  return { kind: "ok", accelerator: [...mods, key].join("+") };
}
