// SPEC-055 AC-055-08, 09, 12, 38: client/ không còn dấu vết hệ license; các đường dẫn đã xoá không tồn tại.
// Tệp này và `no-license.allow.json` là hai tệp duy nhất ngoài cây quét S (chúng phải chứa các mẫu).
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const CLIENT = join(dirname(fileURLToPath(import.meta.url)), "..");

/** Cây quét S (đường dẫn so với client/). */
export const SCAN_ROOTS = [
  "src-tauri/src",
  "src-tauri/tests",
  "src-tauri/examples",
  "src-tauri/resources",
  "src-tauri/build.rs",
  "src-tauri/Cargo.toml",
  "src-tauri/tauri.conf.json",
  "src",
  "tests",
  "crates",
  "contract",
  "scripts",
  "package.json",
  "README.md",
  "CLAUDE.md",
];
/** Đúng 2 tệp bị loại khỏi S. */
export const EXCLUDED = ["scripts/no-license.test.mjs", "scripts/no-license.allow.json"];
const SKIP_DIRS = new Set(["node_modules", "target", "build", ".svelte-kit", "test-results"]);
const SKIP_PREFIX = ["tests/eval/out/"];

/** Mẫu cấm P: [tên, regex]. Phân biệt hoa thường trừ khi có cờ i. */
export const PATTERNS = [
  ...[
    "license_preflight",
    "LICENSE_REQUIRED",
    "LicenseRequired",
    "license_required",
    "FLASHTRANS_LICENSE_PUBKEY",
    "LICENSE_SIGNING_KEY",
    "/v1/license",
    "LicenseView",
    "LicenseStatus",
    "DevLicenseInfo",
    "LicenseSection",
    "license_section",
    "DeviceLimitDialog",
    "LicenseDevNotice",
    "license\\.svelte",
    "license_commands",
    "mod license",
    "license::",
    "protocol::license",
    "check_license",
    "license_check",
    "device_banned",
    "invalid_lease",
    "activate-request",
    "activate-response",
    "lease\\.(json|sig|payload)",
    "FEATURE_",
    "has_feature",
    "models\\.pro",
    "SimPlan",
    "simulated_plan",
    "requires_pro",
    '"requires"\\s*:',
    "\\brequires\\??\\s*:",
    "\\.requires\\b",
    "pro-badge",
    "pro-locked",
    "\\.tag\\.pro\\b",
    "\\btag pro\\b",
    "pro_license",
    "license_activate",
    "requires_a_pro",
    "license\\.active\\b",
    "device_hash",
    "device_fp",
    "machine[-_]uid",
    "MachineId",
    "IOPlatformUUID",
    "MachineGuid",
    "/etc/machine-id",
    "set_support_email",
    "SUPPORT_EMAIL",
    "support_contact",
    "com\\.flashtrans\\.ai",
  ].map((p) => [p, new RegExp(p)]),
  ...[
    "\\blease\\b",
    "license[_ ]?key",
    "license core",
    "license record",
    "2580c8ba-d26e-4cae-b78b-195ec1d62c49",
  ].map((p) => [`(?i)${p}`, new RegExp(p, "i")]),
];

const looksBinary = (buf) => buf.subarray(0, 8000).includes(0);

/** Liệt kê mọi tệp của S dưới `root` (đường dẫn `/`, so với root). */
export function listScanned(root, extraExcluded = EXCLUDED) {
  const out = [];
  const walk = (abs) => {
    const rel = relative(root, abs).split(sep).join("/");
    if (!existsSync(abs)) return;
    const st = statSync(abs);
    if (st.isDirectory()) {
      if (SKIP_DIRS.has(rel.split("/").pop())) return;
      for (const n of readdirSync(abs)) walk(join(abs, n));
      return;
    }
    if (
      extraExcluded.includes(rel) ||
      SKIP_PREFIX.some((p) => rel.startsWith(p)) ||
      st.size > 20 * 1024 * 1024
    )
      return;
    out.push(rel);
  };
  for (const r of SCAN_ROOTS) walk(join(root, r));
  return out.sort();
}

/** Mọi lần khớp: { file, line, pattern }. */
export function scan(root, files = listScanned(root)) {
  const hits = [];
  for (const rel of files) {
    const buf = readFileSync(join(root, rel));
    if (looksBinary(buf)) continue;
    buf
      .toString("utf8")
      .split(/\r?\n/)
      .forEach((line, i) => {
        for (const [name, re] of PATTERNS)
          if (re.test(line)) hits.push({ file: rel, line: i + 1, pattern: name });
      });
  }
  return hits;
}

export function loadAllow(root = CLIENT) {
  return JSON.parse(readFileSync(join(root, "scripts/no-license.allow.json"), "utf8")).entries;
}

/** Lỗi sau khi trừ mục A; mục A không khớp chỗ nào cũng là lỗi. */
export function violations(root, allow) {
  const hits = scan(root);
  const used = new Set();
  const bad = hits.filter((h) => {
    const k = allow.findIndex((a) => a.pattern === h.pattern && h.file.startsWith(a.path));
    if (k >= 0) used.add(k);
    return k < 0;
  });
  const stale = allow.filter((_, k) => !used.has(k));
  return { bad, stale };
}

describe("SPEC-055 no license in client/", () => {
  it("AC-055-08: no pattern of P matches in S (except allow-list entries); every allow entry still matches", () => {
    const allow = loadAllow();
    for (const a of allow) {
      expect(["data-license", "model-license"]).toContain(a.group);
      expect(a.reason?.length).toBeGreaterThan(3);
    }
    const { bad, stale } = violations(CLIENT, allow);
    const msg = bad.map((h) => `${h.file}:${h.line} ${h.pattern}`).join("\n");
    expect(msg).toBe("");
    expect(stale).toEqual([]);
  });

  it("AC-055-08: a temporary file holding a banned string makes the scan red; the exclusions are exactly 2 files", () => {
    expect(EXCLUDED).toEqual(["scripts/no-license.test.mjs", "scripts/no-license.allow.json"]);
    const tmp = mkdtempSync(join(tmpdir(), "nolic-"));
    try {
      mkdirSync(join(tmp, "src"), { recursive: true });
      writeFileSync(join(tmp, "src/a.rs"), `fn x() { ${["license", "preflight"].join("_")}(); }\n`);
      const { bad } = violations(tmp, []);
      expect(bad).toEqual([{ file: "src/a.rs", line: 1, pattern: "license_preflight" }]);
      // An allow entry with the same pattern and path silences exactly that hit.
      const ok = violations(tmp, [
        { pattern: "license_preflight", path: "src/a.rs", reason: "test", group: "data-license" },
      ]);
      expect(ok.bad).toEqual([]);
      expect(ok.stale).toEqual([]);
      // A stale entry is reported.
      expect(
        violations(tmp, [{ pattern: "device_fp", path: "src/a.rs", reason: "x", group: "data-license" }])
          .stale,
      ).toHaveLength(1);
    } finally {
      rmSync(tmp, { recursive: true, force: true });
    }
  });

  it("AC-055-08: the scanner and its allow file are outside S; other files of scripts/ are inside", () => {
    const files = listScanned(CLIENT);
    for (const f of EXCLUDED) expect(files).not.toContain(f);
    expect(files).toContain("scripts/release/check-config.mjs");
    expect(files).toContain("src-tauri/src/lib.rs");
  });

  it("AC-055-09: the removed paths do not exist", () => {
    for (const rel of [
      "src-tauri/src/license",
      "src-tauri/src/license_commands.rs",
      "src/lib/license.svelte.ts",
      "src/lib/components/LicenseSection.svelte",
      "src/lib/components/DeviceLimitDialog.svelte",
      "src/lib/dev/LicenseDevNotice.svelte",
      "src-tauri/tests/license_gating.rs",
      "src/lib/components/license.test.ts",
      "crates/protocol/src/license.rs",
      "tests/manual/license.md",
      "contract/protocol/activate-request.json",
      "contract/protocol/activate-response.json",
      "contract/protocol/lease.json",
      "contract/protocol/lease.sig",
      "contract/protocol/lease.payload.json",
    ]) {
      expect(existsSync(join(CLIENT, rel)), rel).toBe(false);
    }
  });

  it("AC-055-12: no license / device-limit locale keys; labels of model / data licenses stay", () => {
    const loc = (l) => JSON.parse(readFileSync(join(CLIENT, `src/lib/i18n/locales/${l}.json`), "utf8"));
    const [vi, en, ja] = ["vi", "en", "ja"].map(loc);
    for (const [name, d] of Object.entries({ vi, en, ja })) {
      const bad = Object.keys(d).filter(
        (k) =>
          k.startsWith("license.") ||
          k.startsWith("license_section.") ||
          k.includes("deviceLimit") ||
          /pro_license|license_activate|license_key|requires_a_pro/.test(k),
      );
      expect(bad, name).toEqual([]);
    }
    // Missing / extra keys between locales (plural forms differ per language) are checked by the SPEC-030 tests.
    // Labels of model / data licenses stay.
    expect(vi["model_card.license"]).toBeTruthy();
    expect(vi["settings.data_sources_licenses"]).toBeTruthy();
  });

  it("AC-055-38: no machine-uid dependency in Cargo.toml or Cargo.lock", () => {
    const toml = readFileSync(join(CLIENT, "src-tauri/Cargo.toml"), "utf8");
    const lock = readFileSync(join(CLIENT, "Cargo.lock"), "utf8");
    expect(toml).not.toMatch(/machine-uid/);
    expect(lock).not.toMatch(/machine-uid/);
  });
});
