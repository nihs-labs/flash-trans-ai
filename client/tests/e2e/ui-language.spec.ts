// SPEC-030 AC-030-42 — every main-window page keeps the SPEC-028 layout in every UI language, at the
// floor and boundary sizes and at 100 % / 150 % zoom. NFR-030-01: switching language is quick.
import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import { layoutFor } from "../../src/lib/design/breakpoints";
import { measure } from "./measure";
import { installMock } from "./mock-ipc";

const LANGS = ["vi", "en", "ja"] as const;
const WIDTHS = [320, 639, 640, 899, 900];
const HEIGHTS = [373, 600];
const ROUTES = ["/", "/models", "/history", "/dictionary", "/settings"];

async function open(page: Page, route: string, lang: (typeof LANGS)[number]): Promise<void> {
  await installMock(page, { uiLanguage: lang });
  await page.goto(route);
  await page.waitForLoadState("networkidle");
}

async function settle(page: Page, w: number): Promise<void> {
  const tier = layoutFor(w);
  await page.waitForFunction((t) => {
    const shell = document.querySelector("[data-testid=app-shell]");
    return !shell || shell.getAttribute("data-layout") === t;
  }, tier);
}

for (const dsf of [1, 1.5]) {
  test.describe(`device scale ${dsf}`, () => {
    test.use({ deviceScaleFactor: dsf });
    for (const lang of LANGS) {
      for (const route of ROUTES) {
        test(`AC-030-42: ${route} in ${lang} has no overflow at the SPEC-028 sizes (x${dsf})`, async ({
          page,
        }) => {
          await open(page, route, lang);
          await expect(page.locator("html")).toHaveAttribute("lang", lang);
          const problems: string[] = [];
          // Browser zoom 150 % only changes the CSS viewport (a 480 px window at 150 % is a 320 px
          // viewport), which the widths below already cover.
          for (const h of HEIGHTS) {
            for (const w of WIDTHS) {
              await page.setViewportSize({ width: w, height: h });
              await settle(page, w);
              for (const what of await measure(page)) problems.push(`${w}x${h}: ${what}`);
            }
          }
          expect(problems).toEqual([]);
        });
      }
    }
  });
}

test("NFR-030-01: changing the language on the Settings page is done within 200 ms", async ({ page }) => {
  await open(page, "/settings", "vi");
  await page.setViewportSize({ width: 1000, height: 800 });
  const group = page.getByRole("group", { name: "Ngôn ngữ giao diện" });
  await expect(group).toBeVisible();
  const ms = await page.evaluate(async () => {
    const t0 = performance.now();
    const btn = [...document.querySelectorAll<HTMLButtonElement>('[role="group"] button')].find(
      (b) => b.textContent?.trim() === "English",
    );
    btn?.click();
    await new Promise<void>((resolve) => {
      const check = () =>
        document.documentElement.lang === "en" && document.querySelector("h1")?.textContent === "Settings"
          ? resolve()
          : requestAnimationFrame(check);
      check();
    });
    return performance.now() - t0;
  });
  expect(ms).toBeLessThan(200);
});

// ---- SPEC-030 §4.8: only the string set of the language in use is loaded ---------------------

const SETS = Object.fromEntries(
  LANGS.map((l) => [
    l,
    JSON.parse(
      readFileSync(new URL(`../../src/lib/i18n/locales/${l}.json`, import.meta.url), "utf8"),
    ) as Record<string, string | boolean>,
  ]),
) as Record<(typeof LANGS)[number], Record<string, string | boolean>>;
const AUTO = {
  vi: SETS.vi["lang.auto"] as string,
  en: SETS.en["lang.auto"] as string,
  ja: SETS.ja["lang.auto"] as string,
};
const CHUNK = "**/_app/immutable/chunks/*.js";
const CHUNK_URL = /\/_app\/immutable\/chunks\/[^/]+\.js$/;

/** Which language's string set a chunk holds, by the `lang.auto` value only that set has. */
function chunkLang(body: string): (typeof LANGS)[number] | null {
  return LANGS.find((l) => body.includes(AUTO[l])) ?? null;
}

async function openCached(page: Page, lang: (typeof LANGS)[number]): Promise<void> {
  await page.addInitScript((l) => localStorage.setItem("ft.ui_language", l), lang);
  await installMock(page, { uiLanguage: lang });
}

test("AC-030-45: the vi chunk is fetched once and the en / ja chunks never", async ({ page }) => {
  await openCached(page, "vi");
  const seen: string[] = [];
  page.on("response", async (res) => {
    if (!CHUNK_URL.test(res.url())) return;
    const l = chunkLang(await res.text());
    if (l) seen.push(l);
  });
  await page.goto("/");
  await page.waitForLoadState("networkidle");
  await page.waitForTimeout(1000);
  expect(seen).toEqual(["vi"]);
});

test("AC-030-46: a slow vi chunk never shows raw keys; the vi text appears when it arrives", async ({
  page,
}) => {
  await openCached(page, "vi");
  await page.addInitScript(() => {
    const w = window as unknown as { __raw: string[] };
    w.__raw = [];
    const RAW = /^[a-z0-9_]+(\.[a-z0-9_]+)+$/;
    const scan = (root: Node) => {
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      for (let n = walker.nextNode(); n; n = walker.nextNode()) {
        const s = (n.textContent ?? "").trim();
        if (RAW.test(s)) w.__raw.push(s);
      }
      if (root instanceof Element) {
        for (const el of [root, ...root.querySelectorAll("*")]) {
          for (const a of ["aria-label", "title", "placeholder"]) {
            const v = el.getAttribute(a)?.trim() ?? "";
            if (RAW.test(v)) w.__raw.push(v);
          }
        }
      }
    };
    new MutationObserver((ms) => {
      for (const m of ms) {
        if (m.type === "attributes" && m.target instanceof Element) scan(m.target);
        else if (m.type === "characterData") scan(m.target.parentNode ?? m.target);
        else m.addedNodes.forEach(scan);
      }
    }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
  });
  let heldMs = 0;
  await page.route(CHUNK, async (route) => {
    const res = await route.fetch();
    const body = await res.text();
    if (chunkLang(body) === "vi") {
      heldMs = 500;
      await new Promise((r) => setTimeout(r, 500));
    }
    await route.fulfill({ response: res, body });
  });
  await page.goto("/");
  await expect(page.getByRole("navigation", { name: "Điều hướng chính" })).toBeVisible();
  await page.waitForTimeout(300);
  expect(heldMs).toBe(500);
  const raw = await page.evaluate(() => (window as unknown as { __raw: string[] }).__raw);
  // Only strings that are keys of the string set count (a name such as `llama.cpp` is not one).
  expect(raw.filter((k) => k in SETS.vi || `${k}.other` in SETS.vi)).toEqual([]);
});

test("NFR-030-05: the startup string chunk loads within 100 ms on loopback", async ({ page }) => {
  await openCached(page, "vi");
  const urls: string[] = [];
  page.on("response", async (res) => {
    if (CHUNK_URL.test(res.url()) && chunkLang(await res.text()) === "vi") urls.push(res.url());
  });
  await page.goto("/");
  await page.waitForLoadState("networkidle");
  expect(urls).toHaveLength(1);
  const ms = await page.evaluate((u) => {
    const e = (performance.getEntriesByType("resource") as PerformanceResourceTiming[]).find(
      (r) => r.name === u,
    );
    return e ? e.responseEnd - e.startTime : -1;
  }, urls[0]);
  expect(ms).toBeGreaterThanOrEqual(0);
  expect(ms).toBeLessThanOrEqual(100);
});
