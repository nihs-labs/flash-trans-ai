// SPEC-036 §4.4: layout and motion of the run feedback on the region bar and the
// floating window — AC-036-102 (204 × 36 in every phase), AC-036-103 (animation only while
// waiting), AC-036-104 (reduced motion). Phases are driven by the mock IPC events only.
import { expect, test, type Page } from "@playwright/test";
import { emitEvent, installMock } from "./mock-ipc";

const state = (status: string, running: boolean, reason: string | null = null) => ({
  status,
  reason,
  message: null,
  last_change_ms: null,
  running,
});
const ocr = (text: string) => ({ job_id: 1, text, source: "ja", target: "vi", ms: 1, ocr_only: true });

/** `toolbar_start` never answers, so the button stays in `starting`. */
async function holdStart(page: Page) {
  await page.evaluate(() => {
    const w = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (c: string, a?: unknown) => Promise<unknown> };
    };
    const orig = w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke = (cmd, args) =>
      cmd === "toolbar_start" ? new Promise(() => {}) : orig(cmd, args);
  });
}

async function checkSize(page: Page, phase: string) {
  const bar = await page.getByTestId("region-toolbar").boundingBox();
  expect(bar, phase).not.toBeNull();
  expect(Math.abs(bar!.width - 204), `${phase}: width`).toBeLessThanOrEqual(0.5);
  expect(Math.abs(bar!.height - 36), `${phase}: height`).toBeLessThanOrEqual(0.5);
  const main = (await page.getByTestId("toolbar-main").boundingBox())!;
  expect(main.width, `${phase}: main`).toBeLessThanOrEqual(28.5);
  expect(main.height, `${phase}: main`).toBeLessThanOrEqual(28.5);
  const notice = page.getByTestId("toolbar-notice");
  if (await notice.count()) {
    const n = (await notice.boundingBox())!;
    expect(n.width).toBeCloseTo(8, 0);
    expect(n.height).toBeCloseTo(8, 0);
    expect(n.x, `${phase}: badge inside`).toBeGreaterThanOrEqual(main.x - 1);
    expect(n.y, `${phase}: badge inside`).toBeGreaterThanOrEqual(main.y - 1);
    expect(n.x + n.width, `${phase}: badge inside`).toBeLessThanOrEqual(main.x + main.width + 1);
    expect(n.y + n.height, `${phase}: badge inside`).toBeLessThanOrEqual(main.y + main.height + 1);
  }
  // Nothing sticks out of the bar.
  const overflow = await page.evaluate(() => {
    const b = document.querySelector("[data-testid=region-toolbar]")!.getBoundingClientRect();
    return Array.from(document.querySelectorAll("[data-testid=region-toolbar] *")).filter((e) => {
      const r = e.getBoundingClientRect();
      return (
        r.right > b.right + 0.5 || r.bottom > b.bottom + 0.5 || r.left < b.left - 0.5 || r.top < b.top - 0.5
      );
    }).length;
  });
  expect(overflow, `${phase}: overflow`).toBe(0);
}

for (const dsf of [1, 2]) {
  test.describe(`bar at deviceScaleFactor ${dsf}`, () => {
    test.use({ deviceScaleFactor: dsf, viewport: { width: 204, height: 36 } });

    test("AC-036-102: the bar stays 204 × 36 in all six phases", async ({ page }) => {
      await installMock(page, { region: "valid", running: false });
      await page.goto("/toolbar");
      await page.waitForLoadState("networkidle");
      const main = page.getByTestId("toolbar-main");
      await checkSize(page, "off");

      await emitEvent(page, "pipeline://state", state("watching", true));
      await expect(main).toHaveAttribute("data-busy", "waiting");
      await checkSize(page, "waiting");

      await emitEvent(page, "pipeline://ocr", ocr(""));
      await expect(page.getByTestId("toolbar-notice")).toHaveAttribute("data-notice", "no_text");
      await checkSize(page, "no_text");

      await emitEvent(page, "pipeline://state", state("error", false, "capture_failed"));
      await expect(page.getByTestId("toolbar-notice")).toHaveAttribute("data-notice", "error");
      await checkSize(page, "error (running false)");

      await holdStart(page);
      await main.click();
      await expect(main).toHaveAttribute("data-busy", "starting");
      await checkSize(page, "starting");

      await emitEvent(page, "pipeline://state", state("error", true, "ocr_failed"));
      await expect(main).toHaveAttribute("data-state", "pause");
      await expect(page.getByTestId("toolbar-notice")).toHaveAttribute("data-notice", "error");
      await checkSize(page, "error (running true)");
    });
  });
}

test.describe("animation on the bar", () => {
  // The suite default is reduced motion; here the spinner must really turn.
  test.use({ viewport: { width: 204, height: 36 }, reducedMotion: "no-preference" });

  test("AC-036-103: the spinner turns every 900 ms while waiting, nothing animates in other phases", async ({
    page,
  }) => {
    await installMock(page, { region: "valid", running: false });
    await page.goto("/toolbar");
    await page.waitForLoadState("networkidle");
    const animations = () => page.evaluate(() => document.getAnimations().length);
    expect(await animations()).toBe(0); // off

    await emitEvent(page, "pipeline://state", state("watching", true));
    await expect(page.getByTestId("toolbar-main")).toHaveAttribute("data-busy", "waiting");
    const spin = await page.locator(".spin").evaluate((e) => {
      const s = getComputedStyle(e);
      return { name: s.animationName, duration: s.animationDuration };
    });
    expect(spin.name).not.toBe("none");
    expect(parseFloat(spin.duration)).toBeCloseTo(0.9, 2);

    await emitEvent(page, "pipeline://ocr", ocr("猫"));
    await expect(page.getByTestId("toolbar-main")).not.toHaveAttribute("data-busy", /.+/);
    expect(await animations(), "ready").toBe(0);

    await emitEvent(page, "pipeline://state", state("error", false, "capture_failed"));
    await expect(page.getByTestId("toolbar-notice")).toBeVisible();
    expect(await animations(), "error").toBe(0);
  });

  test("AC-036-103: no-text phase has no animation either", async ({ page }) => {
    await installMock(page, { region: "valid", running: false });
    await page.goto("/toolbar");
    await page.waitForLoadState("networkidle");
    await emitEvent(page, "pipeline://state", state("watching", true));
    await emitEvent(page, "pipeline://ocr", ocr(""));
    await expect(page.getByTestId("toolbar-notice")).toHaveAttribute("data-notice", "no_text");
    expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
  });
});

test.describe("reduced motion", () => {
  test.use({ reducedMotion: "reduce" });

  test("AC-036-104: the spinner does not turn on the bar but is still not play / pause", async ({ page }) => {
    await page.setViewportSize({ width: 204, height: 36 });
    await installMock(page, { region: "valid", running: false });
    await page.goto("/toolbar");
    await page.waitForLoadState("networkidle");
    await emitEvent(page, "pipeline://state", state("watching", true));
    const main = page.getByTestId("toolbar-main");
    await expect(main).toHaveAttribute("data-busy", "waiting");
    await expect(main).toHaveAttribute("aria-busy", "true");
    await expect(main.locator("svg")).toHaveAttribute("data-icon", "spinner");
    expect(await page.locator(".spin").evaluate((e) => getComputedStyle(e).animationName)).toBe("none");
  });

  test("AC-036-104: the spinner does not turn in the floating window either", async ({ page }) => {
    await page.setViewportSize({ width: 380, height: 160 });
    await installMock(page, { region: "valid", running: false });
    await page.goto("/float");
    await page.waitForLoadState("networkidle");
    await emitEvent(page, "pipeline://state", state("watching", true));
    const w = page.getByTestId("float-waiting");
    await expect(w).toBeVisible();
    await expect(w.locator("svg")).toHaveAttribute("data-icon", "spinner");
    expect(await w.locator(".spin").evaluate((e) => getComputedStyle(e).animationName)).toBe("none");
  });
});
