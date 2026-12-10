// SPEC-022 AC-022-17: đọc JSON của `notarytool submit` từ stdin; exit 0 nếu Accepted.
import { readFileSync } from "node:fs";
import { isMain } from "./common.mjs";
import { parseNotarytool } from "./signing.mjs";

if (isMain(import.meta.url)) {
  const r = parseNotarytool(readFileSync(0, "utf8"));
  console.log(r.ok ? "notarize: Accepted" : `notarize thất bại: ${r.reason}`);
  process.exit(r.ok ? 0 : 1);
}
