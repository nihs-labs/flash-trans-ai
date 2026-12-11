// SPEC-022 AC-022-03..07: cấu hình đóng gói đúng theo nền tảng + bộ icon HiDPI đủ kích thước.
// Usage: node scripts/release/check-config.mjs
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { exitWith, isMain, readJson, repoRoot } from "./common.mjs";

export const EXPECTED_TARGETS = {
  macos: ["app", "dmg"],
  windows: ["nsis"],
  linux: ["appimage", "deb"],
};
/** AC-022-53: upgradeCode của MSI. KHÔNG đổi (đổi là phá nâng cấp MSI) trừ khi có amendment. */
export const WIX_UPGRADE_CODE = "07db7d3f-3108-4212-a162-d5b1abcbb5d4";
export const WIX_LANGUAGE = "en-US";
const GUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
export const REQUIRED_DEB_DEPENDS = ["libwebkit2gtk-4.1-0", "libgtk-3-0", "libayatana-appindicator3-1"];
/** §6.4: entitlements cho phép — mặc định rỗng. Thêm key phải cập nhật spec trước. */
export const ALLOWED_ENTITLEMENTS = [];
export const ICNS_SIZES = [16, 32, 64, 128, 256, 512, 1024]; // gồm bản @2x (32, 64, 256, 512, 1024)
export const ICO_SIZES = [16, 24, 32, 48, 256];

const isObj = (v) => v && typeof v === "object" && !Array.isArray(v);
/** JSON merge patch như Tauri làm với `tauri.<os>.conf.json`. */
export function mergeConfig(base, patch) {
  if (!isObj(patch)) return patch;
  const out = isObj(base) ? { ...base } : {};
  for (const [k, v] of Object.entries(patch)) out[k] = v === null ? undefined : mergeConfig(out[k], v);
  return out;
}

// ---- icons -----------------------------------------------------------------
const ICNS_TYPES = {
  icp4: 16, icp5: 32, icp6: 64, ic07: 128, ic08: 256, ic09: 512, ic10: 1024,
  ic11: 32, ic12: 64, ic13: 256, ic14: 512,
}; // prettier-ignore

/** Pixel sizes stored in an .icns buffer. */
export function icnsSizes(buf) {
  const sizes = new Set();
  if (buf.length < 8 || buf.toString("latin1", 0, 4) !== "icns") return sizes;
  let off = 8;
  while (off + 8 <= buf.length) {
    const type = buf.toString("latin1", off, off + 4);
    const len = buf.readUInt32BE(off + 4);
    if (ICNS_TYPES[type]) sizes.add(ICNS_TYPES[type]);
    if (len < 8) break;
    off += len;
  }
  return sizes;
}

/** Pixel sizes stored in an .ico buffer. */
export function icoSizes(buf) {
  const sizes = new Set();
  if (buf.length < 6 || buf.readUInt16LE(2) !== 1) return sizes;
  const n = buf.readUInt16LE(4);
  for (let i = 0; i < n && 6 + i * 16 + 2 <= buf.length; i++) {
    sizes.add(buf[6 + i * 16] || 256);
  }
  return sizes;
}

/** Pure. `icons` = { "icons/icon.icns": Buffer, … } for every non-png entry of bundle.icon. */
export function checkIcons(iconList, icons) {
  const problems = [];
  const need = (ext, sizes, parse) => {
    const files = iconList.filter((f) => f.endsWith(ext));
    if (!files.length) problems.push(`bundle.icon thiếu file ${ext}`);
    for (const f of files) {
      const buf = icons[f];
      if (!buf) {
        problems.push(`${f}: không đọc được file icon`);
        continue;
      }
      const have = parse(buf);
      const missing = sizes.filter((s) => !have.has(s));
      if (missing.length) problems.push(`${f}: thiếu kích thước ${missing.join(", ")} px`);
    }
  };
  need(".icns", ICNS_SIZES, icnsSizes);
  need(".ico", ICO_SIZES, icoSizes);
  return problems;
}

// ---- config ----------------------------------------------------------------
/** Keys of the top-level plist <dict> (entitlements). */
export function plistKeys(xml) {
  return [...xml.matchAll(/<key>\s*([^<]+?)\s*<\/key>/g)].map((m) => m[1]);
}

const sameSet = (a, b) => a.length === b.length && b.every((x) => a.includes(x));

/**
 * Pure. `confs` = { base, macos, windows, linux } (parsed JSON, platform files may be null),
 * `entitlements` = plist text or null.
 */
export function checkConfig(confs, entitlements) {
  const problems = [];
  const merged = Object.fromEntries(
    Object.keys(EXPECTED_TARGETS).map((os) => [os, mergeConfig(confs.base, confs[os] ?? {})]),
  );
  for (const [os, want] of Object.entries(EXPECTED_TARGETS)) {
    const t = merged[os].bundle?.targets;
    const have = Array.isArray(t) ? t : t == null ? [] : [t];
    if (!sameSet(have, want)) {
      const extra = have.filter((x) => !want.includes(x));
      const missing = want.filter((x) => !have.includes(x));
      problems.push(
        `${os}: bundle.targets phải đúng {${want.join(", ")}}` +
          (missing.length ? `; thiếu ${missing.join(", ")}` : "") +
          (extra.length ? `; thừa ${extra.join(", ")}` : ""),
      );
    }
  }
  if (confs.base.bundle?.createUpdaterArtifacts !== true) {
    problems.push("bundle.createUpdaterArtifacts phải là true");
  }

  const mac = merged.macos.bundle?.macOS ?? {};
  if (mac.minimumSystemVersion !== "12.0") {
    problems.push(
      `macOS: minimumSystemVersion phải là "12.0" (đang ${mac.minimumSystemVersion ?? "chưa đặt"})`,
    );
  }
  if (mac.hardenedRuntime !== true) problems.push("macOS: hardenedRuntime phải bật");
  problems.push(...checkDmgLayout(mac.dmg));
  if (!mac.entitlements) problems.push("macOS: thiếu bundle.macOS.entitlements");
  else if (entitlements == null)
    problems.push(`macOS: file entitlements "${mac.entitlements}" không tồn tại`);
  else {
    for (const k of plistKeys(entitlements)) {
      if (!ALLOWED_ENTITLEMENTS.includes(k))
        problems.push(`macOS: entitlement "${k}" không thuộc allow-list (§6.4)`);
    }
  }

  const win = merged.windows.bundle?.windows ?? {};
  if (win.nsis?.installMode !== "currentUser") {
    problems.push(
      `Windows: nsis.installMode phải là "currentUser" (đang ${win.nsis?.installMode ?? "chưa đặt"})`,
    );
  }
  const wv = win.webviewInstallMode?.type ?? win.webviewInstallMode;
  if (wv !== "embedBootstrapper") {
    problems.push(`Windows: webviewInstallMode phải là "embedBootstrapper" (Q12; đang ${wv ?? "chưa đặt"})`);
  }

  const wix = win.wix ?? {};
  if (wix.upgradeCode == null) problems.push("Windows: thiếu bundle.windows.wix.upgradeCode (AC-022-53)");
  else if (!GUID_RE.test(String(wix.upgradeCode)))
    problems.push(`Windows: wix.upgradeCode "${wix.upgradeCode}" không phải GUID`);
  else if (String(wix.upgradeCode).toLowerCase() !== WIX_UPGRADE_CODE)
    problems.push(
      `Windows: wix.upgradeCode "${wix.upgradeCode}" khác hằng WIX_UPGRADE_CODE ${WIX_UPGRADE_CODE} (đổi là phá nâng cấp MSI)`,
    );
  if (wix.language !== WIX_LANGUAGE)
    problems.push(
      `Windows: wix.language phải là "${WIX_LANGUAGE}" (đang ${JSON.stringify(wix.language) ?? "chưa đặt"})`,
    );

  const depends = merged.linux.bundle?.linux?.deb?.depends ?? [];
  for (const d of REQUIRED_DEB_DEPENDS) {
    if (!depends.includes(d)) problems.push(`Linux: .deb thiếu phụ thuộc ${d}`);
  }
  return problems;
}

/** SPEC-022 §4.14 AC-022-68: bố cục cửa sổ .dmg (ảnh nền, kích thước, vị trí 2 biểu tượng). Pure. */
export const DMG_LAYOUT = {
  background: "dmg/background.tiff",
  windowSize: { width: 720, height: 480 },
  appPosition: { x: 200, y: 190 },
  applicationFolderPosition: { x: 520, y: 190 },
};
export function checkDmgLayout(dmg) {
  const problems = [];
  for (const [k, want] of Object.entries(DMG_LAYOUT)) {
    if (JSON.stringify(dmg?.[k]) !== JSON.stringify(want))
      problems.push(`macOS: bundle.macOS.dmg.${k} phải là ${JSON.stringify(want)} (AC-022-68)`);
  }
  return problems;
}

export function checkConfigRepo(root = repoRoot) {
  const dir = "src-tauri";
  const opt = (f) => (existsSync(join(root, dir, f)) ? readJson(root, `${dir}/${f}`) : null);
  const base = readJson(root, `${dir}/tauri.conf.json`);
  const confs = {
    base,
    macos: opt("tauri.macos.conf.json"),
    windows: opt("tauri.windows.conf.json"),
    linux: opt("tauri.linux.conf.json"),
  };
  const ent = merge(base, confs.macos).bundle?.macOS?.entitlements;
  const entPath = ent && join(root, dir, ent);
  const problems = checkConfig(confs, entPath && existsSync(entPath) ? readFileSync(entPath, "utf8") : null);
  const iconList = (base.bundle?.icon ?? []).filter((f) => /\.(icns|ico)$/.test(f));
  const icons = {};
  for (const f of iconList) if (existsSync(join(root, dir, f))) icons[f] = readFileSync(join(root, dir, f));
  const bg = merge(base, confs.macos).bundle?.macOS?.dmg?.background;
  if (bg && !existsSync(join(root, dir, bg)))
    problems.push(`macOS: ảnh nền .dmg "${bg}" không tồn tại (AC-022-68)`);
  return [...problems, ...checkIcons(iconList, icons)];
}
const merge = (a, b) => mergeConfig(a, b ?? {});

if (isMain(import.meta.url)) exitWith(checkConfigRepo(), "cấu hình đóng gói + icon hợp lệ");
