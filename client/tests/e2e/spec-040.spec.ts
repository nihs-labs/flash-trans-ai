// SPEC-040 — the Dịch / Chỉ đọc chữ switch on the Translate page, in a real layout engine
// (Chromium + WebKit): the radiogroup is there, every choice is at least 24 × 24 px and
// nothing overflows sideways at the three layout widths, in the three UI languages.
import { expect, test } from "@playwright/test";
import { installMock } from "./mock-ipc";

const WIDTHS = [320, 640, 900] as const; // narrow, medium, wide (SPEC-028)
const LANGS = ["vi", "en", "ja"] as const;

for (const lang of LANGS) {
  for (const w of WIDTHS) {
    test(`AC-040-02: the mode switch fits at ${w} px in ${lang}`, async ({ page }) => {
      await installMock(page, { region: "valid", uiLanguage: lang, onboardingDone: true });
      await page.setViewportSize({ width: w, height: 600 });
      await page.goto("/");
      await page.waitForLoadState("networkidle");
      const group = page.getByRole("radiogroup");
      await expect(group).toBeVisible();
      const radios = group.getByRole("radio");
      await expect(radios).toHaveCount(2);
      for (let i = 0; i < 2; i++) {
        const b = await radios.nth(i).boundingBox();
        expect(b).not.toBeNull();
        expect(b!.width).toBeGreaterThanOrEqual(24);
        expect(b!.height).toBeGreaterThanOrEqual(24);
      }
      const g = await group.boundingBox();
      expect(g!.x).toBeGreaterThanOrEqual(0);
      expect(g!.x + g!.width).toBeLessThanOrEqual(w);
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      expect(overflow).toBeLessThanOrEqual(0);
      // The left choice (translate) is the one that is on.
      await expect(radios.first()).toHaveAttribute("aria-checked", "true");
    });
  }
}
