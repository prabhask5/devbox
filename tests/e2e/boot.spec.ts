// The boot screen's last phase: a badge for each repository, and what the drawing of it costs.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { DEV } from "./stack.ts";

/** Puts the demo's devbox to sleep and wakes it, up to its last phase. */
async function syncs(page: Page): Promise<void> {
  await page.goto(`${DEV}/demo/devbox`);
  await page.getByRole("button", { name: "Put to sleep" }).first().click();
  await page.getByRole("button", { name: "Put it to sleep" }).click();
  await page.getByRole("button", { name: "Power up" }).first().click({ timeout: 20_000 });
  // The server's clock, and a story's, may be another than this one: a wake begins at nothing.
  await expect(page.locator(".clock9 b")).toHaveText(/^[0-9]\.[0-9] s$/);
  await expect(page.locator(".rps li").first()).toBeVisible({ timeout: 20_000 });
}

test("every repository has a badge, which keeps its place while several sync at once", async ({
  page,
}) => {
  test.setTimeout(60_000);
  await syncs(page);
  const seen = await page.evaluate(async () => {
    const places = new Set<string>();
    const names = new Set<string>();
    let most = 0;
    let news = 0;
    let end = "";
    const began = performance.now();
    while (document.querySelector(".rps") !== null && performance.now() - began < 20_000) {
      const all = [...document.querySelectorAll<HTMLElement>(".rps li")];
      names.add(all.map((e) => e.querySelector("b")?.textContent).join());
      // Where each is in the list, which goes by as a whole where there are more than fit.
      places.add(all.map((e) => [e.offsetLeft, e.offsetTop, e.offsetWidth].join(" ")).join());
      most = Math.max(most, document.querySelectorAll(".rps li.get").length);
      news = Math.max(news, document.querySelectorAll(".rps em").length);
      end = `${String(document.querySelectorAll(".rps li.ok").length)} of ${String(all.length)}: ${document.querySelector(".says")?.textContent ?? ""}`;
      await new Promise(requestAnimationFrame);
    }
    return { places: places.size, names: [...names], most, news, end };
  });
  expect(seen.names).toHaveLength(1);
  expect(seen.places).toBe(1);
  expect(seen.most).toBeGreaterThan(1);
  expect(seen.news).toBeGreaterThan(3);
  // The last word of the wake is what is said at its end, however soon "awake" follows it.
  expect(seen.end).toBe("18 of 18: 18 repos synced, 27 new commits");
});

test("a name longer than its badge goes by in it from end to end, and the others stand still", async ({
  page,
}) => {
  test.setTimeout(60_000);
  await syncs(page);
  const long = page.locator(".nm9.long");
  await expect(long).toHaveCount(1);
  await expect(long).toHaveText(/^(neighbourhood-weather-station){2}$/);
  await expect(page.locator(".nm9", { hasText: "dotfiles" })).toHaveCSS("overflow", "hidden");
  const seen = await long.evaluate((box) => {
    const run = box.firstElementChild;
    const [one, two] = run?.children ?? [];
    const news = run?.getAnimations()[0];
    if (one === undefined || two === undefined || news === undefined) throw new Error("no news");
    news.pause();
    const edge = box.getBoundingClientRect();
    const turn = Number(news.effect?.getComputedTiming().duration);
    const wait = Number(news.effect?.getComputedTiming().delay);
    const at = (part: number): { begins: number; ends: number; next: number } => {
      news.currentTime = wait + turn * part;
      return {
        begins: one.getBoundingClientRect().left - edge.left,
        ends: one.getBoundingClientRect().right - edge.right,
        next: two.getBoundingClientRect().left - edge.left,
      };
    };
    return { first: at(0), last: at(0.9999), turn };
  });
  // It begins with its first letter, its last one comes into the badge, and the next round begins where this one did.
  expect(Math.abs(seen.first.begins)).toBeLessThan(1);
  expect(seen.first.ends).toBeGreaterThan(20);
  expect(seen.last.ends).toBeLessThan(0);
  expect(Math.abs(seen.last.next)).toBeLessThan(1);
  expect(seen.turn).toBeGreaterThan(3000);
});

test("with less movement a long name has a badge as long as it is", async ({ page }) => {
  test.setTimeout(60_000);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await syncs(page);
  const name = page.locator(".nm9", { hasText: "neighbourhood-weather-station" });
  expect(await name.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
});

test("on a low screen the badges go by, and nothing lies over anything else", async ({ page }) => {
  test.setTimeout(60_000);
  const wide = page.viewportSize()?.width ?? 0;
  await page.setViewportSize({ width: wide, height: wide < 900 ? 667 : 720 });
  await syncs(page);
  const at = await page.evaluate(() =>
    [".dock", ".full h2", ".says", ".clock9", ".phs", ".rps > p"].map((q) => {
      const r = document.querySelector(q)?.getBoundingClientRect();
      return [Math.round(r?.top ?? 0), Math.round(r?.bottom ?? 0)];
    }),
  );
  // (The ring is open at its bottom, where the title may come 14 px into it.)
  at.forEach(([top = 0], i) => {
    if (i > 0) expect(top, `part ${String(i)}`).toBeGreaterThanOrEqual((at[i - 1]?.[1] ?? 0) - 14);
  });
  const last = page.locator(".rps li").last();
  await expect(last).toHaveClass("ok", { timeout: 15_000 });
  const box = await last.boundingBox();
  expect((box?.y ?? 1e6) + (box?.height ?? 0)).toBeLessThanOrEqual(wide < 900 ? 667 : 720);
});

// A blur, or a style that is worked out on the page's own thread, for what moves all the time: each
// alone made the boot screen stutter on a slow computer, and nobody sees it in a test's picture.
test("what moves all the time is moved, and not drawn again", async ({ page }) => {
  test.setTimeout(60_000);
  await syncs(page);
  const drawn = (): Promise<string[]> =>
    page.evaluate(() => [
      ...new Set(
        document
          .getAnimations()
          .filter((a) => a.effect?.getComputedTiming().iterations === Infinity)
          .flatMap((a) => (a.effect instanceof KeyframeEffect ? a.effect.getKeyframes() : []))
          .flatMap((k) => Object.keys(k))
          .filter(
            (k) => !/^(offset|easing|composite|computedOffset|transform|opacity|scale)$/.test(k),
          ),
      ),
    ]);
  expect(await drawn(), "the boot screen").toEqual([]);
  // The lights of DevRex are pictures: no blur of his is drawn on a frame.
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          [...document.querySelectorAll<SVGElement>(".mz [filter]")].filter(
            (e) =>
              getComputedStyle(e).display !== "none" &&
              e.getAttribute("opacity") !== "0" &&
              e.children.length === 0 &&
              e.tagName !== "g",
          ).length,
      ),
    )
    .toBe(0);
  await page.goto(`${DEV}/demo`);
  await expect(page.locator(".perch9, .mz, .scn").first()).toBeAttached();
  await page.waitForTimeout(1500);
  expect(await drawn(), "the first page").toEqual([]);
});

test("DevRex is drawn where it is seen, and not while it is scrolled out of sight", async ({
  page,
}) => {
  await page.setViewportSize({ width: page.viewportSize()?.width ?? 0, height: 420 });
  await page.goto(`${DEV}/demo`);
  await expect(page.locator(".gauge .mz")).toBeAttached();
  const seen: { near: boolean; drawn: boolean }[] = [];
  for (const end of [false, true]) {
    await page.evaluate((to) => {
      for (const e of document.querySelectorAll("*")) e.scrollTop = to ? e.scrollHeight : 0;
    }, end);
    await page.waitForTimeout(500);
    seen.push(
      ...(await page.evaluate(async () => {
        const out: { near: boolean; drawn: boolean }[] = [];
        for (const mech of document.querySelectorAll(".mz")) {
          const at = mech.getBoundingClientRect();
          if (at.height === 0) continue;
          let n = 0;
          const see = new MutationObserver((l) => (n += l.length));
          see.observe(mech, { attributes: true, subtree: true });
          await new Promise((r) => setTimeout(r, 1500));
          see.disconnect();
          out.push({ near: at.bottom > -80 && at.top < innerHeight + 80, drawn: n > 0 });
        }
        return out;
      })),
    );
  }
  for (const one of seen) expect(one.drawn).toBe(one.near);
  expect(new Set(seen.map((one) => one.near)).size).toBe(2);
});
