import { useEffect, useState } from "preact/hooks";
import type { Backend, Problem } from "./backend.ts";
import type {
  Chat,
  ArtifactList,
  Ended,
  Gate,
  LineState,
  Load,
  Power,
  PowerNote,
  Schedule,
  Session,
  Settings,
} from "./types.ts";

/** Everything the app knows. A part that was never read is absent, and its page shows its shape. */
export interface State {
  line: LineState;
  /** When the parts below were true, while the line is down. */
  seen: number;
  power: Power;
  /** What stands before the app; absent when somebody is in it. */
  gate?: Gate;
  /** Why the link that was opened let nobody in. */
  link?: string;
  sessions?: Session[];
  load?: Load;
  artifacts?: ArtifactList;
  history?: Ended[];
  settings?: Settings;
  schedules?: Schedule[];
  /** What devbox did in the last days, newest first. */
  log?: PowerNote[];
  chats: Record<string, Chat>;
  /** What could not be read the last time it was asked for, by its path in the API. */
  failed?: Record<string, Problem>;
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

  drop(part: "gate" | "link"): void {
    const next = { ...this.state };
    // eslint-disable-next-line @typescript-eslint/no-dynamic-delete -- one of the two above
    delete next[part];
    this.reset(next);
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

/** What a page reads by its path: absent until it came, and kept while it is read again. */
export interface Live<T> {
  value: T | undefined;
  bad: Problem | undefined;
  /** The value is of the path before. */
  old: boolean;
  again: () => void;
}

export function useLive<T>(backend: Backend, path: string | undefined, keep = false): Live<T> {
  const [at, set] = useState<{ path?: string; value?: T; bad?: Problem }>({});
  const [turn, again] = useState(0);
  useEffect(() => {
    if (path === undefined) return;
    return backend.live<T>(
      path,
      (value) => {
        set({ path, value });
      },
      (bad) => {
        set((had) => ({ ...(had.value === undefined ? {} : { value: had.value }), path, bad }));
      },
    );
  }, [backend, path, turn]);
  const same = at.path === path;
  return {
    value: same || keep ? at.value : undefined,
    bad: same ? at.bad : undefined,
    old: !same,
    again: () => {
      set((had) => (had.value === undefined ? {} : { value: had.value }));
      again((n) => n + 1);
    },
  };
}
