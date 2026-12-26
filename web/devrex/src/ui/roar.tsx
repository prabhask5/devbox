import type { JSX } from "preact";
import { useEffect, useMemo, useState } from "preact/hooks";
import type { ClipName } from "../mech/clips.ts";
import { Mech } from "../mech/Mech.tsx";
import { after, reduced } from "../motion.ts";

export interface Merging {
  name: string;
  /** What GitHub answers. */
  ok: Promise<unknown>;
  done: (merged: boolean) => void;
}

// The clip charges for this long before the roar; GitHub's yes is waited for at its end.
const CHARGE = 1780;
const COLOURS = ["#8fe8cf", "#c0b2f4", "#f4c4a3", "#b1c3f8"];

/** The merge of a pull request: the charge starts with the tap, the roar waits for GitHub's yes. */
export function Roar({ of, done }: { of: Merging; done: () => void }): JSX.Element {
  const [clip, play] = useState<ClipName>("roar");
  const [on, say] = useState(false);
  const [out, leave] = useState(false);
  const [held, hold] = useState(false);
  useEffect(() => {
    let over = false;
    const began = performance.now();
    const stops: (() => void)[] = [];
    const end = (merged: boolean, ms: number): void => {
      stops.push(
        after(ms, () => {
          leave(true);
          document.documentElement.classList.remove("shakes");
          of.done(merged);
        }),
        after(ms + 250, done),
      );
    };
    // Held at the top of the charge while GitHub is still thinking.
    const top = after(CHARGE - 330, () => {
      hold(true);
    });
    of.ok.then(
      () => {
        if (over) return;
        const wait = reduced() ? 0 : Math.max(0, CHARGE - (performance.now() - began));
        top();
        hold(false);
        stops.push(
          after(wait, () => {
            say(true);
            document.documentElement.classList.add("shakes");
          }),
        );
        end(true, wait + 2500);
      },
      () => {
        if (over) return;
        // It stands down: a nod, and the page is there again.
        top();
        hold(false);
        play("confirm");
        end(false, 620);
      },
    );
    return () => {
      over = true;
      top();
      for (const s of stops) s();
      document.documentElement.classList.remove("shakes");
    };
  }, [of]);
  const sparks = useMemo(
    () =>
      Array.from({ length: 44 }, (_, k) => {
        const a = -0.9 + Math.random() * 1.8 + (k % 4 === 0 ? Math.PI : 0);
        const r = 150 + Math.random() * 320;
        return {
          background: COLOURS[k % 4] ?? "",
          "--x": `${(Math.cos(a) * r).toFixed(0)}px`,
          "--y": `${(Math.sin(a) * r).toFixed(0)}px`,
          "--r": `${(Math.random() * 720 - 360).toFixed(0)}deg`,
          animationDelay: `${(Math.random() * 0.14).toFixed(2)}s`,
        };
      }),
    [],
  );
  return (
    <div class={`ov on kaiju ${out ? "out" : ""}`} role="status">
      <div style={{ textAlign: "center" }}>
        <Mech clip={clip} held={held} />
        <div class={`txt ${on ? "on" : ""}`}>
          <h3>Merged</h3>
          <p>{of.name}</p>
        </div>
      </div>
      {on && !reduced() ? (
        <div class="fx" aria-hidden="true">
          {sparks.map((s, i) => (
            <i key={i} style={s} />
          ))}
        </div>
      ) : null}
    </div>
  );
}
