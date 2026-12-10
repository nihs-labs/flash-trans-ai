// Builds the prefilled GitHub issue-form URL (SPEC-056 AC-056-63). The app only opens it
// in the browser; nothing is sent by the app itself (AC-056-64).
import fields from "./issue-fields.json";

export const REPO = "nihs-labs/flash-trans-ai";
export const MAX_URL_BYTES = 8000;
export const TRUNCATED_NOTE = "(đã cắt — dùng nút Chép để dán đầy đủ)";

export type IssueDraft = {
  title: string;
  app_version: string;
  os: string;
  description: string;
  steps: string;
  logs: string;
};

export type IssueUrl = { url: string; truncated: boolean };

const enc = (v: string) => encodeURIComponent(v);

function build(d: IssueDraft): string {
  const q = [
    `template=${enc(fields.template)}`,
    `title=${enc(d.title)}`,
    ...fields.fields.map((id) => `${id}=${enc(d[id as keyof IssueDraft])}`),
  ];
  return `https://github.com/${REPO}/issues/new?${q.join("&")}`;
}

/** Keeps the last characters of `text` (newest log lines) so the encoded URL fits. */
function shrink(text: string, keepTail: boolean, fits: (t: string) => boolean): string {
  if (fits(text)) return text;
  let lo = 0;
  const cut = (n: number) => {
    const part = keepTail ? [...text].slice(-n).join("") : [...text].slice(0, n).join("");
    return keepTail ? `${TRUNCATED_NOTE}\n${part}` : `${part}\n${TRUNCATED_NOTE}`;
  };
  let hi = [...text].length;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    if (fits(cut(mid))) lo = mid;
    else hi = mid - 1;
  }
  return cut(lo);
}

/** Truncates `logs`, then `steps`, then `description`; title / version / os are never cut. */
export function buildIssueUrl(draft: IssueDraft, max = MAX_URL_BYTES): IssueUrl {
  let d = { ...draft };
  if (build(d).length <= max) return { url: build(d), truncated: false };
  for (const key of ["logs", "steps", "description"] as const) {
    d = { ...d, [key]: "" };
    const room = (t: string) => build({ ...d, [key]: t }).length <= max;
    if (room(TRUNCATED_NOTE)) {
      d = { ...d, [key]: shrink(draft[key], key === "logs", room) };
      return { url: build(d), truncated: true };
    }
    d = { ...d, [key]: TRUNCATED_NOTE };
  }
  return { url: build(d), truncated: true };
}
