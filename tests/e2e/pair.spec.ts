import { expect, test } from "@playwright/test";
import { CODE, pair, pairReceived, reset } from "./stack.ts";

// The ed25519 key made from the seed 1, 2, …, 32 (tests/fixtures/contracts/pair.received.json).
const KEY = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHm1Vi6P5lT5QHixEuipi6eQH4U65pW+1+DjkQutBJZk";
const FINGERPRINT = "SHA256:eVkCKHnc5RjanBduU2vmOecbFl3M9wOgHdk24INJytY";

// The phone opens the link of `devbox ssh keys pair`, pastes Rex's public key and sends it.
test("a phone hands its key over through a pairing link, once", async ({ page, request }) => {
  await reset(request);
  const token = `FAKEpairFAKEpairFAKEpair${test.info().project.name}`.padEnd(48, "0");
  await pair(request, token, "phone");

  await page.goto(`${CODE}/__devbox/pair/${token}`);
  await expect(page.getByRole("heading", { name: "Let this phone in" })).toBeVisible();
  // Something that is not a key is refused, and the page says why.
  await page
    .locator("textarea[name=key]")
    .fill("SHA256:eVkCKHnc5RjanBduU2vmOecbFl3M9wOgHdk24INJytY");
  await page.getByRole("button", { name: "Let it in" }).click();
  await expect(page.getByText("That is a key's fingerprint, not the key")).toBeVisible();
  expect(await pairReceived(request)).toBeNull();

  await page.locator("textarea[name=key]").fill(`${KEY} rex@iphone`);
  await page.getByRole("button", { name: "Let it in" }).click();
  await expect(page.getByRole("heading", { name: "Key received" })).toBeVisible();
  await expect(page.getByText(FINGERPRINT)).toBeVisible();
  expect(await pairReceived(request)).toMatchObject({ key: KEY, fingerprint: FINGERPRINT });

  // The link is spent.
  await page.goto(`${CODE}/__devbox/pair/${token}`);
  await expect(page.getByText("This pairing link is not valid")).toBeVisible();
});
