// DevRex the machine: servo steps, hard stops, weight. Nothing breathes and nothing squashes.
// A clip is a pure function of its time, so any frame can be drawn on its own.

export type ClipName =
  | "off"
  | "boot"
  | "ready"
  | "down"
  | "watch"
  | "work"
  | "alert"
  | "fault"
  | "confirm"
  | "walk"
  | "no"
  | "keys";
export type EyeShape = "calm" | "ready" | "wide" | "bar" | "slit";

/** How the machine stands at one moment; what is left out rests. */
export interface FullPose {
  by: number;
  head: number;
  hx: number;
  hy: number;
  jaw: number;
  tail: number[];
  ext: number[];
  lit: number[];
  eye: EyeShape;
  ex: number;
  col: string;
  el: number;
  er: number;
  core: number;
  iris: number;
  vent: number;
  scan: number;
  led: number;
  arm: number;
  lL: number;
  lR: number;
}
export type Pose = Partial<FullPose>;

export interface Effect {
  at: number;
  what: "clank" | "steam" | "stomp" | "spark";
  x?: number;
  y?: number;
}

export interface Clip {
  /** How long it is, in seconds. */
  d: number;
  loop?: boolean;
  next?: ClipName;
  /** The moment that stands for it when motion is reduced. */
  still: number;
  f: (t: number) => Pose;
  ev: Effect[];
}

export const MINT = "#8dffe6";
export const AMBER = "#ffd98f";
export const CORAL = "#ff9d94";

export const clamp = (x: number, a = 0, b = 1): number => Math.min(b, Math.max(a, x));

/** A servo move: quick run-up, constant speed, hard stop, short metal rattle. */
export function servo(t: number, at: number, d: number, from: number, to: number): number {
  const p = (t - at) / d;
  if (p <= 0) return from;
  if (p < 1) return from + (to - from) * (p < 0.3 ? (p * p) / 0.51 : (p - 0.15) / 0.85);
  const q = t - at - d;
  return to + (to - from) * 0.09 * Math.exp(-13 * q) * Math.sin(52 * q);
}

/** A ratchet: the same move in n notches, with a dwell in each. */
export function ratchet(
  t: number,
  at: number,
  d: number,
  from: number,
  to: number,
  n: number,
): number {
  const p = (t - at) / d;
  if (p <= 0) return from;
  const k = Math.min(n - 1, Math.floor(clamp(p) * n));
  const step = (to - from) / n;
  const w = d / n;
  return servo(t, at + k * w, w * 0.5, from + step * k, from + step * (k + 1));
}

/** Several servo moves after one another: [start, length, to]. */
export function moves(t: number, from: number, ...list: [number, number, number][]): number {
  let v = from;
  for (const [at, d, to] of list) {
    if (t < at) break;
    v = servo(t, at, d, v, to);
  }
  return v;
}

/** On and off by a pattern of 0 and 1, a step every 55 ms; the last one holds. */
export function flicker(t: number, at: number, pattern: string, w = 0.055): number {
  const k = Math.floor((t - at) / w);
  return k < 0 ? 0 : Number(pattern.charAt(Math.min(k, pattern.length - 1)));
}

/** Noise that is the same for the same moment. */
export const noise = (t: number, seed: number): number =>
  (((Math.sin(t * 37 + seed) * 43758.5) % 1) + 1) % 1;

export const five = (f: (i: number) => number): number[] => [0, 1, 2, 3, 4].map(f);

/** Seconds for one step of its walk. */
export const STEP = 0.62;

/** What it does besides while it powers up or down and waits for the next part: it breathes, the
 * iris turns, light runs over the spines that are on, a leg shifts, an eye that is on looks round.
 * `t` is the page's own time, `u` how far it is. */
export function alive(own: Pose, t: number, u: number): Pose {
  const on = clamp(u / 0.8);
  const seen = (own.el ?? 1) > 0.5;
  const beat = 0.5 + 0.5 * Math.sin(t * (2.2 + on * 3));
  // Every few seconds it tries a joint.
  const turn = t % 3.4;
  const tries = servo(turn, 1.1, 0.09, 0, 3.2) - servo(turn, 1.42, 0.13, 0, 3.2);
  const run = (t * 7) % 9;
  return {
    ...own,
    by: (own.by ?? 0) + Math.sin(t * 2.1) * 0.9,
    head: (own.head ?? 0) - tries * (0.7 + on),
    hy: (own.hy ?? 0) + Math.sin(t * 2.1 + 0.6) * 0.7,
    lit: (own.lit ?? five(() => 1)).map((v, i) =>
      v > 0 ? 0.55 + 0.45 * Math.max(0, 1 - Math.abs(run - i) * 0.6) : t % 1.9 < 0.05 ? 0.3 : 0,
    ),
    ex:
      (own.ex ?? 0) +
      (seen ? moves(t % 5.2, 0, [1.2, 0.08, 6], [2.7, 0.08, -5], [4.1, 0.08, 0]) : 0),
    core: (own.core ?? 1) * (0.72 + 0.28 * beat) + 0.08 * beat,
    iris: (own.iris ?? 0) + t * (30 + 130 * on),
    tail: (own.tail ?? [0, 0, 0, 0]).map((v, i) => v + Math.sin(t * 1.7 - i * 0.7) * (1 + i * 0.8)),
    arm: (own.arm ?? 0) - (turn > 2.2 && turn < 2.5 ? 7 : 0),
    led: t % 0.9 < 0.14 ? 1 : 0.2,
    vent: Math.max(own.vent ?? 0, t % 4.4 > 3.7 ? 0.8 * on : 0),
  };
}

export const CLIPS: Record<ClipName, Clip> = {
  off: {
    d: 4,
    loop: true,
    still: 0.05,
    f: (t: number): Pose => ({
      by: 6,
      head: 19,
      hy: 5,
      ext: five(() => 0.45),
      lit: five(() => 0),
      el: 0,
      er: 0,
      core: 0.06,
      tail: [3, 6, 9, 12],
      led: t % 2 < 0.14 ? 1 : 0.12,
      arm: 14,
    }),
    ev: [],
  },
  /* u is the wake's real progress, 0 to 5.2 */
  boot: {
    d: 5.2,
    still: 3.2,
    f: (u: number): Pose => {
      const at = (i: number) => 0.35 + i * 0.92;
      let head = 19,
        by = 6;
      for (let i = 0; i < 5; i++) {
        head =
          u < at(i) + 0.1 ? head : servo(u, at(i) + 0.1, 0.13, 19 - i * 3.8, 19 - (i + 1) * 3.8);
        by += u > at(i) && u < at(i) + 0.16 ? -3 : 0;
      }
      const eyeOn = flicker(u, 4.15, "01001011");
      return {
        by: u > 4.2 ? servo(u, 4.2, 0.14, 6, 0) : by,
        head,
        hy: clamp(5 - u),
        ext: five((i) => servo(u, at(i), 0.1, 0.45, 1)),
        lit: five((i) => (u < at(i) + 0.1 ? 0 : flicker(u, at(i) + 0.1, "1011"))),
        el: eyeOn,
        er: u > 4.3 ? eyeOn : 0,
        eye: u < 4.75 ? "bar" : "calm",
        ex: u > 4.45 && u < 4.75 ? Math.sin((u - 4.45) * 21) * 7 : 0,
        core:
          0.1 +
          ((0.9 * Math.floor((u / 5.2) * 10)) / 10) *
            (noise(Math.floor(u * 18), 1) > 0.12 ? 1 : 0.6),
        iris: Math.floor(u * 8) * 15,
        tail: [3, 6, 9, 12].map((v, i) => servo(u, at(i), 0.12, v, 0)),
        led: u % 0.36 < 0.12 ? 1 : 0.2,
        vent: u > 2.4 && u < 2.9 ? 0.7 : 0,
        arm: servo(u, 3.3, 0.16, 14, 0),
      };
    },
    ev: [
      { at: 0.35, what: "clank", x: 0 },
      { at: 1.27, what: "clank", x: 1 },
      { at: 2.19, what: "clank", x: 2 },
      { at: 2.45, what: "steam" },
      { at: 3.11, what: "clank", x: 3 },
      { at: 4.03, what: "clank", x: 4 },
    ],
  },
  ready: {
    d: 2.1,
    next: "watch",
    still: 1.2,
    f: (t: number): Pose => ({
      by: moves(t, 0, [0, 0.13, 9], [0.62, 0.09, 0]),
      lL: t > 0.16 && t < 0.36 ? -Math.sin(((t - 0.16) / 0.2) * Math.PI) * 16 : 0,
      lR: t > 0.56 && t < 0.76 ? -Math.sin(((t - 0.56) / 0.2) * Math.PI) * 16 : 0,
      head: moves(t, 0, [0, 0.12, 8], [0.95, 0.09, -9], [1.7, 0.16, 0]),
      eye: t < 0.4 ? "calm" : t < 1.7 ? "ready" : "calm",
      jaw: t > 1 && t < 1.5 ? 0.25 : 0,
      vent: t > 0.8 && t < 1.6 ? 1 : 0,
      core: t > 0.8 ? 1.25 : 1,
      arm: moves(t, 0, [0.95, 0.1, -16], [1.7, 0.14, 0]),
    }),
    ev: [
      { at: 0.36, what: "stomp", x: 150 },
      { at: 0.76, what: "stomp", x: 228 },
      { at: 0.84, what: "steam" },
    ],
  },
  down: {
    d: 3.4,
    next: "off",
    still: 1.3,
    f: (t: number): Pose => ({
      by: ratchet(t, 1.1, 1.2, 0, 6, 3),
      head: ratchet(t, 0.9, 1.5, 0, 19, 4),
      hy: ratchet(t, 0.9, 1.5, 0, 5, 4),
      ext: five((i) => servo(t, 0.55 + (4 - i) * 0.3, 0.1, 1, 0.45)),
      lit: five((i) => (t < 0.5 + (4 - i) * 0.3 ? 1 : flicker(t, 0.5 + (4 - i) * 0.3, "0100"))),
      eye: t < 0.25 ? "calm" : "bar",
      el: t < 0.5 ? 1 : flicker(t, 0.5, "0100"),
      er: t < 0.46 ? 1 : 0,
      core: t < 0.8 ? 0.9 : Math.max(0.06, 0.9 - Math.floor((t - 0.8) / 0.22) * 0.12),
      tail: [3, 6, 9, 12].map((v, i) => servo(t, 1.7 + i * 0.12, 0.12, 0, v)),
      vent: t > 2.3 && t < 2.9 ? 1 : 0,
      arm: servo(t, 1.6, 0.18, 0, 14),
      led: t > 2.8 ? (t % 0.5 < 0.14 ? 1 : 0.12) : 0,
      iris: Math.floor(t * 6) * -15,
    }),
    ev: [
      { at: 2.35, what: "steam" },
      { at: 2.6, what: "stomp", x: 190 },
    ],
  },
  watch: {
    d: 9.6,
    loop: true,
    still: 0.5,
    f: (t: number): Pose => ({
      head: moves(t, 0, [1.6, 0.16, -8], [4.3, 0.12, -3], [4.5, 0.12, 5], [7.4, 0.18, 0]),
      ex: moves(t, 0, [1.44, 0.07, 7], [4.12, 0.07, -6], [7.2, 0.07, 0]),
      el: t > 2.9 && t < 3.02 ? 0 : 1,
      er: t > 2.9 && t < 3.02 ? 0 : 1,
      tail: [
        0,
        0,
        moves(t, 0, [3.2, 0.12, -7], [8, 0.12, 0]),
        moves(t, 0, [3.34, 0.12, -10], [8.14, 0.12, 0]),
      ],
      scan: t > 5.4 && t < 6.2 ? (t - 5.4) / 0.8 : -1,
      iris: Math.floor(t) * 15,
      ext: five((i) => {
        const a = 6.4 + i * 0.07;
        return t > a && t < a + 0.1 ? 0.86 : 1;
      }),
      arm: moves(t, 0, [5.2, 0.1, -8], [5.6, 0.1, 0]),
    }),
    ev: [],
  },
  work: {
    d: 3,
    loop: true,
    still: 1.15,
    f: (t: number): Pose => {
      const c = ((t % 1.5) / 1.5) * 7 - 1;
      return {
        head: moves(t, -3, [0.75, 0.09, -1], [1.5, 0.09, -5], [2.25, 0.09, -3]),
        eye: "slit",
        ex: Math.sin((t / 1.5) * Math.PI * 2) * 7,
        scan: (1 - Math.cos((t / 1.5) * Math.PI * 2)) / 2,
        lit: five((i) => 0.22 + 0.78 * clamp(1 - Math.abs(c - i) * 0.62)),
        core: 0.75 + 0.5 * clamp(1 - Math.abs(c - 5.2)),
        iris: t * 240,
        vent: t > 1.5 && t < 2.1 ? 0.65 : 0,
        arm: ratchet(t % 1.5, 0.1, 0.5, 0, -14, 3) * (t % 1.5 < 1 ? 1 : 0),
      };
    },
    ev: [{ at: 1.55, what: "steam" }],
  },
  alert: {
    d: 3.4,
    loop: true,
    still: 0.9,
    f: (t: number): Pose => ({
      head: moves(t, 4, [0.05, 0.09, -6], [0.2, 0.08, -13], [3, 0.2, 4]),
      hx: moves(t, 0, [0.05, 0.1, 8], [3, 0.2, 0]),
      eye: t < 0.05 ? "calm" : t > 3.1 ? "calm" : "wide",
      col: t < 3.1 && t > 0.05 ? AMBER : MINT,
      el: t > 1.6 && t < 1.68 ? 0 : 1,
      er: t > 1.6 && t < 1.68 ? 0 : 1,
      lR:
        t > 0.5 && t < 0.68
          ? -Math.sin(((t - 0.5) / 0.18) * Math.PI) * 15
          : t > 0.86 && t < 1.04
            ? -Math.sin(((t - 0.86) / 0.18) * Math.PI) * 15
            : 0,
      jaw: (t > 0.66 && t < 0.76) || (t > 1.02 && t < 1.12) ? 0.28 : 0,
      lit: five(() => (t > 0.05 && t < 3.1 ? (t % 0.7 < 0.42 ? 1 : 0.2) : 1)),
      core: 1.1,
      arm: moves(t, 0, [0.2, 0.1, -22], [3, 0.16, 0]),
    }),
    ev: [
      { at: 0.68, what: "stomp", x: 228 },
      { at: 1.04, what: "stomp", x: 228 },
    ],
  },
  fault: {
    d: 4.4,
    loop: true,
    still: 0.62,
    f: (t: number): Pose => {
      const up = t < 1.7 ? ratchet(t, 0.7, 0.95, 15, 3, 4) : moves(t, 3, [1.7, 0.06, 16]);
      const f = noise(Math.floor(t * 14), 2);
      return {
        by: t < 1.7 ? 4 : moves(t, 4, [1.7, 0.06, 8]),
        head: up,
        hy: 3,
        eye: "slit",
        col: CORAL,
        el: f > 0.25 ? 1 : 0.15,
        er: t % 2.2 < 0.5 ? Number(f > 0.6) : 0,
        core: f > 0.5 ? 0.7 : 0.2,
        lit: [1, 0, f > 0.4 ? 1 : 0, 0, 0],
        ext: [1, 0.6, 1, 0.5, 1],
        tail: [2, 5, 8, 9],
        arm: 10,
        iris: Math.floor(t * 3) * 20,
        led: t % 0.4 < 0.2 ? 1 : 0,
        jaw: t > 1.74 ? 0.18 : 0,
      };
    },
    ev: [
      { at: 0.55, what: "spark", x: 176, y: 134 },
      { at: 1.7, what: "spark", x: 178, y: 136 },
      { at: 1.78, what: "stomp", x: 190 },
      { at: 3.1, what: "spark", x: 240, y: 240 },
    ],
  },
  confirm: {
    d: 1.7,
    next: "watch",
    still: 0.4,
    f: (t: number): Pose => ({
      head: moves(t, 0, [0.1, 0.08, 8], [0.42, 0.09, 0]),
      eye: (t > 0.12 && t < 0.3) || (t > 0.44 && t < 0.6) ? "bar" : "calm",
      ext: five((i) => {
        const a = 0.6 + i * 0.06;
        return t > a && t < a + 0.09 ? 0.8 : 1;
      }),
      core: t > 0.1 && t < 0.5 ? 1.5 : 0.9,
      jaw: t > 0.18 && t < 0.26 ? 0.2 : 0,
    }),
    ev: [
      { at: 0.6, what: "clank", x: 0 },
      { at: 0.84, what: "clank", x: 4 },
    ],
  },
  // Two steps of it are one round: left, right, and a head that nods with each.
  walk: {
    d: STEP * 24,
    loop: true,
    still: 0.2,
    f: (t: number): Pose => {
      const k = t / STEP;
      const i = Math.floor(k);
      const f = k - i;
      const left = i % 2 === 0;
      const up = f < 0.55 ? -Math.sin((f / 0.55) * Math.PI) * 22 : 0;
      const hit = f > 0.55 ? Math.exp(-14 * (f - 0.55)) : 0;
      return {
        by: f < 0.55 ? -3 : 7 * hit,
        head: (left ? -1 : 1) * 2.5 + 4 * hit,
        hy: 2 * hit,
        lL: left ? up : 0,
        lR: left ? 0 : up,
        arm: left ? -14 * (1 - hit) : 8 * hit,
        tail: [0, 1, 2, 3].map((j) => (left ? 1 : -1) * (2 + j * 2.2) * (1 - hit * 0.5)),
        ex: 3,
        lit: five((j) => 0.35 + 0.65 * Math.max(0, 1 - Math.abs(((k * 1.5) % 7) - 1 - j) * 0.7)),
        iris: t * 120,
        core: 0.8 + 0.5 * hit,
        vent: i % 8 === 3 && f > 0.3 ? 1 : 0,
        led: f < 0.2 ? 1 : 0.2,
      };
    },
    ev: Array.from({ length: 24 }, (_, i) => ({
      at: (i + 0.55) * STEP,
      what: "stomp",
      x: i % 2 === 0 ? 150 : 228,
    })),
  },
  // Not that one: it shakes its head, twice, and its eyes go flat.
  no: {
    d: 1.5,
    next: "keys",
    still: 0.3,
    f: (t: number): Pose => ({
      head: moves(t, 0, [0.04, 0.08, 6], [1.1, 0.14, 0]),
      hx: moves(
        t,
        0,
        [0.06, 0.07, -9],
        [0.17, 0.08, 9],
        [0.3, 0.08, -9],
        [0.43, 0.08, 9],
        [0.56, 0.08, 0],
      ),
      ex: moves(
        t,
        0,
        [0.06, 0.07, -7],
        [0.17, 0.08, 7],
        [0.3, 0.08, -7],
        [0.43, 0.08, 7],
        [0.6, 0.1, 0],
      ),
      eye: t < 1.1 ? "bar" : "calm",
      col: t < 1.1 ? CORAL : MINT,
      lit: five((i) => (t < 1.1 ? Number(Math.floor(t * 9) % 2 === i % 2) : 1)),
      core: t < 1.1 ? 0.4 : 0.9,
      arm: moves(t, 0, [0.1, 0.1, 12], [1.1, 0.14, 0]),
      jaw: t > 0.06 && t < 0.16 ? 0.2 : 0,
    }),
    ev: [{ at: 0.1, what: "clank", x: 4 }],
  },
  // Attentive: it stands still and leans in, so that only what it looks at moves it.
  keys: {
    d: 6,
    loop: true,
    still: 0.5,
    f: (t: number): Pose => ({
      head: 4,
      hy: 2,
      el: t > 2.4 && t < 2.5 ? 0 : 1,
      er: t > 2.4 && t < 2.5 ? 0 : 1,
      iris: Math.floor(t * 2) * 15,
      tail: [
        0,
        0,
        moves(t, 0, [3.6, 0.12, -6], [5.2, 0.12, 0]),
        moves(t, 0, [3.7, 0.12, -9], [5.3, 0.12, 0]),
      ],
    }),
    ev: [],
  },
};
