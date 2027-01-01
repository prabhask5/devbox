// Nothing here is ever zoomed by a finger, and a phone shows the app upright only.
import { expect, test } from "@playwright/test";
import { DEV } from "./stack.ts";

const PAGES = ["/demo", "/demo/sessions", "/demo/settings"];

test("no finger zooms, wherever it lands", async ({ page, request }) => {
  for (const path of PAGES) {
    await page.goto(DEV + path);
    await expect(page.locator(".view h1").filter({ visible: true }).first()).toBeVisible();
    await expect(page.locator('meta[name="viewport"]')).toHaveAttribute(
      "content",
      /maximum-scale=1, user-scalable=no/,
    );
    // Two taps zoom under `auto`, and two fingers under `manipulation`.
    const zooms = await page.evaluate(() =>
      [document.documentElement, ...document.body.querySelectorAll("*")]
        .filter((el) => !/^(none|pan-x|pan-y|pan-x pan-y)$/.test(getComputedStyle(el).touchAction))
        .map((el) => `${el.tagName}.${el.getAttribute("class") ?? ""}`),
    );
    expect(zooms, path).toEqual([]);
  }
  const manifest = await page.locator('link[rel="manifest"]').getAttribute("href");
  const answer = await request.get(new URL(manifest ?? "", page.url()).href);
  expect(await answer.json()).toMatchObject({ orientation: "portrait" });
});

test("a phone on its side is asked to be turned, and finds the app as it was", async ({ page }) => {
  const touch = await page.evaluate(() => matchMedia("(pointer: coarse)").matches);
  const upright = page.viewportSize();
  await page.goto(`${DEV}/demo`);
  const there = page.locator(".view h1").filter({ visible: true }).first();
  await expect(there).toBeVisible();
  // What lies on top, at five places, and what it says.
  const cover = () =>
    page.evaluate(() => {
      const at = document.documentElement;
      const on = [0.02, 0.25, 0.5, 0.75, 0.98].every(
        (n) => document.elementFromPoint(innerWidth * n, innerHeight * n) === at,
      );
      return on && getComputedStyle(at, "::after").content;
    });
  expect(await cover()).toBe(false);
  for (const [width, height] of [
    [568, 320],
    [874, 402],
    [956, 440],
  ] as const) {
    await page.setViewportSize({ width, height });
    // (A computer's window may be as low as it likes.)
    await expect.poll(cover).toBe(touch ? '"Turn your phone upright"' : false);
  }
  if (upright) await page.setViewportSize(upright);
  await expect.poll(cover).toBe(false);
  await expect(there).toBeVisible();
});

test("a phone on its side takes nothing, not from a keyboard either, and has its cursor back", async ({
  page,
}) => {
  test.skip(
    !(await page.evaluate(() => matchMedia("(pointer: coarse)").matches)),
    "a computer's window may be as low as it likes",
  );
  test.slow();
  const turned = (side: boolean) =>
    page.setViewportSize(side ? { width: 874, height: 402 } : { width: 402, height: 874 });
  await turned(false);
  await page.goto(`${DEV}/demo`);
  await expect(page.locator(".view h1").filter({ visible: true }).first()).toBeVisible();
  // A field that has the cursor, and somebody who listens on the whole page, as the passcode and the shortcuts do.
  await page.evaluate(() => {
    const field = Object.assign(document.createElement("input"), { id: "its-field" });
    document.body.append(field);
    Object.assign(window, { heard: "" });
    addEventListener(
      "keydown",
      ({ key }) => ((window as unknown as { heard: string }).heard += key),
    );
    field.focus();
    // (An editor that closes when it is left: it is not to hear of it.)
    for (const word of ["blur", "focusout", "change"])
      field.addEventListener(word, () => {
        field.remove();
      });
  });
  const field = page.locator("#its-field");
  const heard = () => page.evaluate(() => (window as unknown as { heard: string }).heard);
  await page.keyboard.type("1");
  await turned(true);
  // (WebKit without a window tells of a turn only once it draws, so there is something to draw.)
  const hasCursor = async () => {
    await page.mouse.move(Math.random() * 90 + 5, 5);
    return field.evaluate((e) => e === document.activeElement);
  };
  await expect.poll(hasCursor, { timeout: 20_000 }).toBe(false);
  // (A journey of the demo takes what is inert for gone.)
  expect(await field.evaluate((e) => e.closest("[inert]"))).toBeNull();
  await page.keyboard.type("23");
  await page.keyboard.press("Control+k");
  await turned(false);
  await expect.poll(hasCursor, { timeout: 20_000 }).toBe(true);
  await page.keyboard.type("4");
  await expect(field).toHaveValue("14");
  expect(await heard()).toBe("14");
  // Opened on its side it is the same.
  await turned(true);
  await page.reload();
  await page.evaluate(() => {
    Object.assign(window, { heard: "" });
    addEventListener(
      "keydown",
      ({ key }) => ((window as unknown as { heard: string }).heard += key),
    );
  });
  await page.keyboard.type("5");
  expect(await heard()).toBe("");
});

test("a journey of the demo waits while the phone is on its side, and goes on", async ({
  page,
}) => {
  test.skip(
    !(await page.evaluate(() => matchMedia("(pointer: coarse)").matches)),
    "a computer's window may be as low as it likes",
  );
  test.slow();
  const turned = (side: boolean) =>
    page.setViewportSize(side ? { width: 874, height: 402 } : { width: 402, height: 874 });
  const key = async (name: string) => {
    // (WebKit without a window tells of a turn only once it draws, so there is something to draw.)
    await page.mouse.move(Math.random() * 90 + 5, 5);
    return page.locator(`.demo-bar [aria-label="${name}"]`).count();
  };
  await turned(false);
  await page.goto(`${DEV}/demo`);
  await page.waitForFunction(() => "journeys" in window);
  await page.evaluate(() => {
    (window as unknown as { journeys: { start: (n: number) => void } }).journeys.start(1);
  });
  await expect.poll(() => key("Stand still"), { timeout: 20_000 }).toBe(1);
  await turned(true);
  await expect.poll(() => key("Go on"), { timeout: 20_000 }).toBe(1);
  await turned(false);
  await expect.poll(() => key("Stand still"), { timeout: 20_000 }).toBe(1);
});
