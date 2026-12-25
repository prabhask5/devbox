import type { JSX } from "preact";
import { Stage } from "./stages.tsx";

/** What stands at the address for somebody who is not signed in and has no way to be yet. */
export const Front = (): JSX.Element => (
  <div class="app" data-night="1">
    <Stage
      clip="watch"
      title="DevRex"
      about="Your devbox's sessions, terminals and docs, in one place."
    >
      <div class="pk">
        <a class="btn p" href="/demo">
          Open the demo
        </a>
      </div>
    </Stage>
  </div>
);
