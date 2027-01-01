/*
 * While a phone lies on its side and the page says "Turn your phone upright", nothing reaches what is under it: no
 * key (so neither the passcode, nor a shortcut, nor the browser's own undo), no text, no tap. The keyboard on the
 * screen goes, which would lie over the words; so the cursor is taken out of its field, and the page hears nothing of
 * that: an editor that closes when it is left stays open. Turned back, the cursor is where it was, and a `change` that
 * was held back is told when the field is really left. The page is not `inert`: a journey of the demo would stumble.
 * (When a phone counts as lying on its side stands in the style sheet and in the demo's player too: change all three.)
 * (It is the first thing that is loaded: of two that listen on the window, the first to ask hears it first.)
 */
const side = matchMedia(
  "(orientation: landscape) and (min-width: 540px) and (max-height: 500px) and (pointer: coarse)",
);
// (Asked anew each time: WebKit tells of a turn a moment late.)
const isSide = (): boolean => matchMedia(side.media).matches;
const isField = (e: Element | null): e is HTMLElement =>
  e instanceof HTMLElement && (e.isContentEditable || e.matches("input, textarea"));
let had: Element | null = null;
let owed: EventTarget | null = null;
let quiet = false;
const on = (words: string, does: (e: Event) => void): void => {
  for (const word of words.split(" "))
    addEventListener(word, does, { capture: true, passive: false });
};
on("blur focusout change focus focusin", (e) => {
  if (quiet) {
    if (e.type === "change") owed = e.target;
    e.stopImmediatePropagation();
  } else if (e.target === owed && /blur|change/.test(e.type)) {
    owed = null;
    if (e.type === "blur") e.target?.dispatchEvent(new Event("change", { bubbles: true }));
  }
});
on("keydown beforeinput pointerdown mousedown touchstart click", (e) => {
  if (!e.isTrusted || !isSide()) return; // (what the demo presses is nobody's)
  e.stopImmediatePropagation();
  e.preventDefault();
});
side.addEventListener("change", () => {
  const at = document.activeElement;
  quiet = true;
  if (side.matches) {
    had = at;
    if (isField(at)) at.blur();
  } else if (isField(had) && had.isConnected && !isField(at)) had.focus({ preventScroll: true });
  quiet = false;
});

export {};
