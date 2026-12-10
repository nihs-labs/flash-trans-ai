// SPEC-001 AC-001-60 / SPEC-039 AC-039-51 (bugfix): the region bar's main ▶/⏸ button keeps
// `--frame-color` whatever the pointer or the Đóng băng button does, and a pressed Đóng băng keeps its tint.
// Needs a real cascade (the global `.btn` of app.css must not leak in), hence Playwright.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { emitEvent, installMock } from "./mock-ipc";

const state = (status: string, running: boolean) => ({
  status,
  reason: null,
  message: null,
  last_change_ms: null,
  running,
});

/** Background of `el` as [r, g, b, a] in 0..1 after the browser resolved `color-mix` etc. */
async function bg(el: Locator): Promise<number[]> {
  return el.evaluate((e) => {
    const c = document.createElement("canvas").getContext("2d")!;
    c.fillStyle = getComputedStyle(e).backgroundColor;
    c.fillRect(0, 0, 1, 1);
    return Array.from(c.getImageData(0, 0, 1, 1).data).map((v) => v / 255);
  });
}
/** `--frame-color` resolved the same way. */
async function frameColor(page: Page): Promise<number[]> {
  return page.evaluate(() => {
    const probe = document.createElement("div");
    probe.style.background = "var(--frame-color)";
    document.body.append(probe);
    const c = document.createElement("canvas").getContext("2d")!;
    c.fillStyle = getComputedStyle(probe).backgroundColor;
    probe.remove();
    c.fillRect(0, 0, 1, 1);
    return Array.from(c.getImageData(0, 0, 1, 1).data).map((v) => v / 255);
  });
}
const dist = (a: number[], b: number[]) => Math.max(...a.slice(0, 3).map((v, i) => Math.abs(v - b[i])));

for (const scheme of ["light", "dark"] as const) {
  test(`AC-001-60: main ▶/⏸ keeps --frame-color on hover and while Đóng băng is used (${scheme})`, async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.setViewportSize({ width: 204, height: 36 });
    await installMock(page, { region: "valid", running: false });
    await page.goto("/toolbar");
    await page.waitForLoadState("networkidle");
    const main = page.getByTestId("toolbar-main");
    const hold = page.getByTestId("toolbar-hold");
    const frame = await frameColor(page);
    const away = async () => page.mouse.move(1, 1);

    // The primary button is solid --frame-color at rest and a solid shade of it on hover.
    const expectPrimary = async (hovered: boolean) => {
      const c = await bg(main);
      expect(c[3], "main button background is opaque").toBeGreaterThan(0.99);
      expect(dist(c, frame), "main button stays the frame color").toBeLessThan(hovered ? 0.2 : 0.02);
      // The global `.btn` of app.css must not fade or brighten it.
      const css = await main.evaluate((e) => {
        const s = getComputedStyle(e);
        return { transition: s.transitionDuration, filter: s.filter };
      });
      expect(css.transition.split(",").every((d) => parseFloat(d) === 0)).toBe(true);
      expect(css.filter).toBe("none");
    };

    await away();
    await expectPrimary(false); // idle ▶
    await main.hover();
    await expectPrimary(true);

    await emitEvent(page, "pipeline://state", state("watching", true));
    await emitEvent(page, "pipeline://ocr", {
      job_id: 1,
      text: "abc",
      source: "en",
      target: "vi",
      ms: 1,
      ocr_only: true,
    });
    await expect(main).toHaveAttribute("data-state", "pause");
    await away();
    await expectPrimary(false); // running ⏸
    await hold.hover(); // pointer on Đóng băng next to it
    await expectPrimary(false);
    await main.hover();
    await expectPrimary(true);

    await emitEvent(page, "pipeline://state", state("held", false));
    await expect(hold).toHaveAttribute("aria-pressed", "true");
    await away();
    await expectPrimary(false); // held: ⏸ stays primary (AC-039-53)
    await main.hover();
    await expectPrimary(true);
  });

  test(`AC-039-51: a pressed Đóng băng keeps its --frame-color tint on hover (${scheme})`, async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.setViewportSize({ width: 204, height: 36 });
    await installMock(page, { region: "valid", running: false });
    await page.goto("/toolbar");
    await page.waitForLoadState("networkidle");
    const hold = page.getByTestId("toolbar-hold");
    const frame = await frameColor(page);
    const away = async () => page.mouse.move(1, 1);
    await emitEvent(page, "pipeline://state", state("watching", true));
    await emitEvent(page, "pipeline://ocr", {
      job_id: 1,
      text: "abc",
      source: "en",
      target: "vi",
      ms: 1,
      ocr_only: true,
    });
    await emitEvent(page, "pipeline://state", state("held", false));
    await expect(hold).toHaveAttribute("aria-pressed", "true");
    // the pressed Đóng băng keeps a --frame-color tint, hovered or not.
    for (const hovered of [false, true]) {
      if (hovered) await hold.hover();
      else await away();
      const h = await bg(hold);
      expect(h[3], `pressed Đóng băng tinted (hover=${hovered})`).toBeGreaterThan(0.2);
      expect(dist(h, frame), `pressed Đóng băng uses the frame color (hover=${hovered})`).toBeLessThan(0.02);
    }
  });
}
