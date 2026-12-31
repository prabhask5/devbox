// A press made twice is one press.

interface Pressed {
  at: number;
  x: number;
  y: number;
  what: Element | null;
  name: string;
}

const KEY = "button, a, label, input, select, summary, [role=button], [role=option]";
const named = (e: Element | null): string =>
  e === null ? "" : (e.getAttribute("aria-label") ?? e.textContent);

/** The labels that pass their presses on to this field. */
const labels = (e: Element | null): Element[] =>
  e !== null && "labels" in e ? [...((e as HTMLInputElement).labels ?? [])] : [];

/** For 350 ms after a press, a second one at the same spot does nothing where another thing to press has
 * come there meanwhile: *Delete* twice would take the next artifact too, *Stop* twice would send what is
 * written. What was drawn again under its own name is the same thing, and what is pressed by a program or
 * by a key has no spot. */
export function pressedOnce(): void {
  let had: Pressed | undefined;
  addEventListener(
    "click",
    (e) => {
      if (!e.isTrusted || e.detail === 0 || !(e.target instanceof Element)) return;
      const what = e.target.closest(KEY);
      // The browser passes a press on a label on to the label's field, as a click of its own at the same
      // spot. That is still the first press, so it neither stops here nor counts as the last one.
      if (had?.what != null && e.timeStamp - had.at < 350 && labels(what).includes(had.what))
        return;
      const now = { at: e.timeStamp, x: e.clientX, y: e.clientY, what, name: named(what) };
      const second =
        had !== undefined &&
        had.what !== null &&
        now.at - had.at < 350 &&
        Math.hypot(now.x - had.x, now.y - had.y) < 24;
      if (second && what !== null && what !== had?.what && now.name !== had?.name) {
        e.preventDefault();
        e.stopImmediatePropagation();
        return;
      }
      had = now;
    },
    true,
  );
  // Whoever types in between means the next press.
  addEventListener("keydown", () => (had = undefined), true);
}
