// What is typed and not sent yet. It is kept on this device until it is sent, so that neither the lock, nor another
// page, nor iOS that ends the app in the background takes it.
import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import { isDemo } from "./demo/on.ts";

const ROOT = "devrex-draft:";
/** The demo keeps nothing. */
const none = isDemo(location.pathname);

function read(of: string): string | undefined {
  if (none) return undefined;
  try {
    return localStorage.getItem(ROOT + of) ?? undefined;
  } catch {
    return undefined;
  }
}

function keep(of: string, text: string): void {
  if (none) return;
  try {
    if (text === "") localStorage.removeItem(ROOT + of);
    else localStorage.setItem(ROOT + of, text);
  } catch {
    // Without storage it lasts as long as the page.
  }
}

/** Nobody is in any more: nothing that was typed stays on the device. */
export function dropDrafts(): void {
  try {
    for (const k of Object.keys(localStorage)) if (k.startsWith(ROOT)) localStorage.removeItem(k);
  } catch {
    // There was nothing to forget.
  }
}

/** The text of a field, as it was left; `of` says which, and nothing is kept without it. */
export function useDraft(
  of: string | undefined,
  first = "",
): [string, (to: string | ((had: string) => string)) => void] {
  const [text, set] = useState(() => (of === undefined ? undefined : read(of)) ?? first);
  const now = useRef(text);
  const type = useCallback(
    (to: string | ((had: string) => string)) => {
      now.current = typeof to === "function" ? to(now.current) : to;
      set(now.current);
      if (of !== undefined) keep(of, now.current);
    },
    [of],
  );
  // The same field for something else: what was left there.
  const was = useRef(of);
  useEffect(() => {
    if (was.current === of) return;
    was.current = of;
    now.current = (of === undefined ? undefined : read(of)) ?? first;
    set(now.current);
  }, [of]);
  return [text, type];
}
