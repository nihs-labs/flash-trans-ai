// SPEC-022 AC-022-09..12: nội dung gói (sidecar, thư viện động, không model) + kích thước bộ cài.
// Usage: node scripts/release/inspect-bundle.mjs <os> <thư-mục-gói-đã-giải-nén> [--installer <file>…]
//   os: macos | windows | linux.  Phụ thuộc động đọc bằng otool -L / readelf -d / (PE) nếu công cụ có.
import { execFileSync } from "node:child_process";
import { readdirSync, statSync } from "node:fs";
import { basename, join, relative, sep } from "node:path";
import { exitWith, isMain } from "./common.mjs";
import { DEV_EXE_MARKERS, findMarkers } from "./dev-markers.mjs";
import { RETIRED_EXE_STRINGS } from "./retired-strings.mjs";
import { loadTestKeys } from "./check-env.mjs";
import { VCRT_NOTICE, VCRT_REQUIRED } from "./vcrt.mjs";

/** NFR-022-01 (Q6: nâng theo số đo thật nếu vượt). */
export const MAX_INSTALLER_BYTES = 25 * 1024 * 1024;
/** NFR-022-07: ngưỡng riêng cho .msi; nâng lên (số đo + 10 %) chỉ khi lần dry-run đầu vượt và ghi số đo vào §10 (Q22). */
export const MAX_MSI_BYTES = 25 * 1024 * 1024;
/**
 * NFR-022-01 (overnight decision 2026-12-10, Q6): Windows and Linux installers also carry the llama.cpp
 * CPU builds (one per instruction set, ~23 MB compressed), so they get their own limit. macOS stays at 25 MiB.
 */
export const MAX_WIN_LINUX_BYTES = 50 * 1024 * 1024;
/** AppImage bundles WebKitGTK + GTK (measured 117 MiB on 2026-12-10), so it gets its own limit. */
export const MAX_APPIMAGE_BYTES = 150 * 1024 * 1024;
/** SPEC-057 AC-057-07 / NFR-057-02: ngưỡng của gói .msix (cùng ngưỡng bộ cài Windows). */
export const MSIX_MAX_BYTES = 52_428_800;
export const FORBIDDEN_EXT = [".gguf", ".onnx", ".safetensors", ".pdb"];
const DICT_PACK_RE = /(^|[/\\])(dict|dictionary)[^/\\]*\.(tar\.zst|zst|sqlite|db)$/i;
const BUILD_PATHS = [
  /\/Users\/runner/i,
  /\/home\/runner/i,
  /D:\\a\\/i,
  /D:\/a\//i,
  /\/Users\/[^/@\s]+\/(MyWork|\.cargo|\.rustup)/,
];

const norm = (p) => p.split(sep).join("/");
export const exeName = (os) => (os === "windows" ? "llama-server.exe" : "llama-server");

/** Main executable name per OS inside the unpacked package. */
export const MAIN_EXE = { macos: "flashtrans-ai", windows: "flashtrans-ai.exe", linux: "flashtrans-ai" };
/**
 * Tên file thực thi chính chấp nhận được. `windows-msi` (AC-022-57, amendment §4.13): cây giải nén `msiexec /a`;
 * app không đặt mainBinaryName nên Tauri 2 giữ tên bin cargo `flashtrans-ai.exe` — chỉ nhận tên này, phải đúng một.
 */
export const MAIN_NAMES = {
  macos: [MAIN_EXE.macos],
  windows: [MAIN_EXE.windows],
  linux: [MAIN_EXE.linux],
  "windows-msi": [MAIN_EXE.windows],
  "windows-msix": [MAIN_EXE.windows], // SPEC-057 AC-057-06: cây giải nén `makeappx unpack`, cùng luật như `windows`
};
/** Tên theo productName: không được có trong cây MSI (AC-022-57, §4.13 — dấu hiệu build đã đặt mainBinaryName). */
const PRODUCT_EXE = "FlashTransAI.exe";
const osOf = (os) => (os === "windows-msi" || os === "windows-msix" ? "windows" : os);

/**
 * Pure. `files` = relative paths ("/" separated) of everything in the package.
 * AC-022-09 (sidecar next to the main exe + LICENSE) and AC-022-11 (no models / dictionaries).
 */
export function checkContents(os, files) {
  const problems = [];
  const msi = os === "windows-msi";
  const list = files.map(norm);
  const dirOf = (p) => p.slice(0, p.lastIndexOf("/") + 1);
  const names = MAIN_NAMES[os];
  const mains = list.filter((p) => names.includes(basename(p)));
  const sidecars = list.filter((p) => basename(p) === exeName(osOf(os)));
  if (!mains.length) problems.push(`không thấy file thực thi chính (${names.join(" / ")}) trong gói`);
  if (msi && mains.length > 1)
    problems.push(
      `cây MSI phải có đúng một file thực thi chính, đang có ${mains.length}: ${mains.join(", ")}`,
    );
  if (msi)
    for (const p of list.filter((x) => basename(x) === PRODUCT_EXE))
      problems.push(
        `cây MSI không được có ${PRODUCT_EXE} (file thực thi chính phải là ${MAIN_EXE.windows}): ${p}`,
      );
  if (!sidecars.length) problems.push(`thiếu ${exeName(osOf(os))} trong gói`);
  else if (mains.length && !mains.some((m) => sidecars.some((s) => dirOf(s) === dirOf(m)))) {
    problems.push(
      `${exeName(osOf(os))} phải nằm cùng thư mục với ${basename(mains[0])} (locate_binary): ${mains[0]} ≠ ${sidecars.join(", ")}`,
    );
  }
  const licenses = list.filter((p) => basename(p) === "LICENSE-llama.cpp");
  if (!licenses.length) problems.push("thiếu LICENSE-llama.cpp trong gói");
  else if (msi && mains.length === 1 && !licenses.some((l) => dirOf(l) === dirOf(mains[0])))
    problems.push(
      `LICENSE-llama.cpp phải nằm cùng thư mục với ${basename(mains[0])}: đang ở ${licenses.join(", ")}`,
    );
  // the VC++ runtime ships next to the main executable (clean Windows has no redistributable).
  if (osOf(os) === "windows" && mains.length) {
    const here = new Set(
      list.filter((p) => dirOf(p) === dirOf(mains[0])).map((p) => basename(p).toLowerCase()),
    );
    const missing = [...VCRT_REQUIRED, VCRT_NOTICE.toLowerCase()].filter((d) => !here.has(d));
    if (missing.length)
      problems.push(`thiếu VC++ runtime cạnh ${basename(mains[0])}: ${missing.join(", ")}`);
  }
  for (const p of list) {
    // SPEC-027: the sandbox test helper must never ship.
    if (/(^|\/)sandbox-probe(\.exe)?$/.test(p)) problems.push(`gói không được chứa sandbox-probe: ${p}`);
    if (FORBIDDEN_EXT.some((e) => p.toLowerCase().endsWith(e)) || DICT_PACK_RE.test(p)) {
      problems.push(`gói không được chứa model / gói dữ liệu: ${p}`);
    }
  }
  return problems;
}

/**
 * Pure. SPEC-043 AC-043-05: the main executable of a release must hold no Develop-menu marker.
 * `read(rel)` gives the bytes of a package file.
 */
export function checkDevTools(os, files, read) {
  const problems = [];
  for (const rel of files.map(norm).filter((p) => MAIN_NAMES[os].includes(basename(p)))) {
    for (const m of findMarkers(read(rel), DEV_EXE_MARKERS)) {
      problems.push(`${rel}: chứa chuỗi của mục Develop (${m}) — bản release không được có (SPEC-043)`);
    }
  }
  return problems;
}

/**
 * Pure. SPEC-055 AC-055-17: the main executable holds no string of the retired license system
 * nor the identifier of the edition that had one.
 */
export function checkNoRetiredStrings(os, files, read) {
  const problems = [];
  for (const rel of files.map(norm).filter((p) => MAIN_NAMES[os].includes(basename(p)))) {
    for (const m of findMarkers(read(rel), RETIRED_EXE_STRINGS)) {
      problems.push(`${rel}: chứa chuỗi của hệ license đã bỏ (${m}) — bản miễn phí không được có (SPEC-055)`);
    }
  }
  return problems;
}

/**
 * Pure. SPEC-056 AC-056-20: no public TEST key (base64 or 32 raw bytes) inside the release binaries
 * (every file of the package, so a key hidden in a resource is found too).
 */
export function checkNoTestKeys(files, read, testKeys) {
  const problems = [];
  for (const rel of files.map(norm)) {
    const buf = read(rel);
    for (const t of testKeys) {
      const b64 = t.key.toString("base64");
      if (buf.includes(Buffer.from(b64, "latin1")) || buf.includes(t.key))
        problems.push(
          `${rel}: chứa khoá công khai TEST ${t.file} — bản release không được tin khoá TEST (AC-056-20)`,
        );
    }
  }
  return problems;
}

// ---- dynamic dependencies (AC-022-10) -----------------------------------------
/** `otool -L` output → [dependency paths]. */
export function parseOtool(out) {
  return out
    .split("\n")
    .slice(1)
    .map((l) => l.trim().match(/^(\S.*?) \(compatibility/)?.[1])
    .filter(Boolean);
}
/** `readelf -d` output → { needed: [names], runpath: string|null }. */
export function parseReadelf(out) {
  const needed = [...out.matchAll(/\(NEEDED\)\s+Shared library: \[([^\]]+)\]/g)].map((m) => m[1]);
  const runpath = out.match(/\((?:RUNPATH|RPATH)\)\s+Library (?:runpath|rpath): \[([^\]]*)\]/)?.[1] ?? null;
  return { needed, runpath };
}

const MAC_SYSTEM = [/^\/usr\/lib\//, /^\/System\/Library\//];
// Libraries the host provides. Matched on the lower-cased name (hence `/i`). The second half is the AppImage
// excludelist that linuxdeploy follows: those are never bundled, every desktop has them.
const LINUX_SYSTEM =
  /^(libc|libm|libpthread|libdl|librt|libgcc_s|libstdc\+\+|libgomp|ld-linux[\w.-]*|linux-vdso|libutil|libresolv|libX11|libGL|libgtk-3|libgdk-3|libwebkit2gtk-4\.1|libjavascriptcoregtk-4\.1|libsoup-3\.0|libglib-2\.0|libgobject-2\.0|libgio-2\.0|libgdk_pixbuf-2\.0|libcairo|libpango-1\.0|libpangocairo-1\.0|libatk-1\.0|libharfbuzz|libayatana-appindicator3|libayatana-indicator3|libdbusmenu-glib|libdbusmenu-gtk3|libxdo|libssl|libcrypto|libz|libgmodule-2\.0|libfontconfig|libfreetype|libEGL|libgdk_pixbuf|libgbm|libxcb|libwayland-client|libdbus-1|libX11-xcb|libGLX|libGLdispatch|libOpenGL|libglapi|libdrm|libexpat|libfribidi|libgmp|libgpg-error|libcom_err|libasound|libthai|libICE|libSM|libusb-1\.0|libuuid|libwayland-cursor|libwayland-egl|libnss_\w+|libmvec|libanl)[.-]/i;
// DirectML.dll is part of Windows 10 since 1903 (System32); the prebuilt ONNX Runtime of `ort` imports it.
// vcruntime140* / msvcp140* are NOT part of Windows (VC++ redistributable): they must be in the package.
const WIN_SYSTEM =
  /^(kernel32|user32|advapi32|ws2_32|api-ms-win-[\w-]+|msvcrt|ucrt[\w]*|shell32|ole32|oleaut32|gdi32|comctl32|comdlg32|bcrypt|crypt32|secur32|ntdll|shlwapi|userenv|winmm|dwmapi|imm32|version|setupapi|cfgmgr32|powrprof|propsys|rpcrt4|wintrust|ncrypt|iphlpapi|dbghelp|uxtheme|d3d11|dxgi|dcomp|d3dcompiler_47|wldap32|normaliz|mswsock|netapi32|psapi|winspool\.drv|shcore|combase|avrt|dnsapi|dwrite|d2d1|windowscodecs|mf|mfplat|mfreadwrite|mfuuid|opengl32|glu32|imagehlp|cryptbase|sspicli|userenv|bcryptprimitives|pdh|winhttp|d3d12|directml)\.(dll|drv)$/i;

/**
 * Pure. `deps` = [{ binary, libs: [names/paths], runpath? }] already parsed per binary.
 * `bundleFiles` = basenames present in the package. Returns problems (AC-022-10).
 */
export function checkDeps(os, deps, bundleFiles) {
  const problems = [];
  const have = new Set(bundleFiles.map((f) => basename(norm(f)).toLowerCase()));
  for (const { binary, libs, runpath } of deps) {
    for (const bp of BUILD_PATHS) {
      if (runpath && bp.test(runpath))
        problems.push(`${binary}: rpath chứa đường dẫn máy build (${runpath})`);
    }
    for (const lib of libs) {
      const name = basename(norm(lib)).toLowerCase();
      if (BUILD_PATHS.some((bp) => bp.test(lib))) {
        problems.push(`${binary}: phụ thuộc ${lib} chứa đường dẫn máy build`);
        continue;
      }
      if (os === "macos") {
        if (MAC_SYSTEM.some((r) => r.test(lib))) continue;
        if (/^@(rpath|loader_path|executable_path)\//.test(lib)) {
          if (!have.has(name)) problems.push(`${binary}: thư viện ${name} (${lib}) không có trong gói`);
          continue;
        }
        problems.push(`${binary}: phụ thuộc trỏ ra ngoài gói: ${lib}`);
      } else if (os === "linux") {
        if (LINUX_SYSTEM.test(name) || have.has(name)) continue;
        problems.push(`${binary}: thư viện ${lib} không có trong gói và không thuộc danh sách hệ thống`);
      } else {
        if (WIN_SYSTEM.test(name) || have.has(name)) continue;
        problems.push(`${binary}: thư viện ${lib} không có trong gói và không thuộc danh sách hệ thống`);
      }
    }
  }
  return problems;
}

/** Pure. `sizes` = { file: bytes } → problems + a summary line per file (bytes). */
export function checkSizes(
  sizes,
  max = MAX_INSTALLER_BYTES,
  maxMsi = MAX_MSI_BYTES,
  maxWinLinux = MAX_WIN_LINUX_BYTES,
  maxAppImage = MAX_APPIMAGE_BYTES,
  maxMsix = MSIX_MAX_BYTES,
) {
  const lines = Object.entries(sizes).map(([f, b]) => `${f}: ${b} byte`);
  const limit = (f) =>
    /\.msix$/i.test(f)
      ? maxMsix
      : /\.msi$/i.test(f)
        ? maxMsi
        : /\.AppImage$/i.test(f)
          ? maxAppImage
          : /\.(exe|deb)$/i.test(f)
            ? maxWinLinux
            : max;
  const rule = (f) => (/\.msix$/i.test(f) ? "NFR-057-02" : /\.msi$/i.test(f) ? "NFR-022-07" : "NFR-022-01");
  const problems = Object.entries(sizes)
    .filter(([f, b]) => b > limit(f))
    .map(([f, b]) => `${f}: ${b} byte vượt ngưỡng ${limit(f)} byte (${rule(f)})`);
  return { problems, lines };
}

/** PE import table → DLL names (đủ cho llama-server.exe / app; không cần công cụ ngoài). */
export function parsePeImports(buf) {
  if (buf.length < 0x40 || buf.toString("latin1", 0, 2) !== "MZ") return [];
  const pe = buf.readUInt32LE(0x3c);
  if (buf.toString("latin1", pe, pe + 4) !== "PE\0\0") return [];
  const nSec = buf.readUInt16LE(pe + 6);
  const optSize = buf.readUInt16LE(pe + 20);
  const opt = pe + 24;
  const magic = buf.readUInt16LE(opt);
  const dirOff = opt + (magic === 0x20b ? 112 : 96);
  const importRva = buf.readUInt32LE(dirOff + 8);
  if (!importRva) return [];
  const secs = [];
  for (let i = 0; i < nSec; i++) {
    const o = opt + optSize + i * 40;
    secs.push({ va: buf.readUInt32LE(o + 12), size: buf.readUInt32LE(o + 8), raw: buf.readUInt32LE(o + 20) });
  }
  const rva2off = (rva) => {
    const s = secs.find((x) => rva >= x.va && rva < x.va + Math.max(x.size, 1));
    return s ? rva - s.va + s.raw : -1;
  };
  const names = [];
  for (let o = rva2off(importRva); o >= 0 && o + 20 <= buf.length; o += 20) {
    const nameRva = buf.readUInt32LE(o + 12);
    if (!nameRva) break;
    const no = rva2off(nameRva);
    if (no < 0) break;
    names.push(buf.toString("latin1", no, buf.indexOf(0, no)));
  }
  return names;
}

// ---- CLI ------------------------------------------------------------------------
function walk(dir, out = []) {
  for (const n of readdirSync(dir)) {
    const p = join(dir, n);
    if (statSync(p).isDirectory()) walk(p, out);
    else out.push(p);
  }
  return out;
}

function toolDeps(os, root, rel) {
  const full = join(root, rel);
  const run = (cmd, args) =>
    execFileSync(cmd, args, { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] });
  try {
    if (os === "macos") return { binary: rel, libs: parseOtool(run("otool", ["-L", full])) };
    if (os === "linux") {
      const r = parseReadelf(run("readelf", ["-d", full]));
      return { binary: rel, libs: r.needed, runpath: r.runpath };
    }
  } catch {
    return null; // công cụ không có trên máy này
  }
  return null;
}

async function main() {
  const [os, dir, ...rest] = process.argv.slice(2);
  if (!MAIN_NAMES[os] || !dir) {
    console.error(
      "usage: inspect-bundle.mjs <macos|windows|windows-msi|windows-msix|linux> <dir> [--installer <file>…]",
    );
    process.exit(2);
  }
  const { readFileSync } = await import("node:fs");
  const all = walk(dir);
  const rels = all.map((p) => norm(relative(dir, p)));
  const problems = checkContents(os, rels);
  const isBin = (r) =>
    /(^|\/)(llama-server(\.exe)?|flashtrans-ai(\.exe)?|FlashTransAI\.exe|[^/]+\.(dylib|dll|so[\d.]*))$/.test(
      r,
    );
  const deps = [];
  for (const r of rels.filter(isBin)) {
    if (osOf(os) === "windows") {
      const libs = parsePeImports(readFileSync(join(dir, r)));
      deps.push({ binary: r, libs });
    } else {
      const d = toolDeps(os, dir, r);
      if (d) deps.push(d);
    }
  }
  problems.push(...checkDeps(osOf(os), deps, rels));
  problems.push(...checkDevTools(os, rels, (r) => readFileSync(join(dir, r))));
  problems.push(...checkNoRetiredStrings(os, rels, (r) => readFileSync(join(dir, r))));
  // AC-056-20: only binaries (not text / images), keys are looked up in the whole package.
  problems.push(...checkNoTestKeys(rels.filter(isBin), (r) => readFileSync(join(dir, r)), loadTestKeys()));
  const inst = rest[0] === "--installer" ? rest.slice(1) : [];
  if (inst.length) {
    const { problems: sp, lines } = checkSizes(
      Object.fromEntries(inst.map((f) => [basename(f), statSync(f).size])),
    );
    for (const l of lines) console.log(l);
    problems.push(...sp);
  }
  exitWith(problems, `gói ${os} hợp lệ (${rels.length} file, ${deps.length} binary đã kiểm phụ thuộc)`);
}

if (isMain(import.meta.url)) main();
