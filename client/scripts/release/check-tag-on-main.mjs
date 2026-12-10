// SPEC-056 AC-056-76: commit cua tag phai nam tren origin/main (`git merge-base --is-ancestor`).
// Usage: node scripts/release/check-tag-on-main.mjs <commit> [--main origin/main] [--repo <dir>]
import { spawnSync } from "node:child_process";
import { isMain } from "./common.mjs";

/** Pure-ish: tra ve [] neu `commit` la to tien cua `main`, nguoc lai [loi]. */
export function checkTagOnMain(commit, { main = "origin/main", cwd = process.cwd() } = {}) {
  const r = spawnSync("git", ["merge-base", "--is-ancestor", commit, main], { cwd, encoding: "utf8" });
  if (r.status === 0) return [];
  return [`tag khong nam tren main: commit ${commit} khong thuoc ${main} (ma thoat ${r.status})`];
}

if (isMain(import.meta.url)) {
  const args = process.argv.slice(2);
  const opt = (n, d) => (args.includes(n) ? args[args.indexOf(n) + 1] : d);
  const commit = args.find((a, i) => !a.startsWith("--") && !args[i - 1]?.startsWith("--"));
  if (!commit) {
    console.error("usage: check-tag-on-main.mjs <commit> [--main origin/main] [--repo dir]");
    process.exit(2);
  }
  const problems = checkTagOnMain(commit, {
    main: opt("--main", "origin/main"),
    cwd: opt("--repo", process.cwd()),
  });
  if (problems.length) {
    for (const p of problems) console.error(`✗ ${p}`);
    process.exit(1);
  }
  console.log("✓ commit cua tag nam tren main");
}
