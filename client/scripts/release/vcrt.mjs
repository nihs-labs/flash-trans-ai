#!/usr/bin/env node
// an earlier fix (SPEC-022 AC-022-09/10): the Windows build ships the Visual C++ 2015-2022 runtime app-local.
// ONNX Runtime (ort prebuilt) and the llama.cpp Windows build link the CRT dynamically (/MD), so a clean
// Windows without the VC++ redistributable fails with "MSVCP140_1.dll was not found". The DLLs are copied
// from the Visual Studio install of the build machine (VC\Redist\MSVC\<ver>\x64\Microsoft.VC14x.CRT);
// nothing is downloaded. They land in src-tauri/binaries/vcrt/ (gitignored) and sidecar-config.mjs places
// them next to flashtrans-ai.exe (the MSIX is built from that tree, so it carries them too).
//
// Usage (Windows build machine): node scripts/release/vcrt.mjs [x64]
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { isMain } from "./common.mjs";

/** The runtime DLLs the app and llama-server import; each must be in the package. */
export const VCRT_REQUIRED = [
  "msvcp140.dll",
  "msvcp140_1.dll",
  "msvcp140_2.dll",
  "vcruntime140.dll",
  "vcruntime140_1.dll",
];
/** SPEC-022 Q26: third-party notice shipped next to the runtime DLLs. */
export const VCRT_NOTICE = "NOTICE-msvc-runtime.txt";
export const VCRT_NOTICE_TEXT =
  "Microsoft Visual C++ Runtime (msvcp140*.dll, vcruntime140*.dll)\r\n" +
  "Copyright (c) Microsoft Corporation.\r\n" +
  "Redistributed under the Microsoft Visual Studio license terms (Distributable Code).\r\n" +
  "These files are not covered by the GPL license of FlashTransAI.\r\n";
const VCRT_RE = /^(msvcp140|vcruntime140)(_[\w]+)?\.dll$/i;

/** Pure. Picks the C++ runtime DLLs out of a CRT folder listing → { dlls, missing } (names lower-cased). */
export function pickVcrtDlls(names) {
  const dlls = [...new Set(names.filter((n) => VCRT_RE.test(n)).map((n) => n.toLowerCase()))].sort();
  return { dlls, missing: VCRT_REQUIRED.filter((r) => !dlls.includes(r)) };
}

const verKey = (v) => v.split(".").map((p) => Number(p) || 0);
const cmpVer = (a, b) => {
  const x = verKey(a);
  const y = verKey(b);
  for (let i = 0; i < Math.max(x.length, y.length); i++)
    if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) - (y[i] ?? 0);
  return 0;
};

/**
 * Pure. `redistRoot` = <VS>\VC\Redist\MSVC; `list(dir)` lists a folder ([] when absent). Returns the newest
 * `<ver>\<arch>\Microsoft.VC14x.CRT` folder, or null.
 */
export function findCrtDir(redistRoot, arch, list) {
  const versions = list(redistRoot)
    .filter((v) => /^\d+(\.\d+)+$/.test(v))
    .sort(cmpVer)
    .reverse();
  for (const v of versions) {
    const archDir = join(redistRoot, v, arch);
    const crt = list(archDir)
      .filter((d) => /^Microsoft\.VC\d+\.CRT$/i.test(d))
      .sort()
      .reverse()[0];
    if (crt) return join(archDir, crt);
  }
  return null;
}

const ls = (d) => {
  try {
    return readdirSync(d);
  } catch {
    return [];
  }
};

/** Visual Studio install folders, newest first (vswhere ships with every VS 2017+ install). */
function vsInstallations() {
  const pf = process.env["ProgramFiles(x86)"] || "C:\\Program Files (x86)";
  const vswhere = join(pf, "Microsoft Visual Studio", "Installer", "vswhere.exe");
  if (!existsSync(vswhere)) return [];
  const out = execFileSync(
    vswhere,
    [
      "-all",
      "-products",
      "*",
      "-requires",
      "Microsoft.VisualStudio.Component.VC.Redist.14.Latest",
      "-sort",
      "-property",
      "installationPath",
    ],
    {
      encoding: "utf8",
    },
  );
  return out
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean);
}

function main() {
  const arch = process.argv[2] || "x64";
  const out = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "src-tauri", "binaries", "vcrt");
  const roots = [];
  if (process.env.VCToolsRedistDir) roots.push(dirname(process.env.VCToolsRedistDir.replace(/[\\/]+$/, "")));
  for (const vs of vsInstallations()) roots.push(join(vs, "VC", "Redist", "MSVC"));
  let crt = null;
  // VCToolsRedistDir names one redist version: use it as is when it has the CRT folder.
  if (process.env.VCToolsRedistDir) {
    const archDir = join(process.env.VCToolsRedistDir, arch);
    const d = ls(archDir)
      .filter((x) => /^Microsoft\.VC\d+\.CRT$/i.test(x))
      .sort()
      .reverse()[0];
    if (d) crt = join(archDir, d);
  }
  if (!crt) for (const r of roots) if ((crt = findCrtDir(r, arch, ls))) break;
  if (!crt) {
    console.error(
      `không tìm thấy VC++ Redist (${arch}) — đã thử:\n  ${roots.join("\n  ") || "(không có Visual Studio / vswhere)"}`,
    );
    process.exit(1);
  }
  const { dlls, missing } = pickVcrtDlls(ls(crt));
  if (missing.length) {
    console.error(`${crt} thiếu: ${missing.join(", ")}`);
    process.exit(1);
  }
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  const src = new Map(ls(crt).map((n) => [n.toLowerCase(), n]));
  for (const d of dlls) copyFileSync(join(crt, src.get(d)), join(out, d));
  writeFileSync(join(out, VCRT_NOTICE), VCRT_NOTICE_TEXT);
  console.log(`✓ VC++ runtime (${arch}) từ ${crt}: ${dlls.join(", ")}`);
}

if (isMain(import.meta.url)) main();
