import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { RefObject } from "preact";

// Everything that moves goes by one rate, so that the demo can show it slowly.
let rate = 1;

const still = window.matchMedia("(prefers-reduced-motion: reduce)");
export const reduced = (): boolean => still.matches;

type Frame = (ms: number) => void;
const running = new Set<Frame>();
let last = 0;

function tick(now: number): void {
  const ms = (now - last) * rate;
  last = now;
  for (const f of [...running]) f(ms);
  if (running.size > 0) requestAnimationFrame(tick);
}

/** Calls f on every frame with the milliseconds since the one before, until the returned function is called. */
export function frames(f: Frame): () => void {
  running.add(f);
  if (running.size === 1) {
    last = performance.now();
    requestAnimationFrame(tick);
  }
  return () => running.delete(f);
}

/** Runs f from 0 to 1 over ms. */
function tween(ms: number, f: (p: number) => void): () => void {
  if (reduced()) {
    f(1);
    return () => undefined;
  }
  let t = 0;
  const stop = frames((d) => {
    t += d;
    f(Math.min(1, t / ms));
    if (t >= ms) stop();
  });
  return () => {
    stop();
  };
}

export const after = (ms: number, f: () => void): (() => void) => {
  const id = setTimeout(f, reduced() ? Math.min(ms, 40) : ms / rate);
  return () => {
    clearTimeout(id);
  };
};

let follow: (() => void) | undefined;
/** Sets how fast everything moves; the browser's own animations are kept at that rate too. */
export function setRate(r: number): void {
  rate = r;
  follow?.();
  follow = undefined;
  const all = (): void => {
    for (const a of document.getAnimations()) if (a.playbackRate !== r) a.playbackRate = r;
  };
  all();
  if (r !== 1) follow = frames(all);
}

const EASE = "cubic-bezier(.2,.8,.2,1)";
const easeOut = (p: number): number => 1 - Math.pow(1 - p, 3);

/** A number that rolls to its new value. */
export function useRoll(value: number, ms = 700, from?: number): number {
  const [shown, show] = useState(from ?? value);
  const at = useRef(from ?? value);
  useEffect(() => {
    const start = at.current;
    if (start === value) return;
    return tween(ms, (p) => {
      at.current = start + (value - start) * easeOut(p);
      show(at.current);
    });
  }, [value, ms]);
  return shown;
}

interface Place {
  x: number;
  y: number;
  h: number;
}

const placeOf = (e: HTMLElement): Place => {
  let x = 0;
  let y = 0;
  let o: HTMLElement | null = e;
  while (o !== null && !o.hasAttribute("data-flip")) {
    x += o.offsetLeft;
    y += o.offsetTop;
    o = o.offsetParent as HTMLElement | null;
  }
  return { x, y, h: e.offsetHeight };
};

/**
 * Lists that change glide: inside the element (which has data-flip), whatever has a data-key and
 * was there before moves from its old place to its new one, and what comes into view grows in.
 * Question cards fold and unfold by their height, so that what is under them moves with them.
 */
export function useFlip(root: RefObject<HTMLElement | null>, when: unknown): void {
  const before = useRef<Map<string, Place>>(undefined);
  useLayoutEffect(() => {
    if (root.current === null) return;
    const now = new Map<string, Place>();
    const items = [...root.current.querySelectorAll<HTMLElement>("[data-key]")];
    for (const e of items)
      if (!e.classList.contains("gone")) now.set(e.dataset.key ?? "", placeOf(e));
    const old = before.current;
    before.current = now;
    if (old === undefined || reduced()) return;
    for (const e of items) {
      const to = now.get(e.dataset.key ?? "");
      if (to === undefined) continue;
      const from = old.get(e.dataset.key ?? "");
      if (e.dataset.fold !== undefined) {
        const h = from?.h ?? 0;
        if (Math.abs(to.h - h) < 1 || e.classList.contains("new")) continue;
        e.style.overflow = "hidden";
        const a = e.animate(
          [
            { height: `${String(h)}px`, marginBottom: from === undefined ? "-8px" : "0px" },
            { height: `${String(to.h)}px`, marginBottom: "0px" },
          ],
          { duration: 420, easing: EASE },
        );
        a.onfinish = a.oncancel = () => {
          e.style.overflow = "";
        };
      } else if (from === undefined) {
        if (!e.classList.contains("new")) {
          e.animate(
            [
              { opacity: 0, transform: "scale(.96)" },
              { opacity: 1, transform: "none" },
            ],
            {
              duration: 300,
              easing: "ease-out",
            },
          );
        }
      } else if (Math.abs(from.x - to.x) + Math.abs(from.y - to.y) > 1) {
        e.animate(
          [
            { transform: `translate(${String(from.x - to.x)}px,${String(from.y - to.y)}px)` },
            { transform: "none" },
          ],
          { duration: 380, easing: EASE },
        );
      }
    }
  }, [when]);
}

export type Presence = "" | "new" | "gone";

/**
 * Keeps what left a list on the page while it slides away, and marks what came after the first
 * look as new. `quiet` (a filter changed, say) lets things come and go without either.
 */
export function usePresence<T>(
  list: T[],
  key: (item: T) => string,
  quiet: unknown = 0,
): { item: T; is: Presence }[] {
  const seen = useRef<{ list: { item: T; id: string }[]; quiet: unknown }>(undefined);
  const leaving = useRef(new Map<string, { item: T; after: string | undefined }>());
  const fresh = useRef(new Set<string>());
  const [, again] = useState(0);

  const now = list.map((item) => ({ item, id: key(item) }));
  const ids = new Set(now.map((x) => x.id));
  const old = seen.current;
  if (old !== undefined && old.quiet === quiet) {
    const had = new Set(old.list.map((x) => x.id));
    for (const x of now) if (!had.has(x.id)) fresh.current.add(x.id);
    old.list.forEach((x, i) => {
      if (!ids.has(x.id) && !leaving.current.has(x.id)) {
        leaving.current.set(x.id, { item: x.item, after: old.list[i - 1]?.id });
        after(500, () => {
          leaving.current.delete(x.id);
          again((n) => n + 1);
        });
      }
    });
  } else {
    leaving.current.clear();
    fresh.current.clear();
  }
  for (const id of ids) leaving.current.delete(id);
  seen.current = { list: now, quiet };

  const out: { item: T; is: Presence; id: string }[] = now.map((x) => ({
    ...x,
    is: fresh.current.has(x.id) ? "new" : "",
  }));
  for (const [id, x] of leaving.current) {
    const i = x.after === undefined ? 0 : out.findIndex((o) => o.id === x.after) + 1;
    out.splice(i, 0, { item: x.item, is: "gone", id });
  }
  return out;
}

/** Numbers the parts of a page that arrive one after another. */
export function stagger(root: HTMLElement): void {
  root.querySelectorAll<HTMLElement>(".it").forEach((e, i) => {
    e.style.setProperty("--i", String(i));
  });
}

/** Calls f when el's box changes, and once at the start. */
export function useSize(
  el: RefObject<HTMLElement | null>,
  f: (e: HTMLElement) => void,
  deps: unknown[] = [],
): void {
  useLayoutEffect(() => {
    const e = el.current;
    if (e === null) return;
    f(e);
    const o = new ResizeObserver(() => {
      f(e);
    });
    o.observe(e);
    return () => {
      o.disconnect();
    };
  }, deps);
}

interface Piece {
  op: " " | "-" | "+";
  text: string;
}

/** What turns one text into another, word by word: what stays, what goes, what comes. */
export function words(from: string, to: string): Piece[] {
  const a = from.split(/(?<=\s)/);
  const b = to.split(/(?<=\s)/);
  const n = a.length;
  const m = b.length;
  const long = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
  const get = (i: number, j: number): number => long[i]?.[j] ?? 0;
  for (let i = n - 1; i >= 0; i--) {
    const row = long[i];
    if (row === undefined) continue;
    for (let j = m - 1; j >= 0; j--)
      row[j] = a[i] === b[j] ? get(i + 1, j + 1) + 1 : Math.max(get(i + 1, j), get(i, j + 1));
  }
  const out: Piece[] = [];
  const add = (op: Piece["op"], text: string): void => {
    const last = out.at(-1);
    if (last?.op === op) last.text += text;
    else out.push({ op, text });
  };
  let i = 0;
  let j = 0;
  while (i < n || j < m) {
    if (i < n && j < m && a[i] === b[j]) {
      add(" ", a[i] ?? "");
      i++;
      j++;
    } else if (i < n && (j >= m || get(i + 1, j) >= get(i, j + 1))) add("-", a[i++] ?? "");
    else add("+", b[j++] ?? "");
  }
  return out;
}
