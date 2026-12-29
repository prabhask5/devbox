import type { JSX } from "preact";
import { useEffect, useState } from "preact/hooks";
import { after, reduced } from "../motion.ts";
import { Eyes } from "./eyes.tsx";
import type { Mood } from "./eyes.tsx";
import { ICON } from "./icons.tsx";

/** What DevRex says by itself: one slip at the bottom, one at a time. */
export interface Says {
  text: string;
  /** One line more, smaller. */
  about?: string;
  /** What can be done about it. */
  button?: { label: string; do: () => void };
  /** How long it stays; absent, until something is done about it or it is put away. */
  ms?: number;
  /** A line runs out with its time. */
  line?: boolean;
  /** It can be put away. */
  closes?: boolean;
  mood?: Mood;
  /** There is at most one of these: a later one takes its place. */
  key?: string;
}

interface Said extends Says {
  id: number;
}

let count = 0;
let waiting: Said[] = [];
const heard = new Set<() => void>();
const change = (next: Said[]): void => {
  waiting = next;
  for (const f of [...heard]) f();
};

export function say(m: Says): void {
  change([
    ...waiting.filter((x) => m.key === undefined || x.key !== m.key),
    { ...m, id: ++count },
  ]);
}
export const unsay = (key: string): void => {
  change(waiting.filter((x) => x.key !== key));
};
export const silence = (): void => {
  change([]);
};

/** Where they show: the first that goes by itself, else the last that waits for its user. */
export function Slips(): JSX.Element {
  const [, again] = useState(0);
  const [leaves, leave] = useState(0);
  useEffect(() => {
    const on = (): void => {
      again((n) => n + 1);
    };
    heard.add(on);
    return () => {
      heard.delete(on);
    };
  }, []);
  const now = waiting.find((m) => m.ms !== undefined) ?? waiting.at(-1);
  const go = (m: Said): void => {
    leave(m.id);
    after(reduced() ? 0 : 220, () => {
      change(waiting.filter((x) => x.id !== m.id));
    });
  };
  useEffect(() => {
    if (now?.ms === undefined) return;
    return after(now.ms, () => {
      go(now);
    });
  }, [now?.id]);
  return (
    <div class="slips" role="status" aria-live="polite">
      {now === undefined ? null : (
        <div key={now.id} class={`slip ${leaves === now.id ? "out" : ""}`} data-mood={now.mood}>
          <Eyes mood={now.mood ?? "calm"} />
          <p>
            {now.text}
            {now.about === undefined ? null : <small>{now.about}</small>}
          </p>
          {now.button === undefined ? null : (
            <button
              type="button"
              class="do"
              onClick={() => {
                go(now);
                now.button?.do();
              }}
            >
              {now.button.label}
            </button>
          )}
          {now.closes === true ? (
            <button
              type="button"
              class="off"
              aria-label="Put it away"
              onClick={() => {
                go(now);
              }}
            >
              {ICON.cross}
            </button>
          ) : null}
          {now.line === true ? <i style={{ animationDuration: `${String(now.ms)}ms` }} /> : null}
        </div>
      )}
    </div>
  );
}
