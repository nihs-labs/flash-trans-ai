// The dist tests read the built site. Build once if `dist/` is missing (CI builds first
// via `pnpm build`, so this normally does nothing).
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";

export default function setup(): void {
  const root = fileURLToPath(new URL("../..", import.meta.url));
  if (existsSync(`${root}/dist/index.html`) && !process.env.LANDING_REBUILD) return;
  execFileSync(process.execPath, ["node_modules/astro/bin/astro.mjs", "build"], {
    cwd: root,
    stdio: "inherit",
  });
}
