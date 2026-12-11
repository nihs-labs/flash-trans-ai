// Installer list for the Download page and the download buttons (AC-016-14, AC-016-21, AC-016-48..58, AC-016-84).
//
// `downloads.json` lists the installers of one release (written by `pnpm downloads:update`). At build
// time `checkRelease` asks the GitHub API whether that release really has those files, and
// `resolveBuilds` turns the answer into links: a published file links straight to the release asset
// (the browser downloads it and stays on the page); anything else links to the Releases page.

import data from "./downloads.json";
import type { Lang } from "../i18n/langs";

export type Os = "macos" | "windows" | "linux";
export type Arch = "aarch64" | "x86_64";

export interface DownloadFile {
  os: Os;
  arch: Arch;
  file: string;
  /** Bytes, verified by `downloads:update`; null = not verified. */
  size: number | null;
  sha256: string | null;
}

export interface DownloadsData {
  version: string;
  releasedAt: string | null;
  repo: string;
  files: DownloadFile[];
}

export interface Build {
  os: Os;
  arch: Arch;
  /** Exact asset name; empty for a placeholder. */
  file: string;
  /** Direct asset URL when published, the Releases page otherwise. */
  href: string;
  published: boolean;
  /** Bytes, null while unknown. */
  size: number | null;
  sha256: string | null;
  /** OS with no entry in downloads.json: a "coming soon" row instead of an error. */
  placeholder: boolean;
  /** Installer without a code signature / notarization (`-unsigned` in the name). */
  unsigned: boolean;
}

export const OS_LIST: Os[] = ["macos", "windows", "linux"];
export const OS_NAME: Record<Os, string> = { macos: "macOS", windows: "Windows", linux: "Linux" };

const D = data as unknown as DownloadsData;

/** The one place that knows the repository URL (AC-016-48). */
export const repoUrl: string = D.repo.replace(/\/+$/, "");
export const releasesUrl = `${repoUrl}/releases`;
export const downloadVersion: string = D.version;
export const releasedAt: string | null = D.releasedAt;

const SHA_RE = /^[0-9a-f]{64}$/;
const DIGEST_RE = /^sha256:([0-9a-f]{64})$/;
const posInt = (n: unknown): n is number => typeof n === "number" && Number.isInteger(n) && n > 0;

/** Verified by `downloads:update`: a real size and a SHA-256 (AC-016-51, D7). */
export const isVerified = (f: Pick<DownloadFile, "size" | "sha256">): boolean =>
  posInt(f.size) && typeof f.sha256 === "string" && SHA_RE.test(f.sha256);

export const isPrereleaseVersion = (version: string): boolean => /-rc\.\d+$/.test(version);

const tagOf = (d: Pick<DownloadsData, "version">) => `v${d.version}`;

/** Direct download URL of a release asset: the browser gets the file and stays on the landing page. */
export const assetUrl = (d: Pick<DownloadsData, "repo" | "version">, file: string): string =>
  `${d.repo.replace(/\/+$/, "")}/releases/download/${tagOf(d)}/${file}`;

// ---------------------------------------------------------------------------------------------
// Release check (build time)
// ---------------------------------------------------------------------------------------------
export interface GhAsset {
  name: string;
  state: string;
  size: number;
  digest?: string | null;
}
export interface GhRelease {
  tag_name: string;
  draft: boolean;
  prerelease: boolean;
  assets: GhAsset[];
}
export type ReleaseCheck = { kind: "found"; release: GhRelease } | { kind: "absent" } | { kind: "unknown" };

export interface FetchResponse {
  status: number;
  json(): Promise<unknown>;
}
export type Fetcher = (
  url: string,
  init: { headers: Record<string, string>; signal: AbortSignal },
) => Promise<FetchResponse>;

export interface CheckOptions {
  data?: Pick<DownloadsData, "repo" | "version">;
  warn?: (msg: string) => void;
  timeoutMs?: number;
}

const unknownBecause = (warn: (m: string) => void, reason: string): ReleaseCheck => {
  warn(`[landing] release check: ${reason}; using verified data from downloads.json`);
  return { kind: "unknown" };
};

/**
 * One request for the release `v<version>`. Only when `LANDING_RELEASE_CHECK=1`; never throws.
 * `unknown` = could not tell (check off, network, rate limit, bad answer).
 */
export async function checkRelease(
  fetcher: Fetcher = fetch as unknown as Fetcher,
  env: Record<string, string | undefined> = process.env,
  opts: CheckOptions = {},
): Promise<ReleaseCheck> {
  if (env.LANDING_RELEASE_CHECK !== "1") return { kind: "unknown" };
  const { data: d = D, warn = console.warn, timeoutMs = 10_000 } = opts;
  const m = /^https:\/\/github\.com\/([^/]+)\/([^/]+?)\/?$/.exec(d.repo);
  if (!m) return unknownBecause(warn, "downloads.json repo is not a GitHub URL");
  const headers: Record<string, string> = {
    Accept: "application/vnd.github+json",
    "User-Agent": "flashtrans-landing-build",
  };
  if (env.GITHUB_TOKEN) headers.Authorization = `Bearer ${env.GITHUB_TOKEN}`;
  const ctrl = new AbortController();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => {
      ctrl.abort();
      reject(new Error("timeout"));
    }, timeoutMs);
  });
  const ask = async (): Promise<ReleaseCheck> => {
    const res = await fetcher(`https://api.github.com/repos/${m[1]}/${m[2]}/releases/tags/${tagOf(d)}`, {
      headers,
      signal: ctrl.signal,
    });
    if (res.status === 404) return { kind: "absent" };
    if (res.status !== 200) return unknownBecause(warn, `HTTP ${res.status}`);
    let body: unknown;
    try {
      body = await res.json();
    } catch {
      return unknownBecause(warn, "bad JSON");
    }
    const r = body as Partial<GhRelease> | null;
    if (!r || typeof r !== "object" || typeof r.tag_name !== "string" || typeof r.draft !== "boolean")
      return unknownBecause(warn, "bad JSON");
    if (r.draft || r.tag_name !== tagOf(d)) return { kind: "absent" };
    return {
      kind: "found",
      release: {
        tag_name: r.tag_name,
        draft: false,
        prerelease: r.prerelease === true,
        assets: Array.isArray(r.assets) ? r.assets : [],
      },
    };
  };
  try {
    return await Promise.race([ask(), timeout]);
  } catch (e) {
    return unknownBecause(warn, e instanceof Error ? e.message : "request failed");
  } finally {
    clearTimeout(timer);
  }
}

// ---------------------------------------------------------------------------------------------
// Builds
// ---------------------------------------------------------------------------------------------
export interface Resolved {
  builds: Build[];
  /** Show the "preview build" label. */
  preview: boolean;
  /** The repository Releases page (fallback target of every link that is not published). */
  releasesUrl: string;
  /** Direct URL of SHA256SUMS when the release has it. */
  sumsUrl: string | null;
}

/** Which installers are published, with their links, sizes and SHA-256 (AC-016-49..53, 56, 84). */
export function resolveBuilds(
  d: DownloadsData,
  check: ReleaseCheck,
  warn: (msg: string) => void = console.warn,
): Resolved {
  const repo = d.repo.replace(/\/+$/, "");
  const releases = `${repo}/releases`;
  const pending = (f: DownloadFile): Build => ({
    os: f.os,
    arch: f.arch,
    file: f.file,
    href: releases,
    published: false,
    size: null,
    sha256: null,
    placeholder: false,
    unsigned: f.file.includes("-unsigned."),
  });
  const published = (f: DownloadFile, size: number | null, sha256: string | null): Build => ({
    ...pending(f),
    href: assetUrl(d, f.file),
    published: true,
    size,
    sha256,
  });

  const builds: Build[] = d.files.map((f) => {
    if (check.kind === "absent") return pending(f);
    if (check.kind === "unknown") return isVerified(f) ? published(f, f.size, f.sha256) : pending(f);
    const a = check.release.assets.find((x) => x.name === f.file);
    if (!a || a.state !== "uploaded" || !posInt(a.size)) return pending(f);
    const digest = DIGEST_RE.exec(a.digest ?? "")?.[1];
    let sha: string | null = null;
    if (digest) {
      sha = digest;
      if (typeof f.sha256 === "string" && SHA_RE.test(f.sha256) && f.sha256 !== digest)
        warn(
          `[landing] release check: SHA-256 of ${f.file} in downloads.json differs from the GitHub digest; showing the digest`,
        );
    } else if (typeof f.sha256 === "string" && SHA_RE.test(f.sha256) && f.size === a.size) {
      sha = f.sha256;
    }
    return published(f, a.size, sha);
  });

  // An OS with no installer in the data still gets a (coming soon) entry.
  for (const os of OS_LIST) {
    if (builds.some((b) => b.os === os)) continue;
    builds.push({
      os,
      arch: os === "macos" ? "aarch64" : "x86_64",
      file: "",
      href: releases,
      published: false,
      size: null,
      sha256: null,
      placeholder: true,
      unsigned: false,
    });
  }
  builds.sort((a, b) => OS_LIST.indexOf(a.os) - OS_LIST.indexOf(b.os));

  const preview =
    isPrereleaseVersion(d.version) || (check.kind === "found" && check.release.prerelease === true);
  const sums = check.kind === "found" ? check.release.assets.find((a) => a.name === "SHA256SUMS") : undefined;
  const sumsUrl = sums && sums.state === "uploaded" && posInt(sums.size) ? assetUrl(d, "SHA256SUMS") : null;
  return { builds, preview, releasesUrl: releases, sumsUrl };
}

let cached: Promise<Resolved> | undefined;
/** Memoized for the whole build: one API request for every page. */
export function getBuilds(): Promise<Resolved> {
  cached ??= checkRelease().then((check) => resolveBuilds(D, check));
  return cached;
}

/** The data as committed (for components that take it as a prop in tests). */
export const downloadsData: DownloadsData = D;

/** Main installer of an OS: Apple Silicon for macOS (no Intel build), the first entry otherwise. */
export function primaryBuild(builds: Build[], os: Os): Build {
  const list = builds.filter((b) => b.os === os);
  const preferred = (os === "macos" ? list.find((b) => b.arch === "aarch64") : undefined) ?? list[0];
  if (!preferred) throw new Error(`no entry for ${os}`);
  return preferred;
}

/** Architecture label shown next to the OS (AC-016-21). */
export function archLabel(b: Pick<Build, "os" | "arch" | "file">): string {
  if (b.os === "macos") return b.arch === "aarch64" ? "Apple Silicon" : "Intel";
  const kind = b.file.endsWith(".deb") ? " · .deb" : b.file.endsWith(".AppImage") ? " · AppImage" : "";
  return `x64${kind}`;
}

export function formatSize(bytes: number | null, lang: Lang): string | null {
  if (bytes == null) return null;
  const mb = bytes / 1_000_000;
  const s = mb >= 10 ? Math.round(mb).toString() : mb.toFixed(1);
  return `${lang === "vi" ? s.replace(".", ",") : s} MB`;
}
