// SPEC-028 AC-028-16 / 17 / 30 in every UI language (SPEC-030): the shared scenarios of layout.spec.ts
// run in vi / en / ja at device scale 1 and 2. Layout depends on CSS px only (AC-028-37), the scale
// factor still changes font rasterisation, so both are swept.
// Cost: vi keeps the full AC-028-16 grid (17 viewports); en / ja sweep the breakpoints plus the min / max
// widths (320, 639, 640, 899, 900, 1440 x H 373 / 560), which is where translated labels break layouts,
// to keep `test:layout` fast enough for CI (12 scenarios x 5 language/scale pairs x 2 browsers = 120 tests here).
// Measured: `playwright test` (all of tests/e2e) = 402 tests (401 pass, 1 skipped); `test:layout` whole = 1.7 min (main) + 7 s (dev, 6 tests) on a quiet M1, 3.4 min with --workers=2 under load.
import { expect, test } from "@playwright/test";
import { MATRIX, SCENARIOS, prepareScenario, sweep, type VP } from "./layout-shared";

const LANGS = ["vi", "en", "ja"] as const;
const REDUCED: VP[] = [320, 639, 640, 899, 900, 1440].flatMap((w) => [373, 560].map((h) => ({ w, h })));

// vi at scale 1 is already covered by layout.spec.ts, so it is skipped here.
for (const dsf of [1, 2]) {
  test.describe(`matrix, device scale ${dsf}`, () => {
    test.use({ deviceScaleFactor: dsf });
    for (const lang of LANGS) {
      if (lang === "vi" && dsf === 1) continue;
      for (const s of SCENARIOS) {
        test(`AC-028-16, AC-028-17, AC-028-30: ${s.name} in ${lang} (x${dsf})`, async ({ page }) => {
          test.setTimeout(240_000);
          await prepareScenario(page, s, { ...s.fx, uiLanguage: lang });
          await expect(page.locator("html")).toHaveAttribute("lang", lang);
          expect(await sweep(page, lang === "vi" ? MATRIX : REDUCED)).toEqual([]);
        });
      }
    }
  });
}
