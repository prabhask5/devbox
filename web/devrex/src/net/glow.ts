/** A change that came from another device: what shows it, in its place, glows for a moment. What is
 * read or written there does not move. */
export function glow(names: string[]): void {
  // Once the page has drawn it.
  setTimeout(() => {
    for (const name of names)
      for (const e of document.querySelectorAll<HTMLElement>(`[data-of="${CSS.escape(name)}"]`)) {
        e.classList.remove("glows");
        e.getBoundingClientRect(); // so that it begins again
        e.classList.add("glows");
        setTimeout(() => {
          e.classList.remove("glows");
        }, 1600);
      }
  }, 350);
}
