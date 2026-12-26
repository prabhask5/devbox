import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { devrex, gatewayStatus, incus, set } from "./stack.ts";

// The editor's own address: the same boot screen and the same sign-in as DevRex's, then
// code-server, and nothing else. The two addresses are apart as they are on the internet.
const EDITOR = "https://code.example.com";
const DEVREX = "https://dev.example.com";

test.beforeEach(({ browserName }) => {
  test.skip(browserName !== "chromium", "only Chromium can be told where these names are");
});

async function signedIn(page: Page, awake: boolean, warn?: string): Promise<void> {
  const value = await devrex(page.request, awake, warn);
  await page
    .context()
    .addCookies([
      { name: "devbox_in", value, url: DEVREX, secure: true, httpOnly: true, sameSite: "Lax" },
    ]);
}

const editor = (page: Page) => page.getByRole("heading", { name: "code-server", exact: true });

test("signed out and asleep there is the boot screen, and no page load wakes devbox", async ({
  page,
}) => {
  await devrex(page.request, false);
  await page.goto(`${EDITOR}/?folder=/home/dev/code`);
  await expect(page.getByRole("button", { name: /passkey/ })).toBeVisible();
  await expect(editor(page)).toHaveCount(0);
  await page.reload();
  expect((await incus(page.request)).status).toBe("Stopped");
});

test("Power up brings back the page that was asked for", async ({ page }) => {
  await signedIn(page, false);
  await page.goto(`${EDITOR}/?folder=/home/dev/code`);
  await page.getByRole("button", { name: "Power up" }).click();
  await expect(editor(page)).toBeVisible({ timeout: 30_000 });
  await expect(page.locator("#url")).toHaveText("/?folder=/home/dev/code");
  await expect(page.locator("#socket")).toHaveText("open");
  expect((await incus(page.request)).stateChanges?.at(-1)).toMatchObject({
    action: "start",
    stateful: true,
  });
});

test("a wake that fails says why, and is tried again from there", async ({ page }) => {
  await signedIn(page, false);
  await set(page.request, { start: "fail" });
  await page.goto(EDITOR);
  await page.getByRole("button", { name: "Power up" }).click();
  await expect(page.getByText("It did not wake")).toBeVisible();
  await set(page.request, { start: "ok" });
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(editor(page)).toBeVisible({ timeout: 30_000 });
});

test("it opens where DevRex's own address can't be reached", async ({ page }) => {
  await signedIn(page, true);
  await page.goto(EDITOR);
  await expect(editor(page)).toBeVisible();
  await page.context().route(`${DEVREX}/**`, (r) => r.abort());
  await set(page.request, { idle: "1s" });
  await expect(page.getByRole("button", { name: "Power up" })).toBeVisible({ timeout: 30_000 });
  await set(page.request, { idle: "15m" });
  await page.getByRole("button", { name: "Power up" }).click();
  await expect(editor(page)).toBeVisible({ timeout: 30_000 });
});

test("a key keeps devbox awake when a sleep is near, and the page makes room when it goes", async ({
  page,
}) => {
  await signedIn(page, true, "10s");
  await page.goto(EDITOR);
  await expect(editor(page)).toBeVisible();
  // It sleeps 12 s after the last activity, and says so 10 s before.
  await set(page.request, { idle: "12s" });
  const warning = page.locator("devrex-warning");
  await expect(warning).toContainText(/devbox goes to sleep in \d+ s/, { timeout: 20_000 });
  await page.locator("#editor").press("k");
  await expect(warning).toHaveCount(0);
  expect((await gatewayStatus(page.request)).vm).toBe("running");
  // Nobody there the next time: the boot screen takes the editor's place, and wakes nothing.
  await expect(warning).toContainText(/devbox goes to sleep in \d+ s/, { timeout: 20_000 });
  await expect(page.getByRole("button", { name: "Power up" })).toBeVisible({ timeout: 30_000 });
  await expect(editor(page)).toHaveCount(0);
  await page.reload();
  expect((await incus(page.request)).status).toBe("Stopped");
});
