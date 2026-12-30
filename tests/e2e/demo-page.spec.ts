// The demo is the live app: nothing of the page is another for it, and its own things lie over the
// page and go into one dot in the margin. What its journeys do: demo.spec.ts and journeys.spec.ts.
import { expect, test } from "@playwright/test";
import type { Locator, Page } from "@playwright/test";
import { underDot } from "./player.ts";
import type { Player } from "./player.ts";
import { DEV } from "./stack.ts";

const SETTINGS = ["", "/notifications", "/passcode", "/devices", "/tokens", "/agents"].concat([
  "/connections",
  "/repositories",
  "/devbox",
  "/keys",
  "/about",
]);
const PAGES = [
  "",
  "/sessions",
  "/sessions/list",
  "/sessions/gateway",
  "/sessions/passkey",
  "/sessions/saved",
  "/sessions/saved/changes",
  "/sessions/saved/screens",
  "/sessions/shots",
  "/artifacts",
  "/artifacts/gone",
  "/scheduled",
  "/devbox",
  "/history",
  "/nowhere",
  ...SETTINGS.map((p) => `/settings${p}`),
];

const phone = (page: Page): boolean => (page.viewportSize()?.width ?? 0) < 900;
const dot = (page: Page): Locator => page.locator(".demo-dot");
const sign = (page: Page): Locator => page.getByRole("region", { name: "The demo" });
const list = (page: Page): Locator => page.getByRole("region", { name: "Journeys" });
const bar = (page: Page): Locator => page.getByRole("region", { name: "The journey", exact: true });

/** As the app is from the Home Screen of an iPhone: the whole screen, under the clock. */
async function homeScreen(page: Page): Promise<void> {
  await page.setViewportSize({ width: 402, height: 874 });
  await page.addInitScript(() => {
    const real = window.matchMedia.bind(window);
    window.matchMedia = (q) => real(q.replace("(display-mode: standalone)", "(min-width: 1px)"));
  });
  // The styles ask by themselves, and there is no clock here to stand under.
  await page.route(/\.css$/, async (route) => {
    const r = await route.fetch();
    const css = (await r.text())
      .replaceAll(/\(display-mode:\s*standalone\)/g, "(min-width:1px)")
      .replaceAll(/env\(safe-area-inset-top(,\s*0px)?\)/g, "62px")
      .replaceAll(/env\(safe-area-inset-bottom(,\s*0px)?\)/g, "34px");
    await route.fulfill({ response: r, body: css });
  });
}

async function away(page: Page): Promise<void> {
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
    sessionStorage.setItem("devrex-demo-away", "true");
  });
}
async function open(page: Page, path: string): Promise<void> {
  await page.goto(`${DEV}/demo${path}`);
  await expect(page.locator("#app .main, #app .out").first()).toBeVisible();
  await page.waitForTimeout(700);
}

for (const as of ["in the browser", "from the Home Screen"] as const)
  test(`every page is the live one to the pixel, and nothing is under the dot, ${as}`, async ({
    page,
    browserName,
  }) => {
    test.skip(as === "from the Home Screen" && browserName !== "webkit", "only a phone has one");
    test.setTimeout(240_000);
    if (as === "from the Home Screen") await homeScreen(page);
    await page.emulateMedia({ reducedMotion: "reduce" });
    await away(page);
    const under: Record<string, unknown> = {};
    for (const path of PAGES) {
      await open(page, path);
      const moved = await page.evaluate(() => {
        const layer = document.querySelector<HTMLElement>(".demo-layer");
        if (layer === null) throw new Error("there is nothing of the demo's");
        const all = [...document.querySelectorAll("html, body, #app *")];
        const look = (): string[] =>
          all.map((e) => {
            const r = e.getBoundingClientRect();
            const s = getComputedStyle(e);
            const own = [r.x, r.y, r.width, r.height, s.fontSize, s.padding, s.margin, s.display];
            return `${e.tagName}.${e.getAttribute("class") ?? ""} ${own.join(" ")}`;
          });
        const before = look();
        layer.remove();
        const after = look();
        document.body.append(layer);
        return before.filter((b, i) => b !== after[i]);
      });
      expect(moved, `${path} is another in the demo`).toEqual([]);
      const covered = await page.evaluate(underDot);
      if (covered.length > 0) under[path] = covered;
    }
    expect(under, "under the dot").toEqual({});
  });

test("the sign grows out of the dot, folds at the first touch, which counts, and stays folded", async ({
  page,
}) => {
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  await page.goto(`${DEV}/demo`);
  await expect(sign(page)).toBeVisible();
  await page.waitForTimeout(400);
  const { width = 0, height = 0 } = page.viewportSize() ?? {};
  const pill = await sign(page).boundingBox();
  expect(pill?.height).toBe(44);
  expect(width - (pill?.x ?? 0) - (pill?.width ?? 0)).toBeCloseTo(8, 0);
  expect((pill?.y ?? 0) + 22).toBeCloseTo(height * 0.42, 0);
  await page.locator(phone(page) ? '.tab[data-p="/sessions"]' : '.nav[href="/sessions"]').click();
  await expect(page, "the touch was the page's").toHaveURL(`${DEV}/demo/sessions`);
  await expect(sign(page)).toBeHidden();
  const seen = await dot(page).locator("span").boundingBox();
  const wide = phone(page) ? 14 : 20;
  expect([seen?.width, seen?.height]).toEqual([wide, wide]);
  expect(width - (seen?.x ?? 0) - wide).toBeCloseTo(2, 0);
  expect((seen?.y ?? 0) + wide / 2).toBeCloseTo(height * 0.42, 0);
  const room = await dot(page).boundingBox();
  expect([room?.width, room?.height]).toEqual([phone(page) ? 18 : 24, 72]);
  await page.goto(`${DEV}/demo/settings`);
  await expect(dot(page)).toHaveAttribute("data-there");
  await page.waitForTimeout(500);
  await expect(sign(page), "on the next page too").toBeHidden();
  await dot(page).click();
  await expect(sign(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(sign(page)).toBeHidden();
  await dot(page).click();
  await sign(page).getByRole("button", { name: "Collapse" }).click();
  await expect(sign(page)).toBeHidden();
  await page.locator(".srow", { hasText: "Demo mode" }).getByRole("button").click();
  await expect(sign(page), "its row in Settings opens the sign").toBeVisible();
  await expect(page).toHaveURL(`${DEV}/demo/settings`);
  await sign(page).getByRole("button", { name: "Journeys" }).click();
  await expect(list(page)).toBeVisible();
  await list(page).getByRole("button", { name: "Close", exact: true }).click();
  await expect(list(page)).toHaveCount(0);
  await expect(dot(page)).toHaveAttribute("data-there");
});

test("a typed letter folds it as well, and is typed", async ({ page }) => {
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  await page.goto(`${DEV}/demo/sessions/list`);
  await expect(sign(page)).toBeVisible();
  const field = page.getByLabel("Message Claude Code");
  await field.focus();
  await expect(sign(page)).toBeVisible();
  await page.keyboard.type("hm");
  await expect(field).toHaveValue("hm");
  await expect(sign(page)).toBeHidden();
});

test("where the passcode is asked for, the sign says it until it was typed", async ({ page }) => {
  await away(page);
  await open(page, "/settings");
  await page.getByRole("switch", { name: "Lock" }).click();
  await expect(sign(page)).toContainText("Code 246810");
  await expect
    .poll(async () => (await sign(page).boundingBox())?.y, "at the head of the screen")
    .toBeLessThan(60);
  for (const [i, k] of ["2", "4", "6", "8", "1", "0"].entries()) {
    await expect(sign(page), `after ${String(i)}`).toBeVisible();
    await page.keyboard.press(k);
  }
  await expect(sign(page)).toBeHidden();
  await expect(dot(page)).toHaveAttribute("data-there");
});

test("the bar of a journey folds into the same dot, and stays so", async ({ page }) => {
  await away(page);
  await open(page, "");
  const place = await dot(page).locator("span").boundingBox();
  const begin = async (journey: number): Promise<void> => {
    await page.evaluate((j) => {
      (window as unknown as Player).journeys.start(j);
    }, journey);
    await expect(bar(page)).toBeAttached();
  };
  await begin(1);
  await bar(page).getByRole("button", { name: "Collapse" }).click();
  await expect
    .poll(async () => {
      const b = await bar(page).locator("rect").boundingBox();
      return [b?.x, b?.y, b?.width].map((n) => Math.round(n ?? 0));
    })
    .toEqual([place?.x, place?.y, place?.width].map((n) => Math.round(n ?? 0)));
  await begin(2);
  await expect(bar(page).locator(".face"), "in the next one too").toBeHidden();
  await dot(page).click();
  await expect(bar(page).locator(".face")).toBeVisible();
});

for (const [has, system, chosen] of [
  ["dark by the system", "dark", "system"],
  ["dark by choice", "light", "night"],
  ["light by the system", "light", "system"],
] as const)
  test(`a page that is ${has} is so on every frame, and while a journey starts`, async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme: system });
    await page.addInitScript((look) => {
      if (look !== "system" && localStorage.getItem("devrex-look") === null)
        localStorage.setItem("devrex-look", look);
      sessionStorage.setItem("devrex-opened", "1");
      const seen: string[] = [];
      Object.assign(window, { seen });
      const each = (): void => {
        const card = document.querySelector(".demo-card[data-on]");
        for (const e of [document.documentElement, document.body, card])
          if (e !== null) seen.push(getComputedStyle(e).backgroundColor);
        for (const e of document.querySelectorAll("#app .app"))
          seen.push(e.getAttribute("data-night") === "1" ? "night" : "day");
        requestAnimationFrame(each);
      };
      requestAnimationFrame(each);
    }, chosen);
    const other = async (): Promise<string[]> => {
      const all = (): Promise<string[]> =>
        page.evaluate(() => (window as unknown as { seen: string[] }).seen);
      await expect.poll(async () => (await all()).length).toBeGreaterThan(40);
      const seen = await all();
      const night = !has.startsWith("light");
      const wrong = seen.filter((c) => {
        if (c === "night" || c === "day") return (c === "night") !== night;
        const [r = 0, g = 0, b = 0, a = 1] = (c.match(/[\d.]+/g) ?? []).map(Number);
        return a > 0 && r + g + b > 380 === night;
      });
      return [...new Set(wrong)];
    };
    await page.goto(`${DEV}/demo`);
    await expect(sign(page)).toBeVisible();
    await sign(page).getByRole("button", { name: "Journeys" }).click();
    await list(page).getByRole("button", { name: "What needs you" }).click();
    await page.waitForTimeout(4000);
    expect(await other(), "the start of a journey").toEqual([]);
    await page.goto(`${DEV}/demo/sessions`);
    await page.waitForTimeout(800);
    expect(await other(), "the load of a page").toEqual([]);
  });

test("a journey that shows night and day gives the viewer's back, and the app's stays", async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.addInitScript(() => {
    localStorage.setItem("devrex-look", "day");
  });
  await away(page);
  await open(page, "");
  const night = page.locator("#app .app").first();
  await expect(night).toHaveAttribute("data-night", "0");
  await page.evaluate(() => {
    const { journeys } = window as unknown as Player;
    journeys.start(journeys.on.journeys.findIndex((j) => j.name.includes("Settings")));
  });
  await expect(night, "it shows the night").toHaveAttribute("data-night", "1", { timeout: 20_000 });
  await bar(page).getByRole("button", { name: "Stop the journey" }).click();
  await expect(night).toHaveAttribute("data-night", "0");
  // What the viewer chooses in the demo is the tab's own.
  await page.goto(`${DEV}/demo/settings`);
  await page.getByRole("switch", { name: "Night" }).click();
  await expect(night).toHaveAttribute("data-night", "1");
  await page.reload();
  await expect(night).toHaveAttribute("data-night", "1");
  expect(await page.evaluate(() => localStorage.getItem("devrex-look"))).toBe("day");
});

test("what sends a message is whole on the narrowest phone, and no word of the bottom bar is over another", async ({
  page,
}) => {
  test.skip((page.viewportSize()?.width ?? 0) > 900, "a computer has room for all of it");
  for (const width of [320, 375, 402]) {
    await page.setViewportSize({ width, height: 700 });
    await page.goto(`${DEV}/demo/sessions`);
    const inside = async (what: string, box: string): Promise<void> => {
      await expect
        .poll(async () => {
          const [a, b] = await Promise.all([
            page.locator(what).last().boundingBox(),
            page.locator(box).last().boundingBox(),
          ]);
          return (a?.x ?? 0) + (a?.width ?? 9999) - (b?.x ?? 0) - (b?.width ?? 0);
        })
        .toBeLessThanOrEqual(0);
    };
    const words = await page.locator(".tab").evaluateAll((all) =>
      all.map((e) => {
        const r = document.createRange();
        r.selectNode(e.lastChild ?? e);
        const { left, right } = r.getBoundingClientRect();
        return [left, right];
      }),
    );
    for (const [i, [left = 0]] of words.entries())
      if (i > 0) expect(left).toBeGreaterThanOrEqual(words[i - 1]?.[1] ?? 0);
    await page.locator(".pg [data-key]").first().click();
    await inside(".comp .r > .ib", ".comp");
  }
});

test("the bottom bar stands still while its mark goes to another page", async ({ page }) => {
  test.skip((page.viewportSize()?.width ?? 0) > 900, "a computer has a sidebar");
  await page.goto(`${DEV}/demo`);
  await expect(page.locator(".tab").first()).toBeVisible();
  // On every frame of the way: where each word and each icon is, and how large.
  const seen = await page.evaluate(async () => {
    const bar = (): string =>
      [...document.querySelectorAll<HTMLElement>(".tab")]
        .map((e) => {
          const { x, y, width } = e.getBoundingClientRect();
          return [x, y, width, getComputedStyle(e).fontSize, e.querySelector("svg")?.clientWidth];
        })
        .join();
    const all = new Set([bar()]);
    for (const to of [1, 4, 2, 0]) {
      document.querySelectorAll<HTMLElement>(".tab")[to]?.click();
      const end = performance.now() + 900;
      while (performance.now() < end) {
        await new Promise(requestAnimationFrame);
        all.add(bar());
      }
    }
    return [...all];
  });
  expect(seen).toHaveLength(1);
  // The eyes that closed stay closed until the icon is there, however late a busy phone brings it.
  const open = await page.evaluate(async () => {
    const tabs = document.querySelector(".tabs");
    const goes = new Promise<void>((tell) => {
      new MutationObserver((_, watch) => {
        if (tabs?.classList.contains("shifts") !== true) return;
        watch.disconnect();
        tell();
      }).observe(tabs ?? document, { attributeFilter: ["class"] });
    });
    document.querySelectorAll<HTMLElement>(".tab")[4]?.click();
    await goes;
    const eyes = document.querySelector(".tabs .visor .eyes");
    for (const a of eyes?.getAnimations() ?? []) a.finish();
    return eyes?.getBoundingClientRect().height;
  });
  expect(open).toBe(0);
});

test("whoever goes back to a page finds it as it was: where they stood, and what they had chosen", async ({
  page,
}) => {
  await page.setViewportSize({ width: page.viewportSize()?.width ?? 402, height: 480 });
  await page.goto(`${DEV}/demo/artifacts`);
  const pg = page.locator(".view:not([inert]) .pg[data-scroll]");
  const search = page.getByLabel("Search artifacts");
  await expect(search).toBeVisible();
  await expect(page.locator('[data-key="btrfs"]')).toHaveCount(1);
  const stood = await pg.evaluate((e) => {
    e.scrollTop = 90;
    return e.scrollTop;
  });
  expect(stood).toBeGreaterThan(20);
  const open = async (): Promise<void> => {
    await page.locator('[data-key="btrfs"]').evaluate((e) => {
      (e.matches("button, a") ? e : e.querySelector("button, a"))?.dispatchEvent(
        new MouseEvent("click", { bubbles: true }),
      );
    });
    await expect(page).toHaveURL(/artifacts\/btrfs/);
    await page.goBack();
    await expect(page).toHaveURL(/artifacts$/);
  };
  await open();
  await expect.poll(() => pg.evaluate((e) => e.scrollTop)).toBe(stood);

  await search.fill("btrfs");
  await open();
  await expect(search).toHaveValue("btrfs");
});

test("a phone on its side keeps everything clear of its camera, and dims all of its screen under a sheet", async ({
  page,
}) => {
  await page.setViewportSize({ width: 874, height: 402 });
  await page.goto(`${DEV}/demo/sessions`);
  // What Safari says of an iPhone on its side; no browser here has a camera in its screen.
  await page.addStyleTag({ content: "#app { --sal: 62px !important; --sar: 62px !important }" });
  await expect(page.locator(".tab").first()).toBeVisible();
  const between = (of: string): Promise<boolean> =>
    page.locator(of).evaluateAll((l) =>
      l.every((e) => {
        const r = e.getBoundingClientRect();
        return r.width === 0 || (r.left >= 62 && r.right <= innerWidth - 62);
      }),
    );
  expect(await between(".tab, .fab, .view:not([inert]) :is(h1, .row)")).toBe(true);
  await page.locator(".fab").click();
  const sheet = page.locator(".ov.on .sheet");
  await expect(sheet).toBeVisible();
  expect(await between(".ov.on .sheet")).toBe(true);
  const dim = await page.locator(".ov.on").boundingBox();
  expect([dim?.x, dim?.width]).toEqual([0, 874]);
});

test("the first touch with a finger is the page's, with the sign open", async ({ page }) => {
  test.skip(!phone(page), "a mouse loses no click");
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  await page.goto(`${DEV}/demo`);
  // Nothing of Playwright's before it but a wait: what it puts into a page to find something keeps WebKit
  // from losing a touch.
  await page.waitForTimeout(2500);
  const at = await page.evaluate(() => {
    const r = document.querySelector('.tab[data-p="/sessions"]')?.getBoundingClientRect();
    return { x: (r?.x ?? 0) + 20, y: (r?.y ?? 0) + 20 };
  });
  await page.touchscreen.tap(at.x, at.y);
  await page.waitForTimeout(800);
  expect(page.url()).toBe(`${DEV}/demo/sessions`);
  expect(await page.evaluate(() => document.querySelector(".demo-sign[data-open]"))).toBeNull();
});
