/** What the demo gives the tests: its player, and how fast it goes (web/devrex/src/demo/player.ts). */
export interface Player {
  journeys: {
    on: { journeys: { id: string; name: string; steps: { part?: string }[] }[] };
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
