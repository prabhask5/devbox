// What a journey is made of, and the hand that goes through it: it finds what is meant on the page,
// goes there, and presses, types or chooses as a person would.
import { reduced } from "../motion.ts";
import { paced, real } from "./clock.ts";
import type { World } from "./world.ts";

/** Something on the page: by the words on it, or by a selector that begins with a point, a hash or
 * a bracket. */
export type Find = string | RegExp | (() => Element | null | undefined);
export type Does =
  /** Presses it; `among` narrows where it is looked for. */
  | { tap: Find; among?: string }
  /** Holds a finger on it. */
  | { press: Find }
  | { type: Find; text: string }
  | { choose: string; to: string }
  /** A passcode on the keypad. */
  | { pad: string }
  /** Goes down (or up) to it. */
  | { see: Find }
  /** Moves something with the finger, by so many points. */
  | { drag: Find; by: [number, number] }
  /** Something that happens elsewhere: an agent, another device, the server. */
  | { then: (w: World) => unknown }
  /** Looks at it for a while longer. */
  | { wait: number };
export interface Step {
  /** A part of the journey begins here, and is called this. */
  part?: string;
  /** What is happening, in one short sentence: it has two lines of the bar. */
  says: string;
  /** What is done once that was read. */
  do?: Does | Does[];
  /** Something goes on by itself, and is watched until this is so. */
  until?: (w: World) => boolean;
  /** Only where there is a phone's page, or a computer's. */
  on?: "phone" | "computer";
}
export interface Journey {
  id: string;
  name: string;
  says: string;
  /** Where it begins, and how the world is then. */
  to?: string;
  first?: (w: World) => void;
  steps: Step[];
}
export const doesOf = (s: Step): Does[] =>
  s.do === undefined ? [] : Array.isArray(s.do) ? s.do : [s.do];

const wait = (ms: number): Promise<void> => new Promise((go) => setTimeout(go, ms));
const PRESSED = "button, a, select, label, [role=button], [role=option], [role=radio], [tabindex]";
const GOES = ".push-out, .pop-out, .leave, .ov.out, .slip.out, [inert]";

/** What is there to be pressed: whatever lies over the rest, else the page. */
function root(): Element {
  const over = [...document.querySelectorAll(".app.over .ov.on:not(.out)")].at(-1);
  if (over !== undefined) return over;
  return (
    [...document.querySelectorAll("#app .full")].at(-1) ??
    document.getElementById("app") ??
    document.body
  );
}
const seen = (e: Element): boolean => e.checkVisibility() && e.closest(GOES) === null;

/** What the page has of it now. */
export function find(what: Find, among = ""): HTMLElement | undefined {
  if (typeof what === "function") {
    const e = what();
    return e instanceof HTMLElement ? e : undefined;
  }
  // What DevRex says by itself lies over everything, a sheet too.
  const places = [root(), ...document.querySelectorAll("#app .slips")];
  if (typeof what === "string" && /^[.#[]/.test(what))
    return places
      .flatMap((p) => [...p.querySelectorAll<HTMLElement>(what)])
      .find((e) => seen(e) && (among === "" || e.closest(among) !== null));
  for (const place of places)
    for (const e of place.querySelectorAll<HTMLElement>(PRESSED)) {
      if (!seen(e) || (among !== "" && e.closest(among) === null)) continue;
      if (e instanceof HTMLButtonElement && e.disabled) continue;
      const label = (e.getAttribute("aria-label") ?? "").trim();
      const text = e.textContent.trim();
      if (
        typeof what === "string"
          ? text === what || label === what
          : what.test(text) || what.test(label)
      )
        return e;
    }
  return undefined;
}
/** The smallest thing of a kind with these words in it. */
export const having =
  (selector: string, words: string | RegExp): (() => Element | undefined) =>
  () => {
    const all = [...root().querySelectorAll(selector)].filter(
      (e) =>
        seen(e) &&
        (typeof words === "string" ? e.textContent.includes(words) : words.test(e.textContent)),
    );
    return all.find((e) => !all.some((x) => x !== e && e.contains(x)));
  };
/** A button of something with these words in it. */
export const its =
  (selector: string, words: string, button: string): (() => Element | undefined) =>
  () =>
    [...(having(selector, words)()?.querySelectorAll("button, a") ?? [])].find(
      (b) => b.textContent.trim() === button || b.getAttribute("aria-label") === button,
    );

const field = (what: Find): HTMLElement | undefined => {
  if (typeof what !== "string" || /^[.#[]/.test(what)) return find(what);
  return [
    ...root().querySelectorAll<HTMLElement>("input, textarea, select, [contenteditable]"),
  ].find(
    (e) =>
      seen(e) &&
      (e.getAttribute("aria-label") === what ||
        e.getAttribute("placeholder") === what ||
        e.closest("label")?.textContent.trim().startsWith(what) === true),
  );
};
const targetOf = (p: Does): HTMLElement | undefined =>
  "tap" in p
    ? find(p.tap, p.among)
    : "press" in p
      ? find(p.press)
      : "type" in p
        ? field(p.type)
        : "choose" in p
          ? field(p.choose)
          : "pad" in p
            ? find(".keypad:not([aria-busy=true]) .keys9")
            : "see" in p
              ? find(p.see)
              : "drag" in p
                ? find(p.drag)
                : undefined;

/** What scrolls a thing. */
function scroller(e: Element): HTMLElement | undefined {
  for (let p = e.parentElement; p !== null; p = p.parentElement) {
    const { overflowY } = getComputedStyle(p);
    if (/auto|scroll/.test(overflowY) && p.scrollHeight > p.clientHeight + 4) return p;
  }
  return undefined;
}
/** How much of it is to be seen: what floats over it is taken off. */
function room(e: Element, box: DOMRect): { top: number; foot: number } {
  const face = document.querySelector<HTMLElement>(".demo-bar .face:not([inert])");
  const own = e.closest(".sheet") === null;
  const bar = own ? document.querySelector("#app .tabs")?.getBoundingClientRect() : undefined;
  return {
    top: Math.max(box.top, face === null || !own ? 0 : face.getBoundingClientRect().bottom + 10),
    foot: Math.min(box.bottom, bar === undefined || bar.height === 0 ? innerHeight : bar.top - 8),
  };
}

export class Hand {
  /** Brought to a step: nothing is shown and nothing takes time. */
  fast = false;
  constructor(
    private readonly world: () => World,
    private readonly finger: () => HTMLElement | null,
  ) {}
  private async until(ok: () => boolean, most: number): Promise<boolean> {
    const end = Date.now() + most * paced();
    // Rushed, that is over at once, and what a page has to fetch or draw first is not there so soon.
    const least = real.now() + 1500;
    while (!ok()) {
      if (Date.now() > end && real.now() > least) return false;
      await wait(this.fast ? 4 : 30);
    }
    return true;
  }
  /** The page has come to rest: what was pressed is done, and what was asked for is there. */
  async rest(): Promise<void> {
    await wait(this.fast ? 4 : 160);
    await this.until(
      () =>
        this.world().ui() !== undefined &&
        document.querySelector(
          "#app :is(.push-in, .push-out, .pop-in, .pop-out, .leave, .ov.out, .slip.out, .keypad[aria-busy=true])",
        ) === null,
      this.fast ? 3000 : 6000,
    );
    await wait(this.fast ? 4 : 160);
  }
  private async scrollTo(e: HTMLElement, first: boolean): Promise<void> {
    const s = scroller(e);
    if (s === undefined) return;
    const r = e.getBoundingClientRect();
    const box = room(e, s.getBoundingClientRect());
    if (!first && r.top >= box.top - 4 && Math.min(r.bottom, r.top + 90) <= box.foot + 4) return;
    const by = first ? r.top - box.top - 14 : (r.top + r.bottom) / 2 - (box.top + box.foot) / 2;
    const from = s.scrollTop;
    const to = Math.min(s.scrollHeight - s.clientHeight, Math.max(0, from + by));
    if (Math.abs(to - from) < 2) return;
    if (this.fast || reduced()) {
      s.scrollTop = to;
      await wait(4);
      return;
    }
    const ms = Math.min(900, 340 + Math.abs(to - from) * 0.5);
    const began = performance.now();
    for (;;) {
      const p = Math.min(1, (performance.now() - began) / ms);
      s.scrollTop = from + (to - from) * (p < 0.5 ? 4 * p ** 3 : 1 - (2 - 2 * p) ** 3 / 2);
      if (p >= 1) return;
      await new Promise((go) => requestAnimationFrame(go));
    }
  }
  /** The finger comes, and presses. */
  private async touch(e: HTMLElement, quick = false, stays = false): Promise<void> {
    const f = this.finger();
    if (this.fast || f === null) return;
    const r = e.getBoundingClientRect();
    const x = r.left + Math.min(r.width / 2, 150);
    const y = r.top + r.height / 2;
    const at = (dx: number, dy: number): string => `${String(x + dx)}px ${String(y + dy)}px`;
    if (!quick && !reduced())
      await f.animate(
        [
          { translate: at(46, 90), opacity: 0, scale: 1.25 },
          { translate: at(0, 0), opacity: 1, scale: 1 },
        ],
        { duration: 440, easing: "cubic-bezier(0.3, 0.6, 0.2, 1)", fill: "forwards" },
      ).finished;
    await f.animate(
      [
        { translate: at(0, 0), opacity: 1, scale: 1 },
        { translate: at(0, 0), opacity: 1, scale: 0.72 },
      ],
      { duration: quick ? 60 : 130, easing: "ease-out", fill: "forwards" },
    ).finished;
    if (!stays) this.lift(at(0, 0), quick);
  }
  private lift(at: string, quick = false): void {
    this.finger()?.animate(
      [
        { translate: at, opacity: 1, scale: 0.72 },
        { translate: at, opacity: 0, scale: 1.5 },
      ],
      { duration: quick ? 160 : 340, easing: "ease-out", fill: "forwards" },
    );
  }
  private put(e: HTMLElement, value: string, event: string): void {
    if (e.isContentEditable) e.textContent = value;
    else if (
      e instanceof HTMLInputElement ||
      e instanceof HTMLSelectElement ||
      e instanceof HTMLTextAreaElement
    ) {
      e.value = value;
      if (e instanceof HTMLTextAreaElement) e.setSelectionRange(value.length, value.length);
    }
    e.dispatchEvent(new Event(event, { bubbles: true }));
  }

  /** Does one part. False where what it is about is not on the page. */
  async do(p: Does): Promise<boolean> {
    if ("then" in p) {
      await p.then(this.world());
      return true;
    }
    if ("wait" in p) {
      await wait(p.wait);
      return true;
    }
    if (!(await this.until(() => targetOf(p) !== undefined, this.fast ? 2500 : 4000))) return false;
    let e = targetOf(p);
    if (e === undefined) return false;
    await this.scrollTo(e, "see" in p);
    if ("see" in p) return true;
    e = targetOf(p) ?? e;
    if ("pad" in p) {
      for (const [i, digit] of Array.from(p.pad).entries()) {
        // (what was typed before is looked at first, and the dots are empty again)
        if (i === 0) await this.until(() => find(".dots9 .on") === undefined, 3000);
        const key = [...e.querySelectorAll<HTMLElement>("button")].find(
          (k) => k.textContent === digit,
        );
        if (key === undefined) return false;
        await this.touch(key, i > 0);
        key.click();
        await wait(this.fast ? 1 : 90);
      }
      return true;
    }
    if ("drag" in p) return this.drags(e, p.by);
    await this.touch(e, false, "press" in p);
    const r = e.getBoundingClientRect();
    const at = {
      clientX: r.left + r.width / 2,
      clientY: r.top + r.height / 2,
      bubbles: true,
      cancelable: true,
    };
    if ("press" in p) {
      e.dispatchEvent(new PointerEvent("pointerdown", { ...at, pointerId: 77 }));
      await wait(620);
      e.dispatchEvent(new PointerEvent("pointerup", { ...at, pointerId: 77 }));
      this.lift(`${String(at.clientX)}px ${String(at.clientY)}px`);
    } else if ("tap" in p) {
      e.dispatchEvent(new PointerEvent("pointerdown", { ...at, pointerId: 77 }));
      e.dispatchEvent(new PointerEvent("pointerup", { ...at, pointerId: 77 }));
      if (e.matches("input, textarea, [contenteditable]")) e.focus({ preventScroll: true });
      e.click();
    } else if ("choose" in p) {
      if (!(e instanceof HTMLSelectElement)) return false;
      // Some lists are only read once they are opened.
      e.dispatchEvent(new PointerEvent("pointerdown", { ...at, pointerId: 77 }));
      const { options } = e;
      const wanted = (): HTMLOptionElement | undefined =>
        [...options].find((o) => o.value === p.to || o.text === p.to);
      await this.until(() => wanted() !== undefined, 2000);
      const to = wanted();
      if (to === undefined) return false;
      // The list itself is the system's: only what comes of it can be shown.
      this.put(e, to.value, "change");
    } else if (this.fast || p.text === "") this.put(e, p.text, "input");
    else
      for (let n = 1; n <= p.text.length; n++) {
        this.put(targetOf(p) ?? e, p.text.slice(0, n), "input");
        await wait(Math.min(52, 1500 / p.text.length));
      }
    return true;
  }
  /** A finger goes down on it, moves, and lets go. */
  private async drags(e: HTMLElement, [dx, dy]: [number, number]): Promise<boolean> {
    const r = e.getBoundingClientRect();
    const x = r.left + r.width / 2;
    const y = r.top + r.height / 2;
    await this.touch(e, false, true);
    const send = (type: string, p: number): void => {
      const at = { clientX: x + dx * p, clientY: y + dy * p };
      e.dispatchEvent(
        new PointerEvent(type, { ...at, pointerId: 77, bubbles: true, cancelable: true }),
      );
      const f = this.finger();
      if (!this.fast && f !== null)
        f.animate(
          [
            {
              translate: `${String(at.clientX)}px ${String(at.clientY)}px`,
              opacity: 1,
              scale: 0.72,
            },
          ],
          {
            duration: 1,
            fill: "forwards",
          },
        );
    };
    send("pointerdown", 0);
    for (let i = 1; i <= 24; i++) {
      send("pointermove", i / 24);
      await wait(this.fast ? 1 : 22);
    }
    send("pointerup", 1);
    this.lift(`${String(x + dx)}px ${String(y + dy)}px`);
    return true;
  }
}

/** A journey writes by itself, and a page often begins in its field: without this a phone's own
 * keyboard would come up over what is shown. Gives it back once the page is the user's again. */
export function keyboardDown(): () => void {
  // eslint-disable-next-line @typescript-eslint/unbound-method -- called with its element below
  const { focus } = HTMLElement.prototype;
  const had = new Map<HTMLElement, string>();
  HTMLElement.prototype.focus = function (this: HTMLElement, how?: FocusOptions) {
    if (!had.has(this)) had.set(this, this.inputMode);
    this.inputMode = "none";
    focus.call(this, how);
  };
  return () => {
    HTMLElement.prototype.focus = focus;
    for (const [e, mode] of had)
      if (mode === "") e.removeAttribute("inputmode");
      else e.inputMode = mode;
  };
}
