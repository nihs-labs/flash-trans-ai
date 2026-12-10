// SPEC-055 AC-055-16, AC-055-17: the release checks no longer know the license variable, and the main
// executable must not hold strings of the retired system. Strings are joined at run time.
import { describe, expect, it } from "vitest";
import { checkBuildEnv } from "./check-env.mjs";
import { MAIN_NAMES, checkNoRetiredStrings } from "./inspect-bundle.mjs";
import { RETIRED_EXE_STRINGS } from "./retired-strings.mjs";

const VAR = ["FLASHTRANS", "LICENSE", "PUBKEY"].join("_");
const ok = {};

describe("SPEC-055 release checks", () => {
  it("AC-055-16: check-env gives the same result whether or not the license variable is set, and never names it", () => {
    const a = checkBuildEnv(ok);
    const b = checkBuildEnv({ ...ok, [VAR]: "anything" });
    const c = checkBuildEnv({ ...ok, [VAR]: "" });
    expect(b).toEqual(a);
    expect(c).toEqual(a);
    const bad = checkBuildEnv({ FLASHTRANS_RELEASE_REPO: "x/y" });
    expect(bad.join("\n")).not.toContain(VAR);
    expect(bad.join("\n").toLowerCase()).not.toContain("license");
  });

  it("AC-055-17: a main executable holding any retired string is rejected, a clean one passes", () => {
    const name = MAIN_NAMES.windows[0];
    expect(RETIRED_EXE_STRINGS.length).toBeGreaterThanOrEqual(7);
    expect(checkNoRetiredStrings("windows", [name], () => Buffer.from("clean binary ..."))).toEqual([]);
    for (const s of RETIRED_EXE_STRINGS) {
      const p = checkNoRetiredStrings("windows", [name], () => Buffer.from(`xx${s}yy`));
      expect(p.length, s).toBe(1);
    }
    // other files are not inspected
    expect(
      checkNoRetiredStrings("windows", ["other.dll"], () => Buffer.from(RETIRED_EXE_STRINGS[0])),
    ).toEqual([]);
  });
});
