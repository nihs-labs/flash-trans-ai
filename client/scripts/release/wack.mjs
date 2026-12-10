// SPEC-057 AC-057-26: đọc báo cáo Windows App Certification Kit (`appcert.exe test … -reportoutputpath`).
// Usage: node scripts/release/wack.mjs <report.xml>   → in tóm tắt, thoát 1 khi FAIL
//        node scripts/release/wack.mjs --missing      → in "WACK skipped: appcert.exe not found", thoát 0
import { readFileSync } from "node:fs";
import { isMain } from "./common.mjs";
import { findAll, parseXml } from "./xml-lite.mjs";

export const SKIPPED_LINE = "WACK skipped: appcert.exe not found";

/** Báo cáo của appcert là UTF-16 LE (có BOM); chấp nhận cả chuỗi lẫn Buffer. */
export function decodeReport(input) {
  if (typeof input === "string") return input;
  if (input.length >= 2 && input[0] === 0xff && input[1] === 0xfe)
    return input.toString("utf16le").replace(/^\uFEFF/, "");
  return input.toString("utf8");
}

/** Pure. → { overall, failed: [{ name, requirement }] }. Ném lỗi khi không có OVERALL_RESULT. */
export function parseWackReport(input) {
  const root = parseXml(decodeReport(input));
  const holder =
    root.attrs.OVERALL_RESULT !== undefined
      ? root
      : findAll(root, "REPORT").find((r) => r.attrs.OVERALL_RESULT);
  const overall = (holder ?? root).attrs.OVERALL_RESULT;
  if (!overall) throw new Error("báo cáo WACK không có OVERALL_RESULT");
  const failed = [];
  for (const req of findAll(root, "REQUIREMENT"))
    for (const test of findAll(req, "TEST")) {
      const result = findAll(test, "RESULT")[0]?.text.trim().toUpperCase();
      if (result === "FAIL")
        failed.push({ name: test.attrs.NAME ?? "?", requirement: req.attrs.TITLE ?? "" });
    }
  return { overall: overall.toUpperCase(), failed };
}

/**
 * Pure. `report` = nội dung báo cáo hoặc null (không có appcert.exe). → { status: "pass"|"fail"|"skipped", lines }.
 * PASS / WARNING → pass; FAIL (hoặc kết quả lạ) → fail kèm tên test lỗi; không có báo cáo → skipped, không đỏ.
 */
export function wackVerdict(report) {
  if (report === null || report === undefined)
    return { status: "skipped", lines: [SKIPPED_LINE, "Chạy WACK tay trước lần nộp (checklist AC-057-30)."] };
  let r;
  try {
    r = parseWackReport(report);
  } catch (e) {
    return { status: "fail", lines: [`báo cáo WACK không đọc được: ${e.message}`] };
  }
  if (r.overall === "PASS" || r.overall === "WARNING")
    return { status: "pass", lines: [`WACK ${r.overall}`] };
  return {
    status: "fail",
    lines: [
      `WACK ${r.overall}`,
      ...r.failed.map((f) => `  ✗ ${f.name}${f.requirement ? ` (${f.requirement})` : ""}`),
    ],
  };
}

if (isMain(import.meta.url)) {
  const arg = process.argv[2];
  const v = wackVerdict(arg === "--missing" || !arg ? null : readFileSync(arg));
  for (const l of v.lines) (v.status === "fail" ? console.error : console.log)(l);
  process.exit(v.status === "fail" ? 1 : 0);
}
