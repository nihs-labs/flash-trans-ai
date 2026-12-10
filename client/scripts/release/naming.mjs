// SPEC-022 AC-022-22/23, SPEC-056 AC-056-44/45: tên file phát hành chuẩn, hậu tố -unsigned, bộ file đúng chính xác.
import { checkVersionOf, toMsixVersion } from "./make-msix.mjs";

export const PLATFORMS = ["macos-aarch64", "macos-x86_64", "windows-x86_64", "linux-x86_64"];

const ARCH = {
  "macos-aarch64": "aarch64",
  "macos-x86_64": "x64",
  "windows-x86_64": "x64",
  "linux-x86_64": "amd64",
};

const withSuffix = (name, unsigned, ext) =>
  unsigned ? name.slice(0, -ext.length) + "-unsigned" + ext : name;

/**
 * Tên chuẩn các file của một nền tảng. `unsigned` = bộ cài chưa ký OS (macOS: chưa ký/notarize,
 * Windows: chưa Authenticode). Trả về { installer, update, files[] } (chưa gồm .sig).
 */
export function expectedNames(version, platform, unsigned = false) {
  const base = `FlashTransAI_${version}_${ARCH[platform]}`;
  switch (platform) {
    case "macos-aarch64":
    case "macos-x86_64":
      return {
        installer: withSuffix(`${base}.dmg`, unsigned, ".dmg"),
        update: `${base}.app.tar.gz`,
        files: [withSuffix(`${base}.dmg`, unsigned, ".dmg"), `${base}.app.tar.gz`],
      };
    case "windows-x86_64": {
      const exe = withSuffix(`${base}-setup.exe`, unsigned, ".exe");
      // SPEC-056 AC-056-44 (Q12(a)): Windows chỉ NSIS, không build MSI.
      return { installer: exe, update: exe, files: [exe] };
    }
    case "linux-x86_64":
      return {
        installer: `${base}.AppImage`,
        update: `${base}.AppImage`,
        files: [`${base}.AppImage`, `${base}.deb`],
      };
    default:
      throw new Error(`nền tảng không hợp lệ: ${platform}`);
  }
}

/**
 * Pure. Map tên file Tauri sinh ra → tên chuẩn. `raw` = danh sách tên file (basename) trong thư mục bundle của
 * nền tảng đó. File lạ → lỗi trong `problems`.
 */
export function planRename(version, platform, raw, unsigned = false) {
  const n = expectedNames(version, platform, unsigned);
  const plain = expectedNames(version, platform, false);
  const mapping = [];
  const problems = [];
  const skip = []; // .msi.sig: .msi không vào updater (AC-022-23), bỏ trước khi gom
  for (const f of raw) {
    if (/\.msi\.sig$/.test(f)) {
      skip.push(f);
      continue;
    }
    const isSig = f.endsWith(".sig");
    const core = isSig ? f.slice(0, -4) : f;
    // Tauri đặt tên gói cập nhật macOS không kèm phiên bản / kiến trúc.
    // Tauri đặt tên MSI `FlashTransAI_<v>_x64_en-US.msi` (Q17).
    const idx =
      platform.startsWith("macos") && core === "FlashTransAI.app.tar.gz"
        ? 1
        : platform === "windows-x86_64" && core === `FlashTransAI_${version}_x64_en-US.msi`
          ? plain.files.findIndex((x) => x.endsWith(".msi"))
          : plain.files.indexOf(core);
    const target = idx >= 0 ? n.files[idx] : null;
    if (!target) problems.push(`file lạ trong gói ${platform}: ${f}`);
    else mapping.push({ from: f, to: isSig ? `${target}.sig` : target });
  }
  return { mapping, problems, skip };
}

/**
 * Pure (AC-022-23). `names` = tên file trong thư mục phát hành. `unsignedMap` = { platform: bool }.
 * `requireSig` = mọi gói cập nhật phải có .sig (bản đã ký đủ). `platforms` = tập con nền tảng được build
 * (AC-022-64). Thiếu / lạ → problems.
 */
export function checkReleaseSet(version, names, unsignedMap = {}, requireSig = true, platforms = PLATFORMS) {
  const expected = new Set();
  const optional = new Set();
  for (const p of platforms) {
    const e = expectedNames(version, p, !!unsignedMap[p]);
    e.files.forEach((f) => expected.add(f));
    if (requireSig) expected.add(`${e.update}.sig`);
    // Without the updater key Tauri makes no separate update archive (macOS `.app.tar.gz`): optional then.
    else if (e.update !== e.installer) optional.add(e.update);
  }
  const have = new Set(names);
  const problems = [];
  for (const f of expected) if (!have.has(f) && !optional.has(f)) problems.push(`thiếu file phát hành: ${f}`);
  for (const f of have) {
    if (expected.has(f)) continue;
    if (/\.msi\.sig$/.test(f)) {
      problems.push(`file lạ trong thư mục phát hành: ${f} (.msi không có .sig)`);
      continue;
    }
    if (/\.msix(\.sha256)?$/i.test(f)) {
      problems.push(
        `file lạ trong thư mục phát hành: ${f} (gói Store chỉ nằm ở artifact workflow, không đăng lên release, AC-057-29)`,
      );
      continue;
    }
    if (!requireSig && f.endsWith(".sig") && expected.has(f.slice(0, -4))) continue; // .sig tuỳ chọn
    problems.push(`file lạ trong thư mục phát hành: ${f}`);
  }
  return problems;
}

// ---- SPEC-057: gói Microsoft Store (MSIX) -----------------------------------------------------------------

/** AC-057-29: tên gói Store (chưa ký) của bản chính thức. Pre-release → ném lỗi (AC-057-03). */
export function storePackageName(version) {
  toMsixVersion(version);
  return `FlashTransAI_${version}_x64.msix`;
}

/** AC-057-28: gói chỉ để kiểm của tag pre-release (không bao giờ nộp). */
export const storeCheckName = (version) => `FlashTransAI_${version}_x64-storecheck.msix`;

const isPre = (version) => /^\d+\.\d+\.\d+-/.test(version);

/**
 * Pure (AC-057-27..29). Quyết định job Windows đóng gói gì và đưa gì lên artifact.
 *  - tag chính thức        : gói Store, artifact `store-msix-<v>` (90 ngày).
 *  - tag pre-release (rc)  : gói `-storecheck` chỉ để kiểm, KHÔNG upload.
 *  - dry-run (mọi phiên bản): gói kiểm chưa ký, artifact `store-msix-check-<v>-dryrun` (không dùng để nộp).
 * `msixVersion` = phiên bản trong manifest (rc: phiên bản chính thức tương ứng, chỉ để kiểm).
 */
export function msixPlan({ version, dryRun = false }) {
  const pre = isPre(version);
  const msixVersion = toMsixVersion(pre ? version.replace(/-.*$/, "") : version);
  const dry = dryRun ? "-dryrun" : "";
  if (dryRun) {
    const base = pre ? storeCheckName(version) : `FlashTransAI_${version}_x64.msix`;
    return {
      kind: "check",
      msixVersion,
      file: base.replace(/\.msix$/, `${dry}.msix`),
      artifact: `store-msix-check-${version}-dryrun`,
      upload: true,
      retentionDays: 7,
      summary: "dry-run: gói kiểm chưa ký, chỉ để xem — không dùng để nộp",
    };
  }
  if (pre)
    return {
      kind: "check",
      msixVersion,
      file: storeCheckName(version),
      artifact: null,
      upload: false,
      retentionDays: 0,
      summary: "pre-release: không có gói Store",
    };
  return {
    kind: "store",
    msixVersion,
    file: storePackageName(version),
    artifact: `store-msix-${version}`,
    upload: true,
    retentionDays: 90,
    summary: `gói Store ${storePackageName(version)} (chưa ký) trong artifact store-msix-${version}`,
  };
}

export { checkVersionOf };
