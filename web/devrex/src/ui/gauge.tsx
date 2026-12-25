import type { JSX } from "preact";
import { useEffect, useState } from "preact/hooks";
import type { Load, MemoryPart } from "../types.ts";
import { after } from "../motion.ts";

const COLOURS = ["--pch", "--blu", "--lil", "--acc"];
export function colourOf(part: MemoryPart, i: number): string {
  if (part.kind === "system") return "--gray";
  if (part.kind === "leftover") return "--cor";
  return COLOURS[i % COLOURS.length] ?? "--acc";
}

/** The reactor: memory in use as one open ring, a slice for each session. */
export function Gauge({ load }: { load: Load }): JSX.Element {
  const [lit, light] = useState(0);
  const { parts, total } = load.memory;
  useEffect(() => {
    const stops = parts.map((_, i) =>
      after(180 + i * 130, () => {
        light((n) => Math.max(n, i + 1));
      }),
    );
    return () => {
      for (const s of stops) s();
    };
  }, []);
  let at = 0;
  return (
    <svg viewBox="0 0 208 208" role="img" aria-label="Memory in use, by session">
      <g transform="rotate(130 104 104)">
        <circle class="tk" cx="104" cy="104" r="92" pathLength={360} stroke-dasharray="280 360" />
        {parts.map((p, i) => {
          const long = Math.max(9.4, (p.bytes / total) * 280);
          const from = at;
          at += long;
          return (
            <circle
              key={p.name}
              class="sg"
              cx="104"
              cy="104"
              r="92"
              pathLength={360}
              style={{ stroke: `var(${colourOf(p, i)})` }}
              stroke-dasharray={`${i < lit ? Math.max(0.2, long - 8.5).toFixed(1) : "0.1"} 360`}
              stroke-dashoffset={(-from - 2).toFixed(1)}
            />
          );
        })}
      </g>
    </svg>
  );
}
