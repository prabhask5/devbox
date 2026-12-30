const mm = (q: string): boolean => matchMedia(q).matches;
/** Kept on the Home Screen, it has the whole screen. */
export const asApp = (): boolean => mm("(display-mode: standalone)");
const isApple = /iPhone|iPad|iPod|Macintosh/.test(navigator.userAgent);

/** The height of the screen. An app from an iPhone's Home Screen begins with a page that is shorter
 * by the status bar, and what stands at the bottom would hang above it until the phone is turned.
 * WebKit gives the page the whole screen once the document is taller than what it gave, and takes
 * it back as soon as the document is not: so the document stays that tall for good. */
export function wholeScreen(): void {
  if (!asApp() || !isApple || navigator.maxTouchPoints === 0) return;
  const root = document.documentElement;
  const look = (): void => {
    // `screen` keeps its upright numbers whichever way the phone is held.
    const { width, height } = screen;
    const full = mm("(orientation: landscape)") ? Math.min(width, height) : Math.max(width, height);
    // More than a status bar less is a window of its own size, as an iPad has.
    if (full - innerHeight < 100) root.style.setProperty("--screen", `${String(full)}px`);
    else if (root.dataset.keys === undefined) root.style.removeProperty("--screen");
  };
  look();
  for (const ms of [50, 150, 400, 1000, 2500]) setTimeout(look, ms);
  for (const e of ["resize", "pageshow", "orientationchange"]) addEventListener(e, look);
  document.addEventListener("visibilitychange", look);
}

/** What an iPhone shows between the tap on the icon and the page: it is asked for in the size of
 * this screen when the app is added to the Home Screen. */
export function launchImage(base: string): void {
  const d = devicePixelRatio;
  const link = document.createElement("link");
  link.rel = "apple-touch-startup-image";
  link.href = `${base}/launch/${String(Math.round(screen.width * d))}x${String(Math.round(screen.height * d))}.png`;
  document.head.append(link);
}

/** The height of the bar an iPhone lays above its keyboard, with the room around it. */
const BAR = 68;
/** Keeps the app in what an on-screen keyboard leaves of the window. A browser on a phone lays its
 * keyboard over the page and moves the page only as far as the field, so what stands under it, the
 * button that saves included, could be neither seen nor reached. */
export function roomForKeyboard(): void {
  const seen = window.visualViewport;
  if (seen === null) return;
  const root = document.documentElement;
  let least = 0;
  /** What is left above the keyboard. An iPhone lays a bar with arrows and a tick over the page, above
   * its keyboard. It first leaves that out of what it says is seen, and a moment later says it is
   * seen, while the bar still lies there: more by just that bar is therefore not believed. */
  const left = (): number => {
    const more = seen.height - least;
    if (isApple && least > 0 && more >= BAR - 12 && more <= BAR + 12) return least;
    return (least = seen.height);
  };
  const fit = (): void => {
    // Zoomed in with two fingers it is smaller as well, and that is no keyboard.
    const up = seen.scale < 1.01 && root.clientHeight - seen.height > 120;
    const had = root.dataset.keys !== undefined;
    if (!up) {
      least = 0;
      if (had) delete root.dataset.keys;
      return;
    }
    root.style.setProperty("--seen", `${String(Math.round(left()))}px`);
    root.style.setProperty("--above", `${String(Math.max(0, Math.round(seen.offsetTop)))}px`);
    root.dataset.keys = "";
    // The button that sends what is typed comes along.
    const at = document.activeElement;
    if (!had) (at?.closest("form") ?? at)?.scrollIntoView({ block: "nearest" });
  };
  seen.addEventListener("resize", fit);
  seen.addEventListener("scroll", fit);
  // Safari may say it before its keyboard is whole, and then no more.
  addEventListener("focusin", () => {
    for (const ms of [250, 600, 1200]) setTimeout(fit, ms);
  });
}

/** Which look was chosen, for the first frame of the next start. The demo opens in the one the app
 * has, and what is chosen in it is its tab's own: `/demo` has another place to keep it. */
const LOOK = "devrex-look";
const DEMO_LOOK = "devrex-look-demo";
const inDemo = /^\/demo(\/|$)/.test(location.pathname);
type Look = "night" | "day" | "system";
const isLook = (v: string | null): v is Look => v === "night" || v === "day" || v === "system";
export function keptLook(): Look {
  try {
    const own = inDemo ? sessionStorage.getItem(DEMO_LOOK) : null;
    const kept = isLook(own) ? own : localStorage.getItem(LOOK);
    return isLook(kept) ? kept : "system";
  } catch {
    return "system";
  }
}
export function keepLook(look: Look): void {
  try {
    if (inDemo) sessionStorage.setItem(DEMO_LOOK, look);
    else localStorage.setItem(LOOK, look);
  } catch {
    // Without storage it is the system's for the first frame.
  }
}
/** Night or day, on the page itself: what a browser paints beyond the app, and above and below an
 * iPhone's screen, is taken from there. Kept, so that the next start has it with its first frame. */
export function paint(night: boolean): void {
  const root = document.documentElement;
  root.dataset.night = night ? "1" : "0";
  for (const m of document.querySelectorAll('meta[name="theme-color"]'))
    m.setAttribute("content", night ? "#0e1225" : "#eceef6");
}
export function paintFirst(): void {
  const look = keptLook();
  paint(look === "system" ? mm("(prefers-color-scheme: dark)") : look === "night");
}
