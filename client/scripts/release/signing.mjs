// SPEC-022 AC-022-14/17/18/20/21/22: trạng thái ký + phân tích output công cụ ký (codesign, notarytool).
// Không đọc giá trị bí mật: chỉ kiểm tên biến có/không (rỗng = thiếu).
import { writeFileSync } from "node:fs";
import { checkBuildEnv } from "./check-env.mjs";
import { isMain } from "./common.mjs";

/** Mỗi loại ký → bộ secret/biến CẦN ĐỦ (§6.3). Windows theo Azure Trusted Signing (Q2, đề xuất). */
export const SIGNING_KINDS = {
  apple_sign: ["APPLE_CERTIFICATE", "APPLE_CERTIFICATE_PASSWORD", "APPLE_SIGNING_IDENTITY", "APPLE_TEAM_ID"],
  apple_notarize: ["APPLE_API_KEY", "APPLE_API_ISSUER", "APPLE_API_KEY_P8"],
  windows_authenticode: [
    "AZURE_TENANT_ID",
    "AZURE_CLIENT_ID",
    "AZURE_CLIENT_SECRET",
    "AZURE_SIGNING_ENDPOINT",
    "AZURE_SIGNING_ACCOUNT",
    "AZURE_SIGNING_PROFILE",
  ],
  // SPEC-056: khoá công khai nằm trong tauri.conf.json (không phải biến môi trường); mật khẩu khoá có thể rỗng.
  tauri_updater: ["TAURI_SIGNING_PRIVATE_KEY"],
};

/**
 * Pure (AC-022-20/21). `env` = tập biến môi trường. Trả về { kind: {status, missing[]} }.
 * Thiếu một phần bộ secret = `unsigned` + tên còn thiếu; không bao giờ ném lỗi.
 */
export function signingStatus(env) {
  const out = {};
  for (const [kind, names] of Object.entries(SIGNING_KINDS)) {
    const missing = names.filter((n) => !String(env[n] ?? "").trim());
    out[kind] = { status: missing.length ? "unsigned" : "signed", missing };
  }
  return out;
}

/** Markdown bảng trạng thái ký (job summary + nội dung release). */
export function statusTable(status) {
  const label = {
    apple_sign: "macOS — ký Developer ID",
    apple_notarize: "macOS — notarize + staple",
    windows_authenticode: "Windows — Authenticode",
    tauri_updater: "Gói cập nhật — chữ ký Tauri updater",
  };
  const rows = Object.entries(status).map(
    ([k, v]) =>
      `| ${label[k] ?? k} | ${v.status === "signed" ? "đã ký" : "CHƯA KÝ"} | ${v.missing.join(", ") || "—"} |`,
  );
  return ["| Loại ký | Trạng thái | Secret còn thiếu |", "|---|---|---|", ...rows].join("\n");
}

/** macOS: bản cài chưa ký hoặc chưa notarize ⇒ `-unsigned` (AC-022-22). */
export const macUnsigned = (st) => st.apple_sign.status !== "signed" || st.apple_notarize.status !== "signed";
export const winUnsigned = (st) => st.windows_authenticode.status !== "signed";

// ---- codesign (AC-022-14) ------------------------------------------------------
/** `codesign -dvv` (stderr) của một Mach-O → vấn đề; kỳ vọng Developer ID + runtime + Timestamp. */
export function checkCodesignOutput(file, text) {
  const problems = [];
  if (!/^Authority=Developer ID Application:/m.test(text))
    problems.push(`${file}: không ký bằng "Developer ID Application"`);
  const flags = text.match(/flags=0x[0-9a-f]+\(([^)]*)\)/i)?.[1] ?? "";
  if (!flags.split(",").includes("runtime")) problems.push(`${file}: thiếu hardened runtime (cờ runtime)`);
  if (!/^Timestamp=\S/m.test(text)) problems.push(`${file}: thiếu secure timestamp`);
  if (/^Signature=adhoc/m.test(text)) problems.push(`${file}: chữ ký ad-hoc`);
  return problems;
}

// ---- notarytool (AC-022-17) ----------------------------------------------------
/** JSON của `notarytool submit --wait --output-format json` → { ok, reason }. */
export function parseNotarytool(text) {
  let j;
  try {
    j = JSON.parse(text);
  } catch {
    return { ok: false, reason: "output notarytool không phải JSON (có thể quá thời gian chờ)" };
  }
  const status = String(j.status ?? "");
  if (status === "Accepted") return { ok: true, reason: "Accepted" };
  if (/progress/i.test(status)) return { ok: false, reason: "quá thời gian chờ notarize (vẫn In Progress)" };
  return {
    ok: false,
    reason: `notarize bị từ chối: ${status || "không rõ"}${j.message ? ` — ${j.message}` : ""}`,
  };
}

// ---- Windows (AC-022-18) -------------------------------------------------------
/**
 * Danh sách file phải ký Authenticode trong gói Windows (đường dẫn tương đối). `installer` = một hoặc nhiều bộ cài
 * (`-setup.exe` và `.msi`, AC-022-18: file bên trong ký trước khi WiX đóng gói, chính `.msi` ký sau).
 */
export function windowsFilesToSign(files, installer) {
  const list = files
    .map((f) => f.replaceAll("\\", "/"))
    .filter((f) => /\.(exe|dll)$/i.test(f) && !/(^|\/)(uninstall|_up_)/i.test(f));
  return [...new Set([...[installer].flat(), ...list].filter(Boolean))].sort();
}

// CLI:
//   signing.mjs <out.json>        ghi signing-status.json (+ build_env) và in bảng trạng thái
//   signing.mjs --is-signed <kind> exit 0 nếu đủ secret của loại đó, ≠ 0 nếu không (dùng trong script ký)
if (isMain(import.meta.url)) {
  const st = signingStatus(process.env);
  if (process.argv[2] === "--is-signed") {
    const k = process.argv[3];
    if (!st[k]) {
      console.error(`loại ký không hợp lệ: ${k}`);
      process.exit(2);
    }
    if (st[k].status !== "signed") console.error(`${k}: unsigned (thiếu ${st[k].missing.join(", ")})`);
    process.exit(st[k].status === "signed" ? 0 : 1);
  }
  const out = process.argv[2];
  if (out)
    writeFileSync(out, JSON.stringify({ ...st, build_env: checkBuildEnv(process.env) }, null, 2) + "\n");
  console.log(statusTable(st));
}
