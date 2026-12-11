// SPEC-043 AC-043-05, AC-043-06: the release has no Develop menu (executable + build config).
import { VCRT_NOTICE, VCRT_REQUIRED } from "./vcrt.mjs";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { checkDevTools as checkExe } from "./inspect-bundle.mjs";
import { checkDevTools, checkDevToolsRepo } from "./check-dev-tools.mjs";
import { DEV_EXE_MARKERS } from "./dev-markers.mjs";
import { runChecks } from "./release-check.mjs";

const here = dirname(fileURLToPath(import.meta.url));

/** A complete fake Windows package, the main exe holding `exeBytes`. */
function fakePackage(exeBytes) {
  const dir = mkdtempSync(join(tmpdir(), "ftai-inspect-"));
  mkdirSync(join(dir, "app"), { recursive: true });
  writeFileSync(join(dir, "app", "flashtrans-ai.exe"), exeBytes);
  writeFileSync(join(dir, "app", "llama-server.exe"), "x");
  writeFileSync(join(dir, "app", "LICENSE-llama.cpp"), "x");
  for (const d of [...VCRT_REQUIRED, VCRT_NOTICE]) writeFileSync(join(dir, "app", d), "x");
  return dir;
}
const inspect = (dir) =>
  spawnSync(process.execPath, [join(here, "inspect-bundle.mjs"), "windows", dir], { encoding: "utf8" });

describe("AC-043-05: inspect-bundle looks for Develop-menu strings in the main executable", () => {
  for (const marker of DEV_EXE_MARKERS) {
    it(`AC-043-05: ${marker} in flashtrans-ai.exe → exit ≠ 0 with the string and the path`, () => {
      const dir = fakePackage(
        Buffer.concat([Buffer.from("MZ....."), Buffer.from(marker), Buffer.from("....")]),
      );
      try {
        const r = inspect(dir);
        expect(r.status).not.toBe(0);
        expect(r.stderr).toContain(marker);
        expect(r.stderr).toContain("app/flashtrans-ai.exe");
      } finally {
        rmSync(dir, { recursive: true, force: true });
      }
    });
  }

  it("AC-043-05: a clean executable → exit 0", () => {
    const dir = fakePackage(Buffer.from("MZ plain release executable"));
    try {
      const r = inspect(dir);
      expect(r.stderr).toBe("");
      expect(r.status).toBe(0);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  it("AC-043-05: the pure check reports every marker and ignores other files", () => {
    const files = {
      "a/flashtrans-ai": Buffer.from(DEV_EXE_MARKERS.join(" ")),
      "a/other.bin": Buffer.from("ftai-dev-tools-v1"),
    };
    const problems = checkExe("linux", Object.keys(files), (r) => files[r]);
    expect(problems).toHaveLength(DEV_EXE_MARKERS.length);
    expect(problems.every((p) => p.startsWith("a/flashtrans-ai:"))).toBe(true);
  });
});

describe("AC-043-06: release:check guards the build config", () => {
  const good = {
    cargoToml: '[profile.release]\nlto = true\npanic = "abort"\n',
    buildScripts: { "scripts/release/build-bundle.sh": "pnpm tauri build --target x --bundles app\n" },
    libRs: "pub mod copy;\n#[cfg(debug_assertions)]\npub mod dev_tools;\npub mod dictionary;\n",
    devMod: "#![cfg(debug_assertions)]\n//! docs\n",
  };
  const has = (input, re) => expect(checkDevTools(input).join("\n")).toMatch(re);

  it("AC-043-06: a correct tree has no problem", () => {
    expect(checkDevTools(good)).toEqual([]);
  });
  it("AC-043-06: (a) debug-assertions in [profile.release]", () => {
    has({ ...good, cargoToml: "[profile.release]\ndebug-assertions = true\n" }, /debug-assertions/);
    expect(checkDevTools({ ...good, cargoToml: "[profile.dev]\ndebug-assertions = true\n" })).toEqual([]);
  });
  it("AC-043-06: (b) tauri build --debug in a release build script", () => {
    has(
      {
        ...good,
        buildScripts: { "scripts/release/build-bundle.sh": "pnpm tauri build --debug --bundles app" },
      },
      /build-bundle\.sh.*--debug/,
    );
  });
  it("AC-043-06: (c) CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS in a release build script", () => {
    has(
      {
        ...good,
        buildScripts: {
          "scripts/release/build-signed.sh": "export CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true",
        },
      },
      /CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS/,
    );
  });
  it("AC-043-06: (d) `mod dev_tools;` without the cfg line right above", () => {
    has({ ...good, libRs: "pub mod copy;\npub mod dev_tools;\n" }, /thiếu #\[cfg\(debug_assertions\)\]/);
    has({ ...good, libRs: "#[cfg(debug_assertions)]\npub mod copy;\npub mod dev_tools;\n" }, /thiếu #\[cfg/);
    has({ ...good, libRs: "pub mod copy;\n" }, /không thấy `mod dev_tools;`/);
  });
  it("AC-043-06: (e) dev_tools/mod.rs must start with the inner cfg attribute", () => {
    has(
      { ...good, devMod: "//! docs\npub mod settings;\n" },
      /không mở đầu bằng #!\[cfg\(debug_assertions\)\]/,
    );
  });
  it("AC-043-06: (f) the real tree passes, offline and within 30 s", () => {
    const t = Date.now();
    expect(checkDevToolsRepo()).toEqual([]);
    expect(runChecks().problems.filter((p) => p.startsWith("[dev_tools]"))).toEqual([]);
    expect(Date.now() - t).toBeLessThan(30_000);
  });
});
