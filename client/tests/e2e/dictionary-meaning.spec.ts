// SPEC-042 AC-042-62: the "Nghĩa" select and the EN / VI labels on the dictionary page fit the
// SPEC-028 sizes, in every UI language, at device scale 1 and 2.
import { expect, test } from "@playwright/test";
import { measure } from "./measure";
import { open, resize, type VP } from "./layout-shared";

const WIDTHS = [320, 639, 640, 899, 900];
const HEIGHTS = [373, 600];
const VPS: VP[] = WIDTHS.flatMap((w) => HEIGHTS.map((h) => ({ w, h })));
const LANGS = ["vi", "en", "ja"] as const;

for (const dsf of [1, 2]) {
  test.describe(`dictionary meaning select, device scale ${dsf}`, () => {
    test.use({ deviceScaleFactor: dsf });
    for (const lang of LANGS) {
      test(`AC-042-62: select, tabs and labelled rows fit in ${lang} (x${dsf})`, async ({ page }) => {
        test.setTimeout(240_000);
        await open(page, "/dictionary", { dict: true, uiLanguage: lang }, VPS[0]);
        await page.locator("input").first().fill("勉強");
        await page.waitForSelector(".results li button");
        // The mock answers with a mix of Vietnamese and EN-labelled rows.
        await expect(page.locator(".results .lang-badge").first()).toBeVisible();
        for (const vp of VPS) {
          await resize(page, vp);
          const tag = `${lang} ${vp.w}x${vp.h} x${dsf}`;
          expect(await measure(page), tag).toEqual([]);
          const sel = await page.locator("select[data-testid=meaning-lang]").boundingBox();
          expect(sel, tag).not.toBeNull();
          expect(sel!.width, `${tag} select width`).toBeGreaterThanOrEqual(32);
          expect(sel!.height, `${tag} select height`).toBeGreaterThanOrEqual(32);
          const tabs = await page.locator(".tabs").boundingBox();
          const overlap =
            Math.min(sel!.x + sel!.width, tabs!.x + tabs!.width) - Math.max(sel!.x, tabs!.x) > 0.5 &&
            Math.min(sel!.y + sel!.height, tabs!.y + tabs!.height) - Math.max(sel!.y, tabs!.y) > 0.5;
          expect(overlap, `${tag} select overlaps the tabs`).toBe(false);
          const wide = await page.evaluate(() => {
            const bad: string[] = [];
            const se = document.scrollingElement as HTMLElement;
            if (se.scrollWidth > se.clientWidth) bad.push("page");
            for (const el of document.querySelectorAll(".results, .results li button, .top")) {
              if (el.scrollWidth > el.clientWidth + 1) bad.push(el.className || el.tagName);
            }
            return bad;
          });
          expect(wide, `${tag} overflow`).toEqual([]);
        }
      });
    }
  });
}
