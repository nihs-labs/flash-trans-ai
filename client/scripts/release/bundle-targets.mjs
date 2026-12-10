// SPEC-022 AC-022-56: bộ bundle Windows theo phiên bản. MSI: major ≤ 255, minor ≤ 255, patch ≤ 65535, không hậu tố
// chữ → bản pre-release (vd. 0.3.0-beta.1) chỉ build NSIS.
// Usage: node scripts/release/bundle-targets.mjs <version>   (in "nsis,msi" hoặc "nsis"; lý do ghi ra stderr)
import { SEMVER, isMain } from "./common.mjs";

/** Pure. → { bundles: "nsis,msi" | "nsis", summary: string|null }. */
export function windowsBundles(version) {
  void version;
  // SPEC-056 AC-056-44 (Q12(a)): Windows chỉ build NSIS.
  return { bundles: "nsis", summary: null };
}

if (isMain(import.meta.url)) {
  const v = process.argv[2];
  if (!v || !SEMVER.test(v)) {
    console.error("usage: bundle-targets.mjs <version>");
    process.exit(2);
  }
  const { bundles, summary } = windowsBundles(v);
  if (summary) console.error(summary);
  console.log(bundles);
}
