// SPEC-036 — frame busy indicator, halo, colours: checks that need a real browser engine.
import { expect, test, type Browser, type Page } from "@playwright/test";
import { emitEvent, installMock } from "./mock-ipc";

type Phase = "off" | "processing" | "receiving";

/** Sends the events that put the frame window in `phase` (job 1). */
async function setPhase(page: Page, phase: Phase): Promise<void> {
  if (phase === "off") {
    await emitEvent(page, "pipeline://state", { status: "watching", running: true });
    await expect(page.getByTestId("region-frame")).not.toHaveAttribute("data-busy", /.*/);
    return;
  }
  await emitEvent(page, "pipeline://state", { status: "ocr", running: true });
  await emitEvent(page, "pipeline://ocr", { job_id: 1, text: "x", source: "ja", target: "vi", ms: 1 });
  await emitEvent(page, "pipeline://state", { status: "translating", running: true });
  await expect(page.getByTestId("region-frame")).toHaveAttribute("data-busy", "processing", {
    timeout: 3000,
  });
  if (phase === "receiving") {
    await emitEvent(page, "translate://chunk", { job_id: 1, text_so_far: "Xin" });
    await expect(page.getByTestId("region-frame")).toHaveAttribute("data-busy", "receiving");
  }
}

async function openFrame(page: Page, w = 400, h = 200): Promise<void> {
  await installMock(page, { region: "valid" });
  await page.setViewportSize({ width: w, height: h });
  await page.goto("/frame");
  await page.waitForLoadState("networkidle");
  await expect(page.getByTestId("region-frame")).toBeVisible();
}

async function changeSettings(page: Page, patch: (s: Record<string, Record<string, unknown>>) => void) {
  const s = await page.evaluate(() =>
    (
      window as unknown as { __TAURI_INTERNALS__: { invoke: (c: string) => Promise<unknown> } }
    ).__TAURI_INTERNALS__.invoke("settings_get"),
  );
  const next = structuredClone(s) as Record<string, Record<string, unknown>>;
  patch(next);
  await emitEvent(page, "settings://changed", next);
}

/** Any CSS colour string -> [r, g, b, a] (0..255) via a canvas, so `color(srgb …)` forms compare too. */
async function rgba(page: Page, css: string): Promise<number[]> {
  return page.evaluate((c) => {
    const ctx = document.createElement("canvas").getContext("2d")!;
    ctx.clearRect(0, 0, 1, 1);
    ctx.fillStyle = c;
    ctx.fillRect(0, 0, 1, 1);
    return [...ctx.getImageData(0, 0, 1, 1).data];
  }, css);
}

/** Alpha of every pixel strictly inside the region (the 3 px logical border band excluded). */
async function innerAlphaMax(page: Page, png: Buffer, dsf: number, band = 3): Promise<number> {
  return page.evaluate(
    async ({ b64, dsf, band }) => {
      const img = new Image();
      img.src = `data:image/png;base64,${b64}`;
      await img.decode();
      const c = document.createElement("canvas");
      c.width = img.width;
      c.height = img.height;
      const ctx = c.getContext("2d")!;
      ctx.drawImage(img, 0, 0);
      const m = Math.ceil(band * dsf);
      const { data } = ctx.getImageData(m, m, img.width - 2 * m, img.height - 2 * m);
      let max = 0;
      for (let i = 3; i < data.length; i += 4) max = Math.max(max, data[i]);
      return max;
    },
    { b64: png.toString("base64"), dsf, band },
  );
}

async function newFramePage(browser: Browser, dsf: number, reducedMotion: "reduce" | "no-preference") {
  const ctx = await browser.newContext({
    viewport: { width: 400, height: 200 },
    deviceScaleFactor: dsf,
    reducedMotion,
  });
  const page = await ctx.newPage();
  await openFrame(page);
  return { page, close: () => ctx.close() };
}

test.describe("frame busy indicator", () => {
  for (const dsf of [1, 2]) {
    test(`AC-036-37: nothing is drawn inside the region in any state (scale ${dsf})`, async ({ browser }) => {
      const { page, close } = await newFramePage(browser, dsf, "no-preference");
      for (const phase of ["off", "processing", "receiving"] as const) {
        await setPhase(page, phase);
        const png = await page.screenshot({ omitBackground: true });
        expect(await innerAlphaMax(page, png, dsf), `${phase} @${dsf}x`).toBe(0);
      }
      await close();
    });

    test(`AC-036-72: the 1 px halo stays inside the 3 px band, still nothing inside (scale ${dsf})`, async ({
      browser,
    }) => {
      const { page, close } = await newFramePage(browser, dsf, "no-preference");
      await setPhase(page, "processing");
      for (const color of ["", "#000000"]) {
        await changeSettings(page, (s) => (s.appearance.frame_color = color));
        const png = await page.screenshot({ omitBackground: true });
        expect(await innerAlphaMax(page, png, dsf), `frame ${color || "default"}`).toBe(0);
      }
      await close();
    });
  }

  test("AC-036-38: processing breathes the corners; receiving is solid and still", async ({ browser }) => {
    const { page, close } = await newFramePage(browser, 1, "no-preference");
    await setPhase(page, "processing");
    const corner = page.locator(".c").first();
    const frame = page.getByTestId("region-frame");
    const anim = await corner.evaluate((e) => {
      const cs = getComputedStyle(e);
      return { name: cs.animationName, duration: cs.animationDuration };
    });
    expect(anim.name).toContain("breathe");
    expect(anim.duration).toBe("1.2s");
    const processingBorder = await frame.evaluate((e) => getComputedStyle(e).borderTopColor);
    expect((await rgba(page, processingBorder))[3]).toBeLessThan(255);

    await setPhase(page, "receiving");
    for (const sel of [".c", ".frame"]) {
      const names = await page
        .locator(sel)
        .evaluateAll((els) => els.map((e) => getComputedStyle(e).animationName));
      expect(
        names.every((n) => n === "none"),
        sel,
      ).toBe(true);
    }
    const receivingBorder = await frame.evaluate((e) => getComputedStyle(e).borderTopColor);
    expect((await rgba(page, receivingBorder))[3]).toBe(255);
    await close();
  });

  test("AC-036-39: reduced motion: no animation anywhere, a dashed border tells it from idle", async ({
    browser,
  }) => {
    const { page, close } = await newFramePage(browser, 1, "reduce");
    await setPhase(page, "processing");
    const names = await page
      .locator(".frame, .c")
      .evaluateAll((els) => els.map((e) => getComputedStyle(e).animationName));
    expect(names.every((n) => n === "none")).toBe(true);
    const style = await page.getByTestId("region-frame").evaluate((e) => getComputedStyle(e).borderTopStyle);
    expect(style).toBe("dashed");
    await setPhase(page, "off");
    expect(await page.getByTestId("region-frame").evaluate((e) => getComputedStyle(e).borderTopStyle)).toBe(
      "solid",
    );
    await close();
  });

  test("AC-036-40: an idle frame runs no animation at all", async ({ browser }) => {
    const { page, close } = await newFramePage(browser, 1, "no-preference");
    expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
    await setPhase(page, "processing");
    expect(await page.evaluate(() => document.getAnimations().length)).toBeGreaterThan(0);
    await emitEvent(page, "pipeline://state", { status: "watching", running: true });
    await expect(page.getByTestId("region-frame")).not.toHaveAttribute("data-busy", /.*/, { timeout: 2000 });
    expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
    await close();
  });
});

test.describe("colours", () => {
  test("AC-036-59: the frame and its corners take the chosen colour", async ({ page }) => {
    await openFrame(page);
    await changeSettings(page, (s) => (s.appearance.frame_color = "#00b7ff"));
    const corner = page.locator(".c").first();
    await expect
      .poll(async () => rgba(page, await corner.evaluate((e) => getComputedStyle(e).borderTopColor)))
      .toEqual([0, 183, 255, 255]);
    const border = await page.getByTestId("region-frame").evaluate((e) => getComputedStyle(e).borderTopColor);
    const [r, g, b, a] = await rgba(page, border);
    expect([r, b]).toEqual([0, 255]);
    expect(Math.abs(g - 183)).toBeLessThanOrEqual(1); // premultiplied mix rounds differently per engine
    expect(a).toBeGreaterThan(150); // the main border is 70 %: 178 of 255
    expect(a).toBeLessThan(255);
  });

  test("AC-036-72: the halo is black or white by contrast and follows a colour change at once", async ({
    page,
  }) => {
    await openFrame(page);
    const shadow = () =>
      page.getByTestId("region-frame").evaluate((e) => {
        const cs = getComputedStyle(e);
        return { shadow: cs.boxShadow, anim: cs.animationName };
      });
    const s = await shadow();
    expect(s.shadow).toMatch(/inset/);
    expect(s.shadow).toMatch(/1px 1px|0px 0px 0px 1px/);
    expect(s.shadow).toMatch(/rgb\(0, 0, 0\)/); // default orange -> black
    expect(s.anim).toBe("none");
    await changeSettings(page, (st) => (st.appearance.frame_color = "#000000"));
    await expect
      .poll(async () => (await shadow()).shadow, { timeout: 100 + 400 })
      .toMatch(/rgb\(255, 255, 255\)/);
    await changeSettings(page, (st) => (st.appearance.frame_color = "#ffd400"));
    await expect.poll(async () => (await shadow()).shadow).toMatch(/rgb\(0, 0, 0\)/);
  });

  test("AC-036-59: overlay blocks take the chosen background and text colour", async ({ page }) => {
    await installMock(page, { region: "valid", running: true });
    await page.setViewportSize({ width: 600, height: 200 });
    await page.goto("/overlay");
    await page.waitForLoadState("networkidle");
    await changeSettings(page, (s) => {
      s.overlay.bg_color = "#ffffff";
      s.overlay.text_color = "#000000";
      s.overlay.background_opacity = 100;
    });
    const rect = { x: 20, y: 20, width: 300, height: 40 };
    await emitEvent(page, "pipeline://ocr", {
      job_id: 1,
      text: "今日",
      source: "ja",
      target: "vi",
      ms: 1,
      blocks: [{ text: "今日", rect }],
    });
    await emitEvent(page, "translate://block", { job_id: 1, index: 0, text: "Hôm nay", kept: false });
    const block = page.getByTestId("overlay-block");
    await expect(block).toBeVisible();
    const css = await block.evaluate((e) => {
      const cs = getComputedStyle(e);
      return { bg: cs.backgroundColor, fg: cs.color };
    });
    expect(await rgba(page, css.bg)).toEqual([255, 255, 255, 255]);
    expect(await rgba(page, css.fg)).toEqual([0, 0, 0, 255]);
  });
});

test.describe("settings colour rows", () => {
  for (const w of [320, 600]) {
    test(`AC-036-67: at ${w} px there is no horizontal scroll and the rows stay inside the window`, async ({
      page,
    }) => {
      await installMock(page, { region: "valid", onboardingDone: true });
      await page.setViewportSize({ width: w, height: 800 });
      await page.goto("/settings");
      await page.waitForLoadState("networkidle");
      await expect(page.getByTestId("color-preview")).toBeVisible();
      const res = await page.evaluate(() => {
        const se = document.scrollingElement as HTMLElement;
        const bad: string[] = [];
        if (se.scrollWidth > se.clientWidth) bad.push("page scrolls horizontally");
        const W = window.innerWidth;
        for (const row of document.querySelectorAll("[data-testid=color-setting]")) {
          if (row.getBoundingClientRect().right > W + 0.5) bad.push("row wider than the window");
        }
        return bad;
      });
      expect(res).toEqual([]);
    });
  }
});

const KEYS = ["appearance.frame_color", "overlay.bg_color", "overlay.text_color"];

for (const dsf of [1, 2]) {
  test.describe(`colour popover placement, deviceScaleFactor ${dsf}`, () => {
    test.use({ deviceScaleFactor: dsf });
    for (const w of [320, 639, 640, 900]) {
      for (const h of [373, 600]) {
        test(`AC-036-78: ${w}x${h} the popover of every row stays inside the window`, async ({ page }) => {
          await installMock(page, { region: "valid", onboardingDone: true });
          await page.setViewportSize({ width: w, height: h });
          await page.goto("/settings");
          await page.waitForLoadState("networkidle");
          for (const key of KEYS) {
            const swatch = page.getByTestId(`color-swatch-${key}`);
            await swatch.scrollIntoViewIfNeeded();
            await swatch.click();
            const pop = page.getByTestId("color-popover");
            await expect(pop).toBeVisible();
            const m = await page.evaluate((k) => {
              const p = document.querySelector("[data-testid=color-popover]") as HTMLElement;
              const a = document.querySelector(`[data-testid="color-swatch-${k}"]`) as HTMLElement;
              const r = p.getBoundingClientRect();
              const ar = a.getBoundingClientRect();
              const se = document.scrollingElement as HTMLElement;
              const small = [...p.querySelectorAll("[data-testid=color-swatch], [data-testid=color-basic]")]
                .map((e) => e.getBoundingClientRect())
                .filter((b) => b.width < 24 || b.height < 24).length;
              return {
                left: r.left,
                right: r.right,
                top: r.top,
                bottom: r.bottom,
                width: r.width,
                aTop: ar.top,
                aBottom: ar.bottom,
                aLeft: ar.left,
                W: window.innerWidth,
                H: window.innerHeight,
                hscroll: se.scrollWidth > se.clientWidth,
                small,
              };
            }, key);
            expect(m.left, key).toBeGreaterThanOrEqual(-1);
            expect(m.right, key).toBeLessThanOrEqual(m.W + 1);
            expect(m.top, key).toBeGreaterThanOrEqual(-1);
            expect(m.bottom, key).toBeLessThanOrEqual(m.H + 1);
            expect(m.hscroll, key).toBe(false);
            expect(m.small, key).toBe(0);
            if (w >= 640) {
              expect(Math.abs(m.width - 280), key).toBeLessThanOrEqual(1);
              expect(m.left, key).toBeGreaterThanOrEqual(7);
            } else {
              expect(Math.abs(m.width - (w - 16)), key).toBeLessThanOrEqual(1);
              expect(Math.abs(m.left - 8), key).toBeLessThanOrEqual(1);
            }
            // 4 px under the swatch, or 4 px above it when flipped.
            const under = Math.abs(m.top - (m.aBottom + 4)) <= 1;
            const above = Math.abs(m.bottom - (m.aTop - 4)) <= 1;
            expect(under || above, `${key}: neither under nor above the swatch`).toBe(true);
            await page.keyboard.press("Escape");
            await expect(pop).toHaveCount(0);
          }
        });
      }
    }
  });
}

test.describe("status pill spinner", () => {
  test.use({ reducedMotion: "no-preference" });
  test("AC-036-44: the icon turns; with reduced motion it stands still", async ({ page, browser }) => {
    await installMock(page, { region: "valid", running: true });
    await page.setViewportSize({ width: 1000, height: 800 });
    await page.goto("/");
    await page.waitForLoadState("networkidle");
    await emitEvent(page, "pipeline://state", { status: "ocr", running: true });
    const spin = page.getByTestId("status-spinner");
    await expect(spin).toBeVisible();
    expect(await spin.evaluate((e) => getComputedStyle(e).animationName)).toContain("spin");

    const ctx = await browser.newContext({ reducedMotion: "reduce", viewport: { width: 1000, height: 800 } });
    const p2 = await ctx.newPage();
    await installMock(p2, { region: "valid", running: true });
    await p2.goto("/");
    await p2.waitForLoadState("networkidle");
    await emitEvent(p2, "pipeline://state", { status: "translating", running: true });
    await expect(p2.getByTestId("status-spinner")).toBeVisible();
    expect(await p2.getByTestId("status-spinner").evaluate((e) => getComputedStyle(e).animationName)).toBe(
      "none",
    );
    await ctx.close();
  });
});
