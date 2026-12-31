// The demo is the live app with invented data, to the last pixel: the live app is given what the demo shows, and every
// page of the two is laid over the other. Only what is the demo's own, which floats over the page, is taken away first.
import { writeFileSync } from "node:fs";
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { DEV, devrex } from "./stack.ts";

interface World {
  state: () => Record<string, unknown> & {
    settings: Record<string, unknown>;
    chats: Record<string, unknown>;
  };
  read: (path: string) => Promise<unknown>;
}

const PAGES = [
  "/",
  "/sessions",
  "/sessions/list",
  "/artifacts",
  "/artifacts/passkey",
  "/history",
  "/devbox",
  "/settings",
  "/settings/notifications",
  "/settings/passcode",
  "/settings/devices",
  "/settings/tokens",
  "/settings/agents",
  "/settings/connections",
  "/settings/repositories",
];

/** What the live app asks for, answered with what the demo has. */
async function lends(demo: Page, live: Page): Promise<void> {
  const state = async (): Promise<ReturnType<World["state"]>> =>
    demo.evaluate(() => (window as unknown as { demoWorld: World }).demoWorld.state());
  const lists: Record<string, string> = {
    power: "power",
    "power/log": "log",
    sessions: "sessions",
    load: "load",
    artifacts: "artifacts",
    history: "history",
    schedules: "schedules",
  };
  await live.route("**/api/v1/**", async (route) => {
    const url = new URL(route.request().url());
    const path = url.pathname.slice("/api/v1/".length);
    if (path === "me" || path === "live" || route.request().method() !== "GET") {
      await route.continue();
      return;
    }
    const s = await state();
    const of = s.settings;
    const list = lists[path];
    const value =
      list !== undefined
        ? s[list]
        : path === "settings"
          ? of
          : path === "auth/passkeys"
            ? of.passkeys
            : path === "repos"
              ? { repos: of.repos, artifactsRepo: of.artifactsRepo }
              : ["agents", "connections", "devices", "tokens"].includes(path)
                ? of[path]
                : await demo.evaluate(
                    (at) =>
                      (window as unknown as { demoWorld: World }).demoWorld
                        .read(at)
                        .catch(() => undefined),
                    path + url.search,
                  );
    if (value === undefined)
      await route.fulfill({ status: 404, json: { error: { code: "gone", message: "" } } });
    else await route.fulfill({ json: value });
  });
  await live.routeWebSocket(/\/api\/v1\/sessions\/[^/]+\/chat/, (ws) => {
    const id = new URL(ws.url()).pathname.split("/").at(-2) ?? "";
    void state().then((s) => {
      ws.send(JSON.stringify({ chat: s.chats[id] }));
    });
  });
}

/** How many pixels of two pictures differ by more than what the smoothing of an edge does. */
const differs = (
  page: Page,
  a: Buffer,
  b: Buffer,
): Promise<{ n: number; top: number; bottom: number }> =>
  page.evaluate(
    async (urls) => {
      const read = async (url: string): Promise<ImageData> => {
        const i = new Image();
        i.src = url;
        await i.decode();
        const c = new OffscreenCanvas(i.width, i.height).getContext("2d");
        if (c === null) throw new Error("no canvas");
        c.drawImage(i, 0, 0);
        return c.getImageData(0, 0, i.width, i.height);
      };
      const [x, y] = await Promise.all(urls.map(read));
      const unlike = { n: -1, top: 0, bottom: 0 };
      if (x === undefined || y === undefined) return unlike;
      if (x.data.length !== y.data.length) return unlike;
      let n = 0;
      let top = -1;
      let bottom = 0;
      const { width, height } = x;
      const apart = (i: number, k: number): number =>
        Math.max(
          Math.abs((x.data[i] ?? 0) - (y.data[k] ?? 0)),
          Math.abs((x.data[i + 1] ?? 0) - (y.data[k + 1] ?? 0)),
          Math.abs((x.data[i + 2] ?? 0) - (y.data[k + 2] ?? 0)),
        );
      // The same letter may be smoothed half a pixel to the side: what is right beside it counts as it.
      const beside = (i: number): boolean => {
        const at = i / 4;
        for (const dy of [-1, 0, 1])
          for (const dx of [-1, 0, 1]) {
            const k = at + dy * width + dx;
            if (k >= 0 && k < width * height && apart(i, k * 4) <= 40) return true;
          }
        return false;
      };
      for (let i = 0; i < x.data.length; i += 4) {
        if (apart(i, i) <= 24 || beside(i)) continue;
        n++;
        const row = Math.floor(i / 4 / width);
        if (top < 0) top = row;
        bottom = row;
      }
      return { n, top, bottom };
    },
    [a, b].map((x) => `data:image/png;base64,${x.toString("base64")}`),
  );

/** A picture of the page once nothing on it moves any more, however long that takes this machine. */
async function still(page: Page): Promise<Buffer> {
  const picture = (): Promise<Buffer> => page.screenshot();
  // How many seconds something has taken goes on in both.
  await page.addStyleTag({ content: ".busy9 em { visibility: hidden }" });
  let had = await picture();
  for (let i = 0, same = 0; i < 60 && same < 3; i++) {
    await page.waitForTimeout(300);
    const now = await picture();
    same = now.equals(had) ? same + 1 : 0;
    had = now;
  }
  return had;
}

test("the demo and the live app are the same, to the pixel", async ({ browser }, info) => {
  // By day on a computer and by night on a phone: the colours are the same two sets on both.
  const night = info.project.name !== "chromium";
  test.setTimeout(400_000);
  const { viewport, userAgent, hasTouch, isMobile } = info.project.use;
  const context = await browser.newContext({
    viewport: viewport ?? null,
    ...(userAgent === undefined ? {} : { userAgent }),
    ...(hasTouch === undefined ? {} : { hasTouch }),
    ...(isMobile === undefined ? {} : { isMobile }),
    ignoreHTTPSErrors: true,
    serviceWorkers: "block",
    reducedMotion: "reduce",
    colorScheme: night ? "dark" : "light",
  });
  await context.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  const [demo, live] = [await context.newPage(), await context.newPage()];
  const value = await devrex(live.request);
  await context.addCookies([
    { name: "devbox_in", value, url: DEV, secure: true, httpOnly: true, sameSite: "Lax" },
  ]);
  await demo.goto(`${DEV}/demo`);
  await demo.waitForFunction(() => "demoWorld" in window);
  await lends(demo, live);
  const other: string[] = [];
  for (const path of PAGES) {
    await demo.goto(`${DEV}/demo${path === "/" ? "" : path}`);
    await demo.waitForFunction(() => "demoWorld" in window);
    await demo.addStyleTag({
      content:
        ":is(.demo-dot, .demo-sign, .demo-list, .demo-bar, .demo-pane) { display: none !important }",
    });
    const a = await still(demo);
    // Both have the same clock.
    const at = await demo.evaluate(() => {
      const s = (window as unknown as { demoWorld: World }).demoWorld.state();
      return Number(s.seen ?? 0);
    });
    await live.clock.setFixedTime(at);
    await live.goto(DEV + path);
    const b = await still(live);
    const d = await differs(demo, a, b);
    // (A pixel or two is how an edge is drawn on another try.)
    if (d.n >= 0 && d.n <= 4) continue;
    other.push(`${path}: ${String(d.n)} pixels, rows ${String(d.top)} to ${String(d.bottom)}`);
    const name = `${info.project.name}-${night ? "night" : "day"}${path.replaceAll("/", "-")}`;
    writeFileSync(info.outputPath(`${name}-demo.png`), a);
    writeFileSync(info.outputPath(`${name}-live.png`), b);
  }
  await context.close();
  expect(other).toEqual([]);
});
