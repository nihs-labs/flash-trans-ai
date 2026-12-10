// SPEC-056 AC-056-06, 18, 19: bien build-time cua ban phat hanh khong server (GitHub Releases).
import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { exitWith, isMain, repoRoot } from "./common.mjs";

/** Repo phat hanh bat buoc trong ban release (Q11(a)). */
export const RELEASE_REPO = "nihs-labs/flash-trans-ai";
export const RETIRED = JSON.parse(readFileSync(join(import.meta.dirname, "retired-names.json"), "utf8"));

const PRIVATE_V4 = /^(10\.|127\.|169\.254\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|0\.)/;

/** Host is loopback, a private/link-local IP or an obviously local name. */
export function isLocalHost(host) {
  const h = host.toLowerCase().replace(/^\[|\]$/g, "");
  if (h === "localhost" || h.endsWith(".localhost") || h.endsWith(".local") || h.endsWith(".internal"))
    return true;
  if (PRIVATE_V4.test(h)) return true;
  if (h === "::1" || h === "::" || /^(fc|fd|fe80)/.test(h)) return true;
  return false;
}

/** Khoa TEST cong khai: { file, key: Buffer(32) }[] doc tu `contract/keys/*.json`. */
export function loadTestKeys(root = repoRoot) {
  const dir = join(root, "contract", "keys");
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((f) => f.endsWith(".json"))
    .map((f) => ({
      file: f,
      key: Buffer.from(JSON.parse(readFileSync(join(dir, f), "utf8")).public_b64, "base64"),
    }));
}

/** 32 byte khoa tu mot muc `id:base64` hoac tu khoa minisign (base64 cua tep .pub). */
function keyBytes(raw) {
  const s = String(raw).trim();
  const out = [];
  const b64 = (x) => Buffer.from(x, "base64");
  // danh sach "id:base64,id:base64"
  for (const item of s.split(",")) {
    const v = item.includes(":") ? item.split(":").slice(1).join(":") : item;
    const b = b64(v.trim());
    out.push(b);
    // minisign .pub: base64 cua "untrusted comment...\n<base64 42 byte>"
    const line = b
      .toString("utf8")
      .split(/\r?\n/)
      .find((l) => l && !l.startsWith("untrusted comment:"));
    if (line) {
      const raw42 = b64(line);
      if (raw42.length === 42) out.push(raw42.subarray(10));
    }
  }
  return out;
}

/** Pure (AC-056-06): kiem bien build. */
export function checkBuildEnv(env) {
  const problems = [];
  const repo = (env.FLASHTRANS_RELEASE_REPO ?? "").trim();
  if (repo && repo !== RELEASE_REPO)
    problems.push(`FLASHTRANS_RELEASE_REPO: ban release phai dung ${RELEASE_REPO} (dang la ${repo})`);
  if ((env.FLASHTRANS_MANIFEST_BASE ?? "").trim())
    problems.push("FLASHTRANS_MANIFEST_BASE: chi danh cho ban debug (loopback), khong dat khi build release");
  for (const name of RETIRED.env)
    if ((env[name] ?? "").trim()) problems.push(`${name}: bien build da bo (khong con server du an), xoa di`);
  return problems;
}

/** Khoa cong khai da commit (`resources/release-keys.json`); bien moi truong chi de ghi de (quyet dinh dem 2026-12-10). */
export function loadReleaseKeys(root = repoRoot) {
  const file = join(root, "src-tauri", "resources", "release-keys.json");
  if (!existsSync(file)) return {};
  const j = JSON.parse(readFileSync(file, "utf8"));
  return { FLASHTRANS_CATALOG_PUBKEYS: j.catalog ?? "", FLASHTRANS_CONTENT_PUBKEYS: j.content ?? "" };
}

/** env co hieu luc: tep da commit, bien khong rong ghi de. */
export function effectiveKeyEnv(env, root = repoRoot) {
  const out = { ...env };
  for (const [k, v] of Object.entries(loadReleaseKeys(root))) if (!(out[k] ?? "").trim()) out[k] = v;
  return out;
}

/**
 * Pure (AC-056-18, 19): khoa cong khai cua ban phat hanh.
 * `conf` = noi dung tauri.conf.json; `testKeys` = loadTestKeys(); `allowNoUpdater` = quyet dinh da ghi
 * (v0.1.0-rc.1 chua co khoa updater): cho phep thieu khoa updater (khong cho phep khoa TEST).
 */
export function checkPublicKeys(env, conf, testKeys, { allowNoUpdater = false } = {}) {
  const problems = [];
  const updater = (conf?.plugins?.updater?.pubkey ?? "").trim();
  const entries = [
    ["FLASHTRANS_CATALOG_PUBKEYS", (env.FLASHTRANS_CATALOG_PUBKEYS ?? "").trim(), true],
    ["FLASHTRANS_CONTENT_PUBKEYS", (env.FLASHTRANS_CONTENT_PUBKEYS ?? "").trim(), true],
    ["plugins.updater.pubkey", updater, !allowNoUpdater],
  ];
  for (const [name, value, required] of entries) {
    if (!value) {
      if (required) problems.push(`${name} chua dat (ban release khong duoc am tham tat tinh nang)`);
      continue;
    }
    const bytes = keyBytes(value);
    for (const t of testKeys)
      if (bytes.some((b) => b.equals(t.key))) problems.push(`${name} trung khoa TEST ${t.file}`);
  }
  return problems;
}

/** sha256 hex (dung de in dau van khoa, khong in khoa). */
export const fingerprint = (buf) => createHash("sha256").update(buf).digest("hex").slice(0, 12);

if (isMain(import.meta.url)) {
  const dry = process.argv.includes("--dry-run");
  const problems = checkBuildEnv(process.env);
  if (dry && problems.length) {
    for (const p of problems) console.warn(`⚠ ${p}`);
    console.log(JSON.stringify({ build_env: problems }));
  } else {
    exitWith(problems, "bien build-time hop le");
  }
}
