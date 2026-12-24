import { expect, test } from "@playwright/test";
import { NEW_STATES, STATES, VIEWPORT, fixture, read, show } from "./states.ts";

// Visual regression: every boot screen state must look like the
// approved design, which is the baselines next to this file. A difference beyond the threshold
// needs the user's approval, and new baselines (pnpm -C web e2e --update-snapshots).
test.use(VIEWPORT);

const page = read("internal/gateway/boot.gen.html");

/** The page as the gateway serves it with `boot`. */
function withBoot(boot: Record<string, unknown>): string {
  const html = page.replace(
    /(<script id="devbox-boot" type="application\/json">)\s*\{\}\s*(<\/script>)/,
    (_slot, open: string, close: string) => open + JSON.stringify(boot) + close,
  );
  expect(html).not.toBe(page);
  return html;
}

for (const { name, heading } of [...STATES, ...NEW_STATES]) {
  test(`boot screen: ${name}`, async ({ page: tab }) => {
    const { boot, status, now } = fixture(name);
    const html = withBoot(boot);
    await show(tab, html, status ? `data: ${JSON.stringify(status)}\n\n` : "", now);
    await expect(tab.getByRole("heading")).toHaveText(heading);
    await expect(tab).toHaveScreenshot(`boot-${name}.png`);
  });
}

// A label takes at most two lines on a phone, also beside the longest a row's time can be: what a
// step says once it runs past its estimate.
test("boot screen: a step past its estimate leaves its label two lines on a phone", async ({
  page: tab,
}) => {
  const { boot, status, now } = fixture("syncing");
  const html = withBoot(boot);
  const later = (now ?? 0) + 14_000;
  await show(tab, html, `data: ${JSON.stringify({ ...status, serverNow: later })}\n\n`, later);
  const row = tab.locator("li.active");
  await expect(row.locator(".t")).toContainText("a few more seconds");
  const lines = await row.locator(".lbl").evaluate((label) => {
    const text = document.createRange();
    if (label.firstChild) text.selectNodeContents(label.firstChild);
    return new Set([...text.getClientRects()].map((line) => Math.round(line.top))).size;
  });
  expect(lines).toBeLessThanOrEqual(2);
});
