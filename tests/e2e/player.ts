/** What the demo gives the tests: its player, and how fast it goes (web/devrex/src/demo/player.ts). */
export interface Player {
  journeys: {
    on: {
      journeys: { id: string; name: string; steps: { part?: string }[] }[];
    };
    playing: { journey: number; step: number; held: boolean; going: boolean } | undefined;
    parts: { name: string; from: number; to: number }[];
    jumps: { journey: string; step: number; ms: number }[];
    took: Record<string, number[]>;
    missed: string[];
    far: () => number;
    ends: () => number[];
    start: (journey: number, part?: number) => void;
    stop: () => void;
  };
  journeysPace: (to: number) => void;
}

/** What of the page can be read or touched under the demo's dot, wherever the page is scrolled to.
 * A terminal on a phone is not asked: its lines run nearer to the edge than any page, and
 * a wider margin would cost the live terminal a column.
 * It runs in the page. */
export function underDot(): string[] {
  const dot = document.querySelector(".demo-dot");
  if (dot === null) throw new Error("there is no dot");
  const zone = dot.getBoundingClientRect();
  // All that is seen of something: what scrolls it cuts it, and how far it comes up and down.
  const seen = (r: DOMRect, e: Element): { l: number; r: number; t: number; b: number } => {
    const is = { l: r.left, r: r.right, t: r.top, b: r.bottom };
    let at: Element | null = e;
    for (; at !== null; at = at.parentElement) {
      const s = getComputedStyle(at);
      const cut = at.getBoundingClientRect();
      if (s.overflowX !== "visible") {
        is.l = Math.max(is.l, cut.left);
        is.r = Math.min(is.r, cut.right);
      }
      if (/auto|scroll/.test(s.overflowY)) {
        is.t -= at.scrollHeight - at.clientHeight - at.scrollTop;
        is.b += at.scrollTop;
      }
      if (s.position === "fixed") break;
    }
    return is;
  };
  const shown = (e: Element): boolean =>
    e.checkVisibility({ opacityProperty: true, visibilityProperty: true }) &&
    e.closest("[inert], [aria-hidden='true']") === null;
  const hit = (r: DOMRect, e: Element): boolean => {
    if (r.width === 0 || r.height === 0) return false;
    const is = seen(r, e);
    return (
      Math.min(is.r, zone.right) - Math.max(is.l, zone.left) > 0.5 &&
      is.b > zone.top &&
      is.t < zone.bottom
    );
  };
  const is: string[] = [];
  for (const e of document.querySelectorAll(
    "#app a, #app button, #app input, #app textarea, #app select, #app [role=button]",
  ))
    if (shown(e) && hit(e.getBoundingClientRect(), e))
      is.push(`${e.tagName}.${e.getAttribute("class") ?? ""} ${e.textContent.slice(0, 30)}`);
  const texts = document.createTreeWalker(
    document.getElementById("app") ?? document.body,
    NodeFilter.SHOW_TEXT,
  );
  for (let t = texts.nextNode(); t !== null; t = texts.nextNode()) {
    const e = t.parentElement;
    if (
      // (Undefined where there is no element, which is nothing to see either.)
      e?.closest(".xterm") !== null ||
      (t.textContent ?? "").trim() === "" ||
      !shown(e)
    )
      continue;
    const range = document.createRange();
    range.selectNodeContents(t);
    if ([...range.getClientRects()].some((r) => hit(r, e)))
      is.push(`text ${(t.textContent ?? "").slice(0, 40)}`);
  }
  return is;
}

/** What stands beside the middle it belongs to: what DevRex says, a warning, a sheet, and all a full screen is made
 * of. The middle is the window's where a screen or a sheet lies over all of it, else that of what is beside the
 * sidebar. It runs in the page. */
export function aside(): string[] {
  const seen = (e: Element): boolean =>
    e.checkVisibility({ opacityProperty: true, visibilityProperty: true }) &&
    e.getBoundingClientRect().width > 0;
  const middle = (e: Element): number => {
    const r = e.getBoundingClientRect();
    return r.left + r.width / 2;
  };
  const all = (of: string): Element[] => [...document.querySelectorAll(`#app ${of}`)].filter(seen);
  const over = all(".full").length > 0;
  const main = document.querySelector("#app .main");
  const side = document.querySelector("#app .side");
  const page = over || side === null || main === null ? innerWidth / 2 : middle(main);
  const out: string[] = [];
  const say = (what: string, at: number, of: number, most = 1.5): void => {
    if (Math.abs(at - of) > most)
      out.push(`${what}, ${String(Math.round(at - of))} beside the middle`);
  };
  for (const e of all(":is(.slip, .zwarn)")) say(e.className, middle(e), page);
  for (const full of all(".full")) {
    const parts = [...full.children].filter((e) => {
      const { position, display } = getComputedStyle(e);
      return position !== "absolute" && display !== "none" && e.getBoundingClientRect().width > 0;
    });
    // The picture and the keys of a way in stand side by side: their two columns are in the middle, and what is in
    // each is as wide as it is.
    const rects = parts.map((e) => e.getBoundingClientRect());
    const [one, two] = rects;
    if (one !== undefined && two !== undefined && one.right <= two.left) {
      const left = Math.min(...rects.map((r) => r.left));
      const right = Math.max(...rects.map((r) => r.right));
      say(parts.map((e) => e.className).join(" and "), (left + right) / 2, innerWidth / 2, 16);
    } else
      for (const e of parts) if (seen(e)) say(e.className || e.tagName, middle(e), innerWidth / 2);
  }
  return out;
}

/** What looks broken although every word of it is there: words nobody can read on what they lie on, words that are cut
 * through, a sign that touches the edge of its box, and what DevRex says over what the user has in hand. What moves is
 * left out until it stands. It runs in the page. */
export function faults(): string[] {
  const app = document.getElementById("app");
  if (app === null) return [];
  const moving = new Set(
    document
      .getAnimations()
      .filter(
        (a) => a.playState === "running" && a.effect?.getComputedTiming().iterations !== Infinity,
      )
      .map((a) => (a.effect instanceof KeyframeEffect ? a.effect.target : null)),
  );
  const up = (e: Element): Element[] => {
    const all: Element[] = [];
    for (let at: Element | null = e; at !== null; at = at.parentElement) all.push(at);
    return all;
  };
  const stands = (e: Element): boolean =>
    e.checkVisibility({ opacityProperty: true, visibilityProperty: true }) &&
    e.closest("[inert], [aria-hidden='true'], .xterm, option") === null &&
    !up(e).some((x) => moving.has(x)) &&
    up(e).reduce((o, x) => o * Number(getComputedStyle(x).opacity), 1) > 0.5;
  const name = (e: Element): string =>
    `${e.tagName.toLowerCase()}.${(e.getAttribute("class") ?? "").trim().replace(/\s+/g, ".")}`;
  const paint = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  type Rgba = [number, number, number, number];
  const rgba = (colour: string): Rgba => {
    if (paint === null) return [0, 0, 0, 0];
    paint.clearRect(0, 0, 1, 1);
    paint.fillStyle = colour;
    paint.fillRect(0, 0, 1, 1);
    const [r = 0, g = 0, b = 0, a = 0] = paint.getImageData(0, 0, 1, 1).data;
    return [r, g, b, a / 255];
  };
  const over = (top: Rgba, under: Rgba): Rgba => {
    const mix = (i: 0 | 1 | 2): number => top[i] * top[3] + under[i] * (1 - top[3]);
    return [mix(0), mix(1), mix(2), 1];
  };
  const light = (c: Rgba): number => {
    const part = (v: number): number =>
      v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4;
    return 0.2126 * part(c[0]) + 0.7152 * part(c[1]) + 0.0722 * part(c[2]);
  };
  /** The colours below a point of something, from the top to the first that is not seen through; none over a picture. */
  const ground = (e: Element, x: number, y: number): Rgba | undefined => {
    const there = document.elementsFromPoint(x, y);
    const from = there.indexOf(e);
    if (from < 0) return undefined; // something lies over it
    const layers: Rgba[] = [];
    for (const at of there.slice(from)) {
      const s = getComputedStyle(at);
      if (s.backgroundImage !== "none") return undefined;
      const c = rgba(s.backgroundColor);
      if (c[3] > 0) layers.push(c);
      if (c[3] > 0.98) return layers.reduceRight((under, top) => over(top, under));
    }
    return undefined;
  };
  const out: string[] = [];
  const texts = document.createTreeWalker(app, NodeFilter.SHOW_TEXT);
  for (let t = texts.nextNode(); t !== null; t = texts.nextNode()) {
    const e = t.parentElement;
    const words = (t.textContent ?? "").trim();
    if (e === null || words === "" || !stands(e)) continue;
    const range = document.createRange();
    range.selectNodeContents(t);
    const lines = [...range.getClientRects()].filter((r) => r.width > 1 && r.height > 1);
    const first = lines[0];
    const last = lines.at(-1);
    if (first === undefined || last === undefined || first.top > innerHeight || last.bottom < 0)
      continue;
    const says = `“${words.slice(0, 40)}” in ${name(e.parentElement ?? e)}`;
    const s = getComputedStyle(e);
    const on = ground(e, (first.left + first.right) / 2, (first.top + first.bottom) / 2);
    if (on !== undefined) {
      const a = light(over(rgba(s.color), on));
      const b = light(on);
      if ((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05) < 2) out.push(`can't be read: ${says}`);
    }
    // A line's box is higher than its letters.
    const spare = parseFloat(s.fontSize) * 0.2;
    for (const box of up(e)) {
      // (What leaves the screen goes behind the app's own edge.)
      if (box.matches(".app")) break;
      const by = getComputedStyle(box);
      if (by.overflowY === "visible" || by.webkitLineClamp !== "none") continue;
      if (/auto|scroll/.test(by.overflowY)) break;
      const c = box.getBoundingClientRect();
      const cut = (r: DOMRect): boolean =>
        r.bottom > c.top &&
        r.top < c.bottom &&
        (r.top + spare < c.top || r.bottom - spare > c.bottom);
      if (lines.some(cut)) out.push(`cut through by ${name(box)}: ${says}`);
    }
  }
  for (const e of app.querySelectorAll("svg")) {
    const r = e.getBoundingClientRect();
    if (r.width < 8 || r.width > 40 || !stands(e)) continue;
    const box = up(e)
      .slice(1)
      .find((x) => rgba(getComputedStyle(x).backgroundColor)[3] > 0.5);
    if (box === undefined || parseFloat(getComputedStyle(box).borderTopLeftRadius) < 8) continue;
    const b = box.getBoundingClientRect();
    if (b.width < r.width * 3 || b.width >= innerWidth) continue;
    const apart = Math.min(r.left - b.left, b.right - r.right);
    if (apart > -r.width && apart < 3) out.push(`a sign at the edge of ${name(box)}`);
  }
  for (const slip of document.querySelectorAll(".slip:not(.out)")) {
    if (!stands(slip)) continue;
    const a = slip.getBoundingClientRect();
    for (const e of document.querySelectorAll(".ph .ov.on:not(.out) .sheet, .app.ph .comp")) {
      const b = e.getBoundingClientRect();
      if (stands(e) && a.bottom > b.top + 1 && b.height < innerHeight - a.height - 80)
        out.push(`“${slip.textContent.slice(0, 40)}” lies over ${name(e)}`);
    }
  }
  return out;
}
