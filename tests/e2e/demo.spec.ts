import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { DEV } from "./stack.ts";

// The demo is the app with invented work, so what holds here holds for the app: every screen,
// state and transition plays to its end, on the website and the phone, with nothing in the console.

/** Fails the test on anything the page complains about. */
function quiet(page: Page): string[] {
  const said: string[] = [];
  page.on("pageerror", (e) => said.push(`error: ${e.message}`));
  page.on("console", (m) => {
    if (m.type() === "error") said.push(`console: ${m.text()}`);
  });
  return said;
}

const phone = (page: Page): boolean => (page.viewportSize()?.width ?? 0) < 760;

test("the demo opens for anyone, and Show… lists what DevRex can look like", async ({ page }) => {
  const said = quiet(page);
  await page.goto(`${DEV}/demo`);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(/3 things need you/);
  await page.getByRole("button", { name: "Show…" }).click();
  await expect(
    page.getByRole("navigation", { name: "Everything DevRex can look like" }),
  ).toContainText("Powering up");
  expect(said).toEqual([]);
});

test("while the demo is on, every other page is its twin; Exit ends it", async ({ page }) => {
  await page.goto(`${DEV}/demo`);
  await page.goto(`${DEV}/sessions`);
  await expect(page).toHaveURL(`${DEV}/demo/sessions`);
  await page.getByRole("button", { name: "Exit", exact: true }).click();
  await expect(page).toHaveURL(`${DEV}/sessions`);
  await expect(page.locator(".demobar")).toHaveCount(0);
});

test("every moment plays to its end", async ({ page }) => {
  test.setTimeout(420_000);
  const said = quiet(page);
  await page.goto(`${DEV}/demo`);
  await page.getByRole("button", { name: "Show…" }).click();
  const names = await page.locator(".demolist section button").evaluateAll(
    (all, small) =>
      all
        .map((b) => ({
          title: b.querySelector("b")?.textContent ?? "",
          on: b.querySelector("em")?.textContent ?? "",
        }))
        .filter((m) => !m.on.endsWith(small ? "website" : "phone")),
    phone(page),
  );
  expect(names.length).toBeGreaterThan(25);
  await page.getByRole("button", { name: "Show…" }).click();
  for (const { title } of names) {
    await page.getByRole("button", { name: "The next one" }).click();
    await expect(page.locator(".demobar .dn8")).toContainText(title);
    await page.waitForFunction(() => document.documentElement.dataset.demo === "over", undefined, {
      timeout: 20_000,
    });
    expect(said, title).toEqual([]);
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth - innerWidth),
      `${title} is wider than the screen`,
    ).toBeLessThanOrEqual(0);
  }
});

test("a question is answered in place, and the next one takes its room", async ({ page }) => {
  await page.goto(`${DEV}/demo`);
  await page.getByRole("button", { name: "30 days" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(/2 things need you/);
  await expect(page.locator(".need.lead .q")).toHaveText(/real btrfs pool/);
});

test("back and forward go where the user was", async ({ page }) => {
  await page.goto(`${DEV}/demo/sessions`);
  await page.locator('[data-key="list"]').click();
  await expect(page).toHaveURL(`${DEV}/demo/sessions/list`);
  await expect(page.locator(".msgs")).toContainText("120 fps");
  await page.goBack();
  await expect(page.locator('[data-key="gateway"]')).toBeVisible();
  await page.goForward();
  await expect(page.locator(".msgs")).toHaveCount(1);
  await expect(page.locator(".msgs")).toContainText("120 fps");
});

test("a message is sent with Enter and shows at once", async ({ page }) => {
  await page.goto(`${DEV}/demo/sessions/list`);
  await page.getByLabel("Message Claude Code").fill("Now do History too");
  await page.getByLabel("Message Claude Code").press("Enter");
  await expect(page.locator(".msg").last()).toHaveText("Now do History too");
  await expect(page.getByLabel("Message Claude Code")).toHaveValue("");
});
