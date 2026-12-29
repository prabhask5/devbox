import type { JSX } from "preact";
import { useMemo } from "preact/hooks";
import { App } from "../App.tsx";
import { World, now } from "./world.ts";

export default function Demo(): JSX.Element {
  const world = useMemo(() => new World(), []);
  (window as unknown as { world: World }).world = world;
  return <App store={world.store} backend={world} base="/demo" now={now} />;
}
