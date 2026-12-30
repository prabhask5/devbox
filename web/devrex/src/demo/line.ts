// The line of the demo's bar, which is how far a journey is: straight along the foot of the
// open bar, and curled up into the ring that is all there is of it when it is collapsed. Between the
// two it is one line that bends, so everything here goes by `fold`, from 0 (open) to 1 (the ring).

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}
type Point = readonly [number, number];

/** The box of the open bar and of the ring, and how round the bar's corners are. */
export interface Shape {
  bar: Box;
  ring: Box;
  corner: number;
}
export const FOLD_MS = 520;
const STEPS = 120;
/** How far the ring's middle line is inside the dot. */
const RIM = 2.5;
/** How far the line is from the bar's sides, and its middle from the bar's head. */
const INSET = 16;
const LINE_Y = 97;
/** How tall the strip is that takes a finger for it. */
export const LINE_ROOM = 20;
/** What is left free between two parts. */
const GAP = 3.2;

const mix = (a: number, b: number, part: number): number => a + (b - a) * part;
export const ease = (part: number): number =>
  part < 0.5 ? 4 * part ** 3 : 1 - (-2 * part + 2) ** 3 / 2;

/** The box between the two forms. `e` is eased already. */
export function boxAt({ bar, ring }: Shape, e: number): Box {
  const w = mix(bar.w, ring.w, e);
  return {
    w,
    h: mix(bar.h, ring.h, e),
    x: mix(bar.x + bar.w / 2, ring.x + ring.w / 2, e) - w / 2,
    y: mix(bar.y, ring.y, e),
  };
}
export const cornerAt = ({ corner, ring }: Shape, e: number): number => mix(corner, ring.w / 2, e);

/** The whole line, as points, and how long it is. */
function bend(shape: Shape, e: number, box: Box): { points: Point[]; length: number } {
  const length = mix(shape.bar.w - INSET * 2, Math.PI * (shape.ring.w - RIM * 2), e);
  const turn = 2 * Math.PI * e;
  const from = -(turn / 2) * (1 - e);
  const points: Point[] = [[0, 0]];
  let x = 0;
  let y = 0;
  for (let i = 0; i < STEPS; i++) {
    const angle = from + (turn * (i + 0.5)) / STEPS;
    x += (Math.cos(angle) * length) / STEPS;
    y += (Math.sin(angle) * length) / STEPS;
    points.push([x, y]);
  }
  const [xs, ys] = [points.map((each) => each[0]), points.map((each) => each[1])];
  const [left, right] = [Math.min(...xs), Math.max(...xs)];
  const [top, foot] = [Math.min(...ys), Math.max(...ys)];
  // It never leaves its box: on the way it is drawn smaller, and further in.
  const rim = mix(5, RIM, e);
  const size = Math.min(
    1,
    (box.w - rim * 2) / (right - left),
    (box.h - rim * 2) / Math.max(foot - top, 1),
  );
  const tall = ((foot - top) * size) / 2;
  const middle = Math.max(
    box.y + tall + rim,
    Math.min(box.y + box.h - tall - rim, mix(box.y + LINE_Y, box.y + box.h / 2, e)),
  );
  return {
    length,
    points: points.map(([px, py]) => [
      (px - (left + right) / 2) * size + box.x + box.w / 2,
      (py - (top + foot) / 2) * size + middle,
    ]),
  };
}

const at = (points: Point[], step: number): Point => {
  const whole = Math.min(STEPS - 1, Math.floor(step));
  const a = points[whole] ?? [0, 0];
  const b = points[whole + 1] ?? a;
  return [mix(a[0], b[0], step - whole), mix(a[1], b[1], step - whole)];
};
/** A piece of the line, as the path of a drawing. */
function piece(points: Point[], from: number, to: number): string {
  const [first, last] = [from * STEPS, to * STEPS];
  const along = [at(points, first)];
  for (let i = Math.ceil(first + 0.01); i < last; i++) along.push(points[i] ?? [0, 0]);
  along.push(at(points, last));
  return `M${along.map(([x, y]) => `${x.toFixed(2)} ${y.toFixed(2)}`).join("L")}`;
}

export interface Piece {
  /** The part itself, and as much of it as has been. */
  all: string;
  done: string;
}
/**
 * The line cut into its parts. `ends`: where each part ends, from 0 to 1. `far`: how far it is.
 */
export function pieces(shape: Shape, e: number, ends: number[], far: number): Piece[] {
  const { points, length } = bend(shape, e, boxAt(shape, e));
  // (In the dot it is one ring: there is no room for its parts.)
  const gap = mix(GAP, 0, e) / length / 2;
  return ends.map((end, i) => {
    const start = ends[i - 1] ?? 0;
    const [from, to] = [start + gap, Math.max(start + gap + 0.001, end - gap)];
    const part = Math.max(0, Math.min(1, (far - start) / (end - start)));
    return {
      all: piece(points, from, to),
      done: part > 0 ? piece(points, from, from + (to - from) * part) : "",
    };
  });
}
/** Which part a place on the line is in. */
export const partAt = (ends: number[], far: number): number => {
  const found = ends.findIndex((end) => far < end);
  return found < 0 ? ends.length - 1 : found;
};
/** Where on the open line a finger is, from 0 to 1. */
export const farAt = ({ bar }: Shape, x: number): number =>
  Math.max(0, Math.min(0.999, (x - bar.x - INSET) / (bar.w - INSET * 2)));
