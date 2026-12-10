// SPEC-056 AC-056-49: job `publish` (workflow_dispatch mode=publish tren ref tag, environment `release`).
//   (1) tai asset + .sig cua release NHAP v<version> (gh, co token) va DUNG LAI latest.json tu chinh cac tep do;
//   (2) cong bo release (make_latest);
//   (3) moi nen tang trong latest.json: tai URL khong dang nhap (sau redirect) -> 200, sha256 = dong trong SHA256SUMS,
//       ed25519 hop le voi khoa `plugins.updater.pubkey` o commit cua tag;
//   (4) du ca ba moi `gh release upload manifests releases.json latest.json --clobber` (latest.json cuoi).
// Loi o (1)-(3) => khong dang latest.json, thoat != 0. `gh` va `fetch` duoc tiem vao de test.
import { spawnSync } from "node:child_process";
import { mkdirSync, openSync, closeSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isMain } from "./common.mjs";
import { RELEASE_REPO } from "./check-env.mjs";
import { sha256 } from "./checksums.mjs";
import { makeLatestJson } from "./make-manifest.mjs";
import { loadNotes, loadAll, makeReleasesJson } from "./make-release-notes.mjs";
import { pubkeyFromConf, verifyMinisign } from "./verify-updater-sig.mjs";

/** `gh` that returns stdout; with `outFile` writes stdout (binary) to the file instead. */
export function ghRunner(bin = "gh") {
  return (args, { outFile } = {}) => {
    if (outFile) {
      const fd = openSync(outFile, "w");
      try {
        const r = spawnSync(bin, args, { stdio: ["ignore", fd, "inherit"] });
        if (r.status !== 0) throw new Error(`gh ${args.slice(0, 3).join(" ")} thoat ${r.status}`);
      } finally {
        closeSync(fd);
      }
      return "";
    }
    const r = spawnSync(bin, args, { encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
    if (r.status !== 0)
      throw new Error(`gh ${args.slice(0, 3).join(" ")} thoat ${r.status}: ${r.stderr ?? ""}`);
    return r.stdout;
  };
}

/** Tai moi asset cua release (ke ca nhap) v<version> vao `dir`. Tra ve { id, draft }. */
export function downloadReleaseAssets({ gh, repo, version, dir }) {
  const list = JSON.parse(gh(["api", `repos/${repo}/releases?per_page=100`, "--paginate"]));
  const rel = list.find((r) => r.tag_name === `v${version}`);
  if (!rel) throw new Error(`khong thay release v${version} tren ${repo}`);
  mkdirSync(dir, { recursive: true });
  for (const a of rel.assets ?? []) {
    gh(["api", "-H", "Accept: application/octet-stream", `repos/${repo}/releases/assets/${a.id}`], {
      outFile: join(dir, a.name),
    });
  }
  return { id: rel.id, draft: !!rel.draft };
}

/**
 * Chay cac buoc 1-4. Tra ve danh sach loi ([] = da dang). `fetchFn(url)` -> { status, body: Buffer }.
 * `releasesJson` = noi dung releases.json (sinh o commit cua tag, AC-056-31).
 */
export async function publish({
  version,
  repo = RELEASE_REPO,
  conf,
  dir,
  gh,
  fetchFn,
  releasesJson,
  log = console.log,
}) {
  const pub = pubkeyFromConf(conf);
  if (!pub) return ["plugins.updater.pubkey chua dat trong tauri.conf.json: khong the dang latest.json"];
  const { draft } = downloadReleaseAssets({ gh, repo, version, dir });
  const names = readdirSync(dir);
  const files = Object.fromEntries(names.map((n) => [n, readFileSync(join(dir, n))]));
  // (1) latest.json dung lai tu asset + .sig cua chinh release nhap
  const { latest, problems, warnings } = makeLatestJson({
    version,
    repo,
    files,
    notes: "",
    verify: (_n, sig, data) => verifyMinisign(data, sig, pub),
  });
  for (const w of warnings) log(`⚠ ${w}`);
  if (problems.length) return problems;
  const sums = Object.fromEntries(
    (files["SHA256SUMS"]?.toString("utf8") ?? "")
      .split("\n")
      .filter(Boolean)
      .map((l) => {
        const m = l.match(/^([0-9a-f]{64}) [ *](.+)$/);
        return m ? [m[2], m[1]] : ["", ""];
      }),
  );
  // (2) cong bo
  if (draft) gh(["release", "edit", `v${version}`, "--repo", repo, "--draft=false", "--latest"]);
  // (3) moi URL cua latest.json: tai khong dang nhap, sha256 + ed25519
  const bad = [];
  for (const [target, p] of Object.entries(latest.platforms)) {
    const name = decodeURIComponent(p.url.split("/").pop());
    const r = await fetchFn(p.url);
    if (r.status !== 200) {
      bad.push(`${target}: ${p.url} tra ${r.status}`);
      continue;
    }
    if (!sums[name]) bad.push(`${target}: ${name} khong co trong SHA256SUMS`);
    else if (sha256(r.body) !== sums[name]) bad.push(`${target}: sha256 cua ${name} khac SHA256SUMS`);
    const v = verifyMinisign(r.body, p.signature, pub);
    if (!v.ok) bad.push(`${target}: ${name}: ${v.reason}`);
  }
  if (bad.length) return bad;
  // (4) manifests: releases.json + latest.json (latest.json cuoi)
  const out = join(dir, "..", `manifests-${version}`);
  mkdirSync(out, { recursive: true });
  writeFileSync(join(out, "releases.json"), releasesJson);
  writeFileSync(join(out, "latest.json"), JSON.stringify(latest, null, 2) + "\n");
  gh([
    "release",
    "upload",
    "manifests",
    join(out, "releases.json"),
    join(out, "latest.json"),
    "--clobber",
    "--repo",
    repo,
  ]);
  return [];
}

if (isMain(import.meta.url)) {
  const args = process.argv.slice(2);
  const opt = (n, d) => (args.includes(n) ? args[args.indexOf(n) + 1] : d);
  const version = args.find((a, i) => !a.startsWith("--") && !args[i - 1]?.startsWith("--"));
  if (!version) {
    console.error("usage: publish.mjs <version> [--repo owner/name] [--conf tauri.conf.json] [--dir work]");
    process.exit(2);
  }
  const notes = loadNotes(version);
  if (!notes) {
    console.error(`✗ thieu releases/${version}.json`);
    process.exit(1);
  }
  const all = loadAll();
  if (!all.some((r) => r.version === version)) all.push({ version, notes });
  const fetchFn = async (url) => {
    const res = await fetch(url, { redirect: "follow" });
    return { status: res.status, body: Buffer.from(await res.arrayBuffer()) };
  };
  const problems = await publish({
    version,
    repo: opt("--repo", RELEASE_REPO),
    conf: opt("--conf", "src-tauri/tauri.conf.json"),
    dir: opt("--dir", "publish-work/assets"),
    gh: ghRunner(),
    fetchFn,
    releasesJson: makeReleasesJson(all),
  });
  if (problems.length) {
    for (const p of problems) console.error(`✗ ${p}`);
    process.exit(1);
  }
  console.log(`✓ v${version} cong bo, latest.json + releases.json da dang len manifests`);
}
