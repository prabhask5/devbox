import type { JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { after } from "../motion.ts";
import type { PullState, RunState } from "../types.ts";
import { ICON } from "../ui/icons.tsx";
import { Menu } from "../ui/kit.tsx";

type Extra = "due" | "reviewed" | "none" | "open";
type Any = PullState | RunState | Extra;

/** Every word a state has, as the dashboard says it, and its colour: mint, amber, coral, moving, quiet. */
const STATE: Record<Any, [text: string, tone: string]> = {
  ready: ["Ready to merge", "g"],
  due: ["Review is due", "a"],
  waiting: ["CI is running", "w"],
  failing: ["CI failed", "r"],
  standards: ["Held up by standards", "a"],
  behind: ["Behind its base", "a"],
  conflicts: ["Conflicts", "r"],
  checking: ["GitHub is checking", "w"],
  draft: ["Draft", "q"],
  open: ["Open", "g"],
  merged: ["Merged", "m"],
  closed: ["Closed", "r"],
  reviewed: ["Reviewed by an agent", "g"],
  none: ["No agent has reviewed it", "q"],
  passed: ["Passed", "g"],
  failed: ["Failed", "r"],
  running: ["Running", "w"],
  queued: ["Waiting for a runner", "q"],
  held: ["Waiting for its turn", "q"],
  cancelled: ["Cancelled", "q"],
  stopping: ["Being cancelled", "w"],
  flaky: ["Flaky", "a"],
};
/** A word the dashboard learned after this was built has no colour and says itself. */
export const toneOf = (k: string): string =>
  (STATE as Record<string, [string, string]>)[k]?.[1] ?? "q";
export const nameOf = (k: string): string =>
  (STATE as Record<string, [string, string]>)[k]?.[0] ?? k;

/** A thing pops when it turns into something else while it is looked at. */
export function usePop(value: unknown): string {
  const had = useRef(value);
  const [pop, set] = useState(false);
  useEffect(() => {
    if (had.current === value) return;
    had.current = value;
    set(true);
    return after(700, () => {
      set(false);
    });
  }, [value]);
  return pop ? "okp" : "";
}

export function State({ is, text }: { is: string; text?: string | undefined }): JSX.Element {
  const pop = usePop(is);
  return (
    <span class={`ss t-${toneOf(is)} ${pop}`}>
      <i />
      {text ?? nameOf(is)}
    </span>
  );
}

/** A choice of many: the button says what is chosen, and the list opens under it. */
export function Select({
  value,
  options,
  first,
  pick,
}: {
  value: string;
  options: [value: string, label: string][];
  /** The choice that chooses nothing. */
  first: string;
  pick: (v: string) => void;
}): JSX.Element {
  const [open, set] = useState(false);
  const all: [string, string][] = [["", first], ...options];
  return (
    <span class="selw">
      <button
        type="button"
        class={`selp ${value === "" ? "" : "on"}`}
        aria-expanded={open}
        onClick={() => {
          set(!open);
        }}
      >
        {all.find(([v]) => v === value)?.[1] ?? value}
        {ICON.forward}
      </button>
      {open ? (
        <Menu
          class="sel"
          close={() => {
            set(false);
          }}
        >
          {all.map(([v, label]) => (
            <button
              type="button"
              key={v}
              class={v === value ? "on" : ""}
              onClick={() => {
                pick(v);
                after(160, () => {
                  set(false);
                });
              }}
            >
              {label}
              {v === value ? ICON.tick : null}
            </button>
          ))}
        </Menu>
      ) : null}
    </span>
  );
}

export const Empty = ({
  title,
  children,
}: {
  title: string;
  children: JSX.Element | string;
}): JSX.Element => (
  <div class="card it nothing">
    <b>{title}</b>
    <p>{children}</p>
  </div>
);
