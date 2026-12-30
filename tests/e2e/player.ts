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
