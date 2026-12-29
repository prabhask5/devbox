import type { Terminal } from "@xterm/xterm";

const SIZE = "devrex-text";
const MOVES = 8;
const HOLDS = 420;

/** How large the letters were made on this phone. */
export function letters(usual: number): number {
  try {
    const n = Number(localStorage.getItem(SIZE) ?? "0");
    return n >= 9 && n <= 24 ? n : usual;
  } catch {
    return usual;
  }
}

/**
 * What fingers do to a terminal, which its library leaves to the wheel: one scrolls and glides on,
 * two make the letters larger, one that stays selects. In a program that has the whole screen the
 * scroll is the program's own.
 */
export function fingers(
  t: Terminal,
  place: HTMLElement,
  o: { size: () => void; selected: (text: string) => void; tapped: () => void },
): () => void {
  const end = new AbortController();
  const { signal } = end;
  const screen = (): HTMLElement => place.querySelector<HTMLElement>(".xterm-screen") ?? place;
  const high = (): number => screen().clientHeight / t.rows;
  const cell = (x: number, y: number): [number, number] => {
    const b = screen().getBoundingClientRect();
    const within = (v: number, most: number): number =>
      Math.min(most - 1, Math.max(0, Math.floor(v)));
    return [
      within(((x - b.left) / b.width) * t.cols, t.cols),
      within(((y - b.top) / b.height) * t.rows, t.rows) + t.buffer.active.viewportY,
    ];
  };
  const pick = (a: [number, number], b: [number, number]): void => {
    const first = a[1] * t.cols + a[0] <= b[1] * t.cols + b[0];
    const [x0, y0] = first ? a : b;
    const [x1, y1] = first ? b : a;
    t.select(x0, y0, (y1 - y0) * t.cols + x1 - x0 + 1);
  };
  /** Selects the word under a finger, or the one letter that is there. */
  const word = ([x, y]: [number, number]): [[number, number], [number, number]] => {
    const line = t.buffer.active.getLine(y)?.translateToString(false) ?? "";
    let a = x;
    let b = x;
    while (a > 0 && /\S/.test(line.charAt(a - 1))) a--;
    while (b < line.length - 1 && /\S/.test(line.charAt(b + 1))) b++;
    return /\S/.test(line.charAt(x))
      ? [
          [a, y],
          [b, y],
        ]
      : [
          [x, y],
          [x, y],
        ];
  };
  const scroll = (lines: number, x: number, y: number): void => {
    if (t.buffer.active.type === "normal") {
      t.scrollLines(lines);
      return;
    }
    for (let i = 0; i < Math.abs(lines); i++)
      screen().dispatchEvent(
        new WheelEvent("wheel", {
          deltaY: Math.sign(lines),
          deltaMode: WheelEvent.DOM_DELTA_LINE,
          clientX: x,
          clientY: y,
          bubbles: true,
          cancelable: true,
        }),
      );
  };
  interface Drag {
    x: number;
    y: number;
    last: number;
    at: number;
    part: number;
    moved: boolean;
  }
  let drag: Drag | undefined;
  let hold: ReturnType<typeof setTimeout> | undefined;
  let picked: [[number, number], [number, number]] | undefined;
  let spread = 0;
  let first = 0;
  let speed = 0;
  let glide = 0;
  const apart = (e: TouchEvent): number => {
    const [a, b] = e.touches;
    return a === undefined || b === undefined
      ? 0
      : Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
  };
  place.addEventListener(
    "touchstart",
    (e) => {
      clearTimeout(hold);
      cancelAnimationFrame(glide);
      const [a] = e.touches;
      if (a === undefined) return;
      if (e.touches.length === 2) {
        spread = apart(e);
        first = t.options.fontSize ?? 13;
        drag = undefined;
        return;
      }
      const { clientX: x, clientY: y } = a;
      drag = { x, y, last: y, at: e.timeStamp, part: 0, moved: false };
      speed = 0;
      hold = setTimeout(() => {
        picked = word(cell(x, y));
        pick(...picked);
      }, HOLDS);
    },
    { signal, passive: true },
  );
  place.addEventListener(
    "touchmove",
    (e) => {
      e.preventDefault();
      if (e.touches.length === 2 && spread > 0) {
        const size = Math.round(Math.min(24, Math.max(9, (first * apart(e)) / spread)));
        if (size !== t.options.fontSize) {
          t.options.fontSize = size;
          try {
            localStorage.setItem(SIZE, String(size));
          } catch {
            // Without storage it is the usual size again next time.
          }
          o.size();
        }
        return;
      }
      const [a] = e.touches;
      if (drag === undefined || a === undefined) return;
      const { clientX: x, clientY: y } = a;
      if (picked !== undefined) {
        const at = cell(x, y);
        const before = at[1] < picked[0][1] || (at[1] === picked[0][1] && at[0] < picked[0][0]);
        pick(before ? picked[1] : picked[0], at);
        return;
      }
      if (Math.hypot(x - drag.x, y - drag.y) > MOVES) {
        clearTimeout(hold);
        drag.moved = true;
      }
      if (!drag.moved) return;
      const by = drag.last - y;
      speed = 0.7 * speed + 0.3 * (by / Math.max(1, e.timeStamp - drag.at));
      drag.last = y;
      drag.at = e.timeStamp;
      drag.part += by / high();
      const lines = Math.trunc(drag.part);
      drag.part -= lines;
      if (lines !== 0) scroll(lines, x, y);
    },
    { signal, passive: false },
  );
  const up = (e: TouchEvent): void => {
    clearTimeout(hold);
    const was = drag;
    drag = undefined;
    if (e.touches.length === 0) spread = 0;
    if (picked !== undefined) {
      e.preventDefault();
      picked = undefined;
      o.selected(t.getSelection());
      return;
    }
    if (was === undefined) return;
    // A click that follows would set the cursor's own selection.
    e.preventDefault();
    if (!was.moved) {
      o.tapped();
      return;
    }
    let { part } = was;
    let then = performance.now();
    const next = (now: number): void => {
      part += (speed * (now - then)) / high();
      speed *= 0.996 ** (now - then);
      then = now;
      const lines = Math.trunc(part);
      part -= lines;
      if (lines !== 0) scroll(lines, was.x, was.last);
      if (Math.abs(speed) > 0.02) glide = requestAnimationFrame(next);
    };
    glide = requestAnimationFrame(next);
  };
  place.addEventListener("touchend", up, { signal });
  place.addEventListener("touchcancel", up, { signal });
  return () => {
    end.abort();
    clearTimeout(hold);
    cancelAnimationFrame(glide);
  };
}
