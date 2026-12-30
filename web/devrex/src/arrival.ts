// Coming by a notification. That of a sleep names the sleep it is about (`?sleeps=`), and coming by it calls that one
// off, as it says. Any other way to the same page is only a look at it, and so is this one again.
import type { Backend } from "./backend.ts";
import type { Store } from "./store.ts";
import { say } from "./ui/slip.tsx";

/** The page a notification leads to, once what it asks for on the way is asked for. */
export function arrive(backend: Backend, store: Store, to: string): string {
  const { pathname, searchParams } = new URL(to, location.origin);
  const sleeps = Number(searchParams.get("sleeps"));
  if (sleeps > 0) whenIn(store, () => void stay(backend, sleeps));
  return pathname;
}

async function stay(backend: Backend, sleeps: number): Promise<void> {
  // Too late, it is asleep or on its way: the page shows it.
  const { kept } = await backend.act({ do: "stay", sleeps }).catch(() => ({ kept: false }));
  if (kept === true) say({ text: "Awake for 5 more minutes", mood: "good", ms: 4000 });
}

/** At once, or as soon as the page has a line to devbox and somebody is signed in on it. */
function whenIn(store: Store, go: () => void): void {
  const isIn = (): boolean => store.state.line === "live" && store.state.gate === undefined;
  if (isIn()) {
    go();
    return;
  }
  const off = store.on(() => {
    if (!isIn()) return;
    off();
    go();
  });
}
