// SPEC-056 AC-056-29, 31: release notes tinh. Nguon: `client/releases/<version>.json`.
//   -> `releases.json` (dang len release `manifests`, schema 1) + than GitHub Release (markdown).
// Usage: node scripts/release/make-release-notes.mjs <version> [--out <releases.json>] [--body <body.md>]
import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { SEMVER, isMain, repoRoot } from "./common.mjs";

const KINDS = ["new", "improved", "fixed"];
export const MAX_RELEASES_BYTES = 256 * 1024;

const baseVersion = (v) => {
  const m = SEMVER.exec(v);
  return m ? `${m[1]}.${m[2]}.${m[3]}` : v;
};

/** Doc ghi chu cua mot ban; ban pre-release (X.Y.Z-rc.N) dung ghi chu cua X.Y.Z neu khong co file rieng. */
export function loadNotes(version, root = repoRoot) {
  for (const v of [version, baseVersion(version)]) {
    const f = join(root, "releases", `${v}.json`);
    if (existsSync(f)) return JSON.parse(readFileSync(f, "utf8"));
  }
  return null;
}

/** Pure: mot ban -> muc cua releases.json (kind = type cu). */
export function toRelease(version, notes) {
  return {
    version,
    date: notes.date,
    items: (notes.items ?? []).map((i) => ({
      kind: KINDS.includes(i.kind ?? i.type) ? (i.kind ?? i.type) : "improved",
      text: { vi: i.text?.vi ?? "", en: i.text?.en ?? "", ja: i.text?.ja ?? "" },
    })),
  };
}

/**
 * Pure: `releases.json` tu danh sach ban (moi nhat truoc). `all` = [{version, notes}].
 * Ket qua o dang chuoi, on dinh tung byte.
 */
export function makeReleasesJson(all) {
  const sorted = [...all].sort((a, b) => cmp(b.version, a.version));
  const out = { schema: 1, releases: sorted.map((r) => toRelease(r.version, r.notes)) };
  const text = JSON.stringify(out, null, 2) + "\n";
  if (Buffer.byteLength(text) > MAX_RELEASES_BYTES) throw new Error("releases.json vuot 256 KiB");
  return text;
}

function cmp(a, b) {
  const pa = a.split(/[.-]/).map((x) => (/^\d+$/.test(x) ? Number(x) : x));
  const pb = b.split(/[.-]/).map((x) => (/^\d+$/.test(x) ? Number(x) : x));
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const x = pa[i],
      y = pb[i];
    if (x === y) continue;
    if (x === undefined) return -1;
    if (y === undefined) return 1;
    if (typeof x === "number" && typeof y === "number") return x - y;
    return String(x) < String(y) ? -1 : 1;
  }
  return 0;
}

/** Pure: than GitHub Release (markdown, theo `en`) cung noi dung muc cua `version`. */
export function releaseBody(version, notes) {
  const label = { new: "New", improved: "Improved", fixed: "Fixed" };
  const r = toRelease(version, notes);
  const lines = [`## FlashTransAI ${version}`, ""];
  if (notes.summary?.en) lines.push(notes.summary.en, "");
  for (const i of r.items) lines.push(`- **${label[i.kind]}**: ${i.text.en}`);
  return lines.join("\n") + "\n";
}

/** Doc moi `client/releases/*.json` thanh [{version, notes}]. */
export function loadAll(root = repoRoot) {
  const dir = join(root, "releases");
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((f) => f.endsWith(".json"))
    .map((f) => ({ version: f.slice(0, -5), notes: JSON.parse(readFileSync(join(dir, f), "utf8")) }));
}

if (isMain(import.meta.url)) {
  const args = process.argv.slice(2);
  const opt = (n) => (args.includes(n) ? args[args.indexOf(n) + 1] : null);
  const version = args.find((a) => SEMVER.test(a));
  if (!version) {
    console.error("usage: make-release-notes.mjs <version> [--out releases.json] [--body body.md]");
    process.exit(2);
  }
  const notes = loadNotes(version);
  if (!notes) {
    console.error(`✗ thieu releases/${version}.json`);
    process.exit(1);
  }
  const all = loadAll();
  if (!all.some((r) => r.version === version)) all.push({ version, notes });
  if (opt("--out")) writeFileSync(opt("--out"), makeReleasesJson(all));
  if (opt("--body")) writeFileSync(opt("--body"), releaseBody(version, notes));
  console.log(`✓ release notes ${version}`);
}
