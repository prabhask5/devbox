/** What the demo gives the tests: its player, and how fast it goes (web/devrex/src/demo/player.ts). */
export interface Player {
  journeys: {
    on: { journeys: { id: string; name: string; steps: { part?: string }[] }[] };
    playing: { journey: number; step: number; held: boolean; going: boolean } | undefined;
    parts: { name: string; from: number; to: number }[];
    jumps: { journey: string; step: number; ms: number }[];
    took: Record<string, number[]>;
    missed: string[];
    far: () => number;
    ends: () => number[];
    start: (journey: number, part?: number) => void;
    stop: () => void;
  };
  journeysPace: (to: number) => void;
}
