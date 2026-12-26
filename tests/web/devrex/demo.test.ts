// @vitest-environment happy-dom
import { expect, test } from "vitest";
import { CATALOG } from "@devbox/devrex/demo/catalog.ts";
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
  expect(words("PIN: three tries, then locked", "PIN: five tries, then locked")).toEqual([
    { op: " ", text: "PIN: " },
    { op: "-", text: "three " },
    { op: "+", text: "five " },
    { op: " ", text: "tries, then locked" },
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

test("every moment of the demo has a name of its own, and says what to look at", () => {
  expect(new Set(CATALOG.map((m) => m.id)).size).toBe(CATALOG.length);
  for (const m of CATALOG) {
    expect(m.title, m.id).not.toBe("");
    expect(m.note, m.id).not.toBe("");
  }
});
