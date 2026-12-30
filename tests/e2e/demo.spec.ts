// The demo: a mode of one tab, whose journeys play by themselves. What they show together: journeys.spec.ts.
import { expect, test } from "@playwright/test";
import type { Locator, Page } from "@playwright/test";
import type { Player } from "./player.ts";
import { DEV } from "./stack.ts";

const phone = (page: Page): boolean => size(page).width < 900;
const size = (page: Page): { width: number; height: number } =>
  page.viewportSize() ?? { width: 0, height: 0 };
const box = async (it: Locator): Promise<{ x: number; y: number; width: number; height: number }> =>
  (await it.boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };

const now = (
  page: Page,
): Promise<{ journey: number; step: number; held: boolean; going: boolean; far: number }> =>
  page.evaluate(() => {
    const { playing, far } = (window as unknown as Player).journeys;
    return { journey: -1, step: -1, held: false, going: false, ...playing, far: far() };
  });
const starts = (page: Page): Promise<number[]> =>
  page.evaluate(() => (window as unknown as Player).journeys.parts.map((p) => p.from));
/** The card is gone, and it plays as it is meant. */
const there = (page: Page): Promise<void> =>
  expect.poll(async () => (await now(page)).going, { timeout: 20_000 }).toBe(false);

let wrong: string[] = [];
let outside: string[] = [];
test.beforeEach(async ({ page }) => {
  wrong = [];
  outside = [];
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  page.on("pageerror", (e) => wrong.push(e.message));
  page.on("console", (m) => {
    if (m.type() === "error") wrong.push(m.text());
  });
  // Everything it needs is under /demo: the rest may be behind a sign-in.
  page.on("request", (r) => {
    const at = new URL(r.url());
    if (at.protocol.startsWith("http") && !/^\/demo(\/|$)/.test(at.pathname)) outside.push(r.url());
  });
});
test.afterEach(() => {
  expect({ wrong, outside }).toEqual({ wrong: [], outside: [] });
});

const slip = (page: Page): Locator => page.getByRole("region", { name: "The demo" });
const bar = (page: Page): Locator => page.getByRole("region", { name: "The journey", exact: true });
const list = (page: Page): Locator => page.getByRole("region", { name: "Journeys" });
const key = (page: Page, name: string): Locator =>
  bar(page).getByRole("button", { name, exact: true });
async function open(page: Page, to = "/demo"): Promise<void> {
  await page.goto(`${DEV}${to}`);
  await expect(slip(page)).toBeVisible();
}
/** The list of them, by the dot where the sign is folded. */
async function journeys(page: Page): Promise<void> {
  if (!(await slip(page).isVisible())) await page.getByRole("button", { name: "Demo" }).click();
  await slip(page).getByRole("button", { name: "Journeys" }).click();
}
async function play(page: Page, name: string): Promise<void> {
  await open(page);
  await journeys(page);
  await list(page).getByRole("button", { name }).click();
  await expect(bar(page)).toBeVisible();
  await there(page);
}

test("it opens for anybody, as the app does, and lasts in this tab until Exit", async ({
  page,
  context,
}) => {
  await open(page);
  await expect(page).toHaveTitle("DevRex demo");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("3 things need you");
  await journeys(page);
  await expect(list(page).getByRole("button", { name: "Play all" })).toBeVisible();
  await expect(list(page).locator("li")).toHaveCount(12);
  await list(page).getByRole("button", { name: "Close", exact: true }).click();
  await expect(list(page)).toHaveCount(0);
  await page.goto(`${DEV}/sessions`);
  await expect(page).toHaveURL(`${DEV}/demo/sessions`);
  const other = await context.newPage();
  await other.goto(`${DEV}/sessions`);
  await expect(other, "another tab is the app's").toHaveURL(`${DEV}/sessions`);
  await other.close();
  outside = []; // on the way there
  await page.getByRole("button", { name: "Demo" }).click();
  await slip(page).getByRole("button", { name: "Exit" }).click();
  await expect(page).toHaveURL(`${DEV}/`);
  await expect(slip(page)).toHaveCount(0);
  outside = []; // that was the app
  wrong = []; // which nobody is signed in to
});

test("a journey plays by itself, and its bar lies over a page that never moves for it", async ({
  page,
}) => {
  await open(page);
  const at = async (): Promise<unknown> => [await box(page.locator("#app .main"))];
  const before = await at();
  await journeys(page);
  await list(page).getByRole("button", { name: "What needs you" }).click();
  await there(page);
  expect(await at()).toEqual(before);
  const face = await box(bar(page).locator(".face"));
  expect([face.width, face.height]).toEqual([
    phone(page) ? Math.min(386, size(page).width - 16) : 420,
    108,
  ]);
  expect(Math.abs(face.x + face.width / 2 - size(page).width / 2)).toBeLessThan(1);
  await expect(bar(page).locator(".line .done")).toHaveCount((await starts(page)).length);
  const first = await now(page);
  await expect
    .poll(async () => (await now(page)).step, { timeout: 20_000 })
    .toBeGreaterThan(first.step);
  expect((await now(page)).far).toBeGreaterThan(first.far);
});

test("the bar folds into the dot, whose ring is the line, and opens again", async ({ page }) => {
  await play(page, "What needs you");
  const drawn = async (): Promise<number[]> => {
    const r = bar(page).locator("rect");
    return Promise.all(
      ["width", "height", "rx"].map(async (n) => Math.round(Number(await r.getAttribute(n)))),
    );
  };
  await key(page, "Collapse").click();
  const wide = phone(page) ? 14 : 20;
  await expect.poll(drawn).toEqual([wide, wide, wide / 2]);
  await expect(bar(page).locator(".face")).toBeHidden();
  await expect(bar(page).locator(".line .done").first()).toHaveCSS("stroke-width", "2px");
  await page
    .getByRole("button", { name: "Stand still, on the page" })
    .click({ position: { x: 100, y: 400 } });
  await expect(page.getByText("Touch to go on")).toHaveCSS("opacity", "1");
  await page.getByRole("button", { name: "Open the bar" }).click();
  await expect.poll(async () => (await drawn())[1]).toBe(108);
});

test("with less motion the bar changes at once, and the journey plays", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await play(page, "What needs you");
  await key(page, "Collapse").click();
  await page.waitForTimeout(150);
  await expect(bar(page).locator("rect")).toHaveAttribute("width", phone(page) ? "14.00" : "20.00");
  const { step } = await now(page);
  await expect.poll(async () => (await now(page)).step, { timeout: 20_000 }).toBeGreaterThan(step);
});

test("a phone's own keyboard stays down while a journey plays, and comes once it is over", async ({
  page,
}) => {
  await play(page, "One session, from start to end");
  const field = page.getByPlaceholder("What should it do?");
  await expect(field).toBeFocused({ timeout: 20_000 });
  await expect(field).toHaveAttribute("inputmode", "none");
  await key(page, "Stop the journey").click();
  await expect(bar(page)).toBeHidden();
  await expect(field).not.toHaveAttribute("inputmode");
});

test("a touch on the page holds everything, in the middle of a movement too, and another goes on", async ({
  page,
}) => {
  await play(page, "What needs you");
  await page
    .getByRole("button", { name: "Stand still, on the page" })
    .click({ position: { x: 100, y: 400 } });
  await expect(page.getByText("Touch to go on")).toHaveCSS("opacity", "1");
  const still = (): Promise<number[]> =>
    page.evaluate(() => [
      (window as unknown as Player).journeys.far(),
      ...document
        .getAnimations()
        .flatMap((a) =>
          a.effect instanceof KeyframeEffect && a.effect.target?.closest(".demo-layer") === null
            ? [Number(a.currentTime)]
            : [],
        ),
    ]);
  const was = await still();
  expect(was.length, "something moves").toBeGreaterThan(1);
  await page.waitForTimeout(1500);
  expect(await still()).toEqual(was);
  await page
    .getByRole("button", { name: "Go on, on the page" })
    .click({ position: { x: 100, y: 400 } });
  await expect.poll(async () => (await now(page)).far).toBeGreaterThan(was[0] ?? 1);
  await page.keyboard.press("Space");
  await expect.poll(async () => (await now(page)).held).toBe(true);
});

test("the line goes to a part, by a tap or drawn along, and says its name", async ({ page }) => {
  await play(page, "One session, from start to end");
  const { x, y, width } = await box(bar(page).getByRole("slider"));
  const { ends, parts } = await page.evaluate(() => {
    const p = (window as unknown as Player).journeys;
    return { ends: p.ends(), parts: p.parts };
  });
  // The line begins six pixels into what takes a finger for it.
  const middle = (i: number): number =>
    x + 6 + (width - 12) * (((ends[i - 1] ?? 0) + (ends[i] ?? 0)) / 2);
  await page.mouse.move(middle(1), y + 10);
  await page.mouse.down();
  await page.mouse.move(middle(3), y + 10, { steps: 5 });
  await expect(bar(page).locator("p")).toHaveText(parts[3]?.name ?? "");
  await page.mouse.up();
  await expect(page.locator(".demo-card[data-on] h1")).toHaveText(parts[3]?.name ?? "");
  await expect(page.locator(".demo-card[data-on] p")).toHaveText(
    `Part 4 of ${String(parts.length)}\nOne session, from start to end`,
  );
  await there(page);
  expect((await now(page)).step).toBe(parts[3]?.from);
  await page.mouse.click(middle(1), y + 10);
  await there(page);
  expect((await now(page)).step, "back is from the beginning").toBe(parts[1]?.from);
  await expect(page.locator(".demo-card[data-on]")).toHaveCount(0);
});

test("back is a music player's, and the ends are gray", async ({ page }) => {
  await play(page, "What needs you");
  await expect(key(page, "The part before")).toBeDisabled();
  await key(page, "The next part").click();
  await there(page);
  const parts = await starts(page);
  expect((await now(page)).step).toBe(parts[1]);
  await page.waitForTimeout(3200);
  await key(page, "The part before").click();
  await there(page);
  expect((await now(page)).step, "later it begins this one again").toBe(parts[1]);
  await key(page, "The part before").click();
  await there(page);
  expect((await now(page)).step, "at once it is the one before").toBe(0);
  await key(page, "The next journey").click();
  await expect(page.locator(".demo-card[data-on] h1")).toHaveText("One session, from start to end");
  await expect(page.locator(".demo-card[data-on] p")).toContainText(/^3 of 12/);
  await there(page);
  await key(page, "The journey before").click();
  await there(page);
  expect((await now(page)).journey).toBe(1);
  await page.evaluate(() => {
    (window as unknown as Player).journeys.start(11);
  });
  await there(page);
  await expect(key(page, "The next journey")).toBeDisabled();
});

test("stopped, one is where it was and can press everything, and can go on with it", async ({
  page,
}) => {
  await play(page, "What needs you");
  await key(page, "The next part").click();
  await there(page);
  await key(page, "Stop the journey").click();
  await expect(bar(page)).toHaveCount(0);
  await expect(slip(page), "the dot is all there is of it").toBeHidden();
  await expect(page).toHaveURL(new RegExp(`^${DEV}/demo`));
  await page.goto(`${DEV}/demo/sessions`);
  await page.locator('[data-key="list"]').click();
  await expect(page.locator(".msgs")).toContainText("120 fps");
  await journeys(page);
  await list(page).getByRole("button", { name: "Go on with 2, What needs you" }).click();
  await there(page);
  expect((await now(page)).step).toBe((await starts(page))[1]);
});

test("a question is answered in place, and the next one takes its room", async ({ page }) => {
  await open(page, "/demo/");
  const title = page.getByRole("heading", { level: 1 });
  await expect(title).toHaveText("3 things need you");
  await page.getByRole("button", { name: "30 days" }).click();
  await expect(title).toHaveText("2 things need you");
  await expect(page.locator(".need.lead .q")).toHaveText(/real btrfs pool/);
});

test("back and forward go where the user was", async ({ page }) => {
  await open(page, "/demo/sessions");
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
  await open(page, "/demo/sessions/list");
  await page.getByLabel("Message Claude Code").fill("Now do History too");
  await page.getByLabel("Message Claude Code").press("Enter");
  await expect(page.locator(".msg").last()).toHaveText("Now do History too");
  await expect(page.getByLabel("Message Claude Code")).toHaveValue("");
});

test("the opening is the whole window, from its middle, over all of the page", async ({ page }) => {
  await page.addInitScript(() => {
    sessionStorage.removeItem("devrex-opened");
  });
  await page.goto(`${DEV}/demo`);
  const opening = page.locator("canvas.opening9");
  await expect(opening).toBeVisible();
  const { width, height } = page.viewportSize() ?? { width: 0, height: 0 };
  expect(await opening.boundingBox()).toEqual({ x: 0, y: 0, width, height });
  const covered = await page.evaluate(() =>
    [0.02, 0.5, 0.98].flatMap((x) =>
      [0.02, 0.5, 0.98].map((y) =>
        document.elementFromPoint(innerWidth * x, innerHeight * y)?.classList.contains("opening9"),
      ),
    ),
  );
  expect(covered).toEqual(Array(9).fill(true));
  await expect(opening).toHaveCount(0, { timeout: 8000 });
});
