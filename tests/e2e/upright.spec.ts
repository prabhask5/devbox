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
  // A field that has the cursor, what it hears, and somebody who listens on the whole page, as the passcode and the
  // shortcuts do.
  await page.evaluate(() => {
    const field = Object.assign(document.createElement("input"), { id: "its-field" });
    const sheet = Object.assign(document.createElement("div"), { id: "its-sheet", tabIndex: -1 });
    document.body.append(field, sheet);
    const all = window as unknown as { heard: string[]; told: string[] };
    Object.assign(all, { heard: [], told: [] });
    addEventListener("keydown", (event) => {
      all.heard.push(event.key);
    });
    addEventListener("pointerdown", () => {
      all.heard.push("a tap");
    });
    for (const word of ["blur", "focusout", "change"])
      field.addEventListener(word, () => {
        all.told.push(word);
      });
    field.focus();
  });
  const field = page.locator("#its-field");
  const heard = () => page.evaluate(() => (window as unknown as { heard: string[] }).heard);
  const told = () => page.evaluate(() => (window as unknown as { told: string[] }).told);
  await field.press("1"); // (it takes the cursor itself: a page that still opens may have it)
  await expect(field).toHaveValue("1");
  await turned(true);
  // (WebKit without a window tells of a turn only once it draws, so there is something to draw.)
  const hasCursor = async () => {
    await page.mouse.move(Math.random() * 90 + 5, 5);
    return field.evaluate((e) => e === document.activeElement);
  };
  await expect.poll(hasCursor, { timeout: 20_000 }).toBe(false);
  await page.keyboard.type("23");
  await page.keyboard.press("Control+k");
  await page.keyboard.press("ControlOrMeta+z");
  await page.mouse.click(200, 200);
  // (A sheet takes the cursor for itself when it is laid out anew.)
  await page.locator("#its-sheet").focus();
  await turned(false);
  await expect.poll(hasCursor, { timeout: 20_000 }).toBe(true);
  await page.keyboard.type("4");
  await expect(field).toHaveValue("14");
  expect(await heard()).toEqual(["1", "4"]);
  expect(await told()).toEqual([]); // (an editor that closes when it is left stays open)
  await field.evaluate((e) => {
    e.blur();
  });
  expect((await told()).filter((word) => word === "change")).toHaveLength(1);
  // Opened on its side it is the same.
  await turned(true);
  await page.reload();
  await page.evaluate(() => {
    const all = window as unknown as { heard: string[] };
    all.heard = [];
    addEventListener("keydown", (event) => {
      all.heard.push(event.key);
    });
  });
  await page.keyboard.type("5");
  expect(await heard()).toEqual([]);
});

test("a journey of the demo waits while the phone is on its side, and goes on", async ({
  page,
}) => {
  test.skip(
    !(await page.evaluate(() => matchMedia("(pointer: coarse)").matches)),
    "a computer's window may be as low as it likes",
  );
  test.slow();
  // (The largest is as wide as a computer then.)
  const turned = (side: boolean) =>
    page.setViewportSize(side ? { width: 956, height: 440 } : { width: 440, height: 956 });
  /** Whether the journey's clock, which is the page's own meanwhile, stands still. */
  const stands = async () => {
    await page.mouse.move(Math.random() * 90 + 5, 5);
    const first = await page.evaluate(() => performance.now());
    await new Promise((done) => setTimeout(done, 60));
    return first === (await page.evaluate(() => performance.now()));
  };
  const press = (name: string) =>
    page.locator(`.demo-bar [aria-label="${name}"]`).evaluate((e: HTMLElement) => {
      e.click();
    });
  await turned(false);
  await page.goto(`${DEV}/demo`);
  await page.waitForFunction(() => "journeys" in window);
  // Begun on its side: nobody would see it.
  await turned(true);
  await expect
    .poll(() => page.evaluate(() => innerWidth > innerHeight), { timeout: 20_000 })
    .toBe(true);
  await page.evaluate(() => {
    (window as unknown as { journeys: { start: (n: number) => void } }).journeys.start(1);
  });
  await expect.poll(stands, { timeout: 20_000 }).toBe(true);
  await turned(false);
  await expect.poll(stands, { timeout: 20_000 }).toBe(false);
  await turned(true);
  await expect.poll(stands, { timeout: 20_000 }).toBe(true);
  await turned(false);
  await expect.poll(stands, { timeout: 20_000 }).toBe(false);
  // One that somebody stopped stays so.
  await expect(page.locator(".demo-card[data-on]")).toHaveCount(0, { timeout: 30_000 });
  await press("Stand still");
  await expect.poll(stands, { timeout: 20_000 }).toBe(true);
  await turned(true);
  await expect
    .poll(() => page.evaluate(() => innerWidth > innerHeight), { timeout: 20_000 })
    .toBe(true);
  await turned(false);
  await expect
    .poll(() => page.evaluate(() => innerWidth > innerHeight), { timeout: 20_000 })
    .toBe(false);
  expect(await stands()).toBe(true);
});
