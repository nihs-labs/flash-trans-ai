// SPEC-022 §4.1 — phiên bản, cấu hình đóng gói, icon, biến build.
import { existsSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { checkBuildEnv } from "./check-env.mjs";
import {
  checkConfig,
  checkDmgLayout,
  DMG_LAYOUT,
  WIX_UPGRADE_CODE,
  checkConfigRepo,
  checkIcons,
  icnsSizes,
  icoSizes,
  mergeConfig,
} from "./check-config.mjs";
import { checkVersionRepo, checkVersions, readVersions } from "./check-version.mjs";
import { repoRoot } from "./common.mjs";

describe("AC-022-01 version agreement", () => {
  it("AC-022-01: lists every file and version when they differ from the tag", () => {
    const p = checkVersions("0.2.0", {
      "src-tauri/tauri.conf.json": "0.2.0",
      "src-tauri/Cargo.toml": "0.1.0",
      "package.json": null,
    });
    expect(p).toHaveLength(1);
    expect(p[0]).toContain("src-tauri/Cargo.toml: 0.1.0");
    expect(p[0]).toContain("package.json: (không đọc được)");
  });
  it("AC-022-01: passes when all agree; rejects a malformed tag", () => {
    const v = { a: "1.2.3", b: "1.2.3", c: "1.2.3" };
    expect(checkVersions("1.2.3", v)).toEqual([]);
    expect(checkVersions(null, v)[0]).toContain("không hợp lệ");
  });
  it("AC-022-01: the repo itself is consistent", () => {
    // The repo's own version (whatever it is now) must agree across the three files.
    const current = readVersions(repoRoot)["src-tauri/tauri.conf.json"];
    expect(checkVersionRepo(`v${current}`, repoRoot)).toEqual([]);
  });
});

const good = () => ({
  base: {
    bundle: {
      createUpdaterArtifacts: true,
      macOS: {
        minimumSystemVersion: "12.0",
        hardenedRuntime: true,
        entitlements: "entitlements.plist",
        dmg: structuredClone(DMG_LAYOUT),
      },
      windows: {
        nsis: { installMode: "currentUser" },
        webviewInstallMode: { type: "embedBootstrapper" },
        wix: { upgradeCode: WIX_UPGRADE_CODE, language: "en-US" },
      },
      linux: { deb: { depends: ["libwebkit2gtk-4.1-0", "libgtk-3-0", "libayatana-appindicator3-1"] } },
    },
  },
  macos: { bundle: { targets: ["app", "dmg"] } },
  windows: { bundle: { targets: ["nsis"] } },
  linux: { bundle: { targets: ["appimage", "deb"] } },
});
const PLIST = '<plist version="1.0"><dict/></plist>';

describe("AC-022-03..06 packaging config", () => {
  it("AC-022-03: exact formats per OS and createUpdaterArtifacts", () => {
    expect(checkConfig(good(), PLIST)).toEqual([]);
    const missing = good();
    missing.macos.bundle.targets = ["app"];
    expect(checkConfig(missing, PLIST).join()).toMatch(/macos.*thiếu dmg/);
    // SPEC-056 AC-056-44 (Q12(a)): Windows chỉ NSIS — thiếu nsis hoặc thừa msi là lỗi.
    const withMsi = good();
    withMsi.windows.bundle.targets = ["nsis", "msi"];
    expect(checkConfig(withMsi, PLIST).join()).toMatch(/windows.*thừa msi/);
    const noNsis = good();
    noNsis.windows.bundle.targets = ["msi"];
    expect(checkConfig(noNsis, PLIST).join()).toMatch(/windows.*thiếu nsis/);
    const extra = good();
    extra.windows.bundle.targets = ["nsis", "app"];
    expect(checkConfig(extra, PLIST).join()).toMatch(/windows.*thừa app/);
    const noUpd = good();
    noUpd.base.bundle.createUpdaterArtifacts = false;
    expect(checkConfig(noUpd, PLIST).join()).toContain("createUpdaterArtifacts");
  });
  it("AC-022-04: macOS minimum version, hardened runtime, entitlements allow-list", () => {
    const c = good();
    c.base.bundle.macOS.minimumSystemVersion = "10.15";
    c.base.bundle.macOS.hardenedRuntime = false;
    const p = checkConfig(c, PLIST).join("\n");
    expect(p).toContain('"12.0"');
    expect(p).toContain("hardenedRuntime");
    const bad = "<dict><key>com.apple.security.cs.allow-jit</key><true/></dict>";
    expect(checkConfig(good(), bad).join()).toContain("com.apple.security.cs.allow-jit");
    expect(checkConfig(good(), null).join()).toContain("không tồn tại");
  });
  it("AC-022-68: .dmg window layout (background, size, icon positions) is set; the repo's background file exists", () => {
    const c = good();
    delete c.base.bundle.macOS.dmg.background;
    c.base.bundle.macOS.dmg.appPosition = { x: 0, y: 0 };
    const p = checkConfig(c, PLIST).join("\n");
    expect(p).toContain("dmg.background");
    expect(p).toContain("dmg.appPosition");
    expect(checkDmgLayout(undefined)).toHaveLength(4);
    expect(checkConfigRepo(repoRoot)).toEqual([]);
    expect(existsSync(join(repoRoot, "src-tauri", DMG_LAYOUT.background))).toBe(true);
  });
  it("AC-022-05: NSIS currentUser and the chosen WebView2 mode", () => {
    const c = good();
    c.base.bundle.windows.nsis.installMode = "perMachine";
    c.base.bundle.windows.webviewInstallMode = { type: "offlineInstaller" };
    const p = checkConfig(c, PLIST).join("\n");
    expect(p).toContain("currentUser");
    expect(p).toContain("embedBootstrapper");
  });
  it("AC-022-06: .deb must depend on WebKitGTK, GTK and the tray library", () => {
    const c = good();
    c.base.bundle.linux.deb.depends = ["libgtk-3-0"];
    const p = checkConfig(c, PLIST).join("\n");
    expect(p).toContain("libwebkit2gtk-4.1-0");
    expect(p).toContain("libayatana-appindicator3-1");
    expect(p).not.toContain("libgtk-3-0");
  });
  it("AC-022-03: platform file merges over the base (arrays replaced)", () => {
    expect(mergeConfig({ a: { b: [1, 2], c: 1 } }, { a: { b: [3] } })).toEqual({ a: { b: [3], c: 1 } });
  });
  it("AC-022-03: the repo's real packaging config passes", () => {
    expect(checkConfigRepo(repoRoot)).toEqual([]);
  });
});

// --- icon fixtures generated at test time -------------------------------------------
function icns(types) {
  const entries = types.map((t) => {
    const b = Buffer.alloc(8 + 4);
    b.write(t, 0, "latin1");
    b.writeUInt32BE(12, 4);
    return b;
  });
  const head = Buffer.alloc(8);
  head.write("icns", 0, "latin1");
  head.writeUInt32BE(8 + entries.length * 12, 4);
  return Buffer.concat([head, ...entries]);
}
function ico(sizes) {
  const head = Buffer.alloc(6);
  head.writeUInt16LE(1, 2);
  head.writeUInt16LE(sizes.length, 4);
  const dir = sizes.map((s) => {
    const e = Buffer.alloc(16);
    e[0] = s === 256 ? 0 : s;
    e[1] = s === 256 ? 0 : s;
    return e;
  });
  return Buffer.concat([head, ...dir]);
}
const ALL_ICNS = ["icp4", "icp5", "icp6", "ic07", "ic08", "ic09", "ic10", "ic11", "ic12", "ic13", "ic14"];

describe("AC-022-07 icons", () => {
  const list = ["icons/icon.icns", "icons/icon.ico", "icons/32x32.png"];
  it("AC-022-07: full icon set passes", () => {
    expect(
      checkIcons(list, { "icons/icon.icns": icns(ALL_ICNS), "icons/icon.ico": ico([16, 24, 32, 48, 256]) }),
    ).toEqual([]);
  });
  it("AC-022-07: names the file and the missing sizes", () => {
    const p = checkIcons(list, {
      "icons/icon.icns": icns(["ic07", "ic08"]),
      "icons/icon.ico": ico([16, 32, 256]),
    }).join("\n");
    expect(p).toContain("icons/icon.icns: thiếu kích thước 16, 32, 64, 512, 1024 px");
    expect(p).toContain("icons/icon.ico: thiếu kích thước 24, 48 px");
  });
  it("AC-022-07: header parsers read sizes", () => {
    expect([...icnsSizes(icns(["ic09", "ic14"]))].sort((a, b) => a - b)).toEqual([512]);
    expect([...icoSizes(ico([16, 256]))].sort((a, b) => a - b)).toEqual([16, 256]);
  });
  it("AC-022-07: an unreadable icon file is reported", () => {
    expect(checkIcons(list, {}).join()).toContain("không đọc được");
  });
});

describe("SPEC-056 build variables (AC-056-06)", () => {
  it("AC-056-06: no variable set passes; the release repo must be the fixed one", () => {
    expect(checkBuildEnv({})).toEqual([]);
    expect(checkBuildEnv({ FLASHTRANS_RELEASE_REPO: "nihs-labs/flash-trans-ai" })).toEqual([]);
    expect(checkBuildEnv({ FLASHTRANS_RELEASE_REPO: "x/y" }).join()).toContain("FLASHTRANS_RELEASE_REPO");
    expect(checkBuildEnv({ FLASHTRANS_MANIFEST_BASE: "http://127.0.0.1:1/" }).join()).toContain(
      "FLASHTRANS_MANIFEST_BASE",
    );
  });
});
