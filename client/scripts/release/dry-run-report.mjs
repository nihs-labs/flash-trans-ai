// SPEC-056 AC-056-47: bao cao cua job dry-run — tep, kich thuoc, sha256, ket qua kiem chu ky voi khoa updater TAM.
// Khong tao release, khong cham `manifests`. Usage: node scripts/release/dry-run-report.mjs <version> <thu-muc> --pubkey <b64>
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { isMain } from "./common.mjs";
import { sha256 } from "./checksums.mjs";
import { verifyAll } from "./verify-updater-sig.mjs";

/** Pure. `files` = { name: Buffer }; `pubkeyB64` = khoa tam. Tra ve markdown. */
export function renderDryRunReport({ version, files, pubkeyB64 }) {
  const names = Object.keys(files).sort();
  const out = [
    `## Dry-run ${version} — KHÔNG PHÁT HÀNH`,
    "",
    "Không tạo release, không đụng `manifests`. Gói cập nhật ký bằng khoá updater dùng một lần: người dùng sẽ không cập nhật được từ artifact này (hậu tố `-dryrun`).",
    "",
    "| Tệp | Kích thước (byte) | SHA-256 |",
    "|---|---:|---|",
    ...names.map((n) => `| \`${n}\` | ${files[n].length} | \`${sha256(files[n])}\` |`),
    "",
  ];
  const items = names
    .filter((n) => !n.endsWith(".sig") && names.includes(`${n}.sig`))
    .map((n) => ({ name: n, data: files[n], sig: files[`${n}.sig`].toString("utf8") }));
  const problems = pubkeyB64 ? verifyAll(items, pubkeyB64) : ["thiếu khoá công khai tạm"];
  out.push(
    `Chữ ký updater (khoá tạm): ${items.length} gói kiểm, ${problems.length ? `LỖI: ${problems.join("; ")}` : "tất cả hợp lệ"}`,
    "",
  );
  return { text: out.join("\n") + "\n", problems };
}

if (isMain(import.meta.url)) {
  const args = process.argv.slice(2);
  const pi = args.indexOf("--pubkey");
  const pub = pi >= 0 ? args.splice(pi, 2)[1] : null;
  const [version, dir] = args;
  if (!version || !dir) {
    console.error("usage: dry-run-report.mjs <version> <dir> --pubkey <b64>");
    process.exit(2);
  }
  const files = Object.fromEntries(
    readdirSync(dir)
      .filter((n) => statSync(join(dir, n)).isFile())
      .map((n) => [n, readFileSync(join(dir, n))]),
  );
  const { text, problems } = renderDryRunReport({ version, files, pubkeyB64: pub });
  console.log(text);
  if (problems.length) process.exit(1);
}
