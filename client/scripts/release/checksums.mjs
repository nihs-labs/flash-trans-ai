// SPEC-022 AC-022-24: SHA256SUMS định dạng `sha256sum` cho mọi file phát hành + kiểm lại.
// Usage: node scripts/release/checksums.mjs <thư-mục> [--verify]
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { exitWith, isMain } from "./common.mjs";

export const sha256 = (buf) => createHash("sha256").update(buf).digest("hex");

/** Pure. `files` = { name: Buffer } → nội dung SHA256SUMS (sắp theo tên; hai khoảng trắng như sha256sum). */
export function makeSums(files) {
  return Object.keys(files)
    .sort()
    .map((n) => `${sha256(files[n])}  ${n}\n`)
    .join("");
}

/** Pure. Kiểm từng dòng với `files`; thiếu / lệch / thừa file → problems. */
export function verifySums(sumsText, files) {
  const problems = [];
  const listed = new Set();
  for (const line of sumsText.split("\n").filter(Boolean)) {
    const m = line.match(/^([0-9a-f]{64}) [ *](.+)$/);
    if (!m) {
      problems.push(`dòng SHA256SUMS sai định dạng: ${line}`);
      continue;
    }
    listed.add(m[2]);
    if (!(m[2] in files)) problems.push(`${m[2]}: có trong SHA256SUMS nhưng không có file`);
    else if (sha256(files[m[2]]) !== m[1]) problems.push(`${m[2]}: sha256 không khớp`);
  }
  for (const n of Object.keys(files)) if (!listed.has(n)) problems.push(`${n}: không có trong SHA256SUMS`);
  return problems;
}

export function readDir(dir, exclude = ["SHA256SUMS"]) {
  const out = {};
  for (const n of readdirSync(dir)) {
    if (exclude.includes(n) || statSync(join(dir, n)).isDirectory()) continue;
    out[n] = readFileSync(join(dir, n));
  }
  return out;
}

if (isMain(import.meta.url)) {
  const [dir, flag] = process.argv.slice(2);
  if (!dir) {
    console.error("usage: checksums.mjs <dir> [--verify]");
    process.exit(2);
  }
  const files = readDir(dir);
  if (flag === "--verify") {
    exitWith(
      verifySums(readFileSync(join(dir, "SHA256SUMS"), "utf8"), files),
      `SHA256SUMS khớp ${Object.keys(files).length} file`,
    );
  } else {
    writeFileSync(join(dir, "SHA256SUMS"), makeSums(files));
    console.log(`✓ SHA256SUMS (${Object.keys(files).length} file)`);
  }
}
