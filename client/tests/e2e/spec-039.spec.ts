// SPEC-039 — long translations stay readable and text does not jump while it streams:
// checks that need a real layout engine (Chromium + WebKit, scale 1 and 2).
import { expect, test, type Browser, type Page } from "@playwright/test";
import { emitEvent, installMock, type Fixture } from "./mock-ipc";

const SCALES = [1, 2] as const;

const WORDS = "Tôi thích đọc sách vào buổi sáng khi trời còn mát và những con phố vẫn còn yên tĩnh".split(
  " ",
);
/** `n` words of Vietnamese-looking text; every 7th word carries its index, so the text never repeats. */
const words = (n: number): string[] =>
  Array.from({ length: n }, (_, i) => `${WORDS[i % WORDS.length]}${i % 7 === 0 ? i : ""}`);
/** About `chars` characters of text that wraps like prose. */
function prose(chars: number): string {
  const out: string[] = [];
  let len = 0;
  for (const w of words(2000)) {
    if (len + w.length + 1 > chars) break;
    out.push(w);
    len += w.length + 1;
  }
  return out.join(" ");
}
/** 30 growing drafts: each adds 1–3 words to the one before; the last has about `chars` characters. */
function drafts(chars: number, vi = true): string[] {
  const all = vi ? words(2000) : Array.from({ length: 400 }, (_, i) => `日本語${i}`);
  const total: string[] = [];
  let len = 0;
  for (const w of all) {
    if (len + w.length + 1 > chars) break;
    total.push(w);
    len += w.length + 1;
  }
  const steps = 30;
  const out: string[] = [];
  for (let k = 1; k <= steps; k++)
    out.push(total.slice(0, Math.max(1, Math.round((total.length * k) / steps))).join(vi ? " " : ""));
  return out;
}

async function openPage(
  browser: Browser,
  route: string,
  fx: Fixture,
  w: number,
  h: number,
  dsf: number,
): Promise<Page> {
  const ctx = await browser.newContext({
    viewport: { width: w, height: h },
    deviceScaleFactor: dsf,
    reducedMotion: "reduce",
  });
  const page = await ctx.newPage();
  await installMock(page, fx);
  await page.goto(route);
  await page.waitForLoadState("networkidle");
  return page;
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

interface Glyph {
  c: string;
  x: number;
  y: number;
}
interface Snap {
  g: Glyph[];
  fontSize: string;
  box: { top: number; left: number; height: number; bottom: number };
}

/** Position of every visible character inside `sel`, rounded to whole px (SPEC-039 §4.3b). */
async function glyphs(page: Page, sel: string): Promise<Snap> {
  return page.evaluate((sel) => {
    const el = document.querySelector(sel) as HTMLElement;
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    const g: { c: string; x: number; y: number }[] = [];
    let n: Node | null;
    while ((n = walker.nextNode())) {
      const t = n.textContent ?? "";
      for (let i = 0; i < t.length; i++) {
        if (/\s/.test(t[i])) continue;
        const r = document.createRange();
        r.setStart(n, i);
        r.setEnd(n, i + 1);
        const b = r.getBoundingClientRect();
        g.push({ c: t[i], x: Math.round(b.left), y: Math.round(b.top) });
      }
    }
    const b = el.getBoundingClientRect();
    return {
      g,
      fontSize: getComputedStyle(el).fontSize,
      box: { top: b.top, left: b.left, height: b.height, bottom: b.bottom },
    };
  }, sel);
}

/** The first character never moves, the size stays, and every character on a line that was already
 * full keeps its place (AC-039-22, 28). */
function expectStable(prev: Snap, cur: Snap, label: string) {
  expect(cur.fontSize, `${label}: font size`).toBe(prev.fontSize);
  expect(cur.g[0], `${label}: first glyph`).toEqual(prev.g[0]);
  const lastY = Math.max(...prev.g.map((g) => g.y));
  prev.g.forEach((p, i) => {
    if (p.y === lastY) return; // the line being written may still change
    expect(cur.g[i], `${label}: glyph ${i} "${p.c}" on a full line`).toEqual(p);
  });
}

async function send(page: Page, event: string, payload: unknown) {
  await emitEvent(page, event, payload);
  await page.waitForTimeout(70); // the streaming coalescer draws every 50 ms
}

// ---------------------------------------------------------------- overlay

const state = (status: string, running = true) => ({
  status,
  reason: null,
  message: null,
  last_change_ms: null,
  running,
});

async function overlayBlocks(page: Page, job: number, blocks: { text: string; rect: object }[]) {
  await emitEvent(page, "pipeline://state", state("watching"));
  await emitEvent(page, "pipeline://ocr", {
    job_id: job,
    text: blocks.map((b) => b.text).join("\n"),
    source: "ja",
    target: "vi",
    ms: 1,
    blocks,
  });
}

for (const dsf of SCALES) {
  test(`AC-039-03: every overlay block stays inside the window and a cut block overflows (scale ${dsf})`, async ({
    browser,
  }) => {
    const page = await openPage(browser, "/overlay", { region: "valid", running: true }, 480, 140, dsf);
    await overlayBlocks(page, 1, [
      { text: "こんにちは", rect: { x: 10, y: 10, width: 300, height: 24 } },
      { text: "さようなら", rect: { x: 10, y: 106, width: 300, height: 24 } }, // 10 px above the bottom
    ]);
    await emitEvent(page, "translate://block", { job_id: 1, index: 0, text: "Xin chào" });
    await emitEvent(page, "translate://block", { job_id: 1, index: 1, text: prose(600) });
    await expect(page.getByTestId("overlay-block")).toHaveCount(2);
    const rects = await page.getByTestId("overlay-block").evaluateAll((els) =>
      els.map((e) => {
        const r = e.getBoundingClientRect();
        return {
          top: r.top,
          bottom: r.bottom,
          left: r.left,
          right: r.right,
          cut: e.getAttribute("data-truncated"),
        };
      }),
    );
    const vp = page.viewportSize()!;
    for (const r of rects) {
      expect(r.top).toBeGreaterThanOrEqual(-1);
      expect(r.bottom).toBeLessThanOrEqual(vp.height + 1);
      expect(r.right).toBeLessThanOrEqual(vp.width + 1);
    }
    // No overlap with the block above that overlaps horizontally.
    expect(rects[0].bottom).toBeLessThanOrEqual(rects[1].top + 1);
    expect(rects[1].cut).toBe("true");
    expect(rects[0].cut).toBeNull();
    // The cut is reported by the line clamp: the text needs more room than the box gives.
    const clipped = await page
      .getByTestId("overlay-block")
      .nth(1)
      .evaluate((e) => {
        const range = document.createRange();
        range.selectNodeContents(e);
        const needed = range.getBoundingClientRect().height;
        return { needed, box: e.clientHeight, scroll: e.scrollHeight };
      });
    expect(Math.max(clipped.needed, clipped.scroll)).toBeGreaterThan(clipped.box);
    await page.context().close();
  });

  for (const [w, h] of [
    [160, 60],
    [320, 80],
    [800, 120],
  ] as const) {
    test(`AC-039-05: the cut chip and the AI notice never overlap (${w}x${h}, scale ${dsf})`, async ({
      browser,
    }) => {
      const page = await openPage(browser, "/overlay", { region: "valid", running: true }, w, h, dsf);
      await overlayBlocks(page, 1, [{ text: "こんにちは", rect: { x: 2, y: 2, width: w - 4, height: 20 } }]);
      await emitEvent(page, "translate://block", { job_id: 1, index: 0, text: prose(900) });
      const chip = page.getByTestId("overlay-truncated");
      const ai = page.getByTestId("overlay-ai-notice");
      await expect(chip).toBeVisible();
      await expect(ai).toBeVisible();
      const a = await chip.boundingBox();
      const b = await ai.boundingBox();
      expect(a && b).toBeTruthy();
      const inter =
        Math.max(0, Math.min(a!.x + a!.width, b!.x + b!.width) - Math.max(a!.x, b!.x)) *
        Math.max(0, Math.min(a!.y + a!.height, b!.y + b!.height) - Math.max(a!.y, b!.y));
      expect(inter, "chip ∩ AI notice").toBe(0);
      for (const r of [a!, b!]) {
        expect(r.x).toBeGreaterThanOrEqual(-1);
        expect(r.y).toBeGreaterThanOrEqual(-1);
        expect(r.x + r.width).toBeLessThanOrEqual(w + 1);
        expect(r.y + r.height).toBeLessThanOrEqual(h + 1);
      }
      if (w < 240) {
        expect(Math.round(a!.width)).toBe(16);
        expect(Math.round(a!.height)).toBe(16);
        expect(await chip.getAttribute("aria-label")).toContain("Bản dịch bị cắt");
      }
      await page.context().close();
    });
  }

  for (const vi of [true, false]) {
    test(`AC-039-22 AC-039-23 AC-039-24 AC-039-25: streamed overlay text keeps its first glyph, size and full lines (${vi ? "vi" : "ja"}, scale ${dsf})`, async ({
      browser,
    }) => {
      const page = await openPage(browser, "/overlay", { region: "valid", running: true }, 640, 200, dsf);
      const rect = { x: 10, y: 4, width: 600, height: 30 };
      await overlayBlocks(page, 1, [{ text: "こんにちは世界", rect }]);
      const list = drafts(vi ? 400 : 200, vi);
      const sel = '[data-testid="overlay-block"]';
      let prev: Snap | null = null;
      let prevHeight = 0;
      for (const [i, text] of list.entries()) {
        await send(page, "translate://block_chunk", { job_id: 1, index: 0, text_so_far: text });
        const cur = await glyphs(page, sel);
        if (prev) {
          expectStable(prev, cur, `chunk ${i}`);
          expect(cur.box.top, "the box top never moves").toBe(prev.box.top);
          expect(cur.box.height, "the box only grows").toBeGreaterThanOrEqual(prevHeight - 0.01);
        } else {
          // AC-039-23: start edge, top anchored.
          const style = await page.locator(sel).evaluate((e) => getComputedStyle(e).textAlign);
          expect(["start", "left"]).toContain(style);
          expect(Math.abs(cur.g[0].y - cur.box.top)).toBeLessThanOrEqual(2);
          expect(Math.abs(cur.box.top - rect.y)).toBeLessThanOrEqual(1);
        }
        prev = cur;
        prevHeight = cur.box.height;
      }
      // AC-039-25: the final block keeps the size and the first glyph, only the tail differs.
      const last = list[list.length - 1];
      await send(page, "translate://block", { job_id: 1, index: 0, text: last + (vi ? " nữa" : "最後") });
      const done = await glyphs(page, sel);
      expectStable(prev!, done, "final block");
      await page.context().close();
    });
  }

  test(`AC-039-10 AC-039-12 AC-039-13: the floating window scrolls with the wheel and the keys and says there is more (scale ${dsf})`, async ({
    browser,
  }) => {
    for (const scale of [100, 150]) {
      const page = await openPage(browser, "/float", { region: "valid", running: true }, 320, 132, dsf);
      await changeSettings(page, (s) => (s.overlay.font_scale = scale));
      await emitEvent(page, "pipeline://ocr", { job_id: 1, text: "猫", source: "ja", target: "vi", ms: 1 });
      const text = `${prose(3000)} CUOI`;
      await emitEvent(page, "translate://done", {
        job_id: 1,
        text,
        ms: 1,
        cached: false,
        suspicious: false,
        note: null,
      });
      const body = page.getByTestId("float-body");
      await expect(page.getByTestId("float-translation")).toContainText("CUOI");
      const m = () =>
        body.evaluate((e) => ({
          st: e.scrollTop,
          sh: e.scrollHeight,
          ch: e.clientHeight,
          sw: e.scrollWidth,
          cw: e.clientWidth,
          more: e.getAttribute("data-more-below"),
          bottom: e.getBoundingClientRect().bottom,
        }));
      // At the start, the end is below.
      await body.evaluate((e) => (e.scrollTop = 0));
      await expect(body).toHaveAttribute("data-more-below", "true");
      let s = await m();
      expect(s.sh).toBeGreaterThan(s.ch);
      expect(s.more).toBe("true");
      const fade = await page.getByTestId("float-more").evaluate((e) => {
        const cs = getComputedStyle(e);
        return { h: e.getBoundingClientRect().height, pe: cs.pointerEvents };
      });
      expect(Math.round(fade.h)).toBe(16);
      expect(fade.pe).toBe("none");
      // Wheel to the end.
      const box = (await body.boundingBox())!;
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.wheel(0, 10000);
      await expect
        .poll(async () => (await m()).st + (await m()).ch)
        .toBeGreaterThanOrEqual((await m()).sh - 1);
      s = await m();
      expect(Math.abs(s.st - (s.sh - s.ch))).toBeLessThanOrEqual(1);
      expect(s.sw).toBeLessThanOrEqual(s.cw);
      await expect(body).not.toHaveAttribute("data-more-below", "true");
      await expect(page.getByTestId("float-more")).toHaveCount(0);
      const lastBottom = await page.evaluate(() => {
        const el = document.querySelector('[data-testid="float-translation"]')!;
        const node = el.firstChild as Text;
        const r = document.createRange();
        const t = node.textContent ?? "";
        r.setStart(node, t.trimEnd().length - 1);
        r.setEnd(node, t.trimEnd().length);
        return r.getBoundingClientRect().bottom;
      });
      expect(lastBottom).toBeLessThanOrEqual(s.bottom + 1);
      // Keys (AC-039-12).
      await body.focus();
      await page.keyboard.press("Home");
      await expect.poll(async () => (await m()).st).toBe(0);
      await page.keyboard.press("PageDown");
      await expect.poll(async () => (await m()).st).toBeGreaterThanOrEqual(0.8 * s.ch - 1);
      await page.keyboard.press("End");
      await expect.poll(async () => Math.abs((await m()).st - (s.sh - s.ch))).toBeLessThanOrEqual(1);
      await page.context().close();
    }
  });

  test(`AC-039-15 AC-039-16 AC-039-27: a streaming float keeps the reader's place and follows the end only from the end (scale ${dsf})`, async ({
    browser,
  }) => {
    const page = await openPage(browser, "/float", { region: "valid", running: true }, 320, 132, dsf);
    const body = page.getByTestId("float-body");
    const list = drafts(1500);
    await emitEvent(page, "pipeline://ocr", { job_id: 1, text: "猫", source: "ja", target: "vi", ms: 1 });
    const dist = () =>
      body.evaluate((e) => ({
        st: e.scrollTop,
        gap: e.scrollHeight - e.scrollTop - e.clientHeight,
        sh: e.scrollHeight,
        ch: e.clientHeight,
      }));
    // AC-039-27: at the end, every chunk keeps the end in view once the text overflows.
    for (const [i, text] of list.slice(0, 15).entries()) {
      await send(page, "translate://chunk", { job_id: 1, text_so_far: text });
      const d = await dist();
      expect(d.gap, `chunk ${i}`).toBeLessThanOrEqual(4);
    }
    // The reader scrolls up: nothing moves them any more (AC-039-15).
    const d0 = await dist();
    expect(d0.sh).toBeGreaterThan(d0.ch);
    const y = Math.max(0, Math.floor(d0.st / 2));
    await body.evaluate((e, y) => (e.scrollTop = y), y);
    await page.waitForTimeout(50);
    const placed = (await dist()).st;
    for (const text of list.slice(15))
      await send(page, "translate://chunk", { job_id: 1, text_so_far: text });
    await emitEvent(page, "translate://done", {
      job_id: 1,
      text: list[list.length - 1],
      ms: 1,
      cached: false,
      suspicious: false,
      note: null,
    });
    await page.waitForTimeout(80);
    expect(Math.abs((await dist()).st - placed)).toBeLessThanOrEqual(1);
    // A new job starts at the top (AC-039-16).
    await emitEvent(page, "pipeline://ocr", { job_id: 2, text: "犬", source: "ja", target: "vi", ms: 1 });
    await expect.poll(async () => (await dist()).st).toBe(0);
    await page.context().close();
  });

  test(`AC-039-28: streamed text in the floating window and the result card does not jump (scale ${dsf})`, async ({
    browser,
  }) => {
    const list = drafts(300);
    for (const [route, sel, vp] of [
      ["/float", '[data-testid="float-translation"]', { w: 420, h: 700 }],
      ["/", '[data-testid="translation"]', { w: 1100, h: 800 }],
    ] as const) {
      const page = await openPage(browser, route, { region: "valid", running: true }, vp.w, vp.h, dsf);
      await emitEvent(page, "pipeline://ocr", { job_id: 1, text: "猫", source: "ja", target: "vi", ms: 1 });
      let prev: Snap | null = null;
      for (const [i, text] of list.entries()) {
        await send(page, "translate://chunk", { job_id: 1, text_so_far: text });
        const cur = await glyphs(page, sel);
        if (prev) expectStable(prev, cur, `${route} chunk ${i}`);
        prev = cur;
      }
      await page.context().close();
    }
  });

  test(`AC-039-60: the float bar keeps one row with the freeze button at the largest font scale (scale ${dsf})`, async ({
    browser,
  }) => {
    const page = await openPage(browser, "/float", { region: "valid", running: true }, 320, 132, dsf);
    await changeSettings(page, (s) => (s.overlay.font_scale = 150));
    await emitEvent(page, "pipeline://ocr", { job_id: 1, text: "猫", source: "ja", target: "vi", ms: 1 });
    await emitEvent(page, "translate://done", {
      job_id: 1,
      text: "Mèo",
      ms: 1,
      cached: false,
      suspicious: false,
      note: null,
    });
    const hold = page.getByTestId("float-hold");
    await expect(hold).toBeEnabled();
    const b = (await hold.boundingBox())!;
    expect(b.width).toBeGreaterThanOrEqual(24);
    expect(b.height).toBeGreaterThanOrEqual(24);
    const bar = await page.locator(".bar").evaluate((e) => ({
      sw: e.scrollWidth,
      cw: e.clientWidth,
      tops: [...e.querySelectorAll("button")].map((x) => Math.round(x.getBoundingClientRect().top)),
    }));
    expect(bar.sw).toBeLessThanOrEqual(bar.cw);
    expect(new Set(bar.tops).size, "one row").toBe(1);
    await hold.click();
    await expect(hold).toHaveAttribute("aria-pressed", "true");
    await page.context().close();
  });
}

// ------------------------------------------------------------ Translate page

const LAYOUTS = [
  { w: 1280, h: 800 },
  { w: 760, h: 600 },
  { w: 400, h: 560 },
] as const;

for (const dsf of SCALES) {
  for (const vp of LAYOUTS) {
    test(`AC-039-20: a 3000 character result can be read to its last line at ${vp.w}x${vp.h} (scale ${dsf})`, async ({
      browser,
    }) => {
      const page = await openPage(browser, "/", { region: "valid", running: true }, vp.w, vp.h, dsf);
      await emitEvent(page, "pipeline://ocr", { job_id: 1, text: "猫", source: "ja", target: "vi", ms: 1 });
      await emitEvent(page, "translate://done", {
        job_id: 1,
        text: `${prose(3000)} CUOI`,
        ms: 1,
        cached: false,
        suspicious: false,
        note: null,
      });
      await expect(page.getByTestId("translation")).toContainText("CUOI");
      // Scroll every scrollable ancestor to its end.
      await page.getByTestId("translation").evaluate((el) => {
        for (let p = el.parentElement; p; p = p.parentElement) {
          const o = getComputedStyle(p).overflowY;
          if ((o === "auto" || o === "scroll") && p.scrollHeight > p.clientHeight)
            p.scrollTop = p.scrollHeight;
        }
        window.scrollTo(0, document.documentElement.scrollHeight);
      });
      await page.waitForTimeout(100);
      const r = await page.evaluate(() => {
        const el = document.querySelector('[data-testid="translation"]')!;
        const node = [...el.childNodes]
          .reverse()
          .find((n) => n.nodeType === 3 && (n.textContent ?? "").trim()) as Text;
        const t = node.textContent ?? "";
        const end = t.trimEnd().length;
        const range = document.createRange();
        range.setStart(node, end - 1);
        range.setEnd(node, end);
        const b = range.getBoundingClientRect();
        return {
          bottom: b.bottom,
          vh: window.innerHeight,
          sw: document.documentElement.scrollWidth,
          cw: document.documentElement.clientWidth,
        };
      });
      expect(r.bottom).toBeLessThanOrEqual(r.vh + 1);
      expect(r.sw).toBeLessThanOrEqual(r.cw);
      await page.context().close();
    });

    test(`AC-039-61: the Translate page has the freeze button in three states without horizontal overflow at ${vp.w}x${vp.h} (scale ${dsf})`, async ({
      browser,
    }) => {
      const page = await openPage(browser, "/", { region: "valid", running: true }, vp.w, vp.h, dsf);
      const hold = page.getByTestId("hold-translate");
      const noOverflow = async () => {
        const o = await page.evaluate(() => ({
          sw: document.documentElement.scrollWidth,
          cw: document.documentElement.clientWidth,
        }));
        expect(o.sw).toBeLessThanOrEqual(o.cw);
      };
      await expect(hold).toBeDisabled(); // running, nothing to freeze yet
      await noOverflow();
      await emitEvent(page, "pipeline://ocr", { job_id: 1, text: "猫", source: "ja", target: "vi", ms: 1 });
      await expect(hold).toBeEnabled();
      await noOverflow();
      await hold.click();
      await expect(hold).toHaveAttribute("aria-pressed", "true");
      await expect(hold).toContainText("Dịch tiếp");
      await noOverflow();
      await page.context().close();
    });
  }
}
