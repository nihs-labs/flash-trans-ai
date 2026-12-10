// SPEC-022 — tiện ích dùng chung cho scripts/release/*.mjs (không mở mạng, không đọc bí mật).
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export const repoRoot = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
export const SEMVER = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$/;

export const readText = (root, rel) => readFileSync(join(root, rel), "utf8");
export const readJson = (root, rel) => JSON.parse(readText(root, rel));

/** Is `argv[1]` this very module (script run as a CLI, not imported by a test)? */
export const isMain = (metaUrl) => process.argv[1] === fileURLToPath(metaUrl);

/** Prints problems and exits ≠ 0 when there are any. */
export function exitWith(problems, okMessage) {
  if (problems.length) {
    for (const p of problems) console.error(`✗ ${p}`);
    process.exit(1);
  }
  console.log(`✓ ${okMessage}`);
}

/** "v1.2.3" / "refs/tags/v1.2.3" / "1.2.3" → "1.2.3" (null when not a semver). */
export function versionFromTag(tag) {
  const v = String(tag ?? "")
    .replace(/^refs\/tags\//, "")
    .replace(/^v/, "");
  return SEMVER.test(v) ? v : null;
}

/** `1.2.3-beta.1` → "beta", otherwise "stable" (Q5). */
export function channelOf(version) {
  const pre = SEMVER.exec(version)?.[4];
  return pre ? pre.split(".")[0] : "stable";
}
