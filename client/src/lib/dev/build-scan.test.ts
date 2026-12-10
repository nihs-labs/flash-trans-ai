// SPEC-043 AC-043-03 / AC-043-04: the production frontend bundle holds nothing of the Develop menu.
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
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { DEV_BUILD_MARKERS, findMarkers } from "../../../scripts/release/dev-markers.mjs";
import { devToolsFlag } from "../../../vite.dev-flag.js";

const BUILD = join(__dirname, "..", "..", "..", "build");

function walk(dir: string, out: string[] = []): string[] {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walk(p, out);
    else out.push(p);
  }
  return out;
}

/** Every (file, marker) pair found under `dir`. */
function scanForDevMarkers(dir: string): { file: string; marker: string }[] {
  const hits: { file: string; marker: string }[] = [];
  for (const file of walk(dir)) {
    for (const marker of findMarkers(readFileSync(file), DEV_BUILD_MARKERS)) {
      hits.push({ file: file.slice(dir.length + 1), marker });
    }
  }
  return hits;
}

describe("Develop menu is not in the production bundle (SPEC-043)", () => {
  it("AC-043-03: the scan finds a planted marker and names the file (so it is not an empty test)", () => {
    const dir = mkdtempSync(join(tmpdir(), "ftai-scan-"));
    try {
      mkdirSync(join(dir, "_app"), { recursive: true });
      writeFileSync(join(dir, "index.html"), "<html>clean</html>");
      writeFileSync(join(dir, "_app", "chunk.js"), 'const a="x";const b="ftai-dev-tools-v1";');
      expect(scanForDevMarkers(dir)).toEqual([
        { file: join("_app", "chunk.js"), marker: "ftai-dev-tools-v1" },
      ]);
      for (const marker of DEV_BUILD_MARKERS) {
        writeFileSync(join(dir, "extra.txt"), `..${marker}..`);
        expect(scanForDevMarkers(dir).some((h) => h.file === "extra.txt" && h.marker === marker)).toBe(true);
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  // `pnpm build` (first step of test:all) runs without TAURI_ENV_DEBUG.
  it.skipIf(!existsSync(BUILD))("AC-043-03: client/build/ has none of the Develop strings", () => {
    expect(scanForDevMarkers(BUILD)).toEqual([]);
  });

  it("AC-043-04: the build flag is true only for TAURI_ENV_DEBUG=true", () => {
    expect(devToolsFlag({ TAURI_ENV_DEBUG: "true" })).toBe(true);
    expect(devToolsFlag({})).toBe(false);
    expect(devToolsFlag({ TAURI_ENV_DEBUG: "false" })).toBe(false);
    expect(devToolsFlag({ TAURI_ENV_DEBUG: "1" })).toBe(false);
  });
});
