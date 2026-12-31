// What floats over a page, and what a full screen is made of, stands in the middle of where it belongs: of the whole
// window on a screen that lies over all of it, and of what is beside the sidebar on a page.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { aside } from "./player.ts";
import { DEV, devrex } from "./stack.ts";

// What the service worker fetches is not answered here.
test.use({ serviceWorkers: "block" });

/** Signed in, with a newer version on the server, which DevRex says on every screen. */
async function comes(page: Page, awake: boolean): Promise<void> {
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  await page.route("**/files.json", (r) => r.fulfill({ json: { files: [] } }));
  const value = await devrex(page.request, awake);
  await page.context().addCookies([
    {
      name: "devbox_in",
      value,
      url: DEV,
      secure: true,
      httpOnly: true,
      sameSite: "Lax",
    },
  ]);
}

test("every message and every full screen stands in the middle", async ({ page }) => {
  const phone = (page.viewportSize()?.width ?? 0) < 900;
  const middle = async (): Promise<void> => {
    await expect(page.locator(".slip")).toBeVisible();
    await expect.poll(() => page.evaluate(aside), { message: page.url() }).toEqual([]);
  };
  test.setTimeout(120_000);
  await comes(page, false);
  await page.goto(DEV);
  // (On a phone it sleeps on its page, and wakes on a screen of its own.)
  await expect(page.getByRole("button", { name: "Power up" }).first()).toBeVisible();
  await middle();
  await page.getByRole("button", { name: "Power up" }).first().click();
  await expect(page.locator(".clock9")).toBeVisible();
  await middle();
  await expect(page.locator(".full")).toHaveCount(0, { timeout: 60_000 });
  for (const path of ["/", "/sessions", "/artifacts", "/settings/tokens", "/nowhere"]) {
    await page.goto(DEV + path);
    await expect(page.locator(".view").first()).toBeVisible();
    await middle();
  }
  // Beside an artifact the sidebar is narrow.
  const r = await page.request.post(`${DEV}/api/v1/artifacts`, {
    data: { title: "A plan" },
    headers: { Origin: DEV },
  });
  const { id } = (await r.json()) as { id: string };
  const s = await page.request.post(`${DEV}/api/v1/sessions`, {
    data: { agent: "cc", text: "say Here", artifact: id },
    headers: { Origin: DEV },
  });
  await page.goto(`${DEV}/sessions/${((await s.json()) as { id: string }).id}`);
  if (!phone) await expect(page.locator(".app.rail")).toBeVisible();
  await middle();
});

test("on a phone's side every key of the passcode is in sight", async ({ page }) => {
  test.skip((page.viewportSize()?.width ?? 0) >= 900, "a computer has the room");
  await page.setViewportSize({ width: 844, height: 390 });
  await comes(page, true);
  await page.context().clearCookies();
  await page.goto(DEV);
  await expect(page.locator(".keypad")).toBeVisible();
  const last = await page.getByRole("button", { name: "0", exact: true }).boundingBox();
  expect((last?.y ?? 999) + (last?.height ?? 0)).toBeLessThanOrEqual(390);
  expect(await page.evaluate(aside)).toEqual([]);
});

test("the way in shows its picture, every key and the passkey on every phone", async ({ page }) => {
  test.skip((page.viewportSize()?.width ?? 0) >= 900, "a computer has the room");
  await comes(page, true);
  await page.context().clearCookies();
  await page.route("**/api/v1/me", async (route) => {
    const r = await route.fetch();
    const me = (await r.json()) as { gate: object };
    await route.fulfill({
      response: r,
      json: { ...me, gate: { ...me.gate, passkey: true } },
    });
  });
  // An iPhone in Safari with its bars, an SE there, one from the Home Screen without what the
  // camera and the home bar take, a mini and a large one.
  for (const [width, height] of [
    [390, 664],
    [375, 553],
    [402, 780],
    [375, 728],
    [440, 860],
  ] as const) {
    await page.setViewportSize({ width, height });
    await page.goto(DEV);
    await expect(page.getByRole("button", { name: "Use a passkey" })).toBeVisible();
    const [key, picture] = await Promise.all([
      page.locator(".pk9").boundingBox(),
      page.locator(".door .dock").boundingBox(),
    ]);
    expect(picture?.y ?? -1, `${String(height)}: the picture`).toBeGreaterThanOrEqual(0);
    expect(
      (key?.y ?? 999) + (key?.height ?? 0),
      `${String(height)}: the passkey`,
    ).toBeLessThanOrEqual(height);
    expect(await page.evaluate(aside)).toEqual([]);
  }
});

test("an artifact stands in the middle of its page, and nothing lies over the line under Home's title", async ({
  browser,
}, info) => {
  test.skip(info.project.name !== "chromium", "a computer's page");
  for (const width of [920, 1100, 1440, 1920]) {
    const page = await browser.newPage({
      viewport: { width, height: 860 },
      ignoreHTTPSErrors: true,
    });
    await page.goto(`${DEV}/demo/artifacts/passkey`);
    const text = page.locator(".wide .artifact");
    await expect(text).toBeVisible();
    const off = await text.evaluate((e) => {
      const own = e.getBoundingClientRect();
      const card = e.parentElement?.getBoundingClientRect() ?? own;
      return {
        aside: Math.abs(own.left + own.width / 2 - card.left - card.width / 2),
        room: card.right - own.right,
        wide: card.width,
      };
    });
    // Its comments stand at its right, 242 px wide with the gap: a page that has the room has both.
    if (off.wide > 1100) expect(off.aside, `at ${String(width)}`).toBeLessThan(2);
    expect(off.room, `at ${String(width)}`).toBeGreaterThan(off.wide > 900 ? 241 : 0);
    await page.goto(`${DEV}/demo`);
    await expect(page.locator(".hs").first()).toBeVisible();
    const over = await page.evaluate(() => {
      const line = document.querySelector(".hs");
      const words = document.createRange();
      if (line === null) return "no line";
      words.selectNodeContents(line);
      const a = words.getBoundingClientRect();
      const b = document.querySelector(".perch9")?.getBoundingClientRect();
      return b !== undefined && b.width > 0 && b.left < a.right && b.top < a.bottom;
    });
    expect(over, `at ${String(width)}`).toBe(false);
    await page.goto(`${DEV}/demo/nowhere`);
    await expect(page.getByText("No such page")).toBeVisible();
    await expect(page.locator("[aria-current=page]")).toHaveCount(0);
    await page.close();
  }
});
