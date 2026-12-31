// Nothing is waited for in silence (web/devrex/src/ui/busy.ts): with a line on which everything that is asked for
// takes a second and a half, every button of every page is pressed, and what asks devbox for something shows it.
import { expect, test } from "@playwright/test";
import type { Locator, Page } from "@playwright/test";
import { DEV, devrex } from "./stack.ts";

const phone = (page: Page): boolean => (page.viewportSize()?.width ?? 0) < 900;

// What the service worker fetches is not slowed.
test.use({ serviceWorkers: "block" });

/** Signed in, with a session, a token, a schedule and an artifact, over a slow line. Counts what is asked for. */
async function slow(page: Page): Promise<{ on: number; begun: number }> {
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  const value = await devrex(page.request);
  await page
    .context()
    .addCookies([
      { name: "devbox_in", value, url: DEV, secure: true, httpOnly: true, sameSite: "Lax" },
    ]);
  const make = async (path: string, data: unknown): Promise<void> => {
    const r = await page.request.post(`${DEV}/api/v1/${path}`, { data, headers: { Origin: DEV } });
    expect(r.ok(), `${path}: ${await r.text()}`).toBe(true);
  };
  await make("sessions", { agent: "cc", text: "say Here" });
  await make("tokens", { name: "my-script" });
  await make("artifacts", { title: "A plan" });
  await make("schedules", {
    agent: "cc",
    title: "Weekly",
    repeat: "weekly",
    day: 1,
    at: "08:00",
    on: true,
    text: "say Hello",
  });
  const under = { on: 0, begun: 0 };
  await page.route("**/api/v1/**", async (route) => {
    const r = route.request();
    if (r.method() === "GET" || r.url().endsWith("/look")) {
      await route.continue();
      return;
    }
    under.on++;
    under.begun++;
    await new Promise((go) => setTimeout(go, 1500));
    under.on--;
    await route.continue().catch(() => undefined);
  });
  return under;
}

/** What says that something is at work: on what was pressed, in a message, or the page that shows it already. */
const shows = (page: Page): Promise<boolean> =>
  page.evaluate(() =>
    [...document.querySelectorAll("[data-busy], .eyes.work, .slip")].some(
      (e) => e.getClientRects().length > 0 && e.closest("[inert]") === null,
    ),
  );

const PAGES = [
  "/",
  "/sessions",
  "/artifacts",
  "/devbox",
  "/settings",
  "/settings/tokens",
  "/settings/devices",
  "/settings/agents",
  "/settings/connections",
  "/settings/repositories",
  "/settings/notifications",
];

for (const path of PAGES)
  test(`nothing on ${path} is waited for in silence`, async ({ page }) => {
    test.setTimeout(180_000);
    const under = await slow(page);
    const open = async (): Promise<void> => {
      await page.goto(DEV + path);
      await expect(page.locator(".view .it, .view .pg > *").first()).toBeVisible();
      await page.waitForTimeout(500);
    };
    await open();
    await page.waitForTimeout(2000); // the time zone is said once
    const all = page.locator(".view:not([inert])").locator("button, [role=button]");
    const silent: string[] = [];
    const press = async (one: Locator, name: string): Promise<void> => {
      const before = await page.locator("body").innerText();
      const { begun } = under;
      await one.click({ timeout: 2000 }).catch(() => undefined);
      for (let i = 0; i < 5 && under.begun === begun; i++) await page.waitForTimeout(40);
      if (under.begun === begun) return;
      await page.waitForTimeout(400);
      if ((await shows(page)) || (await page.locator("body").innerText()) !== before) return;
      silent.push(name);
    };
    const many = Math.min(await all.count(), 40);
    for (let i = 0; i < many; i++) {
      const one = all.nth(i);
      if (!(await one.isVisible()) || !(await one.isEnabled())) continue;
      const name = (await one.getAttribute("aria-label")) ?? (await one.innerText());
      await press(one, name);
      const verb = page.locator(".asks9 .btn").first();
      if (await verb.isVisible()) {
        await press(verb, `${name}: ${await verb.innerText()}`);
      }
      await open();
    }
    expect(silent).toEqual([]);
  });

test("a token that is stopped is at work until it is gone from the list", async ({ page }) => {
  await slow(page);
  await page.goto(`${DEV}/settings/tokens`);
  await page.getByRole("button", { name: "Stop it" }).first().click();
  const verb = page.locator(".asks9 .btn").first();
  await verb.click();
  await expect(verb.locator(".eyes.work")).toBeVisible();
  await page.waitForTimeout(700);
  await expect(verb, "until devbox answered").toBeVisible();
  await expect(page.locator(".asks9")).toBeHidden();
  // The question goes when the row does, and not before.
  await expect(page.getByText("my-script")).toBeHidden({ timeout: phone(page) ? 700 : 500 });
});
