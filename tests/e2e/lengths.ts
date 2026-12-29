// Measures how long each step of the demo's journeys takes, which is what the line of its bar is cut by
// (web/devrex/src/demo/lengths.json). It plays them at a phone's size and at a computer's, as they are meant, so it
// takes as long as they do: a quarter of an hour for all of them. For a journey that has changed, against any DevRex
// that has the change, on a computer with nothing else to do:
//
//   pnpm run lengths https://127.0.0.1:27102 start morning
import { readFileSync, writeFileSync } from "node:fs";
import { chromium } from "@playwright/test";
import type { Player } from "./player.ts";

type Size = "phone" | "computer";
type Lengths = Record<Size, Record<string, number[]>>;

const FILE = new URL("../../web/devrex/src/demo/lengths.json", import.meta.url);
const SIZES = { phone: { width: 402, height: 874 }, computer: { width: 1440, height: 900 } };
const [address = "https://127.0.0.1:27102", ...asked] = process.argv.slice(2);
const browser = await chromium.launch();

async function measure(size: Size): Promise<void> {
  const context = await browser.newContext({
    viewport: SIZES[size],
    hasTouch: size === "phone",
    ignoreHTTPSErrors: true,
  });
  const page = await context.newPage();
  await page.addInitScript(() => {
    sessionStorage.setItem("devrex-opened", "1");
  });
  await page.goto(`${address}/demo`);
  await page.waitForFunction(() => "journeys" in window);
  const all = await page.evaluate(() =>
    (window as unknown as Player).journeys.on.journeys.map((j) => j.id),
  );
  for (const [i, id] of all.entries()) {
    if (asked.length > 0 && !asked.includes(id)) continue;
    await page.evaluate((n) => {
      (window as unknown as Player).journeys.start(n);
    }, i);
    await page.waitForFunction(
      (n) => (window as unknown as Player).journeys.playing?.journey !== n,
      i,
      { timeout: 0, polling: 500 },
    );
    const { took, missed } = await page.evaluate((one) => {
      const { journeys } = window as unknown as Player;
      journeys.stop();
      return { took: journeys.took[one] ?? [], missed: journeys.missed };
    }, id);
    if (missed.length > 0) throw new Error(missed.join("\n"));
    // The other size writes into it as well.
    const lengths = JSON.parse(readFileSync(FILE, "utf8")) as Lengths;
    const had = { ...lengths[size], [id]: took.map((ms) => Math.round(ms / 50) * 50) };
    lengths[size] = Object.fromEntries(
      all.flatMap((x) => (had[x] === undefined ? [] : [[x, had[x]]])),
    );
    const text = JSON.stringify(lengths).replace(/("\w+":[{[])/g, "\n$1");
    writeFileSync(FILE, `${text}\n`);
    const seconds = Math.round(took.reduce((a, b) => a + b, 0) / 1000);
    process.stdout.write(`${id} on a ${size}: ${String(seconds)} s\n`);
  }
}
await Promise.all([measure("phone"), measure("computer")]);
await browser.close();
