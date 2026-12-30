import { createContext } from "preact";
import type { JSX } from "preact";
import { useCallback, useContext, useEffect, useState } from "preact/hooks";
import type { App } from "./backend.ts";
import { useStore } from "./store.ts";
import type { State } from "./store.ts";
import type { Mood } from "./ui/eyes.tsx";

/** What cannot be undone, asked about first. */
export interface Asks {
  title: string;
  /** One line about what happens. */
  about: string;
  /** The action's own verb, on the red button. */
  verb: string;
  /** Nothing is lost by it: the button is not red. */
  mild?: boolean;
  do: () => Promise<unknown>;
}

/** What a new session starts from. */
export interface Begin {
  text?: string;
  artifact?: { id: string; title: string };
  later?: boolean;
  /** A plain terminal, not an agent. */
  terminal?: boolean;
}

export interface Ui extends App {
  phone: boolean;
  /** The time the page goes by: the clock, or the demo's own. */
  now: () => number;
  go: (path: string, how?: "swap" | "push" | "pop" | "none" | "still", from?: DOMRect) => void;
  /** Says that something was done; with `undo`, how to take it back. */
  toast: (text: string, o?: { undo?: () => void; about?: string; mood?: Mood }) => void;
  /** Says that the last thing the user did was refused, and is as it was. */
  refused: () => void;
  /** Asks before something that cannot be undone. */
  ask: (o: Asks) => void;
  /** Opens the new-session sheet, with what it starts from in it. */
  begin: (o?: Begin) => void;
  /** Shows a sheet over the page; it closes with the function its content is given. */
  sheet: (
    content: ((close: () => void) => JSX.Element) | undefined,
    name: string,
    width?: number,
  ) => void;
  find: () => void;
}

export const UiContext = createContext<Ui | null>(null);

export function useUi(): Ui {
  const ui = useContext(UiContext);
  if (ui === null) throw new Error("used outside the app");
  return ui;
}

export function usePart<T>(pick: (s: State) => T): T {
  return useStore(useUi().store, pick);
}

/** The time, looked at again every ten seconds, for "2 min ago". */
export function useNow(every = 10_000): number {
  const { now } = useUi();
  const [, set] = useState(0);
  useEffect(() => {
    const id = setInterval(() => {
      set((n) => n + 1);
    }, every);
    return () => {
      clearInterval(id);
    };
  }, [every, now]);
  return now();
}

/** What was chosen or typed on a page, kept with its place in the history: whoever goes back to it finds it as it was. */
export function useKept<T extends string>(name: string, first: T): [T, (v: T) => void] {
  const [is, set] = useState<T>(() => {
    const kept = (history.state as Record<string, unknown> | null)?.[name];
    return typeof kept === "string" ? (kept as T) : first;
  });
  const keep = useCallback(
    (v: T) => {
      set(v);
      try {
        history.replaceState({ ...(history.state as object | null), [name]: v }, "");
      } catch {
        // Safari takes a hundred of these in a while: the page works without the rest.
      }
    },
    [name],
  );
  return [is, keep];
}
