// SPEC-057 AC-057-27..29: job Windows đóng gói gì (gói Store / gói chỉ để kiểm) và có upload không.
// Usage: node scripts/release/msix-plan.mjs <version> [--dry-run]   → in `key=value` (hợp với $GITHUB_OUTPUT)
import { isMain } from "./common.mjs";
import { msixPlan } from "./naming.mjs";

export function planLines(version, dryRun) {
  const p = msixPlan({ version, dryRun });
  return [
    `kind=${p.kind}`,
    `file=${p.file}`,
    `msix_version=${p.msixVersion}`,
    `artifact=${p.artifact ?? ""}`,
    `upload=${p.upload}`,
    `retention_days=${p.retentionDays}`,
    `summary=${p.summary}`,
  ];
}

if (isMain(import.meta.url)) {
  const [version] = process.argv.slice(2).filter((a) => !a.startsWith("--"));
  if (!version) {
    console.error("usage: msix-plan.mjs <version> [--dry-run]");
    process.exit(2);
  }
  try {
    console.log(planLines(version, process.argv.includes("--dry-run")).join("\n"));
  } catch (e) {
    console.error(`✗ ${e.message}`);
    process.exit(1);
  }
}
