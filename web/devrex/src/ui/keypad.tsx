import type { ComponentChildren, JSX } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { Refused } from "../net/http.ts";
import { css } from "./kit.tsx";

export const LEAST = 6;
const MOST = 12;
const KEYS = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

/** A passcode as it was looked at: what was wrong with it, and how long none is looked at. */
export interface Tried {
  /** Goes up with each refusal: empties the dots and shakes them. */
  n: number;
  text: string;
  until: number;
}
const NOTHING: Tried = { n: 0, text: "", until: 0 };

/** Sends one at a time, and says what was wrong with it. `wait` is in seconds. */
export function useTries(wait = 0): {
  tried: Tried;
  busy: boolean;
  send: (work: () => Promise<unknown>) => void;
  refuse: (text: string, seconds?: number) => void;
} {
  const [tried, set] = useState<Tried>({
    ...NOTHING,
    until: wait > 0 ? Date.now() + wait * 1000 : 0,
  });
  const [busy, works] = useState(false);
  const refuse = (text: string, seconds = 0): void => {
    set(({ n }) => ({ n: n + 1, text, until: Date.now() + seconds * 1000 }));
  };
  return {
    tried,
    busy,
    refuse,
    send: (work) => {
      works(true);
      work().then(
        () => {
          works(false);
        },
        (e: unknown) => {
          works(false);
          refuse(e instanceof Error ? e.message : "", e instanceof Refused ? e.wait : 0);
        },
      );
    },
  };
}

/** Seconds until a moment, counting down. */
function useLeft(until: number): number {
  const left = (): number => Math.max(0, Math.ceil((until - Date.now()) / 1000));
  const [now, set] = useState(left);
  useEffect(() => {
    set(left());
    if (until <= Date.now()) return;
    const id = setInterval(() => {
      set(left());
    }, 250);
    return () => {
      clearInterval(id);
    };
  }, [until]);
  return now;
}
const clock = (s: number): string =>
  `${String(Math.floor(s / 60))}:${String(s % 60).padStart(2, "0")}`;

/** Where a key is on the pad, from -1 to 1: what DevRex looks at. */
export const placeOf = (key: string): { x: number; y: number } => {
  const i = key === "0" ? 10 : key === "back" ? 11 : KEYS.indexOf(key);
  return { x: (i % 3) - 1, y: 0.25 + Math.floor(i / 3) * 0.25 };
};

/** A passcode of digits: keys to tap, or the keyboard's own. The digits are never shown, and the
 * last one sends it: there is no button for that. */
export function Keypad({
  name = "Your passcode",
  digits,
  tried,
  busy,
  longer,
  under,
  types,
  send,
}: {
  /** What is typed on it. */
  name?: string;
  /** How many it has. */
  digits: number;
  tried: Tried;
  busy: boolean;
  /** Where one is chosen: makes it one digit longer. */
  longer?: () => void;
  /** Stands under the keys. */
  under?: ComponentChildren;
  /** How many are typed, and the key that was pressed. */
  types?: (n: number, key: string) => void;
  send: (passcode: string) => void;
}): JSX.Element {
  const [code, set] = useState("");
  const [held, hold] = useState("");
  const left = useLeft(tried.until);
  const off = busy || left > 0;
  // Keys can come faster than the page draws: the next one builds on this, not on what was drawn.
  const now = useRef({ code: "", off, digits, send, types });
  Object.assign(now.current, { off, digits, send, types });
  const put = (next: string, key: string): void => {
    now.current.code = next;
    set(next);
    now.current.types?.(next.length, key);
  };
  // Before the next key: that one is the first of a new passcode.
  useLayoutEffect(() => {
    put("", "");
  }, [tried.n]);
  const press = (key: string): void => {
    const s = now.current;
    if (s.off || (s.code.length >= s.digits && key !== "back")) return;
    put(key === "back" ? s.code.slice(0, -1) : s.code + key, key);
    if (key !== "back" && s.code.length === s.digits) s.send(s.code);
  };
  // With the page itself: a key that comes with its first frame counts.
  useLayoutEffect(() => {
    const on = (e: KeyboardEvent): void => {
      if (e.metaKey || e.ctrlKey || e.altKey || e.target instanceof HTMLInputElement) return;
      const key = e.key === "Backspace" ? "back" : /^\d$/.test(e.key) ? e.key : "";
      if (key === "") return;
      e.preventDefault();
      hold(key);
      setTimeout(() => {
        hold("");
      }, 120);
      press(key);
    };
    addEventListener("keydown", on);
    return () => {
      removeEventListener("keydown", on);
    };
  }, []);
  const key = (k: string): JSX.Element => (
    <button
      key={k}
      type="button"
      class={held === k ? "held" : ""}
      disabled={off}
      onPointerDown={(e) => {
        // The finger's own press is the key: nothing waits until it is lifted.
        if (e.pointerType === "touch") {
          e.preventDefault();
          e.currentTarget.dataset.touched = "";
          press(k);
        }
      }}
      onClick={(e) => {
        if (e.currentTarget.dataset.touched !== undefined && e.detail !== 0) {
          delete e.currentTarget.dataset.touched;
          return;
        }
        press(k);
      }}
    >
      {k}
    </button>
  );
  return (
    <div class="keypad" role="group" aria-label={name} aria-busy={busy}>
      <div
        key={tried.n}
        class={`dots9 ${tried.n > 0 ? "shake" : ""} ${busy ? "busy" : ""}`}
        role="status"
        aria-label={`${String(code.length)} of ${String(digits)} digits`}
      >
        {Array.from({ length: digits }, (_, i) => (
          <i key={i} class={i < code.length ? "on" : ""} style={css({ "--i": i })} />
        ))}
      </div>
      <p class="refusal" role="alert">
        {left > 0 ? (
          <>
            Too many wrong tries. Again in <b>{clock(left)}</b>
          </>
        ) : code === "" ? (
          tried.text
        ) : (
          ""
        )}
      </p>
      <div class="keys9" role="group" aria-label="Keypad">
        {KEYS.map(key)}
        {longer === undefined ? (
          <span />
        ) : (
          <button type="button" class="bare" disabled={off || digits >= MOST} onClick={longer}>
            Longer
          </button>
        )}
        {key("0")}
        <button
          type="button"
          class="bare"
          disabled={off || code === ""}
          onClick={() => {
            press("back");
          }}
        >
          Delete
        </button>
      </div>
      {under}
    </div>
  );
}

/** A passcode chosen, twice, with the one there is asked for first where there is one. */
export function useChoice({
  was,
  digits,
  check,
  keep,
}: {
  /** There is one, and it comes first. */
  was: boolean;
  /** How many digits that one has. */
  digits: number;
  check: (passcode: string) => Promise<unknown>;
  keep: (passcode: string, was: string | undefined) => Promise<unknown>;
}): {
  step: "was" | "new" | "again";
  title: string;
  about: string;
  pad: JSX.Element;
  back: (() => void) | undefined;
  typed: number;
  of: number;
} {
  const [step, go] = useState<"was" | "new" | "again">(was ? "was" : "new");
  const [had, has] = useState<string>();
  const [long, set] = useState(LEAST);
  const [chosen, choose] = useState("");
  const [typed, types] = useState(0);
  const { tried, busy, send, refuse } = useTries();
  const of = step === "was" ? digits : step === "new" ? long : chosen.length;
  const on = (code: string): void => {
    if (step === "was") {
      send(async () => {
        await check(code);
        has(code);
        go("new");
      });
      return;
    }
    if (step === "new") {
      choose(code);
      go("again");
      return;
    }
    if (code !== chosen) {
      go("new");
      refuse("Those were two different ones.");
      return;
    }
    send(async () => {
      try {
        await keep(code, had);
      } catch (e) {
        go(was ? "was" : "new");
        throw e;
      }
    });
  };
  return {
    step,
    typed,
    of,
    title: { was: "The one you have", new: "Choose a passcode", again: "Once more" }[step],
    about: {
      was: "Then you choose the new one.",
      new: "Six digits, or more. It opens DevRex on every device.",
      again: "The same digits, to be sure.",
    }[step],
    back:
      step === "again"
        ? () => {
            go("new");
          }
        : undefined,
    pad: (
      <Keypad
        key={step}
        name={step === "was" ? "Your passcode" : "The new passcode"}
        {...{ tried, busy }}
        digits={of}
        types={types}
        send={on}
        {...(step === "new"
          ? {
              longer: () => {
                set((n) => Math.min(MOST, n + 1));
              },
            }
          : {})}
      />
    ),
  };
}
