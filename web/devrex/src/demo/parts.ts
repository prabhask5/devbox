// What a journey is cut into, and how long each piece of it is. Nothing here touches a page.
import type { Journey, Step } from "./hand.ts";
import lengths from "./lengths.json";

export interface Part {
  name: string;
  /** The first of its steps, and the one after its last. */
  from: number;
  to: number;
}
export function partsOf(steps: Step[]): Part[] {
  const parts: Part[] = [];
  steps.forEach((s, i) => {
    if (s.part !== undefined || parts.length === 0)
      parts.push({ name: s.part ?? "", from: i, to: i });
    const last = parts.at(-1);
    if (last !== undefined) last.to = i + 1;
  });
  return parts;
}
export const partOf = (parts: Part[], step: number): number =>
  Math.max(
    0,
    parts.findIndex((p) => step < p.to),
  );

/** Long enough to read it and to look at the page, before anything happens. */
export const readingTime = (words: string): number => Math.min(4600, 1150 + words.length * 42);

type Lengths = Record<"phone" | "computer", Record<string, number[]>>;
const LENGTHS: Lengths = lengths;
/** How long each step takes: as it was measured (lengths.mjs), and guessed for one that is newer. */
export function lengthsOf(j: Journey, wide: boolean): number[] {
  const measured = LENGTHS[wide ? "computer" : "phone"][j.id] ?? [];
  const does = (s: Step): number =>
    s.do === undefined ? 0 : Array.isArray(s.do) ? s.do.length : 1;
  return j.steps.map((s, i) =>
    measured.length === j.steps.length
      ? (measured[i] ?? 0)
      : readingTime(s.says) + does(s) * 1200 + (s.until === undefined ? 0 : 6000),
  );
}

export interface Measure {
  /** Where each part ends, from 0 to 1. */
  ends: number[];
  /** How far a journey is when a step has gone on for so long. It never runs into the next one. */
  far: (step: number, ms: number) => number;
  /** How long the part has gone on by then. */
  into: (step: number, ms: number) => number;
}
export function measure(parts: Part[], each: number[]): Measure {
  const before = (step: number): number => each.slice(0, step).reduce((sum, ms) => sum + ms, 0);
  const all = before(each.length);
  return {
    ends: parts.map((p) => before(p.to) / all),
    far: (step, ms) => (before(step) + Math.min(ms, each[step] ?? 0)) / all,
    into: (step, ms) => before(step) - before(parts[partOf(parts, step)]?.from ?? 0) + ms,
  };
}

/** Back, as a music player does it: only right after the beginning is it the one before. */
export const goesBack = (into: number): boolean => into < 3000;
