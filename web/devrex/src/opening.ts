// How DevRex opens: the eyes of its icon are switched on, the spines snap out, it roars, and one goes
// in through an eye (opening-draw.ts). The ground is mint, so the icon is the drawing for the day
// (icon-day.svg). The page behind it is made meanwhile, on another thread than the one that draws.
import type { Said, Size } from "./opening-draw.ts";

const ONCE = "devrex-opened";

interface Run {
  fit: (to: Size) => void;
  stop: () => void;
}

/** On a thread of its own, where the browser draws there. */
function apart(
  cv: HTMLCanvasElement,
  size: Size,
  says: (w: Said | "failed") => void,
): Run | undefined {
  if (typeof cv.transferControlToOffscreen !== "function" || typeof Worker !== "function") return;
  let w: Worker;
  try {
    w = new Worker(new URL("./opening.worker.ts", import.meta.url), { type: "module" });
  } catch {
    return;
  }
  w.addEventListener("message", (e: MessageEvent<Said>) => {
    says(e.data);
  });
  w.addEventListener("error", () => {
    says("failed");
  });
  const canvas = cv.transferControlToOffscreen();
  w.postMessage({ canvas, size }, [canvas]);
  return {
    fit: (to) => {
      w.postMessage({ size: to });
    },
    stop: () => {
      w.terminate();
    },
  };
}

/** Plays it over whatever the page is. A tap or a key ends it, and presses nothing behind it. What it
 * gives back is there once the first frame is, which is when the page may begin to be busy. */
export function plays(over: () => void = () => undefined): Promise<void> {
  const root = document.documentElement;
  let cv = document.createElement("canvas");
  let run: Run | undefined;
  let gone = false;
  let seen = (): void => undefined;
  const first = new Promise<void>((r) => (seen = r));
  const size = (): Size => ({
    W: innerWidth,
    H: Math.max(innerHeight, cv.clientHeight),
    d: Math.min(2, devicePixelRatio),
  });
  const fit = (): void => run?.fit(size());
  const end = (e?: Event): void => {
    if (gone) return;
    gone = true;
    e?.preventDefault();
    e?.stopPropagation();
    run?.stop();
    removeEventListener("keydown", end, true);
    removeEventListener("resize", fit);
    cv.remove();
    delete root.dataset.opening;
    seen();
    over();
  };
  const says = (what: Said | "failed"): void => {
    if (gone) return;
    if (what === "drawn") {
      cv.dataset.drawn = "";
      seen();
    }
    // From here on something of the page is seen through it, and DevRex on it moves again (hidden()).
    else if (what === "through") root.dataset.opening = "through";
    else if (what === "over") end();
    else {
      // (Its thread did not begin: the page draws it, on a canvas that was not given away.)
      run?.stop();
      cv.remove();
      here();
    }
  };
  const lay = (): void => {
    cv = document.createElement("canvas");
    cv.className = "opening9";
    cv.setAttribute("aria-hidden", "true");
    cv.addEventListener("pointerdown", (e) => {
      e.preventDefault();
    });
    cv.addEventListener("click", end);
    document.body.append(cv);
  };
  const here = (): void => {
    lay();
    seen();
    const mine = cv;
    void import("./opening-draw.ts").then(({ runs }) => {
      if (!gone) run = runs(mine, size(), says);
    }, end);
  };
  root.dataset.opening = "";
  addEventListener("keydown", end, true);
  // An app on an iPhone gets its whole height a moment after it began.
  addEventListener("resize", fit);
  lay();
  run = apart(cv, size(), says);
  if (run === undefined) {
    cv.remove();
    here();
  }
  // A thread that is long in coming holds up nothing.
  setTimeout(seen, 250);
  return first;
}

/** Only when the app is started: from the Home Screen, or at its first page in a new tab. Not when a
 * tab is loaded again, and not for whoever follows a link to one of its pages. The page is made once
 * its first frame is there. */
export async function opens(base: string): Promise<void> {
  try {
    if (sessionStorage.getItem(ONCE) !== null) return;
    sessionStorage.setItem(ONCE, "1");
  } catch {
    return;
  }
  const app = matchMedia("(display-mode: standalone)").matches;
  const first = location.pathname.replace(/\/$/, "") === base && document.referrer === "";
  if (matchMedia("(prefers-reduced-motion: reduce)").matches || document.hidden) return;
  if (app || first) await plays();
}
