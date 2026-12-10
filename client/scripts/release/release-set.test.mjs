// SPEC-022 §4.4 / §4.6 — tên file, checksum, manifest, downloads.json, nội dung release.
import { describe, expect, it } from "vitest";
import { makeSums, sha256, verifySums } from "./checksums.mjs";
import { PLATFORMS, checkReleaseSet, expectedNames, planRename } from "./naming.mjs";
import { unsignedPlatforms } from "./gather-release.mjs";

const V = "0.2.0";
const signedSet = () => {
  const names = [];
  for (const p of PLATFORMS) {
    const e = expectedNames(V, p);
    names.push(...e.files, `${e.update}.sig`);
  }
  return names;
};

describe("AC-022-23 file names", () => {
  it("AC-022-23: exact canonical names, matching the landing page", () => {
    expect(signedSet().sort()).toEqual(
      [
        "FlashTransAI_0.2.0_aarch64.app.tar.gz",
        "FlashTransAI_0.2.0_aarch64.app.tar.gz.sig",
        "FlashTransAI_0.2.0_aarch64.dmg",
        "FlashTransAI_0.2.0_amd64.AppImage",
        "FlashTransAI_0.2.0_amd64.AppImage.sig",
        "FlashTransAI_0.2.0_amd64.deb",
        "FlashTransAI_0.2.0_x64-setup.exe",
        "FlashTransAI_0.2.0_x64-setup.exe.sig",
        "FlashTransAI_0.2.0_x64.app.tar.gz",
        "FlashTransAI_0.2.0_x64.app.tar.gz.sig",
        "FlashTransAI_0.2.0_x64.dmg",
      ].sort(),
    );
  });
  it("AC-022-23: a complete set passes; missing and unknown files fail", () => {
    expect(checkReleaseSet(V, signedSet())).toEqual([]);
    expect(
      checkReleaseSet(
        V,
        signedSet().filter((n) => !n.endsWith(".deb")),
      ).join(),
    ).toContain("thiếu file phát hành: FlashTransAI_0.2.0_amd64.deb");
    expect(checkReleaseSet(V, [...signedSet(), "notes.txt"]).join()).toContain("file lạ");
    expect(
      checkReleaseSet(
        V,
        signedSet().filter((n) => !n.endsWith(".sig")),
      ).length,
    ).toBe(4);
    expect(
      checkReleaseSet(
        V,
        signedSet().filter((n) => !n.endsWith(".sig")),
        {},
        false,
      ),
    ).toEqual([]);
  });
  it("AC-022-23: the two macOS update packages get distinct names; Tauri's raw names map to them", () => {
    const a = planRename(V, "macos-aarch64", [
      "FlashTransAI.app.tar.gz",
      "FlashTransAI.app.tar.gz.sig",
      "FlashTransAI_0.2.0_aarch64.dmg",
    ]);
    expect(a.problems).toEqual([]);
    expect(a.mapping.map((m) => m.to)).toEqual([
      "FlashTransAI_0.2.0_aarch64.app.tar.gz",
      "FlashTransAI_0.2.0_aarch64.app.tar.gz.sig",
      "FlashTransAI_0.2.0_aarch64.dmg",
    ]);
    expect(planRename(V, "macos-x86_64", ["FlashTransAI.app.tar.gz"]).mapping[0].to).toBe(
      "FlashTransAI_0.2.0_x64.app.tar.gz",
    );
    expect(planRename(V, "linux-x86_64", ["surprise.bin"]).problems.join()).toContain("file lạ");
  });
});

describe("AC-022-22 -unsigned suffix", () => {
  it("AC-022-22: -unsigned goes right before the extension, for dmg and exe only", () => {
    expect(expectedNames(V, "windows-x86_64", true).installer).toBe(
      "FlashTransAI_0.2.0_x64-setup-unsigned.exe",
    );
    expect(expectedNames(V, "macos-aarch64", true).installer).toBe("FlashTransAI_0.2.0_aarch64-unsigned.dmg");
    expect(expectedNames(V, "linux-x86_64", true).installer).toBe("FlashTransAI_0.2.0_amd64.AppImage");
    expect(expectedNames(V, "macos-x86_64", true).update).toBe("FlashTransAI_0.2.0_x64.app.tar.gz");
  });
  it("AC-022-22: a renamed unsigned set validates, and unsigned platforms are detected from names", () => {
    const names = signedSet()
      .filter((n) => !n.endsWith(".sig"))
      .map((n) =>
        n
          .replace("_aarch64.dmg", "_aarch64-unsigned.dmg")
          .replace("x64-setup.exe", "x64-setup-unsigned.exe")
          .replace("x64.msi", "x64-unsigned.msi"),
      );
    const unsigned = unsignedPlatforms(V, names);
    expect(unsigned).toEqual({ "macos-aarch64": true, "windows-x86_64": true });
    expect(checkReleaseSet(V, names, unsigned, false)).toEqual([]);
    const dl = planRename(V, "windows-x86_64", ["FlashTransAI_0.2.0_x64-setup.exe"], true);
    expect(dl.mapping[0].to).toBe("FlashTransAI_0.2.0_x64-setup-unsigned.exe");
  });
});

describe("AC-022-24 SHA256SUMS", () => {
  const files = { "b.deb": Buffer.from("bbb"), "a.dmg": Buffer.from("aaa") };
  it("AC-022-24: sha256sum format, sorted, every file listed", () => {
    const s = makeSums(files);
    expect(s).toBe(`${sha256(files["a.dmg"])}  a.dmg\n${sha256(files["b.deb"])}  b.deb\n`);
    expect(verifySums(s, files)).toEqual([]);
  });
  it("AC-022-24: mismatch, missing line, missing file and malformed lines fail", () => {
    const s = makeSums(files);
    expect(verifySums(s, { ...files, "a.dmg": Buffer.from("tampered") }).join()).toContain(
      "a.dmg: sha256 không khớp",
    );
    expect(verifySums(s, { ...files, "c.exe": Buffer.from("c") }).join()).toContain(
      "c.exe: không có trong SHA256SUMS",
    );
    expect(verifySums(s, { "a.dmg": files["a.dmg"] }).join()).toContain("b.deb: có trong SHA256SUMS");
    expect(verifySums("garbage\n", files).join()).toContain("sai định dạng");
  });
});

// ---- manifest ------------------------------------------------------------------------------
