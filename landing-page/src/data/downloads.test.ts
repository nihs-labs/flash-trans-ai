// SPEC-016 §4.5: downloads.json, the build-time release check and the links built from it.
// No test uses the network: the fetcher is injected and answers from fixtures.
import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ROOT, walk } from "../test/dist";
import {
  REPO,
  dMixed,
  dNull,
  dStable,
  dVerified,
  fakeFetcher,
  fixture,
  releaseOf,
  warnings,
} from "../test/release-fixtures";
import data from "./downloads.json";
import { archLabel, checkRelease, resolveBuilds, type DownloadsData } from "./downloads";

const ENV_ON = { LANDING_RELEASE_CHECK: "1" };
const tag = (d: DownloadsData) => `v${d.version}`;
const direct = (d: DownloadsData, file: string) => `${REPO}/releases/download/${tag(d)}/${file}`;

/** `resolveBuilds(D, await checkRelease(fetcher, env))` as the build does it. */
async function resolve(d: DownloadsData, fixtureName: string, env: Record<string, string> = ENV_ON) {
  const w = warnings();
  const { fetcher, calls } = fakeFetcher(fixtureName);
  const check = await checkRelease(fetcher, env, { data: d, warn: w.warn });
  return { r: resolveBuilds(d, check, w.warn), check, calls, warn: w.list };
}

afterEach(() => vi.useRealTimers());

describe("AC-016-48: downloads.json and the single repository URL", () => {
  it("AC-016-48: downloads.json has the new shape and no Intel Mac entry", () => {
    const d = data as unknown as DownloadsData & { baseUrl?: unknown };
    expect(d.repo).toBe("https://github.com/nihs-labs/flash-trans-ai");
    expect(d).not.toHaveProperty("baseUrl");
    expect(d.version).toMatch(/^\d+\.\d+\.\d+(-rc\.\d+)?$/);
    expect(d.releasedAt === null || /^\d{4}-\d{2}-\d{2}$/.test(d.releasedAt)).toBe(true);
    expect(d.files.some((f) => f.os === "macos" && f.arch === "x86_64")).toBe(false);
    for (const f of d.files) {
      expect(f.file.startsWith(`FlashTransAI_${d.version}_`), f.file).toBe(true);
      expect(f.size === null || (Number.isInteger(f.size) && f.size > 0), f.file).toBe(true);
      expect(f.sha256 === null || /^[0-9a-f]{64}$/.test(f.sha256), f.file).toBe(true);
    }
  });

  it("AC-016-48: the repository URL is written once (downloads.json); sources only read it from there", () => {
    const allowed = (rel: string) =>
      rel === "src/data/downloads.json" || /\.test\.ts$/.test(rel) || rel.startsWith("src/data/fixtures/");
    const offenders: string[] = [];
    for (const f of walk(`${ROOT}src`)) {
      const rel = f.slice(ROOT.length);
      // Help / legal text is Markdown content (links in prose), not code.
      if (allowed(rel) || !/\.(astro|ts|css|json)$/.test(rel)) continue;
      if (readFileSync(f, "utf8").includes("github.com/nihs-labs/flash-trans-ai")) offenders.push(rel);
    }
    expect(offenders).toEqual([]);
  });
});

describe("release check and links", () => {
  it("AC-016-49: found release - every file with an asset of the same name links straight to it", async () => {
    for (const [name, d] of [
      ["ok", dNull()],
      ["ok-stable", dStable()],
    ] as const) {
      const { r, check } = await resolve(d, name);
      expect(check.kind).toBe("found");
      for (const b of r.builds) {
        const a = releaseOf(name).assets.find((x) => x.name === b.file)!;
        expect(b.published, `${name} ${b.file}`).toBe(true);
        expect(b.href).toBe(direct(d, b.file));
        expect(b.size).toBe(a.size);
      }
    }
    // partial: only the files the release has are published
    const { r } = await resolve(dNull(), "partial");
    const byFile = (end: string) => r.builds.find((b) => b.file.endsWith(end))!;
    expect(byFile("x64-setup-unsigned.exe").published).toBe(true);
    expect(byFile("amd64.AppImage").published).toBe(true);
    expect(byFile("aarch64-unsigned.dmg").published).toBe(false);
  });

  it("AC-016-50: absent / not uploaded / wrong-name answers publish nothing (or only what matches)", async () => {
    for (const name of ["404", "draft"]) {
      const { r, check } = await resolve(dVerified(), name);
      expect(check.kind, name).toBe("absent");
      for (const b of r.builds) {
        expect(b.published, `${name} ${b.file}`).toBe(false);
        expect(b.href).toBe(`${REPO}/releases`);
      }
    }
    const nu = await resolve(dVerified(), "not-uploaded");
    for (const b of nu.r.builds) expect([b.published, b.href]).toEqual([false, `${REPO}/releases`]);

    const miss = await resolve(dVerified(), "missing-asset");
    const state = Object.fromEntries(miss.r.builds.map((b) => [b.file.split("_").slice(2).join("_"), b]));
    expect(state["x64-setup-unsigned.exe"]!.published).toBe(false); // the release has the signed name only
    expect(state["amd64.deb"]!.published).toBe(false);
    expect(state["aarch64-unsigned.dmg"]!.published).toBe(true);
    expect(state["amd64.AppImage"]!.published).toBe(true);
    expect(state["x64-setup-unsigned.exe"]!.href).toBe(`${REPO}/releases`);
  });

  it("AC-016-51: an unknown answer keeps verified files linked, drops the others, warns once, never throws", async () => {
    vi.useFakeTimers();
    const token = "ghp_secret_token_value";
    for (const name of ["403-rate-limit", "500", "bad-json", "network-error", "timeout"]) {
      const w = warnings();
      const { fetcher } = fakeFetcher(name);
      const d = dMixed();
      let done = false;
      const p = checkRelease(fetcher, { ...ENV_ON, GITHUB_TOKEN: token }, { data: d, warn: w.warn }).then(
        (c) => {
          done = true;
          return c;
        },
      );
      if (name === "timeout") {
        await vi.advanceTimersByTimeAsync(9_999);
        expect(done, "still waiting at 9 999 ms").toBe(false);
        await vi.advanceTimersByTimeAsync(2);
      }
      const check = await p;
      expect(check.kind, name).toBe("unknown");
      const r = resolveBuilds(d, check, w.warn);
      const by = (end: string) => r.builds.find((b) => b.file.endsWith(end))!;
      for (const end of ["aarch64-unsigned.dmg", "x64-setup-unsigned.exe"]) {
        const b = by(end);
        const f = d.files.find((x) => x.file === b.file)!;
        expect([b.published, b.href, b.size, b.sha256], name).toEqual([
          true,
          direct(d, b.file),
          f.size,
          f.sha256,
        ]);
      }
      for (const end of ["amd64.AppImage", "amd64.deb"])
        expect([by(end).published, by(end).href], name).toEqual([false, `${REPO}/releases`]);
      expect(r.preview).toBe(true);
      expect(r.sumsUrl).toBeNull();
      expect(w.list, name).toHaveLength(1);
      expect(w.list[0]).toContain("release check");
      expect(w.list[0]).toMatch(
        {
          "403-rate-limit": /HTTP 403/,
          "500": /HTTP 500/,
          "bad-json": /bad JSON/,
          "network-error": /network down/,
          timeout: /timeout/,
        }[name]!,
      );
      expect(w.list[0]).not.toContain(token);
    }
  });

  it("AC-016-52: no check unless LANDING_RELEASE_CHECK=1; when on, exactly one request with the right headers", async () => {
    // (a) not set / other value: fetcher never called
    for (const env of [{}, { LANDING_RELEASE_CHECK: "0" }, { LANDING_RELEASE_CHECK: "true" }]) {
      const w = warnings();
      const { fetcher, calls } = fakeFetcher("ok");
      const check = await checkRelease(fetcher, env, { data: dMixed(), warn: w.warn });
      expect(check.kind).toBe("unknown");
      expect(calls).toHaveLength(0);
      expect(w.list).toEqual([]);
      const none = resolveBuilds(dNull(), check, w.warn);
      expect(none.builds.every((b) => !b.published)).toBe(true);
      const mixed = resolveBuilds(dMixed(), check, w.warn);
      expect(mixed.builds.filter((b) => b.published).map((b) => b.os)).toEqual(["macos", "windows"]);
    }
    // (b) on: exactly one call
    const d = dNull();
    for (const token of [undefined, "", "tok123"]) {
      const { fetcher, calls } = fakeFetcher("ok");
      await checkRelease(fetcher, { ...ENV_ON, GITHUB_TOKEN: token }, { data: d, warn: () => {} });
      expect(calls).toHaveLength(1);
      expect(calls[0]!.url).toBe(
        "https://api.github.com/repos/nihs-labs/flash-trans-ai/releases/tags/v0.1.0-rc.1",
      );
      expect(calls[0]!.headers.Accept).toBe("application/vnd.github+json");
      expect(calls[0]!.headers["User-Agent"]).toBe("flashtrans-landing-build");
      if (token) expect(calls[0]!.headers.Authorization).toBe(`Bearer ${token}`);
      else expect(calls[0]!.headers).not.toHaveProperty("Authorization");
    }
  });

  it("AC-016-52: the CI workflow that runs test:all never turns the check on", () => {
    const wf = readFileSync(`${ROOT}../.github/workflows/landing.yml`, "utf8");
    expect(wf.split("LANDING_RELEASE_CHECK")).toHaveLength(1);
  });

  it("AC-016-52: the Pages workflow turns the check on with the Actions token", () => {
    const wf = readFileSync(`${ROOT}../.github/workflows/pages.yml`, "utf8");
    expect(wf).toContain('LANDING_RELEASE_CHECK: "1"');
    expect(wf).toContain("GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}");
    expect(wf).toContain("workflow_dispatch");
  });

  it("AC-016-53: SHA-256 comes from the API digest, else from downloads.json when the size matches, else pending", async () => {
    // (1) digest present; downloads.json agrees
    const one = await resolve(dVerified(), "ok");
    for (const b of one.r.builds) {
      const a = releaseOf("ok").assets.find((x) => x.name === b.file)!;
      expect(b.sha256).toBe(a.digest!.replace("sha256:", ""));
    }
    expect(one.warn).toEqual([]);
    // (1b) digest present but downloads.json differs: the digest wins and one line names the file
    const d = dVerified();
    d.files[1]!.sha256 = "f".repeat(64);
    const diff = await resolve(d, "ok");
    expect(diff.r.builds[1]!.sha256).toBe(releaseOf("ok").assets[1]!.digest!.replace("sha256:", ""));
    expect(diff.warn).toHaveLength(1);
    expect(diff.warn[0]).toContain(d.files[1]!.file);
    // (2) no digest, downloads.json has the hash and the size matches
    const two = await resolve(dVerified(), "ok-no-digest");
    expect(two.r.builds.map((b) => b.sha256)).toEqual(dVerified().files.map((f) => f.sha256));
    // (3) no digest and no hash (or a different size): pending
    const three = await resolve(dNull(), "ok-no-digest");
    expect(three.r.builds.every((b) => b.published && b.sha256 === null)).toBe(true);
    const wrongSize = dVerified();
    wrongSize.files[0]!.size = 1;
    const four = await resolve(wrongSize, "ok-no-digest");
    expect(four.r.builds[0]!.sha256).toBeNull();
    expect(four.r.builds[1]!.sha256).toBe(wrongSize.files[1]!.sha256);
  });

  it("AC-016-56: an OS with no file in downloads.json gets one placeholder entry that never throws", () => {
    const d = dNull();
    d.files = d.files.filter((f) => f.os !== "windows");
    const r = resolveBuilds(d, { kind: "unknown" });
    const win = r.builds.filter((b) => b.os === "windows");
    expect(win).toHaveLength(1);
    expect(win[0]).toMatchObject({
      placeholder: true,
      file: "",
      published: false,
      href: `${REPO}/releases`,
      arch: "x86_64",
    });
    expect(archLabel(win[0]!)).toBe("x64");
    const mac = resolveBuilds({ ...d, files: [] }, { kind: "unknown" }).builds.find((b) => b.os === "macos")!;
    expect([mac.placeholder, archLabel(mac)]).toEqual([true, "Apple Silicon"]);
    expect(r.builds.map((b) => b.os)).toEqual(["macos", "windows", "linux", "linux"]);
  });

  it("AC-016-84: a prerelease counts as published and sets the preview flag", async () => {
    const { r } = await resolve(dNull(), "ok");
    expect(r.builds).toHaveLength(4);
    for (const b of r.builds) {
      expect(b.published).toBe(true);
      expect(b.href).toBe(`${REPO}/releases/download/v0.1.0-rc.1/${b.file}`);
    }
    expect(r.preview).toBe(true);
    expect(r.sumsUrl).toBe(`${REPO}/releases/download/v0.1.0-rc.1/SHA256SUMS`);
    // a stable release does not get the flag
    expect((await resolve(dStable(), "ok-stable")).r.preview).toBe(false);
  });

  it("AC-016-84: a release with a different tag, or a draft, is not found", async () => {
    const other = fixture("ok") as { status: number; body: { tag_name: string } };
    other.body.tag_name = "v9.9.9";
    const w = warnings();
    const check = await checkRelease(fakeFetcher(other).fetcher, ENV_ON, { data: dNull(), warn: w.warn });
    expect(check.kind).toBe("absent");
  });
});
