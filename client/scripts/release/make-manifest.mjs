// SPEC-056 §6.3 / AC-056-49: `latest.json` tinh cho Tauri updater, dung lai tu asset + `.sig` cua release v<version>.
// URL ghim tag (`.../releases/download/v<version>/<tep>`), khong dung `/releases/latest`.
// Khong doc bi mat, khong mo mang. Usage:
//   node scripts/release/make-manifest.mjs <version> <thu-muc-asset> [--out latest.json] [--pubkey <base64>] [--notes <text>]
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { isMain } from "./common.mjs";
import { RELEASE_REPO } from "./check-env.mjs";
import { PLATFORMS, expectedNames } from "./naming.mjs";
import { verifyMinisign } from "./verify-updater-sig.mjs";

/** Khoa nen tang cua Tauri updater. */
export const UPDATER_TARGET = {
  "macos-aarch64": "darwin-aarch64",
  "macos-x86_64": "darwin-x86_64",
  "windows-x86_64": "windows-x86_64",
  "linux-x86_64": "linux-x86_64",
};

/** Pure: URL tai mot asset cua release v<version>. */
export const assetUrl = (version, name, repo = RELEASE_REPO) =>
  `https://github.com/${repo}/releases/download/v${version}/${name}`;

/**
 * Pure. `files` = { name: Buffer } cua release (gom `.sig`). `verify(name, sigText, data)` -> {ok, reason}.
 * Tra ve { latest, warnings, problems }. Moi nen tang co goi cap nhat phai co `.sig` hop le; thieu / sai
 * chu ky la `problems` (khong dang `latest.json` thieu nen tang) khi `strict`, nguoc lai chi canh bao va bo qua nen tang.
 */
export function makeLatestJson({
  version,
  repo = RELEASE_REPO,
  files,
  notes = "",
  pubDate,
  verify,
  strict = true,
}) {
  const warnings = [];
  const problems = [];
  const platforms = {};
  const note = (msg) => (strict ? problems : warnings).push(msg);
  for (const platform of PLATFORMS) {
    const names = [expectedNames(version, platform, false), expectedNames(version, platform, true)];
    const upd = names.map((n) => n.update).find((n) => n in files);
    if (!upd) {
      note(`${platform}: khong co goi cap nhat`);
      continue;
    }
    const sigText = files[`${upd}.sig`]?.toString("utf8");
    if (!sigText) {
      note(`${platform}: thieu ${upd}.sig`);
      continue;
    }
    if (verify) {
      const r = verify(upd, sigText, files[upd]);
      if (!r.ok) {
        note(`${platform}: chu ky updater khong hop le (${r.reason})`);
        continue;
      }
    }
    platforms[UPDATER_TARGET[platform]] = {
      signature: sigText.replace(/\r?\n$/, ""),
      url: assetUrl(version, upd, repo),
    };
  }
  if (!Object.keys(platforms).length) problems.push("khong co goi nao du dieu kien phat hanh qua updater");
  return {
    latest: { version, notes, pub_date: pubDate ?? new Date().toISOString(), platforms },
    warnings,
    problems,
  };
}

if (isMain(import.meta.url)) {
  const args = process.argv.slice(2);
  const opt = (n) => (args.includes(n) ? args[args.indexOf(n) + 1] : null);
  const [version, dir] = args.filter((a, i) => !a.startsWith("--") && !args[i - 1]?.startsWith("--"));
  if (!version || !dir) {
    console.error(
      "usage: make-manifest.mjs <version> <dir> [--out latest.json] [--pubkey b64] [--notes text]",
    );
    process.exit(2);
  }
  const files = Object.fromEntries(readdirSync(dir).map((n) => [n, readFileSync(join(dir, n))]));
  const pub = opt("--pubkey");
  const { latest, warnings, problems } = makeLatestJson({
    version,
    files,
    notes: opt("--notes") ?? "",
    verify: pub ? (_n, sig, data) => verifyMinisign(data, sig, pub) : undefined,
    strict: !args.includes("--lenient"),
  });
  for (const w of warnings) console.warn(`⚠ ${w}`);
  if (problems.length) {
    for (const p of problems) console.error(`✗ ${p}`);
    process.exit(1);
  }
  writeFileSync(opt("--out") ?? join(dir, "latest.json"), JSON.stringify(latest, null, 2) + "\n");
  console.log(`✓ latest.json (${Object.keys(latest.platforms).join(", ")})`);
}
