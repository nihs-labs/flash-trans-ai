// Fake GitHub release answers and downloads.json data for the tests (no network).
// The fixtures in src/data/fixtures/github-release/ keep the shape of the real API answer
// (name, state, size, digest per asset), with the names of an `-unsigned` 0.1.0-rc.1 release.
import { vi } from "vitest";
import data from "../data/downloads.json";
import type { DownloadsData, Fetcher, GhRelease } from "../data/downloads";

type Fixture =
  { status: number; body: unknown } | { status: number; text: string } | { throws: string } | { hang: true };

const files = import.meta.glob<Fixture>("../data/fixtures/github-release/*.json", {
  eager: true,
  import: "default",
});

export const fixture = (name: string): Fixture => {
  const f = files[`../data/fixtures/github-release/${name}.json`];
  if (!f) throw new Error(`no fixture ${name}`);
  return structuredClone(f);
};

/** The release body of a fixture (only for fixtures that have one). */
export const releaseOf = (name: string): GhRelease => (fixture(name) as { body: GhRelease }).body;

export interface FakeFetcher {
  fetcher: Fetcher;
  calls: { url: string; headers: Record<string, string> }[];
}

/** A fetcher answering with `f` (a fixture name or a fixture object) and recording its calls. */
export function fakeFetcher(f: string | Fixture): FakeFetcher {
  const fx = typeof f === "string" ? fixture(f) : f;
  const calls: FakeFetcher["calls"] = [];
  const fetcher: Fetcher = (url, init) => {
    calls.push({ url, headers: init.headers });
    if ("throws" in fx) return Promise.reject(new Error(fx.throws));
    if ("hang" in fx) return new Promise(() => {});
    return Promise.resolve({
      status: fx.status,
      json: () =>
        "text" in fx ? Promise.resolve().then(() => JSON.parse(fx.text)) : Promise.resolve(fx.body),
    });
  };
  return { fetcher, calls };
}

/** The repository URL, from downloads.json (declared there once). */
export const REPO: string = data.repo;

const SLOTS = [
  { os: "macos", arch: "aarch64", end: "_aarch64-unsigned.dmg" },
  { os: "windows", arch: "x86_64", end: "_x64-setup-unsigned.exe" },
  { os: "linux", arch: "x86_64", end: "_amd64.AppImage" },
  { os: "linux", arch: "x86_64", end: "_amd64.deb" },
] as const;

/** downloads.json data for `version` with nothing verified yet (`D-null`). */
export function dNull(version = "0.1.0-rc.1"): DownloadsData {
  return {
    version,
    releasedAt: "2026-12-10",
    repo: REPO,
    files: SLOTS.map((s) => ({
      os: s.os,
      arch: s.arch,
      file: `FlashTransAI_${version}${s.end}`,
      size: null,
      sha256: null,
    })),
  };
}

/** `D-verified`: all four files verified, values copied from the `ok` fixture. */
export function dVerified(): DownloadsData {
  const d = dNull();
  const ok = releaseOf("ok");
  for (const f of d.files) {
    const a = ok.assets.find((x) => x.name === f.file);
    if (!a) throw new Error(`fixture ok has no ${f.file}`);
    f.size = a.size;
    f.sha256 = (a.digest ?? "").replace(/^sha256:/, "");
  }
  return d;
}

/** `D-mixed`: macOS and Windows verified, the two Linux files not. */
export function dMixed(): DownloadsData {
  const d = dVerified();
  for (const f of d.files.filter((x) => x.os === "linux")) {
    f.size = null;
    f.sha256 = null;
  }
  return d;
}

/** Stable-version data for the `ok-stable` fixture (signed names, version 1.3.0). */
export function dStable(): DownloadsData {
  const d = dVerified();
  d.version = "1.3.0";
  for (const f of d.files) {
    f.file = f.file.replace("0.1.0-rc.1", "1.3.0").replace("-unsigned", "");
    f.size = null;
    f.sha256 = null;
  }
  return d;
}

/** Collects `console.warn`-style messages. */
export const warnings = () => {
  const list: string[] = [];
  return { list, warn: (m: string) => void list.push(m) };
};

export { vi };
