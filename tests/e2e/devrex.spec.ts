import { expect, test } from "@playwright/test";
import type { Locator, Page } from "@playwright/test";
import { DEV, devrex, link, set } from "./stack.ts";

// The app against the real gateway and the real devrexd, with agents that do what they are told
// (tests/fakes/model says how a message is a script). How it looks is the demo's to show.

/** What went wrong in the page: nothing may. */
function quiet(page: Page): string[] {
  const said: string[] = [];
  page.on("pageerror", (e) => said.push(`error: ${e.message}`));
  return said;
}

const size = (page: Page): number => page.viewportSize()?.height ?? 0;
const phone = (page: Page): boolean => (page.viewportSize()?.width ?? 0) < 900;
/** What tests/fakes/owner chose. */
const PASSCODE = "246810";

/** Types a passcode on the keys that are on the page. */
async function keys(page: Page, code: string): Promise<void> {
  const pad = page.locator(".keypad").last();
  for (const digit of code) await pad.getByRole("button", { name: digit, exact: true }).click();
}

async function signedIn(page: Page, awake = true, warn?: string): Promise<void> {
  // How it opens is seen in the demo.
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  const value = await devrex(page.request, awake, warn);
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
  await expect(page.locator(".say", { hasText: "First" })).toBeVisible();
  const box = page.getByPlaceholder("Message Claude Code");
  await box.fill("run echo one-$((1+1))\nsay Second");
  await page.getByRole("button", { name: "Send" }).click();
  await expect(page.locator(".say", { hasText: "Second" })).toBeVisible();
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

test("an artifact an agent writes opens beside its session, and what is typed in it is kept", async ({
  page,
}) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  const plan = "printf '# Passkey plan\\n\\nWhy we do it.\\n\\n- [ ] First step\\n'";
  await start(page, `run ${plan} | devbox artifact new "Passkey plan"\nsay Written`);
  await expect(page.locator(".say", { hasText: "Written" })).toBeVisible();
  await page.goto(`${DEV}/artifacts`);
  await page.getByRole("button", { name: "Passkey plan", exact: true }).click();
  const part = page.locator("[data-artifact] [data-b]", { hasText: "Why we do it." });
  await expect(part).toBeVisible();
  await page
    .locator("[data-artifact] input[type=checkbox], [data-artifact] [role=checkbox]")
    .first()
    .click();
  if (!phone(page)) {
    await part.click();
    await page.keyboard.type(" It is simple.");
    await page.keyboard.press("Escape");
    await expect(page.locator("[data-artifact]")).toContainText("Why we do it. It is simple.");
  }
  await page.reload();
  await expect(page.locator("[data-artifact]")).toContainText("Passkey plan");
  if (!phone(page)) await expect(page.locator("[data-artifact]")).toContainText("It is simple.");
  await expect(page.locator("[data-artifact] .ok")).toHaveCount(1);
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
  await expect(page.locator(".say", { hasText: "Before the night" })).toBeVisible();
  await page.goto(`${DEV}/devbox`);
  // Nothing is at work, so it is not asked twice.
  await page.getByRole("button", { name: "Put to sleep" }).click();
  await expect(page.getByRole("button", { name: "Power up" })).toBeVisible({ timeout: 20_000 });
  await page.goto(`${DEV}/sessions`);
  await expect(page.locator(".sl [data-key]").first()).toContainText("Before the night");
  expect(said).toEqual([]);
});

test("a phone that never saw devbox awake says that it sleeps, and shows all of it after Power up", async ({
  page,
}) => {
  test.skip(!phone(page), "a computer has the sleeping devbox over the whole page");
  const said = quiet(page);
  await signedIn(page, false);
  for (const at of ["/sessions", "/devbox", "/"]) {
    await page.goto(DEV + at);
    await expect(page.getByRole("heading", { name: "devbox is asleep" })).toBeVisible();
    await expect(page.getByText("This did not arrive")).toHaveCount(0);
  }
  await page.locator(".pg").getByRole("button", { name: "Power up" }).click();
  await expect(page.getByRole("heading", { name: "Nothing needs you" })).toBeVisible({
    timeout: 30_000,
  });
  expect(said).toEqual([]);
});

test("coming by the notification of a sleep keeps devbox awake, and nothing else that opens the page does", async ({
  page,
  request,
}) => {
  await signedIn(page, true, "30s");
  await set(request, { idle: "31s" });
  const announced = async (): Promise<number> => {
    const { sleeps } = (await (await page.request.get(`${DEV}/api/v1/power`)).json()) as {
      sleeps?: number;
    };
    return sleeps ?? 0;
  };
  await expect.poll(announced, { timeout: 20_000 }).toBeGreaterThan(0);
  const sleeps = await announced();
  const said = page.getByText("Awake for 5 more minutes");
  await page.goto(`${DEV}/devbox`);
  await expect(page.locator(".zwarn")).toBeVisible();
  await page.goto(`${DEV}/devbox?sleeps=${String(sleeps - 60_000)}`);
  await expect(page.locator(".zwarn")).toBeVisible();
  await expect(said, "one of another sleep").toHaveCount(0);
  expect(await announced()).toBe(sleeps);
  await page.goto(`${DEV}/devbox?sleeps=${String(sleeps)}`);
  await expect(said).toBeVisible();
  await expect(page, "a reload is only a look").toHaveURL(`${DEV}/devbox`);
  await expect(page.locator(".zwarn")).toHaveCount(0);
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
  await expect(page.locator(".app.off")).toBeVisible();
  // What needs the server is gray, and says nothing that would be sent later.
  await expect(page.getByRole("button", { name: "New session" }).first()).toHaveCSS(
    "pointer-events",
    "none",
  );
  await context.setOffline(false);
  await expect(page.getByText("Back online.")).toBeVisible({ timeout: 15_000 });
  await expect(page.locator(".app.off")).toHaveCount(0);
});

test("the first passcode is chosen through the server's link, a passkey is offered once, and both open it", async ({
  page,
  browserName,
}) => {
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
  await expect(page.getByRole("heading", { name: "Choose a passcode" })).toBeVisible();
  await page.getByRole("button", { name: "Longer" }).click();
  const key = page.getByRole("button", { name: "5", exact: true });
  await page
    .locator(".ask9")
    .evaluate((e) => Promise.all(e.getAnimations().map((a) => a.finished)));
  const first = await key.boundingBox();
  await page.keyboard.type("4829150");
  await expect(page.getByRole("heading", { name: "Once more" })).toBeVisible();
  // The keys do not move under the finger that goes on.
  await expect.poll(async () => (await key.boundingBox())?.y).toBeCloseTo(first?.y ?? 0, 0);
  await page.keyboard.type("4829151");
  await expect(page.getByText("Those were two different ones.")).toBeVisible();
  await page.keyboard.type("4829150");
  await expect(page.getByRole("heading", { name: "Once more" })).toBeVisible();
  await page.keyboard.type("4829150");
  await page.getByRole("button", { name: "Add a passkey" }).click();
  await expect(page.getByRole("heading", { name: "Pair your iPhone" })).toBeVisible();
  await expect(page.getByRole("img", { name: "A code for your iPhone's camera" })).toBeVisible();
  await page.getByRole("button", { name: "Later" }).click();
  await page.getByRole("button", { name: "Power up" }).click();
  const calm = page.getByRole("heading", { name: "Nothing needs you" });
  await expect(calm).toBeVisible({ timeout: 30_000 });
  const out = async (): Promise<void> => {
    await page.goto(`${at}/settings/devices`);
    await page.getByRole("button", { name: "Sign out here" }).click();
    await page.getByRole("button", { name: "Sign out", exact: true }).last().click();
    await expect(page.locator(".keypad")).toBeVisible();
  };
  await out();
  await page.getByRole("button", { name: "Use a passkey" }).click();
  await expect(page.locator(".keypad")).toHaveCount(0);
  await out();
  // It knows how many digits there are: the last one sends them.
  await page.keyboard.type("4829150");
  await expect(page.locator(".keypad")).toHaveCount(0);
  expect(said).toEqual([]);
});

test("a closed session says what is lost, is found in History, and goes on from there", async ({
  page,
}) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  await start(page, "write notes.md quokka\nsay It is written");
  await expect(page.locator(".say", { hasText: /^It is written$/ })).toBeVisible();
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
  await expect(page.locator(".say", { hasText: /^It is written$/ })).toBeVisible();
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

test("the passcode is changed with the one there is, and opens it; wrong ones wait", async ({
  page,
}) => {
  test.slow(); // each key is pressed as a finger does
  const said = quiet(page);
  await signedIn(page);
  await page.goto(`${DEV}/settings/passcode`);
  await page.getByRole("button", { name: /^Change it/ }).click();
  await keys(page, "111111");
  await expect(page.getByText("Not that one.")).toBeVisible();
  await keys(page, PASSCODE);
  await expect(page.getByRole("heading", { name: "Choose a passcode" })).toBeVisible();
  await keys(page, "482915");
  await expect(page.getByRole("heading", { name: "Once more" })).toBeVisible();
  await keys(page, "482915");
  await expect(page.getByText("The new passcode works now")).toBeVisible();
  await page.goto(`${DEV}/settings/devices`);
  await page.getByRole("button", { name: "Sign out here" }).click();
  await page.getByRole("button", { name: "Sign out", exact: true }).last().click();
  for (let i = 0; i < 4; i++) {
    await keys(page, PASSCODE);
    await expect(page.getByText("Not that one.")).toBeVisible();
    await expect(page.locator(".dots9 .on")).toHaveCount(0);
  }
  await keys(page, "482915");
  await expect(page.locator(".keypad")).toHaveCount(0, { timeout: 15_000 });
  await expect(page.getByRole("heading", { level: 1 }).first()).toBeVisible();
  expect(said).toEqual([]);
});

test("after five wrong passcodes none is looked at for half a minute, also in a new page", async ({
  page,
}) => {
  test.slow();
  await devrex(page.request, false);
  // Somebody has been here: there is a passcode, and nobody is in.
  await page.goto(DEV);
  for (let i = 0; i < 5; i++) {
    await keys(page, "111111");
    await expect(page.locator(".dots9 .on")).toHaveCount(0);
  }
  await expect(page.getByText(/Again in 0:[23]\d/)).toBeVisible();
  await page.reload();
  await expect(page.getByText(/Again in 0:[12]\d/)).toBeVisible();
  await expect(
    page.locator(".keypad").getByRole("button", { name: "1", exact: true }),
  ).toBeDisabled();
});

test("the lock asks for the passcode, and opens with no line to the server", async ({
  page,
  context,
}) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(`${DEV}/settings`);
  await page.getByRole("switch", { name: "Lock" }).click();
  await keys(page, PASSCODE);
  await expect(page.getByText("The lock is on")).toBeVisible();
  // Six minutes later.
  await page.evaluate(() => {
    const had = JSON.parse(localStorage.getItem("devrex-lock") ?? "{}") as { left: number };
    localStorage.setItem("devrex-lock", JSON.stringify({ ...had, left: Date.now() - 6 * 60_000 }));
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect(page.locator(".keypad")).toBeVisible();
  await expect(page.getByRole("switch")).toHaveCount(0);
  await context.setOffline(true);
  await keys(page, "111111");
  await expect(page.getByText("Not that one.")).toBeVisible();
  await keys(page, PASSCODE);
  await expect(page.getByRole("switch", { name: "Lock" })).toBeVisible({ timeout: 15_000 });
  await context.setOffline(false);
  expect(said).toEqual([]);
});

test("a token opens the API until it is stopped, and is shown once", async ({ page }) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(`${DEV}/settings/tokens`);
  await page.getByLabel("What is the new one for?").fill("A script");
  await page.getByRole("button", { name: "Make a token" }).click();
  const shown = page.getByRole("button", { name: "Copy the token" });
  const token = ((await shown.textContent()) ?? "").trim();
  expect(token).toMatch(/^dr_[\w-]{30,}$/);
  const ask = async (): Promise<number> => {
    // Without the page's cookie.
    const r = await fetch(`${DEV}/api/v1/sessions`, {
      headers: { Authorization: `Bearer ${token}` },
    });
    return r.status;
  };
  process.env.NODE_TLS_REJECT_UNAUTHORIZED = "0"; // the harness's certificate is its own
  expect(await ask()).toBe(200);
  await page.reload();
  await expect(page.getByText("A script", { exact: true })).toBeVisible();
  await expect(page.getByText(token)).toHaveCount(0);
  await page.getByRole("button", { name: "Stop it" }).click();
  await page.getByRole("button", { name: "Stop it" }).last().click();
  await expect(page.getByText("A script", { exact: true })).toHaveCount(0);
  expect(await ask()).toBe(401);
  expect(said).toEqual([]);
});

test("a setting that is changed on one device is on the other at once", async ({
  page,
  context,
}) => {
  test.skip(phone(page), "one layout is enough");
  await signedIn(page);
  const other = await context.newPage();
  await other.goto(`${DEV}/settings/notifications`);
  await page.goto(`${DEV}/settings/notifications`);
  const system = (p: Page, how: string): Locator =>
    p.locator(".srow", { hasText: "usage limits" }).getByRole("button", { name: how });
  await expect(system(other, "At once")).toHaveAttribute("aria-pressed", "true");
  await system(page, "Batched").click();
  await expect(system(other, "Batched")).toHaveAttribute("aria-pressed", "true");
  await system(page, "At once").click();
  await expect(system(other, "At once")).toHaveAttribute("aria-pressed", "true");
});

test("an address that leads nowhere says so, and to where there is something", async ({ page }) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(`${DEV}/nowhere`);
  await expect(page.getByRole("heading", { name: "No such page" })).toBeVisible();
  await page.getByRole("button", { name: "To the first page" }).click();
  await expect(page.getByRole("heading", { name: "Nothing needs you" })).toBeVisible();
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
  await page.goto(`${DEV}/settings/tokens`);
  await page.getByLabel("What is the new one for?").focus();
  await seen(384);
  await inside("Make a token", 384);
  await seen(size(page));
  await page.goto(`${DEV}/sessions`);
  await page.getByRole("button", { name: "New session" }).last().click();
  // Some browsers move the page up by a part as well.
  await seen(434, 60);
  await inside("Start", 434, 60);
  // An iPhone's bar of arrows lies above its keyboard, and after a moment is said to be seen through.
  await seen(388, 60);
  await inside("Start", 388, 60);
  await seen(456, 60);
  await page.waitForTimeout(300);
  await inside("Start", 388, 60);
  await seen(size(page));
  await page.keyboard.press("Escape");
  await start(page, "say Here");
  await page.getByPlaceholder("Message Claude Code").focus();
  await seen(384);
  await inside("Send", 384);
  await seen(size(page));
  await page.getByRole("button", { name: "Terminal", exact: true }).click();
  await page.locator(".xterm-screen").click();
  for (const height of [384, 340]) {
    await seen(height);
    // Its keys stand on the keyboard, and nothing of the terminal has gone up with what is typed into.
    await expect
      .poll(async () => {
        const box = await page.getByRole("button", { name: "esc" }).boundingBox();
        return height - (box?.y ?? 0) - (box?.height ?? 0);
      })
      .toBe(8);
    expect(await page.locator(".term").evaluate((e) => e.scrollTop)).toBe(0);
  }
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
  await expect(page.locator(".say", { hasText: "Look" })).toBeVisible();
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
  // Send comes where Add was: a second press there counts once the first is over (once.ts).
  await page.waitForTimeout(400);
  await page.getByRole("button", { name: /^Send/ }).click();
  await page.goto(page.url().replace(/\/screens.*/, ""));
  await expect(page.getByText("Lighter it is", { exact: true })).toBeVisible();
  expect(said).toEqual([]);
});

test("one long word stays in its place, wherever an agent or a paste puts it", async ({ page }) => {
  const said = quiet(page);
  await signedIn(page);
  await page.goto(DEV);
  const word = "a/path/without/one/space/".repeat(8);
  const inside = async (what: string): Promise<void> => {
    // Once the page stands: on its way in it is beside the screen.
    await expect
      .poll(
        () =>
          page.evaluate(() =>
            [
              ...document.querySelectorAll<HTMLElement>(
                ".view:not([inert]) :is(.pg, .msgs, .need, .ask, .hd, .nb)",
              ),
            ]
              .filter(
                (e) =>
                  // (WebKit counts what a button's label leaves out.)
                  (e.scrollWidth > e.clientWidth + 1 && !e.matches(".nb")) ||
                  e.getBoundingClientRect().right > innerWidth,
              )
              .map((e) => e.className),
          ),
        what,
      )
      .toEqual([]);
  };
  await start(page, `ask ${word}? | ${word} | No`);
  await expect(page.locator(".ask")).toBeVisible();
  await inside("the session");
  await page.goto(`${page.url()}/changes`);
  await expect(page.getByText("Nothing is changed yet")).toBeVisible();
  await inside("its changes, with the way back named after it");
  await page.goto(DEV);
  await expect(page.locator(".need.lead")).toBeVisible();
  await inside("Home");
  await expect(page.getByRole("heading", { name: "Running" }), "nothing runs").toHaveCount(0);
  expect(said).toEqual([]);
});

test("what is pressed twice before it is answered is done once", async ({ page }) => {
  await signedIn(page);
  await page.goto(`${DEV}/artifacts`);
  const button = page.getByRole("button", { name: "New artifact" }).first();
  await expect(button).toBeVisible();
  await button.evaluate((e: HTMLElement) => {
    e.click();
    e.click();
  });
  await expect(page).toHaveURL(/artifacts\/untitled/);
  const { list } = (await (await page.request.get(`${DEV}/api/v1/artifacts`)).json()) as {
    list: unknown[];
  };
  expect(list).toHaveLength(1);

  // It is a name and a line to write in.
  await page.locator(".artifact .bk").nth(1).click();
  await page.keyboard.type("Something to keep");
  await page.getByRole("heading", { name: "Untitled" }).or(page.locator(".bk.h1")).first().click();
  await expect(page.locator(".artifact .tx", { hasText: "Something to keep" })).toBeVisible();
  await page.reload();
  await expect(page.locator(".artifact .tx", { hasText: "Something to keep" })).toBeVisible();
});
