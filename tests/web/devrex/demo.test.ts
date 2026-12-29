// @vitest-environment happy-dom
import { expect, test } from "vitest";
import { goesBack, measure, partOf, partsOf } from "@devbox/devrex/demo/parts.ts";
import { boxAt, cornerAt, farAt, partAt, pieces } from "@devbox/devrex/demo/line.ts";
import { isDemo, twin } from "@devbox/devrex/demo/on.ts";
import { words } from "@devbox/devrex/motion.ts";
import { ago, day, short, size, span, when } from "@devbox/devrex/text.ts";

test("while the demo is on every page has its twin under /demo", () => {
  expect(twin("/", true)).toBe("/demo");
  expect(twin("/sessions/list", true)).toBe("/demo/sessions/list");
  expect(twin("/demo/sessions", true)).toBeUndefined();
  expect(twin("/sessions", false)).toBeUndefined();
  expect(isDemo("/demonstration")).toBe(false);
});

const at = (d: number, h: number, m = 0): number => new Date(2026, 11, d, h, m).getTime();

test("times are said the way a person would", () => {
  expect(span(12 * 60_000)).toBe("12 min");
  expect(span(96 * 60_000)).toBe("1 h 36 min");
  expect(short(30_000)).toBe("now");
  expect(short(49 * 3_600_000)).toBe("2 days");
  expect(day(at(24, 1), at(24, 23))).toBe("Today");
  expect(day(at(23, 23, 59), at(24, 0, 1))).toBe("Yesterday");
  expect(day(at(22, 12), at(24, 12))).toBe("Tuesday");
  expect(day(at(12, 12), at(24, 12))).toBe("12 Dec");
});

test("sizes are said in the unit that reads best", () => {
  expect(size(1.1 * 1024 ** 3)).toBe("1.1 GiB");
  expect(size(740 * 1024 ** 2)).toBe("740 MiB");
});

test("how long ago is said as a list and as a sentence say it", () => {
  const now = at(24, 14);
  const of = (say: typeof ago, d: number, h: number, m = 0): string =>
    say(now - at(d, h, m), at(d, h, m));
  expect(of(ago, 24, 13, 58)).toBe("2 min");
  expect(of(when, 24, 13, 58)).toBe("2 min ago");
  expect(of(when, 24, 14)).toBe("just now");
  expect(of(when, 23, 9)).toBe("yesterday");
  expect(of(when, 22, 9)).toBe("on Tuesday");
});

test("a changed sentence is told by its words, and what stays is said once", () => {
  expect(words("Lock: three tries, then wait", "Lock: five tries, then wait")).toEqual([
    { op: " ", text: "Lock: " },
    { op: "-", text: "three " },
    { op: "+", text: "five " },
    { op: " ", text: "tries, then wait" },
  ]);
  const twice = words("a b c", "b c d e");
  expect(
    twice
      .filter((p) => p.op !== "+")
      .map((p) => p.text)
      .join(""),
  ).toBe("a b c");
  expect(
    twice
      .filter((p) => p.op !== "-")
      .map((p) => p.text)
      .join(""),
  ).toBe("b c d e");
});

const STEPS = [
  { part: "One", says: "a" },
  { says: "b" },
  { part: "Two", says: "c" },
  { part: "Three", says: "d" },
];

test("a journey is cut into its parts, and its line by how long they take", () => {
  const parts = partsOf(STEPS);
  expect(parts).toEqual([
    { name: "One", from: 0, to: 2 },
    { name: "Two", from: 2, to: 3 },
    { name: "Three", from: 3, to: 4 },
  ]);
  expect([0, 1, 2, 3].map((s) => partOf(parts, s))).toEqual([0, 0, 1, 2]);
  const { ends, far, into } = measure(parts, [1000, 2000, 1000, 6000]);
  expect(ends).toEqual([0.3, 0.4, 1]);
  expect(far(1, 1000)).toBeCloseTo(0.2);
  expect(far(1, 99_000), "a step that takes longer never runs into the next one").toBeCloseTo(0.3);
  expect(into(1, 500)).toBe(1500);
  expect(into(2, 500)).toBe(500);
});

test("back is a music player's: the one before only in the first three seconds", () => {
  expect(goesBack(2999)).toBe(true);
  expect(goesBack(3000)).toBe(false);
});

test("the line lies along the foot of the bar, and is the outline of the ring", () => {
  const shape = {
    bar: { x: 8, y: 8, w: 386, h: 108 },
    ring: { x: 346, y: 8, w: 48, h: 48 },
    corner: 18,
  };
  expect(boxAt(shape, 0)).toEqual(shape.bar);
  expect(boxAt(shape, 1)).toEqual(shape.ring);
  expect([cornerAt(shape, 0), cornerAt(shape, 1)]).toEqual([18, 24]);
  const points = (d: string): number[][] =>
    d
      .slice(1)
      .split("L")
      .map((p) => p.split(" ").map(Number));
  const open = pieces(shape, 0, [0.25, 1], 0.5);
  expect(open).toHaveLength(2);
  expect(new Set(points(open[0]?.all ?? "").map((p) => p[1])).size, "straight").toBe(1);
  expect(open[0]?.done, "the first part has been").toBe(open[0]?.all);
  expect(open[1]?.done).not.toBe("");
  expect(pieces(shape, 0, [0.25, 1], 0.1)[1]?.done, "and not yet the second").toBe("");
  for (const [x = 0, y = 0] of points(pieces(shape, 1, [1], 1)[0]?.all ?? ""))
    expect(Math.hypot(x - 370, y - 32)).toBeCloseTo(19, 0);
  // Half way it stays within what it is the line of.
  const half = boxAt(shape, 0.5);
  for (const [x = 0, y = 0] of points(pieces(shape, 0.5, [1], 1)[0]?.all ?? "")) {
    expect(x).toBeGreaterThanOrEqual(half.x);
    expect(x).toBeLessThanOrEqual(half.x + half.w);
    expect(y).toBeLessThanOrEqual(half.y + half.h);
  }
  expect(farAt(shape, 8 + 193)).toBeCloseTo(0.5);
  expect(farAt(shape, -50)).toBe(0);
  expect([0.1, 0.25, 0.99, 1].map((f) => partAt([0.25, 1], f))).toEqual([0, 1, 1, 1]);
});
