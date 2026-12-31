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
  await page.waitForFunction(() => "took" in window, undefined, {
    timeout: 15_000,
  });
  await expect(page.locator("#app .app").first()).toBeVisible();
  return await page.evaluate(
    () => (window as unknown as { took: number }).took,
  );
}

test("the opening goes on while the page is busy", async ({ page }) => {
  // Drawn by the page it would stand still for the whole of that, and end that much later.
  expect(await took(page, 1500)).toBeLessThan(3600);
});

test("a browser that draws on no other thread has the opening too", async ({
  page,
}) => {
  await page.addInitScript(() => {
    Reflect.deleteProperty(
      HTMLCanvasElement.prototype,
      "transferControlToOffscreen",
    );
  });
  expect(await took(page, 0)).toBeGreaterThan(2000);
});

test("an opening whose thread does not come is drawn by the page", async ({
  page,
}) => {
  await page.route("**/opening.worker-*.js", (r) => r.abort());
  expect(await took(page, 0)).toBeGreaterThan(2000);
});

/** The colour in the middle of what is seen, as "r,g,b". */
async function seen(page: Page): Promise<string> {
  const picture = (await page.screenshot()).toString("base64");
  const beside = await page.context().newPage();
  const colour = await beside.evaluate(async (png) => {
    const bytes = Uint8Array.from(atob(png), (c) => c.charCodeAt(0));
    const map = await createImageBitmap(
      new Blob([bytes], { type: "image/png" }),
    );
    const pen = new OffscreenCanvas(1, 1).getContext("2d");
    pen?.drawImage(map, map.width / 2, map.height / 2, 1, 1, 0, 0, 1, 1);
    return pen?.getImageData(0, 0, 1, 1).data.slice(0, 3).join() ?? "";
  }, picture);
  await beside.close();
  return colour;
}

test("the first frame is the opening's green, before a file of the app has come", async ({
  page,
  browserName,
}) => {
  test.skip(
    browserName === "webkit",
    "Playwright takes no picture in WebKit while a script is on its way; filmed on an iPhone",
  );
  let goes = (): void => undefined;
  const held = new Promise<void>((r) => (goes = r));
  await page.route("**/assets/**", async (route) => {
    await held;
    await route.continue();
  });
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto(`${DEV}/demo`, { waitUntil: "commit" });
  await expect(page.locator("html")).toHaveAttribute("data-opening", "");
  // (Nothing is in it yet: index.html says why.)
  await expect(page.locator("canvas")).toHaveCount(0);
  expect(await seen(page)).toBe("143,232,207");
  goes();
  await expect(page.locator("#app .app").first()).toBeVisible();
  await expect(page.locator("canvas.opening9")).toHaveCount(0);
  // Loaded again, it does not open, and begins in the night it is.
  await page.reload();
  expect(
    await page.evaluate(() => document.documentElement.dataset.night),
  ).toBe("1");
  await expect(page.locator("canvas.opening9")).toHaveCount(0);
});
