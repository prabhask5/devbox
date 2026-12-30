import { readFileSync } from "node:fs";
import { join } from "node:path";
import { inflateSync } from "node:zlib";
import { expect, test } from "vitest";

// An iPhone whose Home Screen is dark takes the ground of an icon away and keeps the rest: a dark mark on a mint ground
// becomes a dark mark on black. So the mark has the colour, and the ground is the system's.
test("the Home Screen's icon is the mint mark on nothing", () => {
  const png = readFileSync(
    join(import.meta.dirname, "../../../web/devrex/public/apple-touch-icon.png"),
  );
  const data: Buffer[] = [];
  for (let at = 8; at < png.length; at += png.readUInt32BE(at) + 12)
    if (png.toString("latin1", at + 4, at + 8) === "IDAT")
      data.push(png.subarray(at + 8, at + 8 + png.readUInt32BE(at)));
  const [wide, colours] = [png.readUInt32BE(16), png[25]];
  expect([wide, colours], "180 px, with transparency").toEqual([180, 6]);
  const raw = inflateSync(Buffer.concat(data));
  const line = wide * 4 + 1;
  const pixels = Buffer.alloc(wide * wide * 4);
  for (let y = 0; y < wide; y++)
    for (let x = 0; x < wide * 4; x++) {
      const get = (dx: number, dy: number): number =>
        x - dx < 0 || y - dy < 0 ? 0 : (pixels[(y - dy) * wide * 4 + x - dx] ?? 0);
      const [a, b, c] = [get(4, 0), get(0, 1), get(4, 1)];
      const p = a + b - c;
      const near = [a, b, c].reduce((m, v) => (Math.abs(p - v) < Math.abs(p - m) ? v : m));
      const add = [0, a, b, (a + b) >> 1, near][raw[y * line] ?? 0] ?? 0;
      pixels[y * wide * 4 + x] = (raw[y * line + 1 + x] ?? 0) + add;
    }
  const seen = new Set<string>();
  let clear = 0;
  for (let i = 0; i < pixels.length; i += 4)
    if (pixels[i + 3] === 0) clear++;
    else if (pixels[i + 3] === 255) seen.add(pixels.toString("hex", i, i + 3));
  expect([...seen]).toEqual(["8fe8cf"]);
  expect(clear / (wide * wide)).toBeGreaterThan(0.5);
});
