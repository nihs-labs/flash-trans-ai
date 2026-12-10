// SPEC-028 in every UI language (SPEC-030): dialogs (AC-028-31 / 32), the /welcome steps (AC-028-30)
// and the dictionary tabs (AC-028-29) at the SPEC-028 sizes. Labels come from the locale files so the
// selectors do not depend on Vietnamese text.
import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { measure } from "./measure";
import { open, resize, sweep, type VP } from "./layout-shared";

const LANGS = ["vi", "en", "ja"] as const;
type Lang = (typeof LANGS)[number];

const strings = Object.fromEntries(
  LANGS.map((l) => [
    l,
    JSON.parse(
      readFileSync(new URL(`../../src/lib/i18n/locales/${l}.json`, import.meta.url), "utf8"),
    ) as Record<string, string>,
  ]),
) as Record<Lang, Record<string, string>>;
const L = (lang: Lang, key: string): string => strings[lang][key] ?? key;

const SMALL: VP = { w: 320, h: 373 };
const BIG: VP = { w: 1440, h: 900 };

async function expectFits(page: Page, sel: string, vp: VP): Promise<void> {
  const dlg = page.locator(sel).first();
  await expect(dlg).toBeVisible();
  const b = await dlg.boundingBox();
  expect(b!.width).toBeLessThanOrEqual(vp.w - 32 + 0.5);
  expect(b!.height).toBeLessThanOrEqual(vp.h - 32 + 0.5);
  expect(b!.y).toBeGreaterThanOrEqual(0);
  expect(b!.y + b!.height).toBeLessThanOrEqual(vp.h + 0.5);
  // every button of the dialog is inside the window and its label is not clipped
  const bad = await dlg.evaluate((root, h) => {
    const out: string[] = [];
    for (const el of root.querySelectorAll("button, h2, h1")) {
      const r = el.getBoundingClientRect();
      if (r.width === 0) continue;
      // buttons inside a scrolling list (rows of terms / devices) may sit below the fold
      let scrolled = false;
      for (let a = el.parentElement; a && a !== root; a = a.parentElement) {
        const oy = getComputedStyle(a).overflowY;
        if (oy === "auto" || oy === "scroll") scrolled = true;
      }
      if (scrolled) continue;
      if (r.top < -0.5 || r.bottom > h + 0.5)
        out.push(`outside ${el.className} ${el.textContent?.slice(0, 20)}`);
      if (el.scrollWidth > el.clientWidth + 1 && getComputedStyle(el).textOverflow !== "ellipsis")
        out.push(`clipped ${el.textContent?.slice(0, 20)}`);
    }
    return out;
  }, vp.h);
  expect(bad).toEqual([]);
}

for (const lang of LANGS) {
  for (const vp of [SMALL, BIG]) {
    test.describe(`dialogs in ${lang} ${vp.w}x${vp.h}`, () => {
      test(`AC-028-31, AC-028-32: glossary dialog in ${lang} fits ${vp.w}x${vp.h}`, async ({ page }) => {
        await open(page, "/", { region: "valid", longText: true, glossary: 20, uiLanguage: lang }, vp);
        await page
          .getByRole("button", { name: L(lang, "context_panel.glossary") })
          .first()
          .click();
        await expectFits(page, "[role=dialog]", vp);
      });

      test(`AC-028-31: confirm dialog in ${lang} fits ${vp.w}x${vp.h}`, async ({ page }) => {
        await open(page, "/history", { history: 1, uiLanguage: lang }, vp);
        await page.getByTestId("history-clear").click();
        await expectFits(page, "[role=dialog]", vp);
      });

      test(`AC-028-31: release notes dialog in ${lang} fits ${vp.w}x${vp.h}`, async ({ page }) => {
        await open(page, "/history", { history: 1, uiLanguage: lang }, vp);
        if (vp.w < 640) await page.getByRole("button", { name: /^(Thêm|More|その他)/ }).click();
        await page.getByTestId("app-version").click();
        await expectFits(page, "[data-testid=release-notes]", vp);
      });
    });
  }
}

const WIDTHS: VP[] = [320, 639, 640, 899, 900].flatMap((w) => [373, 560].map((h) => ({ w, h })));

for (const lang of LANGS) {
  test(`AC-028-30: every /welcome step in ${lang} has no overflow`, async ({ page }) => {
    test.setTimeout(150_000);
    await open(page, "/welcome", { onboardingDone: false, uiLanguage: lang });
    expect(await sweep(page, WIDTHS), "intro").toEqual([]);
    await page.getByTestId("begin").click();
    // the 4 steps are reached with the primary button of each step (language, models, permission, region)
    const current = page.locator("[aria-current=step]");
    for (let i = 0; i < 4; i++) {
      expect(await sweep(page, WIDTHS), `step ${i}`).toEqual([]);
      const before = await current.getAttribute("data-testid");
      // the region step is last (the permission step before it is skipped off macOS); its button finishes onboarding
      if (before === "step-region") break;
      await page.locator("button.btn.primary").first().click();
      // the click really moved to the next step (the permission step may be skipped, never repeated)
      await expect(current, `step ${i} -> next`).not.toHaveAttribute("data-testid", before ?? "");
    }
  });

  test(`AC-028-29: dictionary tabs in ${lang} have no overflow`, async ({ page }) => {
    test.setTimeout(150_000);
    await open(page, "/dictionary", { dict: true, uiLanguage: lang });
    const tabs = page.getByRole("tab");
    const n = await tabs.count();
    expect(n).toBeGreaterThan(1);
    for (let i = 0; i < n; i++) {
      await tabs.nth(i).click();
      for (const vp of WIDTHS) {
        await resize(page, vp);
        expect(await measure(page), `tab ${i} ${vp.w}x${vp.h}`).toEqual([]);
      }
    }
  });

  // SPEC-038: CONTEXT_POPUP_WINDOW is 360x240 logical (AC-038-30); the window size is fixed, so the check
  // is at that size only: nothing is cut, outside the window or scrolling, in any UI language.
  test(`AC-028-16: the context popup in ${lang} fits its 360x240 window`, async ({ page }) => {
    await open(page, "/context-popup", { uiLanguage: lang }, { w: 360, h: 240 });
    await page.waitForSelector("textarea");
    expect(await measure(page)).toEqual([]);
    const bad = await page.evaluate(() => {
      const out: string[] = [];
      const se = document.scrollingElement as HTMLElement;
      if (se.scrollHeight > se.clientHeight + 1) out.push(`page scrolls vertically ${se.scrollHeight}`);
      for (const el of document.querySelectorAll("button, textarea")) {
        const r = el.getBoundingClientRect();
        if (r.width && (r.bottom > innerHeight + 0.5 || r.top < -0.5))
          out.push(`outside ${el.tagName} ${el.textContent?.slice(0, 20)}`);
      }
      return out;
    });
    expect(bad).toEqual([]);
  });
}
