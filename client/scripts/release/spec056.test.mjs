// SPEC-056 §4.3–4.7: script phat hanh (khong mang that, `gh` va `fetch` gia).
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { describe, expect, it } from "vitest";
import { sha256 } from "./checksums.mjs";
import { repoRoot } from "./common.mjs";
import { checkNoTestKeys } from "./inspect-bundle.mjs";
import { checkTagOnMain } from "./check-tag-on-main.mjs";
import { checkGathered } from "./gather-release.mjs";
import { makeLatestJson } from "./make-manifest.mjs";
import { PLATFORMS, expectedNames } from "./naming.mjs";
import { publish } from "./publish.mjs";
import { renderDryRunReport } from "./dry-run-report.mjs";
import { loadAll, loadNotes, makeReleasesJson, releaseBody } from "./make-release-notes.mjs";
import { makeKeypair } from "./test-minisign.mjs";
import { verifyAll, verifyMinisign } from "./verify-updater-sig.mjs";
import { buildMatrix } from "./matrix.mjs";

const WF = readFileSync(join(import.meta.dirname, "public-workflows", "release.yml"), "utf8");

/** Tach `jobs:` thanh { ten: van-ban } (YAML 2 khoang trang, du cho workflow nay). */
function jobsOf(text) {
  const body = text.slice(text.indexOf("\njobs:\n") + 6);
  const out = {};
  let cur = null;
  for (const line of body.split("\n")) {
    const m = line.match(/^ {2}([a-z][a-z-]*):\s*$/);
    if (m) {
      cur = m[1];
      out[cur] = "";
    } else if (cur) out[cur] += line + "\n";
  }
  return out;
}
const V = "1.3.0";

describe("AC-056-43 workflow release.yml (static)", () => {
  const jobs = jobsOf(WF);
  it("AC-056-43: triggers are push of v* tags and workflow_dispatch only, no pull_request_target", () => {
    const on = WF.slice(WF.indexOf("\non:\n"), WF.indexOf("\npermissions:"));
    expect(on).toMatch(/push:\s*\n\s*tags: \["v\*"\]/);
    expect(on).toContain("workflow_dispatch:");
    expect(on).toMatch(/options: \[dry-run, publish\]/);
    expect(on).toMatch(/default: dry-run/);
    expect(WF).not.toContain("pull_request_target");
    expect(on).not.toContain("pull_request:");
    expect(on).not.toContain("schedule:");
  });
  it("AC-056-43: default permissions are read-only; only release and publish may write", () => {
    expect(WF).toMatch(/\npermissions:\n {2}contents: read\n/);
    const writers = Object.entries(jobs)
      .filter(([, t]) => /contents: write/.test(t))
      .map(([n]) => n);
    expect(writers.sort()).toEqual(["publish", "release"]);
  });
  it("AC-056-43: every third-party action is pinned to a 40-character SHA", () => {
    const uses = [...WF.matchAll(/^\s*-?\s*uses:\s*(\S+)/gm)].map((m) => m[1]);
    expect(uses.length).toBeGreaterThan(5);
    for (const u of uses) expect(u, u).toMatch(/^[\w.-]+\/[\w.-]+@[0-9a-f]{40}$/);
  });
  it("AC-056-43: tag build and publish have an environment, the dry-run job has none and no secrets", () => {
    expect(jobs.build).toMatch(/environment: .*'release'/);
    expect(jobs.publish).toMatch(/environment: release\n/);
    expect(jobs["dry-run"]).not.toContain("environment:");
    expect((jobs["dry-run"].match(/secrets\./g) ?? []).length).toBe(0);
    expect(jobs.verify).not.toContain("secrets.");
  });
  it("AC-056-43: secrets appear only inside env: blocks (never in run: text)", () => {
    for (const line of WF.split("\n").filter((l) => l.includes("secrets.")))
      expect(line, line).toMatch(/^\s+[A-Z_]+: \$\{\{ secrets\.[A-Z_]+ \}\}$/);
  });
  it("recorded decision: v*-rc.* tags publish directly as prerelease without approval, plain v* stays draft", () => {
    expect(jobs.verify).toContain("is_rc");
    // rc uses an unprotected environment, plain tags use `release`
    expect(jobs.build).toContain("'release-rc' || 'release'");
    expect(jobs.release).toMatch(/FLAGS=\(--prerelease --latest=false\)/);
    expect(jobs.release).toMatch(/FLAGS=\(--draft\)/);
    // no latest.json is created at the release job (AC-056-48)
    expect(jobs.release).not.toContain("latest.json");
    // rc never touches manifests
    expect(jobs.release).not.toContain("manifests");
  });
  it("recorded decision: without the updater key the build still runs and the release is marked prerelease", () => {
    expect(jobs.build).toContain("TAURI_SIGNING_PRIVATE_KEY: ${{ secrets.TAURI_SIGNING_PRIVATE_KEY }}");
    expect(jobs.release).toContain("--no-updater");
    expect(jobs.release).toMatch(/NO_UPDATER_FLAG.*\n[\s\S]*--prerelease/);
    const bs = readFileSync(join(import.meta.dirname, "build-signed.sh"), "utf8");
    expect(bs).toContain("UPDATER=false");
    expect(bs).toMatch(/signing\.mjs" --is-signed tauri_updater/);
  });
});

describe("AC-056-44 build matrix", () => {
  it("AC-056-44: four targets declared, NSIS only on Windows, no MSI anywhere", () => {
    expect(PLATFORMS).toEqual(["macos-aarch64", "macos-x86_64", "windows-x86_64", "linux-x86_64"]);
    const m = buildMatrix("all", V).include;
    // Amendment pending review (2026-12-10): macOS x64 is the only target switched off, until OCR builds
    // for Intel Macs (ort-sys has no prebuilt ONNX Runtime for x86_64-apple-darwin).
    expect(m.map((e) => e.platform)).toEqual(PLATFORMS.filter((p) => p !== "macos-x86_64"));
    expect(m.find((e) => e.platform === "windows-x86_64").bundles).toBe("nsis");
    expect(m.find((e) => e.platform === "linux-x86_64").bundles).toBe("appimage,deb");
    expect(m.find((e) => e.platform === "macos-aarch64").bundles).toBe("app,dmg");
    expect(JSON.stringify(m)).not.toMatch(/msi/);
    for (const p of PLATFORMS) {
      for (const f of expectedNames(V, p, false).files) expect(f).not.toMatch(/\.msi$/);
    }
  });
});

/** Bo tep mau cua release v<V>: ten dung naming.mjs, unsigned cho macOS + Windows. */
function sampleSet({ sigs = true } = {}) {
  const names = [];
  for (const p of PLATFORMS) {
    const e = expectedNames(V, p, p !== "linux-x86_64");
    names.push(...e.files);
    if (sigs) names.push(`${e.update}.sig`);
  }
  return names;
}

describe("AC-056-45 gather", () => {
  it("AC-056-45: the published set equals expectedNames for 4 platforms + .sig + (SHA256SUMS), no latest.json", () => {
    const names = sampleSet();
    expect(names).toContain(`FlashTransAI_${V}_aarch64-unsigned.dmg`);
    expect(names).toContain(`FlashTransAI_${V}_x64-unsigned.dmg`);
    expect(names).toContain(`FlashTransAI_${V}_aarch64.app.tar.gz`);
    expect(names).toContain(`FlashTransAI_${V}_x64-setup-unsigned.exe`);
    expect(names).toContain(`FlashTransAI_${V}_amd64.AppImage`);
    expect(names).toContain(`FlashTransAI_${V}_amd64.deb`);
    expect(checkGathered(V, names)).toEqual([]);
  });
  it("AC-056-45: a missing or extra file fails, latest.json is refused", () => {
    const names = sampleSet();
    expect(
      checkGathered(
        V,
        names.filter((n) => !n.endsWith(".deb")),
      ).join(),
    ).toContain("amd64.deb");
    expect(checkGathered(V, [...names, "latest.json"]).join()).toContain("latest.json");
    expect(checkGathered(V, [...names, "stray.txt"]).join()).toContain("stray.txt");
  });
  it("recorded decision: a set without any .sig passes with updater disabled and fails with it enabled", () => {
    const names = sampleSet({ sigs: false });
    expect(checkGathered(V, names, { updater: false })).toEqual([]);
    expect(checkGathered(V, names, { updater: true }).join()).toContain(".sig");
  });
  it("AC-056-45: without the updater key macOS has no .app.tar.gz (update archive optional, installers still required)", () => {
    const names = sampleSet({ sigs: false }).filter((n) => !n.endsWith(".app.tar.gz"));
    expect(checkGathered(V, names, { updater: false })).toEqual([]);
    expect(checkGathered(V, names, { updater: true }).join()).toContain(".app.tar.gz");
    expect(
      checkGathered(
        V,
        names.filter((n) => !n.endsWith(".dmg")),
        { updater: false },
      ).join(),
    ).toContain(".dmg");
  });
});

describe("AC-056-20 no TEST key in the binaries", () => {
  const key = Buffer.alloc(32, 9);
  const t = [{ file: "test-ed25519.json", key }];
  it("AC-056-20: base64 or raw key inside a binary fails, a clean binary passes", () => {
    expect(checkNoTestKeys(["a/app"], () => Buffer.from("clean binary"), t)).toEqual([]);
    expect(
      checkNoTestKeys(
        ["a/app"],
        () => Buffer.concat([Buffer.from("xx"), Buffer.from(key.toString("base64"))]),
        t,
      ).join(),
    ).toContain("test-ed25519.json");
    expect(
      checkNoTestKeys(["a/app"], () => Buffer.concat([Buffer.from("xx"), key, Buffer.from("yy")]), t).join(),
    ).toContain("a/app");
  });
});

describe("AC-056-31 release notes", () => {
  it("AC-056-31: releases.json and the body carry the same items of the version, and are byte-identical on a re-run", () => {
    const notes = loadNotes("0.1.0", repoRoot);
    expect(notes).not.toBeNull();
    const a = makeReleasesJson([{ version: "0.1.0", notes }]);
    const b = makeReleasesJson([{ version: "0.1.0", notes }]);
    expect(a).toBe(b);
    const parsed = JSON.parse(a);
    expect(parsed.schema).toBe(1);
    const r = parsed.releases[0];
    expect(r.version).toBe("0.1.0");
    const body = releaseBody("0.1.0", notes);
    for (const i of r.items) {
      expect(["new", "improved", "fixed"]).toContain(i.kind);
      expect(Object.keys(i.text).sort()).toEqual(["en", "ja", "vi"]);
      expect(body).toContain(i.text.en);
    }
    expect(Buffer.byteLength(a)).toBeLessThan(256 * 1024);
  });
  it("AC-056-31: a pre-release version falls back to the notes of its base version; every notes file has vi/en/ja", () => {
    expect(loadNotes("0.1.0-rc.1", repoRoot)?.version).toBe("0.1.0");
    for (const { notes } of loadAll(repoRoot))
      for (const i of notes.items) expect(Object.keys(i.text).sort()).toEqual(["en", "ja", "vi"]);
  });
});

describe("AC-056-74 / AC-056-47 updater signatures", () => {
  const good = makeKeypair();
  const other = makeKeypair(Buffer.from("fedcba9876543210", "hex").subarray(0, 8));
  const data = Buffer.from("package bytes");
  it("AC-056-74: a package signed with the real key passes; another key, a broken or missing .sig names the file", () => {
    expect(verifyMinisign(data, good.sign(data), good.pubB64).ok).toBe(true);
    const items = [
      { name: "ok.tar.gz", data, sig: good.sign(data) },
      { name: "wrong-key.exe", data, sig: other.sign(data) },
      { name: "broken.AppImage", data, sig: "AAAA" },
      { name: "missing.tar.gz", data, sig: null },
    ];
    const p = verifyAll(items, good.pubB64).join("\n");
    expect(p).not.toContain("ok.tar.gz");
    for (const n of ["wrong-key.exe", "broken.AppImage", "missing.tar.gz"]) expect(p).toContain(n);
  });
  it("AC-056-47: the dry-run report lists files with size and sha256, says it is not a release and checks with the one-time key", () => {
    const files = {
      "a.app.tar.gz": data,
      "a.app.tar.gz.sig": Buffer.from(good.sign(data)),
      "b.deb": Buffer.from("deb"),
    };
    const { text, problems } = renderDryRunReport({ version: V, files, pubkeyB64: good.pubB64 });
    expect(problems).toEqual([]);
    expect(text).toContain("KHÔNG PHÁT HÀNH");
    expect(text).toContain(sha256(data));
    expect(text).toContain("b.deb");
    const bad = renderDryRunReport({ version: V, files, pubkeyB64: other.pubB64 });
    expect(bad.problems.length).toBe(1);
  });
  it("AC-056-47: the dry-run job builds with a one-time key and never creates a release or touches manifests", () => {
    const job = jobsOf(WF)["dry-run"];
    expect(job).toContain("tauri signer generate");
    expect(job).toContain("-dryrun");
    expect(job).not.toMatch(/gh release|manifests|gh api/);
  });
});

/** `gh` gia: ghi lenh vao log, tra du lieu theo kich ban. */
function fakeGh({ assets, draft = true, log }) {
  return (args, { outFile } = {}) => {
    log.push(args.join(" "));
    if (args[0] === "api" && args[1].includes("/releases?"))
      return JSON.stringify([
        {
          id: 1,
          tag_name: `v${V}`,
          draft,
          assets: Object.keys(assets).map((name, i) => ({ id: i + 10, name })),
        },
      ]);
    if (args[0] === "api" && args.some((a) => a.includes("/releases/assets/"))) {
      const id = Number(
        args
          .find((a) => a.includes("/releases/assets/"))
          .split("/")
          .pop(),
      );
      writeFileSync(outFile, assets[Object.keys(assets)[id - 10]]);
      return "";
    }
    return "";
  };
}

describe("AC-056-48 / AC-056-49 publish", () => {
  const kp = makeKeypair();
  const work = () => mkdtempSync(join(tmpdir(), "pub-"));
  const conf = (pub) => {
    const f = join(work(), "tauri.conf.json");
    writeFileSync(f, JSON.stringify({ plugins: { updater: { pubkey: pub } } }));
    return f;
  };
  /** Release mau: moi goi cap nhat co .sig dung (khoa `k`) va dong trong SHA256SUMS. */
  const makeAssets = (k, { tamper = null } = {}) => {
    const assets = {};
    for (const p of PLATFORMS) {
      const e = expectedNames(V, p, p !== "linux-x86_64");
      for (const f of e.files) assets[f] = Buffer.from(`bytes of ${f}`);
      assets[`${e.update}.sig`] = Buffer.from(k.sign(assets[e.update]));
    }
    const sums = Object.entries(assets)
      .filter(([n]) => !n.endsWith(".sig"))
      .map(([n, b]) => `${sha256(b)}  ${n}`)
      .join("\n");
    assets["SHA256SUMS"] = Buffer.from(sums + "\n");
    return { assets, served: tamper ? { ...assets, [tamper]: Buffer.from("tampered") } : assets };
  };
  const fetcher =
    (served, status = 200) =>
    async (url) => {
      const name = decodeURIComponent(url.split("/").pop());
      return served[name] ? { status, body: served[name] } : { status: 404, body: Buffer.alloc(0) };
    };

  it("AC-056-49: rebuilds latest.json from the draft, publishes, verifies every URL, uploads releases.json then latest.json", async () => {
    const { assets, served } = makeAssets(kp);
    const log = [];
    const problems = await publish({
      version: V,
      conf: conf(kp.pubB64),
      dir: join(work(), "assets"),
      gh: fakeGh({ assets, log }),
      fetchFn: fetcher(served),
      releasesJson: '{"schema":1,"releases":[]}\n',
      log: () => {},
    });
    expect(problems).toEqual([]);
    const writes = log.filter((l) => l.startsWith("release "));
    expect(writes[0]).toBe(`release edit v${V} --repo nihs-labs/flash-trans-ai --draft=false --latest`);
    expect(writes[1]).toMatch(
      /^release upload manifests .*releases\.json .*latest\.json --clobber --repo nihs-labs\/flash-trans-ai$/,
    );
    expect(writes.length).toBe(2);
    // the published latest.json: pinned to the tag, one entry per target, signatures from the .sig files
    const upload = writes[1].split(" ");
    const latest = JSON.parse(
      readFileSync(
        upload.find((a) => a.endsWith("latest.json")),
        "utf8",
      ),
    );
    expect(Object.keys(latest.platforms).sort()).toEqual([
      "darwin-aarch64",
      "darwin-x86_64",
      "linux-x86_64",
      "windows-x86_64",
    ]);
    for (const p of Object.values(latest.platforms)) {
      expect(p.url).toContain(`/releases/download/v${V}/`);
      expect(p.url).not.toContain("/releases/latest");
    }
  });
  it("AC-056-49: a sha256 that differs from SHA256SUMS, or a 404, stops before latest.json is uploaded", async () => {
    const name = `FlashTransAI_${V}_amd64.AppImage`;
    for (const [served, status] of [
      [makeAssets(kp, { tamper: name }).served, 200],
      [makeAssets(kp).served, 404],
    ]) {
      const { assets } = makeAssets(kp);
      const log = [];
      const problems = await publish({
        version: V,
        conf: conf(kp.pubB64),
        dir: join(work(), "assets"),
        gh: fakeGh({ assets, log }),
        fetchFn: fetcher(served, status),
        releasesJson: "{}",
        log: () => {},
      });
      expect(problems.length).toBeGreaterThan(0);
      expect(log.some((l) => l.startsWith("release upload"))).toBe(false);
    }
  });
  it("AC-056-49: packages signed with another key stop before publishing (real key is read from the conf)", async () => {
    const wrong = makeKeypair(Buffer.from("fedcba9876543210", "hex").subarray(0, 8));
    const { assets, served } = makeAssets(wrong);
    const log = [];
    const problems = await publish({
      version: V,
      conf: conf(kp.pubB64),
      dir: join(work(), "assets"),
      gh: fakeGh({ assets, log }),
      fetchFn: fetcher(served),
      releasesJson: "{}",
      log: () => {},
    });
    expect(problems.length).toBeGreaterThan(0);
    expect(log.some((l) => l.startsWith("release edit") || l.startsWith("release upload"))).toBe(false);
  });
  it("AC-056-49: latest.json comes only from the release's own files and a missing pubkey refuses to publish", async () => {
    const { assets } = makeAssets(kp);
    const log = [];
    const problems = await publish({
      version: V,
      conf: conf(""),
      dir: join(work(), "assets"),
      gh: fakeGh({ assets, log }),
      fetchFn: fetcher({}),
      releasesJson: "{}",
      log: () => {},
    });
    expect(problems.join()).toContain("pubkey");
    expect(log).toEqual([]);
    const src = readFileSync(join(import.meta.dirname, "publish.mjs"), "utf8");
    expect(src).not.toMatch(/download-artifact|artifact/);
  });
  it("AC-056-48: make latest.json refuses a platform whose .sig is missing", () => {
    const { assets } = makeAssets(kp);
    delete assets[`FlashTransAI_${V}_amd64.AppImage.sig`];
    const r = makeLatestJson({
      version: V,
      files: assets,
      verify: (_n, s, d) => verifyMinisign(d, s, kp.pubB64),
    });
    expect(r.problems.join()).toContain("linux-x86_64");
  });
  it("AC-056-50: the release job creates rc releases with --latest=false and never uploads to manifests", () => {
    const job = jobsOf(WF).release;
    expect(job).toContain("--prerelease --latest=false");
    expect(job).not.toContain("manifests");
  });
});

describe("AC-056-76 tag commit must be on main", () => {
  const git = (cwd, ...a) => spawnSync("git", a, { cwd, encoding: "utf8" });
  it("AC-056-76: a commit on main passes, a commit only on another branch fails", () => {
    const dir = mkdtempSync(join(tmpdir(), "git-"));
    git(dir, "init", "-q", "-b", "main");
    git(dir, "config", "user.email", "t@t");
    git(dir, "config", "user.name", "t");
    git(dir, "commit", "-q", "--allow-empty", "-m", "a");
    const onMain = git(dir, "rev-parse", "HEAD").stdout.trim();
    git(dir, "checkout", "-q", "-b", "side");
    git(dir, "commit", "-q", "--allow-empty", "-m", "b");
    const side = git(dir, "rev-parse", "HEAD").stdout.trim();
    expect(checkTagOnMain(onMain, { main: "main", cwd: dir })).toEqual([]);
    expect(checkTagOnMain(side, { main: "main", cwd: dir }).join()).toContain("khong nam tren main");
  });
  it("AC-056-76: the tag build runs the check as its first step, before any build or secret", () => {
    const verify = jobsOf(WF).verify;
    const iCheck = verify.indexOf("check-tag-on-main.mjs");
    expect(iCheck).toBeGreaterThan(0);
    expect(verify.indexOf("pnpm install")).toBeGreaterThan(iCheck);
    expect(jobsOf(WF).publish).toContain("check-tag-on-main.mjs");
  });
});

describe("AC-056-46 macOS and start-up checks", () => {
  it("AC-056-46: post-build checks ad-hoc signature, lipo -archs and runs --self-check on every OS", () => {
    const sh = readFileSync(join(import.meta.dirname, "post-build.sh"), "utf8");
    expect(sh).toContain("Signature=adhoc");
    expect(sh).toContain("lipo -archs");
    expect(sh).toContain("--self-check");
    // the result is the exit code (a GUI-subsystem exe may lose stdout) plus a result file, on every OS
    expect(sh).toMatch(/--self-check "\$native"/);
    expect(sh).toMatch(/\[ "\$rc" -eq 0 \]/);
    expect(sh).toContain("hdiutil attach");
    expect(sh).toMatch(/\/S "\/D=/);
    expect(sh).toMatch(/arch -x86_64/);
    expect(sh).toContain("x64 run check skipped");
    // NSIS installed silently, then the installed app is run
    expect(sh).toMatch(/"\$SETUP" \/S/);
    expect(sh).toMatch(/selfcheck "\$WINEXE"/);
    expect(sh).toMatch(/selfcheck "\$UNPACK\/deb\/usr\/bin\/flashtrans-ai"/);
    // no notarize step without Apple secrets (the signed branch is gated on the secrets)
    const bs = readFileSync(join(import.meta.dirname, "build-signed.sh"), "utf8");
    expect(bs).toContain("--is-signed apple_notarize");
    expect(bs).toContain('"signingIdentity":"-"');
  });
});

describe("rc build without the updater key", () => {
  it("AC-056-44: every OS build overrides createUpdaterArtifacts with UPDATER, which is false without TAURI_SIGNING_PRIVATE_KEY", () => {
    const sh = readFileSync(join(import.meta.dirname, "build-signed.sh"), "utf8");
    expect(sh).toContain("UPDATER=false");
    expect(sh.match(/createUpdaterArtifacts\\":\$UPDATER/g)?.length ?? 0).toBeGreaterThanOrEqual(1);
    expect(readFileSync(join(import.meta.dirname, "build-bundle.sh"), "utf8")).toContain(
      "createUpdaterArtifacts",
    );
  });
});
