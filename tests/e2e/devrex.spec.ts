import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { DEV, devrex, link } from "./stack.ts";

// The app against the real gateway and the real devrexd, with agents that do what they are told
// (tests/fakes/model says how a message is a script). How it looks is the demo's to show.

/** What went wrong in the page: nothing may. */
function quiet(page: Page): string[] {
  const said: string[] = [];
  page.on("pageerror", (e) => said.push(`error: ${e.message}`));
  return said;
}

const phone = (page: Page): boolean => (page.viewportSize()?.width ?? 0) < 760;

async function signedIn(page: Page, awake = true): Promise<void> {
  const value = await devrex(page.request, awake);
  await page
    .context()
    .addCookies([
      { name: "devbox_in", value, url: DEV, secure: true, httpOnly: true, sameSite: "Lax" },
    ]);
}

/** Starts Claude Code on a script, from wherever the page is, and opens the session. */
async function start(page: Page, script: string): Promise<void> {
  await page.getByRole("button", { name: "New session" }).first().click();
  await page.locator(".nw textarea").fill(script);
  await page.locator(".nw [data-start]").click();
  await page.locator(".sl [data-key]").first().click();
  await expect(page).toHaveURL(/\/sessions\/[\w-]+$/);
}

test("an agent's question is answered on Home, and it goes on", async ({ page }) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  const calm = page.getByRole("heading", { name: "Nothing needs you" });
  await expect(calm).toBeVisible();
  await start(page, "say Looking at it now\nask Which way? | Left | Right\nsay Going there");
  await expect(page.getByText("Looking at it now").first()).toBeVisible();
  await page.goto(DEV);
  await expect(page.getByText("Which way?").first()).toBeVisible();
  await page.getByRole("button", { name: "Left" }).click();
  await expect(calm).toBeVisible();
  await page.goBack();
  await expect(page.getByText("Going there", { exact: true })).toBeVisible();
  expect(said).toEqual([]);
});

test("a message is written, sent and answered, and the terminal is the same session", async ({
  page,
}) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  await start(page, "say First");
  await expect(page.getByText("First", { exact: true })).toBeVisible();
  const box = page.getByPlaceholder("Message Claude Code");
  await box.fill("run echo one-$((1+1))\nsay Second");
  await page.getByRole("button", { name: "Send" }).click();
  await expect(page.getByText("Second", { exact: true })).toBeVisible();
  await expect(page.getByText("echo one-$((1+1))").first()).toBeVisible();
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await expect(page.getByLabel("Terminal", { exact: true }).last()).toBeVisible();
  expect(said).toEqual([]);
});

test("a terminal takes what is typed", async ({ page }) => {
  test.skip(phone(page), "a phone types on its own keyboard");
  await signedIn(page);
  await page.goto(DEV);
  await page.getByRole("button", { name: "New session" }).first().click();
  await page.locator(".nw .kinds button", { hasText: "Terminal" }).click();
  await page.locator(".nw [data-start]").click();
  await page.locator(".sl [data-key]").first().click();
  await expect(page.locator(".term .xterm")).toBeVisible();
  await page.locator(".term").click();
  await page.keyboard.type("echo typed-$((40+2))\n");
  // What the terminal says is in the session's picture, too.
  await page.goto(`${DEV}/sessions`);
  await expect(page.locator(".sl [data-key]").first()).toContainText("typed-42");
});

test("a doc an agent writes opens beside its session, and what is typed in it is kept", async ({
  page,
}) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  const plan = "printf '# Passkey plan\\n\\nWhy we do it.\\n\\n- [ ] First step\\n'";
  await start(page, `run ${plan} | devbox doc new "Passkey plan"\nsay Written`);
  await expect(page.getByText("Written", { exact: true })).toBeVisible();
  await page.goto(`${DEV}/artifacts`);
  await page.getByRole("button", { name: "Passkey plan", exact: true }).click();
  const part = page.locator("[data-doc] [data-b]", { hasText: "Why we do it." });
  await expect(part).toBeVisible();
  await page.locator("[data-doc] input[type=checkbox], [data-doc] [role=checkbox]").first().click();
  if (!phone(page)) {
    await part.click();
    await page.keyboard.type(" It is simple.");
    await page.keyboard.press("Escape");
    await expect(page.locator("[data-doc]")).toContainText("Why we do it. It is simple.");
  }
  await page.reload();
  await expect(page.locator("[data-doc]")).toContainText("Passkey plan");
  if (!phone(page)) await expect(page.locator("[data-doc]")).toContainText("It is simple.");
  await expect(page.locator("[data-doc] .ok")).toHaveCount(1);
  expect(said).toEqual([]);
});

test("a schedule is made, and what is changed on one page is on the other", async ({
  page,
  context,
}) => {
  test.skip(phone(page), "one layout is enough");
  await signedIn(page);
  const other = await context.newPage();
  await other.goto(`${DEV}/scheduled`);
  await page.goto(`${DEV}/scheduled`);
  await page.getByRole("button", { name: "New schedule" }).click();
  await page.locator("[role=dialog] textarea").fill("say Good morning");
  await page.locator("[role=dialog] .btn.p").click();
  await expect(page.getByText("say Good morning").first()).toBeVisible();
  await expect(other.getByText("say Good morning").first()).toBeVisible();
});

test("devbox is put to sleep and woken, and what was read last stays without it", async ({
  page,
}) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  await start(page, "say Before the night");
  await expect(page.getByText("Before the night", { exact: true })).toBeVisible();
  await page.goto(`${DEV}/devbox`);
  // Nothing is at work, so it is not asked twice.
  await page.getByRole("button", { name: "Put to sleep" }).click();
  await expect(page.getByRole("button", { name: "Power up" })).toBeVisible({ timeout: 20_000 });
  await page.goto(`${DEV}/sessions`);
  await expect(page.locator(".sl [data-key]").first()).toContainText("Before the night");
  expect(said).toEqual([]);
});

test("the app opens without a line, once it was open", async ({ page, context, browserName }) => {
  test.skip(browserName !== "chromium", "Playwright's WebKit takes no line away from a worker");
  await signedIn(page);
  await page.goto(DEV);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Nothing needs you");
  await page.evaluate(() => navigator.serviceWorker.ready);
  await expect
    .poll(() => page.evaluate(async () => (await (await caches.open("app")).keys()).length))
    .toBeGreaterThan(5);
  await context.setOffline(true);
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Nothing needs you");
  await expect(page.getByText(/offline/i).first()).toBeVisible();
  await context.setOffline(false);
  await expect(page.getByText(/offline/i)).toHaveCount(0, { timeout: 15_000 });
});

test("the first passkey is made from the server's link", async ({ page, browserName }) => {
  test.skip(browserName !== "chromium", "only Chromium has a stand-in for the system's passkeys");
  const said = quiet(page);
  await devrex(page.request, false);
  const there = await link(page.request);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("WebAuthn.enable");
  await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  });
  const at = "https://dev.example.com";
  await page.goto(at + there);
  await page.getByRole("button", { name: "Create a passkey" }).click();
  await expect(page.getByRole("heading", { name: "Set a PIN" })).toBeVisible();
  await page.keyboard.type("123456");
  await page.getByRole("button", { name: "Set the PIN" }).click();
  await expect(page.getByRole("heading", { name: "Pair your iPhone" })).toBeVisible();
  await expect(page.getByRole("img", { name: "A code for your iPhone's camera" })).toBeVisible();
  await page.getByRole("button", { name: "Later" }).click();
  await page.getByRole("button", { name: "Power up" }).click();
  await expect(page.getByRole("heading", { name: "Nothing needs you" })).toBeVisible({
    timeout: 30_000,
  });
  // Signed out, the passkey opens it again.
  await page.goto(`${at}/settings/devices`);
  await page.getByRole("button", { name: "Sign out" }).click();
  await page.getByRole("button", { name: "Sign out" }).last().click();
  await page.getByRole("button", { name: /passkey/ }).click();
  await expect(page.getByRole("heading", { name: "Nothing needs you" })).toBeVisible();
  expect(said).toEqual([]);
});

test("a closed session says what is lost, is found in History, and goes on from there", async ({
  page,
}) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  await start(page, "write notes.md quokka\nsay It is written");
  await expect(page.getByText("It is written", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Session details" }).click();
  await page
    .getByRole("button", { name: /^Close/ })
    .last()
    .click();
  await expect(page.getByText("1 changed file is lost")).toBeVisible();
  await page.getByRole("button", { name: "Close and lose them" }).click();
  await expect(page).toHaveURL(/\/sessions$/);
  await page.goto(`${DEV}/history`);
  await page.getByPlaceholder("Search prompts and transcripts").fill("quokka");
  await expect(page.getByRole("button", { name: "Resume" })).toHaveCount(1);
  await page.getByPlaceholder("Search prompts and transcripts").fill("nothing like it");
  await expect(page.getByRole("button", { name: "Resume" })).toHaveCount(0);
  await page.getByPlaceholder("Search prompts and transcripts").fill("");
  await page.getByRole("button", { name: "Resume" }).first().click();
  await expect(page.getByText("It is written", { exact: true })).toBeVisible();
  expect(said).toEqual([]);
});

test("the keyboard goes anywhere, at once", async ({ page }) => {
  test.skip(phone(page), "a phone has no keyboard to open it with");
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  await start(page, "say Here");
  await page.goto(`${DEV}/settings`);
  await page.getByRole("heading", { level: 1 }).waitFor();
  await page.keyboard.press("ControlOrMeta+k");
  const box = page.getByPlaceholder("Search or jump to");
  await expect(box).toBeFocused();
  await box.fill("hist");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/history$/);
  expect(said).toEqual([]);
});

test("a PIN opens it where a passkey does not", async ({ page }) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(`${DEV}/settings/devices`);
  await page
    .locator(".row, .rw, li, div")
    .filter({ hasText: /^PIN/ })
    .getByRole("button", { name: /^(Set|Change)$/ })
    .last()
    .click();
  await page.keyboard.type("482915");
  await page.getByRole("button", { name: /(Set|Change) it/ }).click();
  await expect(page.getByText("The new PIN works now")).toBeVisible();
  await page.getByRole("button", { name: "Sign out" }).first().click();
  await page.getByRole("button", { name: "Sign out" }).last().click();
  await page.getByRole("button", { name: "Use a PIN" }).click();
  await page.getByLabel("Six digits").fill("111111");
  await expect(page.getByText("That is not the PIN.")).toBeVisible();
  await page.getByLabel("Six digits").fill("482915");
  await expect(page.getByLabel("Six digits")).toHaveCount(0, { timeout: 15_000 });
  await expect(page.getByRole("heading", { level: 1 }).first()).toBeVisible();
  expect(said).toEqual([]);
});

test("a phone's keyboard covers nothing that is pressed", async ({ page }) => {
  test.skip(!phone(page), "a computer's keyboard is not on its screen");
  const said = quiet(page);
  // No browser here has the keyboard itself: this is what one tells a page when it comes up.
  await page.addInitScript(() => {
    const seen = Object.assign(new EventTarget(), { height: innerHeight, offsetTop: 0, scale: 1 });
    Object.defineProperty(window, "visualViewport", { value: seen });
    Object.assign(window, {
      keyboard: (height: number, offsetTop = 0) => {
        Object.assign(seen, { height, offsetTop });
        seen.dispatchEvent(new Event("resize"));
      },
    });
  });
  const seen = async (height: number, above = 0): Promise<void> => {
    await page.evaluate(
      ([h, a]) => {
        (window as unknown as { keyboard: (h?: number, a?: number) => void }).keyboard(h, a);
      },
      [height, above],
    );
  };
  const inside = async (name: RegExp | string, height: number, above = 0): Promise<void> => {
    await expect(async () => {
      const box = await page.getByRole("button", { name }).last().boundingBox();
      expect(box?.y ?? 0).toBeGreaterThanOrEqual(above);
      expect((box?.y ?? 0) + (box?.height ?? 9999)).toBeLessThanOrEqual(above + height);
    }).toPass({ timeout: 5000 });
  };
  await signedIn(page);
  await page.goto(`${DEV}/settings/devices`);
  await page
    .getByRole("button", { name: /^(Set|Change)$/ })
    .last()
    .click();
  await seen(384);
  await inside(/(Set|Change) it/, 384);
  // Pressed too early, it goes to the digits, which opens a keyboard that is not there.
  await page.getByLabel("Six digits").blur();
  await page.getByRole("button", { name: /(Set|Change) it/ }).click();
  await expect(page.getByLabel("Six digits")).toBeFocused();
  await page.getByLabel("Six digits").fill("482915");
  await page.getByRole("button", { name: /(Set|Change) it/ }).click();
  await expect(page.getByText("The new PIN works now")).toBeVisible();
  await seen(page.viewportSize()?.height ?? 0);
  await page.goto(`${DEV}/sessions`);
  await page.getByRole("button", { name: "New session" }).last().click();
  // Some browsers move the page up by a part as well.
  await seen(384, 60);
  await inside("Start", 384, 60);
  await page.goto(`${DEV}/settings/devices`);
  await page.getByRole("button", { name: "Sign out" }).first().click();
  await page.getByRole("button", { name: "Sign out" }).last().click();
  await page.getByRole("button", { name: "Use a PIN" }).click();
  await seen(384);
  await inside("Back", 384);
  expect(said).toEqual([]);
});

test("the pictures an agent took are looked at, commented on and sent back", async ({ page }) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  // What `qa shots` leaves, before and after a change: a picture and the report that says of what.
  const shot = (grey: string): string =>
    "import zlib,struct,json;c=lambda k,d:struct.pack('>I',len(d))+k+d+struct.pack('>I',zlib.crc32(k+d));" +
    `open('/tmp/shot-${grey}.png','wb').write(b'\\x89PNG\\r\\n\\x1a\\n'+c(b'IHDR',struct.pack('>IIBBBBB',390,844,8,0,0,0,0))+c(b'IDAT',zlib.compress((b'\\0'+bytes([${grey}])*390)*844))+c(b'IEND',b''));` +
    `json.dump([dict(url='http://localhost:3000/library',screen='phone',scheme='dark',engine='webkit',shot='/tmp/shot-${grey}.png')],open('/tmp/shots.json','w'))`;
  const took = (grey: string): string =>
    `run python3 -c "${shot(grey)}" && devbox show --sweep /tmp/shots.json`;
  await start(page, `${took("40")}\n${took("200")}\nsay Look`);
  await expect(page.getByText("Look", { exact: true })).toBeVisible();
  await page.goto(`${page.url()}/screens`);
  const picture = page.getByRole("button", { name: /library, phone/i });
  await expect(picture).toBeVisible(); // of a page by night, which is what it opens on
  await picture.click();
  await expect(page.getByLabel("Before and after")).toBeVisible();
  if (!phone(page)) await page.getByRole("button", { name: "After", exact: true }).click();
  await page.locator(".ba").click({ position: { x: 60, y: 90 } });
  await page.getByLabel("Comment", { exact: true }).fill("say Lighter it is");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  const pin = await page.locator(".cpin").boundingBox();
  const all = await page.locator(".ba").boundingBox();
  expect(Math.abs((pin?.y ?? 0) - (all?.y ?? 0) - 90)).toBeLessThan(40);
  await page.getByRole("button", { name: /^Send/ }).click();
  await page.goto(page.url().replace(/\/screens.*/, ""));
  await expect(page.getByText("Lighter it is", { exact: true })).toBeVisible();
  expect(said).toEqual([]);
});
