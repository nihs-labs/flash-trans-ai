// SPEC-055 AC-055-37: mọi manifest của client/ khai báo giấy phép GPL-3.0-or-later.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const CLIENT = join(dirname(fileURLToPath(import.meta.url)), "..");
const SPDX = "GPL-3.0-or-later";
const read = (rel) => readFileSync(join(CLIENT, rel), "utf8");

describe("AC-055-37: GPL-3.0-or-later in every manifest", () => {
  it("AC-055-37: package.json and tauri.conf.json bundle.license", () => {
    expect(JSON.parse(read("package.json")).license).toBe(SPDX);
    expect(JSON.parse(read("src-tauri/tauri.conf.json")).bundle.license).toBe(SPDX);
  });

  it("AC-055-37: the [package] of the app and of the three crates carries the license field", () => {
    for (const rel of [
      "src-tauri/Cargo.toml",
      "crates/protocol/Cargo.toml",
      "crates/jptext/Cargo.toml",
      "crates/contentpack/Cargo.toml",
    ]) {
      const pkg = read(rel)
        .split(/^\[/m)
        .find((s) => s.startsWith("package]"));
      expect(pkg, rel).toMatch(new RegExp(`^license\\s*=\\s*"${SPDX}"`, "m"));
    }
  });

  it("AC-055-37: cargo metadata reports the license for all 4 workspace packages", () => {
    const out = execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps", "--offline"], {
      cwd: CLIENT,
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    });
    const pkgs = JSON.parse(out).packages;
    expect(pkgs.map((p) => p.name).sort()).toEqual(
      ["flashtrans-ai", "flashtrans-contentpack", "flashtrans-jptext", "flashtrans-protocol"].sort(),
    );
    for (const p of pkgs) expect(p.license, p.name).toBe(SPDX);
  });
});
