// SPEC-028 AC-028-16 / 17 for the Develop menu of Settings (SPEC-043) in vi / en / ja.
import { expect, test } from "@playwright/test";
import { measure } from "../e2e/measure";
import { open, resize, type VP } from "../e2e/layout-shared";

const LANGS = ["vi", "en", "ja"] as const;
const VPS: VP[] = [320, 639, 640, 899, 900].flatMap((w) => [373, 560].map((h) => ({ w, h })));

for (const lang of LANGS) {
  test(`AC-028-16, AC-028-17: Develop menu in ${lang} has no overflow`, async ({ page }) => {
    test.setTimeout(120_000);
    await open(page, "/settings", { uiLanguage: lang });
    await expect(page.getByTestId("dev-section")).toBeVisible({ timeout: 20_000 });
    for (const vp of VPS) {
      await resize(page, vp);
      expect(await measure(page), `${vp.w}x${vp.h}`).toEqual([]);
      // The simulated-plan select was removed with the license system (SPEC-055); check the whole section instead.
      const box = await page.getByTestId("dev-section").boundingBox();
      expect(box!.x + box!.width, `dev section ${vp.w}`).toBeLessThanOrEqual(vp.w + 0.5);
    }
  });
}
