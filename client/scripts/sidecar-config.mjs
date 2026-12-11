#!/usr/bin/env node
// SPEC-022: sinh `src-tauri/tauri.sidecar.conf.json` (gitignored) từ nội dung
// `src-tauri/binaries/llama/` do fetch-llama.sh tải về: khai báo `externalBin` cho llama-server
// (Tauri yêu cầu file tên `llama-server-<target-triple>`) và đặt các thư viện động của llama.cpp
// CẠNH llama-server (rpath của bản build chính thức là @loader_path / $ORIGIN).
//
// Usage: node scripts/sidecar-config.mjs <macos|windows|linux> <target-triple>
// Dùng:  pnpm tauri build --config src-tauri/tauri.sidecar.conf.json …
import { copyFileSync, existsSync, readdirSync, realpathSync, statSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { VCRT_NOTICE, pickVcrtDlls } from "./release/vcrt.mjs";

const LIB_RE = /\.(dylib|dll)$|\.so(\.\d+)*$/;

/**
 * Pure. llama.cpp ships `libX.1.0.0.dylib`, `libX.1.dylib` -> it and `libX.dylib` -> that (Linux:
 * `libX.so.0.0.N`, `libX.so.0`, `libX.so`). Tauri copies symlink targets, so keeping all three triples the
 * size. Binaries reference the middle (SONAME) name; keep that one when a group has ≥ 3 names. Any wrong
 * guess is caught on CI by AC-022-10 (inspect-bundle) and AC-022-13 (llama-server --version).
 * `entries` = [{ name, real }] where `real` identifies the underlying file.
 */
export function dedupeLibs(entries) {
  const groups = new Map();
  for (const e of entries) groups.set(e.real, [...(groups.get(e.real) ?? []), e.name]);
  const keep = [];
  for (const names of groups.values()) {
    const sorted = [...names].sort((a, b) => a.length - b.length || a.localeCompare(b));
    keep.push(...(sorted.length >= 3 ? [sorted[Math.floor(sorted.length / 2)]] : sorted));
  }
  return keep.sort();
}

/**
 * Pure: builds the Tauri config fragment. `libs` = file names of shared libraries in the llama dir.
 * `vcrt` (Windows) = the VC++ runtime DLLs in binaries/vcrt/, placed next to flashtrans-ai.exe.
 */
export function buildSidecarConfig(os, libs, vcrt = []) {
  const sorted = [...libs].sort();
  const bundle = { externalBin: ["binaries/llama/llama-server"] };
  const license = "binaries/llama/LICENSE-llama.cpp";
  if (os === "macos") {
    bundle.resources = { [license]: "LICENSE-llama.cpp" };
    bundle.macOS = { files: Object.fromEntries(sorted.map((l) => [`MacOS/${l}`, `binaries/llama/${l}`])) };
  } else if (os === "windows") {
    bundle.resources = {
      [license]: "LICENSE-llama.cpp",
      ...Object.fromEntries(sorted.map((l) => [`binaries/llama/${l}`, l])),
      ...Object.fromEntries([...vcrt].sort().map((l) => [`binaries/vcrt/${l}`, l])),
      ...(vcrt.length ? { [`binaries/vcrt/${VCRT_NOTICE}`]: VCRT_NOTICE } : {}),
    };
  } else if (os === "linux") {
    bundle.resources = { [license]: "LICENSE-llama.cpp" };
    const files = Object.fromEntries(sorted.map((l) => [`/usr/bin/${l}`, `binaries/llama/${l}`]));
    bundle.linux = { deb: { files }, appimage: { files } };
  } else {
    throw new Error(`nền tảng không hợp lệ: ${os}`);
  }
  return { bundle };
}

function main() {
  const [os, triple] = process.argv.slice(2);
  if (!os || !triple) {
    console.error("usage: sidecar-config.mjs <macos|windows|linux> <target-triple>");
    process.exit(2);
  }
  const root = join(dirname(fileURLToPath(import.meta.url)), "..", "src-tauri");
  const dir = join(root, "binaries", "llama");
  const exe = os === "windows" ? "llama-server.exe" : "llama-server";
  if (!existsSync(join(dir, exe))) {
    console.error(`thiếu ${join(dir, exe)} — chạy scripts/fetch-llama.sh trước`);
    process.exit(1);
  }
  const sidecar = join(dir, `llama-server-${triple}${os === "windows" ? ".exe" : ""}`);
  copyFileSync(join(dir, exe), sidecar);
  const libs = dedupeLibs(
    readdirSync(dir)
      .filter((f) => LIB_RE.test(f) && statSync(join(dir, f)).isFile())
      .map((name) => ({ name, real: realpathSync(join(dir, name)) })),
  );
  let vcrt = [];
  if (os === "windows") {
    // without the app-local VC++ runtime the app does not start on a clean Windows.
    const names = existsSync(join(root, "binaries", "vcrt"))
      ? readdirSync(join(root, "binaries", "vcrt"))
      : [];
    const picked = pickVcrtDlls(names);
    if (picked.missing.length) {
      console.error(
        `thiếu VC++ runtime trong src-tauri/binaries/vcrt/: ${picked.missing.join(", ")} — chạy scripts/release/vcrt.mjs trước`,
      );
      process.exit(1);
    }
    vcrt = picked.dlls;
  }
  const out = join(root, "tauri.sidecar.conf.json");
  writeFileSync(out, JSON.stringify(buildSidecarConfig(os, libs, vcrt), null, 2) + "\n");
  console.log(`✓ ${out} (${libs.length} thư viện${vcrt.length ? `, ${vcrt.length} DLL VC++ runtime` : ""})`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
