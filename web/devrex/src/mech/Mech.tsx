import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { frames, hidden, reduced } from "../motion.ts";
import { CLIPS, alive } from "./clips.ts";
import type { ClipName, Pose } from "./clips.ts";
import { Rig } from "./draw.ts";
import art from "./rig.svg?raw";

let made = 0;

/** The machine's drawing under names of its own, so that several of it stand on one page. */
export function drawing(): { key: string; svg: string } {
  const key = `m${String(++made)}`;
  return {
    key,
    svg: art
      .replace(/id="([^"]+)"/g, `id="$1_${key}"`)
      .replace(/url\(#([^)]+)\)/g, `url(#$1_${key})`)
      .replace(/href="#([^"]+)"/g, `href="#$1_${key}"`),
  };
}

/** Where it looks, on top of what it does: both from -1 to 1, right and down. */
export interface Look {
  x: number;
  y: number;
}

/** A servo that follows: it goes at one speed, and stops where it is told. */
const follow = (at: number, to: number, most: number): number =>
  Math.abs(to - at) <= most ? to : at + Math.sign(to - at) * most;

/**
 * DevRex. `clip` is what it does; a clip that ends goes on to the one after it. With `progress`
 * (0 to 1) it is as far in the clip as what it stands for, and stays alive while that waits. `again` begins the
 * same clip once more when it changes.
 */
export function Mech({
  clip,
  progress,
  look,
  again = 0,
  class: name = "",
}: {
  clip: ClipName;
  progress?: number;
  look?: Look | undefined;
  again?: number;
  class?: string;
}): JSX.Element {
  const host = useRef<HTMLDivElement>(null);
  const now = useRef<{ clip: ClipName; t: number; hold?: number; to?: number }>({ clip, t: 0 });
  const age = useRef(0);
  const gaze = useRef({ x: 0, y: 0, to: { x: 0, y: 0 } });
  const rig = useRef<Rig>(undefined);

  useLayoutEffect(() => {
    if (host.current === null) return;
    const { key, svg: text } = drawing();
    host.current.innerHTML = text;
    const svg = host.current.firstElementChild;
    if (svg instanceof SVGSVGElement) rig.current = new Rig(svg, key);
  }, []);

  useLayoutEffect(() => {
    now.current = { clip, t: 0 };
  }, [clip, again]);

  useLayoutEffect(() => {
    gaze.current.to = look ?? { x: 0, y: 0 };
  }, [look?.x, look?.y]);

  useLayoutEffect(() => {
    if (progress === undefined) {
      delete now.current.hold;
      delete now.current.to;
      return;
    }
    // The wake says how far it is now and then; the machine goes there without a jump.
    now.current.to = progress * CLIPS[clip].d;
    now.current.hold ??= now.current.to;
  }, [progress, clip]);

  useEffect(() => {
    let last = "";
    const draw = (): void => {
      const s = now.current;
      const c = CLIPS[s.clip];
      const t = s.hold ?? (reduced() ? c.still : s.t);
      const g = gaze.current;
      const first = c.f(t);
      const own = s.hold === undefined || reduced() ? first : alive(first, age.current, t / c.d);
      const pose: Pose =
        g.x === 0 && g.y === 0
          ? own
          : { ...own, ex: (own.ex ?? 0) + g.x * 7, head: (own.head ?? 0) + g.y * 9 };
      // It holds still most of the time: nothing is touched while nothing changes.
      const live = c.ev.some((e) => t >= e.at && t < e.at + 1.3);
      const same = JSON.stringify(pose);
      if (!live && same === last) return;
      last = live ? "" : same;
      rig.current?.draw(pose, c.ev, t);
    };
    draw();
    // Out of sight its time goes on and nothing is drawn: scrolled to again, it is where it would have been.
    let sight = true;
    const seen = new IntersectionObserver(
      (list) => {
        sight = list.at(-1)?.isIntersecting === true;
      },
      { rootMargin: "80px" },
    );
    if (host.current !== null) seen.observe(host.current);
    const stop = frames((ms) => {
      const s = now.current;
      const d = Math.min(0.1, ms / 1000);
      age.current += d;
      const g = gaze.current;
      const speed = reduced() ? 9 : d * 14;
      g.x = follow(g.x, g.to.x, speed);
      g.y = follow(g.y, g.to.y, speed);
      if (s.hold !== undefined && s.to !== undefined)
        s.hold = reduced() ? s.to : s.hold + (s.to - s.hold) * Math.min(1, d * 7);
      if (s.hold === undefined && !reduced()) {
        s.t += d;
        const c = CLIPS[s.clip];
        if (s.t >= c.d) {
          if (c.next !== undefined) now.current = { clip: c.next, t: 0 };
          else s.t = c.loop === true ? s.t % c.d : c.d;
        }
      }
      if (sight && !hidden()) draw();
    });
    return () => {
      seen.disconnect();
      stop();
    };
  }, []);

  return <div class={`mz ${name}`} ref={host} data-clip={clip} aria-hidden="true" />;
}
