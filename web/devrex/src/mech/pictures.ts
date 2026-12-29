// The three wide pictures: the way to work, while the whole app is not there yet; a page that is
// not there; a page that broke. Each is fetched when it is needed.
import { CLIPS, STEP, servo } from "./clips.ts";
import type { Rig } from "./draw.ts";

const RACK = 118;
const W = 640;
const H = 210;
const MINT = "#8fe8cf";

const cut = (x: number): number => Math.min(1, Math.max(0, x));
/** The same for the same numbers, and otherwise anything. */
const any = (a: number, b: number): number => {
  const s = Math.sin(a * 127.1 + b * 311.7) * 43758.5;
  return s - Math.floor(s);
};

/** DevRex walks past racks, and each comes on as it goes by. */
export function way(cv: HTMLCanvasElement, rig: Rig): (t: number) => void {
  const x = cv.getContext("2d");
  const d = Math.min(2, devicePixelRatio);
  cv.width = W * d;
  cv.height = H * d;
  if (x === null) return () => undefined;
  const box = (
    a: number,
    b: number,
    w: number,
    h: number,
    r: number,
    fill: string | CanvasGradient,
  ): void => {
    x.fillStyle = fill;
    x.beginPath();
    x.roundRect(a, b, w, h, r);
    x.fill();
  };
  /** Mint that fades downwards. */
  const glow = (a: number, b: number, light: number): CanvasGradient => {
    const g = x.createLinearGradient(0, a, 0, b);
    g.addColorStop(0, `rgba(143,232,207,${light.toFixed(3)})`);
    g.addColorStop(1, "rgba(143,232,207,0)");
    return g;
  };
  return (t) => {
    const steps = t / STEP;
    const k = Math.floor(steps);
    const s = steps - k;
    const goes = s < 0.75 ? 0.5 - 0.5 * Math.cos((s / 0.75) * Math.PI) : 1;
    const far = (k + goes * 0.82 + s * 0.18) * 46;
    x.setTransform(d, 0, 0, d, 0, 0);
    box(0, 0, W, H, 0, "#10152b");
    // The racks at the back go by slower.
    const back = far * 0.45;
    for (let n = Math.floor(back / 74) - 1; n < back / 74 + 10; n++) {
      const a = n * 74 - back;
      box(a, 34, 62, 132, 5, "#151b37");
      for (let r = 0; r < 9; r++) box(a + 8, 44 + r * 13, any(n, r) * 30 + 12, 3, 1.5, "#1f274b");
    }
    for (let n = Math.floor(far / RACK) - 1; n < far / RACK + 7; n++) {
      const a = n * RACK - far;
      const on = cut((250 - a) / 70);
      const kind = ((n % 3) + 3) % 3;
      box(a, 18, 100, 152, 9, "#1d2445");
      box(a + 7, 26, 86, 136, 5, "#141a33");
      for (let r = 0; r < 8; r++) {
        const y = 32 + r * 16;
        box(a + 12, y, 76, 11, 3, "#1b2243");
        for (let c = 0; c < 4; c++) {
          const lit = on > 0 && any(n * 7 + r, c + Math.floor(t * 3 + any(r, c) * 5)) > 0.35;
          x.globalAlpha = lit ? on : 0.35;
          const lamp = r === 2 && kind === 1 ? "#f4d58d" : kind === 2 && r === 5 ? "#c0b2f4" : MINT;
          box(a + 17 + c * 7, y + 4, 3.5, 3.5, 1.7, lit ? lamp : "#39436f");
        }
        x.globalAlpha = 0.25 + 0.75 * on;
        const w = on > 0 ? 10 + any(n, r + Math.floor(t * 2)) * 28 : 10;
        box(a + 50, y + 4, w, 3, 1.5, on > 0 ? "#59638e" : "#2b3460");
        x.globalAlpha = 1;
      }
    }
    box(0, 170, W, 40, 0, "#0b0f20");
    for (let n = Math.floor(far / RACK) - 1; n < far / RACK + 7; n++) {
      const a = n * RACK - far;
      const on = cut((250 - a) / 70);
      if (on > 0) box(a + 6, 172, 88, 34, 0, glow(170, 204, 0.2 * on));
    }
    x.globalAlpha = 0.8;
    box(0, 170, W, 2, 0, MINT);
    x.globalAlpha = 0.4;
    for (let n = Math.floor(far / 40) - 1; n < far / 40 + 18; n++)
      box(n * 40 - far, 186, 20, 3, 0, "#39436f");
    x.globalAlpha = 1;
    // The light of its eyes goes ahead.
    const beam = x.createLinearGradient(385, 0, 600, 0);
    beam.addColorStop(0, "rgba(141,255,230,.26)");
    beam.addColorStop(1, "rgba(141,255,230,0)");
    x.fillStyle = beam;
    x.beginPath();
    x.moveTo(376, 70);
    x.lineTo(610, 30);
    x.lineTo(610, 168);
    x.lineTo(376, 82);
    x.fill();
    const foot = (n: number): { at: number; what: "stomp"; x: number } => ({
      at: (n + 0.55) * STEP,
      what: "stomp",
      x: n % 2 === 0 ? 150 : 228,
    });
    rig.draw(CLIPS.walk.f(t % CLIPS.walk.d), [foot(k), foot(k - 1)], t);
  };
}

const LOST = 6.4;
/** It scans a page with nothing on it, does not get it, and scans again. */
export function lost(card: HTMLElement, rig: Rig): (t: number) => void {
  return (all) => {
    const t = all % LOST;
    const scans = t > 1.2 && t < 3.4;
    const scan = scans ? ((t - 1.2) / 1.1) % 1 : -1;
    const puzzled = t > 3.7;
    const head =
      servo(t, 0.6, 0.16, 0, -5) + servo(t, 3.7, 0.16, 0, 14) - servo(t, 5.7, 0.2, 0, 9);
    const shut = t > 5 && t < 5.12 ? 0 : 1;
    const flick = puzzled && t < 4.2;
    rig.draw(
      {
        head,
        ex: t < 0.5 ? 0 : t < 3.6 ? 7 : t < 4.6 ? -6 : t < 5.6 ? 7 : 0,
        eye: t > 1.1 && t < 3.4 ? "slit" : puzzled && t < 4.6 ? "wide" : "calm",
        el: shut,
        er: shut,
        scan,
        arm: servo(t, 3.8, 0.14, 0, -26) * (t < 4.8 ? 1 : 0),
        tail: [0, 0, flick ? -7 : 0, flick ? -11 : 0],
        iris: Math.floor(t) * 15,
        lit: [0, 1, 2, 3, 4].map((i) =>
          scans ? 0.3 + 0.7 * Math.max(0, 1 - Math.abs(((t * 5) % 7) - 1 - i) * 0.7) : 1,
        ),
        vent: t > 3.8 && t < 4.6 ? 1 : 0,
      },
      [{ at: 3.85, what: "steam" }],
      t,
    );
    card.style.setProperty("--s", scan.toFixed(3));
    card.classList.toggle("on", scans);
    card.style.opacity = t > 3.4 && t < 3.6 ? (Math.floor(t * 30) % 2 === 1 ? ".25" : ".9") : "1";
  };
}
export const STILL = { way: 1.1, lost: 2.2 } as const;
