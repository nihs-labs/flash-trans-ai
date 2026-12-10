// SPEC-028 — layout checks in real browsers (Chromium + WebKit) on the production build.
import { expect, test } from "@playwright/test";
import { measure } from "./measure";
import { LONG_ID, LONG_WORD, callCounts, emitPermissionRequired, emitResult, installMock } from "./mock-ipc";
import { SCENARIOS, box, open, prepareScenario, resize, showAllWarnings, sweep } from "./layout-shared";

test.describe("no horizontal overflow, no overlap", () => {
  for (const s of SCENARIOS) {
    test(`AC-028-16, AC-028-17, AC-028-30: ${s.name}`, async ({ page }) => {
      test.setTimeout(120_000);
      await prepareScenario(page, s);
      const problems = await sweep(page);
      expect(problems).toEqual([]);
    });
  }

  test("AC-028-38: zoomed viewports (125%, 150%) pass the same checks", async ({ page }) => {
    // 960x640 @125% = 768x512, @150% = 640x427; 480x560 @150% = 320x373
    const vps = [
      { w: 768, h: 512 },
      { w: 640, h: 427 },
      { w: 320, h: 373 },
    ];
    const expectLevel = ["medium", "medium", "narrow"];
    await open(page, "/", { region: "valid", running: true, longText: true });
    for (let i = 0; i < vps.length; i++) {
      await resize(page, vps[i]);
      await expect(page.getByTestId("app-shell")).toHaveAttribute("data-layout", expectLevel[i]);
      await expect(page.getByTestId("app-shell")).toHaveAttribute("data-short", "true");
    }
    for (const route of ["/", "/models", "/history", "/settings", "/dictionary"]) {
      await page.goto(route);
      await page.waitForLoadState("networkidle");
      for (const vp of vps) {
        await resize(page, vp);
        expect(await measure(page), `${route} ${vp.w}x${vp.h}`).toEqual([]);
      }
    }
  });

  test("AC-028-37: layout tier and positions do not depend on deviceScaleFactor", async ({ browser }) => {
    const rects: Record<string, number>[] = [];
    for (const dsf of [1, 1.5, 2]) {
      const ctx = await browser.newContext({ viewport: { width: 800, height: 600 }, deviceScaleFactor: dsf });
      const page = await ctx.newPage();
      await installMock(page, { region: "valid" });
      await page.goto("/");
      await page.waitForLoadState("networkidle");
      await expect(page.getByTestId("app-shell")).toHaveAttribute("data-layout", "medium");
      const r = await page.evaluate(() => {
        const get = (s: string) => document.querySelector(s)!.getBoundingClientRect();
        const side = get("aside");
        const card = get("[data-testid=region-card]");
        const h1 = get("h1");
        return { side: side.width, cardTop: card.top, cardLeft: card.left, cardW: card.width, h1: h1.top };
      });
      rects.push(r);
      await ctx.close();
    }
    for (const r of rects.slice(1)) {
      for (const k of Object.keys(r)) expect(Math.abs(r[k] - rects[0][k])).toBeLessThanOrEqual(1);
    }
  });
});

// ---------------------------------------------------------------- shell

test.describe("shell", () => {
  test("AC-028-05, AC-028-06, AC-028-07: medium rail is 72px, tooltip stays inside the window", async ({
    page,
  }) => {
    await open(page, "/history", {}, { w: 800, h: 600 });
    expect((await box(page, "aside")).width).toBeGreaterThanOrEqual(71);
    expect((await box(page, "aside")).width).toBeLessThanOrEqual(73);
    const link = page.getByRole("link", { name: "Cài đặt" });
    await link.focus();
    const tip = page.getByRole("tooltip");
    await expect(tip).toBeVisible();
    const r = await tip.evaluate((e) => {
      const b = e.getBoundingClientRect();
      return { l: b.left, r: b.right, t: b.top, b: b.bottom };
    });
    expect(r.l).toBeGreaterThanOrEqual(0);
    expect(r.r).toBeLessThanOrEqual(800);
    expect(r.b).toBeLessThanOrEqual(600);
    await page.keyboard.press("Escape");
    await expect(tip).toBeHidden();
  });

  test("AC-028-08, AC-028-10: narrow bars are 48 / 56px and tap targets are >= 44px at 320x373", async ({
    page,
  }) => {
    await open(page, "/history", { history: 20 }, { w: 320, h: 373 });
    const top = await box(page, "header.topbar");
    const bottom = await box(page, "nav.bottombar");
    expect(Math.abs(top.height - 48)).toBeLessThanOrEqual(1);
    expect(Math.abs(bottom.height - 56)).toBeLessThanOrEqual(1);
    const items = await page.locator("nav.bottombar a").evaluateAll((els) =>
      els.map((e) => {
        const r = e.getBoundingClientRect();
        const label = e.querySelector("span") as HTMLElement;
        const fs = getComputedStyle(label).fontSize;
        return { w: r.width, h: r.height, clipped: label.scrollWidth > label.clientWidth, fs };
      }),
    );
    expect(items).toHaveLength(5);
    for (const i of items) {
      expect(i.w).toBeGreaterThanOrEqual(44);
      expect(i.h).toBeGreaterThanOrEqual(44);
      expect(i.clipped).toBe(false);
      expect(i.fs).toBe("11px");
    }
  });

  test("AC-028-11: the last list item stays 8px above the bottom bar", async ({ page }) => {
    await open(page, "/history", { history: 20 }, { w: 320, h: 373 });
    await page.locator("main").evaluate((m) => (m.scrollTop = m.scrollHeight));
    await page.waitForTimeout(100);
    const last = await page.locator("[data-testid=history-list] > li").last().boundingBox();
    const bar = await box(page, "nav.bottombar");
    expect(last).not.toBeNull();
    expect(bar.top - (last!.y + last!.height)).toBeGreaterThanOrEqual(8);
  });

  test("AC-028-13: at 900x373 every nav item and theme button is reachable", async ({ page }) => {
    await open(page, "/", { region: "none" }, { w: 900, h: 373 });
    const side = page.locator("aside");
    const overflowY = await side.evaluate((e) => getComputedStyle(e).overflowY);
    expect(["auto", "scroll"]).toContain(overflowY);
    await expect(page.getByText("Dịch màn hình offline")).toBeHidden();
    for (const n of ["Dịch", "Từ điển", "Lịch sử", "Thư viện", "Cài đặt"]) {
      const l = page.locator("aside nav").getByRole("link", { name: n });
      await l.scrollIntoViewIfNeeded();
      await expect(l).toBeInViewport();
    }
    for (const n of ["Theo hệ thống", "Sáng", "Tối"]) {
      const b = page.locator("aside").getByRole("button", { name: n });
      await b.scrollIntoViewIfNeeded();
      await expect(b).toBeInViewport();
    }
  });

  test("AC-028-12: resizing across thresholds keeps typed context", async ({ page }) => {
    await open(page, "/", { region: "valid", running: true }, { w: 1000, h: 700 });
    await page.locator("#ctx-input").fill("tài liệu kho");
    const before = await callCounts(page);
    for (const w of [500, 1000, 700, 1000]) await resize(page, { w, h: 700 });
    await expect(page.locator("#ctx-input")).toHaveValue("tài liệu kho");
    // no remount: nothing was fetched again (pipeline_state / models_list / region_get ...)
    expect(await callCounts(page)).toEqual(before);
  });

  test("AC-028-12: resizing across thresholds keeps the dictionary query and detail", async ({ page }) => {
    await open(page, "/dictionary", { dict: true }, { w: 1000, h: 700 });
    await page.locator("input").first().fill("勉強");
    await page.locator(".results li button").first().click();
    await page.locator(".detail .entry").waitFor({ state: "visible" });
    await page.waitForTimeout(600); // let the search debounce finish before sampling
    const before = await callCounts(page);
    for (const w of [500, 1000]) await resize(page, { w, h: 700 });
    await expect(page.locator("input").first()).toHaveValue("勉強");
    await expect(page.locator(".detail .entry")).toBeVisible();
    expect(await callCounts(page)).toEqual(before);
  });
});

// ---------------------------------------------------------------- translate page

test.describe("translate page", () => {
  test("AC-028-19: hero illustration is beside (wide/medium) or below (narrow) the CTA", async ({ page }) => {
    await open(page, "/", { region: "none" }, { w: 1000, h: 700 });
    for (const w of [1000, 700]) {
      await resize(page, { w, h: 700 });
      const cta = await box(page, ".cta");
      const ill = await box(page, "[data-testid=hero-illustration]");
      expect(ill.left, `W=${w}`).toBeGreaterThanOrEqual(cta.right - 0.5);
    }
    await resize(page, { w: 320, h: 700 });
    const cta = await box(page, ".cta");
    const ill = await box(page, "[data-testid=hero-illustration]");
    expect(ill.top).toBeGreaterThanOrEqual(cta.bottom - 0.5);
    expect(ill.height).toBeLessThanOrEqual(180.5);
  });

  test("AC-028-20: region card is 3 columns, then buttons below, then single column", async ({ page }) => {
    await open(page, "/", { region: "valid", running: true, saver: true }, { w: 1000, h: 700 });
    const geo = async () => ({
      thumb: await page.locator(".thumb").isVisible(),
      info: await box(page, ".region .info"),
      btn: await box(page, ".region .btns .btn"),
      btns: await box(page, ".region .btns"),
    });
    let g = await geo();
    expect(g.btn.left).toBeGreaterThanOrEqual(g.info.right - 0.5); // third column
    await resize(page, { w: 700, h: 700 });
    g = await geo();
    expect(g.thumb).toBe(true);
    expect(g.btn.top).toBeGreaterThanOrEqual(g.info.bottom - 0.5);
    await resize(page, { w: 320, h: 700 });
    g = await geo();
    expect(g.thumb).toBe(false);
    expect(g.btn.top).toBeGreaterThanOrEqual(g.info.bottom - 0.5);
  });

  test("AC-028-21, AC-028-22, AC-028-35: status cards stack when narrow; recent rows stack; long names truncate with title", async ({
    page,
  }) => {
    await open(page, "/", { region: "valid", running: true, longText: true }, { w: 1000, h: 700 });
    await emitResult(page, false);
    const cards = page.locator("[data-testid=status-card]");
    const pos = async () => ({ a: await cards.nth(0).boundingBox(), b: await cards.nth(1).boundingBox() });
    let p = await pos();
    expect(Math.abs(p.a!.y - p.b!.y)).toBeLessThan(1);
    await resize(page, { w: 700, h: 700 });
    p = await pos();
    expect(Math.abs(p.a!.y - p.b!.y)).toBeLessThan(1);
    await resize(page, { w: 320, h: 700 });
    p = await pos();
    expect(p.b!.y).toBeGreaterThanOrEqual(p.a!.y + p.a!.height - 0.5);
    const row = page.locator("[data-testid=history] li").first();
    const o = await row.locator(".o").boundingBox();
    const t = await row.locator(".t").boundingBox();
    expect(t!.y).toBeGreaterThanOrEqual(o!.y + o!.height - 0.5);
    const val = cards.nth(1).locator(".val");
    expect(await val.getAttribute("title")).toBe(LONG_ID);
    const m = await val.evaluate((e) => ({
      over: e.scrollWidth > e.clientWidth,
      h: e.getBoundingClientRect().height,
      lh: parseFloat(getComputedStyle(e).lineHeight) || 20,
    }));
    expect(m.over).toBe(true);
    expect(m.h).toBeLessThanOrEqual(m.lh * 1.5);
    await cards.nth(1).getByRole("link").scrollIntoViewIfNeeded();
    await expect(cards.nth(1).getByRole("link")).toBeInViewport();
  });

  test("AC-028-23: every warning is shown in full at 320px", async ({ page }) => {
    await open(page, "/", { region: "valid", warnings: true }, { w: 320, h: 373 });
    await showAllWarnings(page);
    // every warning of the AC is on screen: permission guide + restart button, RAM, OCR, shortcut, AI banner, active-model warning
    for (const id of [
      "permission-guide",
      "restart-app",
      "ram-warning",
      "ocr-warning",
      "shortcut-issue",
      "ai-banner",
      "active-blocked",
    ]) {
      await expect(page.getByTestId(id), id).toBeVisible();
    }
    const bad = await page
      .locator(".alert")
      .evaluateAll((els) =>
        els
          .filter((e) => e.scrollWidth > e.clientWidth || getComputedStyle(e).textOverflow === "ellipsis")
          .map((e) => e.className),
      );
    expect(bad).toEqual([]);
    expect(await measure(page)).toEqual([]);
    const x = page.locator("[data-testid=ai-banner] .x");
    const banner = await box(page, "[data-testid=ai-banner]");
    const xb = await x.boundingBox();
    expect(xb!.x + xb!.width).toBeLessThanOrEqual(banner.right + 0.5);
    expect(xb!.x).toBeGreaterThan(banner.left + banner.width / 2);
  });

  test("AC-028-23: the dev-build permission note is shown in full at 320px", async ({ page }) => {
    await open(page, "/", { region: "valid", warnings: true, devNote: true }, { w: 320, h: 373 });
    await emitPermissionRequired(page);
    const note = page.getByTestId("permission-dev-note");
    await expect(note).toBeVisible();
    expect(await note.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
    expect(await measure(page)).toEqual([]);
  });

  test("AC-028-34: update banner wraps inside the content width at 320px", async ({ page }) => {
    await open(page, "/", { region: "none", updateBanner: true }, { w: 320, h: 600 });
    const banner = await box(page, ".banner");
    expect(banner.right).toBeLessThanOrEqual(320.5);
    expect(banner.left).toBeGreaterThanOrEqual(0);
    expect(await measure(page)).toEqual([]);
    await resize(page, { w: 1440, h: 800 });
    expect((await box(page, ".banner")).right).toBeLessThanOrEqual(1440);
  });

  for (const w of [320, 1440]) {
    test(`AC-028-33: toasts fit the window and clear the bottom bar (W=${w})`, async ({ page }) => {
      await open(page, "/models", { models: true }, { w, h: 600 });
      const enabled = page.locator("button.btn:not([disabled])", { hasText: /Tải về/ });
      for (const i of [0, 1]) {
        // a toast may cover the next button: trigger the real click handler directly
        await enabled.nth(i).evaluate((e) => (e as HTMLElement).click());
      }
      await page.waitForSelector("[data-testid=toast]");
      const toasts = await page
        .getByTestId("toast")
        .evaluateAll((els) => els.map((e) => e.getBoundingClientRect().toJSON()));
      expect(toasts.length).toBeGreaterThan(0);
      for (const t of toasts) {
        expect(t.width).toBeLessThanOrEqual(Math.min(360, w - 32) + 0.5);
        expect(t.right).toBeLessThanOrEqual(w);
      }
      const act = await page
        .getByTestId("toast-action")
        .first()
        .evaluate((e) => ({ clipped: e.scrollWidth > e.clientWidth, t: e.textContent?.trim() }));
      expect(act.clipped).toBe(false);
      expect(act.t).toBe("Thử lại");
      if (w < 640) {
        const bar = await box(page, "nav.bottombar");
        const lowest = Math.max(...toasts.map((t) => t.bottom));
        expect(bar.top - lowest).toBeGreaterThanOrEqual(8);
      }
    });
  }
});

// ---------------------------------------------------------------- library

test.describe("library", () => {
  test("AC-028-24: column count follows the content width, one column when narrow", async ({ page }) => {
    await open(page, "/models", { models: true }, { w: 1440, h: 800 });
    for (const w of [1440, 900, 640, 320]) {
      await resize(page, { w, h: 800 });
      const g = await page.evaluate(() => {
        const sec = document.querySelector("section.cards") as HTMLElement;
        const cols = getComputedStyle(sec).gridTemplateColumns.split(" ").length;
        const cards = [...sec.querySelectorAll("article")].map((a) => a.getBoundingClientRect());
        return {
          cols,
          secW: sec.getBoundingClientRect().width,
          maxW: Math.max(...cards.map((c) => c.width)),
        };
      });
      expect(g.maxW, `W=${w}`).toBeLessThanOrEqual(g.secW + 0.5);
      const expected = Math.max(1, Math.floor((g.secW + 14) / (320 + 14)));
      expect(g.cols, `W=${w}`).toBe(w < 640 ? 1 : expected);
    }
  });

  test("AC-028-25: the 6 filters wrap without clipping labels", async ({ page }) => {
    await open(page, "/models", { models: true }, { w: 640, h: 700 });
    for (const w of [640, 320]) {
      await resize(page, { w, h: 700 });
      const res = await page.locator(".tabs button").evaluateAll((els) => ({
        n: els.length,
        clipped: els.filter((e) => e.scrollWidth > e.clientWidth).length,
        pressed: els.filter((e) => e.getAttribute("aria-pressed") === "true").length,
      }));
      expect(res.n).toBe(6);
      expect(res.clipped).toBe(0);
      expect(res.pressed).toBe(1);
    }
    const tabs = page.locator(".tabs");
    const rows = await tabs
      .locator("button")
      .evaluateAll((els) => new Set(els.map((e) => Math.round(e.getBoundingClientRect().top))).size);
    expect(rows).toBeGreaterThan(1);
  });

  test("AC-028-26, AC-028-36: SPEC-026 reasons sit below their buttons and are never cut", async ({
    page,
  }) => {
    await open(page, "/models", { models: true, longText: true }, { w: 320, h: 700 });
    for (const w of [320, 640]) {
      await resize(page, { w, h: 700 });
      const res = await page.evaluate(() => {
        const bad: string[] = [];
        for (const card of document.querySelectorAll("article")) {
          const btn = card.querySelector("footer button.btn[disabled]");
          const reasons = card.querySelector("[data-testid=blocked-reasons]");
          if (btn && reasons) {
            if (reasons.getBoundingClientRect().top < btn.getBoundingClientRect().bottom - 0.5)
              bad.push("reason above button");
          }
          if (btn && btn.getBoundingClientRect().width > card.getBoundingClientRect().width)
            bad.push("button wider than card");
          for (const el of card.querySelectorAll(".tag, .desc, .err, .blocked li, .locked, .row span")) {
            const cs = getComputedStyle(el);
            if (cs.textOverflow === "ellipsis") bad.push(`ellipsis ${el.className}`);
            if (el.scrollWidth > el.clientWidth + 1) bad.push(`clipped ${el.className}`);
          }
          const meta = card.querySelector(".kind");
          if (meta) {
            for (const lang of card.querySelectorAll(".meta .tag.lang")) {
              const a = meta.getBoundingClientRect();
              const b = lang.getBoundingClientRect();
              const ix = Math.min(a.right, b.right) - Math.max(a.left, b.left);
              const iy = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
              if (ix > 1 && iy > 1) bad.push("kind overlaps language tag");
            }
          }
        }
        return bad;
      });
      expect(res, `W=${w}`).toEqual([]);
    }
  });

  test("AC-028-35: a 120-char model name is one truncated line with the full title", async ({ page }) => {
    await open(page, "/models", { models: true }, { w: 320, h: 700 });
    const name = page.locator(`article h3 .name[title="${LONG_ID}"]`).first();
    expect(await name.getAttribute("title")).toBe(LONG_ID);
    const m = await name.evaluate((e) => ({
      over: e.scrollWidth > e.clientWidth,
      h: e.getBoundingClientRect().height,
      lh: parseFloat(getComputedStyle(e).lineHeight) || 20,
    }));
    expect(m.over).toBe(true);
    expect(m.h).toBeLessThanOrEqual(m.lh * 1.5);
  });
});

// ---------------------------------------------------------------- history / settings / dictionary

test.describe("history, settings, dictionary", () => {
  test("AC-028-27: narrow history filters: search on its own row, selects share the next row", async ({
    page,
  }) => {
    await open(page, "/history", { history: 3 }, { w: 320, h: 700 });
    const s = await box(page, ".filters .search");
    const a = await page.locator(".filters select").nth(0).boundingBox();
    const b = await page.locator(".filters select").nth(1).boundingBox();
    expect(a!.y).toBeGreaterThanOrEqual(s.bottom - 0.5);
    expect(Math.abs(a!.y - b!.y)).toBeLessThan(1);
    expect(Math.abs(a!.width - b!.width)).toBeLessThanOrEqual(1);
    expect(s.width).toBeGreaterThan(a!.width + b!.width);
  });

  test("AC-028-28: narrow settings rows are one column, controls as wide as the row", async ({ page }) => {
    await open(page, "/settings", {}, { w: 320, h: 700 });
    const res = await page.evaluate(() => {
      const bad: string[] = [];
      for (const row of document.querySelectorAll(".row")) {
        const ctl = row.querySelector(".seg, select, input:not([type=checkbox]), .box");
        const t = row.querySelector(".t");
        if (!ctl || !t) continue;
        const rr = row.getBoundingClientRect();
        const cr = ctl.getBoundingClientRect();
        const cs = getComputedStyle(row);
        const inner = rr.width - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
        if (cr.top < t.getBoundingClientRect().bottom - 0.5) bad.push("control above label");
        if (ctl.matches(".seg, select, .box") && Math.abs(cr.width - inner) > 1)
          bad.push(`width ${cr.width} vs ${inner}`);
      }
      for (const b of document.querySelectorAll(".seg button"))
        if (b.scrollWidth > b.clientWidth + 1) bad.push("seg label clipped");
      return bad;
    });
    expect(res).toEqual([]);
  });

  test("AC-028-29: narrow dictionary stacks results (<= 240px, scrolling) above the detail", async ({
    page,
  }) => {
    await open(page, "/dictionary", { dict: true }, { w: 700, h: 700 });
    await page.locator("input").first().fill("勉強");
    await page.waitForSelector(".results li button");
    await resize(page, { w: 320, h: 700 });
    await page.locator(".results li button").first().click();
    await page.locator(".detail .entry").waitFor({ state: "visible" });
    const results = await box(page, ".results");
    const detail = await box(page, ".detail");
    expect(results.height).toBeLessThanOrEqual(240.5);
    expect(detail.top).toBeGreaterThanOrEqual(results.bottom - 0.5);
    expect(detail.top).toBeGreaterThanOrEqual(0);
    expect(detail.top).toBeLessThanOrEqual(700);
    const overflowY = await page.locator(".results").evaluate((e) => getComputedStyle(e).overflowY);
    expect(overflowY).toBe("auto");
    expect(await measure(page)).toEqual([]);
    await resize(page, { w: 700, h: 700 });
    const r2 = await box(page, ".results");
    const d2 = await box(page, ".detail");
    expect(d2.left).toBeGreaterThanOrEqual(r2.right - 0.5);
  });
});

// ---------------------------------------------------------------- dialogs

test.describe("dialogs", () => {
  for (const vp of [
    { w: 320, h: 373 },
    { w: 1440, h: 900 },
  ]) {
    test(`AC-028-31, AC-028-32: glossary dialog fits ${vp.w}x${vp.h}`, async ({ page }) => {
      await open(page, "/", { region: "valid", longText: true, glossary: 20 }, vp);
      await page.getByRole("button", { name: /Thuật ngữ/ }).click();
      const dlg = page.getByRole("dialog");
      await expect(dlg).toBeVisible();
      const b = await dlg.boundingBox();
      expect(b!.width).toBeLessThanOrEqual(vp.w - 32 + 0.5);
      expect(b!.height).toBeLessThanOrEqual(vp.h - 32 + 0.5);
      expect(b!.y).toBeGreaterThanOrEqual(0);
      expect(b!.y + b!.height).toBeLessThanOrEqual(vp.h + 0.5);
      // title row and action row stay inside the window while the 20-term list scrolls
      for (const part of ["header", "footer"]) {
        const r = await dlg.locator(part).boundingBox();
        expect(r!.y, part).toBeGreaterThanOrEqual(0);
        expect(r!.y + r!.height, part).toBeLessThanOrEqual(vp.h + 0.5);
      }
      const list = await dlg.locator(".list").evaluate((e) => ({
        scrolls: e.scrollHeight > e.clientHeight,
        overflowY: getComputedStyle(e).overflowY,
      }));
      if (vp.h < 600) expect(list).toEqual({ scrolls: true, overflowY: "auto" });
      if (vp.w < 640) {
        const inputs = await dlg.locator("form input").evaluateAll((els) =>
          els.map((e) => ({
            w: e.getBoundingClientRect().width,
            top: Math.round(e.getBoundingClientRect().top),
          })),
        );
        expect(new Set(inputs.map((i) => i.top)).size).toBe(3);
        const form = await dlg.locator("form").boundingBox();
        for (const i of inputs) expect(i.w).toBeGreaterThanOrEqual(form!.width - 1);
        const btns = await dlg
          .locator("form button")
          .evaluateAll((els) => els.map((e) => e.getBoundingClientRect().top));
        expect(btns.length).toBeGreaterThan(0);
        expect(btns[0]).toBeGreaterThan(inputs[2].top);
      }
    });

    test(`AC-028-31: release notes dialog fits ${vp.w}x${vp.h}`, async ({ page }) => {
      await open(page, "/history", { history: 1 }, vp);
      if (vp.w < 640) await page.getByRole("button", { name: /Thêm/ }).click();
      await page.getByTestId("app-version").click();
      const dlg = page.getByTestId("release-notes");
      await expect(dlg).toBeVisible();
      const b = await dlg.boundingBox();
      expect(b!.width).toBeLessThanOrEqual(vp.w - 32 + 0.5);
      expect(b!.height).toBeLessThanOrEqual(vp.h - 32 + 0.5);
      const foot = await dlg.locator(".foot").boundingBox();
      expect(foot!.y + foot!.height).toBeLessThanOrEqual(vp.h);
      expect(
        await dlg
          .locator(".head")
          .boundingBox()
          .then((h) => h!.y),
      ).toBeGreaterThanOrEqual(0);
    });

    test(`AC-028-31: confirm dialog fits ${vp.w}x${vp.h}`, async ({ page }) => {
      await open(page, "/history", { history: 1 }, vp);
      await page.getByTestId("history-clear").click();
      const dlg = page.getByRole("dialog");
      await expect(dlg).toBeVisible();
      const b = await dlg.boundingBox();
      expect(b!.width).toBeLessThanOrEqual(vp.w - 32 + 0.5);
      expect(b!.height).toBeLessThanOrEqual(vp.h - 32 + 0.5);
    });
  }
});

// ---------------------------------------------------------------- long text

test.describe("long text", () => {
  test("AC-028-18, AC-028-36: 300-char unbroken strings wrap and are not cut", async ({ page }) => {
    await open(page, "/", { region: "valid", running: true, longText: true }, { w: 320, h: 700 });
    await emitResult(page, true);
    const res = await page.evaluate((word) => {
      const bad: string[] = [];
      for (const el of document.querySelectorAll(
        ".original, .translation, .history .o, .history .t, #ctx-input",
      )) {
        const cs = getComputedStyle(el);
        const t = (el as HTMLElement).innerText ?? "";
        if (!t.includes(word.slice(0, 20)) && !(el as HTMLTextAreaElement).value) continue;
        if (cs.textOverflow === "ellipsis") bad.push(`ellipsis ${el.className}`);
        if (el.scrollWidth > el.clientWidth + 1) bad.push(`clipped ${el.className}`);
        if (!/anywhere|break-word/.test(cs.overflowWrap)) bad.push(`no wrap ${el.className}`);
      }
      return bad;
    }, LONG_WORD);
    expect(res).toEqual([]);
    expect(await measure(page)).toEqual([]);
  });

  test("AC-028-35: pinned region names and history chips truncate with a title", async ({ page }) => {
    await open(page, "/", { region: "valid", pinned: true }, { w: 320, h: 700 });
    const nm = page.locator(".nm").first();
    expect(await nm.getAttribute("title")).toBe(LONG_ID);
    expect(await nm.evaluate((e) => e.scrollWidth > e.clientWidth)).toBe(true);
  });

  test("AC-028-35: history region chip and model name truncate with a title", async ({ page }) => {
    await open(page, "/history", { history: 3, longText: true }, { w: 320, h: 700 });
    for (const sel of [".chip.id .truncate-id", ".model.truncate-id"]) {
      const el = page.locator(sel).first();
      expect(await el.getAttribute("title"), sel).toBe(LONG_ID);
      const m = await el.evaluate((e) => ({
        over: e.scrollWidth > e.clientWidth,
        h: e.getBoundingClientRect().height,
        lh: parseFloat(getComputedStyle(e).lineHeight) || 20,
      }));
      expect(m.over, sel).toBe(true);
      expect(m.h, sel).toBeLessThanOrEqual(m.lh * 1.5);
    }
  });
});

// ---------------------------------------------------------------- float window

test("AC-028-41: float window has no horizontal scroll at 320px", async ({ page }) => {
  await open(page, "/float", { region: "valid", running: true, longText: true }, { w: 320, h: 200 });
  await emitResult(page, true);
  await expect(page.locator(".tr")).toContainText("http");
  const res = await page.evaluate(() => {
    const se = document.scrollingElement as HTMLElement;
    const W = window.innerWidth;
    const bad: string[] = [];
    if (se.scrollWidth > se.clientWidth) bad.push("page scrolls horizontally");
    const bs = [...document.querySelectorAll("button")].map((b) => b.getBoundingClientRect());
    for (const r of bs) if (r.left < -0.5 || r.right > W + 0.5) bad.push("button outside");
    for (let i = 0; i < bs.length; i++)
      for (let j = i + 1; j < bs.length; j++) {
        const ix = Math.min(bs[i].right, bs[j].right) - Math.max(bs[i].left, bs[j].left);
        const iy = Math.min(bs[i].bottom, bs[j].bottom) - Math.max(bs[i].top, bs[j].top);
        if (ix > 1 && iy > 1) bad.push("buttons overlap");
      }
    return bad;
  });
  expect(res).toEqual([]);
});

// ---------------------------------------------------------------- NFR

test("NFR-028-01: dragging the viewport from 1440 to 320 causes no long task over 50ms", async ({
  page,
  browserName,
}) => {
  test.skip(browserName !== "chromium", "longtask observer is Chromium-only");
  await open(page, "/", { region: "valid", running: true }, { w: 1440, h: 800 });
  await page.evaluate(() => {
    const w = window as unknown as { __long: number[] };
    w.__long = [];
    new PerformanceObserver((l) => l.getEntries().forEach((e) => w.__long.push(e.duration))).observe({
      entryTypes: ["longtask"],
    });
  });
  for (let w = 1440; w >= 320; w -= 40) await page.setViewportSize({ width: w, height: 800 });
  await page.waitForTimeout(300);
  const long = await page.evaluate(() => (window as unknown as { __long: number[] }).__long);
  expect(long.filter((d) => d > 50)).toEqual([]);
});
