// Release notes for "What's new" and the latest version (SPEC-016 AC-016-15).
// Fetched from the SPEC-012 API at build time; on any error the build falls back to the
// snapshot kept in the repo (`src/data/releases/*.json`, a copy of `server/releases/`) and never fails.

import seo from "../../seo.config";
import type { Lang } from "../i18n/langs";

export type LocalizedText = Partial<Record<string, string>>;
export interface ReleaseItem {
  type: "new" | "improved" | "fixed";
  text: LocalizedText;
}
export interface ReleaseNote {
  version: string;
  channel?: string;
  date: string;
  summary: LocalizedText;
  items: ReleaseItem[];
}
export interface ReleaseData {
  releases: ReleaseNote[];
  source: "api" | "snapshot";
}

const SNAPSHOT = Object.values(
  import.meta.glob<ReleaseNote>("./releases/*.json", { eager: true, import: "default" }),
);

const semver = (v: string) =>
  v
    .split(/[.+-]/)
    .slice(0, 3)
    .map((n) => Number.parseInt(n, 10) || 0);
function newestFirst(a: ReleaseNote, b: ReleaseNote): number {
  const [x, y] = [semver(a.version), semver(b.version)];
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return y[i] - x[i];
  return 0;
}

function isNote(x: unknown): x is ReleaseNote {
  const n = x as ReleaseNote;
  return (
    !!n &&
    typeof n.version === "string" &&
    /^\d+\.\d+\.\d+/.test(n.version) &&
    typeof n.date === "string" &&
    /^\d{4}-\d{2}-\d{2}$/.test(n.date) &&
    typeof n.summary === "object" &&
    n.summary !== null
  );
}

function normalize(list: unknown[]): ReleaseNote[] {
  return list
    .filter(isNote)
    .filter((n) => (n.channel ?? "stable") === "stable")
    .map((n) => ({ ...n, items: Array.isArray(n.items) ? n.items : [] }))
    .sort(newestFirst);
}

export const snapshotReleases = (): ReleaseNote[] => normalize(SNAPSHOT);

export interface LoadOptions {
  apiUrl?: string;
  fetchImpl?: typeof fetch;
  timeoutMs?: number;
  log?: (msg: string) => void;
}

/** Releases from `GET {apiUrl}/v1/app/releases`, or the repo snapshot if that fails. */
export async function loadReleases(opts: LoadOptions = {}): Promise<ReleaseData> {
  const { apiUrl = "", fetchImpl = fetch, timeoutMs = 8000, log = console.warn } = opts;
  if (apiUrl) {
    try {
      const url = `${apiUrl.replace(/\/+$/, "")}/v1/app/releases?channel=stable&limit=50`;
      const res = await fetchImpl(url, { signal: AbortSignal.timeout(timeoutMs) });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const body = (await res.json()) as { releases?: unknown };
      if (!Array.isArray(body.releases)) throw new Error("response has no releases array");
      const releases = normalize(body.releases);
      if (releases.length === 0) throw new Error("no valid stable release in response");
      return { releases, source: "api" };
    } catch (e) {
      log(`[landing] release API unavailable (${(e as Error).message}); using repo snapshot`);
    }
  }
  return { releases: snapshotReleases(), source: "snapshot" };
}

let cached: Promise<ReleaseData> | undefined;
/** Memoized for the whole build: every page sees the same version. */
export function getReleases(): Promise<ReleaseData> {
  cached ??= loadReleases({ apiUrl: seo.apiUrl });
  return cached;
}

export async function latestRelease(): Promise<ReleaseNote> {
  const { releases } = await getReleases();
  const first = releases[0];
  if (!first) throw new Error("no release notes found (src/data/releases/*.json)");
  return first;
}

/** Text in `lang`, falling back to English, then Vietnamese. */
export function pick(text: LocalizedText, lang: Lang): string {
  return text[lang] ?? text.en ?? text.vi ?? Object.values(text)[0] ?? "";
}
