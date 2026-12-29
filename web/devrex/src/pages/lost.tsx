// What stands where the app, or a page of it, cannot be.
import { Component } from "preact";
import type { ComponentChildren, JSX } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { useUi } from "../context.ts";
import { Mech, drawing } from "../mech/Mech.tsx";
import { Rig } from "../mech/draw.ts";
import { frames, later, reduced } from "../motion.ts";

/** Has a picture drawn into its box, one frame after the other, while it is on the page. */
function usePicture(
  make: (
    box: HTMLElement,
    rig: Rig,
    art: typeof import("../mech/pictures.ts"),
  ) => {
    draw: (t: number) => void;
    still: number;
  },
): { current: HTMLDivElement | null } {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let end = (): void => undefined;
    let gone = false;
    void import("../mech/pictures.ts").then((art) => {
      const box = host.current;
      const at = box?.querySelector(".rx");
      if (gone || box === null || at === null || at === undefined) return;
      const { key, svg } = drawing();
      at.innerHTML = svg;
      const machine = at.firstElementChild;
      if (!(machine instanceof SVGSVGElement)) return;
      const { draw, still } = make(box, new Rig(machine, key), art);
      box.dataset.on = "";
      if (reduced()) {
        draw(still);
        return;
      }
      let t = 0;
      draw(0);
      end = frames((ms) => {
        t += Math.min(0.1, ms / 1000);
        draw(t);
      });
    });
    return () => {
      gone = true;
      end();
    };
  }, []);
  return host;
}

/** The whole app is on its way: the mascot walks past racks that light up. It shows only when that
 * takes longer than anybody would notice. */
export function OnItsWay(): JSX.Element {
  const [late, is] = useState(false);
  useEffect(
    () =>
      later(350, () => {
        is(true);
      }),
    [],
  );
  const box = usePicture((b, rig, art) => {
    const cv = b.querySelector("canvas");
    return { draw: cv === null ? () => undefined : art.way(cv, rig), still: art.STILL.way };
  });
  return (
    <div class={`whole9 ${late ? "on" : ""}`} role="status" aria-label="DevRex is on its way">
      <div class="way9" ref={box}>
        <canvas />
        <div class="rx" />
      </div>
    </div>
  );
}

/** An address that leads nowhere. */
export function NoPage(): JSX.Element {
  const { go } = useUi();
  const box = usePicture((b, rig, art) => {
    const card = b.querySelector<HTMLElement>(".rcard");
    return {
      draw: card === null ? () => undefined : art.lost(card, rig),
      still: art.STILL.lost,
    };
  });
  return (
    <div class="pg nowhere9" data-scroll>
      <div class="lost9" ref={box} aria-hidden="true">
        <div class="rx" />
        <div class="rcard">
          <i />
          <i />
          <i />
          <i />
          <b />
        </div>
      </div>
      <h1 class="h">No such page</h1>
      <p>Nothing is at this address. What it led to may be gone.</p>
      <div class="mb9">
        <button
          type="button"
          class="btn p"
          onClick={() => {
            go("/");
          }}
        >
          To the first page
        </button>
      </div>
    </div>
  );
}

/** Takes what a page throws, so that the rest of the app goes on. */
export class Broken extends Component<
  { children: ComponentChildren; at: string },
  { bad: string | undefined }
> {
  override state: { bad: string | undefined } = { bad: undefined };
  static override getDerivedStateFromError(e: unknown): { bad: string } {
    return { bad: e instanceof Error ? e.message : String(e) };
  }
  override componentDidCatch(e: unknown): void {
    // eslint-disable-next-line no-console -- the page says that it broke, and this says where
    console.error(e);
  }
  override componentDidUpdate(was: { at: string }): void {
    if (was.at !== this.props.at && this.state.bad !== undefined) this.setState({ bad: undefined });
  }
  override render(): ComponentChildren {
    if (this.state.bad === undefined) return this.props.children;
    return (
      <div class="pg nowhere9" data-scroll>
        <div class="lost9" aria-hidden="true">
          <Mech clip="fault" />
        </div>
        <h1 class="h">This page broke down</h1>
        <p>Nothing of yours is lost. The rest of DevRex goes on.</p>
        <div class="mb9">
          <button
            type="button"
            class="btn p"
            data-local
            onClick={() => {
              this.setState({ bad: undefined });
            }}
          >
            Try again
          </button>
          <button
            type="button"
            class="btn"
            data-local
            onClick={() => {
              location.reload();
            }}
          >
            Reload
          </button>
        </div>
      </div>
    );
  }
}
