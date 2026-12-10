// SPEC-022 AC-022-22/23: đổi tên file Tauri sinh ra thành tên phát hành chuẩn.
// Usage: node scripts/release/rename-artifacts.mjs <version> <platform> <thư-mục> <unsigned:true|false>
import { readdirSync, renameSync, rmSync, statSync } from "node:fs";
import { join } from "node:path";
import { exitWith, isMain } from "./common.mjs";
import { planRename } from "./naming.mjs";

if (isMain(import.meta.url)) {
  const [version, platform, dir, unsigned] = process.argv.slice(2);
  if (!version || !platform || !dir) {
    console.error("usage: rename-artifacts.mjs <version> <platform> <dir> <unsigned:true|false>");
    process.exit(2);
  }
  const raw = readdirSync(dir).filter((n) => statSync(join(dir, n)).isFile());
  const { mapping, problems, skip } = planRename(version, platform, raw, unsigned === "true");
  if (!problems.length) {
    for (const f of skip) rmSync(join(dir, f)); // .msi.sig (AC-022-23)
    for (const { from, to } of mapping) if (from !== to) renameSync(join(dir, from), join(dir, to));
  }
  exitWith(problems, `đã đặt tên ${mapping.length} file cho ${platform}`);
}
