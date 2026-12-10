// SPEC-022 AC-022-50/51: phát hành thật (dry_run=false) phải chạy trên ref tag `v<version>`.
// Usage: node scripts/release/check-dispatch-ref.mjs <ref> <version> <dry_run:true|false>
import { exitWith, isMain } from "./common.mjs";

/** Pure. Trả về danh sách lỗi. */
export function checkDispatchRef(ref, version, dryRun) {
  if (dryRun) return []; // AC-022-51: chạy thử không đòi tag
  const want = `refs/tags/v${String(version ?? "").replace(/^v/, "")}`;
  return ref === want
    ? []
    : [`ref nhận được "${ref}" khác ref mong đợi "${want}" (phát hành thật phải chạy trên tag)`];
}

if (isMain(import.meta.url)) {
  const [ref, version, dry] = process.argv.slice(2);
  if (!ref || !version) {
    console.error("usage: check-dispatch-ref.mjs <ref> <version> <dry_run>");
    process.exit(2);
  }
  exitWith(checkDispatchRef(ref, version, dry === "true"), `ref ${ref} hợp lệ`);
}
