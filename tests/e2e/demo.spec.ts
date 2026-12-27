import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { CATALOG } from "../../web/devrex/src/demo/catalog.ts";
import type { Entry } from "../../web/devrex/src/demo/catalog.ts";
import { DEV } from "./stack.ts";

// The demo is the app with invented work, so what holds here holds for the app: every screen,
// state and transition plays to its end, on the website and the phone, with nothing in the console.

/** Fails the test on anything the page complains about, and on anything it loads from outside /demo,
 * the one path that is open where a sign-in stands in front of the rest. */
function quiet(page: Page): string[] {
  const said: string[] = [];
  page.on("pageerror", (e) => said.push(`error: ${e.message}`));
  page.on("console", (m) => {
    if (m.type() === "error") said.push(`console: ${m.text()}`);
  });
  page.on("request", (r) => {
    const at = new URL(r.url());
    if (at.protocol.startsWith("http") && !/^\/demo(\/|$)/.test(at.pathname))
      said.push(`outside /demo: ${r.url()}`);
  });
  return said;
}

const phone = (page: Page): boolean => (page.viewportSize()?.width ?? 0) < 760;

test("the demo opens for anyone, and Show… lists what DevRex can look like", async ({ page }) => {
  const said = quiet(page);
  await page.goto(`${DEV}/demo`);
  await page.getByRole("button", { name: "Show…" }).click();
  await expect(
    page.getByRole("navigation", { name: "Everything DevRex can look like" }),
  ).toContainText("Powering up");
  expect(said).toEqual([]);
});

test("on a computer the demo shows the phone too, in a window of its own", async ({ page }) => {
  test.skip(phone(page), "a phone has one layout");
  const said = quiet(page);
  await page.goto(`${DEV}/demo`);
  await page.getByRole("button", { name: "Phone", exact: true }).click();
  const inside = page.frameLocator("iframe");
  await expect(inside.locator(".tabs .tab")).toHaveCount(5);
  await page.getByRole("button", { name: "Website", exact: true }).click();
  await expect(page.locator("iframe")).toHaveCount(0);
  expect(said).toEqual([]);
});

test("Play all goes from one moment to the next by itself", async ({ page }) => {
  await page.goto(`${DEV}/demo`);
  const name = page.locator(".demobar .dn8");
  await page.getByRole("button", { name: "Play all" }).click();
  await page.evaluate(() => {
    (window as unknown as Player).devrexDemo.slow(8);
  });
  const first = await name.textContent();
  await expect(name).not.toHaveText(first ?? "", { timeout: 20_000 });
  await page.getByRole("button", { name: "Stop", exact: true }).click();
  await expect(page.getByRole("button", { name: "Play all" })).toBeVisible();
});

test("while the demo is on, every other page is its twin; Exit ends it", async ({ page }) => {
  await page.goto(`${DEV}/demo`);
  await page.goto(`${DEV}/sessions`);
  await expect(page).toHaveURL(`${DEV}/demo/sessions`);
  await page.getByRole("button", { name: "Exit", exact: true }).click();
  await expect(page).toHaveURL(`${DEV}/sessions`);
  await expect(page.locator(".demobar")).toHaveCount(0);
});

/** What the demo gives the tests: any moment, at any speed. */
interface Player {
  devrexDemo: { play: (id: string) => void; slow: (rate: number) => void };
}

// In parts, so that several machines can share them.
const PARTS = 4;
for (let part = 0; part < PARTS; part++) {
  test(`every moment plays to its end, part ${String(part + 1)} of ${String(PARTS)}`, async ({
    page,
  }) => {
    test.setTimeout(300_000);
    const said = quiet(page);
    await page.goto(`${DEV}/demo?frame`);
    const all = CATALOG.filter(
      (m: Entry) => m.only === undefined || (m.only === "phone") === phone(page),
    ).map((m) => m.id);
    expect(all.length).toBeGreaterThan(80);
    await page.waitForFunction(() => "devrexDemo" in window);
    const size = Math.ceil(all.length / PARTS);
    for (const id of all.slice(part * size, (part + 1) * size)) {
      await page.evaluate((m) => {
        const { devrexDemo } = window as unknown as Player;
        devrexDemo.slow(4);
        devrexDemo.play(m);
      }, id);
      await expect(page.locator("html"), id).toHaveAttribute("data-demo", "over", {
        timeout: 30_000,
      });
      // A press on what is not there, an error, a file that is missing: the console has each.
      expect(said, id).toEqual([]);
      expect(
        await page.evaluate(() => document.documentElement.scrollWidth - innerWidth),
        `${id} is wider than the screen`,
      ).toBeLessThanOrEqual(0);
    }
  });
}

test("a question is answered in place, and the next one takes its room", async ({ page }) => {
  await page.goto(`${DEV}/demo`);
  const title = page.getByRole("heading", { level: 1 });
  const n = Number.parseInt((await title.textContent()) ?? "", 10);
  await page.getByRole("button", { name: "30 days" }).click();
  await expect(title).toHaveText(new RegExp(`${String(n - 1)} things need you`));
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
