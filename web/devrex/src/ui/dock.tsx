import type { JSX } from "preact";
import { clamp } from "../mech/clips.ts";

const R = 158;
const point = (deg: number): string => {
  const a = (deg * Math.PI) / 180;
  return `${(170 + R * Math.cos(a)).toFixed(3)} ${(170 + R * Math.sin(a)).toFixed(3)}`;
};

/**
 * The ring around the machine: one segment for each step, filled as far as `done` (0 to 1) says. Each
 * is a drawing of its own, and an arc and not a part of a circle: only the one that fills is drawn again,
 * and its light no larger than it is.
 */
export function Dock({ segments, done }: { segments: number; done: number }): JSX.Element {
  const gap = segments > 1 ? 8 : 0;
  const w = 300 / segments - gap;
  return (
    <>
      {Array.from({ length: segments }, (_, i) => {
        const from = 120 + gap / 2 + i * (w + gap);
        const arc = {
          d: `M${point(from)}A${String(R)} ${String(R)} 0 ${w > 180 ? "1" : "0"} 1 ${point(from + w)}`,
          pathLength: w,
        };
        const part = clamp(done * segments - i);
        return (
          <svg key={i} viewBox="0 0 340 340" aria-hidden="true">
            <path class="tk" {...arc} />
            <path
              class="fi"
              {...arc}
              stroke-dasharray={`${(w * part).toFixed(1)} 360`}
              opacity={part > 0.02 ? 1 : 0}
            />
          </svg>
        );
      })}
    </>
  );
}
