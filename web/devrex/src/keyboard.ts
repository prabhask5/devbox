/** Keeps the app in what an on-screen keyboard leaves of the window. A browser on a phone lays its
 * keyboard over the page and moves the page only as far as the field, so what stands under it, the
 * button that saves included, could be neither seen nor reached. */
export function roomForKeyboard(): void {
  const seen = window.visualViewport;
  if (seen === null) return;
  const root = document.documentElement;
  const fit = (): void => {
    // Zoomed in with two fingers it is smaller as well, and that is no keyboard.
    const up = seen.scale < 1.01 && root.clientHeight - seen.height > 120;
    const had = root.dataset.keys !== undefined;
    if (!up) {
      if (had) delete root.dataset.keys;
      return;
    }
    root.style.setProperty("--seen", `${String(Math.round(seen.height))}px`);
    root.style.setProperty("--above", `${String(Math.max(0, Math.round(seen.offsetTop)))}px`);
    root.dataset.keys = "";
    if (!had) document.activeElement?.scrollIntoView({ block: "nearest" });
  };
  seen.addEventListener("resize", fit);
  seen.addEventListener("scroll", fit);
  // Safari may say it before its keyboard is whole, and then no more.
  addEventListener("focusin", () => {
    for (const ms of [250, 600, 1200]) setTimeout(fit, ms);
  });
}
