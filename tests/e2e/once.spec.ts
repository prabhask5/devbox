// A press made twice is one press (web/devrex/src/once.ts).
import { expect, test } from "@playwright/test";
import { DEV } from "./stack.ts";

test("Stop pressed twice does not send what is written", async ({ page }) => {
  await page.goto(`${DEV}/demo/sessions/list`);
  const stop = page.getByRole("button", { name: "Stop", exact: true });
  await expect(stop).toBeVisible();
  await page.waitForTimeout(600);
  const at = await stop.boundingBox();
  if (at === null) throw new Error("no Stop");
  const [x, y] = [at.x + at.width / 2, at.y + at.height / 2];
  await page.evaluate(() => {
    const seen: string[] = [];
    addEventListener("click", (e) => {
      seen.push((e.target as Element).closest("button")?.getAttribute("aria-label") ?? "");
    });
    (window as unknown as { seen: string[] }).seen = seen;
  });
  await page.mouse.click(x, y);
  await page.waitForTimeout(100);
  // It has become another key by now, and is under the same finger.
  await page.mouse.click(x, y);
  await page.waitForTimeout(500);
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeVisible();
  await page.mouse.click(x, y);
  expect(
    await page.evaluate(() => (window as unknown as { seen: string[] }).seen),
    "only the press after a while counts",
  ).toEqual(["Stop", "Send"]);
});

test("Delete pressed twice takes one artifact", async ({ page }) => {
  test.skip((page.viewportSize()?.width ?? 0) < 900, "a phone deletes in the artifact's own menu");
  await page.goto(`${DEV}/demo/artifacts`);
  const all = page.getByRole("button", { name: /^Delete / });
  await expect(all.first()).toBeAttached();
  await page.waitForTimeout(600);
  const had = await all.count();
  const row = all.nth(1);
  await row.hover();
  const at = await row.boundingBox();
  if (at === null) throw new Error("no row");
  const [x, y] = [at.x + at.width / 2, at.y + at.height / 2];
  await page.mouse.click(x, y);
  await page.waitForTimeout(200);
  await page.mouse.click(x, y);
  await page.waitForTimeout(800);
  expect(await all.count()).toBe(had - 1);
  await expect(page).toHaveURL(`${DEV}/demo/artifacts`);
});
