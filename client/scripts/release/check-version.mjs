// SPEC-022 AC-022-01/02: phiên bản của tag khớp mọi file cấu hình của client (release notes: repo-tools/checks/release-notes.mjs, SPEC-024).
// Usage: node scripts/release/check-version.mjs <tag|version>
import { SEMVER, exitWith, isMain, readJson, readText, repoRoot, versionFromTag } from "./common.mjs";

/** AC-022-55: giới hạn ProductVersion của MSI (WiX). */
export const MSI_LIMITS = { major: 255, minor: 255, patch: 65535 };

/**
 * Pure. `versions` = { file: version-or-null }. `msi` = bộ bundle Windows có `msi` (AC-022-55): bản stable
 * phải nằm trong giới hạn MSI; bản pre-release bỏ MSI (AC-022-56) nên không bị chặn.
 */
export function checkVersions(tagVersion, versions, { msi = false } = {}) {
  const problems = [];
  const m = tagVersion ? SEMVER.exec(tagVersion) : null;
  if (msi && m && !m[4] && (+m[1] > MSI_LIMITS.major || +m[2] > MSI_LIMITS.minor || +m[3] > MSI_LIMITS.patch))
    problems.push(`phiên bản ${tagVersion}: MSI giới hạn major ≤ 255, minor ≤ 255, patch ≤ 65535`);
  if (!tagVersion) problems.push("phiên bản của tag không hợp lệ (cần dạng vX.Y.Z hoặc vX.Y.Z-beta.N)");
  const lines = Object.entries(versions).map(([f, v]) => `${f}: ${v ?? "(không đọc được)"}`);
  const bad = Object.entries(versions).filter(([, v]) => v !== tagVersion);
  if (bad.length) {
    problems.push(`phiên bản không khớp tag (${tagVersion ?? "?"}):\n    ${lines.join("\n    ")}`);
  }
  return problems;
}

export function readVersions(root = repoRoot) {
  const cargo = readText(root, "src-tauri/Cargo.toml").match(/^\s*version\s*=\s*"([^"]+)"/m)?.[1] ?? null;
  return {
    "src-tauri/tauri.conf.json": readJson(root, "src-tauri/tauri.conf.json").version ?? null,
    "src-tauri/Cargo.toml": cargo,
    "package.json": readJson(root, "package.json").version ?? null,
  };
}

export function checkVersionRepo(tagOrVersion, root = repoRoot) {
  const v = versionFromTag(tagOrVersion);
  return checkVersions(v, readVersions(root));
}

if (isMain(import.meta.url)) {
  const arg = process.argv[2];
  if (!arg) {
    console.error("usage: check-version.mjs <tag|version>");
    process.exit(2);
  }
  exitWith(checkVersionRepo(arg), `phiên bản ${versionFromTag(arg)} khớp mọi file cấu hình`);
}
