import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { DEV, devrex, reset } from "./stack.ts";

// How long a person waits, on the real gateway and the real devrexd with nothing between them and the
// page: what is left of it is DevRex's own. Each is the middle one of several, so that one slow
// moment of the machine is not a slow app.

test.skip(({ browserName }) => browserName !== "chromium", "one browser is enough to time");

async function signedIn(page: Page): Promise<void> {
  const value = await devrex(page.request);
  await page
    .context()
    .addCookies([
      { name: "devbox_in", value, url: DEV, secure: true, httpOnly: true, sameSite: "Lax" },
    ]);
}

async function middle(times: number, once: () => Promise<number>): Promise<number> {
  const all: number[] = [];
  for (let i = 0; i < times; i++) all.push(await once());
  return all.sort((a, b) => a - b)[Math.floor(times / 2)] ?? 0;
}

/** How long until something is there, from pressing or going somewhere. */
async function took(act: () => Promise<unknown>, there: () => Promise<unknown>): Promise<number> {
  const from = performance.now();
  await act();
  await there();
  return performance.now() - from;
}

test("the boot screen is there within a second", async ({ page }) => {
  await reset(page.request);
  const ms = await middle(5, () =>
    took(
      () => page.goto(DEV, { waitUntil: "commit" }),
      () => page.getByRole("heading").first().waitFor(),
    ),
  );
  expect(ms).toBeLessThan(1000);
});

test("someone signed in sees their devbox within a second and a half", async ({ page }) => {
  await signedIn(page);
  const ms = await middle(5, () =>
    took(
      () => page.goto(DEV, { waitUntil: "commit" }),
      () => page.getByRole("heading", { name: "Nothing needs you" }).waitFor(),
    ),
  );
  expect(ms).toBeLessThan(1500);
});

test("a key in a terminal is back within 50 ms, and ⌘K answers within 100", async ({ page }) => {
  await signedIn(page);
  await page.goto(DEV);
  const echoes: number[] = [];
  let sent = 0;
  page.on("websocket", (ws) => {
    if (!ws.url().includes("/terminal")) return;
    ws.on("framesent", () => (sent = performance.now()));
    ws.on("framereceived", () => {
      if (sent > 0) echoes.push(performance.now() - sent);
      sent = 0;
    });
  });
  await page.getByRole("button", { name: "New session" }).first().click();
  await page.locator(".nw .kinds button", { hasText: "Terminal" }).click();
  await page.locator(".nw [data-start]").click();
  await page.locator(".sl [data-key]").first().click();
  await expect(page.locator(".term .xterm")).toBeVisible();
  await page.locator(".term").click();
  await page.waitForTimeout(1500);
  echoes.length = 0;
  for (const key of "abcdefghijklmnopqrst") {
    await page.keyboard.press(key);
    await page.waitForTimeout(60);
  }
  expect(echoes.length).toBeGreaterThan(10);
  echoes.sort((a, b) => a - b);
  expect(echoes[Math.floor(echoes.length / 2)]).toBeLessThan(50);

  await page.goto(`${DEV}/settings`);
  await page.getByRole("heading", { level: 1 }).waitFor();
  const box = page.getByPlaceholder("Search or jump to");
  const ms = await middle(5, async () => {
    const one = await took(
      () => page.keyboard.press("ControlOrMeta+k"),
      () => box.waitFor(),
    );
    await expect(box).toBeFocused();
    await page.waitForTimeout(100);
    await page.keyboard.press("Escape");
    await expect(box).toHaveCount(0);
    return one;
  });
  expect(ms).toBeLessThan(100);
});

test("a session starts within three seconds, and what its agent says is there at once", async ({
  page,
}) => {
  await signedIn(page);
  await page.goto(DEV);
  await page.getByRole("button", { name: "New session" }).first().click();
  await page.locator(".nw textarea").fill("say Ready to go");
  const ms = await took(
    async () => {
      await page.locator(".nw [data-start]").click();
      await page.locator(".sl [data-key]").first().click();
    },
    () => page.locator(".say", { hasText: "Ready to go" }).waitFor(),
  );
  expect(ms).toBeLessThan(3000);
});
