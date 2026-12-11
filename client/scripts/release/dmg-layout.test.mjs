// SPEC-022 §4.14 — bố cục cửa sổ .dmg: AppleScript của Tauri phải chạy trên CI, post-build kiểm kết quả trong .dmg.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const here = import.meta.dirname;
const BUILD = readFileSync(join(here, "build-bundle.sh"), "utf8");
const POST = readFileSync(join(here, "post-build.sh"), "utf8");

describe("SPEC-022 §4.14 .dmg layout", () => {
  it("AC-022-69: macOS builds set TAURI_BUNDLER_DMG_IGNORE_CI so the Finder layout step is not skipped on CI", () => {
    expect(BUILD).toMatch(/if \[ "\$OS" = "macos" \]; then export TAURI_BUNDLER_DMG_IGNORE_CI=true; fi/);
    // set before the tauri build call
    expect(BUILD.indexOf("TAURI_BUNDLER_DMG_IGNORE_CI")).toBeLessThan(BUILD.indexOf("pnpm tauri build"));
  });
  it("AC-022-70: post-build fails when the mounted .dmg lacks the background, .DS_Store or the Applications link", () => {
    const mount = POST.indexOf('hdiutil attach -nobrowse -readonly -noverify -mountpoint "$MNT"');
    const detach = POST.indexOf('hdiutil detach "$MNT"', mount);
    const block = POST.slice(mount, detach);
    expect(block).toContain('[ -f "$MNT/.background/background.tiff" ] || {');
    expect(block).toContain('[ -f "$MNT/.DS_Store" ] || {');
    expect(block).toContain('[ "$(readlink "$MNT/Applications")" = "/Applications" ] || {');
    expect(block.match(/AC-022-70\)" >&2; exit 1; }/g)).toHaveLength(3);
  });
  it("AC-022-70: the layout checks apply only to the unsigned (Tauri-built) .dmg; the signed hdiutil path is not failed", () => {
    const mount = POST.indexOf('hdiutil attach -nobrowse -readonly -noverify -mountpoint "$MNT"');
    const block = POST.slice(mount, POST.indexOf('hdiutil detach "$MNT"', mount));
    const gate = block.indexOf('if [ "$UNSIGNED" = true ]; then');
    expect(gate).toBeGreaterThan(-1);
    expect(block.indexOf(".background/background.tiff")).toBeGreaterThan(gate);
    expect(block.indexOf('"$MNT/.DS_Store"')).toBeGreaterThan(gate);
    expect(block.indexOf('readlink "$MNT/Applications"')).toBeLessThan(gate); // both paths have the link
  });
});
