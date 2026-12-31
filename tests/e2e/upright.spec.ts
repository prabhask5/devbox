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
