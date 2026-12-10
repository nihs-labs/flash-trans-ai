// The one way text reaches the clipboard (SPEC-005 AC-005-17..28, Q7): a Rust
// command, so a window without focus (the floating window) works too and tests
// can replace it. The command logs the length only (AC-005-28).
import { invoke } from "@tauri-apps/api/core";
import { t } from "./i18n/index.svelte";

/** Toast text when writing fails (AC-005-25); never contains the copied text. */
export const copyFailedMessage = () => t("clipboard.couldn_t_copy_to_the");

/** Rejects when the OS refuses; callers show the failure where they live. */
export function clipboardWrite(text: string): Promise<void> {
  return invoke<void>("clipboard_write_text", { text });
}
