// SPEC-022 AC-022-38 / SPEC-056 AC-056-06, 18, 19: `pnpm release:check` — kiem tra phat hanh chay duoc tren may dev, khong mang.
// Gom: phien ban, cau hinh + icon, bien build cua ban khong server (repo, base manifest, ten da bo),
// khoa cong khai (khong trung khoa TEST; voi `--release` con bat buoc co du khoa).
// Quy tac: `--release` = build phat hanh that; `FLASHTRANS_ALLOW_NO_UPDATER=1` = quyet dinh da ghi (v0.1.0-rc.1) cho phep
// chua co khoa updater (khong cho phep khoa TEST).
import { checkBuildEnv, checkPublicKeys, effectiveKeyEnv, loadTestKeys } from "./check-env.mjs";
import { checkConfigRepo } from "./check-config.mjs";
import { checkDevToolsRepo } from "./check-dev-tools.mjs";
import { checkVersionRepo } from "./check-version.mjs";
import { checkIdentity, loadIdentity } from "./make-msix.mjs";
import { exitWith, isMain, readJson, repoRoot } from "./common.mjs";

export function runChecks(root = repoRoot, { env = process.env, release = false } = {}) {
  const conf = readJson(root, "src-tauri/tauri.conf.json");
  const problems = [];
  const tag = (label, list) => problems.push(...list.map((p) => `[${label}] ${p}`));
  tag("version", checkVersionRepo(conf.version, root));
  tag("config", checkConfigRepo(root));
  tag("dev_tools", checkDevToolsRepo(root));
  // SPEC-057 AC-057-09: định danh Store (không đổi nhầm).
  tag("store", checkIdentity(loadIdentity(root)));
  tag("build_env", checkBuildEnv(env));
  const keys = checkPublicKeys(effectiveKeyEnv(env, root), conf, loadTestKeys(root), {
    allowNoUpdater: env.FLASHTRANS_ALLOW_NO_UPDATER === "1",
  });
  // Tren may dev (khong --release) thieu khoa chi la canh bao; khoa TEST luon la loi.
  const hard = keys.filter((p) => release || p.includes("TEST"));
  tag("keys", hard);
  const warnings = keys
    .filter((p) => !hard.includes(p))
    .map((p) => `[keys] ${p} (chi bat buoc khi build phat hanh)`);
  return { problems, warnings };
}

if (isMain(import.meta.url)) {
  const { problems, warnings } = runChecks(repoRoot, { release: process.argv.includes("--release") });
  for (const w of warnings) console.warn(`⚠ ${w}`);
  exitWith(problems, "release:check đạt (phiên bản, cấu hình, biến build, khoá)");
}
