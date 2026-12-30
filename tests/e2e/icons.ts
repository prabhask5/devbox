// Makes every icon of DevRex from its two drawings (web/devrex/public/icon-day.svg and icon-night.svg):
//
//   pnpm -C tests/e2e run icons
//
// An iPhone and a launcher get the night drawing on plain black. What is transparent in the icon of a web app iOS fills
// with black, so the black is in the picture and is the same everywhere. A browser's tab has a ground of its own: it
// gets the drawing alone, one for its light and one for its dark.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";

const at = (name: string): string =>
  fileURLToPath(new URL(`../../web/devrex/public/${name}`, import.meta.url));
const drawing = (name: string): string => readFileSync(at(`icon-${name}.svg`), "utf8");

const browser = await chromium.launch();
const page = await browser.newPage();

/** The drawing's square is this much of the width, in the middle of the black. */
async function onBlack(name: string, size: number, part: number): Promise<void> {
  await page.setViewportSize({ width: size, height: size });
  await page.setContent(
    `<body style="margin:0;background:#000;display:grid;place-items:center;height:100vh">${drawing("night")}`,
  );
  await page.addStyleTag({ content: `svg{width:${String(part * 100)}vw;height:auto}` });
  await page.screenshot({ path: at(name) });
}

/** Only the mark, in a square that leaves 4% of room at each side of it. */
async function tab(which: "day" | "night"): Promise<void> {
  const size = 128;
  await page.setViewportSize({ width: size, height: size });
  await page.setContent(`<body style="margin:0">${drawing(which)}`);
  await page.evaluate(() => {
    const svg = document.querySelector("svg");
    const mark = svg?.querySelector("g");
    if (svg == null || mark == null) throw new Error("there is no drawing");
    const matrix = mark.transform.baseVal.consolidate()?.matrix;
    const box = mark.getBBox();
    const [k, x, y] = [matrix?.a ?? 1, matrix?.e ?? 0, matrix?.f ?? 0];
    const [w, h] = [box.width * k, box.height * k];
    const side = Math.max(w, h) / 0.92;
    const left = box.x * k + x + w / 2 - side / 2;
    const top = box.y * k + y + h / 2 - side / 2;
    svg.setAttribute("viewBox", [left, top, side, side].join(" "));
    svg.style.cssText = "display:block;width:100vw;height:100vh";
  });
  await page.screenshot({ path: at(`tab-${which}.png`), omitBackground: true });
}

await onBlack("apple-touch-icon.png", 180, 0.84);
await onBlack("icon-night-192.png", 192, 0.84);
await onBlack("icon-night-512.png", 512, 0.84);
await onBlack("icon-night-maskable.png", 512, 0.66);
await tab("day");
await tab("night");
await browser.close();
