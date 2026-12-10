// SPEC-022 AC-022-63: input `platforms` → matrix JSON cho `fromJSON` (job verify).
// Usage: node scripts/release/matrix.mjs <platforms> [version]   (in JSON một dòng; version để tính bundles Windows)
// AC-022-56: khi matrix có Windows mà phiên bản là pre-release, lý do bỏ MSI được ghi thêm vào $GITHUB_STEP_SUMMARY
// (job verify chạy cho cả dry-run lẫn phát hành thật nên một chỗ là đủ).
import { appendFileSync } from "node:fs";
import { isMain } from "./common.mjs";
import { windowsBundles } from "./bundle-targets.mjs";

export const VALID_PLATFORMS = ["all", "windows", "macos", "linux"];

const ALL = [
  { platform: "macos-aarch64", os: "macos-15", rt: "macos", triple: "aarch64-apple-darwin", llama: "macos-arm64", group: "macos" },
  // Off until OCR builds for Intel Macs: ort-sys 2.0.0-rc.15 has no prebuilt ONNX Runtime for x86_64-apple-darwin
  // (overnight decision 2026-12-10). Remove `off` once PaddleOCR is optional on that target.
  { platform: "macos-x86_64", os: "macos-15", rt: "macos", triple: "x86_64-apple-darwin", llama: "macos-x64", group: "macos", off: true },
  { platform: "windows-x86_64", os: "windows-2022", rt: "windows", triple: "x86_64-pc-windows-msvc", llama: "win-cpu-x64", group: "windows" },
  { platform: "linux-x86_64", os: "ubuntu-24.04", rt: "linux", triple: "x86_64-unknown-linux-gnu", llama: "ubuntu-x64", group: "linux" },
]; // prettier-ignore
const BUNDLES = { macos: "app,dmg", linux: "appimage,deb" };

/** Pure. → { include: [...] } hoặc ném Error nêu giá trị hợp lệ. */
export function buildMatrix(platforms, version) {
  const parts = String(platforms ?? "")
    .split(",")
    .map((s) => s.trim());
  const bad = parts.filter((p) => !VALID_PLATFORMS.includes(p));
  if (bad.length || parts.length === 0)
    throw new Error(
      `platforms không hợp lệ: "${platforms ?? ""}" (hợp lệ: ${VALID_PLATFORMS.join(", ")}; ghép bằng dấu phẩy)`,
    );
  const groups = parts.includes("all") ? ["macos", "windows", "linux"] : parts;
  const include = ALL.filter((e) => !e.off && groups.includes(e.group)).map(({ group, off: _off, ...e }) => ({
    ...e,
    bundles: group === "windows" ? windowsBundles(version).bundles : BUNDLES[group],
  }));
  return { include };
}

/** Pure. AC-022-56: dòng job summary cho matrix đã tính (rỗng khi không bỏ gì). */
export function summaryLines(matrix, version) {
  const win = matrix.include.find((e) => e.platform === "windows-x86_64");
  const { summary } = windowsBundles(version);
  return win && summary
    ? [`- windows-x86_64: ${summary} (\`${version}\`) — chỉ build NSIS \`${win.bundles}\``]
    : [];
}

if (isMain(import.meta.url)) {
  try {
    const matrix = buildMatrix(process.argv[2], process.argv[3]);
    const lines = summaryLines(matrix, process.argv[3]);
    for (const l of lines) console.error(l);
    if (lines.length && process.env.GITHUB_STEP_SUMMARY)
      appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${lines.join("\n")}\n`);
    console.log(JSON.stringify(matrix));
  } catch (e) {
    console.error(`✗ ${e.message}`);
    process.exit(1);
  }
}
