// What a person has begun stays: what is typed and not sent, and the light of the page while iOS photographs it.
import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { DEV, devrex } from "./stack.ts";

async function comes(page: Page): Promise<void> {
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  const value = await devrex(page.request);
  await page.context().addCookies([
    {
      name: "devbox_in",
      value,
      url: DEV,
      secure: true,
      httpOnly: true,
      sameSite: "Lax",
    },
  ]);
}

test("a message that is typed and not sent is there again after the app was closed, and gone once sent", async ({
  page,
}) => {
  await comes(page);
  const r = await page.request.post(`${DEV}/api/v1/sessions`, {
    data: { agent: "cc", text: "say Here" },
    headers: { Origin: DEV },
  });
  const { id } = (await r.json()) as { id: string };
  await page.goto(`${DEV}/sessions/${id}`);
  const box = page.locator(".comp textarea");
  await expect(page.getByText("Here", { exact: true })).toBeVisible();
  await box.fill("say Later then");
  await page.goto(`${DEV}/settings`);
  await page.goto(`${DEV}/sessions/${id}`);
  await expect(box).toHaveValue("say Later then");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page.getByText("Later then", { exact: true })).toBeVisible();
  await page.reload();
  await expect(page.getByText("Later then", { exact: true })).toBeVisible();
  await expect(box).toHaveValue("");
  await page.goto(DEV);
  const what = page.locator(".nw textarea");
  await page.getByRole("button", { name: "New session" }).first().click();
  await what.fill("Tidy the attic");
  await page.reload();
  await page.getByRole("button", { name: "New session" }).first().click();
  await expect(what).toHaveValue("Tidy the attic");
});

test("out of sight the page keeps its light, and takes the phone's when it is seen again", async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await comes(page);
  await page.goto(DEV);
  const app = page.locator("#app .app").first();
  await expect(app).toHaveAttribute("data-night", "1");
  const hide = (to: "hidden" | "visible"): Promise<void> =>
    page.evaluate((state) => {
      Object.defineProperty(document, "visibilityState", {
        value: state,
        configurable: true,
      });
      document.dispatchEvent(new Event("visibilitychange"));
    }, to);
  await hide("hidden");
  await page.emulateMedia({ colorScheme: "light" });
  await page.waitForTimeout(400);
  await expect(app).toHaveAttribute("data-night", "1");
  await hide("visible");
  await expect(app).toHaveAttribute("data-night", "0");
});

test("an agent whose first word was a question is not on its way again once that is answered", async ({
  page,
}) => {
  await page.goto(`${DEV}/demo/sessions/init`);
  await page.locator(".msgs").getByRole("button", { name: "Fake pool" }).click();
  await expect(page.locator(".msg", { hasText: "Fake pool" })).toBeVisible();
  await expect(page.getByText("Codex is on its way")).toHaveCount(0);
});
