// SPEC-022 AC-022-38 / AC-022-34 / AC-022-20, SPEC-056 AC-056-06 / 18 / 19 — phần của client.
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { describe, expect, it } from "vitest";
import {
  RELEASE_REPO,
  RETIRED,
  checkBuildEnv,
  checkPublicKeys,
  effectiveKeyEnv,
  loadReleaseKeys,
  loadTestKeys,
} from "./check-env.mjs";
import { repoRoot } from "./common.mjs";
import { runChecks } from "./release-check.mjs";

const run = (env, args = []) =>
  spawnSync(process.execPath, [join(repoRoot, "scripts/release/release-check.mjs"), ...args], {
    cwd: repoRoot,
    env: { PATH: process.env.PATH, ...env },
    encoding: "utf8",
  });

/** Khoa updater dang minisign (base64 cua tep .pub) cho 32 byte khoa. */
const minisignPub = (key32) => {
  const raw = Buffer.concat([Buffer.from("Ed"), Buffer.alloc(8, 1), key32]);
  return Buffer.from(`untrusted comment: minisign public key\n${raw.toString("base64")}\n`).toString(
    "base64",
  );
};
const fakeKey = (n) => Buffer.alloc(32, n);
const idKey = (b) => `rel:${b.toString("base64")}`;

describe("AC-022-38 pnpm release:check", () => {
  it("AC-022-38: wired into package.json", () => {
    const pkg = JSON.parse(readFileSync(join(repoRoot, "package.json"), "utf8"));
    expect(pkg.scripts["release:check"]).toContain("release-check.mjs");
  });
  it("AC-022-38: passes without keys, finishes within 30 s and opens no sockets", () => {
    const t0 = Date.now();
    const { problems } = runChecks(repoRoot, { env: {} });
    expect(problems).toEqual([]);
    expect(Date.now() - t0).toBeLessThan(30_000);
    for (const f of ["release-check.mjs", "check-version.mjs", "check-config.mjs", "check-env.mjs"]) {
      expect(readFileSync(join(import.meta.dirname, f), "utf8"), f).not.toMatch(
        /\bfetch\(|node:https?|node:net|node:dgram/,
      );
    }
  });
  it("AC-022-38: the CLI exits 0 with a stripped environment (no keys, no URLs)", () => {
    const r = run({});
    expect(r.status, r.stderr).toBe(0);
  });
});

describe("SPEC-056 release:check (AC-056-06, 18, 19)", () => {
  it("AC-056-06: another repo, a manifest base or any retired variable fails and names the variable", () => {
    const cases = [
      ["FLASHTRANS_RELEASE_REPO", "someone/else"],
      ["FLASHTRANS_MANIFEST_BASE", "http://127.0.0.1:9/"],
      ...RETIRED.env.map((n) => [n, "x"]),
    ];
    for (const [name, value] of cases) {
      const r = run({ [name]: value });
      expect(r.status, name).not.toBe(0);
      expect(r.stderr, name).toContain(name);
    }
    expect(checkBuildEnv({ FLASHTRANS_RELEASE_REPO: RELEASE_REPO })).toEqual([]);
  });
  it("AC-056-06: the check-env source holds no literal retired variable (read from retired-names.json)", () => {
    const src = readFileSync(join(import.meta.dirname, "check-env.mjs"), "utf8");
    for (const n of RETIRED.env) expect(src).not.toContain(n);
  });
  it("AC-056-18: a public key equal to a TEST key fails, naming variable and key file", () => {
    const t = loadTestKeys(repoRoot);
    expect(t.length).toBeGreaterThan(0);
    const conf = { plugins: { updater: { pubkey: minisignPub(fakeKey(7)) } } };
    const good = {
      FLASHTRANS_CATALOG_PUBKEYS: idKey(fakeKey(5)),
      FLASHTRANS_CONTENT_PUBKEYS: idKey(fakeKey(6)),
    };
    expect(checkPublicKeys(good, conf, t)).toEqual([]);
    const p1 = checkPublicKeys({ ...good, FLASHTRANS_CATALOG_PUBKEYS: idKey(t[0].key) }, conf, t);
    expect(p1.join()).toContain("FLASHTRANS_CATALOG_PUBKEYS");
    expect(p1.join()).toContain(t[0].file);
    const p2 = checkPublicKeys({ ...good, FLASHTRANS_CONTENT_PUBKEYS: idKey(t[0].key) }, conf, t);
    expect(p2.join()).toContain("FLASHTRANS_CONTENT_PUBKEYS");
    const p3 = checkPublicKeys(good, { plugins: { updater: { pubkey: minisignPub(t[0].key) } } }, t);
    expect(p3.join()).toContain("plugins.updater.pubkey");
    expect(p3.join()).toContain(t[0].file);
  });
  it("AC-056-19: a missing key fails a release build; the recorded no-updater exception only covers the updater key", () => {
    const t = loadTestKeys(repoRoot);
    const conf = { plugins: { updater: { pubkey: minisignPub(fakeKey(7)) } } };
    const good = {
      FLASHTRANS_CATALOG_PUBKEYS: idKey(fakeKey(5)),
      FLASHTRANS_CONTENT_PUBKEYS: idKey(fakeKey(6)),
    };
    expect(checkPublicKeys({ ...good, FLASHTRANS_CATALOG_PUBKEYS: "" }, conf, t).join()).toContain(
      "FLASHTRANS_CATALOG_PUBKEYS",
    );
    expect(checkPublicKeys({ ...good, FLASHTRANS_CONTENT_PUBKEYS: "" }, conf, t).join()).toContain(
      "FLASHTRANS_CONTENT_PUBKEYS",
    );
    expect(checkPublicKeys(good, { plugins: { updater: { pubkey: "" } } }, t).join()).toContain(
      "plugins.updater.pubkey",
    );
    expect(
      checkPublicKeys(good, { plugins: { updater: { pubkey: "" } } }, t, { allowNoUpdater: true }),
    ).toEqual([]);
    // the CLI in release mode: catalog / content keys come from the committed file, so only the updater key is missing
    const r = run({}, ["--release"]);
    expect(r.status).not.toBe(0);
    expect(r.stderr).toContain("plugins.updater.pubkey");
    expect(r.stderr).not.toContain("FLASHTRANS_CATALOG_PUBKEYS");
    expect(run({ FLASHTRANS_ALLOW_NO_UPDATER: "1" }, ["--release"]).status).toBe(0);
  });
  it("AC-056-18: public keys come from the committed file; an env var only overrides; TEST keys in either are refused", () => {
    const file = loadReleaseKeys(repoRoot);
    expect(file.FLASHTRANS_CATALOG_PUBKEYS).toMatch(/^[\w-]+:[A-Za-z0-9+/]+=*$/);
    expect(effectiveKeyEnv({}, repoRoot).FLASHTRANS_CONTENT_PUBKEYS).toBe(file.FLASHTRANS_CONTENT_PUBKEYS);
    expect(effectiveKeyEnv({ FLASHTRANS_CONTENT_PUBKEYS: "x:y" }, repoRoot).FLASHTRANS_CONTENT_PUBKEYS).toBe(
      "x:y",
    );
    const t = loadTestKeys(repoRoot);
    const eff = effectiveKeyEnv({}, repoRoot);
    const conf = { plugins: { updater: { pubkey: minisignPub(fakeKey(7)) } } };
    expect(checkPublicKeys(eff, conf, t)).toEqual([]);
    // the committed keys are not the public TEST keys
    for (const k of t) expect(Object.values(file).join()).not.toContain(k.key.toString("base64"));
  });
  it("AC-056-18: the CLI fails when an environment key equals a TEST key", () => {
    const t = loadTestKeys(repoRoot)[0];
    const dir = mkdtempSync(join(tmpdir(), "rc-"));
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, "x"), "");
    const r = run({ FLASHTRANS_CATALOG_PUBKEYS: idKey(t.key) });
    expect(r.status).not.toBe(0);
    expect(r.stderr).toContain(t.file);
  });
});

describe("review hardening (AC-022-34 / 20)", () => {
  it("AC-022-34: sign-macos.sh writes the key files only under $RUNNER_TEMP", () => {
    const sh = readFileSync(join(repoRoot, "scripts/release/sign-macos.sh"), "utf8");
    expect(sh).toMatch(/WORK="\$\{RUNNER_TEMP:\?/);
    for (const v of ["KEYCHAIN", "CERT_P12", "API_KEY_P8"])
      expect(sh).toMatch(new RegExp(`^${v}="\\$WORK/`, "m"));
    expect(sh).not.toMatch(/<<<"\$APPLE_/); // no here-strings with secrets
  });
});
