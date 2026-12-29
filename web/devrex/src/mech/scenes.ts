// DevRex at something. A scene is what it does and what stands around it, both functions of the time
// alone; its frame is Scene.tsx's. The machine stands on a floor at y 299 and looks to the right.
import { AMBER, CORAL, MINT, clamp, five, flicker, moves, noise, ratchet, servo } from "./clips.ts";
import type { Effect, Pose } from "./clips.ts";

export type SceneName =
  | "bays"
  | "nut"
  | "lamps"
  | "pads"
  | "prompt"
  | "clock"
  | "drawer"
  | "search"
  | "press"
  | "belt"
  | "plug"
  | "signal"
  | "moon"
  | "key"
  | "ticket"
  | "devices"
  | "camera"
  | "sweep"
  | "done"
  | "handshake";

interface Scene {
  /** Its round, in seconds. */
  d: number;
  /** The moment that stands for it when motion is reduced. */
  still: number;
  pose: (t: number) => Pose;
  ev?: Effect[];
  back: (t: number) => string;
  front?: (t: number) => string;
}

const n = (x: number): string => x.toFixed(1);
const FLOOR = 299;

type Look = Record<string, string | number>;
const look = (l: Look): string =>
  Object.entries(l)
    .map(([k, v]) => ` ${k}="${typeof v === "number" ? n(v) : v}"`)
    .join("");
const box = (x: number, y: number, w: number, h: number, r: number, l: Look): string =>
  `<rect x="${n(x)}" y="${n(y)}" width="${n(Math.max(0, w))}" height="${n(Math.max(0, h))}" rx="${n(r)}"${look(l)}/>`;
const dot = (x: number, y: number, r: number, l: Look): string =>
  `<circle cx="${n(x)}" cy="${n(y)}" r="${n(Math.max(0, r))}"${look(l)}/>`;
const line = (d: string, colour: string, w = 4, more: Look = {}): string =>
  `<path d="${d}" fill="none" stroke="${colour}" stroke-width="${n(w)}" stroke-linecap="round" stroke-linejoin="round"${look(more)}/>`;
const shape = (d: string, fill: string, more: Look = {}): string =>
  `<path d="${d}" fill="${fill}"${look(more)}/>`;
const group = (l: Look, ...kids: string[]): string => `<g${look(l)}>${kids.join("")}</g>`;
const move = (x: number, y: number, r = 0, s = 1): string =>
  `translate(${n(x)} ${n(y)}) rotate(${n(r)}) scale(${s.toFixed(3)})`;

/** The page's own colours. */
const C = {
  a: "var(--cd)",
  b: "var(--c2)",
  c: "var(--c3)",
  line: "var(--gray)",
  ink: "var(--ink)",
  mint: "var(--acc)",
  lil: "var(--lil)",
  pch: "var(--pch)",
  blu: "var(--blu)",
  amb: "var(--amb)",
  cor: "var(--cor)",
} as const;

/** The floor: a hairline with ticks, and the light the reactor throws on it. */
const floor = (from = -100, to = 480): string =>
  line(`M${String(from)} ${String(FLOOR + 1)}H${String(to)}`, C.c, 3) +
  `<ellipse cx="200" cy="${String(FLOOR + 2)}" rx="96" ry="7" fill="${C.mint}" opacity=".16"/>`;

/** Between two moments, as a servo goes: 0 before, 1 after. */
const on = (t: number, at: number, d = 0.14): number => servo(t, at, d, 0, 1);
/** Comes and goes again. */
const shown = (t: number, from: number, to: number, d = 0.14): number =>
  clamp(on(t, from, d)) * (1 - clamp(on(t, to, d)));
const blink = (t: number, at: number): number => (t > at && t < at + 0.12 ? 0 : 1);
const nut = (x: number, y: number, r: number, size = 1, colour: string = C.line): string =>
  group(
    { transform: move(x, y, r, size) },
    shape("M-17 0-8.5-14.700H8.500L17 0 8.5 14.700H-8.500Z", colour),
    dot(0, 0, 7, { fill: "var(--pg)" }),
  );
const tick = (x: number, y: number, p: number, colour: string = C.mint, s = 1): string =>
  p <= 0
    ? ""
    : line(
        `M${n(x - 8 * s)} ${n(y)}l${n(6 * s)} ${n(6 * s)} ${n(11 * s)}-${n(12 * s)}`,
        colour,
        4 * s,
        {
          pathLength: 1,
          "stroke-dasharray": `${clamp(p).toFixed(2)} 2`,
        },
      );

/** A place where a session would stand: a frame of dashes, and what lights up in it. */
const bay = (x: number, lit: number, card: number): string =>
  group(
    { transform: move(x, 0) },
    box(0, 128, 74, 171, 14, {
      fill: C.a,
      stroke: lit > 0.05 ? C.mint : C.c,
      "stroke-width": 3,
      "stroke-dasharray": lit > 0.5 ? "none" : "9 8",
    }),
    line("M37 203v22M26 214h22", lit > 0.4 ? C.mint : C.line, 4, { opacity: 1 - card }),
    group(
      { transform: `translate(0 ${n(40 * (1 - card))})`, opacity: card },
      box(9, 141, 56, 34, 8, { fill: C.c }),
      box(16, 149, 30, 5, 2.5, { fill: C.mint }),
      box(16, 159, 40, 4, 2, { fill: C.line }),
      box(9, 183, 56, 4, 2, { fill: C.c }),
      box(9, 193, 40, 4, 2, { fill: C.c }),
    ),
    dot(37, 286, 4, { fill: lit > 0.3 ? C.mint : C.line }),
  );

/** A page of paper, `far` out of its slot, with as many of its lines as were printed. */
const sheet = (x: number, y: number, r: number, printed: number): string =>
  group(
    { transform: move(x, y, r) },
    box(-34, -46, 68, 92, 7, { fill: C.ink }),
    ...[0, 1, 2, 3, 4].map((i) =>
      box(
        -24,
        -34 + i * 15,
        (i === 0 ? 30 : ([0, 46, 38, 48, 26][i] ?? 40)) * clamp(printed - i),
        i === 0 ? 7 : 5,
        2,
        {
          fill: i === 0 ? "#1fa98a" : "#8b94b8",
        },
      ),
    ),
  );

const face = (kind: number, x: number, y: number, s: number, l: Look): string => {
  const colour = [C.pch, C.blu, C.lil][kind] ?? C.pch;
  const art = [
    "M-9-9 9 9M9-9-9 9M0-12V12M-12 0H12",
    "M-9-5-3 0-9 5M0 6H9",
    "M-8-10H8V10H-8ZM-3-4H3V5H-3Z",
  ][kind];
  return group(
    { transform: move(x, y, 0, s), ...l },
    box(-22, -22, 44, 44, 14, { fill: colour }),
    line(art ?? "", "#14182e", 3.5),
  );
};

export const SCENES: Record<SceneName, Scene> = {
  // No sessions: three empty bays, and it knocks on them one after another.
  bays: {
    d: 7.2,
    still: 0.95,
    pose: (t) => {
      const u = t % 2.4;
      return {
        head: moves(u, 0, [0.2, 0.12, -4], [0.55, 0.08, 5], [1.7, 0.16, 0]),
        ex: moves(t, -7, [2.3, 0.1, 7], [4.7, 0.1, 9], [7, 0.1, -7]),
        lR: u > 0.45 && u < 0.65 ? -Math.sin(((u - 0.45) / 0.2) * Math.PI) * 17 : 0,
        arm: moves(u, 0, [0.4, 0.1, -18], [1.6, 0.14, 0]),
        el: blink(t, 3.4),
        er: blink(t, 3.4),
        core: u > 0.65 && u < 1.5 ? 1.2 : 0.8,
        lit: five((i) => (u > 0.65 + i * 0.05 && u < 0.85 + i * 0.05 ? 1 : 0.45)),
        tail: [0, 0, u > 1.8 && u < 2 ? -6 : 0, u > 1.85 && u < 2.05 ? -9 : 0],
      };
    },
    ev: [0, 1, 2].map((i) => ({ at: i * 2.4 + 0.65, what: "stomp", x: 228 })),
    back: (t) =>
      floor() +
      [0, 1, 2]
        .map((i) => {
          const u = t - i * 2.4;
          return bay([-92, 316, 400][i] ?? 0, shown(u, 0.7, 2.2), shown(u, 0.9, 1.9, 0.18));
        })
        .join(""),
  },
  // Nothing runs: it passes the time with a nut.
  nut: {
    d: 6,
    still: 0.4,
    pose: (t) => {
      const kick = (at: number): number =>
        t > at && t < at + 0.22 ? -Math.sin(((t - at) / 0.22) * Math.PI) * 14 : 0;
      const x = rolls(t);
      return {
        lR: kick(0.3) + kick(3.3),
        ex: clamp((x - 330) / 90, -0.6, 1) * 9,
        head: moves(t, 3, [0.5, 0.2, -2], [1.7, 0.2, 5], [3.5, 0.2, -2], [4.7, 0.2, 3]),
        el: blink(t, 5.4),
        er: blink(t, 5.4),
        arm: moves(t, 0, [0.3, 0.1, 10], [0.7, 0.1, 0], [3.3, 0.1, 10], [3.7, 0.1, 0]),
        lit: five(() => 0.4),
        core: 0.7,
      };
    },
    ev: [
      { at: 0.42, what: "clank", x: -1 },
      { at: 3.42, what: "clank", x: -1 },
    ],
    back: (t) =>
      floor() +
      box(446, 236, 14, 63, 6, { fill: C.c }) +
      box(440, 226, 26, 14, 7, { fill: rolls(t) > 424 ? C.mint : C.line }),
    front: (t) => nut(rolls(t), FLOOR - 15, (rolls(t) - 262) * 3.4, 1, C.pch),
  },
  // Nobody needs its user: every lamp on the board is mint, and it nods at each.
  lamps: {
    d: 6,
    still: 5.6,
    pose: (t) => {
      const i = Math.min(4, Math.floor(t / 0.9));
      const u = t - i * 0.9;
      const nod = t < 4.5;
      return {
        head: nod
          ? moves(u, 0, [0.3, 0.07, 7], [0.5, 0.08, 0])
          : moves(t, 0, [4.6, 0.1, -8], [5.7, 0.14, 0]),
        ex: 4 + (i - 2) * 1.6,
        eye: nod ? (u > 0.32 && u < 0.5 ? "bar" : "calm") : t < 5.7 ? "ready" : "calm",
        core: 0.9 + (nod && u > 0.3 && u < 0.5 ? 0.4 : 0),
        lit: five((k) => (k <= i ? 1 : 0.25)),
        vent: t > 4.8 && t < 5.4 ? 0.8 : 0,
      };
    },
    ev: [{ at: 4.85, what: "steam" }],
    back: (t) =>
      floor() +
      line("M398 299V212", C.c, 8) +
      box(322, 92, 152, 122, 18, { fill: C.a, stroke: C.c, "stroke-width": 3 }) +
      [0, 1, 2, 3, 4]
        .map((i) => {
          const x = [350, 398, 446, 374, 422][i] ?? 0;
          const y = i < 3 ? 126 : 176;
          const p = on(t, i * 0.9 + 0.36, 0.16) * (t > 5.85 ? 0 : 1);
          return (
            dot(x, y, 17, { fill: C.c }) +
            dot(x, y, 17 * clamp(p), { fill: C.mint }) +
            tick(x - 1, y + 1, p, "var(--pg)", 0.85) +
            dot(x, y, 17 + 16 * clamp((t - i * 0.9 - 0.36) / 0.5), {
              fill: "none",
              stroke: C.mint,
              "stroke-width": 2,
              opacity: t < i * 0.9 + 0.36 ? 0 : 1 - clamp((t - i * 0.9 - 0.36) / 0.5),
            })
          );
        })
        .join(""),
  },
  // No agent runs: three pads that wait, and one of the three looks in on each of them.
  pads: {
    d: 6.6,
    still: 0.9,
    pose: (t) => ({
      head: moves(t, 2, [0.4, 0.14, -6], [2.6, 0.14, 0], [4.8, 0.14, -4]),
      ex: moves(t, 4, [0.3, 0.1, 5], [2.5, 0.1, 7], [4.7, 0.1, 9]),
      el: blink(t, 3.6),
      er: blink(t, 3.6),
      tail: [
        0,
        0,
        moves(t, 0, [1.4, 0.1, -7], [3.8, 0.1, 0]),
        moves(t, 0, [1.5, 0.1, -11], [3.9, 0.1, 0]),
      ],
      core: 0.9,
      iris: Math.floor(t * 3) * 12,
    }),
    back: (t) =>
      floor() +
      [0, 1, 2]
        .map((i) => {
          const x = [-62, 350, 430][i] ?? 0;
          const u = t - i * 2.2;
          const p = shown(u, 0.4, 2, 0.18);
          return (
            shape(`M${n(x - 26)} 296l-14-150h80l-14 150Z`, C.mint, { opacity: 0.12 * p }) +
            box(x - 32, 284, 64, 15, 7, { fill: p > 0.3 ? C.mint : C.c }) +
            box(x - 22, 196 - 4 * Math.sin(u * 2.4) * p, 44, 44, 14, {
              fill: "none",
              stroke: C.line,
              "stroke-width": 3,
              "stroke-dasharray": "7 7",
              opacity: 1 - p,
            }) +
            face(i, x, 218 - 6 * Math.sin(u * 2.4) * p, 0.8 + 0.2 * p, { opacity: p })
          );
        })
        .join(""),
  },
  // No terminal is open: it tries one, and takes back what it typed.
  prompt: {
    d: 6.4,
    still: 2.6,
    pose: (t) => ({
      ex: 5 + 3 * clamp(typed(t) / 9),
      head: moves(t, 2, [0.4, 0.12, -3], [3.2, 0.1, 6], [4, 0.1, 2]),
      eye: t > 0.5 && t < 3 ? "slit" : "calm",
      arm: t > 0.5 && t < 2.4 ? (Math.floor(t * 9) % 2 === 0 ? -14 : -4) : 0,
      el: blink(t, 5.2),
      er: blink(t, 5.2),
      core: 0.9,
      lit: five((i) => (t > 0.5 && t < 2.4 ? (Math.floor(t * 9) % 5 === i ? 1 : 0.35) : 0.6)),
    }),
    back: (t) =>
      floor() +
      line("M398 299V250", C.c, 8) +
      box(314, 84, 168, 168, 16, { fill: "#090c1a", stroke: C.c, "stroke-width": 3 }) +
      [0, 1, 2]
        .map((i) => dot(332 + i * 13, 102, 4, { fill: [C.cor, C.amb, C.mint][i] ?? C.line }))
        .join("") +
      line("M334 138l9 8-9 8", MINT, 4) +
      box(352, 140, 11 * typed(t), 9, 3, { fill: "#dbe3f5" }) +
      box(356 + 11 * typed(t), 136, 10, 18, 2, {
        fill: MINT,
        opacity: t > 0.5 && t < 4.4 ? 1 : Math.floor(t * 2) % 2,
      }) +
      (t > 2.7 && t < 3.6
        ? box(334, 168, 92, 7, 3, { fill: CORAL }) +
          box(334, 184, 60, 7, 3, { fill: CORAL, opacity: 0.5 })
        : ""),
  },
  // Nothing is planned: it watches a clock, and the clock does not care.
  clock: {
    d: 8,
    still: 0.5,
    pose: (t) => ({
      head: moves(t, 0, [0.9, 0.12, -7], [3.9, 0.12, 0], [5, 0.1, -8], [7.4, 0.14, 0]),
      ex: 6,
      tail: [0, 0, Math.floor(t) % 2 === 0 ? -5 : 0, Math.floor(t) % 2 === 0 ? -9 : 0],
      lL: t % 1 < 0.16 && t > 4.9 ? -8 * Math.sin(((t % 1) / 0.16) * Math.PI) : 0,
      el: blink(t, 2.95),
      er: blink(t, 2.95),
      core: t % 1 < 0.2 ? 1.1 : 0.8,
      lit: five((i) => (Math.floor(t) % 5 === i ? 1 : 0.3)),
    }),
    back: (t) => {
      const s = Math.floor(t) * 45 + servo(t % 1, 0, 0.12, -45, 0);
      return (
        floor() +
        line("M398 299V226", C.c, 9) +
        box(360, 290, 76, 9, 4, { fill: C.c }) +
        dot(398, 152, 74, { fill: C.a, stroke: C.c, "stroke-width": 6 }) +
        Array.from({ length: 12 }, (_, i) => {
          const a = (i * Math.PI) / 6;
          return dot(398 + Math.sin(a) * 58, 152 - Math.cos(a) * 58, i % 3 === 0 ? 4 : 2.2, {
            fill: C.line,
          });
        }).join("") +
        group(
          { transform: `rotate(${n(-50 + t * 1.2)} 398 152)` },
          line("M398 152V118", C.ink, 7),
        ) +
        group({ transform: `rotate(${n(120 + t * 4)} 398 152)` }, line("M398 152V104", C.ink, 5)) +
        group({ transform: `rotate(${n(s)} 398 152)` }, line("M398 166V98", C.mint, 3)) +
        dot(398, 152, 6, { fill: C.mint })
      );
    },
  },
  // Nothing was closed yet: the drawer for it is empty, but for a spring.
  drawer: {
    d: 6.4,
    still: 2,
    pose: (t) => ({
      head: moves(t, 0, [0.9, 0.12, 9], [1.72, 0.07, -12], [2.8, 0.16, 4], [4.6, 0.12, 0]),
      hx: moves(t, 0, [0.9, 0.12, 9], [1.72, 0.07, -4], [2.8, 0.2, 0]),
      ex: t > 1.7 && t < 2.8 ? 3 : 8,
      eye: t > 1.72 && t < 2.7 ? "wide" : "calm",
      col: t > 1.72 && t < 2.7 ? AMBER : MINT,
      jaw: t > 1.72 && t < 2.1 ? 0.3 : 0,
      arm: moves(t, 0, [0.4, 0.12, -20], [1.72, 0.08, 14], [2.8, 0.14, 0]),
      el: blink(t, 5.4),
      er: blink(t, 5.4),
      lit: five(() => (t > 1.72 && t < 2.7 ? Math.floor(t * 12) % 2 : 0.7)),
    }),
    ev: [{ at: 1.74, what: "clank", x: 4 }],
    back: (t) => {
      const out = ratchet(t, 0.5, 0.5, 0, 1, 3) * (1 - clamp(on(t, 4.4, 0.16)));
      const g = clamp((t - 1.7) / 1.5);
      const y = 150 - Math.sin(g * Math.PI) * 120;
      return (
        floor() +
        box(336, 92, 128, 207, 14, { fill: C.a, stroke: C.c, "stroke-width": 3 }) +
        [0, 1, 2]
          .map((i) => {
            const far = i === 0 ? out * 26 : 0;
            return (
              box(346 - far, 106 + i * 64, 108, 54, 9, { fill: i === 0 ? C.c : C.b }) +
              box(384 - far, 128 + i * 64, 32, 7, 3.5, { fill: C.line }) +
              box(386 - far, 114 + i * 64, 28, 8, 2, { fill: C.a })
            );
          })
          .join("") +
        (g > 0 && g < 1
          ? group(
              { transform: move(372 - g * 60, y, g * 300) },
              line("M-6-18 6-14-6-9 6-4-6 1 6 6-6 11 6 16", C.lil, 4),
            )
          : "")
      );
    },
  },
  // Nothing matches: the light of its eyes goes over cards that turn up blank.
  search: {
    d: 6.4,
    still: 2.2,
    pose: (t) => ({
      head: sweep(t) * 9 - 3,
      eye: t < 4.4 ? "slit" : t < 5.2 ? "wide" : "calm",
      ex: 6,
      scan: t < 4.4 ? (t / 1.1) % 1 : -1,
      tail: [0, 0, t > 4.4 && t < 5 ? -7 : 0, t > 4.4 && t < 5 ? -11 : 0],
      hx: moves(t, 0, [4.5, 0.08, -5], [4.64, 0.08, 5], [4.78, 0.08, 0]),
      lit: five((i) =>
        t < 4.4 ? 0.3 + 0.7 * clamp(1 - Math.abs(((t * 4) % 7) - 1 - i) * 0.7) : 0.8,
      ),
    }),
    back: (t) => {
      const y = 97 + sweep(t) * 74;
      const lit = t < 4.4 ? 1 : 0;
      return (
        floor() +
        [0, 1, 2, 3]
          .map((i) => {
            const cy = 74 + i * 56;
            const near = lit * clamp(1 - Math.abs(cy + 21 - (y + 20)) / 42);
            return (
              box(356, cy, 112, 44, 10, {
                fill: near > 0.4 ? C.c : C.a,
                stroke: C.c,
                "stroke-width": 3,
                "stroke-dasharray": "8 7",
              }) +
              line(`M405 ${n(cy + 17)}q0-7 7-7t7 6q0 5-7 8v2M412 ${n(cy + 33)}v.5`, C.mint, 3.5, {
                opacity: near,
              })
            );
          })
          .join("") +
        shape(`M286 92L470 ${n(y - 12)}V${n(y + 42)}L286 104Z`, MINT, { opacity: 0.2 * lit })
      );
    },
  },
  // No artifacts: a page comes out of the press at its feet, line by line, and goes up.
  press: {
    d: 6.8,
    still: 3.3,
    pose: (t) => ({
      head: moves(t, 4, [0.5, 0.12, 8], [3.6, 0.12, -9], [5.6, 0.16, 4]),
      ex: 6,
      eye: t > 0.6 && t < 3.4 ? "slit" : t < 5.4 ? "ready" : "calm",
      arm: t > 0.6 && t < 3.4 ? ratchet(t % 0.55, 0, 0.3, 0, -16, 2) : 0,
      core: t > 0.6 && t < 3.4 ? 0.8 + 0.4 * (Math.floor(t * 8) % 2) : 1,
      vent: t > 3.5 && t < 4.2 ? 1 : 0,
      lit: five((i) => clamp((t - 0.6) / 0.55 - i) + (t > 5.8 ? -1 : 0)),
      by: t > 0.6 && t < 3.4 ? (Math.floor(t * 14) % 2) * 0.8 : 0,
    }),
    ev: [{ at: 3.55, what: "steam" }],
    back: (t) => {
      const p = clamp((t - 0.6) / 2.8);
      const up = clamp((t - 3.7) / 2.2);
      return (
        floor() +
        (t > 0.5 && up < 1
          ? group(
              { opacity: 1 - up * up },
              sheet(
                400 + Math.sin(up * 6) * 16,
                262 - p * 78 - up * 190,
                Math.sin(up * 7) * 9,
                p * 5,
              ),
            )
          : "") +
        box(340, 236, 120, 63, 14, { fill: C.a, stroke: C.c, "stroke-width": 3 }) +
        box(356, 246, 88, 8, 4, { fill: C.c }) +
        [0, 1, 2]
          .map((i) =>
            dot(362 + i * 18, 278, 5, {
              fill: t > 0.6 && t < 3.4 && Math.floor(t * 6) % 3 === i ? C.mint : C.c,
            }),
          )
          .join("")
      );
    },
  },
  // No repositories: crates go by on a belt, it looks into each, and each is empty.
  belt: {
    d: 6.6,
    still: 1.2,
    pose: (t) => {
      const u = t % 2.2;
      return {
        head: moves(u, 0, [0.6, 0.12, 8], [1.5, 0.12, 0]),
        ex: 4,
        eye: u > 0.6 && u < 1.5 ? "slit" : "calm",
        scan: u > 0.7 && u < 1.4 ? (u - 0.7) / 0.7 : -1,
        arm: moves(u, 0, [1.5, 0.1, -16], [1.9, 0.12, 0]),
        lit: five((i) => (u > 0.7 + i * 0.1 && u < 1 + i * 0.1 ? 1 : 0.3)),
      };
    },
    back: (t) => {
      const far = (Math.floor(t / 2.2) + clamp((t % 2.2) / 0.55) ** 0.8) * 150;
      return (
        floor() +
        [-1, 0, 1, 2]
          .map((i) => {
            const x = 330 + i * 150 + (far % 150) - 150;
            const o = clamp((x + 60) / 40) * clamp((520 - x) / 60);
            return group(
              { transform: `translate(${n(x)} 0)`, opacity: o },
              box(0, 200, 74, 58, 9, { fill: C.a, stroke: C.c, "stroke-width": 3 }),
              line("M10 200v58M64 200v58M10 229h54", C.c, 3),
            );
          })
          .join("") +
        box(292, 260, 190, 14, 7, { fill: C.c }) +
        Array.from({ length: 7 }, (_, i) =>
          group(
            { transform: `rotate(${n(far * 4)} ${n(306 + i * 27)} 280)` },
            dot(306 + i * 27, 280, 8, { fill: C.line }),
            line(`M${n(306 + i * 27 - 4)} 280h8`, "var(--pg)", 3),
          ),
        ).join("")
      );
    },
  },
  // Not connected: the plug hangs beside its socket.
  plug: {
    d: 6,
    still: 0.6,
    pose: (t) => ({
      head: moves(t, 0, [1, 0.12, -9], [2.4, 0.08, 6], [3.2, 0.12, -2], [5.4, 0.14, 0]),
      ex: 5 + 4 * Math.sin(t * 2.1),
      eye: t > 2.4 && t < 3 ? "wide" : "calm",
      col: t > 2.4 && t < 3 ? AMBER : MINT,
      arm: moves(t, 0, [2.2, 0.1, -20], [2.7, 0.1, 0]),
      el: blink(t, 4.6),
      er: blink(t, 4.6),
      lit: five((i) => (t > 2.4 && t < 3 ? noise(Math.floor(t * 18), i) : 0.4)),
      core: 0.7,
    }),
    ev: [{ at: 2.4, what: "spark", x: 420, y: 196 }],
    back: (t) => {
      const swing = Math.sin(t * 2.1) * 13 * (t > 2.3 && t < 3 ? 1.5 : 1);
      const lit = t > 2.4 && t < 3 ? flicker(t, 2.4, "1010010") : 0;
      return (
        floor() +
        box(420, 162, 56, 74, 14, {
          fill: C.a,
          stroke: lit > 0 ? C.mint : C.c,
          "stroke-width": 3,
        }) +
        dot(440, 192, 5, { fill: C.line }) +
        dot(456, 192, 5, { fill: C.line }) +
        box(444, 212, 8, 8, 4, { fill: lit > 0 ? C.mint : C.cor }) +
        group(
          { transform: `rotate(${n(swing)} 366 -70)` },
          line("M366-70V150", C.lil, 7),
          box(348, 148, 36, 44, 9, { fill: C.lil }),
          line("M358 192v14M374 192v14", C.ink, 5),
        )
      );
    },
  },
  // No signal: its fins send, nobody answers.
  signal: {
    d: 5.2,
    still: 1.4,
    pose: (t) => ({
      head: moves(t, 0, [0.4, 0.14, -13], [2.5, 0.12, -6], [3.4, 0.12, -15], [4.8, 0.14, 0]),
      ex: 4,
      col: AMBER,
      lit: five((i) => clamp(1 - Math.abs(((t * 1.6) % 2) * 3.4 - i) * 0.6)),
      ext: five((i) => (t > 0.5 + i * 0.06 && t < 4.6 ? 1.12 : 1)),
      core: 0.6,
      tail: [0, 0, Math.sin(t * 5) > 0.7 ? -4 : 0, Math.sin(t * 5) > 0.7 ? -7 : 0],
      el: blink(t, 3),
      er: blink(t, 3),
    }),
    back: (t) =>
      floor() +
      [0, 1, 2, 3]
        .map((i) => {
          const p = ((t + i * 0.65) % 2.6) / 2.6;
          return line(
            `M${n(150 - 40 * p - 26)} ${n(36 - 96 * p)}A${n(40 + 130 * p)} ${n(40 + 130 * p)} 0 0 1 ${n(150 + 60 * p + 30)} ${n(20 - 80 * p)}`,
            AMBER,
            5 * (1 - p) + 1,
            { opacity: (1 - p) * 0.85 * (p < 0.08 ? p / 0.08 : 1) },
          );
        })
        .join("") +
      [0, 1, 2, 3]
        .map((i) =>
          box(372 + i * 25, 250 - i * 26, 17, 49 + i * 26, 6, {
            fill: i === Math.floor((t * 2) % 5) ? AMBER : C.c,
            opacity: i === Math.floor((t * 2) % 5) ? 0.75 : 1,
          }),
        )
        .join("") +
      line("M362 176L474 300", C.cor, 6),
  },
  // Asleep, under a moon.
  moon: {
    d: 8,
    still: 1,
    pose: (t) => ({
      by: 6,
      head: 19,
      hy: 5,
      ext: five(() => 0.45),
      lit: five(() => 0),
      el: 0,
      er: 0,
      core: 0.1 + 0.06 * (Math.floor(t) % 2),
      tail: [3, 6, 9, 12],
      led: t % 2 < 0.14 ? 1 : 0.12,
      arm: 14,
    }),
    back: (t) =>
      floor() +
      shape("M430 34a52 52 0 1 0 34 88 44 44 0 1 1-34-88Z", C.amb) +
      Array.from({ length: 14 }, (_, i) => {
        const x = -90 + noise(i, 1) * 560;
        const y = -50 + noise(i, 5) * 150;
        const lit = Math.floor(t * 1.5 + noise(i, 9) * 9) % 5 === 0;
        return shape("M0-6 1.5-1.5 6 0 1.5 1.5 0 6-1.5 1.5-6 0-1.5-1.500Z", C.lil, {
          transform: move(x, y, 0, lit ? 1.4 : 0.7),
          opacity: lit ? 1 : 0.4,
        });
      }).join("") +
      [0, 1, 2]
        .map((i) => {
          const p = ((t + i * 1.33) % 4) / 4;
          const q = Math.floor(p * 8) / 8;
          return line("M-8-9H8L-8 9H8", C.blu, 4.5, {
            transform: move(300 + q * 70, 84 - q * 110, 0, 0.6 + q * 0.8),
            opacity: p < 0.05 || p > 0.92 ? 0 : 1 - q * 0.7,
          });
        })
        .join(""),
  },
  // A passkey: a key turns in the light of its eyes, and a finger's lines are read.
  key: {
    d: 6,
    still: 3.6,
    pose: (t) => ({
      head: moves(t, 2, [0.4, 0.12, -4], [3.4, 0.08, 7], [3.7, 0.1, -3]),
      ex: 7,
      eye: t < 3.3 ? "slit" : t < 4.8 ? "ready" : "calm",
      scan: t < 3.3 ? (t / 1.1) % 1 : -1,
      core: t > 3.3 ? 1.3 : 0.9,
      lit: five((i) => (t < 3.3 ? clamp(t / 0.6 - i) : 1)),
      arm: moves(t, 0, [3.4, 0.1, -16], [5, 0.14, 0]),
    }),
    ev: [{ at: 3.4, what: "clank", x: 4 }],
    back: (t) => {
      const p = clamp(t / 3.2);
      const ok = on(t, 3.35, 0.16) * (t > 5.8 ? 0 : 1);
      return (
        floor() +
        shape("M286 92L352 40V222L286 104Z", MINT, { opacity: 0.16 }) +
        dot(402, 132, 78, { fill: C.a, stroke: C.c, "stroke-width": 5 }) +
        dot(402, 132, 78, {
          fill: "none",
          stroke: C.mint,
          "stroke-width": 6,
          pathLength: 100,
          "stroke-dasharray": `${n(100 * p)} 200`,
          "stroke-linecap": "round",
          transform: "rotate(-90 402 132)",
        }) +
        [14, 26, 38, 50]
          .map((r, i) =>
            line(
              `M${n(402 - r)} ${n(146 + i * 3)}V132a${String(r)} ${String(r)} 0 0 1 ${String(2 * r)} 0V${n(150 + i * 4)}`,
              p * 4 > i ? C.mint : C.line,
              5,
              { opacity: 1 - clamp(ok) },
            ),
          )
          .join("") +
        tick(394, 134, ok, C.mint, 3)
      );
    },
  },
  // No tokens: the machine for tickets has given none yet, and shows how it would.
  ticket: {
    d: 6,
    still: 2.6,
    pose: (t) => ({
      head: moves(t, 0, [0.6, 0.12, 5], [3, 0.1, -6], [5, 0.14, 0]),
      ex: 7,
      arm: moves(t, 0, [0.6, 0.1, -20], [0.9, 0.1, 0], [3, 0.1, -14], [5, 0.12, 0]),
      el: blink(t, 4.2),
      er: blink(t, 4.2),
      core: t > 0.7 && t < 2.6 ? 1.2 : 0.8,
      lit: five((i) => (t > 0.7 + i * 0.3 && t < 3.2 ? 1 : 0.35)),
    }),
    ev: [{ at: 0.72, what: "clank", x: -1 }],
    back: (t) => {
      const out = ratchet(t, 0.8, 1.7, 0, 1, 6);
      const off = clamp((t - 3) / 1.2);
      return (
        floor() +
        box(376, 72, 100, 228, 18, { fill: C.a, stroke: C.c, "stroke-width": 3 }) +
        box(392, 92, 68, 40, 8, { fill: C.b }) +
        line("M404 112h8M418 112h8M432 112h8M446 112h4", C.mint, 5) +
        dot(426, 254, 13, { fill: t > 0.68 && t < 1 ? C.mint : C.c }) +
        box(388, 164, 76, 12, 6, { fill: C.c }) +
        group(
          {
            transform: `translate(${n(-out * 62 - off * 40)} ${n(off * 96)}) rotate(${n(-off * 24)} 380 170)`,
            opacity: 1 - off,
          },
          box(388, 151, 84 * clamp(out * 1.6), 38, 6, { fill: C.mint }),
          line("M398 170h7M412 170h26", "#0b1a17", 5, { opacity: clamp(out * 1.6 - 0.4) }),
        )
      );
    },
  },
  // Its user's devices: it speaks with each of them.
  devices: {
    d: 5.4,
    still: 1,
    pose: (t) => ({
      head: moves(t, 0, [0.4, 0.12, -5], [2.9, 0.12, 3], [5, 0.12, 0]),
      ex: moves(t, 6, [2.8, 0.1, 9], [5.2, 0.1, 6]),
      el: blink(t, 2.4),
      er: blink(t, 2.4),
      lit: five((i) => (Math.floor(t * 5) % 5 === i ? 1 : 0.4)),
      core: 0.9,
    }),
    back: (t) => {
      const beam = (x: number, y: number, at: number): string => {
        const p = clamp(((t - at) % 1.35) / 1.1);
        return t < at || t > at + 2.7
          ? ""
          : dot(292 + (x - 292) * p, 98 + (y - 98) * p, 5, {
              fill: C.mint,
              opacity: p < 1 ? 1 : 0,
            });
      };
      return (
        floor() +
        box(330, 178, 126, 82, 10, {
          fill: C.b,
          stroke: t < 2.7 ? C.mint : C.c,
          "stroke-width": 4,
        }) +
        shape("M314 262h158l10 24H304Z", C.c) +
        box(350, 196, 60, 7, 3, { fill: C.line }) +
        box(350, 211, 84, 7, 3, { fill: C.c }) +
        box(350, 226, 44, 7, 3, { fill: C.c }) +
        box(414, 40, 58, 108, 13, {
          fill: C.b,
          stroke: t > 2.7 ? C.mint : C.c,
          "stroke-width": 4,
        }) +
        box(433, 48, 20, 5, 2.5, { fill: C.c }) +
        box(425, 66, 36, 6, 3, { fill: C.line }) +
        box(425, 80, 26, 6, 3, { fill: C.c }) +
        beam(392, 216, 0.1) +
        beam(442, 94, 2.7)
      );
    },
  },
  // No pictures yet: it stands for one itself.
  camera: {
    d: 5,
    still: 2.6,
    pose: (t) => ({
      head: moves(t, 0, [0.5, 0.1, -9], [3.4, 0.14, 0]),
      ex: 6,
      eye: t > 0.6 && t < 3.3 ? "ready" : "calm",
      jaw: t > 1.8 && t < 3.3 ? 0.25 : 0,
      arm: moves(t, 0, [0.6, 0.1, -24], [3.4, 0.14, 0]),
      tail: [
        0,
        moves(t, 0, [0.6, 0.12, -6], [3.4, 0.12, 0]),
        moves(t, 0, [0.7, 0.12, -9], [3.5, 0.12, 0]),
        0,
      ],
      el: blink(t, 2.44),
      er: blink(t, 2.44),
      core: t > 2.35 && t < 2.6 ? 1.5 : 0.9,
    }),
    back: (t) =>
      floor() +
      line("M420 190L390 299M420 190L450 299M420 190V299", C.line, 6) +
      box(370, 116, 100, 74, 15, { fill: C.b, stroke: C.c, "stroke-width": 3 }) +
      box(398, 100, 44, 20, 7, { fill: C.c }) +
      dot(398, 152, 25, { fill: C.c }) +
      dot(398, 152, 15, { fill: "#090c1a" }) +
      dot(393, 147, 4, { fill: C.mint }) +
      dot(456, 132, 5, {
        fill: t > 1.2 && Math.floor(t * 4) % 2 === 0 && t < 2.3 ? C.cor : C.line,
      }),
    front: (t) =>
      t > 2.35 && t < 2.75
        ? box(-110, -64, 600, 390, 0, { fill: "#fff", opacity: 0.85 * (1 - (t - 2.35) / 0.4) })
        : "",
  },
  // Nothing is left over: the floor is swept.
  sweep: {
    d: 5,
    still: 1,
    pose: (t) => {
      const u = t % 1.25;
      return {
        head: 6 + 3 * Math.sin(u * 5),
        ex: 5,
        arm: Math.sin((u / 1.25) * Math.PI * 2) * 18,
        hx: Math.sin((u / 1.25) * Math.PI * 2) * 4,
        eye: "calm",
        core: 0.9,
        lit: five((i) => (Math.floor(t * 4) % 5 === i ? 1 : 0.5)),
      };
    },
    back: (t) => {
      const x = Math.sin(((t % 1.25) / 1.25) * Math.PI * 2) * 34;
      return (
        floor() +
        Array.from({ length: 7 }, (_, i) => {
          const p = (t / 5 + i / 7) % 1;
          return nut(
            330 + p * 150,
            292 - Math.abs(Math.sin(p * 22)) * 22,
            p * 700,
            0.34,
            [C.pch, C.lil, C.blu][i % 3],
          );
        }).join("") +
        line(`M262 190L${n(346 + x)} 268`, C.line, 8) +
        shape(`M${n(326 + x)} 262l38 8 18 29h-70Z`, C.amb) +
        line(`M${n(332 + x)} 284v14M${n(346 + x)} 284v14M${n(360 + x)} 284v14`, "var(--pg)", 3)
      );
    },
  },
  // It worked: a roar, and what shines flies about.
  done: {
    d: 4.6,
    still: 1.2,
    pose: (t) => ({
      by: moves(t, 0, [0.1, 0.1, 8], [0.5, 0.09, 0]),
      head: moves(t, 0, [0.1, 0.1, 9], [0.5, 0.09, -14], [2.2, 0.16, -4], [4.2, 0.14, 0]),
      jaw: t > 0.55 && t < 1.9 ? 0.75 + 0.15 * Math.sin(t * 60) : 0,
      eye: t > 0.5 && t < 3.4 ? "ready" : "calm",
      lL: t > 2.3 && t < 2.5 ? -Math.sin(((t - 2.3) / 0.2) * Math.PI) * 16 : 0,
      lR: t > 2.65 && t < 2.85 ? -Math.sin(((t - 2.65) / 0.2) * Math.PI) * 16 : 0,
      arm: moves(t, 0, [0.5, 0.1, -26], [3.4, 0.14, 0]),
      core: t > 0.5 && t < 2 ? 1.5 : 1,
      vent: t > 0.7 && t < 1.5 ? 1 : 0,
      hx: t > 0.55 && t < 1.9 ? Math.sin(t * 75) * 1.6 : 0,
    }),
    ev: [
      { at: 0.75, what: "steam" },
      { at: 2.5, what: "stomp", x: 150 },
      { at: 2.85, what: "stomp", x: 228 },
    ],
    back: (t) =>
      floor() +
      [0, 1, 2]
        .map((i) => {
          const p = clamp((t - 0.6 - i * 0.28) / 0.9);
          return p <= 0 || p >= 1
            ? ""
            : Array.from({ length: 11 }, (_, k) => {
                const a = -0.9 + k * 0.18;
                const r = 60 + p * 150;
                return line(
                  `M${n(290 + Math.cos(a) * r)} ${n(110 + Math.sin(a) * r)}l${n(Math.cos(a) * 16)} ${n(Math.sin(a) * 16)}`,
                  C.mint,
                  6 * (1 - p) + 1,
                );
              }).join("");
        })
        .join(""),
    front: (t) =>
      Array.from({ length: 26 }, (_, i) => {
        const p = clamp((t - 0.62 - noise(i, 2) * 0.25) / 2.6);
        if (p <= 0 || p >= 1) return "";
        const a = -2.6 + noise(i, 3) * 2.1;
        const v = 190 + noise(i, 4) * 210;
        const x = 270 + Math.cos(a) * v * p;
        const y = 120 + Math.sin(a) * v * p + 330 * p * p;
        const colour = [C.mint, C.lil, C.pch, C.amb, C.blu][i % 5] ?? C.mint;
        return i % 3 === 0
          ? nut(x, y, p * 900, 0.42, colour)
          : box(-6, -3, 12, 6, 2, {
              fill: colour,
              transform: move(x, y, p * 800 + i * 40),
              opacity: 1 - p * p,
            });
      }).join(""),
  },
  // Two machines that shake on it: a sign-in to an agent.
  handshake: {
    d: 5.6,
    still: 2.4,
    pose: (t) => ({
      head: moves(
        t,
        0,
        [0.5, 0.12, 5],
        [1.5, 0.08, -4],
        [1.9, 0.08, 5],
        [2.3, 0.08, -4],
        [2.8, 0.12, 0],
      ),
      ex: 7,
      arm: moves(
        t,
        0,
        [0.6, 0.12, -30],
        [1.5, 0.08, -18],
        [1.9, 0.08, -34],
        [2.3, 0.08, -18],
        [3.1, 0.14, 0],
      ),
      eye: t > 1.4 && t < 3.4 ? "ready" : "calm",
      core: t > 1.4 && t < 3.4 ? 1.3 : 0.9,
      el: blink(t, 4.4),
      er: blink(t, 4.4),
    }),
    ev: [{ at: 1.44, what: "clank", x: -1 }],
    back: (t) => {
      const y = moves(t, 0, [1.5, 0.08, -6], [1.9, 0.08, 6], [2.3, 0.08, -6], [2.8, 0.1, 0]);
      const near = on(t, 0.6, 0.2) - on(t, 3.2, 0.2);
      return (
        floor() +
        line(`M${n(300 + 34 * (1 - near))} ${n(206 + y)}H372`, C.line, 12) +
        dot(300 + 34 * (1 - near), 206 + y, 11, { fill: near > 0.8 ? C.mint : C.line }) +
        box(366, 150, 88, 104, 22, { fill: C.b, stroke: C.c, "stroke-width": 4 }) +
        box(380, 254, 16, 45, 6, { fill: C.c }) +
        box(424, 254, 16, 45, 6, { fill: C.c }) +
        box(374, 82, 72, 62, 18, { fill: C.lil }) +
        box(384, 100, 52, 22, 10, { fill: "#14182e" }) +
        box(392 - near * 3, 107, 11, 9, 3, { fill: MINT, opacity: blink(t, 3.8) }) +
        box(414 - near * 3, 107, 11, 9, 3, { fill: MINT, opacity: blink(t, 3.8) }) +
        dot(410, 202, 13, { fill: near > 0.8 && t > 1.5 ? C.mint : C.c })
      );
    },
  },
};

/** Where the nut is: pushed out, back from the wall, and stopped with a foot. */
function rolls(t: number): number {
  const u = t % 3;
  if (u < 0.42) return 262;
  const p = clamp((u - 0.42) / 2.1);
  return 262 + 168 * (1 - Math.abs(1 - 2 * (1 - (1 - p) ** 1.6)));
}

/** How many letters stand in the terminal. */
function typed(t: number): number {
  if (t < 0.5) return 0;
  if (t < 3.6) return Math.min(9, Math.floor((t - 0.5) * 5.2));
  return Math.max(0, 9 - Math.floor((t - 3.6) * 12));
}

/** The light goes down and up again, from -1 to 1. */
function sweep(t: number): number {
  return t < 4.4
    ? -Math.cos((t / 4.4) * Math.PI * 2)
    : moves(t, -1, [4.8, 0.14, -0.3], [6, 0.14, -1]);
}
