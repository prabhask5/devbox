import type { JSX, SVGAttributes } from "preact";
import { clamp } from "../mech/clips.ts";

/** The ring around the machine: one segment for each step, filled as far as `done` (0 to 1) says. */
export function Dock({ segments, done }: { segments: number; done: number }): JSX.Element {
  const gap = segments > 1 ? 8 : 0;
  const w = 300 / segments - gap;
  const ring = Array.from({ length: segments }, (_, i) => i);
  const arc = (i: number): SVGAttributes<SVGCircleElement> => ({
    cx: 170,
    cy: 170,
    r: 158,
    pathLength: 360,
    "stroke-dashoffset": -(i * (w + gap)),
  });
  return (
    <svg viewBox="0 0 340 340" aria-hidden="true">
      <g transform={`rotate(${String(120 + gap / 2)} 170 170)`}>
        {ring.map((i) => {
          const part = clamp(done * segments - i);
          return [
            <circle
              key={`t${String(i)}`}
              class="tk"
              {...arc(i)}
              stroke-dasharray={`${w.toFixed(1)} 360`}
            />,
            <circle
              key={`f${String(i)}`}
              class="fi"
              {...arc(i)}
              stroke-dasharray={`${(w * part).toFixed(1)} 360`}
              opacity={part > 0.02 ? 1 : 0}
            />,
          ];
        })}
      </g>
    </svg>
  );
}
