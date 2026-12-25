import { expect, test } from "vitest";
import { isDemo, twin } from "@devbox/devrex/demo/on.ts";
import { day, short, size, span } from "@devbox/devrex/text.ts";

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
