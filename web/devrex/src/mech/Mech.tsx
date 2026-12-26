import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { frames, reduced } from "../motion.ts";
import { CLIPS } from "./clips.ts";
import type { ClipName } from "./clips.ts";
import { Rig } from "./draw.ts";
import art from "./rig.svg?raw";

let made = 0;

/**
 * DevRex. `clip` is what it does; a clip that ends goes on to the one after it. With `progress`
 * (0 to 1) it powers up as far as the real wake is, and nothing plays by itself.
 */
export function Mech({
  clip,
  progress,
  held = false,
  class: name = "",
}: {
  clip: ClipName;
  progress?: number;
  /** Stands where it is until this is taken away. */
  held?: boolean;
  class?: string;
}): JSX.Element {
  const host = useRef<HTMLDivElement>(null);
  const now = useRef<{ clip: ClipName; t: number; hold?: number }>({ clip, t: 0 });
  const rig = useRef<Rig>(undefined);
  const stands = useRef(held);
  stands.current = held;

  useLayoutEffect(() => {
    if (host.current === null) return;
    const key = `m${String(++made)}`;
    host.current.innerHTML = art
      .replace(/id="([^"]+)"/g, `id="$1_${key}"`)
      .replace(/url\(#([^)]+)\)/g, `url(#$1_${key})`)
      .replace(/href="#([^"]+)"/g, `href="#$1_${key}"`);
    const svg = host.current.firstElementChild;
    if (svg instanceof SVGSVGElement) rig.current = new Rig(svg, key);
  }, []);

  useLayoutEffect(() => {
    const s = now.current;
    if (s.clip !== clip) now.current = { clip, t: 0 };
  }, [clip]);

  useLayoutEffect(() => {
    if (progress === undefined) delete now.current.hold;
    else now.current.hold = progress * CLIPS.boot.d;
  }, [progress, clip]);

  useEffect(() => {
    let last = "";
    const draw = (): void => {
      const s = now.current;
      const c = CLIPS[s.clip];
      const t = s.hold ?? (reduced() ? c.still : s.t);
      const pose = c.f(t);
      // It holds still most of the time: nothing is touched while nothing changes.
      const live = c.ev.some((e) => t >= e.at && t < e.at + 1.3);
      const same = JSON.stringify(pose);
      if (!live && same === last) return;
      last = live ? "" : same;
      rig.current?.draw(pose, c.ev, t);
    };
    draw();
    return frames((ms) => {
      const s = now.current;
      if (s.hold === undefined && !stands.current && !reduced()) {
        s.t += Math.min(0.1, ms / 1000);
        const c = CLIPS[s.clip];
        if (s.t >= c.d) {
          if (c.next !== undefined) now.current = { clip: c.next, t: 0 };
          else s.t = c.loop === true ? s.t % c.d : c.d;
        }
      }
      draw();
    });
  }, []);

  return <div class={`mz ${name}`} ref={host} data-clip={clip} aria-hidden="true" />;
}
