import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { inflateSync } from "node:zlib";
import { expect, test } from "vitest";

// Every icon is made from two drawings by tests/e2e/icons.ts.
const web = join(import.meta.dirname, "../../../web/devrex");
const text = (at: string): string => readFileSync(join(web, at), "utf8");

interface Picture {
  wide: number;
  high: number;
  /** Red, green, blue and how opaque it is, 0 to 255. */
  at: (x: number, y: number) => number[];
}

/** A PNG of 8 bits a channel, with transparency or without. */
function picture(name: string): Picture {
  const png = readFileSync(join(web, "public", name));
  const data: Buffer[] = [];
  for (let at = 8; at < png.length; at += png.readUInt32BE(at) + 12)
    if (png.toString("latin1", at + 4, at + 8) === "IDAT")
      data.push(png.subarray(at + 8, at + 8 + png.readUInt32BE(at)));
  const [wide, high] = [png.readUInt32BE(16), png.readUInt32BE(20)];
  const n = png[25] === 6 ? 4 : 3;
  const raw = inflateSync(Buffer.concat(data));
  const line = wide * n;
  const all = Buffer.alloc(line * high);
  for (let y = 0; y < high; y++)
    for (let x = 0; x < line; x++) {
      const get = (dx: number, dy: number): number =>
        x < dx || y < dy ? 0 : (all[(y - dy) * line + x - dx] ?? 0);
      const [a, b, c] = [get(n, 0), get(0, 1), get(n, 1)];
      const p = a + b - c;
      const near = [a, b, c].reduce((m, v) => (Math.abs(p - v) < Math.abs(p - m) ? v : m));
      const add = [0, a, b, (a + b) >> 1, near][raw[y * (line + 1)] ?? 0] ?? 0;
      all[y * line + x] = (raw[y * (line + 1) + 1 + x] ?? 0) + add;
    }
  return {
    wide,
    high,
    at: (x, y) => {
      const [r = 0, g = 0, b = 0, a = 255] = all.subarray(y * line + x * n, y * line + x * n + n);
      return [r, g, b, a];
    },
  };
}
const corners = (p: Picture): number[][] =>
  [
    [0, 0],
    [p.wide - 1, 0],
    [0, p.high - 1],
    [p.wide - 1, p.high - 1],
  ].map(([x = 0, y = 0]) => p.at(x, y));
/** How far from the middle something is drawn, of half the width. */
function reach(p: Picture): number {
  let far = 0;
  for (let y = 0; y < p.high; y++)
    for (let x = 0; x < p.wide; x++) {
      const [r = 0, g = 0, b = 0, a = 0] = p.at(x, y);
      if (a > 0 && r + g + b > 0)
        far = Math.max(far, Math.hypot(x + 0.5 - p.wide / 2, y + 0.5 - p.high / 2));
    }
  return far / (p.wide / 2);
}

const BLACK = [0, 0, 0, 255];

test("a Home Screen, a launcher and a notification get the night drawing on plain black", () => {
  for (const [name, size] of [
    ["apple-touch-icon.png", 180],
    ["icon-night-192.png", 192],
    ["icon-night-512.png", 512],
    ["icon-night-maskable.png", 512],
  ] as const) {
    const p = picture(name);
    expect([name, p.wide, p.high]).toEqual([name, size, size]);
    expect(corners(p), name).toEqual([BLACK, BLACK, BLACK, BLACK]);
    let clear = 0;
    let head = 0;
    for (let y = 0; y < p.high; y++)
      for (let x = 0; x < p.wide; x++) {
        const [r = 0, g = 0, b = 0, a = 0] = p.at(x, y);
        if (a < 255) clear++;
        if (r === 0x8f && g === 0xe8 && b === 0xcf) head++;
      }
    expect(clear, `${name}: what is transparent`).toBe(0);
    expect(head / (p.wide * p.high), `${name}: the head by night`).toBeGreaterThan(0.05);
  }
  // A launcher may cut away all but a circle of four fifths of the width.
  expect(reach(picture("icon-night-maskable.png"))).toBeLessThan(0.8);
});

test("a tab gets the drawing alone, one for its light and one for its dark", () => {
  for (const name of ["tab-day.png", "tab-night.png"])
    expect(
      corners(picture(name)).map((c) => c[3]),
      name,
    ).toEqual([0, 0, 0, 0]);
  const links = [...text("index.html").matchAll(/<link rel="icon"[^>]*>/g)].map((m) => m[0]);
  expect(links).toHaveLength(2);
  expect(links[0]).toMatch(/"\/tab-day\.png".*"\(prefers-color-scheme: light\)"/);
  expect(links[1]).toMatch(/"\/tab-night\.png".*"\(prefers-color-scheme: dark\)"/);
});

test("the manifest names files that are there, in the sizes it says", () => {
  const { icons } = JSON.parse(text("public/manifest.webmanifest")) as {
    icons: { src: string; sizes: string; purpose: string }[];
  };
  expect(icons.map((i) => i.purpose)).toEqual(["any", "any", "maskable"]);
  for (const i of icons) {
    const { wide, high } = picture(i.src);
    expect(`${String(wide)}x${String(high)}`, i.src).toBe(i.sizes);
  }
});

test("there are the two drawings, what is made of them, and nothing that no page asks for", () => {
  const asks = ["index.html", "public/manifest.webmanifest", "sw/worker.ts"].map(text).join("\n");
  const made = readdirSync(join(web, "public")).filter((f) => f.endsWith(".png"));
  for (const f of made) expect(asks, f).toContain(`/${f}`);
  expect(existsSync(join(web, "public/icon.svg"))).toBe(false);
  // The night's differs in three colours only, and the app's own mark and opening are the same shapes.
  const paths = (s: string): string[] => [...s.matchAll(/\bd="([^"]+)"/g)].map((m) => m[1] ?? "");
  const [day, night] = [text("public/icon-day.svg"), text("public/icon-night.svg")];
  expect(paths(night)).toEqual(paths(day));
  expect(night).toBe(
    day.replaceAll(
      /#17a887|#0f8a70|#8fe8cf/g,
      (c) => ({ "#17a887": "#8fe8cf", "#0f8a70": "#5cc9ab" })[c] ?? "#b8fff0",
    ),
  );
  const [mark, opening] = [text("src/ui/icons.tsx"), text("src/opening-draw.ts")];
  for (const d of paths(day)) {
    expect(mark).toContain(d);
    for (const one of d.split(/(?=M)/)) expect(opening).toContain(one);
  }
});
