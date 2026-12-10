// SPEC-045 AC-045-43: the explainer notice and the Library picker fit the SPEC-028 sizes, at device
// scale 1 and 2, and never sit on top of the translation block.
import { expect, test } from "@playwright/test";
import { measure } from "./measure";
import { open, resize, type VP } from "./layout-shared";

const WIDTHS = [320, 639, 640, 899, 900];
const HEIGHTS = [373, 600];
const VPS: VP[] = WIDTHS.flatMap((w) => HEIGHTS.map((h) => ({ w, h })));

const overlap = (a: { x: number; y: number; width: number; height: number }, b: typeof a) =>
  Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x) > 0.5 &&
  Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y) > 0.5;

for (const dsf of [1, 2]) {
  test.describe(`explanation model, device scale ${dsf}`, () => {
    test.use({ deviceScaleFactor: dsf });

    test(`AC-045-43: the notice on /dictionary (sentence tab) fits (x${dsf})`, async ({ page }) => {
      test.setTimeout(240_000);
      await open(page, "/dictionary", { dict: true, explainer: true }, VPS[0]);
      await page.getByRole("tab").nth(1).click();
      await page.getByTestId("analyze-input").fill("毎日日本語を勉強しています。");
      // The AI block shows only after the button (AC-014-30).
      await page.getByTestId("ai-run").click();
      const notice = page.getByTestId("explainer-notice");
      await notice.waitFor({ state: "visible" });
      for (const vp of VPS) {
        await resize(page, vp);
        const tag = `${vp.w}x${vp.h} x${dsf}`;
        expect(await measure(page), tag).toEqual([]);
        const se = await page.evaluate(() => {
          const e = document.scrollingElement as HTMLElement;
          return e.scrollWidth <= e.clientWidth;
        });
        expect(se, `${tag} scrollWidth`).toBe(true);
        const targets = notice.locator("button, a");
        for (let i = 0; i < (await targets.count()); i++) {
          const box = await targets.nth(i).boundingBox();
          expect(box!.width, `${tag} target ${i} width`).toBeGreaterThanOrEqual(32);
          expect(box!.height, `${tag} target ${i} height`).toBeGreaterThanOrEqual(32);
        }
        const nb = await notice.boundingBox();
        const tb = await page
          .getByTestId("ai-translation")
          .locator("xpath=ancestor::*[@data-testid='ai-block']")
          .boundingBox();
        expect(overlap(nb!, tb!), `${tag} notice over translation`).toBe(false);
      }
    });

    test(`AC-045-43: the explanation-model picker on /models fits (x${dsf})`, async ({ page }) => {
      test.setTimeout(240_000);
      await open(page, "/models", { models: true, explainer: true }, VPS[0]);
      const select = page.getByTestId("explain-select");
      await select.waitFor({ state: "visible" });
      for (const vp of VPS) {
        await resize(page, vp);
        const tag = `${vp.w}x${vp.h} x${dsf}`;
        expect(await measure(page), tag).toEqual([]);
        const box = await select.boundingBox();
        expect(box!.width, `${tag} select width`).toBeGreaterThanOrEqual(32);
        expect(box!.height, `${tag} select height`).toBeGreaterThanOrEqual(32);
      }
    });
  });
}
