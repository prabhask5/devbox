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

test("a tap on a label's words reaches its field: a choice, a file picker, a field elsewhere", async ({
  page,
}) => {
  await page.goto(`${DEV}/demo/settings`);
  await expect(page.getByRole("heading", { name: "Settings" })).toBeVisible();
  await page.evaluate(() => {
    const box = document.createElement("div");
    box.style.cssText =
      "position:fixed;inset:0;z-index:99999;background:#fff;color:#000;display:grid;font-size:20px";
    box.innerHTML = `
      <label><span>Only this one</span> <input type="checkbox" aria-label="Choice"></label>
      <label><span>The first</span> <input type="radio" name="way" aria-label="First"></label>
      <label><span>Take a picture</span> <input type="file" style="opacity:0;width:1px"></label>
      <label for="far"><span>By its name</span></label><input id="far" type="checkbox">`;
    document.body.append(box);
  });
  const press = async (words: string): Promise<void> => {
    const at = page.getByText(words, { exact: true });
    if ((page.viewportSize()?.width ?? 0) < 900) await at.tap();
    else await at.click();
  };
  await press("Only this one");
  await expect(page.getByLabel("Choice")).toBeChecked();
  await press("The first");
  await expect(page.getByLabel("First")).toBeChecked();
  const picker = page.waitForEvent("filechooser", { timeout: 5000 });
  await press("Take a picture");
  await picker;
  await press("By its name");
  await expect(page.locator("#far")).toBeChecked();
  // Twice on purpose is on and off again, as without the guard.
  await page.waitForTimeout(500);
  const twice = page.getByText("Only this one", { exact: true });
  await twice.dblclick({ delay: 20 });
  await expect(page.getByLabel("Choice")).toBeChecked();
});
