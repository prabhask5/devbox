// How DevRex opens: the eye of its icon is switched on, the spines snap out, it roars, and one goes
// in through the eye. Every moment is drawn from the time alone, so any frame stands by itself; the
// page behind it is made meanwhile and waits for nothing.

const END = 2600;
const MINT = "#8fe8cf";
const DARK = "#14182e";
const ONCE = "devrex-opened";

const cut = (x: number): number => Math.min(1, Math.max(0, x));
const mix = (a: number, b: number, t: number): number => a + (b - a) * t;
/** How far a time is from one moment to another. */
const from = (t: number, a: number, b: number): number => cut((t - a) / (b - a));
const eases = (t: number): number => (t < 0.5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2);
const slows = (t: number): number => 1 - (1 - cut(t)) ** 3;
/** A little too far, and back. */
const springs = (t: number): number => 1 + 2.9 * (cut(t) - 1) ** 3 + 1.9 * (cut(t) - 1) ** 2;

interface Head {
  spines: [Path2D, number, number][];
  head: Path2D;
  jaw: Path2D;
  eye: Path2D;
}
let drawn: Head | undefined;
const parts = (): Head =>
  (drawn ??= {
    spines: [
      [new Path2D("M150 72L118 60l26-10z"), 150, 64],
      [new Path2D("M168 48L146 18l36 12z"), 174, 42],
      [new Path2D("M204 36L200 6l28 24z"), 214, 34],
    ],
    head: new Path2D(
      "M146 124C132 82 156 44 206 38c40-4 70 8 92 32 16 17 24 32 22 46l-6 8-11 17-12-15-12 16-12-15-12 15-12-14-12 13-13-12z",
    ),
    jaw: new Path2D("M160 134h34l10 14 100 2c-6 18-34 28-70 26-40-2-68-16-74-42z"),
    eye: new Path2D("M232 78l54 18-6 15-42-3z"),
  });

/** One moment of it, on a page of W by H. The icon's middle is 224, 94; its eye is at 258, 97. */
function moment(x: CanvasRenderingContext2D, ms: number, W: number, H: number): void {
  const { spines, head, jaw, eye } = parts();
  const u = Math.min(330, W * 0.85) / 240;
  const cy = H * 0.47;
  const into = eases(from(ms, 1500, 2360));
  const zoom = Math.max(1.01, Math.max(W / (28 * u), H / (11 * u)) * 1.1) ** into;
  const roar = from(ms, 1010, 1500);
  const roars = roar > 0 && roar < 1;
  const circle = (a: number, b: number, r: number): void => {
    x.beginPath();
    x.arc(a, b, Math.max(0, r), 0, Math.PI * 2);
  };
  x.fillStyle = MINT;
  x.fillRect(0, 0, W, H);
  if (roars) {
    // The roar goes out in rings of short strokes.
    x.strokeStyle = DARK;
    for (let r = 0; r < 3; r++) {
      const q = from(roar, r * 0.16, 0.66 + r * 0.17);
      if (q <= 0 || q >= 1) continue;
      x.globalAlpha = (1 - q) * 0.9;
      x.lineWidth = 7 * u * (1 - q) + 1;
      const far = (118 + 150 * slows(q)) * u;
      for (let i = 0; i < 24; i++) {
        const a = (i / 24) * Math.PI * 2 + r * 0.13;
        x.beginPath();
        x.moveTo(W / 2 + Math.cos(a) * far, cy + Math.sin(a) * far);
        x.lineTo(W / 2 + Math.cos(a) * (far + 20 * u), cy + Math.sin(a) * (far + 20 * u));
        x.stroke();
      }
    }
    x.globalAlpha = 1;
  }
  x.save();
  if (roars) x.translate(Math.sin(ms * 0.9) * (1 - roar) * 5, Math.cos(ms * 1.13) * (1 - roar) * 5);
  // The camera goes to the eye.
  x.translate(mix(W / 2 + 34 * u, W / 2, into), mix(cy + 3 * u, H / 2, into));
  x.scale(u * zoom, u * zoom);
  x.translate(-34 - 224, -3 - 94);
  x.fillStyle = DARK;
  x.globalAlpha = from(ms, 30, 150);
  // The head stands up in steps, as a servo does, and is thrown back for the roar.
  const steps = [0, 0.4, 0.75, 1][Math.min(3, Math.floor(from(ms, 60, 420) * 3.01))] ?? 1;
  const tilt =
    mix(0.2, 0, (steps + springs(from(ms, 60, 480))) / 2) -
    0.13 * Math.sin(Math.PI * cut(roar * 1.3));
  x.translate(160, 140);
  x.rotate(tilt);
  x.translate(-160, -140);
  spines.forEach(([p, a, b], i) => {
    const q = springs(from(ms, 640 + i * 95, 830 + i * 95));
    if (q <= 0) return;
    x.save();
    x.translate(a, b);
    x.scale(q, q);
    x.translate(-a, -b);
    x.fill(p);
    x.restore();
  });
  x.fill(head);
  const wide =
    ms < 1010 ? 0 : springs(from(ms, 1010, 1130)) * (1 - 0.72 * eases(from(ms, 1250, 1480)));
  x.save();
  x.translate(166, 136);
  x.rotate((mix(-4, 15, wide) * Math.PI) / 180);
  x.translate(-166, -136 - (ms < 1010 ? 17 : 0));
  x.fill(jaw);
  x.restore();
  x.fillStyle = MINT;
  circle(180, 116, 9 * springs(from(ms, 150, 330)));
  x.fill();
  x.globalAlpha = 1;
  // The eye: a dot, a line, the whole of it, and it blinks once.
  const point = slows(from(ms, 420, 490));
  const line = slows(from(ms, 490, 590));
  const full = eases(from(ms, 590, 720)) * (ms > 900 && ms < 965 ? 0.1 : 1);
  const a = mix(3.5 * point, 34, line);
  const b = mix(mix(3.5 * point, 1.8, line), 22, full);
  x.save();
  x.beginPath();
  x.rect(258 - a, 97 - b, 2 * a, 2 * b);
  x.clip();
  x.fill(eye);
  x.restore();
  // Through it, line after line, the page.
  const open = from(ms, 1880, END);
  if (open > 0) {
    x.save();
    x.clip(eye);
    x.globalCompositeOperation = "destination-out";
    const half = (H / 2 / (u * zoom)) * 1.12;
    const n = 28;
    const l = (2 * half) / n;
    x.beginPath();
    for (let i = 0; i < n; i++) {
      const q = eases(cut(open * 1.9 - (Math.abs(i + 0.5 - n / 2) / (n / 2)) * 0.9)) * 1.03;
      if (q > 0) x.rect(180, 97 - half + i * l + (l / 2) * (1 - q), 160, l * q);
    }
    x.fill();
    x.restore();
  }
  x.restore();
}

/** Plays it over whatever the page is. A tap or a key ends it, and presses nothing behind it. */
export function plays(over: () => void = () => undefined): () => void {
  const cv = document.createElement("canvas");
  cv.className = "opening9";
  cv.setAttribute("aria-hidden", "true");
  const x = cv.getContext("2d");
  if (x === null) {
    over();
    return over;
  }
  let W = 0;
  let H = 0;
  let last = 0;
  let now = 0;
  let spare = 1500;
  let id = 0;
  const draw = (): void => {
    x.clearRect(0, 0, W, H);
    moment(x, now, W, H);
  };
  const fit = (): void => {
    W = innerWidth;
    H = Math.max(innerHeight, cv.clientHeight);
    const d = Math.min(2, devicePixelRatio);
    cv.width = Math.round(W * d);
    cv.height = Math.round(H * d);
    x.scale(d, d);
    draw();
  };
  const end = (e?: Event): void => {
    if (!cv.isConnected) return;
    e?.preventDefault();
    e?.stopPropagation();
    cancelAnimationFrame(id);
    removeEventListener("keydown", end, true);
    removeEventListener("resize", fit);
    cv.remove();
    delete document.documentElement.dataset.opening;
    over();
  };
  document.body.append(cv);
  document.documentElement.dataset.opening = "";
  fit();
  cv.addEventListener("pointerdown", (e) => {
    e.preventDefault();
  });
  cv.addEventListener("click", end);
  addEventListener("keydown", end, true);
  // An app on an iPhone gets its whole height a moment after it began.
  addEventListener("resize", fit);
  const next = (time: number): void => {
    // A page that is busy with its start holds it for a moment, and it goes on from there. A machine
    // that is slow all the time skips instead: it is over when it should be.
    if (last > 0) {
      const wait = Math.min(spare, Math.max(0, time - last - 60));
      spare -= wait;
      now += time - last - wait;
    }
    last = time;
    if (now >= END) {
      end();
      return;
    }
    draw();
    id = requestAnimationFrame(next);
  };
  id = requestAnimationFrame(next);
  return end;
}

/** Only when the app is started: from the Home Screen, or at its first page in a new tab. Not when a
 * tab is loaded again, and not for whoever follows a link to one of its pages. */
export function opens(base: string): void {
  try {
    if (sessionStorage.getItem(ONCE) !== null) return;
    sessionStorage.setItem(ONCE, "1");
  } catch {
    return;
  }
  const app = matchMedia("(display-mode: standalone)").matches;
  const first = location.pathname.replace(/\/$/, "") === base && document.referrer === "";
  if (matchMedia("(prefers-reduced-motion: reduce)").matches || document.hidden) return;
  if (app || first) plays();
}
