import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import {
  CODE,
  WAKE_PASSWORD,
  gatewayStatus,
  incus,
  ownerStatus,
  reset,
  set,
  sshWake,
} from "./stack.ts";

test.beforeEach(async ({ request }) => {
  await reset(request);
});

async function signIn(page: Page, password: string) {
  await page.getByLabel("Wake password").fill(password);
  await page.getByRole("button", { name: "Wake" }).click();
}

// Scenario 1: asleep → visit the editor → password → phases → the page.
test("an asleep devbox wakes on sign-in and opens the page that was asked for", async ({
  page,
  request,
}) => {
  // The boot screen talks to its own origin's /__devbox/ and to nothing else.
  const elsewhere: string[] = [];
  let booting = true;
  page.on("request", (sent) => {
    const url = new URL(sent.url());
    const own =
      url.origin === CODE && (url.pathname.startsWith("/__devbox/") || sent.isNavigationRequest());
    if (booting && !own) elsewhere.push(sent.url());
  });

  await page.goto(`${CODE}/workspace?folder=/home/dev/code`);
  await expect(page.getByRole("heading")).toHaveText("Devbox is asleep");
  await expect(page).toHaveTitle("Code · devbox");
  await expect(page.getByLabel("Wake password")).toBeFocused();
  expect((await incus(request)).stateChanges).toBeNull();

  // A wrong password says so and wakes nothing; the page to return to is not forgotten.
  await page.getByLabel("Wake password").fill("FAKE-wrong");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toHaveText("Wrong password.");
  expect((await incus(request)).stateChanges).toBeNull();

  await signIn(page, WAKE_PASSWORD);
  await expect(page.getByRole("heading")).toHaveText("Waking your devbox");
  await expect(page.getByRole("progressbar")).toBeVisible();
  await expect(page.locator("li.active .lbl")).toContainText("Starting the devbox");
  await expect(page.locator("li.active small")).toHaveText(
    "Restoring saved memory — your sessions pick up where they left off",
  );
  // The VM's step first and the repositories' last; a step between them has a row only when
  // it takes time.
  await expect(page.locator("li").first()).toContainText("Starting the devbox");
  await expect(page.locator("li").last()).toContainText("Syncing repositories from GitHub");
  // The phases advance, and the page reloads into the editor when the wake is done.
  await expect(page.locator("li.done").first()).toContainText("Starting the devbox");
  await expect(page.getByRole("heading")).toHaveText("code-server", {
    timeout: 20_000,
  });
  booting = false;
  await expect(page.locator("#url")).toHaveText("/workspace?folder=/home/dev/code");
  await expect(page.locator("#host")).toHaveText("code.example.com");

  const state = await incus(request);
  expect(state.status).toBe("Running");
  expect(state.stateChanges).toEqual([{ action: "start", stateful: true, timeout: -1 }]);
  expect(elsewhere).toEqual([]);

  // Signed in and awake: the next visit goes straight through.
  await page.goto(`${CODE}/another`);
  await expect(page.locator("#url")).toHaveText("/another");
});

test("a failed wake says why and Try again retries", async ({ page, request }) => {
  await set(request, { start: "fail" });
  await page.goto(`${CODE}/`);
  await signIn(page, WAKE_PASSWORD);
  await expect(page.getByRole("heading")).toHaveText("Couldn't wake the devbox", {
    timeout: 20_000,
  });
  await expect(page.locator(".sub")).toHaveText('incus: Failed to start device "eth0"');

  await set(request, { start: "ok" });
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(page.getByRole("heading")).toHaveText("code-server", {
    timeout: 20_000,
  });
});

test("the sign-in form works from the keyboard alone", async ({ page }) => {
  await page.goto(`${CODE}/`);
  await expect(page.getByLabel("Wake password")).toBeFocused();
  await page.keyboard.type(WAKE_PASSWORD);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading")).toHaveText("Waking your devbox");
  const live = page.locator("[aria-live=polite]");
  await expect(live.getByRole("heading")).toBeVisible(); // state changes are announced
});

// A wake started anywhere shows on a page without the cookie, live, and opens the editor.
test("a page without the cookie follows a wake started over SSH into the editor", async ({
  page,
  request,
}) => {
  await page.goto(`${CODE}/workspace`);
  await expect(page.getByRole("heading")).toHaveText("Devbox is asleep");
  await expect(page.getByLabel("Wake password")).toBeVisible();

  await sshWake(request);
  // Within a second of the wake, give or take the login reaching the gateway.
  await expect(page.getByRole("heading")).toHaveText(
    /^Waking: started from Rex or SSH at \d\d:\d\d UTC$/,
    { timeout: 2_000 },
  );
  await expect(page.getByLabel("Wake password")).toHaveCount(0);
  await expect(page.getByRole("progressbar")).toBeVisible();
  await expect(page.getByRole("heading")).toHaveText("code-server", {
    timeout: 20_000,
  });
  await expect(page.locator("#url")).toHaveText("/workspace");
});

// Without the wake password, logged in to code-server only: typing in the editor is someone using
// the devbox, and the countdown restarts.
test("someone who followed a wake into the editor and logged in to code-server alone keeps it awake by typing", async ({
  page,
  request,
}) => {
  await set(request, { codeLogin: "on" });
  await page.goto(`${CODE}/workspace`);
  await sshWake(request);
  await expect(page.getByRole("heading")).toHaveText("code-server's login", {
    timeout: 20_000,
  });
  await page.getByLabel("Password").fill("FAKE-code-server-password");
  await page.getByRole("button", { name: "Submit" }).click();
  await expect(page.getByRole("heading")).toHaveText("code-server");
  await expect(page.locator("#url")).toHaveText("/workspace");
  await expect(page.locator("#socket")).toHaveText("open");

  const before = (await ownerStatus(request)).idle?.lastActivity?.at ?? 0;
  await page.getByLabel("Editor").fill("x".repeat(5000));
  await expect
    .poll(async () => (await ownerStatus(request)).idle?.lastActivity, {
      timeout: 10_000,
    })
    .toMatchObject({
      kind: "editor",
      detail: expect.stringMatching(/ bytes in a minute$/),
    });
  expect((await ownerStatus(request)).idle?.lastActivity?.at).toBeGreaterThan(before);
});

test("a page loaded while the devbox is awake opens the editor without the form", async ({
  page,
  request,
}) => {
  await sshWake(request);
  await expect
    .poll(async () => (await gatewayStatus(request)).state, { timeout: 20_000 })
    .toBe("awake");
  await expect.poll(async () => (await gatewayStatus(request)).phase).toBe("idle");
  await page.goto(`${CODE}/workspace`);
  await expect(page.getByRole("heading")).toHaveText("code-server");
  await expect(page.getByLabel("Wake password")).toHaveCount(0);
});

// The awake page, loaded again and again after code-server's service worker is registered, is
// not activity: the countdown keeps growing. (In production every 30 s for 15 minutes; here
// every half second, as the same requests.)
test("the awake page and the service worker never restart the countdown", async ({
  page,
  request,
}) => {
  await page.goto(`${CODE}/with-worker`);
  await page.getByLabel("Wake password").fill(WAKE_PASSWORD);
  await page.getByRole("button", { name: "Wake" }).click();
  await expect(page.locator("#worker")).toHaveText("ready", {
    timeout: 20_000,
  });
  await expect.poll(async () => (await gatewayStatus(request)).phase).toBe("idle");
  const idle = async () =>
    (
      (await (await page.request.get(`${CODE}/__devbox/status`)).json()) as {
        idle: { gatewayIdleMs: number };
      }
    ).idle.gatewayIdleMs;
  // Settled: what the sign-in itself did is behind.
  await page.waitForTimeout(500);
  let before = await idle();
  for (let round = 0; round < 8; round++) {
    await page.goto(`${CODE}/__devbox/awake`);
    await page.waitForTimeout(500);
    const now = await idle();
    expect(now, `round ${String(round)}`).toBeGreaterThan(before);
    before = now;
  }
});

// A minute before an idle sleep (here ten seconds), the editor's page gets a bar
// with the warning and its seconds; a key on the page keeps the devbox awake, and the bar says so.
test("the editor's page warns of an idle sleep, and a key on it keeps the devbox awake", async ({
  page,
  request,
}) => {
  await reset(request, "10s");
  await page.goto(`${CODE}/workspace`);
  await page.getByLabel("Wake password").fill(WAKE_PASSWORD);
  await page.getByRole("button", { name: "Wake" }).click();
  await expect(page.getByRole("heading")).toHaveText("code-server", {
    timeout: 20_000,
  });
  await expect.poll(async () => (await gatewayStatus(request)).phase).toBe("idle");
  const bar = page.getByRole("status");
  await expect(bar).toHaveCount(0);

  // Idle for 12 s is a sleep; the warning comes 10 s before it.
  await set(request, { idle: "12s" });
  await expect(bar).toHaveText(
    /^devbox goes to sleep in \d+s \(idle \d+m\): press any key to keep it awake$/,
    { timeout: 10_000 },
  );
  expect((await ownerStatus(request)).lifecycle).toBe("warning");
  await page.keyboard.press("Shift");
  await expect(bar).toHaveText("devbox was kept awake: a key or a click on the editor page");
  await set(request, { idle: "15m" });
  expect((await ownerStatus(request)).lifecycle).toBe("counting down");
  // Nothing was asked of Incus but the wake, and the editor is still the page.
  expect((await incus(request)).status).toBe("Running");
  expect((await incus(request)).stateChanges?.map((change) => change.action)).toEqual(["start"]);
  await expect(page.getByRole("heading")).toHaveText("code-server");
});
