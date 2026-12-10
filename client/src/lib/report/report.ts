// Bug report flow (SPEC-056 AC-056-62..65): the text is cleaned by Rust, shown in full, and the
// app only opens a prefilled GitHub issue in the browser. It never sends anything itself.
import { invoke } from "@tauri-apps/api/core";
import { clipboardWrite } from "$lib/clipboard";
import { buildIssueUrl, type IssueDraft } from "./issue-url";

export const FIELD_IDS = ["app_version", "os", "description", "steps", "logs"] as const;
export type FieldId = (typeof FIELD_IDS)[number];

const clean = (text: string) => invoke<string>("report_sanitize", { text });

/** Every free-text field goes through the public sanitising profile of Rust (AC-056-61). */
export async function sanitizeDraft(d: IssueDraft): Promise<IssueDraft> {
  const [os, description, steps, logs] = await Promise.all([d.os, d.description, d.steps, d.logs].map(clean));
  return { ...d, os, description, steps, logs };
}

/** The whole report as plain text, for the Copy button. */
export function fullText(d: IssueDraft): string {
  return FIELD_IDS.map((id) => `## ${id}\n${d[id]}`).join("\n\n");
}

export async function copyReport(d: IssueDraft): Promise<void> {
  await clipboardWrite(fullText(d));
}

/** Opens the prefilled issue form; when the link had to be cut, the full text goes to the clipboard first. */
export async function openIssue(d: IssueDraft): Promise<{ truncated: boolean }> {
  const { url, truncated } = buildIssueUrl(d);
  if (truncated) await copyReport(d);
  await invoke<void>("open_external", { url });
  return { truncated };
}
