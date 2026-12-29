import type { ComponentChildren, JSX } from "preact";
import { Scene } from "../mech/Scene.tsx";
import type { SceneName } from "../mech/scenes.ts";

/** Where something would be and is not: DevRex at it, what that means, and what makes it come. */
export const Empty = ({
  scene,
  title,
  about,
  small = false,
  children,
}: {
  scene: SceneName;
  title: string;
  about?: ComponentChildren;
  /** Within a page that has more. */
  small?: boolean;
  children?: ComponentChildren;
}): JSX.Element => (
  <div class={`mt9 it ${small ? "small" : ""}`}>
    <Scene name={scene} />
    <h2>{title}</h2>
    {about === undefined ? null : <p>{about}</p>}
    {children === undefined ? null : <div class="mb9">{children}</div>}
  </div>
);
