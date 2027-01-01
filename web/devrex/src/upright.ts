/*
 * While a phone lies on its side and the page says "Turn your phone upright", nothing reaches what is under it: no
 * key (so neither the passcode, nor a shortcut, nor the browser's own undo) and no tap, and no field there keeps the
 * cursor, so no text either. The keyboard on the screen goes with it, which would lie over the words. The page hears
 * nothing of that: an editor that closes when it is left stays open. Turned back, the cursor is where it was; where
 * something else took its place meanwhile, or lies over its field, the field is told now that it was left. The page is
 * not `inert`: a journey of the demo would stumble.
 * (When a phone counts as lying on its side stands in the style sheet and in the demo's player too, and its opposite
 * where a script asks how wide the page is: look for 500px.)
 * (It is the first thing that is loaded: of two that listen on the window, the first to ask hears it first.)
 */
const side = matchMedia(
  "(orientation: landscape) and (min-width: 540px) and (max-height: 500px) and (pointer: coarse)",
);
// (Asked anew each time: WebKit tells of a turn a moment late.)
const isSide = (): boolean => matchMedia(side.media).matches;
const isField = (e: EventTarget | null): e is HTMLElement =>
  e instanceof HTMLElement && (e.isContentEditable || e.matches("input, textarea"));
let had: HTMLElement | null = null;
let owed: EventTarget | null = null;
let quiet = false;
const takes = (field: HTMLElement): void => {
  had = field;
  quiet = true;
  field.blur();
  quiet = false;
};
/** Whether something lies over it: a question that came meanwhile. */
const isBehind = (field: HTMLElement): boolean => {
  const at = field.getBoundingClientRect();
  const top = document.elementFromPoint(at.x + at.width / 2, at.y + at.height / 2);
  return top !== null && !top.contains(field) && !field.contains(top);
};
const on = (words: string, does: (e: Event) => void): void => {
  for (const word of words.split(" ")) addEventListener(word, does, true);
};
on("blur focusout change focus focusin", (e) => {
  if (quiet) {
    if (e.type === "change") owed = e.target;
    e.stopImmediatePropagation();
  } else if (e.type === "focusin" && isField(e.target) && isSide()) takes(e.target);
  else if (e.target === owed && /blur|change/.test(e.type)) {
    owed = null;
    if (e.type === "blur") e.target?.dispatchEvent(new Event("change", { bubbles: true }));
  }
});
on("keydown pointerdown mousedown touchstart click", (e) => {
  if (!e.isTrusted || !isSide()) return; // (what the demo presses is nobody's)
  e.stopImmediatePropagation();
  if (e.type !== "touchstart") e.preventDefault(); // (that one may not be refused)
});
side.addEventListener("change", () => {
  const at = document.activeElement;
  if (side.matches) {
    if (isField(at)) takes(at);
    return;
  }
  const field = had;
  had = null;
  if (!field?.isConnected) return;
  if (isField(at) || isBehind(field)) {
    field.dispatchEvent(new FocusEvent("blur"));
    field.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
    return;
  }
  quiet = true;
  field.focus({ preventScroll: true });
  quiet = false;
});

export {};
