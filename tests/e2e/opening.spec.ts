// The opening has a thread of its own (web/devrex/src/opening.ts): how busy the page is does not show.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { DEV } from "./stack.ts";

/** Opens the demo, keeps the page busy as soon as the opening is drawn, and says how long it took. */
async function took(page: Page, busy: number): Promise<number> {
  await page.addInitScript((ms) => {
    const w = window as unknown as { took?: number };
    let began = 0;
    new MutationObserver(() => {
      const cv = document.querySelector<HTMLCanvasElement>("canvas.opening9");
      if (began === 0 && cv?.dataset.drawn !== undefined) {
        began = performance.now();
        while (performance.now() - began < ms);
      } else if (began > 0 && cv === null) w.took ??= performance.now() - began;
    }).observe(document, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ["data-drawn"],
    });
  }, busy);
  await page.goto(`${DEV}/demo`);
  await page.waitForFunction(() => "took" in window, undefined, { timeout: 15_000 });
  await expect(page.locator("#app .app").first()).toBeVisible();
  return await page.evaluate(() => (window as unknown as { took: number }).took);
}

test("the opening goes on while the page is busy", async ({ page }) => {
  // Drawn by the page it would stand still for the whole of that, and end that much later.
  expect(await took(page, 1500)).toBeLessThan(3600);
});

test("a browser that draws on no other thread has the opening too", async ({ page }) => {
  await page.addInitScript(() => {
    Reflect.deleteProperty(HTMLCanvasElement.prototype, "transferControlToOffscreen");
  });
  expect(await took(page, 0)).toBeGreaterThan(2000);
});

test("an opening whose thread does not come is drawn by the page", async ({ page }) => {
  await page.route("**/opening.worker-*.js", (r) => r.abort());
  expect(await took(page, 0)).toBeGreaterThan(2000);
});
