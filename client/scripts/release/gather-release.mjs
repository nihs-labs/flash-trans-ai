// SPEC-056 AC-056-45: gom tep phat hanh vao release v<version> -> kiem bo tep, SHA256SUMS, than release.
// Tap tep = dung `expectedNames(v, platform, unsigned)` cua naming.mjs cho cac nen tang + `.sig` cua moi goi cap nhat
// (khi co updater) + SHA256SUMS. KHONG co latest.json (chi dang len `manifests`, AC-056-49).
// Usage: node scripts/release/gather-release.mjs <version> <thu-muc> [--platforms all|csv] [--no-updater] [--body <file>]
import { readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isMain } from "./common.mjs";
import { makeSums, readDir, verifySums } from "./checksums.mjs";
import { VALID_PLATFORMS, buildMatrix } from "./matrix.mjs";
import { PLATFORMS, checkReleaseSet, expectedNames } from "./naming.mjs";
import { loadNotes } from "./make-release-notes.mjs";
import { renderReleaseBody } from "./release-notes-body.mjs";

/** Khong dua vao release (chi de nguoi doc / job). */
export const NOT_RELEASED = ["signing-status.json", "RELEASE_BODY.md"];

/** Pure: nen tang nao chi co ban `-unsigned` (suy tu ten tep). */
export function unsignedPlatforms(version, names) {
  const map = {};
  for (const p of PLATFORMS) {
    const u = expectedNames(version, p, true);
    if (u.installer !== expectedNames(version, p, false).installer && names.includes(u.installer))
      map[p] = true;
  }
  return map;
}

/** Pure: input `platforms` -> id nen tang (`all` -> du 4). */
export const platformsFromInput = (input = "all") => buildMatrix(input, null).include.map((e) => e.platform);

/**
 * Pure (AC-056-45): kiem tap tep cua release. `names` = ten tep trong thu muc (khong gom SHA256SUMS).
 * `updater` = bat buoc co `.sig` cho moi goi cap nhat.
 */
export function checkGathered(version, names, { platforms = PLATFORMS, updater = true } = {}) {
  const set = names.filter((n) => !NOT_RELEASED.includes(n) && n !== "SHA256SUMS");
  return checkReleaseSet(version, set, unsignedPlatforms(version, set), updater, platforms).filter(
    // khi khong co updater, .sig la thua nhung khong sai (checkReleaseSet da cho phep neu khong requireSig)
    (p) => !(!updater && p.includes(".sig")),
  );
}

function main() {
  const args = process.argv.slice(2);
  const opt = (n) => (args.includes(n) ? args[args.indexOf(n) + 1] : null);
  const flag = (n) => args.includes(n);
  const [version, dir] = args.filter((a, i) => !a.startsWith("--") && !args[i - 1]?.startsWith("--"));
  if (!version || !dir) {
    console.error(
      `usage: gather-release.mjs <version> <dir> [--platforms ${VALID_PLATFORMS.join("|")}] [--no-updater] [--body <file>]`,
    );
    process.exit(2);
  }
  const updater = !flag("--no-updater");
  const platforms = platformsFromInput(opt("--platforms") ?? "all");
  const names = readdirSync(dir).filter((n) => !statSync(join(dir, n)).isDirectory());
  const problems = checkGathered(
    version,
    names.filter((n) => n !== "SHA256SUMS"),
    { platforms, updater },
  );
  if (problems.length) {
    for (const p of problems) console.error(`✗ ${p}`);
    process.exit(1);
  }
  const all = readDir(dir, [...NOT_RELEASED, "SHA256SUMS"]);
  writeFileSync(join(dir, "SHA256SUMS"), makeSums(all));
  const bad = verifySums(
    readFileSync(join(dir, "SHA256SUMS"), "utf8"),
    readDir(dir, [...NOT_RELEASED, "SHA256SUMS"]),
  );
  if (bad.length) {
    for (const p of bad) console.error(`✗ ${p}`);
    process.exit(1);
  }
  const unsigned = unsignedPlatforms(version, Object.keys(all));
  if (opt("--body"))
    writeFileSync(
      opt("--body"),
      renderReleaseBody({
        version,
        notes: loadNotes(version),
        unsigned: {
          macos: !!(unsigned["macos-aarch64"] || unsigned["macos-x86_64"]),
          windows: !!unsigned["windows-x86_64"],
        },
        updater,
        files: Object.keys(all).map((n) => ({ name: n, size: all[n].length })),
      }),
    );
  console.log(`✓ ${Object.keys(all).length} tep phat hanh + SHA256SUMS`);
}

if (isMain(import.meta.url)) main();
