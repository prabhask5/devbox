import { createContext } from "preact";
import type { JSX } from "preact";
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

/** What a new session starts from. */
export interface Begin {
  text?: string;
  doc?: { id: string; title: string };
  /** A pull request or a failure, from its page. */
  from?: {
    title: string;
    chips: string[];
    bad?: string;
    repo: string;
    branch?: string;
    note: string;
  };
  later?: boolean;
  /** A plain terminal, not an agent. */
  terminal?: boolean;
}

export interface Ui extends App {
  phone: boolean;
  /** The time the page goes by: the clock, or the demo's own. */
  now: () => number;
  go: (path: string, how?: "swap" | "push" | "pop" | "none" | "still", from?: DOMRect) => void;
  toast: (text: string, o?: { tick?: boolean; undo?: () => void; ms?: number }) => void;
  /** Opens the new-session sheet, with what it starts from in it. */
  begin: (o?: Begin) => void;
  /** Shows a sheet over the page; it closes with the function its content is given. */
  sheet: (
    content: ((close: () => void) => JSX.Element) | undefined,
    name: string,
    width?: number,
  ) => void;
  /** The roar of a merge: `ok` says whether GitHub took it. */
  roar: (name: string, ok: Promise<unknown>) => Promise<boolean>;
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
