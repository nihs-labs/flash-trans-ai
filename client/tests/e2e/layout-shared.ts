// SPEC-028 — helpers + scenarios shared by layout.spec.ts and layout-matrix.spec.ts.
import { expect, type Page } from "@playwright/test";
import { layoutFor } from "../../src/lib/design/breakpoints";
import { measure } from "./measure";
import { emitPermissionRequired, emitResult, installMock, type Fixture } from "./mock-ipc";

export type VP = { w: number; h: number };

/** AC-028-16 matrix: the full grid for the threshold widths, H = 560 only for the others. */
export const FULL_W = [320, 639, 640, 899, 900];
export const ALL_H = [373, 560, 900];
export const MATRIX: VP[] = [
  ...FULL_W.flatMap((w) => ALL_H.map((h) => ({ w, h }))),
  ...[480, 768, 1100, 1440].map((w) => ({ w, h: 560 })),
];

export async function open(
  page: Page,
  route: string,
  fx: Fixture,
  vp: VP = { w: 1000, h: 800 },
): Promise<void> {
  await installMock(page, fx);
  await page.setViewportSize({ width: vp.w, height: vp.h });
  await page.goto(route);
  await page.waitForLoadState("networkidle");
  await settle(page, vp.w);
}

/** Waits until the shell (when the route has one) shows the tier for this width. */
export async function settle(page: Page, w: number): Promise<void> {
  const tier = layoutFor(w);
  await page.waitForFunction((t) => {
    const shell = document.querySelector("[data-testid=app-shell]");
    return !shell || shell.getAttribute("data-layout") === t;
  }, tier);
}

/** Brings up every warning of AC-028-23: RAM / OCR (after "Bắt đầu dịch") and the permission guide. */
export async function showAllWarnings(page: Page): Promise<void> {
  await page.getByTestId("toggle-translate").click();
  await expect(page.getByTestId("ram-warning")).toBeVisible();
  await emitPermissionRequired(page);
  await page.getByTestId("permission-guide").getByRole("button").first().click({ timeout: 5000 });
}

export async function resize(page: Page, vp: VP): Promise<void> {
  await page.setViewportSize({ width: vp.w, height: vp.h });
  await settle(page, vp.w);
}

export interface Problem {
  vp: string;
  what: string;
}

export async function sweep(page: Page, vps: VP[] = MATRIX): Promise<Problem[]> {
  const problems: Problem[] = [];
  for (const vp of vps) {
    await resize(page, vp);
    for (const what of await measure(page)) {
      if (!problems.some((p) => p.what === what)) problems.push({ vp: `${vp.w}x${vp.h}`, what });
    }
  }
  return problems;
}

export const box = (page: Page, sel: string) =>
  page
    .locator(sel)
    .first()
    .evaluate((e) => {
      const r = e.getBoundingClientRect();
      return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height };
    });

// ---------------------------------------------------------------- AC-028-16 / 17 / 30 / 38

export interface Scenario {
  name: string;
  route: string;
  fx: Fixture;
  emit?: boolean;
  permission?: boolean;
  allWarnings?: boolean;
}

export const SCENARIOS: Scenario[] = [
  { name: "translate, no region (a)", route: "/", fx: { region: "none" } },
  {
    name: "translate, region + results (b)",
    route: "/",
    fx: { region: "valid", running: true, saver: true, pinned: true, longText: true },
    emit: true,
  },
  { name: "translate, invalid region (c)", route: "/", fx: { region: "invalid" } },
  {
    name: "translate, all warnings (d)",
    route: "/",
    fx: { region: "valid", warnings: true, longText: true },
    allWarnings: true,
  },
  {
    name: "translate, dev build permission note (d)",
    route: "/",
    fx: { region: "valid", warnings: true, devNote: true },
    permission: true,
  },
  { name: "library with every state (e)", route: "/models", fx: { models: true, longText: true } },
  { name: "history (f)", route: "/history", fx: { history: 20, longText: true } },
  { name: "settings (g)", route: "/settings", fx: {} },
  { name: "dictionary (h)", route: "/dictionary", fx: { dict: true } },
  { name: "dictionary sources (h)", route: "/dictionary/sources", fx: { dict: true } },
  { name: "update banner (k)", route: "/", fx: { region: "none", updateBanner: true } },
  { name: "welcome (l)", route: "/welcome", fx: { onboardingDone: false } },
];

/** Opens a scenario in the state the matrix sweeps (results, warnings, dictionary detail, ...). */
export async function prepareScenario(page: Page, s: Scenario, fx: Fixture = s.fx): Promise<void> {
  await open(page, s.route, fx);
  if (s.emit) await emitResult(page, true);
  if (s.permission) await emitPermissionRequired(page);
  if (s.allWarnings) await showAllWarnings(page);
  if (s.route === "/dictionary") {
    await page.locator("input").first().fill("勉強");
    await page.locator(".results li button").first().click({ timeout: 5000 });
    await page.locator(".detail .entry").waitFor({ state: "visible" });
  }
}
