import { AMBER, CORAL, MINT, clamp, noise } from "./clips.ts";
import type { Effect, EyeShape, FullPose, Pose } from "./clips.ts";
import { Glow, reach } from "./glow.ts";
import type { Light } from "./glow.ts";

type Point = [number, number];
type Shape = Record<EyeShape, Point[]>;

const LEFT: Shape = {
  calm: [
    [218, 90],
    [238, 92],
    [237, 105],
    [219, 105],
  ],
  ready: [
    [216, 89],
    [239, 97],
    [237, 105],
    [220, 104],
  ],
  wide: [
    [216, 86],
    [240, 91],
    [238, 108],
    [218, 108],
  ],
  bar: [
    [214, 96],
    [240, 97],
    [240, 101],
    [214, 100],
  ],
  slit: [
    [216, 93],
    [239, 99],
    [238, 103],
    [219, 101],
  ],
};
const RIGHT: Shape = {
  calm: [
    [254, 92],
    [274, 90],
    [273, 105],
    [255, 105],
  ],
  ready: [
    [254, 97],
    [276, 89],
    [273, 104],
    [256, 105],
  ],
  wide: [
    [253, 91],
    [277, 86],
    [275, 108],
    [255, 108],
  ],
  bar: [
    [253, 97],
    [279, 96],
    [279, 100],
    [253, 101],
  ],
  slit: [
    [254, 99],
    [276, 93],
    [273, 101],
    [255, 103],
  ],
};

const REST: FullPose = {
  by: 0,
  head: 0,
  hx: 0,
  hy: 0,
  jaw: 0,
  tail: [0, 0, 0, 0],
  ext: [1, 1, 1, 1, 1],
  lit: [1, 1, 1, 1, 1],
  eye: "calm",
  ex: 0,
  col: MINT,
  el: 1,
  er: 1,
  core: 0.9,
  iris: 0,
  vent: 0,
  scan: -1,
  led: 0,
  arm: 0,
  lL: 0,
  lR: 0,
};

const TAIL_LENGTH = [28, 26, 24, 22];
const TAIL_WIDTH = [42, 32, 23, 14, 4];
const TAIL_ANGLE = [166, 172, 180, 192];
/** The three fins on the back: x, y, angle, size. The first two ride on the tail. */
const BACK_FINS = [
  [138, 140, -72, 1],
  [146, 98, -58, 1.08],
  [160, 62, -28, 1.12],
] as const;
const GLOW = "#4cf2c8";
/** One fin, as the drawing has it: 23 wide and 42 high. */
const FIN = "M0 5 L-12 -7 L-8 -24 L1 -37 L10 -22 L11 -5 Z";
/** What its two filters are: how far they blur, and how far beyond a shape they go. */
const BLUR = { glow: [6, 0.8], soft: [5, 0.4] } as const;

const light = (
  shape: string,
  [x, y, w, h]: [number, number, number, number],
  [soft, more]: readonly [number, number],
): Light => ({ shape, box: reach(x, y, w, h, more), soft });
const finLight = (fill: string): Light =>
  light(`<path d="${FIN}" fill="${fill}"/>`, [-12, -37, 23, 42], BLUR.glow);
const LED = light(
  `<circle cx="282" cy="106" r="5" fill="${GLOW}"/>`,
  [277, 101, 10, 10],
  BLUR.glow,
);
const SHADOW = light(
  `<ellipse cx="180" cy="300" rx="110" ry="10" fill="#000"/>`,
  [70, 290, 220, 20],
  BLUR.soft,
);
/** The reactor's light is of any size: the picture of the nearest half, grown by what is missing. */
const coreLight = (r: number, fill: string): Light =>
  light(
    `<circle cx="206" cy="238" r="${String(r)}" fill="${fill}"/>`,
    [206 - r, 238 - r, 2 * r, 2 * r],
    BLUR.glow,
  );
const eyeLight = (points: Point[], fill: string): Light => {
  const x = points.map((p) => p[0]);
  const y = points.map((p) => p[1]);
  const [left, top] = [Math.min(...x), Math.min(...y)];
  return light(
    `<path d="M${path(points)}Z" fill="${fill}"/>`,
    [left, top, Math.max(...x) - left, Math.max(...y) - top],
    BLUR.glow,
  );
};

const rad = (deg: number): number => (deg * Math.PI) / 180;
const n1 = (n: number): string => n.toFixed(1);
const path = (points: Point[]): string => points.map((p) => `${n1(p[0])} ${n1(p[1])}`).join(" L");
const at = <T>(list: readonly T[], i: number): T => {
  const v = list[i];
  if (v === undefined) throw new Error("the rig has no such part");
  return v;
};

/** One machine on the page: its parts, found once by their ids. */
export class Rig {
  private readonly parts = new Map<string, SVGElement>();
  private readonly glows = new Map<Element, Glow>();
  private readonly has = new Map<Element, Map<string, string>>();
  private readonly slats: SVGElement[];
  private colour = "";

  constructor(
    readonly svg: SVGSVGElement,
    private readonly key: string,
  ) {
    this.slats = [...this.part("vent").querySelectorAll<SVGElement>(".sl")];
  }

  private part(id: string): SVGElement {
    let e = this.parts.get(id);
    if (e === undefined) {
      const found = this.svg.querySelector<SVGElement>(`[id="${id}_${this.key}"]`);
      if (found === null) throw new Error(`the rig has no ${id}`);
      this.parts.set(id, (e = found));
    }
    return e;
  }

  private set(id: string, attributes: Record<string, string | number>): void {
    const e = this.part(id);
    for (const [k, v] of Object.entries(attributes)) this.put(e, k, String(v));
  }

  /** Most of it stands still at any moment: what is as it was isn't touched, and isn't drawn again. */
  private put(e: Element, name: string, value: string): void {
    let had = this.has.get(e);
    if (had === undefined) this.has.set(e, (had = new Map<string, string>()));
    if (had.get(name) === value) return;
    had.set(name, value);
    e.setAttribute(name, value);
  }

  /** Whether the picture of a light stands for its blur. */
  private glow(e: Element | null, of: Light, transform?: string): boolean {
    if (!(e instanceof SVGElement)) return false;
    let g = this.glows.get(e);
    if (g === undefined) this.glows.set(e, (g = new Glow(e)));
    return g.show(of, transform);
  }

  draw(pose: Pose, effects: Effect[], t: number): void {
    const P: FullPose = { ...REST, ...pose };
    let shake = 0;
    for (const e of effects) {
      if (e.what === "stomp" && t >= e.at && t < e.at + 0.28) {
        shake = Math.max(shake, (1 - (t - e.at) / 0.28) * 0.9);
      }
    }
    const frame = Math.floor(t * 60);
    this.set("root", {
      transform: shake
        ? `translate(${n1((noise(frame, 3) - 0.5) * 9 * shake)} ${n1((noise(frame, 7) - 0.5) * 7 * shake)})`
        : "",
    });
    const top = this.tail(P);
    this.fins(P, top);
    this.head(P);
    this.set("arm", { transform: `rotate(${n1(P.arm)} 233 190)` });
    this.set("legL", { transform: `translate(0 ${n1(P.lL)})` });
    this.set("legR", { transform: `translate(0 ${n1(P.lR)})` });
    this.core(P);
    this.colour = P.col;
    this.effects(P, effects, t);
  }

  private tail(P: FullPose): { angles: number[]; top: Point[] } {
    const angles = TAIL_ANGLE.map((a, i) => a + at(P.tail, i));
    const spine: Point[] = [[130, 240]];
    angles.forEach((a, i) => {
      const p = at(spine, i);
      const long = at(TAIL_LENGTH, i);
      spine.push([p[0] + long * Math.cos(rad(a)), p[1] + long * Math.sin(rad(a))]);
    });
    const top: Point[] = [];
    const bottom: Point[] = [];
    spine.forEach((p, i) => {
      const r = rad(at(angles, Math.min(i, 3)));
      const w = at(TAIL_WIDTH, i) / 2;
      top.push([p[0] - Math.sin(r) * w, p[1] + Math.cos(r) * w]);
      bottom.push([p[0] + Math.sin(r) * w, p[1] - Math.cos(r) * w]);
    });
    this.set("tail", {
      d: `M${path([...top, ...bottom.toReversed()])}Z`,
      stroke: `url(#gTail_${this.key})`,
      "stroke-width": 5,
      "stroke-linejoin": "round",
    });
    this.set("tailBands", {
      d: [1, 2, 3].map((i) => `M${path([at(top, i), at(bottom, i)])}`).join(" "),
      stroke: "#5f6e8b",
      opacity: 0.75,
    });
    return { angles, top };
  }

  private fins(P: FullPose, tail: { angles: number[]; top: Point[] }): void {
    for (let i = 0; i < 5; i++) {
      let x: number, y: number, r: number, s: number;
      if (i < 2) {
        const a = at(tail.angles, i + 1);
        const p = at(tail.top, i + 1);
        x = p[0] + Math.sin(rad(a)) * 3;
        y = p[1] - Math.cos(rad(a)) * 3;
        r = a - 180 - 34;
        s = i === 0 ? 0.72 : 0.88;
      } else {
        [x, y, r, s] = at(BACK_FINS, i - 2);
      }
      const out = at(P.ext, i);
      const id = String(i + 1);
      this.set(`fin${id}`, {
        transform: `translate(${n1(x)} ${n1(y)}) rotate(${n1(r)}) scale(${(s * (0.7 + 0.3 * out)).toFixed(3)} ${(s * out).toFixed(3)})`,
      });
      this.set(`finlit${id}`, { opacity: clamp(at(P.lit, i)).toFixed(2) });
      const lit = this.part(`finlit${id}`);
      this.glow(lit.querySelector(".fg"), finLight(P.col === MINT ? GLOW : P.col));
      if (this.colour !== P.col) {
        lit.querySelectorAll(".fg,.fc").forEach((e, j) => {
          e.setAttribute(
            "fill",
            P.col === MINT ? (j > 0 ? `url(#gFin_${this.key})` : GLOW) : P.col,
          );
        });
      }
    }
  }

  private head(P: FullPose): void {
    const by = P.by;
    for (const id of ["tailG", "body"]) this.set(id, { transform: `translate(0 ${n1(by)})` });
    const hr = rad(P.head);
    const hx = P.hx;
    const hy = P.hy + by;
    this.set("head", { transform: `translate(${n1(hx)} ${n1(hy)}) rotate(${n1(P.head)} 172 134)` });
    // The neck's pistons: the cylinder sits on the body, the rod on the head.
    for (const [ax, ay, bx, b, id] of [
      [166, 186, 174, 130, "p1"],
      [222, 180, 208, 142, "p2"],
    ] as const) {
      const dx = bx - 172;
      const dy = b - 134;
      const ex = 172 + dx * Math.cos(hr) - dy * Math.sin(hr) + hx;
      const ey = 134 + dx * Math.sin(hr) + dy * Math.cos(hr) + hy;
      const sy = ay + by;
      this.set(`${id}b`, {
        d: `M${String(ax)} ${n1(sy)} L${n1(ex)} ${n1(ey)}`,
        stroke: "#e8edf6",
        "stroke-width": 5,
      });
      this.set(`${id}a`, {
        d: `M${String(ax)} ${n1(sy)} L${n1(ax + (ex - ax) * 0.55)} ${n1(sy + (ey - sy) * 0.55)}`,
        stroke: "#66758f",
        "stroke-width": 10,
        "stroke-linecap": "round",
      });
      const cylinder = this.part(`${id}a`);
      const rod = this.part(`${id}b`);
      if (rod.nextSibling !== cylinder) cylinder.parentNode?.insertBefore(rod, cylinder);
    }
    const open = P.jaw * 22;
    this.set("jaw", { transform: `rotate(${n1(open)} 200 134)` });
    const a = rad(open);
    const x = 200 + 90 * Math.cos(a) + 12 * Math.sin(a);
    const y = 134 + 90 * Math.sin(a) - 12 * Math.cos(a);
    this.set("mouth", { d: `M202 126 L292 121 L${n1(x)} ${n1(y + 2)} Z` });
    this.set("mouthGlow", {
      d: `M216 128 L284 124 L${n1(x - 8)} ${n1(y)} Z`,
      opacity: P.jaw > 0.4 ? 1 : 0,
    });
    this.eye("eyeL", LEFT, P, P.el);
    this.eye("eyeR", RIGHT, P, P.er);
    this.set("scan", { opacity: P.scan < 0 ? 0 : 0.95 });
    if (P.scan >= 0) this.set("scan", { x: n1(180 + P.scan * 90) });
  }

  private eye(id: string, shape: Shape, P: FullPose, opacity: number): void {
    const d = `M${shape[P.eye].map((p) => `${n1(p[0] + P.ex)} ${String(p[1])}`).join(" L")}Z`;
    const e = this.part(id);
    this.put(e, "opacity", String(opacity));
    const shine = P.col === MINT ? GLOW : P.col;
    const [blurred, eye] = [e.querySelector(".eg"), e.querySelector(".ec")];
    if (eye !== null) {
      this.put(eye, "d", d);
      this.put(eye, "fill", P.col);
    }
    if (blurred === null) return;
    if (this.glow(blurred, eyeLight(shape[P.eye], shine), `translate(${n1(P.ex)} 0)`)) return;
    this.put(blurred, "d", d);
    this.put(blurred, "fill", shine);
  }

  private core(P: FullPose): void {
    this.set("core", { opacity: clamp(P.core).toFixed(2) });
    const glow = this.part("core").querySelector("circle");
    const r = Number(n1(13 + P.core * 7));
    const fill = P.col === CORAL ? CORAL : GLOW;
    if (glow !== null) {
      this.put(glow, "opacity", "0.7");
      const near = Math.round(r * 2) / 2;
      const grown = `translate(206 238) scale(${(r / near).toFixed(4)}) translate(-206 -238)`;
      if (!this.glow(glow, coreLight(near, fill), grown)) {
        this.put(glow, "r", n1(r));
        this.put(glow, "fill", fill);
      }
    }
    this.set("iris", { transform: `rotate(${n1(P.iris % 360)} 206 238)` });
    this.set("ventg", { opacity: (P.vent * 0.9).toFixed(2) });
    this.slats.forEach((e, i) => {
      const y = 234.5 + i * 8.5;
      this.put(
        e,
        "transform",
        `translate(0 ${String(y)}) scale(1 ${(1 - P.vent * 0.68).toFixed(2)}) translate(0 ${String(-y)})`,
      );
    });
    this.set("led", { opacity: P.led });
    this.glow(this.part("led").querySelector("circle"), LED);
    this.set("shadow", { opacity: 0.38 });
    this.glow(this.part("shadow"), SHADOW);
  }

  private effects(P: FullPose, effects: Effect[], t: number): void {
    let behind = "";
    let front = "";
    for (const e of effects) {
      const g = t - e.at;
      if (g < 0) continue;
      if (e.what === "steam" && g < 1.1) behind += steam(g, P.by);
      if (e.what === "stomp" && g < 0.8)
        front += stomp(g, e.x ?? 190, P.col === MINT ? "#8fe8cf" : P.col);
      if (e.what === "spark" && g < 0.5) {
        const x = e.x ?? 0;
        const y = (e.y ?? 0) + P.by;
        front += spark(g, x, y);
        if (g < 0.08)
          behind += `<circle cx="${n1(x)}" cy="${n1(y)}" r="22" fill="#fff" opacity=".9"/>`;
      }
      if (e.what === "clank" && g < 0.22) front += this.clank(g, e.x ?? -1, P);
    }
    const back = this.part("fxs");
    const fore = this.part("fx");
    if (behind !== "" || back.firstChild !== null) back.innerHTML = behind;
    if (front !== "" || fore.firstChild !== null) fore.innerHTML = front;
  }

  private clank(g: number, fin: number, P: FullPose): string {
    const q = g / 0.22;
    let x = 250;
    let y = 130;
    const m =
      fin < 0
        ? null
        : /translate\(([-\d.]+) ([-\d.]+)\)/.exec(
            this.part(`fin${String(fin + 1)}`).getAttribute("transform") ?? "",
          );
    if (m !== null) {
      x = Number(m[1]) + (fin > 2 ? P.hx : 0);
      y = Number(m[2]) + P.by + (fin > 2 ? P.hy : 0);
    }
    let out = "";
    for (let i = 0; i < 5; i++) {
      const a = -2.6 + i * 0.42;
      out += `<path d="M${n1(x + Math.cos(a) * (14 + q * 20))} ${n1(y + Math.sin(a) * (14 + q * 20))} l${n1(Math.cos(a) * 8 * (1 - q))} ${n1(Math.sin(a) * 8 * (1 - q))}" stroke="#d9fff4" stroke-width="2.4" stroke-linecap="round" opacity="${n1(1 - q)}"/>`;
    }
    return out;
  }
}

function steam(g: number, by: number): string {
  let out = "";
  for (let i = 0; i < 9; i++) {
    const d = g - i * 0.035;
    if (d < 0) continue;
    const p = clamp(d / 0.85);
    out += `<circle cx="${n1(134 - p * (70 + i * 7) - i)}" cy="${n1(243 + by - p * (12 + (i % 4) * 13) + (i % 3) * 4)}" r="${n1(4 + p * (13 + (i % 3) * 4))}" fill="#dfe9f7" opacity="${((1 - p) * 0.85).toFixed(2)}"/>`;
  }
  return out;
}

function stomp(g: number, x: number, colour: string): string {
  const p = clamp(g / 0.55);
  const e = 1 - Math.pow(1 - p, 3);
  let out = `<ellipse cx="${String(x)}" cy="299" rx="${n1(24 + e * 130)}" ry="${n1(3 + e * 13)}" fill="none" stroke="${colour}" stroke-width="${n1(3.2 * (1 - p) + 0.2)}" opacity="${n1((1 - p) * 0.9)}"/>`;
  for (let i = 0; i < 10; i++) {
    const s = i < 5 ? -1 : 1;
    const j = i % 5;
    const q = clamp(g / 0.7);
    out += `<path d="M0 -4 L4 2 L-3 4 Z" transform="translate(${n1(x + s * (22 + q * (26 + j * 17)))} ${n1(296 - Math.sin(q * Math.PI) * (10 + j * 7))}) rotate(${n1(q * 300 * s)}) scale(${n1(1.3 - j * 0.12)})" fill="#8d9bb8" opacity="${n1(1 - q)}"/>`;
  }
  return out;
}

function spark(g: number, x0: number, y0: number): string {
  const q = g / 0.5;
  let out = "";
  for (let i = 0; i < 12; i++) {
    const a = i * 0.55 + x0;
    const v = 26 + noise(i, x0) * 52;
    const x = x0 + Math.cos(a) * v * q;
    const y = y0 + Math.sin(a) * v * q + 60 * q * q;
    out += `<path d="M${n1(x)} ${n1(y)} l${n1(Math.cos(a) * 9 * (1 - q))} ${n1(Math.sin(a) * 9 * (1 - q) + 4 * q)}" stroke="${i % 3 > 0 ? AMBER : "#fff"}" stroke-width="2.6" stroke-linecap="round" opacity="${n1(1 - q * q)}"/>`;
  }
  return out;
}
