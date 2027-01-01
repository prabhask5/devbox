/*
 * While a phone lies on its side and the page says "Turn your phone upright", nothing under it can be written in
 * or pressed, by a keyboard either: not the passcode, and no shortcut. The keyboard on the screen goes, which
 * would lie over the words. (WebKit leaves the cursor in a field that becomes inert, so it is taken out; and a
 * key still reaches whoever listens on the whole page, so it is stopped before that.) Turned back, the cursor is
 * where it was.
 * (It is the first thing that is loaded: of two that listen on the window, the first to ask hears it first.)
 */
const side = matchMedia(
  "(orientation: landscape) and (min-width: 540px) and (max-height: 500px) and (pointer: coarse)",
);
let had: Element | null = null;
const turned = (): void => {
  if (side.matches) {
    had = document.activeElement;
    if (had instanceof HTMLElement) had.blur();
    document.body.inert = true;
  } else {
    document.body.inert = false;
    if (had instanceof HTMLElement && had !== document.body && had.isConnected)
      had.focus({ preventScroll: true });
    had = null;
  }
};
side.addEventListener("change", turned);
addEventListener(
  "keydown",
  (e) => {
    // (Asked anew: WebKit tells of a turn a moment late. What the demo presses is no key of a person's.)
    if (!e.isTrusted || e.metaKey || e.ctrlKey || !matchMedia(side.media).matches) return;
    e.stopImmediatePropagation();
    e.preventDefault();
  },
  true,
);
if (side.matches) turned();

export {};
