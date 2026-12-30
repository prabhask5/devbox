// What says that this is the demo and leads through it: a sign that grows out of a dot at the right edge, and goes
// back into it at the first touch of the page. The dot is all there is of the demo's own, whatever was open: the sign,
// the list of journeys or the bar of one. It stands in the page's own margin, where nothing of the page ever is.
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { JSX } from "preact";
import { reduced } from "../motion.ts";
import { keep, read } from "./kept.ts";

/** It was put away once in this tab, and stays a dot until that is touched. */
const AWAY = "devrex-demo-away";
const GROW_MS = 260;

/** Where a passcode is asked for that somebody has already, and not where one is chosen. */
const ASKS = '#app .keypad[aria-label="Your passcode"]';

/** Whether the page asks for the passcode now. */
export function useAsked(): boolean {
  const [asked, set] = useState(false);
  useLayoutEffect(() => {
    const look = (): void => {
      set(document.querySelector(ASKS)?.closest(".out") === null);
    };
    look();
    const watching = new MutationObserver(look);
    const app = document.getElementById("app");
    if (app !== null)
      watching.observe(app, { childList: true, subtree: true, attributeFilter: ["class"] });
    return () => {
      watching.disconnect();
    };
  }, []);
  return asked;
}

/** Whether the sign is open. A touch or a letter on the page puts it away, and is the page's all the same. */
export function useSign(): [boolean, (is: boolean) => void] {
  const [open, set] = useState(false);
  const put = (is: boolean): void => {
    set(is);
    if (!is) keep(AWAY, true);
  };
  // The first time it grows out of the dot, once the app has opened.
  useEffect(() => {
    if (read<boolean>(AWAY) === true) return;
    const root = document.documentElement;
    const grow = (): boolean => {
      if (root.dataset.opening !== undefined) return false;
      set(true);
      return true;
    };
    if (grow()) return;
    const watching = new MutationObserver(() => {
      if (grow()) watching.disconnect();
    });
    watching.observe(root, { attributeFilter: ["data-opening"] });
    return () => {
      watching.disconnect();
    };
  }, []);
  // Before it is painted: a key pressed at the sight of it is heard.
  useLayoutEffect(() => {
    if (!open) return;
    const away = (e: Event): void => {
      if (!e.isTrusted || (e.target instanceof Element && e.target.closest(".demo-layer") !== null))
        return;
      put(false);
    };
    const typed = (e: KeyboardEvent): void => {
      if (e.key === "Escape") put(false);
      else if (e.key.length === 1 && !e.metaKey && !e.ctrlKey && !e.altKey) away(e);
    };
    // At the end of the touch, or when it turns into scrolling: where something appears under a finger that is
    // still down (the dot does), WebKit takes the touch for a look and the page never gets its click.
    addEventListener("click", away, true);
    addEventListener("pointercancel", away, true);
    addEventListener("keydown", typed, true);
    return () => {
      removeEventListener("click", away, true);
      removeEventListener("pointercancel", away, true);
      removeEventListener("keydown", typed, true);
    };
  }, [open]);
  return [open, put];
}

/** The dot. What takes a finger for it is as wide as the page's margin, so that it takes none of the page's. */
export const Dot = ({
  name,
  there,
  open,
}: {
  name: string;
  /** Nothing else of the demo's is open. */
  there: boolean;
  open: () => void;
}): JSX.Element => (
  <button
    type="button"
    class="demo-dot"
    aria-label={name}
    data-there={there ? "" : undefined}
    inert={!there}
    onClick={open}
  >
    <span />
  </button>
);

export function Sign({
  open,
  code,
  journeys,
  exit,
  away,
}: {
  open: boolean;
  /** What opens the page that is there: it says so at the head of the screen until it was typed. */
  code: string | undefined;
  journeys: () => void;
  exit: () => void;
  away: () => void;
}): JSX.Element {
  const pill = useRef<HTMLDivElement>(null);
  const moves = useRef<Animation>(undefined);
  const was = useRef(false);
  useLayoutEffect(() => {
    const e = pill.current;
    const dot = document.querySelector(".demo-dot span");
    if (e === null || dot === null || was.current === open) return;
    was.current = open;
    moves.current?.cancel();
    if (reduced()) return;
    const [a, b] = [e.getBoundingClientRect(), dot.getBoundingClientRect()];
    const side = (a.height - b.height) / 2;
    const small = {
      clipPath: `inset(${String(side)}px 0px ${String(side)}px ${String(a.width - b.width)}px round ${String(b.width / 2)}px)`,
      transform: `translate(${String(b.right - a.right)}px, ${String(b.top - side - a.top)}px)`,
      visibility: "visible",
    };
    const whole = {
      clipPath: `inset(0px 0px 0px 0px round ${String(a.height / 2)}px)`,
      transform: "none",
      visibility: "visible",
    };
    moves.current = e.animate(open ? [small, whole] : [whole, small], {
      duration: GROW_MS,
      easing: open ? "cubic-bezier(0.2, 0.9, 0.3, 1.04)" : "cubic-bezier(0.4, 0, 0.2, 1)",
    });
  }, [open]);
  return (
    <div
      class={`demo-sign ${code === undefined ? "" : "asks"}`}
      ref={pill}
      role="region"
      aria-label="The demo"
      data-open={open ? "" : undefined}
      inert={!open}
    >
      <span>{code === undefined ? "Demo" : `Code ${code}`}</span>
      <button type="button" class="show" onClick={journeys}>
        Journeys
      </button>
      <button type="button" class="exit" onClick={exit}>
        Exit
      </button>
      {code === undefined ? (
        <button type="button" class="fold" aria-label="Collapse" title="Collapse" onClick={away}>
          <svg viewBox="0 0 24 24" aria-hidden="true">
            <path d="M9 5l7 7-7 7" />
          </svg>
        </button>
      ) : null}
    </div>
  );
}
