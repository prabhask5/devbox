import { createContext } from "preact";
import { useContext, useEffect, useState } from "preact/hooks";
import type { App } from "./backend.ts";
import { useStore } from "./store.ts";
import type { State } from "./store.ts";

export interface Toast {
  id: number;
  text: string;
  tick?: boolean;
  undo?: () => void;
  ms: number;
}

export interface Ui extends App {
  phone: boolean;
  /** The time the page goes by: the clock, or the demo's own. */
  now: () => number;
  go: (path: string, how?: "swap" | "push" | "pop" | "none", from?: DOMRect) => void;
  toast: (text: string, o?: { tick?: boolean; undo?: () => void; ms?: number }) => void;
  /** Opens the new-session sheet, with a doc or the first words of a message in it. */
  begin: (o?: { doc?: string; text?: string }) => void;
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
