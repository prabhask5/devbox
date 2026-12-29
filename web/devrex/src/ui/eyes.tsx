import type { JSX } from "preact";

/** What the visor says: it looks, it works, it has a word for its user, it does not like it. */
export type Mood = "calm" | "work" | "wide" | "good" | "bad" | "sleep";

/** DevRex's visor by itself, for where the whole of it has no room: in a message, in a button that
 * waits, in the bar at the bottom. The eyes move by the styles alone. */
export const Eyes = ({
  mood = "calm",
  class: name = "",
}: {
  mood?: Mood;
  class?: string;
}): JSX.Element => (
  <svg class={`eyes ${mood} ${name}`} viewBox="0 0 44 26" aria-hidden="true">
    <rect class="vs" x="1" y="1" width="42" height="24" rx="10" />
    <g class="ey">
      <path class="el" d="M9 9.500 19 10.500 18.500 17H9.800Z" />
      <path class="er" d="M25 10.500 35 9.500 34.200 17H25.500Z" />
    </g>
    <rect class="sc" x="-10" y="1" width="10" height="24" />
  </svg>
);

/** Something is on its way: the visor looks for it. */
export const Wait = ({ label }: { label?: string }): JSX.Element => (
  <span class="wait" role="status">
    <Eyes mood="work" />
    {label}
  </span>
);
