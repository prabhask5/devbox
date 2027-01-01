/*
 * While a phone lies on its side and the page says "Turn your phone upright", a keyboard writes and presses nothing
 * under it: not the passcode, and no shortcut. The keyboard on the screen goes, which would lie over the words; so the
 * cursor is taken out of its field, and the page hears nothing of that: an editor that closes when it is left stays
 * open. Turned back, the cursor is where it was. Fingers meet the words, so the page need not be `inert`, which a
 * journey of the demo would stumble over.
 * (It is the first thing that is loaded: of two that listen on the window, the first to ask hears it first.)
 */
const side = matchMedia(
  "(orientation: landscape) and (min-width: 540px) and (max-height: 500px) and (pointer: coarse)",
);
let had: Element | null = null;
let quiet = false;
const quietly = (what: () => void): void => {
  quiet = true;
  what();
  quiet = false;
};
for (const word of ["blur", "focusout", "change", "focus", "focusin"])
  addEventListener(
    word,
    (e) => {
      if (quiet) e.stopImmediatePropagation();
    },
    true,
  );
const turned = (): void => {
  const field = had;
  had = null;
  if (side.matches) {
    const at = document.activeElement;
    had = at;
    if (at instanceof HTMLElement)
      quietly(() => {
        at.blur();
      });
  } else if (
    field instanceof HTMLElement &&
    field.isConnected &&
    document.activeElement === document.body
  )
    quietly(() => {
      field.focus({ preventScroll: true });
    });
};
side.addEventListener("change", turned);
addEventListener(
  "keydown",
  (e) => {
    // (Asked anew: WebKit tells of a turn a moment late. What the demo presses is no key of a person's.)
    if (!e.isTrusted || !matchMedia(side.media).matches) return;
    e.stopImmediatePropagation();
    if (!e.metaKey && !e.ctrlKey) e.preventDefault(); // (the browser's own go on: to load the page again, say)
  },
  true,
);
if (side.matches) turned();

export {};
