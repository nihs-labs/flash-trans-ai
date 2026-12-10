// SPEC-022 AC-022-19: kiểm chữ ký minisign (Tauri updater) của một gói bằng ĐÚNG khoá công khai đã nhúng vào app.
// Usage: FLASHTRANS_UPDATER_PUBKEY=<base64> node scripts/release/verify-updater-sig.mjs <file> [<file.sig>]
import { createHash, createPublicKey, verify } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { isMain } from "./common.mjs";

const SPKI_PREFIX = Buffer.from("302a300506032b6570032100", "hex");
const b64text = (s) => Buffer.from(String(s).trim(), "base64").toString("utf8");

/** Public key text (base64 of the .pub file, như `plugins.updater.pubkey`) → { keyId, key }. */
function parsePubkey(pubkeyB64) {
  const line = b64text(pubkeyB64)
    .split(/\r?\n/)
    .find((l) => l && !l.startsWith("untrusted comment:"));
  const raw = Buffer.from(line ?? "", "base64");
  if (raw.length !== 42 || raw.toString("latin1", 0, 2) !== "Ed")
    throw new Error("khoá công khai không đúng định dạng minisign");
  return {
    keyId: raw.subarray(2, 10),
    key: createPublicKey({
      key: Buffer.concat([SPKI_PREFIX, raw.subarray(10)]),
      format: "der",
      type: "spki",
    }),
  };
}

/**
 * Pure: xác minh `data` với nội dung file .sig (base64 của file minisign) và khoá công khai (base64).
 * Trả về { ok, reason }. Không ném lỗi cho dữ liệu hỏng.
 */
export function verifyMinisign(data, sigB64, pubkeyB64) {
  try {
    const { keyId, key } = parsePubkey(pubkeyB64);
    const lines = b64text(sigB64).split(/\r?\n/).filter(Boolean);
    const sigLine = lines.find((l, i) => i > 0 && lines[i - 1].startsWith("untrusted comment:"));
    const trusted = lines.find((l) => l.startsWith("trusted comment: "));
    const globalSig = lines[lines.indexOf(trusted) + 1];
    const raw = Buffer.from(sigLine ?? "", "base64");
    if (raw.length !== 74) return { ok: false, reason: "chữ ký sai định dạng" };
    const alg = raw.toString("latin1", 0, 2);
    if (!raw.subarray(2, 10).equals(keyId))
      return { ok: false, reason: "chữ ký do khoá khác ký (key id không khớp khoá updater)" };
    const sig = raw.subarray(10);
    const msg = alg === "ED" ? createHash("blake2b512").update(data).digest() : data;
    if (!verify(null, msg, key, sig)) return { ok: false, reason: "chữ ký không khớp nội dung file" };
    if (trusted && globalSig) {
      const g = Buffer.from(globalSig, "base64");
      const gm = Buffer.concat([sig, Buffer.from(trusted.slice("trusted comment: ".length), "utf8")]);
      if (!verify(null, gm, key, g)) return { ok: false, reason: "chữ ký của trusted comment không hợp lệ" };
    }
    return { ok: true, reason: "ok" };
  } catch (e) {
    return { ok: false, reason: `không xác minh được: ${e.message}` };
  }
}

/** Khoa cong khai updater cua mot tauri.conf.json (base64 cua tep .pub), hoac null khi chua dat. */
export function pubkeyFromConf(confPath) {
  const k = JSON.parse(readFileSync(confPath, "utf8"))?.plugins?.updater?.pubkey;
  return typeof k === "string" && k.trim() ? k.trim() : null;
}

/**
 * Pure (AC-056-74): xac minh nhieu goi. `items` = [{name, data, sig}] (sig = noi dung .sig hoac null).
 * Tra ve danh sach loi (ten tep + ly do); rong = moi goi hop le.
 */
export function verifyAll(items, pubkeyB64) {
  const problems = [];
  for (const { name, data, sig } of items) {
    if (sig == null) {
      problems.push(`${name}: thieu .sig`);
      continue;
    }
    const r = verifyMinisign(data, sig, pubkeyB64);
    if (!r.ok) problems.push(`${name}: ${r.reason}`);
  }
  return problems;
}

// CLI:
//   verify-updater-sig.mjs <file> [<file.sig>]        khoa tu --conf <tauri.conf.json> hoac FLASHTRANS_UPDATER_PUBKEY
if (isMain(import.meta.url)) {
  const args = process.argv.slice(2);
  const ci = args.indexOf("--conf");
  const conf = ci >= 0 ? args.splice(ci, 2)[1] : null;
  const [file, sigFile = `${file}.sig`] = args;
  const pub = conf ? pubkeyFromConf(conf) : process.env.FLASHTRANS_UPDATER_PUBKEY;
  if (!file || !pub) {
    console.error("usage: verify-updater-sig.mjs <file> [<file.sig>] [--conf src-tauri/tauri.conf.json]");
    process.exit(2);
  }
  if (!existsSync(sigFile)) {
    console.error(`✗ thieu ${sigFile}`);
    process.exit(1);
  }
  const r = verifyMinisign(readFileSync(file), readFileSync(sigFile, "utf8"), pub);
  if (!r.ok) {
    console.error(`✗ ${file}: ${r.reason}`);
    process.exit(1);
  }
  console.log(`✓ ${file}: chữ ký updater hợp lệ`);
}
