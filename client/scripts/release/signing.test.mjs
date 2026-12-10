// SPEC-022 §4.3 — ký số: trạng thái, codesign, notarytool, Windows, chữ ký updater.
import { generateKeyPairSync, sign, createHash, randomBytes } from "node:crypto";
import { writeFileSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { describe, expect, it } from "vitest";
import {
  SIGNING_KINDS,
  checkCodesignOutput,
  macUnsigned,
  parseNotarytool,
  signingStatus,
  statusTable,
  windowsFilesToSign,
  winUnsigned,
} from "./signing.mjs";
import { verifyMinisign } from "./verify-updater-sig.mjs";

const full = (kind) => Object.fromEntries(SIGNING_KINDS[kind].map((n) => [n, "x"]));

describe("AC-022-20/21 signing status", () => {
  it("AC-022-20: everything missing → unsigned with the missing secret names, no throw", () => {
    const st = signingStatus({});
    for (const k of Object.keys(SIGNING_KINDS)) {
      expect(st[k].status).toBe("unsigned");
      expect(st[k].missing).toEqual(SIGNING_KINDS[k]);
    }
    expect(statusTable(st)).toContain("CHƯA KÝ");
  });
  it("AC-022-20: a full set → signed, per kind", () => {
    const st = signingStatus({ ...full("apple_sign"), ...full("tauri_updater") });
    expect(st.apple_sign).toEqual({ status: "signed", missing: [] });
    expect(st.tauri_updater.status).toBe("signed");
    expect(st.windows_authenticode.status).toBe("unsigned");
  });
  it("AC-022-21: a partial set counts as missing and names what is absent", () => {
    const env = { ...full("apple_sign"), APPLE_CERTIFICATE_PASSWORD: "" };
    const st = signingStatus(env);
    expect(st.apple_sign).toEqual({ status: "unsigned", missing: ["APPLE_CERTIFICATE_PASSWORD"] });
    expect(signingStatus({ APPLE_CERTIFICATE: "x" }).apple_sign.missing).toContain("APPLE_TEAM_ID");
    expect(signingStatus({ APPLE_CERTIFICATE_PASSWORD: "   " }).apple_sign.missing).toContain(
      "APPLE_CERTIFICATE_PASSWORD",
    );
  });
  it("AC-022-21: the CLI refuses to run a signing tool with an incomplete set (exit ≠ 0)", () => {
    const run = (env) =>
      spawnSync(process.execPath, [join(import.meta.dirname, "signing.mjs"), "--is-signed", "apple_sign"], {
        env,
        encoding: "utf8",
      });
    expect(run({ APPLE_CERTIFICATE: "x" }).status).toBe(1);
    expect(run(full("apple_sign")).status).toBe(0);
  });
  it("AC-022-22: macOS needs both signing and notarization, Windows needs Authenticode", () => {
    const sign = signingStatus(full("apple_sign"));
    expect(macUnsigned(sign)).toBe(true);
    expect(macUnsigned(signingStatus({ ...full("apple_sign"), ...full("apple_notarize") }))).toBe(false);
    expect(winUnsigned(signingStatus({}))).toBe(true);
    expect(winUnsigned(signingStatus(full("windows_authenticode")))).toBe(false);
  });
});

describe("AC-022-14 codesign output", () => {
  const GOOD = `Executable=/x/llama-server
Identifier=llama-server
Format=Mach-O thin (arm64)
CodeDirectory v=20500 size=1000 flags=0x10000(runtime) hashes=30+2 location=embedded
Authority=Developer ID Application: Ten Cong Ty (ABCDE12345)
Authority=Developer ID Certification Authority
Timestamp=Nov 20, 2026 at 10:00:00
TeamIdentifier=ABCDE12345
`;
  it("AC-022-14: Developer ID + runtime + timestamp passes", () => {
    expect(checkCodesignOutput("llama-server", GOOD)).toEqual([]);
  });
  it("AC-022-14: missing runtime flag, timestamp, wrong authority and ad-hoc each fail", () => {
    expect(checkCodesignOutput("a.dylib", GOOD.replace("(runtime)", "(none)")).join()).toContain("runtime");
    expect(checkCodesignOutput("a.dylib", GOOD.replace(/Timestamp=.*\n/, "")).join()).toContain("timestamp");
    expect(
      checkCodesignOutput("a.dylib", GOOD.replace("Developer ID Application", "Apple Development")).join(),
    ).toContain("Developer ID Application");
    expect(checkCodesignOutput("a.dylib", "flags=0x2(adhoc)\nSignature=adhoc\n").join()).toContain("ad-hoc");
  });
});

describe("AC-022-17 notarytool status", () => {
  it("AC-022-17: Accepted passes; Invalid, In Progress (timeout) and garbage fail with a reason", () => {
    expect(parseNotarytool('{"id":"1","status":"Accepted"}').ok).toBe(true);
    expect(parseNotarytool('{"status":"Invalid","message":"The binary is not signed"}').reason).toContain(
      "not signed",
    );
    expect(parseNotarytool('{"status":"In Progress"}').reason).toContain("quá thời gian");
    expect(parseNotarytool("Error: timeout").ok).toBe(false);
  });
});

describe("AC-022-18 Windows files to sign", () => {
  it("AC-022-18: installer, main exe, llama-server and every dll — not the uninstaller", () => {
    const list = windowsFilesToSign(
      [
        "flashtrans-ai.exe",
        "llama-server.exe",
        "ggml-cpu-haswell.dll",
        "ggml.dll",
        "readme.txt",
        "uninstall.exe",
      ],
      "FlashTransAI_0.2.0_x64-setup.exe",
    );
    expect(list).toEqual([
      "FlashTransAI_0.2.0_x64-setup.exe",
      "flashtrans-ai.exe",
      "ggml-cpu-haswell.dll",
      "ggml.dll",
      "llama-server.exe",
    ]);
  });
  it("AC-022-18: the .msi is signed too, alongside the NSIS installer", () => {
    const list = windowsFilesToSign(
      ["llama-server.exe", "ggml.dll"],
      ["FlashTransAI_0.2.0_x64-setup.exe", "FlashTransAI_0.2.0_x64.msi"],
    );
    expect(list).toContain("FlashTransAI_0.2.0_x64.msi");
    expect(list).toContain("FlashTransAI_0.2.0_x64-setup.exe");
    expect(list).toContain("llama-server.exe");
  });
});

// ---- AC-022-19: minisign fixtures generated at test time (no real key anywhere) ------------
function minisign(data, { keyId = randomBytes(8), prehash = true } = {}) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const rawPub = publicKey.export({ format: "der", type: "spki" }).subarray(12);
  const msg = prehash ? createHash("blake2b512").update(data).digest() : data;
  const sig = sign(null, msg, privateKey);
  const trusted = "timestamp:1\tfile:test";
  const global = sign(null, Buffer.concat([sig, Buffer.from(trusted)]), privateKey);
  const sigText = [
    "untrusted comment: signature from test key",
    Buffer.concat([Buffer.from(prehash ? "ED" : "Ed"), keyId, sig]).toString("base64"),
    `trusted comment: ${trusted}`,
    global.toString("base64"),
    "",
  ].join("\n");
  const pubText = [
    "untrusted comment: minisign public key: TEST",
    Buffer.concat([Buffer.from("Ed"), keyId, rawPub]).toString("base64"),
    "",
  ].join("\n");
  return { sigB64: Buffer.from(sigText).toString("base64"), pubB64: Buffer.from(pubText).toString("base64") };
}

describe("AC-022-19 updater signature", () => {
  const data = Buffer.from("fake app.tar.gz contents");
  it("AC-022-19: a signature made with the matching key verifies (prehashed and legacy)", () => {
    const a = minisign(data);
    expect(verifyMinisign(data, a.sigB64, a.pubB64)).toEqual({ ok: true, reason: "ok" });
    const legacy = minisign(data, { prehash: false });
    expect(verifyMinisign(data, legacy.sigB64, legacy.pubB64).ok).toBe(true);
  });
  it("AC-022-19: wrong key, tampered file and garbage are rejected", () => {
    const a = minisign(data);
    const b = minisign(data);
    expect(verifyMinisign(data, a.sigB64, b.pubB64).ok).toBe(false);
    expect(verifyMinisign(Buffer.from("tampered"), a.sigB64, a.pubB64).reason).toContain("không khớp");
    expect(verifyMinisign(data, "###", a.pubB64).ok).toBe(false);
    expect(verifyMinisign(data, a.sigB64, "").ok).toBe(false);
  });
  it("AC-022-19: the CLI exits ≠ 0 on a missing .sig or a wrong key", () => {
    const dir = mkdtempSync(join(tmpdir(), "usig-"));
    const f = join(dir, "pkg.tar.gz");
    writeFileSync(f, data);
    const a = minisign(data);
    const b = minisign(data);
    const cli = (env, ...args) =>
      spawnSync(process.execPath, [join(import.meta.dirname, "verify-updater-sig.mjs"), ...args], {
        env,
        encoding: "utf8",
      });
    expect(cli({ FLASHTRANS_UPDATER_PUBKEY: a.pubB64 }, f).status).toBe(1); // no .sig yet
    writeFileSync(`${f}.sig`, a.sigB64);
    expect(cli({ FLASHTRANS_UPDATER_PUBKEY: a.pubB64 }, f).status).toBe(0);
    expect(cli({ FLASHTRANS_UPDATER_PUBKEY: b.pubB64 }, f).status).toBe(1);
    expect(readFileSync(`${f}.sig`, "utf8")).toBe(a.sigB64);
  });
});
