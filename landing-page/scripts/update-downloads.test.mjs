// SPEC-016 AC-016-59, 91, 92, 97: `downloads:update` (scripts/update-downloads.mjs).
// The CLI runs in a temp folder against saved GitHub answers; no network.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import { compareVersions, downloadsFromRelease, run } from "./update-downloads.mjs";

const here = (p) => fileURLToPath(new URL(p, import.meta.url));
const okBody = () =>
  JSON.parse(readFileSync(here("../src/data/fixtures/github-release/ok.json"), "utf8")).body;
const REPO = "https://github.com/nihs-labs/flash-trans-ai";

/** The `ok` release rewritten for another version. */
const retag = (version) => JSON.parse(JSON.stringify(okBody()).replaceAll("0.1.0-rc.1", version));

const prevData = (version) => ({
  $comment: "x",
  version,
  releasedAt: "2026-12-01",
  repo: REPO,
  files: [],
});

let dir;
beforeAll(() => {
  dir = mkdtempSync(join(tmpdir(), "downloads-update-"));
});
afterAll(() => rmSync(dir, { recursive: true, force: true }));

let n = 0;
/** Runs the CLI body against a temp data file; returns code, stderr lines, and the file before / after. */
async function cli({ prev = "0.1.0-rc.1", release = okBody(), tag = release.tag_name, extra = [], io = {} }) {
  const data = join(dir, `data-${n}.json`);
  const from = join(dir, `release-${n++}.json`);
  const before = `${JSON.stringify(prevData(prev), null, 2)}\n`;
  writeFileSync(data, before);
  writeFileSync(from, JSON.stringify(release));
  const err = [];
  const out = [];
  const code = await run([tag, "--from", from, "--data", data, ...extra], {
    ...io,
    stderr: (s) => err.push(s),
    stdout: (s) => out.push(s),
  });
  return { code, err, out, before, after: readFileSync(data, "utf8"), data };
}

describe("AC-016-59: downloadsFromRelease", () => {
  it("AC-016-59: builds the new data from a release, keeps the four installers and skips everything else", () => {
    const release = okBody();
    release.assets.push(
      { name: "FlashTransAI_0.1.0-rc.1_aarch64.app.tar.gz", state: "uploaded", size: 5, digest: null },
      { name: "FlashTransAI_0.1.0-rc.1_aarch64.app.tar.gz.sig", state: "uploaded", size: 5, digest: null },
      { name: "latest.json", state: "uploaded", size: 5, digest: null },
      { name: "FlashTransAI_0.1.0-rc.1_x64.dmg", state: "uploaded", size: 5, digest: null },
    );
    const prev = { ...prevData("0.1.0"), baseUrl: "https://dl.example.invalid/releases" };
    const warnings = [];
    const d = downloadsFromRelease(release, prev, { warn: (m) => warnings.push(m) });
    expect(d.version).toBe("0.1.0-rc.1");
    expect(d.releasedAt).toBe("2026-12-10");
    expect(d.repo).toBe(REPO);
    expect(d).not.toHaveProperty("baseUrl");
    expect(d.files.map((f) => [f.os, f.arch, f.file])).toEqual([
      ["macos", "aarch64", "FlashTransAI_0.1.0-rc.1_aarch64-unsigned.dmg"],
      ["windows", "x86_64", "FlashTransAI_0.1.0-rc.1_x64-setup-unsigned.exe"],
      ["linux", "x86_64", "FlashTransAI_0.1.0-rc.1_amd64.AppImage"],
      ["linux", "x86_64", "FlashTransAI_0.1.0-rc.1_amd64.deb"],
    ]);
    for (const f of d.files) {
      const a = release.assets.find((x) => x.name === f.file);
      expect([f.size, f.sha256]).toEqual([a.size, a.digest.replace("sha256:", "")]);
    }
    expect(warnings).toHaveLength(1);
    expect(warnings[0]).toContain("FlashTransAI_0.1.0-rc.1_x64.dmg");
    expect(warnings[0]).toContain("macOS Intel");
  });

  it("AC-016-59: the signed names of a stable release are accepted too", () => {
    const release = JSON.parse(
      readFileSync(here("../src/data/fixtures/github-release/ok-stable.json"), "utf8"),
    ).body;
    const d = downloadsFromRelease(release, prevData("1.2.0"), { warn: () => {} });
    expect(d.version).toBe("1.3.0");
    expect(d.files.map((f) => f.file)).toEqual([
      "FlashTransAI_1.3.0_aarch64.dmg",
      "FlashTransAI_1.3.0_x64-setup.exe",
      "FlashTransAI_1.3.0_amd64.AppImage",
      "FlashTransAI_1.3.0_amd64.deb",
    ]);
  });
});

describe("AC-016-91: input that is not an app release is refused and the file stays as it was", () => {
  const cases = {
    "a: draft": { mutate: (r) => ({ ...r, draft: true }), why: /draft/ },
    "b: manifests tag": { mutate: (r) => ({ ...r, tag_name: "manifests" }), why: /manifests/ },
    "b: dictionary tag": { mutate: (r) => ({ ...r, tag_name: "dict-2026.12.0" }), why: /dict-2026\.12\.0/ },
    "c: no Windows installer": {
      mutate: (r) => ({ ...r, assets: r.assets.filter((a) => !a.name.endsWith(".exe")) }),
      why: /Windows/,
    },
    "c: no AppImage": {
      mutate: (r) => ({ ...r, assets: r.assets.filter((a) => !a.name.endsWith(".AppImage")) }),
      why: /AppImage/,
    },
    "c: no macOS dmg": {
      mutate: (r) => ({ ...r, assets: r.assets.filter((a) => !a.name.endsWith(".dmg")) }),
      why: /macOS/,
    },
    "d: two Windows installers": {
      mutate: (r) => ({
        ...r,
        assets: [
          ...r.assets,
          { name: "FlashTransAI_0.1.0-rc.1_x64-setup.exe", state: "uploaded", size: 7, digest: null },
        ],
      }),
      why: /FlashTransAI_0\.1\.0-rc\.1_x64-setup\.exe.*FlashTransAI_0\.1\.0-rc\.1_x64-setup-unsigned\.exe|FlashTransAI_0\.1\.0-rc\.1_x64-setup-unsigned\.exe.*FlashTransAI_0\.1\.0-rc\.1_x64-setup\.exe/,
    },
    "e: asset not uploaded": {
      mutate: (r) => ({
        ...r,
        assets: r.assets.map((a) => (a.name.endsWith(".deb") ? { ...a, state: "new" } : a)),
      }),
      why: /amd64\.deb/,
    },
    "e: asset with size 0": {
      mutate: (r) => ({
        ...r,
        assets: r.assets.map((a) => (a.name.endsWith(".AppImage") ? { ...a, size: 0 } : a)),
      }),
      why: /amd64\.AppImage/,
    },
  };
  for (const [name, c] of Object.entries(cases)) {
    it(`AC-016-91: ${name} - exit 1, one line on stderr, file unchanged`, async () => {
      const release = c.mutate(okBody());
      const r = await cli({ release });
      expect(r.code).toBe(1);
      expect(r.err).toHaveLength(1);
      expect(r.err[0]).toMatch(c.why);
      expect(r.after).toBe(r.before);
    });
  }

  it("AC-016-91: the real command line exits with code 1 and prints the reason", () => {
    const from = join(dir, "draft.json");
    const data = join(dir, "draft-data.json");
    writeFileSync(from, JSON.stringify({ ...okBody(), draft: true }));
    writeFileSync(data, `${JSON.stringify(prevData("0.1.0-rc.1"), null, 2)}\n`);
    const r = spawnSync(
      process.execPath,
      [here("./update-downloads.mjs"), "v0.1.0-rc.1", "--from", from, "--data", data],
      {
        encoding: "utf8",
      },
    );
    expect(r.status).toBe(1);
    expect(r.stderr.trim().split("\n")).toHaveLength(1);
    expect(r.stderr).toContain("draft");
  });
});

describe("AC-016-92: versions move forward only", () => {
  it("AC-016-92: compareVersions follows semver (rc.10 > rc.9, stable > its rc)", () => {
    expect(compareVersions("0.1.0-rc.10", "0.1.0-rc.9")).toBe(1);
    expect(compareVersions("0.1.0", "0.1.0-rc.9")).toBe(1);
    expect(compareVersions("0.1.0-rc.1", "0.1.0-rc.2")).toBe(-1);
    expect(compareVersions("1.3.0", "1.3.0")).toBe(0);
    expect(compareVersions("1.10.0", "1.9.9")).toBe(1);
  });

  it("AC-016-92: (a) going backwards fails, and works with --force", async () => {
    const r = await cli({ prev: "0.1.0-rc.2" });
    expect([r.code, r.err.length, r.after]).toEqual([1, 1, r.before]);
    expect(r.err[0]).toMatch(/backwards/);
    const forced = await cli({ prev: "0.1.0-rc.2", extra: ["--force"] });
    expect(forced.code).toBe(0);
    expect(JSON.parse(forced.after).version).toBe("0.1.0-rc.1");
  });

  it("AC-016-92: (b) a stable version is not replaced by a prerelease, unless --allow-prerelease", async () => {
    const release = retag("1.4.0-rc.1");
    const r = await cli({ prev: "1.3.0", release });
    expect([r.code, r.err.length, r.after]).toEqual([1, 1, r.before]);
    expect(r.err[0]).toMatch(/prerelease/);
    const allowed = await cli({ prev: "1.3.0", release, extra: ["--allow-prerelease"] });
    expect(allowed.code).toBe(0);
    expect(JSON.parse(allowed.after).version).toBe("1.4.0-rc.1");
  });

  it("AC-016-92: (c) rc.10 after rc.9 and (d) the stable version after its rc both work", async () => {
    expect((await cli({ prev: "0.1.0-rc.9", release: retag("0.1.0-rc.10") })).code).toBe(0);
    const d = await cli({ prev: "0.1.0-rc.9", release: retag("0.1.0") });
    expect(d.code).toBe(0);
    expect(JSON.parse(d.after).version).toBe("0.1.0");
  });

  it("AC-016-92: (e) running twice for the same tag gives the same bytes and exit code 0", async () => {
    const first = await cli({ prev: "0.1.0-rc.1" });
    expect(first.code).toBe(0);
    const again = await run(
      [okBody().tag_name, "--from", join(dir, `release-${n - 1}.json`), "--data", first.data],
      {
        stderr: () => {},
        stdout: () => {},
      },
    );
    expect(again).toBe(0);
    expect(readFileSync(first.data, "utf8")).toBe(first.after);
  });

  it("AC-016-92: the file is written as formatted JSON that ends with a newline", async () => {
    const r = await cli({});
    expect(r.after.endsWith("}\n")).toBe(true);
    expect(r.after).toBe(`${JSON.stringify(JSON.parse(r.after), null, 2)}\n`);
  });
});

describe("AC-016-97: where the release comes from", () => {
  const boom = () => {
    throw new Error("fetch must not be called");
  };

  it("AC-016-97: with --from nothing is fetched", async () => {
    const r = await cli({ io: { fetcher: boom } });
    expect(r.code).toBe(0);
  });

  it("AC-016-97: without --from exactly one GET to the release-by-tag URL; the token only in the header", async () => {
    for (const token of [undefined, "ghp_secret_value"]) {
      const data = join(dir, `api-${n++}.json`);
      writeFileSync(data, `${JSON.stringify(prevData("0.1.0-rc.1"), null, 2)}\n`);
      const calls = [];
      const fetcher = async (url, init) => {
        calls.push({ url, headers: init.headers });
        return { status: 200, json: async () => okBody() };
      };
      const code = await run(["v0.1.0-rc.1", "--data", data], {
        fetcher,
        env: token ? { GITHUB_TOKEN: token } : {},
        stderr: () => {},
        stdout: () => {},
      });
      expect(code).toBe(0);
      expect(calls).toHaveLength(1);
      expect(calls[0].url).toBe(
        "https://api.github.com/repos/nihs-labs/flash-trans-ai/releases/tags/v0.1.0-rc.1",
      );
      expect(calls[0].headers.Accept).toBe("application/vnd.github+json");
      if (token) expect(calls[0].headers.Authorization).toBe(`Bearer ${token}`);
      else expect(calls[0].headers).not.toHaveProperty("Authorization");
    }
  });

  it("AC-016-97: a GitHub answer that never comes ends after 10 s with exit code 1 and the file untouched", async () => {
    vi.useFakeTimers();
    try {
      const data = join(dir, `hang-${n++}.json`);
      const before = `${JSON.stringify(prevData("0.1.0-rc.1"), null, 2)}\n`;
      writeFileSync(data, before);
      const err = [];
      let done = false;
      const p = run(["v0.1.0-rc.1", "--data", data], {
        fetcher: () => new Promise(() => {}),
        env: {},
        stderr: (s) => err.push(s),
        stdout: () => {},
      }).then((c) => {
        done = true;
        return c;
      });
      await vi.advanceTimersByTimeAsync(9_999);
      expect(done).toBe(false);
      await vi.advanceTimersByTimeAsync(2);
      expect(await p).toBe(1);
      expect(err.join("\n")).toMatch(/timeout/);
      expect(readFileSync(data, "utf8")).toBe(before);
    } finally {
      vi.useRealTimers();
    }
  });

  it("AC-016-97: HTTP errors and network errors exit 1, leave the file alone and never print the token", async () => {
    const token = "ghp_secret_value";
    const attempts = [
      async () => ({ status: 404, json: async () => ({}) }),
      async () => ({ status: 403, json: async () => ({}) }),
      async () => {
        throw new Error(`network down (Bearer ${token})`.replace(token, "x"));
      },
    ];
    for (const fetcher of attempts) {
      const data = join(dir, `err-${n++}.json`);
      const before = `${JSON.stringify(prevData("0.1.0-rc.1"), null, 2)}\n`;
      writeFileSync(data, before);
      const err = [];
      const code = await run(["v0.1.0-rc.1", "--data", data], {
        fetcher,
        env: { GITHUB_TOKEN: token },
        stderr: (s) => err.push(s),
        stdout: () => {},
      });
      expect(code).toBe(1);
      expect(readFileSync(data, "utf8")).toBe(before);
      expect(err.join("\n")).not.toContain(token);
    }
  });
});
