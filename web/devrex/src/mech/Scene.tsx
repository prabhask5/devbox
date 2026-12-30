import type { JSX } from "preact";
import { useEffect, useRef } from "preact/hooks";
import { frames, hidden, reduced } from "../motion.ts";
import { Rig } from "./draw.ts";
import { drawing } from "./Mech.tsx";
import type { SceneName } from "./scenes.ts";

/** Every scene has the same frame, so that a page keeps its room while the drawing is fetched. */
const FRAME = "-110 -64 600 390";

/** Draws a scene into a box until the returned function is called. */
async function play(box: HTMLElement, name: SceneName, over: () => boolean): Promise<() => void> {
  const { SCENES } = await import("./scenes.ts");
  const none = (): void => undefined;
  if (over()) return none;
  const { key, svg } = drawing();
  box.innerHTML = `<svg viewBox="${FRAME}"><g></g>${svg.replace(
    "<svg ",
    '<svg x="-10" y="-34" width="380" height="356" overflow="visible" ',
  )}<g></g></svg>`;
  const [behind, machine, front] = box.firstElementChild?.children ?? [];
  if (!(machine instanceof SVGSVGElement) || behind === undefined || front === undefined)
    return none;
  const rig = new Rig(machine, key);
  const s = SCENES[name];
  let t = reduced() ? s.still : 0;
  // Most of what is around it stands still, and then it isn't made anew.
  const had = ["", ""];
  const put = (e: Element, i: number, now: string): void => {
    if (had[i] !== now) e.innerHTML = had[i] = now;
  };
  const draw = (): void => {
    put(behind, 0, s.back(t));
    put(front, 1, s.front?.(t) ?? "");
    rig.draw(s.pose(t), s.ev ?? [], t);
  };
  draw();
  box.dataset.on = name;
  if (reduced()) return none;
  // Out of sight it stands still.
  let stop = none;
  const seen = new IntersectionObserver(([e]) => {
    stop();
    stop =
      e?.isIntersecting === true
        ? frames((ms) => {
            t = (t + Math.min(0.1, ms / 1000)) % s.d;
            if (!hidden()) draw();
          })
        : none;
  });
  seen.observe(box);
  return () => {
    seen.disconnect();
    stop();
  };
}

/**
 * DevRex at something, with what it is at: what an empty list, a dead line or a new page shows. The
 * scenes are fetched when the first of them is needed.
 */
export function Scene({
  name,
  class: more = "",
}: {
  name: SceneName;
  class?: string;
}): JSX.Element {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (host.current === null) return;
    let gone = false;
    let end = (): void => undefined;
    void play(host.current, name, () => gone).then((stop) => {
      if (gone) stop();
      else end = stop;
    });
    return () => {
      gone = true;
      end();
    };
  }, [name]);
  return <div class={`scn ${more}`} ref={host} data-scene={name} aria-hidden="true" />;
}
