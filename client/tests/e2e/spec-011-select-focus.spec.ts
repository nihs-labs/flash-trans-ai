// SPEC-011 AC-011-08 — every `select.box` (Settings, History, ...) shows the focus ring when
// reached with the keyboard. WebKit on macOS paints no box-shadow on a native select, so the
// selects use `appearance: none` + a self-drawn arrow (app.css `select.box.box`).
import { expect, test } from "@playwright/test";
import { installMock } from "./mock-ipc";

const ROUTES = ["/settings", "/history"] as const;

for (const route of ROUTES) {
  test(`AC-011-08: selects on ${route} get a focus ring from the keyboard`, async ({ page }) => {
    await installMock(page, { region: "valid", onboardingDone: true });
    await page.setViewportSize({ width: 900, height: 700 });
    await page.goto(route);
    await page.waitForLoadState("networkidle");
    const count = await page.locator("select.box").count();
    expect(count).toBeGreaterThan(0);
    const seen = new Set<number>();
    await page.locator("body").click({ position: { x: 1, y: 1 } });
    for (let i = 0; i < 80 && seen.size < count; i++) {
      await page.keyboard.press("Tab");
      const info = await page.evaluate(() => {
        const el = document.activeElement as HTMLSelectElement | null;
        if (!el || el.tagName !== "SELECT") return null;
        const cs = getComputedStyle(el);
        const all = Array.from(document.querySelectorAll("select.box"));
        return {
          index: all.indexOf(el),
          focusVisible: el.matches(":focus-visible"),
          boxShadow: cs.boxShadow,
          appearance: cs.appearance,
        };
      });
      if (!info) continue;
      seen.add(info.index);
      expect(info.focusVisible).toBe(true);
      expect(info.appearance).toBe("none");
      expect(info.boxShadow).not.toBe("none");
    }
    expect(seen.size).toBe(count);
  });
}
