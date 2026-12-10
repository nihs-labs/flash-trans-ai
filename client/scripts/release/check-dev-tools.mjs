// SPEC-043 AC-043-06: the Develop menu must stay out of release builds, so the build config must not
// turn on `debug_assertions` for release, and the Rust module must stay behind `cfg(debug_assertions)`.
// Usage: node scripts/release/check-dev-tools.mjs   (also part of `pnpm release:check`)
import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { exitWith, isMain, readText, repoRoot } from "./common.mjs";

/** Lines of `[profile.release]` (until the next `[section]`). */
function releaseProfile(cargoToml) {
  const lines = cargoToml.split("\n");
  const out = [];
  let inside = false;
  for (const line of lines) {
    const header = line.match(/^\s*\[([^\]]+)\]/);
    if (header) inside = header[1].trim() === "profile.release";
    else if (inside) out.push(line);
  }
  return out;
}

/**
 * Pure. `{ cargoToml, buildScripts: { name: text }, libRs, devMod }` → list of problems.
 * (a) debug-assertions in profile.release, (b) `tauri build --debug`, (c) CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS,
 * (d) `mod dev_tools;` without `#[cfg(debug_assertions)]` right above, (e) dev_tools/mod.rs not starting with
 * `#![cfg(debug_assertions)]`.
 */
export function checkDevTools({ cargoToml, buildScripts = {}, libRs, devMod }) {
  const problems = [];
  if (releaseProfile(cargoToml).some((l) => /^\s*debug-assertions\s*=\s*true\b/.test(l))) {
    problems.push(
      "Cargo.toml: [profile.release] bật debug-assertions — bản release sẽ chứa mục Develop (SPEC-043)",
    );
  }
  for (const [name, text] of Object.entries(buildScripts)) {
    for (const line of text.split("\n")) {
      if (/\btauri\s+build\b/.test(line) && /(^|\s)--debug\b/.test(line)) {
        problems.push(`${name}: \`tauri build --debug\` trong build phát hành (SPEC-043)`);
      }
    }
    if (text.includes("CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS")) {
      problems.push(`${name}: đặt CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS trong build phát hành (SPEC-043)`);
    }
  }
  const lines = libRs.split("\n");
  const at = lines.findIndex((l) => /^\s*(pub\s+)?mod\s+dev_tools\s*;/.test(l));
  if (at < 0) {
    problems.push("src-tauri/src/lib.rs: không thấy `mod dev_tools;`");
  } else {
    const above = lines
      .slice(0, at)
      .reverse()
      .find((l) => l.trim() !== "");
    if (above?.trim() !== "#[cfg(debug_assertions)]") {
      problems.push("src-tauri/src/lib.rs: `mod dev_tools;` thiếu #[cfg(debug_assertions)] ngay phía trên");
    }
  }
  const first = devMod.split("\n").find((l) => l.trim() !== "");
  if (first?.trim() !== "#![cfg(debug_assertions)]") {
    problems.push("src-tauri/src/dev_tools/mod.rs: không mở đầu bằng #![cfg(debug_assertions)]");
  }
  return problems;
}

export function checkDevToolsRepo(root = repoRoot) {
  const scriptsDir = join(root, "scripts", "release");
  const buildScripts = {};
  if (existsSync(scriptsDir)) {
    for (const f of readdirSync(scriptsDir).filter((n) => /^build-.*\.sh$/.test(n))) {
      buildScripts[`scripts/release/${f}`] = readText(root, `scripts/release/${f}`);
    }
  }
  return checkDevTools({
    cargoToml: readText(root, "Cargo.toml"),
    buildScripts,
    libRs: readText(root, "src-tauri/src/lib.rs"),
    devMod: readText(root, "src-tauri/src/dev_tools/mod.rs"),
  });
}

if (isMain(import.meta.url))
  exitWith(checkDevToolsRepo(), "mục Develop chỉ có trong bản debug (cấu hình build đúng)");
