// SPEC-041 AC-041-37: the "Gợi ý cách nói" block with a five-line email result fits the SPEC-028
// sizes at device scale 1 and 2: no horizontal scroll, the tabs wrap inside their container, and
// the Copy button is at least 32 x 32 px.
import { expect, test } from "@playwright/test";
import { measure } from "./measure";
import { open, resize, type VP } from "./layout-shared";
import { emitEvent } from "./mock-ipc";

const WIDTHS = [320, 639, 640, 899, 900];
const HEIGHTS = [373, 600];
const VPS: VP[] = WIDTHS.flatMap((w) => HEIGHTS.map((h) => ({ w, h })));
const SENTENCE = "毎日日本語を勉強しています。";
const EMAIL = [
  "お疲れ様です。",
  "毎日日本語を勉強しております。",
  "進捗についてご報告いたします。",
  "ご確認のほど、",
  "よろしくお願いいたします。",
].join("\n");

for (const dsf of [1, 2]) {
  test.describe(`gợi ý cách nói, device scale ${dsf}`, () => {
    test.use({ deviceScaleFactor: dsf });

    test(`AC-041-37: a five-line email result fits (x${dsf})`, async ({ page }) => {
      test.setTimeout(240_000);
      await open(page, "/dictionary", { dict: true }, VPS[0]);
      await page.getByRole("tab").nth(1).click();
      await page.getByTestId("analyze-input").fill(SENTENCE);
      await page.getByTestId("tokens").waitFor({ state: "visible" });
      await page.getByTestId("ai-run").click(); // the AI runs only on the button (AC-014-30)
      await emitEvent(page, "dict://explain", {
        req: 1,
        target: "sentence",
        key: SENTENCE,
        phase: "done",
        message: null,
        data: { translation: "Tôi học tiếng Nhật mỗi ngày.", words: [], grammar: [], failed: [] },
      });
      const button = page.getByTestId("rewrite-button");
      await expect(button).toBeEnabled();
      await button.click();
      await page.getByTestId("rewrite-tab-email").click();
      await emitEvent(page, "dict://rewrite", {
        req: 8,
        key: SENTENCE,
        register: "email",
        lang: "vi",
        phase: "done",
        data: {
          rewrite: EMAIL,
          explanation: "Thêm câu mở đầu và câu kết như một email công việc, dùng thể lịch sự.",
          changes: [{ from: "しています", to: "しております", note: "Dạng khiêm nhường, hợp với email." }],
          unchanged: false,
          failed: [],
          model: "m-active",
        },
      });
      await page.getByTestId("rewrite-copy").waitFor({ state: "visible" });
      for (const vp of VPS) {
        await resize(page, vp);
        const tag = `${vp.w}x${vp.h} x${dsf}`;
        expect(await measure(page), tag).toEqual([]);
        const noScroll = await page.evaluate(() => {
          const e = document.scrollingElement as HTMLElement;
          return e.scrollWidth <= e.clientWidth;
        });
        expect(noScroll, `${tag} scrollWidth`).toBe(true);
        const box = await page.getByTestId("rewrite-tabs").boundingBox();
        for (const tab of await page.getByRole("tab").all()) {
          const id = await tab.getAttribute("data-testid");
          if (!id?.startsWith("rewrite-tab-")) continue;
          const tb = await tab.boundingBox();
          expect(tb!.x + tb!.width, `${tag} ${id} right edge`).toBeLessThanOrEqual(box!.x + box!.width + 0.5);
        }
        const copy = await page.getByTestId("rewrite-copy").boundingBox();
        expect(copy!.width, `${tag} copy width`).toBeGreaterThanOrEqual(32);
        expect(copy!.height, `${tag} copy height`).toBeGreaterThanOrEqual(32);
      }
    });
  });
}
