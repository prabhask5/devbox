// Nothing is waited for in silence: whatever was pressed shows that it is at work until the page shows
// what came of it. (`parts.css`, "at work": the light of DevRex's visor runs over it.)
import type { Act, Done } from "../backend.ts";
import { later } from "../motion.ts";
import { say, unsay } from "./slip.tsx";

let pressed: HTMLElement | undefined;

/** Notes what is being pressed, for as long as the page answers to it. */
export function watchPresses(): void {
  const note = (e: Event): void => {
    if (!(e.target instanceof Element)) return;
    const at =
      e instanceof SubmitEvent
        ? e.submitter
        : e.target.closest("button, a, label, [role=button], [role=option]");
    if (!(at instanceof HTMLElement)) return;
    pressed = at;
    setTimeout(() => {
      if (pressed === at) pressed = undefined;
    });
  };
  for (const kind of ["click", "change", "submit"]) addEventListener(kind, note, true);
}

/** What the page shows by itself from the first moment on: nobody has to be told that it is waited for. */
const SHOWN = new Set<Act["do"]>([
  "answer",
  "send",
  "end",
  "stay",
  "wake",
  "sleep",
  "model",
  "in",
  "sign-in",
  "passcode",
  "passcode-check",
  "passcode-later",
  "agent-cancel",
  "artifact-title",
  "artifact-edit",
  "artifact-hold",
  "artifact-check",
  "artifact-pin",
  "artifact-delete",
  "artifact-restore",
  "set",
]);

const works = new Map<HTMLElement, number>();
let said = 0;

const seen = (e: HTMLElement): boolean =>
  e.isConnected && e.getClientRects().length > 0 && e.closest("[inert], .out, .leave") === null;

/** Shows that this is at work until it is done: on what was pressed, and where that is gone from the page, in a
 * message of DevRex's. */
export function during<T>(done: Promise<T>, text = "One moment", quiet = false): Promise<T> {
  const at = pressed;
  if (at !== undefined) {
    works.set(at, (works.get(at) ?? 0) + 1);
    at.dataset.busy = "";
    at.setAttribute("aria-busy", "true");
  }
  let slip = false;
  const stop = quiet
    ? undefined
    : later(350, () => {
        if (at !== undefined && seen(at)) return;
        slip = true;
        said++;
        say({ text, mood: "work", key: "busy" });
      });
  const over = (): void => {
    stop?.();
    if (slip && --said === 0) unsay("busy");
    if (at === undefined) return;
    const left = (works.get(at) ?? 1) - 1;
    if (left > 0) works.set(at, left);
    else {
      works.delete(at);
      delete at.dataset.busy;
      at.removeAttribute("aria-busy");
    }
  };
  done.then(over, over);
  return done;
}

export const acting = (a: Act, done: Promise<Done>): Promise<Done> =>
  during(done, a.do === "start" ? "Starting it" : undefined, SHOWN.has(a.do));
