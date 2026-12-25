import { useEffect, useState } from "preact/hooks";
import type { Chat, Docs, Ended, LineState, Load, Power, Session, Settings } from "./types.ts";

/** Everything the app knows. A part that was never read is absent, and its page shows its shape. */
export interface State {
  line: LineState;
  /** When the parts below were true, while the line is down. */
  seen: number;
  power: Power;
  sessions?: Session[];
  load?: Load;
  docs?: Docs;
  history?: Ended[];
  settings?: Settings;
  chats: Record<string, Chat>;
}

export const EMPTY: State = {
  line: "live",
  seen: 0,
  power: { state: "unknown", since: 0 },
  chats: {},
};

export class Store {
  state: State = EMPTY;
  private readonly readers = new Set<() => void>();

  set(change: Partial<State>): void {
    this.state = { ...this.state, ...change };
    for (const r of [...this.readers]) r();
  }

  reset(state: State): void {
    this.state = state;
    for (const r of [...this.readers]) r();
  }

  on(r: () => void): () => void {
    this.readers.add(r);
    return () => this.readers.delete(r);
  }
}

/** One part of the state; the component draws again only when that part changed. */
export function useStore<T>(store: Store, pick: (s: State) => T): T {
  const [, again] = useState(0);
  const value = pick(store.state);
  useEffect(() => {
    let had = value;
    const look = (): void => {
      const now = pick(store.state);
      if (now !== had) {
        had = now;
        again((n) => n + 1);
      }
    };
    look();
    return store.on(look);
  }, [store]);
  return value;
}
